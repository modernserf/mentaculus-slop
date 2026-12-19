// Node smoke test for the WASM core (web/mentaculus_core.wasm): boot a
// session over a fresh in-memory substrate, render, deliver one routed
// event, read the rects table, and verify the delta batch. The wasm build's
// first gate — no browser needed (the browser probes live in web/e2e/).
//
// Run: node web/smoke-node.cjs
'use strict';

const fs = require('fs');
const MAGIC = Buffer.from([0x4d, 0x4e, 0x54, 0x4c, 0x4f, 0x47, 0x01, 0x00]);

(async () => {
  const bytes = fs.readFileSync(__dirname + '/mentaculus_core.wasm');
  // An in-memory substrate (the worker's storage bindings byte-match it).
  let log = new Uint8Array(0);
  const append = (b) => {
    const next = new Uint8Array(log.length + b.length);
    next.set(log);
    next.set(b, log.length);
    log = next;
  };
  // The loader is a plain script (importScripts-compatible), so eval it
  // against a stand-in global and take the factory off it.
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

  console.log('abi version:', bound.exports.ment_abi_version());
  // The boot sources (ADR-0088): the browser fetches these from the serving
  // origin; the smoke tool reads the same files from disk.
  const { readBootSources } = require('./node-boot-sources.cjs');
  const sources = readBootSources();
  const session = bound.session(log, sources, false);
  const msgs = JSON.parse(session.messages());
  console.log('booted: messages =', msgs.length, 'root =', session.root());
  if (!msgs.length || !session.root()) throw new Error('empty boot emission');

  // Protocol ids come back as BigInt (u64 across the ABI); the wire takes
  // numbers, and these ids are small (tree positions, not entities).
  const root = Number(session.root());
  const batch = session.deliverBatch(
    JSON.stringify([{ section: root, kind: { PointerDown: [100, 30] } }]),
  );
  const deltas = JSON.parse(batch).msgs;
  console.log('delivered a pointer.down at the root (drops — no captures); deltas =', deltas.length);

  // The locator hook (testing.md): the fresh demo's morph frames with
  // canvas-relative rects, refreshed with every batch.
  const rects = JSON.parse(session.rects());
  if (!rects.length || !rects.every((r) => r.ident && Number.isFinite(r.x) && Number.isFinite(r.y) && r.w > 0 && r.h > 0)) {
    throw new Error('rects table missing or malformed: ' + JSON.stringify(rects));
  }
  console.log('rects:', rects.length, 'morph frames —', rects.map((r) => r.ident).join(', '));

  // The second locator hook (ADR-0160): the tagged sections' rects — the
  // fresh demo's chrome carries the control tags, the board's tagged
  // fields ride with their owning morphs.
  const sections = JSON.parse(session.sections());
  if (
    !sections.length ||
    !sections.every(
      (s) =>
        typeof s.tag === 'string' &&
        typeof s.ident === 'string' &&
        Number.isFinite(s.x) &&
        Number.isFinite(s.y) &&
        s.w > 0 &&
        s.h > 0,
    )
  ) {
    throw new Error('sections table missing or malformed: ' + JSON.stringify(sections));
  }
  const selectCard = sections.find((s) => s.tag === 'select' && s.ident === 'demo.morph.chrome');
  if (!selectCard) {
    throw new Error(
      'no select card in the sections table: ' + JSON.stringify(sections.map((s) => s.tag)),
    );
  }
  // the tagged card sits inside its chrome frame — the rects hook's own
  // join must agree on the owning morph
  const chrome = rects.find((r) => r.ident === 'demo.morph.chrome');
  if (
    selectCard.x < chrome.x ||
    selectCard.y < chrome.y ||
    selectCard.x + selectCard.w > chrome.x + chrome.w ||
    selectCard.y + selectCard.h > chrome.y + chrome.h
  ) {
    throw new Error('the select card escapes its chrome frame: ' + JSON.stringify(selectCard));
  }
  console.log('sections:', sections.length, 'tagged sections —', sections.map((s) => s.tag).join(', '));

  // The external layer toggle (ADR-0076): the chrome toggle commits the
  // stamped command machinery-side and the delta batch drops the chrome
  // frames; the toggle back re-presents them.
  const chromeIdent = 'demo.morph.chrome';
  const chromeCount = (batch) =>
    JSON.parse(session.rects()).filter((r) => r.ident === chromeIdent).length;
  if (chromeCount() !== 1) throw new Error('chrome missing before the toggle');
  JSON.parse(session.layerToggle(1)); // chrome hidden
  if (chromeCount() !== 0) throw new Error('chrome still presented after layerToggle(1)');
  JSON.parse(session.layerToggle(1)); // chrome shown again
  if (chromeCount() !== 1) throw new Error('chrome missing after the toggle back');
  console.log('layer toggle: chrome hid and returned through the stamped command');

  // The spring-loaded select (ADR-0084): the held-Control chord's commands
  // open and close select mode — the rings assemble into the scene and
  // drop again — and the ownership rule holds: a release at rest is the
  // no-op suppression, zero deltas.
  const springOpen = JSON.parse(session.springSelect(1));
  if (!springOpen.msgs || !springOpen.msgs.length) {
    throw new Error('spring open emitted no deltas');
  }
  const springClose = JSON.parse(session.springSelect(0));
  if (!springClose.msgs || !springClose.msgs.length) {
    throw new Error('spring close emitted no deltas');
  }
  const springIdle = JSON.parse(session.springSelect(0));
  if (springIdle.msgs && springIdle.msgs.length) {
    throw new Error('the release at rest emitted deltas');
  }
  console.log('spring select: opened and closed through the stamped commands, idempotent at rest');

  // The wake trigger (ADR-0231): the fresh demo has no subscribed view, so
  // the assembled tick interval is 0 and a direct wake is a no-op (no
  // deltas, no transaction) — the timer stays idle when idle.
  if (session.tickMs() !== 0) {
    throw new Error(`unexpected tick interval on the fresh demo: ${session.tickMs()}`);
  }
  const wakeIdle = JSON.parse(session.wake(1700000000));
  if (wakeIdle.msgs && wakeIdle.msgs.length) {
    throw new Error('an unsubscribed board re-rendered on wake');
  }
  console.log('wake: idle on an unsubscribed board (tickMs 0, wake emits nothing)');

  // The session must be restartable from the substrate's bytes.
  const session2 = bound.session(log, sources, false);
  const msgs2 = JSON.parse(session2.messages());
  if (JSON.stringify(msgs2) !== JSON.stringify(msgs)) {
    throw new Error('reload diverged from the first emission');
  }
  console.log('reload replays identically:', msgs2.length, 'messages');

  // The clock (ADR-0232): presenting the clock board arms the 1 s timer,
  // the first seed paints the clock face, and a wake advances it with no
  // transaction; the same second is quiet. The board link's frame section
  // is located from the boot log's section tree by its stored geometry
  // (the link sits in the off-screen third home column).
  const clockLink = msgs
    .map((m) => m.UpsertSection)
    .find(
      (s) =>
        s &&
        s.position.x === 688 &&
        s.position.y === 156 &&
        s.size.w === 148 &&
        s.size.h === 30,
    );
  if (!clockLink) throw new Error('the clock home link section is missing from the boot log');
  const nav = JSON.parse(
    session.deliverBatch(
      JSON.stringify([
        { section: Number(clockLink.id), kind: { Click: { at: { x: 10.0, y: 10.0 }, tag: null } } },
      ]),
    ),
  );
  if (!nav.msgs || !nav.msgs.length) throw new Error('the clock link navigation emitted nothing');
  if (session.tickMs() !== 1000) {
    throw new Error(`the clock board did not arm tickMs 1000: ${session.tickMs()}`);
  }
  if (!JSON.parse(session.rects()).some((r) => r.ident === 'demo.morph.clock')) {
    throw new Error('the clock morph is missing after navigating to its board');
  }
  const firstWake = JSON.parse(session.wake(1700000000));
  if (!firstWake.msgs || !firstWake.msgs.length) {
    throw new Error('the first clock wake emitted no deltas');
  }
  const sameSecond = JSON.parse(session.wake(1700000000));
  if (sameSecond.msgs && sameSecond.msgs.length) {
    throw new Error('a same-second wake emitted deltas');
  }
  const nextSecond = JSON.parse(session.wake(1700000001));
  if (!nextSecond.msgs || !nextSecond.msgs.length) {
    throw new Error('the next clock second emitted no deltas');
  }
  console.log('clock: board navigation arms tickMs 1000; wakes advance and same-second is quiet');

  // The step phase over the wire and ABI (ADR-0225, ADR-0233): a section's
  // step prop round-trips through JSON, the compositor latches the browser
  // clock and exposes the rAF gate, wrap mode loops without a last frame, and
  // reduced motion pins the static posture. The JSON deliberately omits the
  // step field (and the later cycle field) on the old section to pin the
  // serde defaults for logs recorded before the props.
  const comp = bound.compositor();
  const sec = (extra) =>
    `{"UpsertSection":{"id":1,"position":{"x":0.0,"y":0.0},"size":{"w":8.0,"h":8.0},"capture":[],"children":[],"caret":null,"tag":null,"pressed":null,"drag":false,"slider":null,"playhead":null${extra}}}`;
  comp.apply(JSON.stringify([JSON.parse(sec(''))]));
  comp.apply(JSON.stringify([JSON.parse(sec(',"step":{"nonce":7,"steps":2,"duration_ms":100}'))]));
  comp.stepPhase(1, 0, 0);
  if (!comp.stepping()) throw new Error('step phase did not start at frame 0');
  comp.stepPhase(1, 50, 0);
  if (!comp.stepping()) throw new Error('step phase stopped mid-frame');
  comp.stepPhase(1, 100, 0);
  if (comp.stepping()) throw new Error('step phase did not clamp at the last frame');
  comp.stepPhase(1, 0, 1);
  if (comp.stepping()) throw new Error('reduced motion did not pin the final frame');

  // Wrap mode (ADR-0233): the loop keeps the rAF gate alive past the old
  // clamp point and reduced motion still stops it.
  comp.apply(
    JSON.stringify([
      JSON.parse(sec(',"step":{"nonce":7,"steps":2,"duration_ms":100,"wrap":0}')),
    ]),
  );
  comp.stepPhase(1, 0, 0);
  if (!comp.stepping()) throw new Error('wrap step did not start at frame 0');
  comp.stepPhase(1, 500, 0);
  if (!comp.stepping()) throw new Error('wrap step stopped looping');
  comp.stepPhase(1, 0, 1);
  if (comp.stepping()) throw new Error('reduced motion did not stop the wrap loop');

  // Palette cycle (ADR-0234): the wire carries ui.cycle's decoded fields, a
  // multi-entry cycle keeps the rAF gate alive, and reduced motion stops it.
  comp.apply(
    JSON.stringify([
      JSON.parse(sec(',"cycle":{"period_ms":100,"origin":0,"run":4}')),
    ]),
  );
  comp.stepPhase(1, 0, 0);
  if (!comp.stepping()) throw new Error('cycle phase did not start');
  comp.stepPhase(1, 1000, 0);
  if (!comp.stepping()) throw new Error('cycle phase stopped looping');
  comp.stepPhase(1, 1000, 1);
  if (comp.stepping()) throw new Error('reduced motion did not stop the cycle');
  console.log('step/cycle phases: wire, clock latch, clamp/wrap, and reduced motion');
  // Text ingress (ADR-0249): a focused section capturing ui.event.text
  // receives the paste text verbatim through the compositor queue.
  comp.apply(
    JSON.stringify([
      JSON.parse(sec(',"capture":["ui.event.text"]')),
      { SetFocus: 1 },
    ]),
  );
  comp.takeEvents();
  comp.text('paste\ntext');
  const textEvents = JSON.parse(comp.takeEvents());
  if (
    textEvents.length !== 1 ||
    !textEvents[0].kind ||
    textEvents[0].kind.Text !== 'paste\ntext'
  ) {
    throw new Error('text ingress did not deliver: ' + JSON.stringify(textEvents));
  }
  console.log('text ingress: focused capturing section receives ui.event.text');
  console.log('smoke PASS');
})().catch((e) => {
  console.error('smoke FAIL:', e.message);
  if (e.stack) console.error(e.stack.split('\n').slice(0, 12).join('\n'));
  process.exit(1);
});
