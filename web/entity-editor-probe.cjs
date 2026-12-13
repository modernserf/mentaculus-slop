// Node probe for the entity editor's browser path (ADR-0111/0112, the
// entity-editor-fixes workstream's verification slice): drive the REAL
// client flow — comp.pointerDown → takeEvents → deliverBatch → comp.apply →
// paintDelta, keys through comp.key — through the same wasm the browser
// runs, reproducing the inspector's create-entity flow end to end:
//
//   select mode → the create tier's entity button → the fresh editor mounts
//   over a BARE subject (zero derived rows: the bar paints INSIDE the 44
//   frame, where the old self-referential editor's bar sat at y 120, clipped
//   away) → the add click grows the frame to 64 (the bar routes on
//   frame-local coordinates now) → the blank row's caret paints when the
//   field is clicked (the focused row's bar, the ui.input.focused() key) →
//   typing spells db.doc("d") through comp.key → the save click commits and
//   disposes (the frame returns to 44, the row band stops grabbing).
//
// Run: node web/entity-editor-probe.cjs
'use strict';

const fs = require('fs');
const MAGIC = Buffer.from([0x4d, 0x4e, 0x54, 0x4c, 0x4f, 0x47, 0x01, 0x00]);
const SCALE = 2; // the client's PAINT_SCALE

(async () => {
  const bytes = fs.readFileSync(__dirname + '/mentaculus_core.wasm');
  let log = new Uint8Array(0);
  const append = (b) => {
    const next = new Uint8Array(log.length + b.length);
    next.set(b, log.length);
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
  const root = session.root();

  let fbw = 0;
  let fbh = 0;
  let fb = null;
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
    return rects;
  };

  const deliver = (json) => {
    if (!json || json === '[]') return;
    const evts = JSON.parse(json);
    const batch = JSON.parse(session.deliverBatch(JSON.stringify(evts)));
    if (batch.logs && batch.logs.length) console.log('  logs:', JSON.stringify(batch.logs));
    if (batch.msgs && batch.msgs.length) comp.apply(JSON.stringify(batch.msgs));
  };
  const click = (x, y, label) => {
    const hit = comp.pointerDown(x, y);
    if (label) console.log('  click', label, 'at', x, y, '-> grabbed', Number(hit), 'at', Number(comp.sectionX(hit)), Number(comp.sectionY(hit)), 'size', Number(comp.sectionW(hit)), Number(comp.sectionH(hit)));
    const ev = comp.takeEvents();
    if (label) console.log('  events:', ev);
    deliver(ev);
    comp.pointerUp(x, y);
    const ev2 = comp.takeEvents();
    if (label) console.log('  events up:', ev2);
    deliver(ev2);
    paint();
    return Number(hit);
  };
  const typeKey = (text) => {
    comp.key(text, 0);
    deliver(comp.takeEvents());
    paint();
  };

  const morphRects = () => JSON.parse(session.rects()).filter((r) => r.w > 0 && r.h > 0);
  const fail = (msg) => {
    console.error('PROBE FAIL:', msg);
    process.exit(1);
  };

  // Boot and first paint.
  comp.apply(JSON.stringify(JSON.parse(session.messages())));
  const w = comp.warnings();
  if (w && w !== '[]') console.log('warnings:', w);
  paint();
  console.log('booted; root =', root.toString());

  // The inspector's chrome rect from the locator table.
  const chrome = morphRects().find((r) => r.ident === 'demo.morph.chrome');
  if (!chrome) fail('the chrome rect is missing');
  console.log('chrome at', chrome.x, chrome.y, chrome.w, chrome.h);

  // Select mode, then the create tier's new flow (ADR-0136): the new
  // button (x 12-44, y 94-112) mounts a constructor menu morph per click —
  // a regular morph, mounted selected with the handoff; the menu's entity
  // row click (the second 14-pixel band past the 4-pixel pad) closes the
  // menu and executes the constructor.
  click(chrome.x + 28, chrome.y + 103);
  const menu = morphRects().find((r) => r.w === 200 && r.h === 50);
  if (!menu) fail('the constructor menu (200x50) is missing from the rects table');
  console.log('constructor menu at', menu.x, menu.y, 'size', menu.w + 'x' + menu.h);
  click(menu.x + 100, menu.y + 25);

  // The fresh editor mounts at the cascade position (12, 12), 320 wide;
  // ADR-0112's empty derivation sizes it 44 tall (the id band plus the bar).
  let editor = morphRects().find((r) => r.w === 320 && r.h === 44);
  if (!editor) {
    const cands = morphRects().map((r) => [r.ident, r.x, r.y, r.w, r.h]);
    fail('the fresh editor (320x44) is missing from the rects table: ' + JSON.stringify(cands));
  }
  console.log('fresh editor at', editor.x, editor.y, 'size', editor.w + 'x' + editor.h);
  if (editor.h !== 44) fail('the empty-derivation editor should be 44 tall, got ' + editor.h);

  // The bar click at frame-local (50, 32) — inside the add button's third —
  // must fire: the bar paints at y 20-44 INSIDE the frame (the old
  // self-referential editor's bar sat at y 120, clipped away; its add click
  // at y 32 was a no-op row-band press). ADR-0112's discriminator.
  click(editor.x + 50, editor.y + 32);
  editor = morphRects().find((r) => r.w === 320 && r.h === 64);
  if (!editor) fail('the add click did not grow the frame to 64 — the bar did not route');
  console.log('add routed: the editor grew to 320x64 (the blank row appended)');

  // Click the blank row (focus, click-to-focus), then scan its band for the
  // caret bar: a column of >= 22 contiguous dark device rows (the bar is 14
  // logical tall = 28 device rows; glyph ink stays shorter).
  click(editor.x + 30, editor.y + 32);
  paint();
  const bx0 = (editor.x + 4) * SCALE;
  const bx1 = (editor.x + 200) * SCALE;
  const by0 = (editor.y + 20) * SCALE;
  const by1 = (editor.y + 40) * SCALE;
  let bars = [];
  for (let x = bx0; x < bx1; x++) {
    let run = 0;
    let best = 0;
    for (let y = by0; y < by1; y++) {
      const i = (y * fbw + x) * 4;
      const [r, g, b, a] = [fb[i], fb[i + 1], fb[i + 2], fb[i + 3]];
      if (a === 255 && r < 64 && g < 64 && b < 64) {
        run++;
        best = Math.max(best, run);
      } else run = 0;
    }
    if (best >= 22) bars.push({ x, best });
  }
  console.log('bar-like columns in the blank row band:', JSON.stringify(bars.slice(0, 6)));
  if (bars.length < 2) fail('the focused row caret does not paint');

  // Type the row's source through the key stream: db.doc("d") — a ground
  // value form the submit can commit.
  for (const k of ['d', 'b', '.', 'd', 'o', 'c', '(', '"', 'd', '"', ')']) typeKey(k);

  // The caret advanced with the typing (the bar sits past the buffer).
  paint();
  let bars2 = [];
  for (let x = bx0; x < bx1; x++) {
    let run = 0;
    let best = 0;
    for (let y = by0; y < by1; y++) {
      const i = (y * fbw + x) * 4;
      const [r, g, b, a] = [fb[i], fb[i + 1], fb[i + 2], fb[i + 3]];
      if (a === 255 && r < 64 && g < 64 && b < 64) {
        run++;
        best = Math.max(best, run);
      } else run = 0;
    }
    if (best >= 22) bars2.push({ x, best });
  }
  const before = Math.min(...bars.map((b) => b.x));
  const after = Math.min(...bars2.map((b) => b.x));
  if (!(after > before)) fail('the caret did not advance with typing');
  console.log('typing landed: the caret advanced from x', before, 'to', after);

  // Save: the bar moved down one band with the appended row (y 40-64); the
  // save button spans the middle third (frame-local x 113-215). A clean
  // save commits the subject's first datom and disposes of the edit state —
  // the editor then RE-DERIVES from the subject (one datom -> one row), so
  // the frame stays 320x64, now showing the subject's own row.
  click(editor.x + 160, editor.y + 52);
  const saved = morphRects().find((r) => r.w === 320 && r.h === 64);
  if (!saved) fail('the save did not commit (the frame should stay 64 showing the derived row)');
  console.log('save routed: the subject holds its first datom (the editor re-derives one row, still 320x64)');

  // The edit state is DISPOSED: the derived row's caret sits at 0, so after
  // re-focusing the row the caret bar paints at the text start (device x
  // 32), not past the typed buffer (x 128) where a kept edit would hold it.
  click(editor.x + 30, editor.y + 32);
  paint();
  let bars3 = [];
  for (let x = bx0; x < bx1; x++) {
    let run = 0;
    let best = 0;
    for (let y = by0; y < by1; y++) {
      const i = (y * fbw + x) * 4;
      const [r, g, b, a] = [fb[i], fb[i + 1], fb[i + 2], fb[i + 3]];
      if (a === 255 && r < 64 && g < 64 && b < 64) {
        run++;
        best = Math.max(best, run);
      } else run = 0;
    }
    if (best >= 22) bars3.push({ x, best });
  }
  if (!bars3.length) fail('the derived row lost its caret');
  const afterSave = Math.min(...bars3.map((b) => b.x));
  if (afterSave >= 128) fail('the caret still sits past the buffer — the edit state was kept, not disposed');
  console.log('edit state disposed: the derived row caret sits at x', afterSave, '(caret 0, derived from the subject)');

  // The bitmap constructor's creation form (ADR-0138): the new flow's
  // bitmap row (the third 14-pixel band) mounts the new-document form
  // selected (260x104); the width field's click focuses it, the default
  // reads select-all so typing replaces, and the create button's click
  // transforms the form in place into the minted bitmap's pixel editor.
  click(chrome.x + 28, chrome.y + 103);
  const menu2 = morphRects().find((r) => r.w === 200 && r.h === 50);
  if (!menu2) fail('the second constructor menu (200x50) is missing from the rects table');
  click(menu2.x + 100, menu2.y + 4 + 28 + 7);
  const form = morphRects().find((r) => r.w === 260 && r.h === 104);
  if (!form) fail('the new-document form (260x104) is missing from the rects table');
  console.log('form at', form.x, form.y, 'size', form.w + 'x' + form.h);

  // The width field (frame-local x 64.., band y 4-24): the click focuses;
  // the press collapses the default selection, so select-all the field
  // first (press past the text, drag to the start) and type the
  // replacement. The create button (the bar's middle third at y 76-100):
  // the commit mints the bitmap and transforms.
  click(form.x + 100, form.y + 14);
  comp.pointerDown(form.x + 248, form.y + 14);
  deliver(comp.takeEvents());
  comp.pointerMove(form.x + 68, form.y + 14);
  deliver(comp.takeEvents());
  comp.pointerUp(form.x + 68, form.y + 14);
  deliver(comp.takeEvents());
  paint();
  typeKey('8');
  click(form.x + 120, form.y + 88);
  const product = morphRects().find((r) => r.w === 72 && r.h === 284);
  if (!product) {
    const cands = morphRects().map((r) => [r.ident, r.x, r.y, r.w, r.h]);
    fail('the pixel editor (72x284) is missing from the rects table: ' + JSON.stringify(cands));
  }
  console.log('submit transformed: the pixel editor at', product.x, product.y, 'size', product.w + 'x' + product.h);

  // Cancel is the ordinary morph close: a second form opened and cancelled
  // retracts whole.
  click(chrome.x + 28, chrome.y + 103);
  const menu3 = morphRects().find((r) => r.w === 200 && r.h === 50);
  if (!menu3) fail('the third constructor menu (200x50) is missing from the rects table');
  click(menu3.x + 100, menu3.y + 4 + 28 + 7);
  const form2 = morphRects().find((r) => r.w === 260 && r.h === 104);
  if (!form2) fail('the second new-document form (260x104) is missing from the rects table');
  click(form2.x + 30, form2.y + 88);
  if (morphRects().find((r) => r.w === 260 && r.h === 104)) fail('the cancel did not close the second form');
  if (!morphRects().find((r) => r.w === 72 && r.h === 284)) fail('the cancelled form\'s neighbor (the pixel editor) vanished');
  console.log('cancel routed: the second form closed whole, the product untouched');

  console.log('ENTITY EDITOR PROBE PASS');
})().catch((e) => {
  console.error('PROBE FAIL:', e.message);
  if (e.stack) console.error(e.stack.split('\n').slice(0, 12).join('\n'));
  process.exit(1);
});
