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
const statusText = document.getElementById('status-text');
const bootOverlay = document.getElementById('boot-overlay');
const bootOverlayText = document.getElementById('boot-overlay-text');
const controlButtons = [...document.querySelectorAll('#reset, #restart')];

// The browser-local shell status state (ADR-0188): a closed phase token plus
// its human label, an error that replaces the phase line, and whether the
// canvas currently holds the live frame. It touches no Mentaculus state; it
// only merges into the live/stale verdict once a catch-up has painted.
let statusPhase = null; // { token, label }
let statusError = null; // string shown in place of the phase / verdict
let resetInFlight = false; // the current transition started from reset (error wording)
let reconnectTimer = 0; // one reconnect hop at a time across restart greetings

// The SharedWorker connection is replaceable: the worker can close itself
// for a fresh module (the restart-worker affordance), and every window
// reconnects by constructing a new SharedWorker — the close-and-reopen-
// the-window dance, in place. The substrate is untouched by a restart, so
// the fresh worker's catch-up is the same log replayed.
let worker = null;
let workerStamp = 0; // the connected worker's build (unix seconds; its catch-up ships it)
function connect() {
  worker = new SharedWorker('worker.js');
  worker.port.onmessage = onWorkerMessage;
}
connect();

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
let coreStamp = 0; // the loaded module's build (unix seconds; build.rs)
let root = 0;
let plane = 0n; // the board plane's section id — the pan gesture's anchor
// The presented embeds (ADR-0104): nested plane id → {w, h}, the window
// frame's size — the embed pan arithmetic's interior. JSON numbers keyed
// by Number (the ids are small reconciler sequences; the compositor hands
// BigInt section ids across the ABI).
let embeds = new Map();
// The embed window's border inset (ADR-0104): the machinery's
// EMBED_BORDER — the nested plane sits inset − viewport in the frame, the
// same constant the `ui.board` chrome draws to.
const EMBED_BORDER = 1;
let painted = false;
let frameCurrent = false; // the canvas holds the current catch-up's painted frame
let deltaCount = 0;
// The scratch ImageData behind the incremental blits (ADR-0097): full
// framebuffer size, reallocated only when the canvas dimensions change —
// each paint copies only the dirty rects' rows into it and putImageData's
// those rects (the dirty-rectangle form) onto the canvas.
let scratch = null;

// The pure-local pan gesture's browser-local state (ADR-0055 decision 6,
// generalized by ADR-0104): provisional feedback while dragging or
// wheeling, one semantic commit (the absolute new origin) when it settles.
// The anchor is the plane the gesture pans — the board plane (the screen)
// or a nested embed plane (that embed's viewport). The machine clamps
// again at commit time, so a stale extent cannot strand the origin.
const pan = {
  dragging: false,
  anchor: 0n, // the plane being panned: the board plane or a nested plane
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

// The standard morph-scroll wheel gesture's browser-local state (ADR-0279):
// provisional content translation per tick, one ui.event.scrolled(offset)
// commit on settle. Parallel to the pan state; the anchor is the armed
// scrolling section and the offset is in its content space.
const morphScroll = {
  anchor: 0n,
  base: null,
  target: null,
  lastX: 0,
  lastY: 0,
  timer: null,
  commitPending: false,
  // Content drag-to-scroll (ADR-0318): a modifier/middle-button drag over
  // an armed section; mirrors the wheel accumulation with a immediate
  // release commit.
  dragging: false,
  startX: 0,
  startY: 0,
  maxX: 0,
  maxY: 0,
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
  frame: 0, // the outline ghost's section (legacy grabber-exact moved without a ring)
  ring: 0, // the ring ghost's section (windowed morphs, ADR-0074)
  bar: 0, // the window bar ghosting with the ring (ADR-0250)
  barRect: null, // the bar's scene rect at a move press
  tear: 0, // the outline ghost's stamped section — the tear-off drag (ADR-0141)
  slider: 0, // the thumb section a slide drag ghosts (ADR-0176)
  thumb: 0, // the machinery scroll thumb a scrub drag ghosts (ADR-0317)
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
// The marquee band is active for one empty-plane press in marquee mode
// (ADR-0314): browser-local gesture state, like the pan.
let marqueeActive = false;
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
const BAR_HEIGHT = 16; // the machinery window bar's height (ADR-0250)

function ringRect(id) {
  return [comp.sectionX(id), comp.sectionY(id), comp.sectionW(id), comp.sectionH(id)];
}

function barRect(id) {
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
    // The bar ghosts with the ring (ADR-0250): translated with a move,
    // placed above the resized frame top and narrowed to the new frame
    // width on a resize.
    if (drag.bar) {
      if (drag.resize) {
        const fx = x + RING_STROKE;
        const fy = y + RING_STROKE;
        const fw = Math.max(0, w - 2 * RING_STROKE);
        comp.setGestureRect(drag.bar, fx, fy - BAR_HEIGHT, fw, BAR_HEIGHT);
      } else if (drag.barRect) {
        comp.setGestureRect(
          drag.bar,
          drag.barRect[0] + Math.round(drag.dx),
          drag.barRect[1] + Math.round(drag.dy),
          drag.barRect[2],
          drag.barRect[3],
        );
      }
    }
  } else if (drag.tear) {
    // The tear-off ghost (ADR-0141, ADR-0278): the compositor paints the
    // outline at the spawn rect (the resolved policy size), anchored around
    // the press point so the pointer holds the same fractional grip — the
    // content the release spawns. Hit-testing ignores it, like every ghost:
    // routing never wobbles.
    comp.paintOutline(drag.tear, drag.dx, drag.dy);
  } else if (drag.slider) {
    // The slide ghost (ADR-0176): the compositor already moved the thumb
    // through the gesture-rect channel at the press and every move — the
    // client owns no arithmetic, only the repaint (the mapping's second
    // direction lives compositor-side, the in-language walk its first).
  } else if (drag.thumb) {
    // The scroll-thumb scrub ghost (ADR-0317): the compositor updated the
    // target content translation and the thumb ghost on every move.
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
  if (drag.active || (!drag.ring && !drag.frame && !drag.tear && !drag.slider && !drag.thumb)) return;
  if (drag.ring) comp.setGestureRect(drag.ring, 0, 0, 0, 0);
  else if (drag.frame) comp.paintOutline(drag.frame, 0, 0);
  // A tear-off outline accepts a zero offset (the grown ghost shows at the
  // grab), so clear it with the non-finite poison the compositor treats as
  // a clear for every outline.
  else if (drag.tear) comp.paintOutline(drag.tear, NaN, NaN);
  else if (drag.slider) comp.setGestureRect(drag.slider, 0, 0, 0, 0);
  else if (drag.thumb) comp.clearScrollThumb(drag.thumb);
  if (drag.bar) comp.setGestureRect(drag.bar, 0, 0, 0, 0);
  drag.frame = 0;
  drag.ring = 0;
  drag.bar = 0;
  drag.barRect = null;
  drag.tear = 0;
  drag.slider = 0;
  drag.thumb = 0;
  drag.resize = null;
  drag.startRect = null;
}

/// The authoritative pan origin, read from the scene (ADR-0055, ADR-0104):
/// the board plane sits at −ui.screen.origin; a nested plane at inset −
/// ui.board.viewport. The scene is truth — a pan committed by any window
/// is every window's reading.
function panOrigin(anchor) {
  if (anchor === plane) return { x: -comp.sectionX(plane), y: -comp.sectionY(plane) };
  return { x: EMBED_BORDER - comp.sectionX(anchor), y: EMBED_BORDER - comp.sectionY(anchor) };
}

/// Page-semantics clamp: origin ∈ [0, max(0, extent − viewport)] per axis
/// — the same arithmetic `pan_screen`/`pan_embed` run at commit time. The
/// plane section's size already includes the interactive scroll slack (half
/// the viewport / frame interior, ADR-0258), so the pre-clamp agrees with
/// the machine for free. The screen's viewport is the root; an embed's is
/// the window frame inset by the border on every side (the interior).
function clampTarget(anchor, ox, oy) {
  const ew = comp.sectionW(anchor);
  const eh = comp.sectionH(anchor);
  let vw;
  let vh;
  if (anchor === plane) {
    vw = comp.sectionW(root);
    vh = comp.sectionH(root);
  } else {
    const frame = embeds.get(Number(anchor));
    vw = (frame ? frame.w : 0) - 2 * EMBED_BORDER;
    vh = (frame ? frame.h : 0) - 2 * EMBED_BORDER;
  }
  return [
    Math.min(Math.max(ox, 0), Math.max(0, ew - vw)),
    Math.min(Math.max(oy, 0), Math.max(0, eh - vh)),
  ];
}

/// The line-quantization mirror (ADR-0321): shared arithmetic with
/// `ui.morph.scroll.line` and the Rust driver/compositor.
function quantizeScroll(offset, lh) {
  if (!(offset > 0) || !(lh > 0)) return Math.max(0, offset);
  const k = Math.floor((offset - 3) / lh + 0.5);
  return k < 1 ? 0 : 3 + k * lh;
}

function clampScrollTarget(id, x, y) {
  const maxX = Math.max(0, comp.scrollExtentW(id) - comp.sectionW(id));
  const maxY = Math.max(0, comp.scrollExtentH(id) - comp.sectionH(id));
  let nx = Math.min(Math.max(x, 0), maxX);
  let ny = Math.min(Math.max(y, 0), maxY);
  const lh = comp.scrollSnap(id);
  if (lh > 0) ny = Math.min(Math.max(quantizeScroll(ny, lh), 0), maxY);
  return { x: nx, y: ny, maxX, maxY };
}

/// Provisional feedback: paint the anchor's subtree translated by
/// (origin − target). Hit-testing ignores the offset; the next
/// authoritative paint replaces it (drag-ghost precedent — the scene
/// description is truth).
function paintProvisional(anchor, target) {
  const origin = panOrigin(anchor);
  comp.paintPan(anchor, origin.x - target[0], origin.y - target[1]);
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
    // The audio seam is the worker's (ADR-0174): the window instantiation
    // runs no machine, so its import exists as a stub.
    ment_host_audio: () => {},
  });
  comp = mod.compositor();
  // The build stamp in the status line: the worker ships its own in the
  // catch-up, and the two stamps disagree exactly when a rebuilt core is
  // running under a stale worker — updateStatus names the verdict.
  coreStamp = Number(mod.exports.ment_build_stamp());
  updateStatus();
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
    if (pan.anchor) comp.paintPan(pan.anchor, 0, 0);
    pan.anchor = 0n;
  }
  if (morphScroll.commitPending) {
    morphScroll.commitPending = false;
    morphScroll.dragging = false;
    morphScroll.base = null;
    morphScroll.target = null;
    if (morphScroll.anchor) comp.paintScroll(morphScroll.anchor, 0, 0);
    morphScroll.anchor = 0n;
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
  updatePlayhead();
  updateStepPhase();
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
    scheduleStepFrame();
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
  // The frame is authoritative now: clear the boot phase/overlay and merge
  // into the live/stale verdict. Readiness stays first-paint-gated (ADR-0188).
  const newlyLive = !frameCurrent;
  frameCurrent = true;
  if (newlyLive) {
    const firstPaint = !painted;
    painted = true;
    statusPhase = null;
    statusError = null;
    renderStatus();
    if (firstPaint) window.__mentaculusReady = true; // the harness's readiness probe
  }
  scheduleStepFrame();
}

/// The client's reproducible cache plus its browser-local gesture state,
/// dropped wholesale when the worker side starts a timeline this window has
/// no cache of (a reset) or closes itself for a fresh module (a restart —
/// the reconciler ids restart in both cases, so the compositor goes; the
/// next catch-up rebuilds it from the fresh log). The wasm module stays:
/// each realm fetched its own copy (no-store), and recompiling it per
/// reset buys nothing.
function dropClient() {
  comp = null;
  frameCurrent = false;
  sessionUp = false;
  transport = null;
  nextFrom = 0;
  stopTransportLoop();
  if (stepRaf) {
    cancelAnimationFrame(stepRaf);
    stepRaf = 0;
  }
  cancelVoices();
  plane = 0n;
  embeds = new Map();
  pan.dragging = false;
  pan.anchor = 0n;
  pan.commitPending = false;
  pan.wheelBase = null;
  clearTimeout(pan.wheelTimer);
  morphScroll.anchor = 0n;
  morphScroll.base = null;
  morphScroll.target = null;
  morphScroll.commitPending = false;
  morphScroll.dragging = false;
  clearTimeout(morphScroll.timer);
  marqueeActive = false;
  drag.active = false;
  drag.commitPending = false;
  drag.frame = 0;
  drag.ring = 0;
  drag.tear = 0;
  drag.slider = 0;
  drag.thumb = 0;
  drag.resize = null;
  drag.startRect = null;
  if (drag.repaint) {
    cancelAnimationFrame(drag.repaint);
    drag.repaint = 0;
  }
  renderStatus();
}

async function onWorkerMessage(ev) {
  const m = ev.data;
  if (m.marks) window.__perf.wmarks.push(...m.marks);
  if (m.type === 'status') {
    // The worker's boot/reset phase report (ADR-0188): a closed token plus
    // its human label. It can arrive while the worker is blocked in WASM —
    // the post was queued before the synchronous call.
    if (m.phase === 'resetting') resetInFlight = true;
    showPhase(m.phase, m.label || m.phase);
    return;
  }
  if (m.type === 'audio.owner') {
    // This window is the machine's one audio performer (ADR-0174).
    audioOwner = true;
    return;
  }
  if (m.type === 'audio') {
    onAudio(m);
    return;
  }
  if (m.type === 'restarting') {
    // The worker closed itself for a fresh module (the restart-worker
    // affordance): drop the client cache and reconnect — a fresh module
    // fetch (no-store) picks up the new core, and the fresh worker's
    // catch-up is a full replay into the fresh compositor. The substrate
    // is untouched, so the replay is the same log: nothing is lost.
    //
    // The reconnect is a retry, not a single hop: the SharedWorker
    // constructor reuses a live worker by origin+name, so a hop that lands
    // while the dying worker still drains joins IT (its deferred close()
    // then strands the port — the dead-port race). A closing worker greets
    // every join with another `restarting` (worker.js's onconnect guard),
    // so the loop converges on the first worker that catches up silently.
    resetInFlight = false;
    showPhase('restarting', 'restarting worker');
    dropClient();
    if (!reconnectTimer) {
      reconnectTimer = setTimeout(() => {
        reconnectTimer = 0;
        showPhase('connecting', 'connecting worker');
        connect();
      }, 100);
    }
    return;
  }
  if (m.type === 'reset') {
    // The worker re-booted over a cleared substrate: this window's cache
    // is the old log's state — drop it and catch up on the fresh timeline.
    resetInFlight = true;
    statusError = null;
    dropClient();
  }
  if (m.type === 'catchup' || m.type === 'reset') {
    try {
      workerStamp = m.stamp || 0; // the connected worker's build — the stale-worker verdict's input
      window.__mentaculusCatchups = (window.__mentaculusCatchups || 0) + 1; // the probes' catch-up counter
      statusError = null;
      resetInFlight = false;
      showPhase('compiling-core', 'compiling display core');
      await yieldToPaint();
      await ensureCompositor();
      root = m.root; // u64 across the ABI — BigInt in, BigInt out
      plane = m.plane || 0n; // the board plane (0 = no board presented)
      embeds = new Map((JSON.parse(m.embeds || '[]')).map((e) => [e.plane, e]));
      showPhase('replaying-scene', 'replaying scene');
      await yieldToPaint();
      comp.applyLog(m.json);
      for (const w of JSON.parse(comp.warnings())) console.warn('[compositor]', w);
      showPhase('painting', 'painting');
      await yieldToPaint();
      paint();
      // The locator hook (testing.md): the morph frames' rects,
      // canvas-relative — the test driver clicks by ident, not geometry.
      window.__mentaculusRects = JSON.parse(m.rects || '[]');
      // The second locator hook (ADR-0160): the tagged sections' rects —
      // the test driver clicks by tag, never by offset.
      window.__mentaculusSections = JSON.parse(m.sections || '[]');
      sessionUp = true;
      updateStatus();
      reportViewport();
    } catch (err) {
      showError('render failed', err);
      console.error(err);
    }
  } else if (m.type === 'deltas') {
    try {
      await ensureCompositor();
      applyBatch(m.json);
      deltaCount++;
      window.__mentaculusDeltas = deltaCount;
      if (m.rects) window.__mentaculusRects = JSON.parse(m.rects);
      if (m.sections) window.__mentaculusSections = JSON.parse(m.sections);
      if (m.embeds) embeds = new Map(JSON.parse(m.embeds).map((e) => [e.plane, e]));
    } catch (err) {
      console.error(err);
    }
  } else if (m.type === 'error') {
    showError(resetInFlight ? 'reset failed' : 'boot failed', m.message);
    console.error('[mentaculus]', m.message);
  }
}

// ---- the audio bridge (ADR-0174) -----------------------------------------
//
// The window's half of the out-of-band play seam. The worker elects exactly
// one window the owner (two windows playing the same clip is doubled audio);
// only the owner performs, and every window keeps the decoded-buffer cache
// anyway so an ownership handoff costs one re-decode. Plays arrive with their
// payload (base64) unless the worker's memo says the owner already has that
// content key — the cache is content-keyed, so identical samples decode once.
//
// The device is the window's business: AudioBuffer carries the sound's own
// sample rate and the AudioContext resamples on playback, so a 8 kHz blip
// plays on a 48 kHz device with no vocabulary involved. Autoplay policy is
// the one gate: a context starts suspended and only a gesture resumes it, so
// a play arriving before the context runs is held (bounded) and flushed on
// the first running state; the shell resumes on the pointer/key gesture that
// triggered the play, so the common case plays immediately.
let audioOwner = false;
let audioCtx = null;
let audioVolume = 1;
let audioMuted = false;
const audioBuffers = new Map(); // content key → decoded AudioBuffer
const audioHeld = []; // plays waiting for the context to run (bounded)
const AUDIO_HELD_MAX = 8;
let audioMaster = null; // the one bus every voice feeds (volume × mute)

// The transport (ADR-0183): the machine's stored intent, the owner's epoch,
// the next raw frame to plan, the node registry, and the two loops that keep
// it live. All of it is browser-local derived state — the record stores
// intent, never a position.
let transport = null; // {playing, rate, frames, start, looping}
let transportEpoch = 0; // owner-clock frame at which raw frame 0 sounds
let nextFrom = 0; // the next raw frame the owner will ask the machine to plan
let refillTimer = 0;
let playheadRaf = 0;
const voices = new Map(); // voice id -> {src, gain}
const TRANSPORT_LOOKAHEAD_S = 0.5; // how far ahead the owner schedules
const TRANSPORT_REFILL_MS = 100; // how often it checks the horizon

/// The master bus: one `GainNode` under every voice, so the screen's stored
/// volume and mute are **live** parameters rather than a per-play
/// multiplier — muting silences what is already sounding, a volume change
/// applies at once, and unmuting restores a sustain or a loop mid-flight.
/// It is also the root the mixer's track buses hang from.
function masterBus(ctx) {
  if (!audioMaster) {
    audioMaster = ctx.createGain();
    audioMaster.gain.value = audioMuted ? 0 : audioVolume;
    audioMaster.connect(ctx.destination);
  }
  return audioMaster;
}

/// Push the stored mix onto the bus with a short ramp: a step on a live gain
/// clicks, and the ramp is the machinery's one time constant (the mixer's
/// track gains will use the same shape). No context yet means nothing is
/// sounding — the values seed the bus when it is created.
function applyMix() {
  if (!audioCtx) return; // no context yet: masterBus seeds the bus when one exists
  const g = masterBus(audioCtx).gain;
  const t = audioCtx.currentTime;
  const target = audioMuted ? 0 : audioVolume;
  g.cancelScheduledValues(t);
  g.setValueAtTime(g.value, t);
  g.linearRampToValueAtTime(target, t + 0.02);
}

function ensureAudioContext() {
  if (audioCtx) return audioCtx;
  const Ctor = window.AudioContext || window.webkitAudioContext;
  if (!Ctor) return null; // no Web Audio: sounds are silently unavailable
  audioCtx = new Ctor();
  audioCtx.addEventListener('statechange', () => {
    if (audioCtx.state === 'running') {
      masterBus(audioCtx);
      applyMix();
      const held = audioHeld.splice(0);
      for (const play of held) performPlay(play);
    }
  });
  return audioCtx;
}

/// Resume from a real gesture (pointerdown/keydown). The context is created
/// **inside** the gesture when it does not exist yet: a context constructed
/// outside user activation starts suspended, and creating it here is what
/// lets the click that triggers a play leave the context running by the time
/// the play message (one round trip later) is performed.
function audioResume() {
  const ctx = ensureAudioContext();
  if (ctx && ctx.state !== 'running') ctx.resume().catch(() => {});
}

function base64Bytes(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/// Decode one play into an AudioBuffer at the sound's own rate, interleave
/// undone (frame-major, channel-minor in the payload — the rgba8 per-pixel
/// byte sequence one level up). Returns null for an unplayable payload
/// (an unknown encoding, a rate the device's buffer refuses): the reader
/// tolerates, so a malformed sound plays nothing.
function decodePlay(p) {
  const ctx = ensureAudioContext();
  if (!ctx) return null;
  const bps = p.encoding === 'pcm16le' ? 2 : p.encoding === 'pcm8u' ? 1 : 0;
  if (!bps || !p.channels) return null;
  let bytes;
  try {
    bytes = base64Bytes(p.data);
  } catch (e) {
    return null;
  }
  const frames = Math.floor(bytes.length / (p.channels * bps));
  if (!frames) return null;
  let buf;
  try {
    buf = ctx.createBuffer(p.channels, frames, p.rate);
  } catch (e) {
    return null; // an unplayable rate: silence, not a broken display
  }
  for (let ch = 0; ch < p.channels; ch++) {
    const data = buf.getChannelData(ch);
    for (let i = 0; i < frames; i++) {
      const o = (i * p.channels + ch) * bps;
      data[i] =
        bps === 1
          ? (bytes[o] - 128) / 128
          : ((bytes[o] | (bytes[o + 1] << 8)) << 16 >> 16) / 32768;
    }
  }
  return buf;
}

/// The decoded buffer for a play, through the content-key memo — the shared
/// half of both play paths. The gain resolves at the host boundary, in two
/// places: the sound's own gain is the **voice's**, and the screen's stored
/// volume/mute are the **master bus's** (live parameters, so a mute applies
/// to what is already sounding). A muted play still decodes and still starts,
/// silently, which is what keeps mute a parameter and not a filter.
///
/// The memo is the owner's acknowledgement: the worker only memoizes a
/// payload once it lands here decoded, so a play dropped anywhere before that
/// point costs one sound, never the key. `null` means the play cannot sound
/// now — a missing payload (`audio.forget` sent, the memo heals) or an
/// unplayable encoding.
function bufferFor(p) {
  const ctx = ensureAudioContext();
  if (!ctx) return null;
  let buf = audioBuffers.get(p.key);
  if (buf) return buf;
  if (!p.data) {
    // The worker's memo said we had this content and we do not (an evicted
    // key, a lost ack): tell it to forget, so the next play carries the
    // bytes again. The memo heals; the sound does not go silent for good.
    try {
      worker.port.postMessage({ type: 'audio.forget', keys: [p.key] });
    } catch (e) {
      // a dead port forgets everything on handoff anyway
    }
    return null;
  }
  buf = decodePlay(p);
  if (!buf) return null;
  // Bounded decoded-buffer memo: evict oldest-first and tell the worker, so
  // its "the owner already has this content" memo stays coherent — a key
  // forgotten here is re-sent with the next play.
  if (audioBuffers.size >= 64) {
    const oldest = audioBuffers.keys().next().value;
    audioBuffers.delete(oldest);
    try {
      worker.port.postMessage({ type: 'audio.forget', keys: [oldest] });
    } catch (e) {
      // a dead port forgets everything on handoff anyway
    }
  }
  audioBuffers.set(p.key, buf);
  // The acknowledgement the worker memoizes on — after the decode, so a play
  // this window never decoded cannot strand its content key.
  try {
    worker.port.postMessage({ type: 'audio.have', keys: [p.key] });
  } catch (e) {
    // a dead port forgets everything on handoff anyway
  }
  return buf;
}

/// One node (source + its own gain) under the master bus. The voice's gain is
/// its own; the screen's volume/mute stay live on the bus (ADR-0174's
/// master-bus amendment).
function makeVoice(ctx, buf, gainValue) {
  const src = ctx.createBufferSource();
  src.buffer = buf;
  const gain = ctx.createGain();
  gain.gain.value = Math.min(4, Math.max(0, gainValue));
  src.connect(gain);
  gain.connect(masterBus(ctx));
  return { src, gain };
}

/// The untracked play (`sound.play`): fire at arrival, held briefly under
/// autoplay's gesture gate.
function performPlay(p) {
  if (!audioOwner) return;
  const ctx = ensureAudioContext();
  if (!ctx) return;
  if (ctx.state !== 'running') {
    // Autoplay's gesture gate: hold a few plays until the context runs.
    if (audioHeld.length < AUDIO_HELD_MAX) audioHeld.push(p);
    return;
  }
  const buf = bufferFor(p);
  if (!buf) return;
  makeVoice(ctx, buf, p.gain).src.start();
}

/// The tracked play (ADR-0183): start the voice at its absolute owner-clock
/// frame (`at / transport.rate` seconds on the AudioContext clock), register
/// it by voice id, and release the entry on `ended`. A time already past
/// starts at once — a late refill is audible, not silent. A scheduled play
/// bypasses the autoplay hold: its start time is absolute, so a suspended
/// context schedules it correctly and resumes it with the clock.
function schedulePlay(p) {
  if (!audioOwner) return;
  const ctx = ensureAudioContext();
  if (!ctx) return;
  const buf = bufferFor(p);
  if (!buf) return;
  const { src, gain } = makeVoice(ctx, buf, p.gain);
  const voice = p.voice;
  if (voice) {
    voices.set(voice, { src, gain });
    src.onended = () => {
      voices.delete(voice);
      try {
        gain.disconnect();
      } catch (e) {
        // already torn down
      }
    };
  }
  if (typeof p.at === 'number' && transport && transport.rate > 0) {
    const when = p.at / transport.rate;
    if (when > ctx.currentTime) src.start(when);
    else src.start();
  } else {
    src.start();
  }
}

/// Stop one tracked voice. A scheduled source permits `stop()` before its
/// start time, so a cue into the future simply never sounds — the registry's
/// first real job (ADR-0183 decision 10).
function stopVoice(voice) {
  const entry = voices.get(voice);
  if (!entry) return;
  voices.delete(voice);
  try {
    entry.src.stop();
  } catch (e) {
    // already stopped
  }
  try {
    entry.gain.disconnect();
  } catch (e) {
    // already torn down
  }
}

/// Cancel every voice the registry holds — the transport stopped, seeked, or
/// a new owner took over.
function cancelVoices() {
  for (const voice of [...voices.keys()]) stopVoice(voice);
}

/// A batch (ADR-0174, ADR-0183): the live mix, the transport basis, the
/// stops, and then the plays. The basis first, so a scheduled play knows the
/// rate; the stops before the plays; the untracked plays last.
function onAudio(batch) {
  if (!audioOwner) return;
  let changed = false;
  if (typeof batch.volume === 'number') {
    const v = Math.min(1, Math.max(0, batch.volume));
    changed = changed || v !== audioVolume;
    audioVolume = v;
  }
  const muted = batch.muted === true;
  changed = changed || muted !== audioMuted;
  audioMuted = muted;
  if (changed) applyMix();
  if (Array.isArray(batch.stops)) for (const voice of batch.stops) stopVoice(voice);
  if (batch.transport) onTransport(batch.transport);
  else onNoTransport();
  for (const play of batch.plays || []) {
    if (play.voice) schedulePlay(play);
    else performPlay(play);
  }
}

/// A transport basis arrived (ADR-0183 decision 7). A stopped or absent
/// transport cancels every future voice and stops both loops. A running one
/// establishes the epoch — the owner-clock frame at which raw frame 0 sounds
/// — unless the timeline basis (rate, length, start, and the restart nonce)
/// is unchanged, so a loop toggle does not restart the phrase while a play
/// does. An attaching owner always re-epochs
/// and starts the phrase at the stored start frame: the record stores no
/// position, and the audio clock does not survive its page.
function onTransport(t) {
  const prev = transport;
  transport = t;
  if (!t.playing) {
    stopTransportLoop();
    cancelVoices();
    return;
  }
  const ctx = ensureAudioContext();
  if (!ctx) {
    stopTransportLoop();
    return;
  }
  // A play, a seek, a song change, or a restart all move the basis; the
  // restart nonce is what makes a play-again observable when nothing else
  // changed (ADR-0185 decision 2).
  const rebased =
    !prev ||
    prev.playing !== true ||
    prev.rate !== t.rate ||
    prev.frames !== t.frames ||
    prev.start !== t.start ||
    prev.run !== t.run;
  if (rebased) {
    cancelVoices();
    transportEpoch = Math.floor(ctx.currentTime * t.rate) - t.start;
    nextFrom = t.start;
  }
  startTransportLoop();
}

function onNoTransport() {
  transport = null;
  stopTransportLoop();
  cancelVoices();
}

function startTransportLoop() {
  if (!refillTimer) {
    refillTick();
    refillTimer = setInterval(refillTick, TRANSPORT_REFILL_MS);
  }
  if (!playheadRaf) playheadRaf = requestAnimationFrame(playheadFrame);
}

function stopTransportLoop() {
  if (refillTimer) {
    clearInterval(refillTimer);
    refillTimer = 0;
  }
  if (playheadRaf) {
    cancelAnimationFrame(playheadRaf);
    playheadRaf = 0;
  }
}

/// The owner's horizon check: keep `TRANSPORT_LOOKAHEAD_S` of audio planned.
/// Only the owner knows when its horizon runs low, so the cadence and the
/// lookahead are browser constants — no tick reaches the machine or the log
/// (ADR-0183 decision 9). A suspended context freezes its clock, so nothing
/// is requested until it runs again.
function refillTick() {
  if (!audioOwner || !transport || !transport.playing) return;
  const ctx = ensureAudioContext();
  if (!ctx || ctx.state !== 'running') return;
  const rate = transport.rate;
  if (!(rate > 0)) return;
  const lookahead = Math.max(1, Math.ceil(TRANSPORT_LOOKAHEAD_S * rate));
  const window = Math.max(1, Math.min(transport.frames, lookahead));
  const now = Math.floor(ctx.currentTime * rate);
  const end = transport.start + transport.frames;
  let guard = 0;
  while (nextFrom < now + lookahead && guard < 8) {
    let to = nextFrom + window;
    if (!transport.looping) {
      if (nextFrom >= end) break;
      to = Math.min(to, end);
    }
    try {
      worker.port.postMessage({ type: 'refill', from: nextFrom, to, epoch: transportEpoch });
    } catch (e) {
      return; // the port is gone; the next owner starts a fresh epoch
    }
    nextFrom = to;
    guard += 1;
  }
  if (!transport.looping && nextFrom >= end) {
    // The phrase is over: stop asking. The store still says playing (this
    // stage has no completion event), the playhead stands at the end, and
    // the next play press restarts through the run nonce.
    clearInterval(refillTimer);
    refillTimer = 0;
  }
}

/// The playhead's per-frame repaint: the loop only ticks while the transport
/// plays. `paint()` sets the phase before painting, so the compositor's dirty
/// bands follow the moved bar; a paused transport keeps the static head.
function playheadFrame() {
  playheadRaf = 0;
  if (!transport || !transport.playing) return;
  paint();
  playheadRaf = requestAnimationFrame(playheadFrame);
}

/// The phase the scene's declared playhead is painted at (ADR-0183/0185):
/// the current position within the song, in frames — the browser's own clock
/// against the owner's epoch, folded by the loop rule. Never read back, never
/// in the log; `0` with `on = 0` restores the scene's static origin.
function updatePlayhead() {
  if (!comp) return;
  if (audioOwner && transport && transport.playing && audioCtx && transport.frames > 0) {
    const raw = Math.floor(audioCtx.currentTime * transport.rate) - transportEpoch;
    const pos = transport.looping
      ? ((raw % transport.frames) + transport.frames) % transport.frames
      : Math.max(0, Math.min(raw, transport.frames));
    comp.playhead(1, pos);
  } else {
    comp.playhead(0, 0);
  }
}

/// The declared ephemeral step and palette-cycle phases (ADR-0225, ADR-0233,
/// ADR-0234): the browser's paint clock for `ui.section.step`- and
/// `ui.section.cycle`-stamped sections. The compositor latches a step per
/// section at first paint of a new nonce (wrap loops; clamp settles) and a
/// cycle per section with no nonce; the browser passes its current time and
/// reduced-motion preference before every paint, so a re-render never
/// restarts playback and a second window replays from its own first paint.
let stepRaf = 0;
const reducedMotionQuery =
  typeof window.matchMedia === 'function'
    ? window.matchMedia('(prefers-reduced-motion: reduce)')
    : null;

function updateStepPhase() {
  if (!comp) return;
  const reduced = !!(reducedMotionQuery && reducedMotionQuery.matches);
  comp.stepPhase(1, performance.now(), reduced);
}

/// The phases' per-frame repaint: the loop only ticks while some
/// step-stamped section still has frames to play (clamp stops at its last
/// frame; wrap and multi-entry cycles keep it alive) — the compositor's
/// `stepping` gate is false under reduced motion and on the static path.
/// `paint()` sets the clock before painting, so the changed frame or slot
/// rotation notes the section band dirty and the incremental blit follows.
function scheduleStepFrame() {
  if (stepRaf) return;
  if (!comp || !comp.stepping()) return;
  stepRaf = requestAnimationFrame(() => {
    stepRaf = 0;
    paint();
  });
}

// A closing window tells the worker, so the audio owner can hand off instead
// of the machine going silent (the worker cannot observe a port's death
// reliably across engines).
window.addEventListener('pagehide', () => {
  try {
    worker.port.postMessage({ type: 'bye' });
  } catch (e) {
    // the port may already be gone; nothing to say
  }
});

// ---- the status line: phases, errors, live vs stale ------------------------

const fmtStamp = (s) => new Date(s * 1000).toISOString().replace('.000Z', 'Z');

/// A zero-delay task boundary: lets the browser paint the just-set phase
/// label and CSS mark before the next synchronous WASM step blocks this
/// realm. The animation itself is CSS-only, never driven from here.
const yieldToPaint = () => new Promise((resolve) => setTimeout(resolve, 0));

/// Enter a named phase (ADR-0188): a closed token plus its human label. A
/// transition phase invalidates the currently painted frame until the next
/// catch-up paints, so the overlay returns and no stale `live` verdict shows.
function showPhase(token, label) {
  statusError = null;
  statusPhase = { token, label };
  if (frameCurrent) frameCurrent = false;
  renderStatus();
}

/// Surface a failure in the chrome's status area (replacing `boot failed`
/// alone) and leave the overlay saying the boot did not land.
function showError(prefix, err) {
  const message = String(err && err.message ? err.message : err);
  statusPhase = null;
  statusError = `${prefix}: ${message}`;
  frameCurrent = false;
  renderStatus();
}

/// The single status renderer: error > active phase > (live vs stale once a
/// frame is current) > initial booting. The controls disable while a
/// transition is in flight and re-enable on the verdict or an error (so a
/// failed fetch can be retried through reset).
function renderStatus() {
  const busy = !statusError && (!!statusPhase || !frameCurrent);
  let text;
  let token;
  if (statusError) {
    text = statusError;
    token = 'error';
  } else if (statusPhase) {
    text = statusPhase.label;
    token = statusPhase.token;
  } else if (!frameCurrent) {
    text = 'booting…';
    token = 'boot';
  } else {
    const stale = workerStamp && coreStamp && workerStamp !== coreStamp;
    text = stale
      ? `stale worker · core ${fmtStamp(workerStamp)} — restart worker`
      : `live · core ${fmtStamp(coreStamp)}`;
    token = stale ? 'stale' : 'live';
  }
  statusText.textContent = text;
  statusEl.dataset.phase = token;
  statusEl.classList.toggle('busy', busy);
  statusEl.classList.toggle('error', !!statusError);
  statusEl.setAttribute('aria-busy', busy ? 'true' : 'false');
  bootOverlay.hidden = !(statusError || statusPhase || !frameCurrent);
  bootOverlayText.textContent = statusError
    ? 'failed'
    : statusPhase
      ? statusPhase.label
      : 'loading…';
  for (const button of controlButtons) button.disabled = busy;
}

/// The status line names the connected worker's build once the frame is
/// live, and names staleness outright: a stale SharedWorker keeps its
/// spawn-time module across page reloads while any window holds it, so a
/// fresh page over an old worker reads `stale worker` here — a fact to act
/// on with the restart-worker button, not a mystery to debug.
function updateStatus() {
  renderStatus();
}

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
  audioResume(); // autoplay's gesture: the play this press triggers arrives after
  if (!comp) return;
  const [x, y] = toLogical(e);
  // Gesture-time modifiers (ADR-0314): shift toggles/extends, never stored.
  comp.setModifiers(
    (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0),
  );
  // Drag-to-scroll (ADR-0318): middle-button or Alt+primary over an armed
  // overflowing section begins a pure-local content drag before ordinary
  // view routing, so plain primary drags stay view events.
  if (e.button === 1 || (e.button === 0 && e.altKey)) {
    const routed = comp.scrollTarget(x, y);
    if (routed && comp.scrollSection(routed)) {
      e.preventDefault();
      const base = {
        x: comp.scrollOffsetX(routed),
        y: comp.scrollOffsetY(routed),
      };
      morphScroll.dragging = true;
      morphScroll.anchor = routed;
      morphScroll.base = base;
      morphScroll.target = { x: base.x, y: base.y };
      morphScroll.startX = x;
      morphScroll.startY = y;
      morphScroll.lastX = x;
      morphScroll.lastY = y;
      const bounds = clampScrollTarget(routed, base.x, base.y);
      morphScroll.maxX = bounds.maxX;
      morphScroll.maxY = bounds.maxY;
      morphScroll.commitPending = false;
      canvas.setPointerCapture(e.pointerId);
      return;
    }
  }
  // The routing result is the gesture engine's input: the board plane
  // winning a press begins a pure-local pan drag (ADR-0055 decision 6),
  // a nested embed plane winning one pans that embed (ADR-0104 — the
  // same gesture one level down), and a section that captures
  // ui.event.moved begins a pure-local move drag (ADR-0061) — the
  // grabber-exact opt-in, the frame's union never carries it. In marquee
  // mode the plane captures ui.event.selected instead: the press begins
  // the selection band (ADR-0314).
  const hit = comp.pointerDown(x, y);
  pan.wheelBase = null; // a press is a fresh gesture domain
  pan.anchor = 0n; // a fresh gesture domain for the provisional pan too
  const marquee = hit && comp.captures(hit, 'ui.event.selected');
  if (marquee) {
    marqueeActive = true;
  } else if (hit && (hit === plane || embeds.has(Number(hit)))) {
    pan.dragging = true;
    pan.anchor = hit;
    pan.startX = x;
    pan.startY = y;
  } else if (hit) {
    // The tear-off classification (ADR-0141), first: a grabbed section
    // stamping ui.section.drag begins the tear-off drag — the press branch
    // that beats the move gesture (a cell press tears content out of the
    // table, it does not move the morph). The ghost is the outline over
    // the stamped section's own bounds; the release commits one
    // ui.event.torn (the release point in root coordinates) the driver
    // resolves — spawn on the empty board, or the drop clause of the
    // deepest frame under the point.
    // The slide classification (ADR-0176), first among the pointer
    // gestures: a section carrying the slider prop is the compositor's
    // gesture — the press jumps the thumb, moves ghost it, the release
    // commits one ui.event.slid. The view never captures a move, so the
    // gesture stays out of the log.
    const thumb = comp.scrollThumbFrame(hit);
    const slider = thumb ? 0 : comp.sliderFrame(hit);
    const tear = slider || thumb ? 0 : comp.tearFrame(hit);
    if (thumb) {
      drag.active = true;
      drag.thumb = thumb;
      drag.startX = x;
      drag.startY = y;
      scheduleGhost();
    } else if (slider) {
      drag.active = true;
      drag.slider = slider;
      drag.startX = x;
      drag.startY = y;
      scheduleGhost();
    } else if (tear) {
      drag.active = true;
      drag.tear = tear;
      drag.startX = x;
      drag.startY = y;
      drag.dx = 0;
      drag.dy = 0;
      scheduleGhost();
    } else {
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
          const bar = comp.barFrame(frame);
          if (bar) {
            drag.bar = bar;
            drag.barRect = barRect(bar);
          }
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
          const bar = comp.barForRing(ring);
          if (bar) drag.bar = bar;
          // The bands classify in the ring's ROOT space (the press is a root
          // point); the ghost stretches in the parent's space (the commit
          // payload's). The two spaces part ways inside an embed's nested
          // plane (ADR-0104), so the bands read against the root rect.
          drag.resize = resizeEdges(x, y, [
            comp.absX(ring),
            comp.absY(ring),
            drag.startRect[2],
            drag.startRect[3],
          ]);
        }
      }
    }
  }
  canvas.setPointerCapture(e.pointerId);
  flushEvents();
});
canvas.addEventListener('pointermove', (e) => {
  if (!comp) return;
  const [x, y] = toLogical(e);
  if (marqueeActive) {
    comp.pointerMove(x, y);
    paint();
    return;
  }
  if (morphScroll.dragging && morphScroll.anchor && morphScroll.base) {
    const target = {
      x: morphScroll.base.x - (x - morphScroll.startX),
      y: morphScroll.base.y - (y - morphScroll.startY),
    };
    const snapped = clampScrollTarget(morphScroll.anchor, target.x, target.y);
    if (Number.isFinite(snapped.x) && Number.isFinite(snapped.y)) {
      morphScroll.target = { x: snapped.x, y: snapped.y };
      morphScroll.lastX = x;
      morphScroll.lastY = y;
      comp.paintScroll(
        morphScroll.anchor,
        morphScroll.base.x - snapped.x,
        morphScroll.base.y - snapped.y,
      );
      paint();
    }
    return;
  }
  if (pan.dragging && pan.anchor) {
    const origin = panOrigin(pan.anchor);
    const target = clampTarget(
      pan.anchor,
      origin.x + (x - pan.startX),
      origin.y + (y - pan.startY),
    );
    paintProvisional(pan.anchor, target);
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
  comp.setModifiers(
    (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0),
  );
  if (marqueeActive) {
    marqueeActive = false;
    comp.pointerUp(x, y);
    paint();
    flushEvents();
    return;
  }
  if (morphScroll.dragging) {
    morphScroll.dragging = false;
    const anchor = morphScroll.anchor;
    const base = morphScroll.base;
    const target = morphScroll.target;
    if (
      anchor &&
      base &&
      target &&
      (target.x !== base.x || target.y !== base.y)
    ) {
      comp.scrollCommit(x, y, target.x, target.y, anchor);
      morphScroll.commitPending = true;
      flushEvents();
    } else {
      if (anchor) comp.paintScroll(anchor, 0, 0);
      morphScroll.anchor = 0n;
      morphScroll.base = null;
      morphScroll.target = null;
      paint();
    }
    return;
  }
  if (pan.dragging && pan.anchor) {
    // The drag settles: one semantic commit — the absolute new origin in
    // the anchor's coordinates, pre-clamped to match the provisional
    // feedback (the machine clamps again; pan_screen/pan_embed). The
    // anchor as fallback: a release past the content extent still scrolls
    // the plane the gesture began on.
    pan.dragging = false;
    const origin = panOrigin(pan.anchor);
    const target = clampTarget(
      pan.anchor,
      origin.x + (x - pan.startX),
      origin.y + (y - pan.startY),
    );
    comp.scrollCommit(x, y, target[0], target[1], pan.anchor);
    pan.commitPending = true;
    // the anchor rides until the commit's batch clears the provisional pan
  }
  if (drag.active) {
    // The release commits through pointerUp: the compositor emits one
    // ui.event.moved (the drag frame's new position), ui.event.resized
    // (the ring's new rect, ADR-0074), or — for a tear-off —
    // ui.event.torn (ADR-0141), zero-delta suppressed. A stored-morph
    // drag's drop rides the moved commit driver-side (ADR-0143), so no
    // torn exists for it here. The ghost holds until the commit's
    // authoritative render lands.
    drag.active = false;
    drag.commitPending = true;
  }
  const thumbId = drag.thumb;
  comp.pointerUp(x, y);
  flushEvents();
  if (thumbId) {
    // A zero-delta scrub commits nothing, so no batch will clear the
    // ghost; clear it if still pending after a short grace.
    setTimeout(() => {
      if (comp && drag.thumb === thumbId) {
        comp.clearScrollThumb(thumbId);
        drag.thumb = 0;
        drag.commitPending = false;
        paint();
      }
    }, 350);
  }
});

// Wheel: provisional pan per tick, commit on settle — discrete ticks
// accumulate browser-locally, one semantic event lands (ADR-0010's
// pure-local tier; the commit is pre-clamped, the machine clamps again).
// The scroll target names the arithmetic (ADR-0104): the board plane pans
// the screen, a nested embed plane pans that embed — each with its own
// origin read, extent, and viewport.
canvas.addEventListener(
  'wheel',
  (e) => {
    if (!comp || !plane) return;
    e.preventDefault();
    const [x, y] = toLogical(e);
    // The scroll target the compositor would route to: a nested plane
    // switches the gesture's anchor to that embed (the embeds table says
    // which sections are planes); the board plane or a miss stays the
    // screen — the fallback the commit hands back.
    const routed = comp.scrollTarget(x, y);
    // Innermost-armed routing (ADR-0279): a wheel over an armed overflowing
    // section scrolls that section's content, clamped with the no-slack
    // extent law mirrored here; a fitted armed section captures nothing and
    // falls through to the plane/embed pan arithmetic below.
    if (routed && comp.scrollSection(routed)) {
      const line0 = e.deltaMode === 1 ? 16 : 1;
      if (morphScroll.anchor !== routed || !morphScroll.base) {
        if (morphScroll.anchor) comp.paintScroll(morphScroll.anchor, 0, 0);
        morphScroll.anchor = routed;
        morphScroll.base = {
          x: comp.scrollOffsetX(routed),
          y: comp.scrollOffsetY(routed),
        };
        morphScroll.target = null;
      }
      const base = morphScroll.target ?? morphScroll.base;
      const rawTarget = clampScrollTarget(
        routed,
        base.x + e.deltaX * line0,
        base.y + e.deltaY * line0,
      );
      const target = { x: rawTarget.x, y: rawTarget.y };
      if (!Number.isFinite(target.x) || !Number.isFinite(target.y)) {
        morphScroll.base = null;
        morphScroll.target = null;
        return;
      }
      morphScroll.target = target;
      morphScroll.lastX = x;
      morphScroll.lastY = y;
      comp.paintScroll(
        routed,
        morphScroll.base.x - target.x,
        morphScroll.base.y - target.y,
      );
      paint();
      clearTimeout(morphScroll.timer);
      morphScroll.timer = setTimeout(() => {
        if (!comp || pan.dragging || !morphScroll.target) return;
        comp.scrollCommit(
          morphScroll.lastX,
          morphScroll.lastY,
          morphScroll.target.x,
          morphScroll.target.y,
          morphScroll.anchor,
        );
        morphScroll.commitPending = true;
        flushEvents();
      }, 150);
      return;
    }
    const anchor = routed && routed !== plane && embeds.has(Number(routed)) ? routed : plane;
    if (pan.wheelAnchor !== anchor) {
      pan.wheelBase = null; // a different plane is a fresh gesture domain
      pan.wheelAnchor = anchor;
    }
    const line = e.deltaMode === 1 ? 16 : 1;
    // Ticks accumulate onto the running target: the anchor is the committed
    // origin at the swipe's first tick, then the clamped target itself
    // (stored {x, y} — panOrigin's shape — so the next tick reads it
    // cleanly; clampTarget speaks arrays).
    const base = pan.wheelBase ?? panOrigin(anchor);
    const target = clampTarget(anchor, base.x + e.deltaX * line, base.y + e.deltaY * line);
    if (!Number.isFinite(target[0]) || !Number.isFinite(target[1])) {
      pan.wheelBase = null; // corrupted anchor: re-arc on the next tick
      return;
    }
    pan.wheelBase = { x: target[0], y: target[1] };
    pan.anchor = anchor; // the provisional pan's subtree, until the batch lands
    pan.lastX = x;
    pan.lastY = y;
    pan.lastAnchor = anchor;
    pan.lastTarget = target;
    paintProvisional(anchor, target);
    clearTimeout(pan.wheelTimer);
    pan.wheelTimer = setTimeout(() => {
      if (!comp || pan.dragging || !pan.lastTarget) return;
      // The gesture's own anchor as fallback: a wheel over dead space
      // outside the plane's padded bounds still scrolls that plane (the
      // plane section's size carries the interactive scroll slack, ADR-0258;
      // the scroll surface is the viewport/interior); an overlay that
      // captures the wildcard still blocks (the hit-test finds it, the
      // fallback never fires).
      comp.scrollCommit(pan.lastX, pan.lastY, pan.lastTarget[0], pan.lastTarget[1], pan.lastAnchor);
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
  Home: 'home',
  End: 'end',
};

document.addEventListener('keydown', (e) => {
  audioResume();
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

// Paste ingress (ADR-0249): plain text only, preventDefault, no hidden
// editable target and no composition binding (IME is deferred until a face
// carries glyphs beyond ASCII). Line endings normalize CRLF/CR to LF before
// the text event enters the compositor; the field stores whatever arrives.
document.addEventListener('paste', (e) => {
  if (!comp) return;
  const data = e.clipboardData;
  if (!data) return;
  const text = data.getData('text/plain');
  if (!text) return;
  e.preventDefault();
  comp.text(text.replace(/\r\n?/g, '\n'));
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

// The shell's dev affordances: reset clears the substrate and re-boots the
// session in place; restart closes the worker so a fresh one spawns over
// the same log — the stale-worker remedy, exposed instead of the
// close-and-reopen-the-window workaround. Both drive the same status states
// as boot, disable while a transition is in flight, and enter their local
// phase immediately so feedback does not wait for the worker reply (ADR-0188).
document.getElementById('reset')?.addEventListener('click', () => {
  if (statusPhase || (!frameCurrent && !statusError)) return; // in-flight guard (controls are disabled too)
  resetInFlight = true;
  statusError = null;
  showPhase('resetting', 'resetting session');
  worker.port.postMessage({ type: 'reset' });
});
document.getElementById('restart')?.addEventListener('click', () => {
  if (statusPhase || (!frameCurrent && !statusError)) return;
  resetInFlight = false;
  statusError = null;
  showPhase('restarting', 'restarting worker');
  worker.port.postMessage({ type: 'restart' });
});
