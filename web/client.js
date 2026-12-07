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

const PAINT_SCALE = 2;

const canvas = document.getElementById('screen');
const ctx = canvas.getContext('2d');
const statusEl = document.getElementById('status');

const worker = new SharedWorker('worker.js');

// The repaint-perf workstream's timeline (the window side of the browser
// reproduction): `pmarks` are this realm's paint spans (paint() per call,
// its putImageData sub-span, the drag-ghost frames); `wmarks` merge in the
// worker's spliced queue from every deltas message (separate performance
// realms, one table). Probes read the table; nothing else does.
window.__perf = { pmarks: [], wmarks: [] };
function pmark(name, ms, extra) {
  window.__perf.pmarks.push({ name, ms, ...(extra || {}) });
}

let mod = null;
let comp = null;
let root = 0;
let plane = 0n; // the board plane's section id — the pan gesture's anchor
let painted = false;
let deltaCount = 0;
// The scratch ImageData behind the incremental blits (ADR-0097): full
// framebuffer size, reallocated only when the canvas dimensions change —
// each paint copies only the dirty rects' rows into it and putImageData's
// those rects (the dirty-rectangle form) onto the canvas.
let scratch = null;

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

// The pure-local move and resize gestures' browser-local state (ADR-0061,
// ADR-0074): the feedback is the ghost form — the content stays put, and
// either the 1-logical-pixel outline of the frame's bounding box (browse:
// the chrome grip) or the select-mode ring itself follows the pointer
// (paint-time-only, no machine events, no log frames). The release commits
// once: the compositor's pointerUp emits ui.event.moved (the drag frame's
// new position) or ui.event.resized (the ring's new rect), and the
// authoritative render lands the content where the ghost sat. Repaints
// coalesce to animation frames — pointermove outruns the display, and the
// compositor coalesces machine moves the same way. commitPending mirrors
// the pan's: the ghost survives until the commit's batch lands, so the
// morph appears exactly where the ghost sat, never snapping back.
const drag = {
  active: false,
  frame: 0, // the outline ghost's section (browse mode)
  ring: 0, // the ring ghost's section (select mode, ADR-0074)
  resize: null, // the press's edge bands when this drag resizes
  startRect: null, // the ghosted ring's scene rect at the press
  startX: 0,
  startY: 0,
  dx: 0,
  dy: 0,
  repaint: 0, // the pending animation-frame paint
  commitPending: false,
};

// The spring-loaded select's browser-local state (ADR-0084): whether the
// Control chord is currently held. Held-modifier state is input state — the
// ADR-0076 chord posture still owns the semantics (the browser posts the
// chord's message, the typed commands hold/release execute machinery-side,
// every window converges) — the flag only dedupes auto-repeat and guards
// the release, and window blur drops a stuck modifier.
let springHeld = false;
function setSpring(on) {
  if (springHeld === on) return;
  springHeld = on;
  worker.port.postMessage({ type: 'spring', on: on ? 1 : 0 });
}

// The select-mode ring's stroke and the commit's floor (ADR-0074): the
// same machinery constants the compositor's commit and the runtime's
// inset run — the preview must land where the release will (the pan
// pre-clamp precedent).
const RING_STROKE = 4;
const RING_MIN = 1 + 2 * RING_STROKE;

function ringRect(id) {
  return [comp.sectionX(id), comp.sectionY(id), comp.sectionW(id), comp.sectionH(id)];
}

// The press's bands within the ring: a side band names one moving edge, a
// corner band two — the same classification the commit runs compositor-side.
function resizeEdges(px, py, r) {
  return {
    left: px < r[0] + RING_STROKE,
    right: px >= r[0] + r[2] - RING_STROKE,
    top: py < r[1] + RING_STROKE,
    bottom: py >= r[1] + r[3] - RING_STROKE,
  };
}

// The snapped, floored rect: the anchored edges stay exact, the moving
// edges round to whole numbers (drag positioning quantizes to the pixel
// grid), and no edge crosses its opposite past the 1×1 frame floor.
function resizeRect(edges, r, dx, dy) {
  let x1 = r[0];
  let x2 = r[0] + r[2];
  let y1 = r[1];
  let y2 = r[1] + r[3];
  if (edges.left) x1 = Math.round(r[0] + dx);
  if (edges.right) x2 = Math.round(r[0] + r[2] + dx);
  if (edges.top) y1 = Math.round(r[1] + dy);
  if (edges.bottom) y2 = Math.round(r[1] + r[3] + dy);
  if (x2 - x1 < RING_MIN) {
    if (edges.right) x2 = x1 + RING_MIN;
    else x1 = x2 - RING_MIN;
  }
  if (y2 - y1 < RING_MIN) {
    if (edges.bottom) y2 = y1 + RING_MIN;
    else y1 = y2 - RING_MIN;
  }
  return [x1, y1, x2 - x1, y2 - y1];
}

function paintGhost() {
  if (drag.ring) {
    // The ring ghost (ADR-0074): the ring slides with a move drag or
    // stretches with a resize, the content landing at the commit render.
    const [x, y, w, h] = drag.resize
      ? resizeRect(drag.resize, drag.startRect, drag.dx, drag.dy)
      : [
          drag.startRect[0] + Math.round(drag.dx),
          drag.startRect[1] + Math.round(drag.dy),
          drag.startRect[2],
          drag.startRect[3],
        ];
    comp.setGestureRect(drag.ring, x, y, w, h);
  } else {
    comp.paintOutline(drag.frame, drag.dx, drag.dy);
  }
  paint();
}

function scheduleGhost() {
  if (drag.repaint) return; // one paint per animation frame
  drag.repaint = requestAnimationFrame(() => {
    drag.repaint = 0;
    if (drag.active && comp) paintGhost();
  });
}

function clearGhost() {
  if (drag.repaint) {
    cancelAnimationFrame(drag.repaint);
    drag.repaint = 0;
  }
  // A late batch's clear must not touch a live gesture: a previous drag's
  // commit can land after the next press has begun (the machine render is
  // slow), and wiping the fields here kills the new ghost mid-drag — and
  // with it, every later frame (the ghost seam's id crosses the wasm ABI
  // as u64/BigInt; the cleared 0 throws, uncaught in the rAF). A spurious
  // clear (both ids already zero) likewise has nothing to un-paint.
  if (drag.active || (!drag.ring && !drag.frame)) return;
  if (drag.ring) comp.setGestureRect(drag.ring, 0, 0, 0, 0);
  else comp.paintOutline(drag.frame, 0, 0);
  drag.frame = 0;
  drag.ring = 0;
  drag.resize = null;
  drag.startRect = null;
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
  const t0 = performance.now();
  const w = comp.sectionW(root);
  const h = comp.sectionH(root);
  if (!w || !h) return;
  const fw = Math.round(w * PAINT_SCALE);
  const fh = Math.round(h * PAINT_SCALE);
  // Only reassign on an actual dimension change: the assignment clears
  // (and reallocates) the canvas backing store, and the incremental paint
  // below updates the rest in place (ADR-0097).
  if (canvas.width !== fw || canvas.height !== fh) {
    canvas.width = fw;
    canvas.height = fh;
  }
  const rasterT0 = performance.now();
  const delta = comp.paintDelta(w, h, PAINT_SCALE);
  const rasterMs = performance.now() - rasterT0;
  // Header: rect count, framebuffer dims, then the device rects, then the
  // rect-major row-packed pixels (web.rs's ment_compositor_paint_delta).
  const dv = new DataView(delta.buffer, delta.byteOffset, delta.byteLength);
  const rects = dv.getUint32(0, true);
  if (!rects) {
    // Nothing changed: no blit at all. The display state is already on
    // the canvas — the mark keeps the probe's timeline honest.
    pmark('paint', performance.now() - t0, {
      rasterMs,
      blitMs: 0,
      rects: 0,
      px: 0,
      w: canvas.width,
      h: canvas.height,
      ghost: drag.active,
    });
    return;
  }
  const fbw = dv.getUint32(4, true);
  const fbh = dv.getUint32(8, true);
  if (!scratch || scratch.width !== fbw || scratch.height !== fbh) {
    scratch = new ImageData(fbw, fbh);
  }
  canvas.style.width = `${w * PAINT_SCALE}px`;
  canvas.style.height = `${h * PAINT_SCALE}px`;
  const blitT0 = performance.now();
  let off = 12 + 16 * rects;
  let px = 0;
  for (let i = 0; i < rects; i++) {
    const x0 = dv.getInt32(12 + 16 * i, true);
    const y0 = dv.getInt32(16 + 16 * i, true);
    const x1 = dv.getInt32(20 + 16 * i, true);
    const y1 = dv.getInt32(24 + 16 * i, true);
    const rw = x1 - x0;
    for (let row = y0; row < y1; row++) {
      const src = delta.subarray(off, off + rw * 4);
      off += rw * 4;
      scratch.data.set(src, (row * fbw + x0) * 4);
    }
    px += rw * (y1 - y0);
    ctx.putImageData(scratch, 0, 0, x0, y0, rw, y1 - y0);
  }
  const blitMs = performance.now() - blitT0;
  pmark('paint', performance.now() - t0, {
    rasterMs,
    blitMs,
    rects,
    px,
    w: fbw,
    h: fbh,
    ghost: drag.active, // a pure-local gesture's per-rAF feedback paint
  });
  if (!painted) {
    painted = true;
    statusEl.textContent = 'live';
    window.__mentaculusReady = true; // the harness's readiness probe
  }
}

worker.port.onmessage = async (ev) => {
  const m = ev.data;
  if (m.marks) window.__perf.wmarks.push(...m.marks);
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
    drag.ring = 0;
    drag.resize = null;
    drag.startRect = null;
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

canvas.addEventListener('contextmenu', (e) => e.preventDefault()); // ctrl+click selects, macOS's menu stays down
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
    // in, so a press over a view section drags the morph). Select mode
    // pairs a resize ring with every managed frame — the ring, when
    // present, is the ghost; browse mode ghosts the 1px outline.
    const frame = comp.moveDragFrame(hit);
    if (frame) {
      const ring = comp.ringFrame(frame);
      drag.active = true;
      drag.startX = x;
      drag.startY = y;
      if (ring) {
        drag.ring = ring;
        drag.startRect = ringRect(ring);
      } else {
        drag.frame = frame;
      }
    } else {
      // A resize press: the ring itself grabbed (ADR-0074) — the grabber's
      // own capture of ui.event.resized names the ring, the drag frame the
      // walk returns is the ring itself. The press's bands name the moving
      // edges; the preview mirrors the commit's arithmetic.
      const ring = comp.resizeFrame(hit);
      if (ring) {
        drag.active = true;
        drag.ring = ring;
        drag.startX = x;
        drag.startY = y;
        drag.startRect = ringRect(ring);
        drag.resize = resizeEdges(x, y, drag.startRect);
      }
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
  // The move and resize gestures' provisional feedback: the ghost follows
  // the raw pointer delta — all browser-local, the machine sees nothing
  // until the release commits. Select mode ghosts the ring (the commit's
  // snap-and-floor arithmetic mirrored here, so the ghost always previews
  // the exact whole-number destination); browse mode ghosts the outline.
  // Hit-testing ignores the ghost (it is not a section), so the routing
  // truth never wobbles; repaints coalesce to animation frames because
  // pointermove outruns the display.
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
    // ui.event.moved (the drag frame's new position) or ui.event.resized
    // (the ring's new rect, ADR-0074), zero-delta suppressed. The ghost
    // holds until the commit's authoritative render lands.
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
  // The spring-select chord (ADR-0084): hold Control and select mode
  // stands for the gesture's duration — the rings, the press-select, and
  // the move/resize gestures all follow the mode attr the chord's commands
  // wrote; release restores browse. Intercepted before the key forwarding
  // like the layer chords (a bare Control press is not text); auto-repeat
  // dedupes through the held flag. The layer chords below still work
  // while held — their Control keydown springs open for their duration,
  // which is harmless: nothing selects without a pointer press.
  if (e.key === 'Control' && !e.altKey && !e.metaKey) {
    e.preventDefault();
    setSpring(true);
    return;
  }
  // The layer chords (ADR-0076): the shell's external toggle — the way
  // back when chrome (the inspector) is hidden, which by definition cannot
  // be an in-scene affordance. Browser-local input routing, the resize
  // precedent: no browser state, the transaction is the state, every
  // window converges on the broadcast. Intercepted before the key
  // forwarding so a focused view never sees them.
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key === 'i') {
    e.preventDefault();
    worker.port.postMessage({ type: 'toggle', layer: 1 }); // chrome
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key === 'b') {
    e.preventDefault();
    worker.port.postMessage({ type: 'toggle', layer: 0 }); // board
    return;
  }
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

// The chord's release half: Control up closes the spring (a no-op when the
// mode instance standing was set by hand — the marker decides). Window
// blur releases too: a modifier swallowed by an alt-tab never sees its
// keyup, and a stuck spring would pin select mode.
document.addEventListener('keyup', (e) => {
  if (e.key === 'Control') setSpring(false);
});
window.addEventListener('blur', () => setSpring(false));

// The viewport: the screen's size is database state (ui.screen.size), updated
// by the resize command — the environment's boundary-internal write — so the
// reproducible cache carries it. Logical pixels, floored from the window box.
let sessionUp = false;
function reportViewport() {
  if (!sessionUp) return;
  const w = Math.max(160, Math.floor((window.innerWidth - 32) / PAINT_SCALE));
  const h = Math.max(120, Math.floor((window.innerHeight - 96) / PAINT_SCALE));
  worker.port.postMessage({ type: 'resize', w, h });
}
window.addEventListener('resize', reportViewport);
