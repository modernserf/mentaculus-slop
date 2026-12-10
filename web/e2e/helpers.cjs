// Shared harness for the e2e probes (web/README.md § Tests). Every probe
// is an isolated run: its own static server, its own Chromium, one browser
// context — a fresh substrate per probe, so reload/reset stories stay
// inside the probes that test them. Locators go through the rects hook
// (window.__mentaculusRects): morphs are addressed by ident, so reflowing
// the demo cannot silently retarget a click.
'use strict';

const { spawn } = require('child_process');

const PORT = 8199; // probes run sequentially; one port at a time

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function start() {
  const server = spawn('python3', ['web/serve.py', String(PORT)], { stdio: 'ignore' });
  await sleep(800);
  // Required lazily so `node --check` (and reading the file) needs nothing.
  const { chromium } = require('playwright');
  const browser = await chromium.launch();
  const context = await browser.newContext({ viewport: { width: 1100, height: 760 } });
  const page = await context.newPage();
  return {
    server,
    browser,
    context,
    page,
    fails: [],
    url: `http://127.0.0.1:${PORT}/index.html`,
  };
}

async function stop(state) {
  try {
    await state.browser.close();
  } catch (_) {
    // the probe's verdict is already printed; teardown is best-effort
  }
  state.server.kill();
  if (state.fails.length) {
    console.log(`\n${state.fails.length} FAILED`);
    process.exitCode = 1;
  } else {
    console.log('\nall rows PASS');
  }
}

function check(state, name, ok, detail = '') {
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? ' — ' + detail : ''}`);
  if (!ok) state.fails.push(name);
}

async function waitForReady(page, timeoutMs = 20000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    if (await page.evaluate(() => window.__mentaculusReady === true)) return;
    await sleep(200);
  }
  throw new Error('the shell never painted (window.__mentaculusReady stayed false)');
}

async function canvasData(page) {
  return page.evaluate(() => document.getElementById('screen').toDataURL('image/png'));
}

async function waitForCanvasChange(page, prev, timeoutMs = 8000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    const now = await canvasData(page);
    if (now !== prev) return now;
    await sleep(150);
  }
  throw new Error('the canvas never changed');
}

async function waitForCanvasMatch(page, otherData, timeoutMs = 8000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    const now = await canvasData(page);
    if (now === otherData) return now;
    await sleep(150);
  }
  throw new Error('the canvas never converged with the peer window');
}

async function deltas(page) {
  return page.evaluate(() => window.__mentaculusDeltas || 0);
}

// The event round-trip (event → machine → handler → command → render →
// deltas → repaint) crosses two postMessage hops — wait it out before the
// next input, exactly the classic-Mac latency posture.
async function waitForDeltasGE(page, atLeast, timeoutMs = 8000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    if ((await deltas(page)) >= atLeast) return;
    await sleep(100);
  }
  throw new Error(`deltas never reached ${atLeast}`);
}

/// Waits for the shell to settle: no new delta batches and a stable canvas
/// across two consecutive polls. The boot's catch-up is heavy (faces upload
/// per glyph, ADR-0078), and input events dispatched while the window is
/// still chewing the catch-up's paints queue behind them — a click "sent"
/// before the settle can land seconds late, after the probe moved on. Every
/// probe gates its first interaction on this.
async function waitForSettled(page, quietMs = 300, timeoutMs = 20000) {
  const t0 = Date.now();
  let lastDeltas = -1;
  let lastCanvas = null;
  let quietSince = null;
  while (Date.now() - t0 < timeoutMs) {
    const d = await deltas(page);
    const c = await canvasData(page);
    if (d === lastDeltas && c === lastCanvas) {
      if (quietSince === null || Date.now() - quietSince >= quietMs) return;
      if (quietSince === null) quietSince = Date.now();
    } else {
      quietSince = null;
    }
    lastDeltas = d;
    lastCanvas = c;
    await sleep(150);
  }
  throw new Error('the shell never settled');
}

/// Polls the rects table until `pred` holds — the gate for state the batch
/// arithmetic cannot pin (a driver batch may split, so "the Nth delta" is
/// not always "the chord's batch"). Times out naming the last state.
async function waitForRects(page, pred, timeoutMs = 8000) {
  const t0 = Date.now();
  let rects = [];
  while (Date.now() - t0 < timeoutMs) {
    rects = await page.evaluate(() => window.__mentaculusRects || []);
    const idents = rects.map((r) => r.ident);
    if (pred(idents)) return idents;
    await sleep(100);
  }
  throw new Error(`rects never satisfied the gate (last: ${rects.map((r) => r.ident).join(',')})`);
}

/// The locator hook: the morph frames' rects, canvas-relative logical px,
/// shipped with every batch. Resolves a morph ident to its rect.
async function rectOf(page, ident, timeoutMs = 8000) {
  const t0 = Date.now();
  for (;;) {
    const rects = await page.evaluate(() => window.__mentaculusRects || []);
    const hit = rects.find((r) => r.ident === ident);
    if (hit) return hit;
    if (Date.now() - t0 > timeoutMs) {
      throw new Error(
        `no rect for ${ident} (have: ${(await page.evaluate(() => window.__mentaculusRects || []))
          .map((r) => r.ident)
          .join(', ')})`,
      );
    }
    await sleep(150);
  }
}

/// CSS px per logical px — the canvas paints at PAINT_SCALE (2) device px
/// per logical px (client.js's constant; keep the two in step) and scales
/// to the CSS box.
async function pxPerLogical(page) {
  const box = await page.locator('#screen').boundingBox();
  const devW = await page.evaluate(() => document.getElementById('screen').width);
  return { box, scale: box.width / (devW / 2) };
}

/// Clicks inside a morph by ident: the morph frame's canvas-relative rect
/// plus a logical offset within it (documented per call site — the offset
/// is the target morph's own geometry, nothing else's).
async function clickMorph(page, ident, dx, dy) {
  const rect = await rectOf(page, ident);
  const { box, scale } = await pxPerLogical(page);
  await page.mouse.click(
    box.x + (rect.x + dx) * scale,
    box.y + (rect.y + dy) * scale,
  );
}

/// Moves the pointer to a canvas-relative logical point (empty-board
/// wheel/drag anchors).
async function moveToLogical(page, x, y) {
  const { box, scale } = await pxPerLogical(page);
  await page.mouse.move(box.x + x * scale, box.y + y * scale);
}

module.exports = {
  sleep,
  start,
  stop,
  check,
  waitForReady,
  canvasData,
  waitForCanvasChange,
  waitForCanvasMatch,
  deltas,
  waitForDeltasGE,
  waitForSettled,
  rectOf,
  clickMorph,
  moveToLogical,
  pxPerLogical,
  waitForRects,
};
