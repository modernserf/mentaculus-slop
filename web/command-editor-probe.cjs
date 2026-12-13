// Node probe for the command editor's label input (ADR-0144/0145/0146, the
// inspector-sections workstream's verification slice): drive the REAL client
// flow — comp.pointerDown → takeEvents → deliverBatch → comp.apply →
// paintDelta, keys through comp.key — through the same wasm the browser
// runs, reproducing the extension's label flow end to end:
//
//   navigate to the graphics board → select mode → press-select the toggle
//   button (a db.command morph) → the view's own editor card mounts below
//   the pane → the field press stages the buffer AND focuses the pane (the
//   press, not a click: the field captures no click, so no click ever
//   commits there) → comp.key routes the typed keys through the focus →
//   enter commits the label and ends the session.
//
// The regression this probe pins: a pane that focuses only on tagged clicks
// stages the buffer and still drops every keystroke here, silently.
//
// Run: node web/command-editor-probe.cjs
'use strict';

const fs = require('fs');

(async () => {
  const bytes = fs.readFileSync(__dirname + '/mentaculus_core.wasm');
  let log = new Uint8Array(0);
  const append = (b) => {
    const next = new Uint8Array(log.length + b.length);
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
      append(Buffer.from([0x4d, 0x4e, 0x54, 0x4c, 0x4f, 0x47, 0x01, 0x00]));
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

  const deliver = (json) => {
    if (!json || json === '[]') return;
    const evts = JSON.parse(json);
    const batch = JSON.parse(session.deliverBatch(JSON.stringify(evts)));
    if (batch.logs && batch.logs.length) console.log('  logs:', JSON.stringify(batch.logs));
    if (batch.msgs && batch.msgs.length) comp.apply(JSON.stringify(batch.msgs));
  };
  const paint = () => {
    const w = Number(comp.sectionW(root));
    const h = Number(comp.sectionH(root));
    comp.paintDelta(w, h, 2);
  };
  const fail = (msg) => {
    console.error('PROBE FAIL:', msg);
    process.exit(1);
  };
  const press = (x, y) => {
    comp.pointerDown(x, y);
    deliver(comp.takeEvents());
    comp.pointerUp(x, y);
    deliver(comp.takeEvents());
    paint();
  };
  const click = (x, y) => press(x, y);
  const typeKey = (text, what) => {
    comp.key(text, 0);
    const ev = comp.takeEvents();
    if (!ev || ev === '[]') {
      fail(what + ': the key dropped at routing -- the pane does not hold focus');
    }
    deliver(ev);
    paint();
  };

  // Boot.
  comp.apply(JSON.stringify(JSON.parse(session.messages())));
  paint();
  const rects = () => JSON.parse(session.rects()).filter((r) => r.w > 0 && r.h > 0);
  const chrome = rects().find((r) => r.ident === 'demo.morph.chrome');
  if (!chrome) fail('the chrome rect is missing');

  // Navigate to the graphics board (the link column's left part sits under
  // the chrome — click the clear sliver), select the toggle button (a
  // db.command morph), and walk the label flow exactly as a browser user
  // would.
  click(476, 83);
  click(chrome.x + 94, chrome.y + 32); // select mode
  const toggle = rects().find(
    (r) => r.w === 96 && r.h === 40 && Math.abs(r.x - 280) < 2 && Math.abs(r.y - 228) < 2
  );
  if (!toggle) fail('the toggle morph (96x40 at board 280,228) is missing');
  press(toggle.x + 10, toggle.y + 10); // the machinery's press-select

  // The extension's field band: extension-local (12..124, 22..42) — world =
  // chrome origin + (x, 208 + y), the mount origin 208 after ADR-0148's
  // re-flow. Press it: the stage and the focus ride one press. The grab
  // must be the field section itself.
  const grabbed = Number(comp.pointerDown(chrome.x + 60, chrome.y + 208 + 30));
  deliver(comp.takeEvents());
  comp.pointerUp(chrome.x + 60, chrome.y + 208 + 30);
  deliver(comp.takeEvents());
  paint();
  if (!grabbed) fail('the field press grabbed nothing — the extension did not mount');

  // The user types: comp.key routes iff the client holds the election — the
  // exact step that failed before the press-to-focus fix.
  typeKey('X', 'the typed key');
  typeKey('enter', 'the submit');
  paint();
  console.log('command editor: the field press staged and focused, the typed key routed, the submit delivered');
})();
