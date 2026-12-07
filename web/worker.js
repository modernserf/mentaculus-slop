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
// flushes synchronously; the IndexedDB path issues its transactional put —
// decision 7's documented weakening to the substrate's semantics), truncate
// for the torn-tail posture (the Rust parse dictates the valid length).

'use strict';

const MACHINE_NAME = 'default';
const MAGIC = new Uint8Array([0x4d, 0x4e, 0x54, 0x4c, 0x4f, 0x47, 0x01, 0x00]); // "MNTLOG\x01\x00"

// The repaint-perf workstream's timeline marks: the worker side of the
// browser reproduction (WORKSTREAM.md plan step 1). Every timed span —
// a deliverBatch, a substrate append, an idb re-put — lands here as
// {name, ms, bytes?}; each deltas broadcast splices the queue onto the
// message so the window's `window.__perf` table has the whole timeline
// (worker and window realms have separate performance timelines). The
// overhead is two Date.now()-class reads per span — noise against the
// 100 ms+ spans it measures.
const wmarks = [];
function markSync(name, bytes, fn) {
  const t0 = performance.now();
  try {
    return fn();
  } finally {
    const ms = performance.now() - t0;
    wmarks.push({ name, ms, ...(bytes !== undefined ? { bytes } : {}) });
    // Long spans surface immediately — a blocked worker means the queued
    // broadcasts (with their marks) are stuck behind it.
    if (ms > 1000) console.warn(`[perf] ${name}: ${(ms / 1000).toFixed(1)} s`);
  }
}
async function markAsync(name, bytes, fn) {
  const t0 = performance.now();
  try {
    return await fn();
  } finally {
    wmarks.push({ name, ms: performance.now() - t0, ...(bytes !== undefined ? { bytes } : {}) });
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

async function openIdb(name) {
  const db = await new Promise((resolve, reject) => {
    const req = indexedDB.open('mentaculus', 1);
    req.onupgradeneeded = () => req.result.createObjectStore('logs');
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  const get = (key) =>
    new Promise((resolve, reject) => {
      const r = db.transaction('logs').objectStore('logs').get(key);
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
    });
  const put = (key, value) =>
    new Promise((resolve, reject) => {
      const r = db
        .transaction('logs', 'readwrite')
        .objectStore('logs')
        .put(value, key);
      r.onsuccess = () => resolve();
      r.onerror = () => reject(r.error);
    });
  const del = (key) =>
    new Promise((resolve, reject) => {
      const r = db
        .transaction('logs', 'readwrite')
        .objectStore('logs')
        .delete(key);
      r.onsuccess = () => resolve();
      r.onerror = () => reject(r.error);
    });

  // The in-memory image: the substrate's authoritative bytes (the WASM
  // commit path appends synchronously; the IndexedDB put is the durable
  // echo, transactional per append).
  let mem = null;
  const stored = await get(name);
  if (stored) mem = new Uint8Array(stored);

  return {
    kind: 'idb-async',
    load() {
      return mem || new Uint8Array(0);
    },
    append(bytes) {
      // The machine's ment_host_init owns the log magic — appends are plain
      // (a frame appended without a prior init fails the next load loudly,
      // BadMagic, which is the correct verdict for that machine state).
      const base = mem || new Uint8Array(0);
      const next = new Uint8Array(base.length + bytes.length);
      next.set(base);
      next.set(bytes, base.length);
      mem = next;
      const total = next.length;
      // The durable echo is the idb binding's whole-log re-put — the O(log)
      // per-commit cost the workstream's substrate suspect names. Measured
      // separately from the copy above.
      markAsync('idb.put', total, () => put(name, mem.slice().buffer)).catch((e) =>
        console.error('[mentaculus] log persist failed:', e),
      );
    },
    truncate(len) {
      if (mem && mem.length > len) {
        mem = mem.slice(0, len);
        put(name, mem.slice().buffer).catch((e) =>
          console.error('[mentaculus] log truncate persist failed:', e),
        );
      }
    },
    clear() {
      mem = null;
      del(name).catch((e) => console.error('[mentaculus] log clear failed:', e));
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
let catchupJson = '[]';
let rootId = 0;
let bootError = null;
const ports = new Set();

/// The boot sources (ADR-0088): docs/glossary.mnt and docs/demo.mnt are
/// fetched from the serving origin at every session creation — boot and
/// reset alike — so an edited file lands on the next reset with no
/// rebuild. A failed fetch fails the boot loudly (no bundled fallback):
/// the sources are the served repo's live files, and booting over a stale
/// copy would be exactly the drift ADR-0088 refuses.
async function fetchBootSources() {
  const fetchSource = async (path) => {
    const r = await fetch(path);
    if (!r.ok) throw new Error(`fetching ${path}: HTTP ${r.status}`);
    return r.text();
  };
  const [glossary, demo] = await Promise.all([
    fetchSource('/docs/glossary.mnt'),
    fetchSource('/docs/demo.mnt'),
  ]);
  return { glossary, demo };
}

async function resetSession() {
  try {
    const sources = await fetchBootSources();
    await store.clear();
    session = wasmMod.session(new Uint8Array(0), sources.glossary, sources.demo, /* dev */ false);
    catchupJson = session.messages();
    rootId = session.root();
    console.log(`[mentaculus] session reset (${store.kind})`);
    for (const port of ports) {
      port.postMessage({
        type: 'reset',
        root: rootId,
        plane: session.plane(),
        json: catchupJson,
        rects: session.rects(),
      });
    }
  } catch (e) {
    console.error('[mentaculus] reset failed:', e);
    const message = String(e && e.message ? e.message : e);
    for (const port of ports) port.postMessage({ type: 'error', message });
  }
}

async function boot() {
  store = await openStore(MACHINE_NAME);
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
  });
  wasmMod = mod;
  const sources = await fetchBootSources();
  const logBytes = store.load();
  session = mod.session(logBytes, sources.glossary, sources.demo, /* dev */ false);
  catchupJson = session.messages();
  rootId = session.root();
  console.log(
    `[mentaculus] machine "${MACHINE_NAME}" up over ${store.kind} ` +
      `(${logBytes.length} log bytes, root section ${rootId})`,
  );
  ready();
}

function ready() {
  for (const port of ports) sendCatchup(port);
}

/// Catch-up is the LIVE message log per connection (ADR-0051 decision 1) —
/// never a cached boot emission, which would strand every window that
/// connected after the first deltas.
function sendCatchup(port) {
  const json = session ? session.messages() : catchupJson;
  const plane = session ? session.plane() : 0n;
  const rects = session ? session.rects() : '[]';
  port.postMessage({ type: 'catchup', root: rootId, plane, json, rects });
}

function broadcast(json) {
  // The rects table is the fresh presentation's (the session's shadow
  // applied this batch before it shipped), so the client's locator hook
  // always describes the paint the deltas produce.
  const rects = session ? session.rects() : '[]';
  // The timeline marks splice onto every fan-out: the window merges them
  // into window.__perf.wmarks (separate performance realms).
  const marks = wmarks.splice(0);
  for (const port of ports) port.postMessage({ type: 'deltas', json, rects, marks });
}

onconnect = (e) => {
  const port = e.ports[0];
  ports.add(port);
  port.onmessage = (ev) => {
    try {
      handle(port, ev.data);
    } catch (err) {
      console.error('[mentaculus] message handling failed:', err);
    }
  };
  port.onmessageerror = (err) => console.error('[mentaculus] message error:', err);
  if (session) {
    sendCatchup(port);
  } else if (bootError) {
    port.postMessage({ type: 'error', message: bootError });
  } // else: still booting; ready() catches this port when the log is up
};

function handle(port, m) {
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
  } else if (m.type === 'reset') {
    resetSession();
  } else {
    console.warn('[mentaculus] unknown message type:', m.type);
  }
}

boot().catch((e) => {
  bootError = String(e && e.message ? e.message : e);
  console.error('[mentaculus] boot failed:', e);
  for (const port of ports) port.postMessage({ type: 'error', message: bootError });
});
