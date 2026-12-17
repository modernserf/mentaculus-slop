// The match-3 step phase over the real browser (ADR-0225): navigate to the
// games board, click a legal opening gap, and watch the stored cascade frames
// play through the compositor clock to the settled final frame; a second
// window catches up by log replay and replays the same frames from its own
// first paint, converging when both settle. Locators are identity (ADR-0160):
// the morph by ident through the rects hook and the board section by tag
// through the sections hook, never geometry.
'use strict';

const {
  start,
  stop,
  check,
  sleep,
  waitForReady,
  waitForSettled,
  waitForDeltasGE,
  deltas,
  canvasData,
  clickMorphCenter,
  sectionsByTag,
  pxPerLogical,
  waitForTag,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);

    // Home's games link (a db.command morph: a center click) navigates to
    // the games board mounting the play instance.
    const beforeNav = await deltas(page);
    await clickMorphCenter(page, 'demo.morph.home.link.games');
    await waitForDeltasGE(page, beforeNav + 1);
    await waitForTag(page, 'board', 'demo.morph.games.match3');
    await waitForSettled(page);
    const board = (await sectionsByTag(page, 'board', 'demo.morph.games.match3'))[0];
    const { box, scale } = await pxPerLogical(page);
    const pre = await canvasData(page);
    const beforeSwap = await deltas(page);

    // The opening board's legal gap (0,1)-(1,1): board-local x 42 (margin 8
    // + tile 32 + half gap 2), y 60 (margin 8 + row pitch 36 + half tile 16).
    await page.mouse.click(box.x + (board.x + 42) * scale, box.y + (board.y + 60) * scale);
    await waitForDeltasGE(page, beforeSwap + 1);

    // The cascade plays frame by frame: sample the canvas until it has held
    // still after at least one change (each step is 120 ms, the whole
    // playback under a second beyond the commit's own render time).
    const seen = new Set();
    let last = null;
    let stable = 0;
    const t0 = Date.now();
    while (Date.now() - t0 < 6000) {
      const c = await canvasData(page);
      if (c !== last) {
        seen.add(c);
        last = c;
        stable = 0;
      } else {
        stable++;
        if (seen.size >= 2 && stable >= 8) break;
      }
      await sleep(60);
    }
    check(state, 'a gap click commits and the cascade plays through frames', seen.size >= 3, `${seen.size} distinct frames`);
    const settled = last;
    check(state, 'playback settles on the changed final frame', settled !== null && settled !== pre);

    // Window 2 joins after the commit: catch-up replays the settled state and
    // its own clock plays the stored frames to the same final canvas.
    const peer = await state.context.newPage();
    peer.on('pageerror', (e) => console.log('  [peer pageerror]', e.message));
    await peer.goto(state.url);
    await waitForReady(peer);
    let matched = false;
    const t1 = Date.now();
    while (Date.now() - t1 < 12000) {
      if ((await canvasData(peer)) === settled) {
        matched = true;
        break;
      }
      await sleep(120);
    }
    check(state, 'a second window replays and converges on the settled frame', matched);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
