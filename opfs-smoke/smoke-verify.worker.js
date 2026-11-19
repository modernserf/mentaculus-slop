// The verifier for the OPFS flush smoke test — a fresh dedicated worker
// playing the role of the post-kill reload. On engines with sync access
// handles it opens a fresh one on the same file (which is only possible
// if the killed context's handle was actually released — a leaked handle
// surfaces here); on engines without the API (Safari, iOS WebKit) it
// verifies the IndexedDB fallback binding instead. Either way it replays
// the log, applies FrameLog::open's crash posture (truncate a torn
// tail; report corruption loudly, unrepaired), appends one continuation
// frame to prove the log is still usable, and hands the raw bytes back
// for download/inspection.
'use strict';
importScripts('smoke-format.js', 'idb-log.js');

const LOG_NAME = 'smoke.mntlog';
let fileHandle = null;
let pendingHandleResolve = null;

function post(msg) {
  self.postMessage(msg);
}

// Every stage posts a progress step; the page logs them, so a stall is
// visible as the last step reached instead of a frozen "verifying…".
function progress(step) {
  post({ type: 'progress', step });
}

// An async onmessage that throws dies as an unhandled rejection —
// invisible to the page (worker onerror does NOT fire for it) and to
// the console. Report instead of vanishing.
self.addEventListener('unhandledrejection', (ev) => {
  const r = ev.reason;
  post({
    type: 'result',
    result: {
      status: 'error',
      detail: 'unhandled rejection in the verify worker: ' + (r ? r.stack || r.message || String(r) : 'unknown'),
      crcSelfTest: typeof MntFormat !== 'undefined' ? MntFormat.crc32SelfTest() : false,
    },
  });
  ev.preventDefault();
});

async function ensureFileHandle() {
  if (fileHandle) return;
  progress('reading the OPFS root');
  try {
    const root = await navigator.storage.getDirectory();
    fileHandle = await root.getFileHandle(LOG_NAME, { create: false });
    progress('OPFS file handle acquired');
  } catch (e) {
    // NotFoundError means no log yet (nothing was ever written); anything
    // else (e.g. the root is unreachable from this context) asks the page
    // for the handle — NotFoundError also propagates honestly.
    if (e.name === 'NotFoundError') throw e;
    progress('OPFS root unavailable here (' + e.name + ') — asking the page for the handle');
    post({ type: 'need-handle' });
    const handed = await new Promise((resolve) => (pendingHandleResolve = resolve));
    fileHandle = handed;
    progress('file handle handed over by the page');
  }
}

async function verify(pref, hintSource) {
  if (pref === 'idb') {
    const reason = hintSource === 'last-write' ? 'following the last write' : 'forced by operator';
    progress('IndexedDB binding — ' + reason);
    return verifyIdb(reason);
  }
  if (pref === 'opfs') {
    return verifyOpfs(pref);
  }
  return verifyAuto();
}

// The operator forced OPFS: no IDB detours — a failure is reported as-is.
async function verifyOpfs(pref) {
  await ensureFileHandle();
  if (typeof fileHandle.createSyncAccessHandle !== 'function') {
    return {
      status: 'error',
      binding: 'opfs-sync',
      detail: 'OPFS binding forced but createSyncAccessHandle is not exposed on the file handle in this context',
      crcSelfTest: MntFormat.crc32SelfTest(),
    };
  }
  return verifyOpfsOnce();
}

// Auto: follow the writer's binding via the page's hint when the two
// worker realms disagree about the API surface (they can — e.g. a
// browser exposing sync access handles in dedicated workers only), and
// belt-and-braces: if OPFS holds nothing meaningful, check IDB before
// concluding, so a stale stray file never masks a healthy log.
async function verifyAuto() {
  let opfsResult;
  try {
    await ensureFileHandle();
    opfsResult = await verifyOpfsOnce();
  } catch (e) {
    if (e.name === 'NotFoundError') {
      opfsResult = { status: 'no-log', binding: 'opfs-sync', detail: 'no OPFS file exists' };
    } else {
      opfsResult = { status: 'error', binding: 'opfs-sync', detail: 'OPFS read failed: ' + e.name + ': ' + e.message };
    }
  }
  const meaningless = opfsResult.status === 'no-log' || opfsResult.status === 'bad-magic' || opfsResult.status === 'empty';
  if (meaningless && IdbLog.available()) {
    const idbResult = await verifyIdb('auto: the OPFS read came back ' + opfsResult.status);
    if (idbResult.status !== 'no-log') {
      idbResult.crossNote = 'the OPFS file held nothing meaningful (' + opfsResult.status + (opfsResult.status === 'bad-magic' ? ' — stray state from an earlier run; Reset clears it' : '') + '); the writer ran on the IndexedDB binding, and this is its log';
      return idbResult;
    }
  }
  return opfsResult;
}

async function verifyOpfsOnce() {
  if (typeof fileHandle.createSyncAccessHandle !== 'function') {
    return {
      status: 'error',
      binding: 'opfs-sync',
      detail: 'createSyncAccessHandle is not exposed on the file handle in this context',
      crcSelfTest: MntFormat.crc32SelfTest(),
    };
  }
  let sync;
  try {
    progress('opening a fresh sync access handle');
    sync = await fileHandle.createSyncAccessHandle();
  } catch (e) {
    progress('handle open failed (' + e.name + ') — checking the IndexedDB binding');
    if (IdbLog.available()) {
      const idbResult = await verifyIdb('createSyncAccessHandle failed: ' + e.name + ' ' + e.message);
      if (idbResult.status !== 'no-log') return idbResult;
      // no IDB log either — the handle-busy report is the more telling one
    }
    return {
      status: 'handle-busy',
      detail: e.name + ': ' + e.message,
      binding: 'opfs-sync',
      note: 'a live context still holds the file (writer alive, another tab open, or — if the writer is confirmed dead — a handle the browser failed to release, which is itself a FAIL)',
      crcSelfTest: MntFormat.crc32SelfTest(),
    };
  }
  try {
    progress('sync handle open — reading the log');
    const size = sync.getSize();
    const bytes = new Uint8Array(size);
    if (size > 0) {
      const n = sync.read(bytes, { at: 0 });
      if (n !== size) throw new Error('short read: ' + n + ' of ' + size);
    }
    const parsed = MntFormat.parseLog(bytes);
    let truncated = null;
    if (parsed.status === 'torn') {
      sync.truncate(parsed.endPos);
      truncated = { from: size, to: parsed.endPos };
    }
    // A 0-byte file gets its magic restored before anything appends —
    // writing the continuation at endPos (8) of an empty file would
    // otherwise leave a zero-filled gap that reads as bad-magic next time.
    let magicRestored = false;
    if (parsed.status === 'empty') {
      sync.write(MntFormat.MAGIC, { at: 0 });
      sync.flush();
      magicRestored = true;
    }
    let continuation = null;
    if (parsed.status !== 'corrupt' && parsed.status !== 'bad-magic') {
      const seq = parsed.frames.length;
      const frame = MntFormat.encodeFrame(seq);
      sync.write(frame, { at: parsed.endPos });
      sync.flush();
      continuation = { seq, bytes: frame.length, end: parsed.endPos + frame.length };
    }
    progress('posture applied: ' + parsed.status + ', ' + parsed.frames.length + ' frames');
    return {
      ...parsed,
      binding: 'opfs-sync',
      magicRestored,
      truncated,
      continuation,
      crcSelfTest: MntFormat.crc32SelfTest(),
      raw: bytes.buffer.slice(0), // post-truncate bytes for download
      endSize: sync.getSize(),
    };
  } finally {
    sync.close(); // the verifier is a one-shot; release for the next context
  }
}

// The decision-7 fallback: same bytes, same posture, IDB transactions.
// There is no handle to leak and no unflushed state — a killed context
// either committed its transaction or did not.
async function verifyIdb(reason) {
  if (!IdbLog.available()) {
    return {
      status: 'error',
      detail: 'no binding: ' + reason + ', and no IndexedDB here',
      crcSelfTest: MntFormat.crc32SelfTest(),
    };
  }
  progress('IndexedDB: opening the store');
  let bytes = await IdbLog.getBytes();
  progress(bytes ? 'IndexedDB: read ' + bytes.length + 'B of log' : 'IndexedDB: store empty');
  if (!bytes) {
    return { status: 'no-log', binding: 'idb', detail: 'no log in the IndexedDB store yet', crcSelfTest: MntFormat.crc32SelfTest() };
  }
  const parsed = MntFormat.parseLog(bytes);
  let truncated = null;
  if (parsed.status === 'torn') {
    bytes = bytes.slice(0, parsed.endPos);
    truncated = { from: parsed.size, to: parsed.endPos };
    await IdbLog.putBytes(bytes);
  }
  let continuation = null;
  let raw = bytes;
  if (parsed.status !== 'corrupt' && parsed.status !== 'bad-magic') {
    const seq = parsed.frames.length;
    const frame = MntFormat.encodeFrame(seq);
    const merged = new Uint8Array(bytes.length + frame.length);
    merged.set(bytes, 0);
    merged.set(frame, bytes.length);
    raw = merged;
    await IdbLog.putBytes(merged);
    continuation = { seq, bytes: frame.length, end: merged.length };
  }
  return {
    ...parsed,
    binding: 'idb',
    bindingReason: reason,
    truncated,
    continuation,
    crcSelfTest: MntFormat.crc32SelfTest(),
    raw: raw.slice().buffer, // post-truncate bytes for download
    endSize: raw.length,
  };
}

// Deliberately non-async: a rejection anywhere must be caught and
// posted as a result, never left to die silently.
self.onmessage = (ev) => {
  const { cmd, binding: pref, hintSource } = ev.data || {};
  if (cmd === 'verify') {
    verify(pref, hintSource)
      .then((result) => post({ type: 'result', result }))
      .catch((e) => {
        // NotFoundError on the OPFS path may simply mean the writer ran
        // on the IDB binding (no OPFS file was ever created) — try IDB
        // before giving up. This fallback is itself wrapped: a throw here
        // would otherwise hang the page as an unhandled rejection.
        const report = (result) => post({ type: 'result', result });
        try {
          const notFound = e && e.name === 'NotFoundError';
          if (notFound && IdbLog.available()) {
            verifyIdb('no OPFS file (' + (e.message || e.name) + ')').then(report, (e2) =>
              report({
                status: 'error',
                detail: 'OPFS read failed (' + e.name + '), then the IndexedDB read failed too: ' + (e2 ? e2.name + ': ' + e2.message : String(e2)),
                crcSelfTest: MntFormat.crc32SelfTest(),
              }),
            );
            return;
          }
          report({
            status: notFound ? 'no-log' : 'error',
            detail: e ? e.name + ': ' + e.message : String(e),
            crcSelfTest: MntFormat.crc32SelfTest(),
          });
        } catch (e2) {
          report({
            status: 'error',
            detail: 'verification failed twice — ' + (e ? e.name : String(e)) + ', then ' + (e2 ? e2.name + ': ' + e2.message : String(e2)),
            crcSelfTest: false,
          });
        }
      });
  } else if (cmd === 'give-handle') {
    if (pendingHandleResolve) {
      pendingHandleResolve(ev.data.handle);
      pendingHandleResolve = null;
    }
  }
};
