// The Mentaculus SharedWorker host (ADR-0051 decision 1): one worker per
// origin hosts the machine — the WASM core (interpreter, database, view
// execution, emit) over the substrate-bound frame log (decision 2). Display
// windows are clients: each replays the worker's cached message log on
// connect (catch-up is exactly a log replay) and receives delta batches
// thereafter; input events flow window → machine over the port and ride the
// ordinary send/command path (ADR-0049).
//
// Machines are named logs (decision 3); the shell serves the origin's
// default machine. The machine dies with the last port (decision 6) —
// durable state is the log, nothing else.
//
// Storage binding (decision 2 / the acceptance note): OPFS sync access
// handles where this realm exposes them (WebKit-line SharedWorkers), the
// IndexedDB binding otherwise (Chromium/Gecko withhold the API from
// SharedWorker realms). The frame codec lives in the Rust core
// (src/storage.rs) — the substrate only stores and retrieves bytes, so both
// bindings are byte-shuffling: append per frame (the OPFS path writes and
// flushes synchronously; the IndexedDB binding stores per-frame records —
// ADR-0096's amendment of decision 7 — and issues its transactional put per
// turn), truncate for the torn-tail posture (the Rust parse dictates the
// valid length).

'use strict';

const MACHINE_NAME = 'default';
const MAGIC = new Uint8Array([0x4d, 0x4e, 0x54, 0x4c, 0x4f, 0x47, 0x01, 0x00]); // "MNTLOG\x01\x00"

// The repaint-perf workstream's timeline marks: the worker side of the
// browser reproduction (WORKSTREAM.md plan step 1). Every timed span —
// a deliverBatch, a resize, an idb frame-flush — lands here as
// {name, ms, ...extra} (extra carries the byte counts the probe reads);
// each deltas broadcast splices the queue onto the message so the window's
// `window.__perf` table has the whole timeline (worker and window realms
// have separate performance timelines). The overhead is two
// Date.now()-class reads per span — noise against the 100 ms+ spans it
// measures. Async spans land at completion — one batch behind the
// deliverBatch that issued them (the probe reads steady state; fine).
const wmarks = [];
// TEMP DEBUG: capture worker console for boot-error relay.
const dbgLines = [];
for (const m of ['log', 'warn', 'error']) {
  const orig = console[m].bind(console);
  console[m] = (...a) => {
    orig(...a);
    dbgLines.push(a.map((x) => (typeof x === 'string' ? x : JSON.stringify(x))).join(' '));
  };
}
function markSync(name, extra, fn) {
  const t0 = performance.now();
  try {
    return fn();
  } finally {
    const ms = performance.now() - t0;
    wmarks.push({ name, ms, ...(extra || {}) });
    // Long spans surface immediately — a blocked worker means the queued
    // broadcasts (with their marks) are stuck behind it.
    if (ms > 1000) console.warn(`[perf] ${name}: ${(ms / 1000).toFixed(1)} s`);
  }
}
async function markAsync(name, extra, fn) {
  const t0 = performance.now();
  try {
    return await fn();
  } finally {
    wmarks.push({ name, ms: performance.now() - t0, ...(extra || {}) });
  }
}

importScripts('mentaculus-wasm.js');

// ---------------------------------------------------------------------------
// the substrate

const HAS_SYNC_HANDLES =
  typeof FileSystemFileHandle !== 'undefined' &&
  FileSystemFileHandle.prototype.createSyncAccessHandle !== undefined;

async function openOpfs(name) {
  const dir = await navigator.storage.getDirectory();
  const file = await dir.getFileHandle(`mentaculus-${name}.log`, { create: true });
  const handle = await file.createSyncAccessHandle();
  return {
    kind: 'opfs-sync',
    load() {
      const size = handle.getSize();
      const buf = new Uint8Array(size);
      const n = handle.read(buf, { at: 0 });
      return buf.subarray(0, Math.max(n, 0));
    },
    append(bytes) {
      handle.write(bytes, { at: handle.getSize() });
      handle.flush();
    },
    truncate(len) {
      handle.truncate(len);
      handle.flush();
    },
    clear() {
      handle.truncate(0);
      handle.flush();
    },
  };
}

// --- the v1 → v2 migration (ADR-0096) -------------------------------------

// The legacy binding kept one whole-blob record per machine ('logs' store,
// IndexedDB v1). The upgrade splits it into frame records by the codec's
// 12-byte header — a JS mirror of parse_log's walk (the opfs-smoke
// discipline; smoke-format.js is the full mirror, this is the subset the
// split needs): checksums verified, the resync scan classifying damage.
// A torn tail migrates exactly the prefix boot would have replayed;
// damage with a live frame after it — or bad magic — throws, aborting the
// versionchange and failing the boot loudly: migration must not silently
// turn the corrupt case into truncation. (A checksum-valid but undecodable
// payload migrates as a record and fails the boot's parse instead — same
// verdict, one step later; the payload walk is Rust's to run.)
const FRAME_HEADER = 12;
// src/storage.rs's resync-scan sanity floor: tx id (16) + a plausible
// count field.
const MIN_PAYLOAD = 16 + 1;
const CRC_TABLE = new Uint32Array(256);
for (let n = 0; n < 256; n++) {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  CRC_TABLE[n] = c >>> 0;
}
function crc32(bytes) {
  let crc = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) crc = CRC_TABLE[(crc ^ bytes[i]) & 0xff] ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
}
const u32 = (b, at) => (b[at] | (b[at + 1] << 8) | (b[at + 2] << 16) | (b[at + 3] << 24)) >>> 0;
function checksumOk(bytes, at, end) {
  const len = end - at - FRAME_HEADER;
  if (len < MIN_PAYLOAD || end > bytes.length) return false;
  const input = new Uint8Array(8 + len);
  input.set(bytes.subarray(at, at + 8), 0);
  input.set(bytes.subarray(at + FRAME_HEADER, end), 8);
  return crc32(input) === u32(bytes, at + 8);
}

function migrateLegacy(tx, name) {
  // A throw inside a success handler aborts the versionchange transaction —
  // the open fails loudly and the v1 data stands. The generic AbortError
  // swallows the detail, so each failure logs its verdict first.
  tx.objectStore('logs').get(name).onsuccess = (e) => {
    try {
      migrateRecord(e.target.result, tx, name);
    } catch (err) {
      console.error('[mentaculus] log migration failed:', err.message);
      throw err;
    }
  };
}

function migrateRecord(blob, tx, name) {
  const bytes = blob == null ? null : new Uint8Array(blob);
  const records = [];
  if (bytes != null) {
    if (bytes.length < MAGIC.length || !MAGIC.every((b, i) => bytes[i] === b)) {
      throw new Error('legacy log is not a Mentaculus log (bad magic)');
    }
    let pos = MAGIC.length;
    let expected = 0;
    while (true) {
      if (pos === bytes.length) break; // clean end
      if (bytes.length - pos < FRAME_HEADER) break; // torn tail
      const seq = u32(bytes, pos);
      const end = pos + FRAME_HEADER + u32(bytes, pos + 4);
      if (checksumOk(bytes, pos, end)) {
        if (seq !== expected) {
          throw new Error(`legacy log corrupt at byte ${pos}: sequence break`);
        }
        records.push(bytes.subarray(pos, end));
        expected++;
        pos = end;
        continue;
      }
      // Damaged: the resync scan — a valid next-seq frame after the
      // damage proves mid-file corruption (loud); none proves a torn
      // tail.
      for (let scan = pos + 1; scan + FRAME_HEADER <= bytes.length; scan++) {
        const send = scan + FRAME_HEADER + u32(bytes, scan + 4);
        if (u32(bytes, scan) === expected + 1 && checksumOk(bytes, scan, send)) {
          throw new Error(
            `legacy log corrupt at byte ${pos}: damaged frame with a valid frame after it`,
          );
        }
      }
      break; // torn tail — the valid prefix only
    }
  }
  // The stored units: the magic rides at key −1, the frames at 0.. —
  // the live substrate's numbering (a fresh boot's ment_host_init appends
  // the magic through the same append path). The blob carries both; a
  // machine with no legacy record migrates to nothing.
  const os = tx.objectStore('frames');
  if (bytes != null) {
    os.put(bytes.subarray(0, MAGIC.length).slice().buffer, [name, -1]);
    for (const [i, rec] of records.entries()) os.put(rec.slice().buffer, [name, i]);
  }
  tx.db.deleteObjectStore('logs');
}

async function openIdb(name) {
  // ADR-0096 (decision 7's amendment): the log stored as per-unit records
  // in the `frames` store — key [machine, seq], seq −1 the log magic,
  // seq ≥ 0 one encoded frame exactly as ment_host_append passed it — not
  // one whole-blob record re-put per append (the O(log) echo verdict 3
  // measured at ~190–290 ms per commit, O(n²) over a session). A v1
  // database migrates in the upgrade transaction.
  const db = await new Promise((resolve, reject) => {
    const req = indexedDB.open('mentaculus', 2);
    req.onupgradeneeded = () => {
      const d = req.result;
      if (!d.objectStoreNames.contains('frames')) d.createObjectStore('frames');
      if (d.objectStoreNames.contains('logs')) migrateLegacy(req.transaction, name);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
    req.onblocked = () =>
      console.warn('[mentaculus] db upgrade blocked by another connection');
  });
  const range = () => IDBKeyRange.bound([name], [name, Number.MAX_SAFE_INTEGER]);

  // The in-memory image (ADR-0096): the log as a chunk list — one record
  // per entry, no whole-log reallocation or clone per append. load()
  // concatenates once, at boot.
  let chunks = [];
  let memLen = 0;
  let nextKey = -1; // the seq for the next record (the magic lands at −1)
  let pending = []; // records queued for the durable echo
  let flushQueued = false;

  {
    const stored = await new Promise((resolve, reject) => {
      const r = db.transaction('frames').objectStore('frames').getAll(range());
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
    });
    chunks = stored.map((b) => new Uint8Array(b));
    memLen = chunks.reduce((a, c) => a + c.length, 0);
    nextKey = chunks.length - 1;
  }

  // The durable echo: drain the queue into one readwrite transaction (per
  // turn — the queue schedules on the microtask checkpoint, so a quiescent
  // batch's frame gets its own transaction while the boot burst coalesces;
  // decision 7's transactional-issued posture unchanged in kind).
  function flush() {
    flushQueued = false;
    const batch = pending.splice(0);
    if (!batch.length) return;
    const bytes = batch.reduce((a, r) => a + r.rec.length, 0);
    markAsync('idb.put', { bytes, log: memLen }, () =>
      new Promise((resolve, reject) => {
        const os = db.transaction('frames', 'readwrite').objectStore('frames');
        for (const r of batch) os.put(r.rec.buffer, [name, r.key]);
        os.transaction.oncomplete = () => resolve();
        os.transaction.onerror = () => reject(os.transaction.error);
        os.transaction.onabort = () => reject(os.transaction.error);
      }),
    ).catch((e) => console.error('[mentaculus] log persist failed:', e));
  }
  function scheduleFlush() {
    if (flushQueued) return;
    flushQueued = true;
    queueMicrotask(flush);
  }

  return {
    kind: 'idb-async',
    load() {
      const out = new Uint8Array(memLen);
      let off = 0;
      for (const rec of chunks) {
        out.set(rec, off);
        off += rec.length;
      }
      return out;
    },
    append(bytes) {
      // A standalone per-frame copy — the record value must outlive the
      // call, and the wasm-memory view readBytes returns must not be
      // trusted to stay stable anyway. O(frame), not O(log).
      const rec = new Uint8Array(bytes);
      const key = nextKey++;
      chunks.push(rec);
      memLen += rec.length;
      pending.push({ key, rec });
      scheduleFlush();
    },
    truncate(len) {
      if (memLen <= len) return;
      // The crash posture (parse_log's valid_len): keep every record fully
      // inside the valid prefix, drop the rest. Puts are atomic here, so
      // valid_len lands on a record boundary; the byte walk is the
      // conservative form. Queued records sit beyond the valid prefix by
      // construction and drop with the rest (truncate runs at session
      // start, before any append of the session — the drain is defensive).
      let off = 0;
      let cut = false;
      const kept = [];
      for (const rec of chunks) {
        if (!cut && off + rec.length <= len) {
          kept.push(rec);
          off += rec.length;
        } else {
          cut = true;
        }
      }
      chunks = kept;
      memLen = off;
      nextKey = kept.length - 1;
      pending.length = 0;
      // Kept keys are contiguous −1..kept.length−2; delete from the first
      // dropped key up.
      new Promise((resolve, reject) => {
        const os = db.transaction('frames', 'readwrite').objectStore('frames');
        os.delete(IDBKeyRange.bound([name, kept.length - 1], [name, Number.MAX_SAFE_INTEGER]));
        os.transaction.oncomplete = () => resolve();
        os.transaction.onerror = () => reject(os.transaction.error);
      }).catch((e) => console.error('[mentaculus] log truncate persist failed:', e));
    },
    clear() {
      chunks = [];
      memLen = 0;
      nextKey = -1;
      pending.length = 0; // records of the dead timeline must not land
      new Promise((resolve, reject) => {
        const os = db.transaction('frames', 'readwrite').objectStore('frames');
        os.delete(range());
        os.transaction.oncomplete = () => resolve();
        os.transaction.onerror = () => reject(os.transaction.error);
      }).catch((e) => console.error('[mentaculus] log clear failed:', e));
    },
  };
}

async function openStore(name) {
  if (HAS_SYNC_HANDLES) {
    try {
      return await openOpfs(name);
    } catch (e) {
      console.warn('[mentaculus] OPFS unavailable, falling back to IndexedDB:', e);
    }
  }
  return openIdb(name);
}

// ---------------------------------------------------------------------------
// the machine + the ports

let session = null;
let store = null;
let wasmMod = null;
let coreStamp = 0; // this module's build (unix seconds; build.rs) — shipped in every catch-up so a window can name a stale worker
let closing = false; // a restart was requested: this worker is draining toward close()
let booting = true; // the initial boot has not yet finished (success or error)
let resetting = false; // a reset is in flight: ignore duplicate reset/restart requests
let currentPhase = null; // the active boot/reset phase report for joining ports (null when no work is in flight)
let catchupJson = '[]';
let rootId = 0;
let bootError = null;
const ports = new Set();
// The wake timer (ADR-0231): armed only while a presented view subscribes
// (`ui.view.tick`), with the assembled interval the session reports after
// each render. The timer lives here, never inside the machine, and the
// goldens/reference driver never tick.
let tickTimer = null;
let tickArmMs = 0;

function disarmTick() {
  if (tickTimer !== null) {
    clearTimeout(tickTimer);
    tickTimer = null;
  }
  tickArmMs = 0;
}

function syncTickTimer() {
  if (!session || booting || resetting || closing) {
    disarmTick();
    return;
  }
  const want = session.tickMs() | 0;
  if (want === tickArmMs && (want === 0 || tickTimer !== null)) return;
  disarmTick();
  if (want <= 0) return;
  tickArmMs = want;
  tickTimer = setTimeout(() => {
    tickTimer = null;
    tickArmMs = 0;
    if (!session || booting || resetting || closing) return;
    try {
      const batch = markSync('wake', undefined, () =>
        session.wake(Math.floor(Date.now() / 1000)),
      );
      broadcast(batch);
    } catch (e) {
      console.error('[mentaculus] wake failed:', e);
      syncTickTimer();
    }
  }, want);
}

/// A zero-delay turn: lets a queued status post reach the windows (and lets
/// their text update paint) before a synchronous WASM call blocks this realm.
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

/// Report a boot/reset phase to every attached window. The worker keeps the
/// message so a port joining mid-boot receives the current phase instead of
/// a stale one; a phase report is browser-local shell bookkeeping, never a
/// message-log entry (ADR-0188).
function reportPhase(phase, label) {
  currentPhase = { type: 'status', phase, label };
  for (const port of ports) port.postMessage(currentPhase);
}

/// End the active phase (the session is up or the work failed): joining
/// ports get catch-up or the error, never a stale phase label.
function clearPhase() {
  currentPhase = null;
}

// The audio seam's exactly-once owner (ADR-0174): one window performs the
// sounds, because two windows playing the same clip is doubled audio (the
// one outward effect that does not converge). The owner is the first port
// attached; when it says goodbye (or a restart drains), ownership passes to
// the next live port and the payload memo is cleared so the new owner is
// sent bytes it has not decoded. With no window attached a play is dropped:
// the worker outlives its pages by design.
let audioOwner = null;
// Ports whose page said goodbye (`pagehide`). They stay in `ports` — a
// bfcache-restored page keeps its port and its delta stream — but they are
// never elected audio owner; any message from one marks it live again.
const gone = new Set();
// Content keys the current owner has **confirmed decoding** — fed by the
// window's `audio.have` acks, cleared on every handoff. An acknowledgement,
// never a delivery guess: a play dropped anywhere between the post and the
// decode (a muted or zero-volume mix, the autoplay hold's bound, an
// unplayable payload) leaves its key out of the memo, so the next play for
// that sound carries the bytes again instead of being silently stranded.
const audioSent = new Set();

function electAudioOwner() {
  audioOwner = [...ports].find((p) => !gone.has(p)) || null;
  audioSent.clear();
  if (!audioOwner) return;
  audioOwner.postMessage({ type: 'audio.owner' });
  // The new owner has no basis and no mix of its own (ADR-0183 decision 7):
  // ship the machine's current state with the election, so a reload, a new
  // tab, or a handoff starts refilling without waiting for a command.
  if (session) {
    try {
      postAudio(session.audioState());
    } catch (e) {
      console.warn('[mentaculus] audio state unavailable:', e);
    }
  }
}

/// The machine's play queue, drained at each batch boundary into the
/// out-of-band fan-out (ADR-0174). `ment_host_audio` calls this once per
/// batch with a JSON AudioBatch: the plays, each with its payload unless the
/// owner has acknowledged that content, plus the screen's resolved
/// volume/mute (which may arrive alone when no play changed — the mix is a
/// live bus, not a per-play multiplier).
function postAudio(json) {
  if (!audioOwner) return; // no window attached: the play is dropped
  let batch;
  try {
    batch = JSON.parse(json);
  } catch (e) {
    console.error('[mentaculus] audio batch is not JSON:', e);
    return;
  }
  if (!batch) return;
  const plays = (batch.plays || []).map((p) =>
    audioSent.has(p.key) ? { ...p, data: null } : p,
  );
  try {
    audioOwner.postMessage({
      type: 'audio',
      plays,
      stops: batch.stops || [],
      transport: batch.transport == null ? null : batch.transport,
      volume: batch.volume == null ? 1 : batch.volume,
      muted: batch.muted === true,
    });
  } catch (e) {
    // The owner's port died between the elect and the post: hand off and
    // let the next batch re-send payloads (the memo was cleared).
    console.warn('[mentaculus] audio owner vanished:', e);
    gone.add(audioOwner);
    electAudioOwner();
  }
}

/// The boot sources (ADR-0088, ADR-0230): `mnt/stdlib/*.mnt` and
/// `mnt/demo.mnt` are fetched from the serving origin at every session
/// creation — boot and reset alike — so an edited file lands on the next
/// reset with no rebuild. A failed fetch fails the boot loudly (no bundled
/// fallback): the sources are the served repo's live files, and booting
/// over a stale copy would be exactly the drift ADR-0088 refuses.
const STDLIB_FILES = ['core.mnt', 'db.mnt', 'ui.mnt', 'media.mnt', 'repl.mnt'];

async function fetchBootSources() {
  const fetchSource = async (path) => {
    const r = await fetch(path);
    if (!r.ok) throw new Error(`fetching ${path}: HTTP ${r.status}`);
    return r.text();
  };
  // Resolved against this worker script's own URL, not the origin root:
  // a project site (e.g. GitHub Pages at /<repo>/) serves the shell below
  // the domain root, where an absolute /mnt/... would miss. The served
  // layout must map mnt/ relative to worker.js (serve.py maps it onto the
  // repo's live mnt/).
  const paths = STDLIB_FILES.map((name) => `mnt/stdlib/${name}`);
  const [stdlibTexts, demoText] = await Promise.all([
    Promise.all(
      paths.map(async (rel) => ({
        path: rel,
        text: await fetchSource(new URL(rel, self.location)),
      })),
    ),
    fetchSource(new URL('mnt/demo.mnt', self.location)),
  ]);
  return {
    stdlib: stdlibTexts,
    demo: { path: 'mnt/demo.mnt', text: demoText },
  };
}

async function resetSession() {
  if (resetting || closing || booting) return;
  disarmTick();
  resetting = true;
  try {
    reportPhase('resetting', 'resetting session');
    await tick(); // let the label paint before the work starts
    reportPhase('fetching-sources', 'fetching sources');
    const sources = await fetchBootSources();
    await store.clear();
    reportPhase('replaying-log', 'loading stdlib/demo and replaying log');
    await tick(); // the synchronous session call can block this realm for seconds
    session = wasmMod.session(new Uint8Array(0), sources, /* dev */ false);
    catchupJson = session.messages();
    rootId = session.root();
    console.log(`[mentaculus] session reset (${store.kind})`);
    reportPhase('ready', 'ready');
    for (const port of ports) {
      port.postMessage({
        type: 'reset',
        stamp: coreStamp,
        root: rootId,
        plane: session.plane(),
        json: catchupJson,
        rects: session.rects(),
        sections: session.sections(),
        embeds: session.embeds(),
      });
    }
    clearPhase();
    resetting = false;
    syncTickTimer();
  } catch (e) {
    resetting = false;
    clearPhase();
    disarmTick();
    console.error('[mentaculus] reset failed:', e);
    const message = String(e && e.message ? e.message : e);
    for (const port of ports) port.postMessage({ type: 'error', message });
  }
}

async function boot() {
  reportPhase('opening-log', 'opening log');
  store = await openStore(MACHINE_NAME);
  reportPhase('loading-core', 'loading core');
  const mod = await MentaculusWasm.load('mentaculus_core.wasm', {
    // The substrate imports (src/web.rs's HostSink): synchronous where the
    // substrate is synchronous (OPFS), transactional-issued otherwise.
    ment_host_init: () => {
      store.append(MAGIC);
      return 0;
    },
    ment_host_append: (ptr, len) => {
      store.append(mod.readBytes(ptr, len));
      return 0;
    },
    ment_host_truncate: (validLen) => {
      store.truncate(validLen);
      return 0;
    },
    ment_host_panic: (ptr, len) => {
      console.error('[mentaculus panic]', mod.readStr(ptr, len));
    },
    ment_host_random: (ptr, len) => {
      // ids.rs's entropy seam: a raw (ptr, len) view — really (ptr, len)
      // this time (uuid's externref-shaped import is what the seam exists
      // to avoid).
      crypto.getRandomValues(new Uint8Array(mod.memory.buffer, ptr, len));
    },
    ment_host_now: () => Date.now(),
    ment_host_audio: (ptr, len) => {
      // The play queue's boundary (ADR-0174): one JSON AudioBatch per
      // batch, drained post-render. The worker is the only instantiation
      // that reaches this — the window's is a stub.
      postAudio(mod.readStr(ptr, len));
    },
  });
  wasmMod = mod;
  // The build stamp (build.rs's MENT_BUILD_STAMP): a stale SharedWorker
  // keeps running whatever module it loaded at spawn — across page reloads
  // while any other tab holds it — so the boot log names the module's
  // build, and an old stamp is a fact to read, not a mystery to debug.
  coreStamp = Number(mod.exports.ment_build_stamp());
  console.log(
    `[mentaculus] core built ${new Date(coreStamp * 1000).toISOString()}`,
  );
  reportPhase('fetching-sources', 'fetching sources');
  const sources = await fetchBootSources();
  reportPhase('replaying-log', 'loading stdlib/demo and replaying log');
  await tick(); // the synchronous session call can block this realm for seconds
  const logBytes = store.load();
  session = mod.session(logBytes, sources, /* dev */ false);
  catchupJson = session.messages();
  rootId = session.root();
  console.log(
    `[mentaculus] machine "${MACHINE_NAME}" up over ${store.kind} ` +
      `(${logBytes.length} log bytes, root section ${rootId})`,
  );
  booting = false;
  if (closing) return;
  reportPhase('ready', 'ready');
  clearPhase();
  syncTickTimer();
  ready();
}

function ready() {
  if (closing) return;
  for (const port of ports) sendCatchup(port);
}

/// Catch-up is the LIVE message log per connection (ADR-0051 decision 1) —
/// never a cached boot emission, which would strand every window that
/// connected after the first deltas.
function sendCatchup(port) {
  const json = session ? session.messages() : catchupJson;
  const plane = session ? session.plane() : 0n;
  const rects = session ? session.rects() : '[]';
  const sections = session ? session.sections() : '[]';
  const embeds = session ? session.embeds() : '[]';
  port.postMessage({
    type: 'catchup',
    stamp: coreStamp,
    root: rootId,
    plane,
    json,
    rects,
    sections,
    embeds,
  });
}

function broadcast(json) {
  // The rects table is the fresh presentation's (the session's shadow
  // applied this batch before it shipped), so the client's locator hook
  // always describes the paint the deltas produce.
  const rects = session ? session.rects() : '[]';
  // The embeds table rides the same freshness contract (ADR-0104): the
  // gesture engine pans the embed whose plane wins a press or a wheel.
  const embeds = session ? session.embeds() : '[]';
  // The sections table rides the same freshness contract too (ADR-0160):
  // the tag locator reads the paint the deltas produce.
  const sections = session ? session.sections() : '[]';
  // The timeline marks splice onto every fan-out: the window merges them
  // into window.__perf.wmarks (separate performance realms).
  const marks = wmarks.splice(0);
  for (const port of ports) port.postMessage({ type: 'deltas', json, rects, sections, embeds, marks });
  syncTickTimer();
}

onconnect = (e) => {
  const port = e.ports[0];
  if (closing) {
    // A join while this worker drains toward close(): the SharedWorker
    // constructor reuses a live worker by origin+name, so the reconnecting
    // client can land right back here. Greet it with the same goodbye so
    // its retry loop moves on instead of adopting a dying worker (the
    // close-and-dead-port race the retry contract exists for).
    port.postMessage({ type: 'restarting', stamp: coreStamp });
    return;
  }
  ports.add(port);
  if (!audioOwner) electAudioOwner();
  port.onmessage = (ev) => {
    try {
      handle(port, ev.data);
    } catch (err) {
      console.error('[mentaculus] message handling failed:', err);
    }
  };
  port.onmessageerror = (err) => console.error('[mentaculus] message error:', err);
  if (session && !resetting) {
    sendCatchup(port);
  } else if (bootError) {
    port.postMessage({ type: 'error', message: bootError + ' || ' + dbgLines.join(' ;; ') }); // TEMP DEBUG
  } else if (currentPhase) {
    // Still booting or resetting: teach the late joiner the current phase
    // immediately instead of leaving it on its initial label (ADR-0188).
    port.postMessage(currentPhase);
  } // else: still booting; ready() catches this port when the log is up
};

function handle(port, m) {
  gone.delete(port); // any message means the page is live again
  try {
    handleInner(port, m);
  } catch (e) {
    // Worker consoles don't surface in every headless harness — ship the
    // error to the port so the page can show it.
    const message = String(e && e.message ? e.message : e);
    console.error('[mentaculus] handle failed:', message);
    port.postMessage({ type: 'error', message });
  }
}

function handleInner(port, m) {
  if (m.type === 'events') {
    // Deliver to quiescence, render once (ADR-0054 decision 4) — the batch
    // contract lives in ment_deliver_batch. The returned deltas fan out to
    // every window, so all displays converge.
    const batch = markSync('deliverBatch', undefined, () => session.deliverBatch(m.json));
    broadcast(batch);
  } else if (m.type === 'resize') {
    broadcast(markSync('resize', undefined, () => session.resize(m.w, m.h)));
  } else if (m.type === 'toggle') {
    // The external layer toggle (ADR-0076): the shell's inspector chord.
    // The typed command executes machinery-side and the deltas fan out to
    // every window — the state is the transaction, never the browser.
    broadcast(session.layerToggle(m.layer | 0));
  } else if (m.type === 'spring') {
    // The spring-loaded select (ADR-0084): the shell's held-Control chord.
    // The same posture — the typed commands execute machinery-side, the
    // deltas fan out, every window's rings come and go together.
    broadcast(session.springSelect(m.on ? 1 : 0));
  } else if (m.type === 'refill') {
    // The audio owner's window request (ADR-0183): plan the stored
    // transport's raw frame window and answer through the ordinary audio
    // batch. Only the owner drives the mix; a non-owner's request is
    // ignored. The export drains env.ment_host_audio, so the answer is the
    // next targeted {type:'audio'} message and no reply channel exists.
    if (!session || audioOwner !== port) return;
    const status = session.refill({ from: m.from | 0, to: m.to | 0, epoch: m.epoch | 0 });
    if (status) console.log('[mentaculus] refill:', status);
  } else if (m.type === 'audio.have') {
    // The owner decoded these content keys: memoize them, so later plays
    // for them carry no payload. Fed by acknowledgement only (see
    // audioSent) — the worker never assumes a delivery it did not see land.
    for (const key of m.keys || []) audioSent.add(key);
  } else if (m.type === 'audio.forget') {
    // The owner evicted decoded buffers (its bounded memo): forget the
    // payload memo too, so the next play for those keys carries bytes
    // again.
    for (const key of m.keys || []) audioSent.delete(key);
  } else if (m.type === 'bye') {
    // A window is going away (pagehide). If it owned the audio, hand the
    // sounds to the next live window so a closing tab does not silence the
    // machine; the port stays for a bfcache restore but is never elected
    // while it is gone.
    gone.add(port);
    if (audioOwner === port) electAudioOwner();
  } else if (m.type === 'reset') {
    // Duplicate resets in flight are ignored (controls also disable in the
    // shell), and a reset before the first boot lands is not a session to
    // clear yet.
    if (booting || resetting || closing || !store || !wasmMod) return;
    resetSession();
  } else if (m.type === 'restart') {
    // The restart-worker affordance (the stale-worker remedy): the worker
    // replaces itself — the substrate is untouched, so the fresh spawn
    // replays the same log. Every window, told first, drops its cache and
    // reconnects on a short timer; the retry contract converges because a
    // join while this worker still drains is greeted with another
    // `restarting` (the onconnect guard). The deferral lets the goodbye
    // fan out and the durable echo drain before close() discards the task
    // queue; where a browser does not honor close(), the outcome is the
    // same a beat later — every client has dropped its port by then, and
    // the machine dies with the last port (decision 6).
    if (closing || resetting) return; // one close at a time; let a reset land first
    console.log('[mentaculus] restart requested — closing for a fresh spawn');
    closing = true;
    disarmTick();
    clearPhase();
    for (const port of ports) port.postMessage({ type: 'status', phase: 'restarting', label: 'restarting worker' });
    for (const port of ports) port.postMessage({ type: 'restarting', stamp: coreStamp });
    setTimeout(() => close(), 100);
  } else {
    console.warn('[mentaculus] unknown message type:', m.type);
  }
}

boot().catch((e) => {
  booting = false;
  clearPhase();
  bootError = String(e && e.message ? e.message : e) + ' || ' + dbgLines.join(' ;; '); // TEMP DEBUG
  console.error('[mentaculus] boot failed:', e);
  if (closing) return;
  for (const port of ports) port.postMessage({ type: 'error', message: bootError });
});
