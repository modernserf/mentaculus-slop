// Shared harness for the e2e probes (web/README.md § Tests). Every probe
// is an isolated run: its own static server, its own Chromium, one browser
// context — a fresh substrate per probe, so reload/reset stories stay
// inside the probes that test them. Locators are identity, never geometry
// (ADR-0160): morphs are addressed by ident through the rects hook
// (window.__mentaculusRects), tagged sections by tag through the sections
// hook (window.__mentaculusSections), so reflowing the demo cannot
// silently retarget a click.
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

/// The readiness wait: the worker boots the machine from source (the
/// glossary and demo are parsed and replayed in WASM), which dominated by
/// the load can take tens of seconds on a slow host — the budget is the
/// boot's, not a paint's, so it is generous by design.
async function waitForReady(page, timeoutMs = 60000) {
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

/// Clicks a morph frame's center by ident — the morph-level addressing
/// (the frame-is-the-button db.command links, the select-mode press that
/// addresses the morph as a whole). The center is the one point of the
/// frame that is definitionally the morph's; nothing else is spelled.
async function clickMorphCenter(page, ident) {
  const rect = await rectOf(page, ident);
  const { box, scale } = await pxPerLogical(page);
  await page.mouse.click(
    box.x + (rect.x + rect.w / 2) * scale,
    box.y + (rect.y + rect.h / 2) * scale,
  );
}

/// The machinery window bar's center for a morph frame — the 16px
/// outside-the-frame sibling spanning `y-16..y` (ADR-0250).
async function morphBarCenter(page, ident) {
  const rect = await rectOf(page, ident);
  const { box, scale } = await pxPerLogical(page);
  return {
    x: box.x + (rect.x + rect.w / 2) * scale,
    y: box.y + (rect.y - 8) * scale,
  };
}

/// A resize ring corner point for a morph frame — the 4px stroke band
/// outside the frame (ADR-0250/0252). `corner` is 'tl' or 'br'. The top
/// corner nub sits outside the bar's frame-width span.
async function morphRingCorner(page, ident, corner = 'br') {
  const rect = await rectOf(page, ident);
  const { box, scale } = await pxPerLogical(page);
  const x = corner === 'tl' ? rect.x - 2 : rect.x + rect.w + 2;
  const y = corner === 'tl' ? rect.y - 2 : rect.y + rect.h + 2;
  return { x: box.x + x * scale, y: box.y + y * scale };
}

/// Drags between two CSS-pixel points (a press, a move, a release).
async function dragCss(page, from, to, steps = 4) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  for (let i = 1; i <= steps; i++) {
    await page.mouse.move(
      from.x + ((to.x - from.x) * i) / steps,
      from.y + ((to.y - from.y) * i) / steps,
    );
  }
  await page.mouse.up();
}

/// Polls the rects table until the morph's rect satisfies `pred`.
async function waitForRect(page, ident, pred, timeoutMs = 8000) {
  const t0 = Date.now();
  let last = null;
  while (Date.now() - t0 < timeoutMs) {
    const rect = await rectOf(page, ident, 500).catch(() => null);
    last = rect;
    if (rect && pred(rect)) return rect;
    await sleep(100);
  }
  throw new Error(`rect for ${ident} never satisfied the gate (last: ${JSON.stringify(last)})`);
}

/// Polls the sections table until the tag is present — the gate for
/// presence assertions (the table ships with every batch, so presence is
/// pollable observable state, never a sleep). `ident` scopes to one
/// morph's sections when a screen genuinely carries collisions.
async function waitForTag(page, tag, ident, timeoutMs = 8000) {
  const t0 = Date.now();
  for (;;) {
    const hits = await sectionsByTag(page, tag);
    const found = ident ? hits.filter((s) => s.ident === ident) : hits;
    if (found.length) return found;
    if (Date.now() - t0 > timeoutMs) {
      throw new Error(
        `no section tagged ${tag}${ident ? ' in ' + ident : ''} (have: ${(
          await page.evaluate(() => window.__mentaculusSections || [])
        )
          .map((s) => s.tag)
          .join(', ')})`,
      );
    }
    await sleep(150);
  }
}

/// All sections carrying the tag — ambiguity is data (two boards can each
/// carry `close`); nothing here auto-picks. `ident` scopes by owning morph.
async function sectionsByTag(page, tag, ident) {
  const hits = (await page.evaluate(() => window.__mentaculusSections || [])).filter(
    (s) => s.tag === tag,
  );
  return ident ? hits.filter((s) => s.ident === ident) : hits;
}

/// Clicks the tagged section's center — a real pointer event through the
/// compositor's hit-test (which retargets to the capturing section and
/// rides the tag's commit), never a synthesized delivery. Fails loudly on
/// zero or multiple matches, listing the owning idents — a collision is
/// exactly when a probe must say which target it means, via the `ident`
/// scope.
async function clickTag(page, tag, ident) {
  const hits = await sectionsByTag(page, tag, ident);
  if (hits.length === 0) {
    const have = (await page.evaluate(() => window.__mentaculusSections || []))
      .map((s) => s.tag)
      .join(', ');
    throw new Error(`no section tagged ${tag}${ident ? ' in ' + ident : ''} (have: ${have})`);
  }
  if (hits.length > 1) {
    throw new Error(
      `${hits.length} sections tagged ${tag} — scope by owning morph: ${hits
        .map((s) => s.ident)
        .join(', ')}`,
    );
  }
  const hit = hits[0];
  const { box, scale } = await pxPerLogical(page);
  await page.mouse.click(
    box.x + (hit.x + hit.w / 2) * scale,
    box.y + (hit.y + hit.h / 2) * scale,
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
  clickMorphCenter,
  sectionsByTag,
  clickTag,
  waitForTag,
  moveToLogical,
  pxPerLogical,
  waitForRects,
  morphBarCenter,
  morphRingCorner,
  dragCss,
  waitForRect,
};
