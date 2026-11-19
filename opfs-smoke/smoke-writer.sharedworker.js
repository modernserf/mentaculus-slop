// The writer host for the OPFS flush smoke test — ADR-0051 decisions 1–2
// in miniature: a SharedWorker owning the log's storage binding for its
// whole lifetime, never closing it. Its death (last port closed, tab
// closed, browser killed, reload) is the crash being measured; a fresh
// context re-opening the log is the recovery the verify worker checks.
// Two bindings behind one protocol: the primary OPFS sync access handle
// where the engine exposes it, and the decision-7 IndexedDB fallback
// (transactional posture) where it does not — Safari has never shipped
// the API, and iOS browsers are all WebKit regardless of badge. The
// binding opens lazily on the first write so a fresh boot never
// contends with a concurrent verify; the open replays the log (and
// truncates a torn tail) exactly as `FrameLog::open` does.
'use strict';
importScripts('smoke-format.js', 'idb-log.js');

const REV = 'diag-5';
const LOG_NAME = 'smoke.mntlog';
const PROBE_NAME = 'smoke-probe';
const bootId = crypto.randomUUID().slice(0, 8);

let fileHandle = null; // FileSystemFileHandle — no exclusivity yet
let sync = null; // sync access handle — held for the worker lifetime
let binding = null; // 'opfs-sync' | 'idb' — decided at first open
let logBytes = null; // idb mode: the whole log, persisted per commit
let size = 0; // logical append offset
let nextSeq = 0;
let writingForever = false;
let stopRequested = false;
const ports = [];

const post = (msg) => ports.forEach((p) => p.postMessage(msg));
const yieldToEventLoop = () => new Promise((r) => setTimeout(r, 0));

// Same rule as the verify worker: an async rejection that escapes the
// command handlers must surface as a writer error, never vanish.
self.addEventListener('unhandledrejection', (ev) => {
  const r = ev.reason;
  post({ type: 'error', message: 'unhandled rejection in writer: ' + (r ? r.stack || r.message || String(r) : 'unknown') });
  ev.preventDefault();
});

let pendingHandleResolve = null;

async function ensureFileHandle() {
  if (fileHandle) return;
  try {
    const root = await navigator.storage.getDirectory();
    fileHandle = await root.getFileHandle(LOG_NAME, { create: true });
  } catch (e) {
    // The OPFS root is not reachable from this worker context (the
    // StorageManager surface varies by engine and scope — persist() is
    // window-only on some too) — ask the page to hand over a file
    // handle and wait for it.
    post({ type: 'need-handle' });
    fileHandle = await new Promise((resolve) => (pendingHandleResolve = resolve));
  }
}

// Boot-time probe: does this realm actually expose
// createSyncAccessHandle, and does a handle open? Reports the exact
// layer that fails instead of a bare TypeError from the write path.
async function probeSyncHandles() {
  const report = {
    global: typeof FileSystemSyncAccessHandle,
    method: 'no handle acquired',
    open: 'not attempted',
  };
  try {
    const root = await navigator.storage.getDirectory();
    const probe = await root.getFileHandle(PROBE_NAME, { create: true });
    report.method = typeof probe.createSyncAccessHandle;
    if (report.method === 'function') {
      const h = await probe.createSyncAccessHandle();
      h.close();
      report.open = 'ok';
    }
    await root.removeEntry(PROBE_NAME);
  } catch (e) {
    if (report.open === 'not attempted' && report.method === 'function') report.open = e.name + ': ' + e.message;
  }
  return report;
}

// FrameLog::open for the harness: replay, apply the crash posture
// (truncate a torn tail; never repair corruption), keep the binding.
// `pref` ('auto' | 'opfs' | 'idb') lets the operator force a binding to
// compare substrates on one browser; switching an already-open binding
// needs a reset first.
async function ensureOpen(pref = 'auto') {
  if (sync || binding === 'idb') {
    const openAs = binding === 'idb' ? 'idb' : 'opfs';
    if (pref !== 'auto' && pref !== openAs) {
      throw new Error('binding ' + binding + ' is already open — reset the log to switch bindings');
    }
    return;
  }
  await ensureFileHandle();
  if (pref === 'idb') {
    await ensureOpenIdb('forced by operator');
    return;
  }
  if (typeof fileHandle.createSyncAccessHandle !== 'function') {
    if (pref === 'opfs') throw new Error('OPFS binding forced but createSyncAccessHandle is not exposed on this engine');
    await ensureOpenIdb('createSyncAccessHandle is not exposed on the file handle in this context');
    return;
  }
  try {
    sync = await fileHandle.createSyncAccessHandle();
  } catch (e) {
    if (pref === 'opfs') throw new Error('OPFS binding forced but the handle open failed: ' + e.name + ' ' + e.message);
    // Exclusivity conflicts are the expected failure here (a verify or a
    // leaked handle); anything else is an engine quirk. Either way the
    // decision-7 fallback keeps the procedure runnable.
    await ensureOpenIdb('createSyncAccessHandle failed: ' + e.name + ' ' + e.message);
    return;
  }
  binding = 'opfs-sync';
  const size0 = sync.getSize();
  const bytes = new Uint8Array(size0);
  if (size0 > 0) sync.read(bytes, { at: 0 });
  const parsed = MntFormat.parseLog(bytes);
  if (parsed.status === 'bad-magic') {
    sync.close();
    sync = null;
    throw new Error('log has bad magic — reset it');
  }
  if (parsed.status === 'corrupt') {
    sync.close();
    sync = null;
    throw new Error('log corrupt at byte ' + parsed.corruptAt + ': ' + parsed.detail + ' (loud, not repaired)');
  }
  if (parsed.status === 'empty') {
    // A fresh file gets its magic written (and flushed) immediately —
    // the next open must see a valid, empty log (storage.rs's open).
    sync.write(MntFormat.MAGIC, { at: 0 });
    sync.flush();
    size = MntFormat.MAGIC.length;
    nextSeq = 0;
  } else {
    if (parsed.status === 'torn') sync.truncate(parsed.endPos);
    size = parsed.endPos;
    nextSeq = parsed.frames.length;
  }
  post({ type: 'opened', bootId, binding, status: parsed.status, size, nextSeq });
}

// The decision-7 fallback: same bytes, same frame format, same posture
// checks — the commit is an IndexedDB transaction instead of write+flush.
async function ensureOpenIdb(reason) {
  if (!IdbLog.available()) {
    throw new Error('no storage binding available: no sync access handles (' + reason + ') and no IndexedDB here');
  }
  binding = 'idb';
  post({ type: 'binding', bootId, binding: 'idb', reason });
  let bytes = (await IdbLog.getBytes()) || MntFormat.MAGIC.slice();
  const parsed = MntFormat.parseLog(bytes);
  if (parsed.status === 'bad-magic') throw new Error('log has bad magic — reset it');
  if (parsed.status === 'corrupt') {
    throw new Error('log corrupt at byte ' + parsed.corruptAt + ': ' + parsed.detail + ' (loud, not repaired)');
  }
  // A transactional substrate should never tear; honor the posture all
  // the same (truncate to endPos) so the byte image stays identical.
  if (parsed.status === 'torn') bytes = bytes.slice(0, parsed.endPos);
  logBytes = bytes;
  size = logBytes.length;
  nextSeq = parsed.status === 'empty' ? 0 : parsed.frames.length;
  await IdbLog.putBytes(logBytes); // fresh log persists its magic immediately
  post({ type: 'opened', bootId, binding, status: parsed.status, size, nextSeq });
}

// One committed frame: write whole, flush (one commit, one frame —
// ADR-0050 decision 3). Returns bytes written.
async function appendFrame() {
  const frame = MntFormat.encodeFrame(nextSeq);
  if (binding === 'opfs-sync') {
    sync.write(frame, { at: size });
    sync.flush(); // the operation under test
    size += frame.length;
  } else {
    const merged = new Uint8Array(size + frame.length);
    merged.set(logBytes, 0);
    merged.set(frame, size);
    logBytes = merged;
    await IdbLog.putBytes(logBytes); // the transaction is the flush
    size = logBytes.length;
  }
  const flushed = ++nextSeq;
  return { bytes: frame.length, flushed };
}

async function writeN(n, pref) {
  await ensureOpen(pref);
  for (let i = 0; i < n; i++) {
    const { bytes, flushed } = await appendFrame();
    post({ type: 'progress', bootId, binding, flushed, size, lastBytes: bytes });
    if (i % 8 === 7) await yieldToEventLoop();
  }
  post({ type: 'done', bootId, flushed: nextSeq, size });
}

async function writeForever(pref) {
  if (writingForever) {
    post({ type: 'error', message: 'write-forever already running' });
    return;
  }
  writingForever = true;
  stopRequested = false;
  try {
    await ensureOpen(pref);
    while (!stopRequested) {
      const { flushed, size: sz } = await appendFrame();
      post({ type: 'progress', bootId, binding, flushed, size: sz });
      if (nextSeq % 8 === 0) await yieldToEventLoop();
    }
    post({ type: 'stopped', bootId, flushed: nextSeq, size });
  } finally {
    writingForever = false;
  }
}

// Inject a torn frame: header + 20 payload bytes, flushed or not. The
// flushed variant is a deterministic torn tail; the unflushed variant
// probes whether unflushed bytes are even readable across contexts.
// Note: after an unflushed injection, further appends may leave a hole
// (if the bytes never land) — which parseLog reports as the loud case.
// That is a finding, not a harness bug; kill/reload immediately after.
async function injectTorn(flush, pref) {
  await ensureOpen(pref);
  const frame = MntFormat.encodeFrame(nextSeq);
  const cut = MntFormat.HEADER + 20;
  const part = frame.subarray(0, cut);
  let note = null;
  if (binding === 'opfs-sync') {
    sync.write(part, { at: size });
    if (flush) sync.flush();
    size += cut;
  } else {
    // A transactional substrate has no unflushed state — both variants
    // commit; the torn tail is deterministic either way.
    const merged = new Uint8Array(size + cut);
    merged.set(logBytes, 0);
    merged.set(part, size);
    logBytes = merged;
    size = merged.length;
    await IdbLog.putBytes(logBytes);
    note = 'transactional substrate: no unflushed state — injected as a committed torn tail';
  }
  post({ type: 'torn', bootId, flush, bytes: cut, size, seqAttempted: nextSeq, note });
}

// The differential instrument for a FAIL like "flushed frames lost":
// flush + close the handle GRACEFULLY (the worker stays alive; the next
// write replays from disk). If graceful-close data survives but the
// unclean kill's does not, the substrate's loss is specific to flush
// durability — decision 7's fallback branch, not a harness bug.
async function closeGraceful() {
  if (binding === 'idb') {
    post({ type: 'closed-graceful', bootId, binding: 'idb', note: 'transactional binding: every put is already committed — nothing to close' });
    return;
  }
  if (!sync) {
    post({ type: 'closed-graceful', bootId, binding: binding, note: 'nothing is open — write frames first' });
    return;
  }
  sync.flush();
  sync.close(); // the graceful death the unclean kill omits
  sync = null;
  binding = null;
  size = 0;
  nextSeq = 0;
  post({ type: 'closed-graceful', bootId, binding: 'opfs-sync', note: 'handle flushed and closed gracefully — verify now; it should recover every frame' });
}

async function resetLog() {
  if (sync) {
    sync.close(); // reset is the one graceful path in the harness
    sync = null;
  }
  fileHandle = null;
  size = 0;
  nextSeq = 0;
  // Reset clears BOTH substrates — a binding-scoped reset leaves stray
  // state that later auto-selection would trip over (a stale bad-magic
  // OPFS file masking a healthy IDB log, for instance).
  const removed = { opfs: false, idb: false };
  if (IdbLog.available()) {
    try {
      await IdbLog.clearLog();
      removed.idb = true;
    } catch {
      // reported via flags; the page notes what did not clear
    }
  }
  try {
    const root = await navigator.storage.getDirectory();
    await root.removeEntry(LOG_NAME);
    removed.opfs = true;
  } catch {
    // no worker-side root — the page removes the entry instead
  }
  binding = null;
  logBytes = null;
  post({ type: 'reset', bootId, removed });
}

async function persistRequest() {
  const st = navigator.storage;
  // StorageManager.persist() is window-only on some engines (Firefox and
  // Safari workers lack it) — but the grant is origin-scoped, so the page
  // performing it is equivalent; the page handles that delegation.
  if (!st || typeof st.persist !== 'function') {
    post({ type: 'persist', bootId, granted: null, persisted: null, via: 'unavailable' });
    return;
  }
  let granted = null;
  let persisted = null;
  try {
    granted = await st.persist();
    if (typeof st.persisted === 'function') persisted = await st.persisted();
  } catch (e) {
    post({ type: 'error', message: 'persist failed: ' + e.name + ' ' + e.message });
  }
  post({ type: 'persist', bootId, granted, persisted, via: 'worker' });
}

async function statusReport() {
  post({
    type: 'status',
    bootId,
    binding,
    opened: sync !== null || binding === 'idb',
    size,
    nextSeq,
  });
}

self.onconnect = (e) => {
  const port = e.ports[0];
  ports.push(port);
  port.onmessage = async (ev) => {
    const { cmd, n, binding: pref } = ev.data || {};
    try {
      switch (cmd) {
        case 'write':
          await writeN(Math.max(1, Math.min(100000, n | 0)), pref);
          break;
        case 'write-forever':
          await writeForever(pref);
          break;
        case 'stop':
          stopRequested = true;
          break;
        case 'torn':
          await injectTorn(!!ev.data.flush, pref);
          break;
        case 'close-graceful':
          await closeGraceful();
          break;
        case 'reset':
          await resetLog();
          break;
        case 'persist':
          await persistRequest();
          break;
        case 'status':
          await statusReport();
          break;
        case 'give-handle':
          if (pendingHandleResolve) {
            pendingHandleResolve(ev.data.handle);
            pendingHandleResolve = null;
          } else {
            fileHandle = ev.data.handle;
          }
          break;
        default:
          post({ type: 'error', message: 'unknown command: ' + cmd });
      }
    } catch (err) {
      post({ type: 'error', message: err.name + ': ' + err.message });
    }
  };
  port.start();
  // Probe the OPFS root right away (transparently falling back to a
  // page-handed handle), probe the sync-handle surface at every layer
  // (global interface, method, an actual open), and report the real UA —
  // the worker's capability surface varies by engine and scope, and a
  // browser badge is not an engine (Chrome on iOS is WebKit).
  ensureFileHandle().then(
    () =>
      probeSyncHandles().then((sync) =>
        post({
          type: 'hello',
          bootId,
          rev: REV,
          ua: navigator.userAgent,
          idb: IdbLog.available(),
          sync,
          persistSupported: !!(navigator.storage && typeof navigator.storage.persist === 'function'),
        }),
      ),
    (err) =>
      post({
        type: 'hello',
        bootId,
        rev: REV,
        ua: navigator.userAgent,
        idb: IdbLog.available(),
        sync: { global: typeof FileSystemSyncAccessHandle, method: 'no handle', open: 'no root: ' + err.name },
        persistSupported: false,
      }),
  );
};
