// The Mentaculus display window (ADR-0051 decision 1's client half): a
// thin compositor over protocol messages. The window's state is the
// reproducible cache of the message log (ADR-0010) — it applies catch-up +
// delta batches to its own WASM compositor (the same Rust rasterizer the
// goldens pin) and paints; its only other inputs are the browser's pointer
// and keyboard events, routed through the compositor (ADR-0052's
// capture-or-nothing scan, the grab, focus) and shipped to the machine as
// wire events. Nothing else is browser-local except the caret's blink phase
// (ADR-0053).

'use strict';

const SCALE = 3; // must match the worker's paint scale (it rides the messages too)

const canvas = document.getElementById('screen');
const ctx = canvas.getContext('2d');
const statusEl = document.getElementById('status');

const worker = new SharedWorker('worker.js');

let mod = null;
let comp = null;
let root = 0;
let painted = false;
let deltaCount = 0;

async function ensureCompositor() {
  if (comp) return;
  mod = await MentaculusWasm.load('mentaculus_core.wasm', {
    // The window never appends to the substrate (the worker owns the log)
    // and runs no machine — the imports exist in the module, so they exist
    // here as stubs.
    ment_host_init: () => 0,
    ment_host_append: () => 0,
    ment_host_truncate: () => 0,
    ment_host_panic: (ptr, len) => console.error('[compositor panic]', mod.readStr(ptr, len)),
    ment_host_random: () => {},
    ment_host_now: () => Date.now(),
  });
  comp = mod.compositor();
}

function applyBatch(json) {
  const batch = JSON.parse(json);
  if (batch.msgs && batch.msgs.length) {
    comp.apply(JSON.stringify(batch.msgs));
  }
  for (const line of batch.logs || []) {
    console.log('[mentaculus]', line.trimEnd());
  }
  paint();
}

function paint() {
  if (!comp) return;
  const w = comp.sectionW(root);
  const h = comp.sectionH(root);
  if (!w || !h) return;
  canvas.width = Math.round(w * SCALE);
  canvas.height = Math.round(h * SCALE);
  const pixels = comp.paint(w, h, SCALE);
  if (!pixels.length) return;
  const img = new ImageData(
    new Uint8ClampedArray(pixels.buffer, pixels.byteOffset, pixels.length),
    canvas.width,
    canvas.height,
  );
  ctx.putImageData(img, 0, 0);
  if (!painted) {
    painted = true;
    statusEl.textContent = 'live';
    window.__mentaculusReady = true; // the harness's readiness probe
  }
}

worker.port.onmessage = async (ev) => {
  const m = ev.data;
  if (m.type === 'catchup') {
    try {
      await ensureCompositor();
      root = m.root; // u64 across the ABI — BigInt in, BigInt out
      comp.applyLog(m.json);
      for (const w of JSON.parse(comp.warnings())) console.warn('[compositor]', w);
      paint();
      sessionUp = true;
      reportViewport();
    } catch (err) {
      statusEl.textContent = 'render failed';
      console.error(err);
    }
  } else if (m.type === 'deltas') {
    try {
      await ensureCompositor();
      applyBatch(m.json);
      deltaCount++;
      window.__mentaculusDeltas = deltaCount;
    } catch (err) {
      console.error(err);
    }
  } else if (m.type === 'error') {
    statusEl.textContent = 'boot failed';
    console.error('[mentaculus]', m.message);
  }
};

// ---- input: browser events → routed wire events ---------------------------

function toLogical(e) {
  const rect = canvas.getBoundingClientRect();
  const x = ((e.clientX - rect.left) * canvas.width) / rect.width / SCALE;
  const y = ((e.clientY - rect.top) * canvas.height) / rect.height / SCALE;
  return [x, y];
}

function flushEvents() {
  const json = comp.takeEvents();
  if (json && json !== '[]') {
    window.__eventsSent = (window.__eventsSent || 0) + JSON.parse(json).length;
    worker.port.postMessage({ type: 'events', json });
  }
}

canvas.addEventListener('pointerdown', (e) => {
  if (!comp) return;
  const [x, y] = toLogical(e);
  comp.pointerDown(x, y);
  canvas.setPointerCapture(e.pointerId);
  flushEvents();
});
canvas.addEventListener('pointermove', (e) => {
  if (!comp) return;
  const [x, y] = toLogical(e);
  comp.pointerMove(x, y);
  flushEvents();
});
canvas.addEventListener('pointerup', (e) => {
  if (!comp) return;
  const [x, y] = toLogical(e);
  comp.pointerUp(x, y);
  flushEvents();
});

// W3C KeyboardEvent.key names, lowercased for the named keys (ADR-0052/0053's
// convention: the key text is the key-name string — "a", "backspace",
// "arrow_left"; shift arrives as the uppercase text). Unhandled keys drop.
const KEY_NAMES = {
  Backspace: 'backspace',
  Delete: 'delete',
  ArrowLeft: 'arrow_left',
  ArrowRight: 'arrow_right',
  ArrowUp: 'arrow_up',
  ArrowDown: 'arrow_down',
  Escape: 'escape',
  Enter: 'enter',
  Tab: 'tab',
};

document.addEventListener('keydown', (e) => {
  if (!comp) return;
  // Browser chords stay browser-local (undo, reload, dev tools); shift alone
  // is not a chord — it rides as the text's case plus the mod set.
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const text = e.key.length === 1 ? e.key : KEY_NAMES[e.key];
  if (!text) return;
  e.preventDefault();
  const mask =
    (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0);
  comp.key(text, mask);
  flushEvents();
});

// The viewport: the screen's size is database state (screen.size), updated
// by the resize command — the environment's boundary-internal write — so the
// reproducible cache carries it. Logical pixels, floored from the window box.
let sessionUp = false;
function reportViewport() {
  if (!sessionUp) return;
  const w = Math.max(160, Math.floor((window.innerWidth - 32) / SCALE));
  const h = Math.max(120, Math.floor((window.innerHeight - 96) / SCALE));
  worker.port.postMessage({ type: 'resize', w, h });
}
window.addEventListener('resize', reportViewport);
