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
  });
  boundRef = bound;

  console.log('abi version:', bound.exports.ment_abi_version());
  // The boot sources (ADR-0088): the browser fetches these from the serving
  // origin; the smoke tool reads the same files from disk.
  const glossary = fs.readFileSync(__dirname + '/../docs/glossary.mnt', 'utf8');
  const demo = fs.readFileSync(__dirname + '/../docs/demo.mnt', 'utf8');
  const session = bound.session(log, glossary, demo, false);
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

  // The session must be restartable from the substrate's bytes.
  const session2 = bound.session(log, glossary, demo, false);
  const msgs2 = JSON.parse(session2.messages());
  if (JSON.stringify(msgs2) !== JSON.stringify(msgs)) {
    throw new Error('reload diverged from the first emission');
  }
  console.log('reload replays identically:', msgs2.length, 'messages');
  console.log('smoke PASS');
})().catch((e) => {
  console.error('smoke FAIL:', e.message);
  if (e.stack) console.error(e.stack.split('\n').slice(0, 12).join('\n'));
  process.exit(1);
});
