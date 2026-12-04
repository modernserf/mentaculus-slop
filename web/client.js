// The Mentaculus display window (ADR-0051 decision 1's client half): a
// thin compositor over protocol messages. The window's state is the
// reproducible cache of the message log (ADR-0010) — it applies catch-up +
// delta batches to its own WASM compositor (the same Rust rasterizer the
// goldens pin) and paints; its only other inputs are the browser's pointer
// and keyboard events, routed through the compositor (ADR-0052's
// capture-or-nothing scan, the grab, focus) and shipped to the machine as
// wire events. The browser-local states are exactly the protocol's
// carve-outs: the routed-event backlog (ADR-0052 gesture state), the
// caret's blink phase (ADR-0053), and the provisional pan (ADR-0055 — the
// pure-local scroll gesture paints the board plane translated until its
// commit's authoritative render lands).

'use strict';

// The rasterizer zooms by an integer — device pixels per logical pixel in
// the framebuffer (the paint seam's scale parameter is a u32). The display
// downsamples the framebuffer 2:1, so the on-screen scaling factor is half
// of the previous straight 3× render: PAINT_SCALE / 2 = 1.5.
const PAINT_SCALE = 3;
const DISPLAY_SCALE = PAINT_SCALE / 2;

const canvas = document.getElementById('screen');
const ctx = canvas.getContext('2d');
const statusEl = document.getElementById('status');

const worker = new SharedWorker('worker.js');

let mod = null;
let comp = null;
let root = 0;
let plane = 0n; // the board plane's section id — the pan gesture's anchor
let painted = false;
let deltaCount = 0;

// The pure-local pan gesture's browser-local state (ADR-0055 decision 6):
// provisional feedback while dragging or wheeling, one semantic commit
// (the absolute new origin) when it settles. The machine clamps again at
// commit time, so a stale extent cannot strand the origin.
const pan = {
  dragging: false,
  startX: 0,
  startY: 0,
  lastX: 0,
  lastY: 0,
  lastTarget: null,
  // The swipe's anchor: the committed origin at the first tick; each tick
  // accumulates onto the running (clamped) target. Trackpad momentum deltas
  // shrink toward zero as the finger lifts, so anchoring per tick on the
  // committed origin would make the final target — and the commit — the
  // original position: the bounce.
  wheelBase: null,
  wheelTimer: null,
  commitPending: false,
};

// The pure-local move gesture's browser-local state (ADR-0061): the drag
// feedback is the outline form — the content stays put, and a 1-logical-
// pixel outline of the frame's bounding box follows the pointer
// (paint-time-only, no machine events, no log frames). The release commits
// once: the compositor's pointerUp emits ui.event.moved (the drag frame's
// new position) and the authoritative render lands the morph where the
// outline sat. Repaints coalesce to animation frames — pointermove
// outruns the display, and the compositor coalesces machine moves the
// same way. commitPending mirrors the pan's: the outline survives until
// the commit's batch lands, so the morph appears exactly where the
// outline sat, never snapping back.
const drag = {
  active: false,
  frame: 0,
  startX: 0,
  startY: 0,
  dx: 0,
  dy: 0,
  repaint: 0, // the pending animation-frame paint
  commitPending: false,
};

function paintGhost(dx, dy) {
  comp.paintOutline(drag.frame, dx, dy);
  paint();
}

function scheduleGhost() {
  if (drag.repaint) return; // one paint per animation frame
  drag.repaint = requestAnimationFrame(() => {
    drag.repaint = 0;
    if (drag.active && comp) paintGhost(drag.dx, drag.dy);
  });
}

function clearGhost() {
  if (drag.repaint) {
    cancelAnimationFrame(drag.repaint);
    drag.repaint = 0;
  }
  comp.paintOutline(drag.frame, 0, 0);
  drag.frame = 0;
}

/// The authoritative viewport origin, read from the scene: the plane sits
/// at −ui.screen.origin, and the scene is truth — a pan committed by any
/// window is every window's reading.
function sceneOrigin() {
  return { x: -comp.sectionX(plane), y: -comp.sectionY(plane) };
}

/// Page-semantics clamp: origin ∈ [0, max(0, extent − viewport)] per axis —
/// the same arithmetic `pan_screen` runs at commit time.
function clampTarget(ox, oy) {
  const ew = comp.sectionW(plane);
  const eh = comp.sectionH(plane);
  const vw = comp.sectionW(root);
  const vh = comp.sectionH(root);
  return [
    Math.min(Math.max(ox, 0), Math.max(0, ew - vw)),
    Math.min(Math.max(oy, 0), Math.max(0, eh - vh)),
  ];
}

/// Provisional feedback: paint the plane translated by (origin − target).
/// Hit-testing ignores the offset; the next authoritative paint replaces
/// it (drag-ghost precedent — the scene description is truth).
function paintProvisional(target) {
  const origin = sceneOrigin();
  comp.paintPan(plane, origin.x - target[0], origin.y - target[1]);
  paint();
}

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
  // A scroll commit's authoritative render landed: drop the provisional
  // pan and let the scene speak. A move commit's render clears the drag
  // ghost the same way. Unrelated batches (another window's typing) leave
  // an in-flight drag's feedback alone.
  if (pan.commitPending) {
    pan.commitPending = false;
    pan.wheelBase = null; // the next swipe anchors on the new scene
    if (plane) comp.paintPan(plane, 0, 0);
  }
  if (drag.commitPending) {
    drag.commitPending = false;
    clearGhost();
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
  canvas.width = Math.round(w * PAINT_SCALE);
  canvas.height = Math.round(h * PAINT_SCALE);
  const pixels = comp.paint(w, h, PAINT_SCALE);
  if (!pixels.length) return;
  // The 2:1 display downsample: the backing store stays the 3× rasterizer
  // output; the CSS size halves it onto the screen.
  canvas.style.width = `${Math.round(w * DISPLAY_SCALE)}px`;
  canvas.style.height = `${Math.round(h * DISPLAY_SCALE)}px`;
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
  if (m.type === 'reset') {
    // The worker re-booted over a cleared substrate: this window's cache
    // is the old log's state, so drop the compositor (the reconciler ids
    // restart) and catch up on the fresh timeline. Gesture state goes too.
    comp = null;
    plane = 0n;
    pan.dragging = false;
    pan.commitPending = false;
    pan.wheelBase = null;
    clearTimeout(pan.wheelTimer);
    drag.active = false;
    drag.commitPending = false;
    drag.frame = 0;
    if (drag.repaint) {
      cancelAnimationFrame(drag.repaint);
      drag.repaint = 0;
    }
  }
  if (m.type === 'catchup' || m.type === 'reset') {
    try {
      await ensureCompositor();
      root = m.root; // u64 across the ABI — BigInt in, BigInt out
      plane = m.plane || 0n; // the board plane (0 = no board presented)
      comp.applyLog(m.json);
      for (const w of JSON.parse(comp.warnings())) console.warn('[compositor]', w);
      paint();
      // The locator hook (testing.md): the morph frames' rects,
      // canvas-relative — the test driver clicks by ident, not geometry.
      window.__mentaculusRects = JSON.parse(m.rects || '[]');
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
      if (m.rects) window.__mentaculusRects = JSON.parse(m.rects);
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
  const x = ((e.clientX - rect.left) * canvas.width) / rect.width / PAINT_SCALE;
  const y = ((e.clientY - rect.top) * canvas.height) / rect.height / PAINT_SCALE;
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
  // The routing result is the gesture engine's input: the plane winning a
  // press begins a pure-local pan drag (ADR-0055 decision 6); a section
  // that captures ui.event.moved begins a pure-local move drag (ADR-0061)
  // — the grabber-exact opt-in, the frame's union never carries it.
  const hit = comp.pointerDown(x, y);
  pan.wheelBase = null; // a press is a fresh gesture domain
  if (plane && hit === plane) {
    pan.dragging = true;
    pan.startX = x;
    pan.startY = y;
  } else if (hit) {
    // The move gesture's opt-in, generalized (ADR-0070 decision 4): the
    // grabber capturing ui.event.moved (the grip — grabber-exact, ADR-0061)
    // or its drag frame capturing it (select mode opts plane-child frames
    // in, so a press over a view section drags the morph).
    const frame = comp.moveDragFrame(hit);
    if (frame) {
      drag.active = true;
      drag.frame = frame;
      drag.startX = x;
      drag.startY = y;
    }
  }
  canvas.setPointerCapture(e.pointerId);
  flushEvents();
});
canvas.addEventListener('pointermove', (e) => {
  if (!comp) return;
  const [x, y] = toLogical(e);
  if (pan.dragging) {
    const origin = sceneOrigin();
    paintProvisional(clampTarget(origin.x + (x - pan.startX), origin.y + (y - pan.startY)));
  }
  // The move gesture's provisional feedback: the outline follows the raw
  // pointer delta — all browser-local, the machine sees nothing until the
  // release commits. The compositor rounds the outline to the pixel grid
  // (the same snap the release's moved commit applies), so the ghost
  // always previews the exact whole-number destination. Hit-testing
  // ignores the outline (it is not a section), so the routing truth never
  // wobbles; repaints coalesce to animation frames because pointermove
  // outruns the display.
  if (drag.active) {
    drag.dx = x - drag.startX;
    drag.dy = y - drag.startY;
    scheduleGhost();
  }
  comp.pointerMove(x, y);
  flushEvents();
});
canvas.addEventListener('pointerup', (e) => {
  if (!comp) return;
  const [x, y] = toLogical(e);
  if (pan.dragging) {
    // The drag settles: one semantic commit — the absolute new origin,
    // pre-clamped to match the provisional feedback (the machine clamps
    // again; see pan_screen).
    pan.dragging = false;
    const origin = sceneOrigin();
    const target = clampTarget(origin.x + (x - pan.startX), origin.y + (y - pan.startY));
    comp.scrollCommit(x, y, target[0], target[1], plane);
    pan.commitPending = true;
  }
  if (drag.active) {
    // The release commits through pointerUp: the compositor emits one
    // ui.event.moved (the drag frame's new position, zero-delta
    // suppressed) to the grabber. The ghost holds until the commit's
    // authoritative render lands.
    drag.active = false;
    drag.commitPending = true;
  }
  comp.pointerUp(x, y);
  flushEvents();
});

// Wheel: provisional pan per tick, commit on settle — discrete ticks
// accumulate browser-locally, one semantic event lands (ADR-0010's
// pure-local tier; the commit is pre-clamped, the machine clamps again).
canvas.addEventListener(
  'wheel',
  (e) => {
    if (!comp || !plane) return;
    e.preventDefault();
    const [x, y] = toLogical(e);
    const line = e.deltaMode === 1 ? 16 : 1;
    // Ticks accumulate onto the running target: the anchor is the committed
    // origin at the swipe's first tick, then the clamped target itself
    // (stored {x, y} — sceneOrigin's shape — so the next tick reads it
    // cleanly; clampTarget speaks arrays).
    const base = pan.wheelBase ?? sceneOrigin();
    const target = clampTarget(base.x + e.deltaX * line, base.y + e.deltaY * line);
    if (!Number.isFinite(target[0]) || !Number.isFinite(target[1])) {
      pan.wheelBase = null; // corrupted anchor: re-arc on the next tick
      return;
    }
    pan.wheelBase = { x: target[0], y: target[1] };
    pan.lastX = x;
    pan.lastY = y;
    pan.lastTarget = target;
    paintProvisional(target);
    clearTimeout(pan.wheelTimer);
    pan.wheelTimer = setTimeout(() => {
      if (!comp || pan.dragging || !pan.lastTarget) return;
      // The plane as fallback: a wheel past the plane's extent (dead space —
      // the extent is the content box, the scroll surface the viewport)
      // still scrolls; an overlay that captures the wildcard still blocks
      // (the hit-test finds it, the fallback never fires).
      comp.scrollCommit(pan.lastX, pan.lastY, pan.lastTarget[0], pan.lastTarget[1], plane);
      pan.commitPending = true;
      flushEvents();
    }, 150);
  },
  { passive: false },
);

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

// The viewport: the screen's size is database state (ui.screen.size), updated
// by the resize command — the environment's boundary-internal write — so the
// reproducible cache carries it. Logical pixels, floored from the window box.
let sessionUp = false;
function reportViewport() {
  if (!sessionUp) return;
  const w = Math.max(160, Math.floor((window.innerWidth - 32) / DISPLAY_SCALE));
  const h = Math.max(120, Math.floor((window.innerHeight - 96) / DISPLAY_SCALE));
  worker.port.postMessage({ type: 'resize', w, h });
}
window.addEventListener('resize', reportViewport);
