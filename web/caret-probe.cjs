// Node probe for the browser caret path (ADR-0053's amendment, the frame
// caret hoist): drive the REAL client flow — comp.pointerDown → takeEvents
// → session.deliverBatch → comp.apply → paintDelta — through the same wasm
// the browser runs, reproducing the inspector's create → click-to-focus
// scenario, then scan the framebuffer for the caret bar.
//
// Run: node web/caret-probe.cjs
'use strict';

const fs = require('fs');
const MAGIC = Buffer.from([0x4d, 0x4e, 0x54, 0x4c, 0x4f, 0x47, 0x01, 0x00]);
const SCALE = 2; // the client's PAINT_SCALE

(async () => {
  const bytes = fs.readFileSync(__dirname + '/mentaculus_core.wasm');
  let log = new Uint8Array(0);
  const append = (b) => {
    const next = new Uint8Array(log.length + b.length);
    next.set(log);
    next.set(b, log.length);
    log = next;
  };
  const loaderSource = fs.readFileSync(__dirname + '/mentaculus-wasm.js', 'utf8');
  const loaderGlobal = {};
  new Function('globalThis', loaderSource)(loaderGlobal);
  const MentaculusWasm = loaderGlobal.MentaculusWasm;

  let boundRef = null;
  const bound = await MentaculusWasm.load(bytes, {
    ment_host_init: () => {
      append(MAGIC);
      return 0;
    },
    ment_host_append: (ptr, len) => {
      append(boundRef.readBytes(ptr, len));
      return 0;
    },
    ment_host_truncate: (n) => {
      log = log.slice(0, n);
      return 0;
    },
    ment_host_panic: (ptr, len) => console.error('[panic]', boundRef.readStr(ptr, len)),
    ment_host_random: (ptr, len) =>
      crypto.getRandomValues(new Uint8Array(boundRef.memory.buffer, ptr, len)),
    ment_host_now: () => Date.now(),
    ment_host_audio: () => {},
  });
  boundRef = bound;

  const glossary = fs.readFileSync(__dirname + '/../docs/glossary.mnt', 'utf8');
  const demo = fs.readFileSync(__dirname + '/../docs/demo.mnt', 'utf8');
  const session = bound.session(log, glossary, demo, false);
  const comp = bound.compositor();
  const root = session.root(); // BigInt (u64 across the ABI)

  // The client's frame store: paintDelta returns dirty rects + row-packed
  // pixels; accumulate into a full-size buffer so scans read whole scenes.
  let fbw = 0;
  let fbh = 0;
  let fb = null;
  let paints = 0;
  const paint = () => {
    const w = Number(comp.sectionW(root));
    const h = Number(comp.sectionH(root));
    if (!w || !h) throw new Error('no root size');
    const delta = comp.paintDelta(w, h, SCALE);
    const dv = new DataView(delta.buffer, delta.byteOffset, delta.byteLength);
    const rects = dv.getUint32(0, true);
    if (!rects) return 0;
    if (fbw !== dv.getUint32(4, true) || fbh !== dv.getUint32(8, true)) {
      fbw = dv.getUint32(4, true);
      fbh = dv.getUint32(8, true);
      fb = new Uint8Array(fbw * fbh * 4).fill(255);
    }
    let off = 12 + 16 * rects;
    for (let i = 0; i < rects; i++) {
      const x0 = dv.getInt32(12 + 16 * i, true);
      const y0 = dv.getInt32(16 + 16 * i, true);
      const x1 = dv.getInt32(20 + 16 * i, true);
      const y1 = dv.getInt32(24 + 16 * i, true);
      for (let row = y0; row < y1; row++) {
        fb.set(delta.subarray(off, off + (x1 - x0) * 4), (row * fbw + x0) * 4);
        off += (x1 - x0) * 4;
      }
    }
    paints++;
    return rects;
  };
  const pixel = (x, y) => {
    const i = (y * fbw + x) * 4;
    return [fb[i], fb[i + 1], fb[i + 2], fb[i + 3]];
  };

  // The click: down (grab) → deliver → up (release/click commit) → deliver,
  // every delta batch applied to the compositor — client.js's exact flow.
  const deliver = (json) => {
    if (!json || json === '[]') return;
    const evts = JSON.parse(json);
    const batch = JSON.parse(session.deliverBatch(JSON.stringify(evts)));
    console.log('  batch keys:', Object.keys(batch), 'msgs:', batch.msgs ? batch.msgs.length : 'none', 'logs:', batch.logs ? batch.logs.length : 0);
    if (batch.msgs && batch.msgs.length) {
      const kinds = batch.msgs.map((m) => m.type || Object.keys(m)[0]);
      console.log('  deltas:', batch.msgs.length, JSON.stringify(kinds));
      comp.apply(JSON.stringify(batch.msgs));
    }
  };
  const click = (x, y) => {
    const hit = comp.pointerDown(x, y);
    deliver(comp.takeEvents());
    comp.pointerUp(x, y);
    deliver(comp.takeEvents());
    paint();
    return Number(hit);
  };

  // Boot and first paint.
  comp.apply(JSON.stringify(JSON.parse(session.messages())));
  const w = comp.warnings();
  if (w && w !== '[]') console.log('warnings:', w);
  paint();
  console.log('booted; paints =', paints, 'root =', root.toString());

  // The inspector's chrome rect (canvas-relative) from the locator table.
  const rects = JSON.parse(session.rects());
  const chrome = rects.find((r) => r.ident === 'demo.morph.chrome');
  if (!chrome) throw new Error('the chrome rect is missing: ' + JSON.stringify(rects.map((r) => r.ident)));
  console.log('chrome at', chrome.x, chrome.y, chrome.w, chrome.h);

  // Select mode, then the create tier's value button (the ADR-0083 bands:
  // the toggle row at y 22-42, create at y 94-118 with value at x 12-50).
  click(chrome.x + 80, chrome.y + 32);
  click(chrome.x + 30, chrome.y + 106);

  // The fresh editor mounts at the cascade position (12, 12) for the first
  // create — click into its field band (the morph spans y 12..34).
  const hit = click(30, 22);
  console.log('the field press grabbed section', hit);

  // Scan the editor's band for the caret bar: a column of >= 30 contiguous
  // black device rows (the bar is 16 logical tall; glyph ink tops out
  // around 24 device rows, so 30 is bar-only).
  const x0 = 12 * SCALE;
  const x1 = (12 + 260) * SCALE;
  const y0 = 12 * SCALE;
  const y1 = (12 + 22) * SCALE;
  let bars = [];
  for (let x = x0; x < x1; x++) {
    let run = 0;
    let best = 0;
    for (let y = y0; y < y1; y++) {
      const [r, g, b, a] = pixel(x, y);
      if (a === 255 && r < 64 && g < 64 && b < 64) {
        run++;
        best = Math.max(best, run);
      } else {
        run = 0;
      }
    }
    if (best >= 30) bars.push({ x, best });
  }
  console.log('bar-like columns in the editor band:', JSON.stringify(bars));
  if (bars.length >= 2) {
    console.log('CARET VISIBLE: the bar paints over the chrome');
  } else {
    console.log('CARET MISSING: no bar-like column in the editor band');
    // dump the band's darkest columns for diagnosis
    const cols = [];
    for (let x = x0; x < x1; x++) {
      let best = 0;
      let run = 0;
      for (let y = y0; y < y1; y++) {
        const [r, g, b, a] = pixel(x, y);
        if (a === 255 && r < 64 && g < 64 && b < 64) {
          run++;
          best = Math.max(best, run);
        } else run = 0;
      }
      if (best > 0) cols.push([x, best]);
    }
    console.log('longest black runs per column:', JSON.stringify(cols));
  }
})().catch((e) => {
  console.error('PROBE FAIL:', e.message);
  if (e.stack) console.error(e.stack.split('\n').slice(0, 12).join('\n'));
  process.exit(1);
});
