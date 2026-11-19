// Control page for the OPFS flush smoke test (ADR-0051 decision 7).
// Owns the UI, the writer SharedWorker connection, the localStorage
// mirror of the last-known flush count (what "the committed prefix"
// is measured against after a kill), and the verify step's verdict.
'use strict';

const LOG_KEY = 'opfs-flush-smoke-v1';
const $ = (id) => document.getElementById(id);

let writer = null; // SharedWorker handle
let writerPort = null;
let writerBoot = null; // boot id of the connected writer
let lastWriteBoot = null; // boot id that performed the most recent write
let lastFlushed = 0;
let verifying = false;

const store = () => {
  try {
    return JSON.parse(localStorage.getItem(LOG_KEY)) || {};
  } catch {
    return {};
  }
};
const save = (patch) => {
  const next = { ...store(), ...patch };
  try {
    localStorage.setItem(LOG_KEY, JSON.stringify(next));
  } catch {
    /* private modes may refuse; the README's manual note covers it */
  }
  renderRecord();
};

function log(msg, cls) {
  const el = $('events');
  const line = document.createElement('div');
  if (cls) line.className = cls;
  line.textContent = new Date().toLocaleTimeString() + '  ' + msg;
  el.prepend(line);
}

function setWriterButtons(on) {
  for (const id of ['btn-write', 'btn-forever', 'btn-torn-flushed', 'btn-torn-unflushed', 'btn-reset', 'btn-persist']) $(id).disabled = !on;
  $('btn-stop').disabled = !on;
}

// ---- capabilities -------------------------------------------------------

// Adds a capability row; later calls for the same name update in place
// (the worker-scope rows land when the writer's hello arrives).
function addCapRow(table, name, value) {
  let row = [...table.rows].find((r) => r.cells[0].textContent === name);
  if (!row) {
    row = table.insertRow();
    row.insertCell().textContent = name;
    row.insertCell();
  }
  row.cells[1].textContent = String(value);
  row.cells[1].className = value === true ? 'ok' : value === false ? 'bad' : 'warn';
}

async function probeCapabilities() {
  const rows = [
    ['secure context', window.isSecureContext],
    ['SharedWorker', typeof SharedWorker === 'function'],
    ['Dedicated Worker', typeof Worker === 'function'],
    ['OPFS root (page)', !!(navigator.storage && navigator.storage.getDirectory)],
    ['crypto.randomUUID', typeof crypto.randomUUID === 'function'],
  ];
  let persisted = null;
  try {
    persisted = await navigator.storage.persisted();
  } catch {
    persisted = 'unavailable';
  }
  rows.push(['storage.persisted (page)', persisted]);
  const table = $('cap-table');
  for (const [name, value] of rows) addCapRow(table, name, value);
  // placeholders for the worker-scope surface — updated by the hello
  addCapRow(table, 'sync handles in worker', 'probing…');
  addCapRow(table, 'storage.persist in worker', 'probing…');
}

// ---- writer (SharedWorker) ---------------------------------------------

async function acquireFileHandle() {
  const root = await navigator.storage.getDirectory();
  return root.getFileHandle('smoke.mntlog', { create: true });
}

function connectWriter() {
  if (typeof SharedWorker !== 'function') {
    log('SharedWorker unavailable — this browser cannot host the machine (ADR-0051 decision 1)', 'bad');
    return;
  }
  // ?v= pins fresh script fetches and a fresh worker identity — a stale
  // cached SharedWorker otherwise outlives harness updates.
  writer = new SharedWorker('smoke-writer.sharedworker.js?v=diag-5');
  writerPort = writer.port;
  writerPort.onmessage = (ev) => onWriterMessage(ev.data);
  writerPort.onmessageerror = () => log('writer message failed to decode', 'bad');
  writerPort.start();
  setWriterButtons(true);
}

function onWriterMessage(msg) {
  switch (msg.type) {
    case 'hello': {
      const previous = writerBoot;
      writerBoot = msg.bootId;
      const capTable = $('cap-table');
      addCapRow(capTable, 'harness rev', msg.rev || 'unknown (stale worker — close all tabs and reload)');
      addCapRow(capTable, 'sync handles in worker', msg.sync.method === 'function' ? (msg.sync.open === 'ok' ? 'yes (probe open ok)' : 'method exists, open failed: ' + msg.sync.open) : 'no (' + msg.sync.method + ' — IndexedDB fallback applies)');
      addCapRow(capTable, 'IndexedDB fallback in worker', msg.idb);
      addCapRow(capTable, 'storage.persist in worker', msg.persistSupported);
      const ua = msg.ua || '(worker did not report a UA)';
      const iOS = /\b(CriOS|FxiOS|EdgiOS)\b/.test(ua);
      addCapRow(capTable, 'engine (worker UA)', iOS ? ua + ' — iOS browser: WebKit under the hood' : ua);
      $('writer-state').textContent = 'writer boot ' + msg.bootId;
      if (iOS) log('the badge says a desktop browser, but CriOS/FxiOS/EdgiOS means WebKit — no sync access handles; the IndexedDB fallback applies', 'warn');
      log('writer connected, boot ' + msg.bootId + (!previous ? '' : previous === msg.bootId ? ' — SAME worker instance as before (it did not restart)' : ' — fresh context (previous was ' + previous + ')'), previous && previous !== msg.bootId ? 'ok' : 'info');
      break;
    }
    case 'need-handle':
      acquireFileHandle().then(
        (h) => writerPort.postMessage({ cmd: 'give-handle', handle: h }),
        (e) => log('could not acquire file handle: ' + e.name + ' ' + e.message, 'bad'),
      );
      break;
    case 'binding':
      $('writer-state').textContent = 'writer boot ' + msg.bootId + ' — substrate: ' + (msg.binding === 'idb' ? 'IndexedDB (decision-7 fallback)' : msg.binding);
      log('binding: ' + msg.binding + ' — ' + msg.reason, 'warn');
      break;
    case 'opened':
      log('log opened (' + msg.binding + '): status ' + msg.status + ', size ' + msg.size + 'B, next seq ' + msg.nextSeq);
      break;
    case 'progress': {
      lastFlushed = msg.flushed;
      lastWriteBoot = msg.bootId;
      $('flushed-state').textContent = 'flushed ' + msg.flushed + ' frames, ' + msg.size + 'B (boot ' + msg.bootId + ', binding ' + msg.binding + ')';
      save({ progress: { bootId: msg.bootId, binding: msg.binding, flushed: msg.flushed, size: msg.size, when: Date.now() } });
      break;
    }
    case 'done':
      log('write complete: ' + msg.flushed + ' frames flushed, ' + msg.size + 'B — note the count, then kill', 'ok');
      break;
    case 'stopped':
      log('write-forever stopped at ' + msg.flushed + ' frames', 'info');
      break;
    case 'torn':
      log('torn frame injected (seq ' + msg.seqAttempted + ', ' + msg.bytes + 'B' + (msg.flush ? ', flushed' : ', UNflushed') + ')' + (msg.note ? ' — ' + msg.note : '') + ' — kill/reload now for a meaningful read', msg.flush ? 'warn' : 'bad');
      break;
    case 'reset': {
      lastFlushed = 0;
      $('flushed-state').textContent = 'flushed —';
      const removed = msg.removed || {};
      const finish = () => log('log reset — opfs entry ' + (removed.opfs ? 'removed' : 'not removed from the worker') + ', idb store ' + (removed.idb ? 'cleared' : 'not cleared'), 'ok');
      if (removed.opfs) finish();
      else {
        // worker had no OPFS root — remove the entry from the page
        navigator.storage
          .getDirectory()
          .then((root) => root.removeEntry('smoke.mntlog'))
          .then(finish, (e) => log('reset: page-side removal failed: ' + e.name + ' ' + e.message, 'bad'));
      }
      break;
    }
    case 'persist':
      if (msg.via === 'unavailable') runPagePersist();
      else log('storage.persist (worker): granted=' + msg.granted + ', persisted=' + msg.persisted, msg.granted ? 'ok' : 'warn');
      break;
    case 'closed-graceful':
      log('graceful close: ' + msg.note, msg.binding === 'opfs-sync' ? 'ok' : 'info');
      if (msg.binding === 'opfs-sync') log('now Verify — every frame should be recovered; then run the same write with an UNCLEAN kill and compare', 'warn');
      break;
    case 'error':
      log('writer error: ' + msg.message, 'bad');
      break;
  }
}

// The writer delegates persist() here when its navigator lacks it (the
// StorageManager surface is window-only on some engines). The grant is
// origin-scoped, so this satisfies ADR-0051 decision 2 all the same.
async function runPagePersist() {
  try {
    // Firefox's persist() can park on a permission prompt that never
    // resolves (headless especially) — race it so a run can't stall.
    const granted = await Promise.race([navigator.storage.persist(), new Promise((r) => setTimeout(() => r('no answer (prompt pending?)'), 5000))]);
    const persisted = await navigator.storage.persisted();
    log('storage.persist (via page — the worker navigator lacks it): granted=' + granted + ', persisted=' + persisted, granted === true ? 'ok' : 'warn');
  } catch (e) {
    log('storage.persist failed: ' + e.name + ' ' + e.message, 'bad');
  }
}

// ---- verify --------------------------------------------------------------

async function runVerify() {
  if (verifying) return;
  verifying = true;
  $('btn-verify').disabled = true;
  $('verdict').textContent = 'verifying…';
  try {
    const result = await new Promise((resolve, reject) => {
      // ?v= matches the writer URL scheme for the same freshness guarantee.
      const w = new Worker('smoke-verify.worker.js?v=diag-5');
      const steps = [];
      let settled = false;
      const finish = (fn, arg) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        w.terminate();
        fn(arg);
      };
      // A silent hang (worker rejected a promise it never surfaced, the
      // handle handshake stalled, …) must not leave "verifying…" up
      // forever — name the steps we did and did not see.
      const timer = setTimeout(() => {
        finish(reject, new Error('no result from the verify worker in 20s — steps seen: ' + (steps.length ? steps.join(' → ') : 'none at all (script never ran or died before the first step)')));
      }, 20000);
      w.onmessage = (ev) => {
        const msg = ev.data;
        if (msg.type === 'progress') {
          steps.push(msg.step);
          log('verify: ' + msg.step);
        } else if (msg.type === 'need-handle') {
          acquireFileHandle().then(
            (h) => {
              if (!settled) w.postMessage({ cmd: 'give-handle', handle: h });
            },
            (e) => finish(reject, e),
          );
        } else if (msg.type === 'result') {
          finish(resolve, msg.result);
        }
      };
      w.onerror = (e) => finish(reject, new Error(e.message || 'verify worker failed'));
      // Handlers first, then the command — without this the worker boots
      // and sits waiting forever (the "none at all" timeout diagnosis).
      // Follow the writer's actual binding when the selector is on auto —
      // the two worker realms can disagree about the API surface (a browser
      // may expose sync handles in dedicated workers only), in which case
      // the writer ran IDB while a naive auto-verify would read OPFS.
      const record = store().progress || {};
      const hint = pref() !== 'auto' ? pref() : record.binding === 'idb' ? 'idb' : record.binding === 'opfs-sync' ? 'opfs' : 'auto';
      log('verify (binding: ' + hint + (pref() !== 'auto' ? ' — forced by selector' : record.binding ? ' — following the last write' : ' — auto, no write record'));
      w.postMessage({ cmd: 'verify', binding: hint, hintSource: pref() !== 'auto' ? 'forced' : record.binding ? 'last-write' : 'auto' });
    });
    renderVerdict(result);
    const history = store().history || [];
    save({ history: [{ when: Date.now(), ...summarize(result) }, ...history].slice(0, 12) });
    if (result.raw) enableDownload(result.raw);
  } catch (e) {
    log('verify failed: ' + e.message, 'bad');
    $('verdict').innerHTML = '<span class="bad">verify failed: ' + esc(e.message) + '</span>';
  } finally {
    verifying = false;
    $('btn-verify').disabled = false;
  }
}

function summarize(r) {
  return {
    status: r.status,
    binding: r.binding || '—',
    recovered: r.frames ? r.frames.length : 0,
    torn: r.truncated ? r.truncated.from - r.truncated.to : 0,
    continuation: r.continuation ? 'ok' : '—',
  };
}

function esc(s) {
  const d = document.createElement('div');
  d.textContent = String(s);
  return d.innerHTML;
}

function renderVerdict(r) {
  const el = $('verdict');
  const known = store().progress;
  const recovered = r.frames ? r.frames.length : 0;
  const lines = [];
  lines.push('log status: <b>' + esc(r.status) + '</b>' + (r.detail ? ' — ' + esc(r.detail) : ''));
  if (r.binding === 'idb') lines.push('substrate: <b>IndexedDB (decision-7 fallback)</b>' + (r.bindingReason ? ' — ' + esc(r.bindingReason) : '') + ' — transactional posture; the sync-handle flush question does not apply on this run');
  else if (r.binding === 'opfs-sync') lines.push('substrate: <b>OPFS sync access handles</b> (the primary binding under test)');
  if (r.frames) {
    lines.push('frames recovered: <b>' + recovered + '</b> (seqs ' + (r.frames.length ? r.frames[0].seq + '–' + r.frames[r.frames.length - 1].seq : '—') + ')');
    const idx = r.frames.map((f) => f.index).filter((x) => x !== null);
    if (idx.length) lines.push('embedded indices contiguous: ' + String(idx.every((v, i) => v === i)) + ' (' + idx[0] + ' … ' + idx[idx.length - 1] + ')');
  }
  if (r.truncated) lines.push('torn tail truncated: ' + r.truncated.from + 'B → ' + r.truncated.to + 'B (' + (r.truncated.from - r.truncated.to) + 'B dropped)');
  if (r.continuation) lines.push('continuation frame: appended seq ' + r.continuation.seq + ' and flushed ok');
  if (r.magicRestored) lines.push('file was 0 bytes — the magic header was restored before appending');
  if (r.corruptAt !== undefined) lines.push('corruption at byte ' + r.corruptAt + ' — <b>not repaired</b> (loud, per ADR-0050 decision 7)');
  if (r.endSize !== undefined) lines.push('final size: ' + r.endSize + 'B');
  lines.push('crc32 self-test: ' + (r.crcSelfTest ? 'ok (0xcbf43926)' : 'FAILED'));
  if (known && r.binding === 'opfs-sync' && r.frames && recovered < known.flushed) {
    lines.push('<span class="bad">flushed data was lost across the context death</span> — even the separately-flushed magic is gone. Differentiate next: (1) write, then <b>Graceful close</b>, verify — does close-commit survive? (2) reset, force the IndexedDB binding, write, kill, verify — does the decision-7 fallback hold? Record the Chrome version (engine row above / chrome://version).');
  }
  if (known) {
    lines.push('last known flush count: <b>' + known.flushed + '</b> frames by boot ' + known.bootId + (lastWriteBoot && writerBoot === lastWriteBoot ? ' — <span class="bad">warning: the connected writer boot ' + writerBoot + ' performed that write; the worker may not have restarted (kill incomplete, or another tab holds it)</span>' : ''));
  } else {
    lines.push('no flush count recorded this session — compare against your manually noted count');
  }

  let verdict = null;
  let cls = 'warn';
  if (r.status === 'handle-busy') {
    verdict = 'INCONCLUSIVE — ' + esc(r.note || r.detail);
  } else if (r.status === 'no-log') {
    verdict = 'INCONCLUSIVE — no log exists yet; write frames first';
  } else if (r.status === 'error') {
    verdict = 'INCONCLUSIVE — ' + esc(r.detail);
  } else if (r.status === 'bad-magic' || r.status === 'corrupt') {
    verdict = 'FAIL — log damaged beyond the torn-tail posture after an unclean kill';
    cls = 'bad';
  } else if (r.continuation && r.crcSelfTest) {
    if (known && recovered !== known.flushed) {
      verdict = 'FAIL — recovered ' + recovered + ' but ' + known.flushed + ' frames were flushed before the kill';
      cls = 'bad';
    } else {
      const substrate = r.binding === 'idb' ? 'PASS on the IndexedDB fallback (transactional posture held — this browser never had the sync-handle flush question)' : 'PASS — committed prefix intact' + (r.truncated ? ', torn tail truncated per ADR-0050' : '') + ', log usable after recovery';
      verdict = substrate;
      cls = 'ok';
    }
  } else {
    verdict = 'FAIL — log readable but continuation/self-test failed';
    cls = 'bad';
  }
  if (r.status === 'handle-busy' && known && writerBoot === null) {
    // no live connection at all — the busy handle is a leak finding
    verdict = 'FAIL — no writer is connected, yet the file handle is still held: the killed context leaked it';
    cls = 'bad';
  }
  el.innerHTML = '<div class="' + cls + ' big">' + verdict + '</div>' + '<pre>' + lines.map((l) => '· ' + l).join('\n') + '</pre>';
}

function enableDownload(buffer) {
  const blob = new Blob([buffer], { type: 'application/octet-stream' });
  const a = $('btn-download');
  a.href = URL.createObjectURL(blob);
  a.download = 'smoke.mntlog';
  a.style.display = '';
  log('log bytes captured (' + buffer.byteLength + 'B) — downloadable for offline inspection');
}

// ---- record --------------------------------------------------------------

function renderRecord() {
  const { progress, history } = store();
  const el = $('record');
  el.innerHTML = '';
  if (progress) {
    const p = document.createElement('div');
    p.textContent = 'last write: ' + progress.flushed + ' frames (' + progress.size + 'B) by boot ' + progress.bootId + ' at ' + new Date(progress.when).toLocaleTimeString();
    el.append(p);
  }
  for (const h of history || []) {
    const d = document.createElement('div');
    d.className = h.status === 'clean' || h.status === 'torn' ? 'ok' : 'warn';
    d.textContent = new Date(h.when).toLocaleTimeString() + '  verify: ' + h.status + ', binding ' + h.binding + ', recovered ' + h.recovered + ', torn ' + h.torn + 'B, continuation ' + h.continuation;
    el.append(d);
  }
  if (!progress && !history?.length) {
    el.textContent = 'nothing yet — write frames, kill the context, reload, verify';
  }
}

// ---- wiring ---------------------------------------------------------------

const pref = () => $('binding-pref').value;

function wire() {
  $('btn-connect').onclick = () => {
    $('btn-connect').disabled = true;
    connectWriter();
  };
  $('btn-write').onclick = () => {
    const n = parseInt($('write-n').value, 10) || 10;
    writerPort.postMessage({ cmd: 'write', n, binding: pref() });
    log('write ' + n + ' frames (binding: ' + pref() + ')…');
  };
  $('btn-forever').onclick = () => {
    writerPort.postMessage({ cmd: 'write-forever', binding: pref() });
    log('write-forever started (binding: ' + pref() + ') — reload the page mid-flight for the mid-write kill');
  };
  $('btn-stop').onclick = () => writerPort.postMessage({ cmd: 'stop' });
  $('btn-torn-flushed').onclick = () => writerPort.postMessage({ cmd: 'torn', flush: true, binding: pref() });
  $('btn-torn-unflushed').onclick = () => writerPort.postMessage({ cmd: 'torn', flush: false, binding: pref() });
  $('btn-graceful').onclick = () => writerPort.postMessage({ cmd: 'close-graceful' });
  $('btn-close-port').onclick = () => {
    writerPort.close();
    writerPort = null;
    writer = null;
    writerBoot = null;
    setWriterButtons(false);
    $('btn-connect').disabled = false;
    $('writer-state').textContent = 'writer port closed (scripted kill)';
    log('port closed — the browser should now kill the writer (decision 1 lifetime contract)', 'warn');
  };
  $('btn-reload').onclick = () => location.reload();
  $('btn-reset').onclick = () => writerPort.postMessage({ cmd: 'reset' });
  $('btn-persist').onclick = () => writerPort.postMessage({ cmd: 'persist' });
  $('btn-verify').onclick = () => runVerify();
  $('btn-clear').onclick = () => {
    localStorage.removeItem(LOG_KEY);
    renderRecord();
    log('local record cleared');
  };
  setWriterButtons(false);
  $('btn-connect').disabled = typeof SharedWorker !== 'function';
  if (typeof SharedWorker === 'function') connectWriter();
}

probeCapabilities();
renderRecord();
wire();
