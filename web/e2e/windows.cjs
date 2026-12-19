// The multi-window invariants (ADR-0051 decision 1): two windows on one
// origin, one SharedWorker — catch-up by log replay, cross-window input
// convergence, and the pan gestures committing as database state with the
// peer converging by replay. Both windows live in one browser context.
'use strict';

const {
  start,
  stop,
  check,
  sleep,
  waitForReady,
  waitForDeltasGE,
  waitForCanvasMatch,
  canvasData,
  deltas,
  clickMorphCenter,
  clickTag,
  moveToLogical,
  waitForSettled,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page: page1 } = state;
  page1.on('pageerror', (e) => console.log('  [page1 pageerror]', e.message));
  try {
    // Window 1 navigates to the text board and types — the state window 2
    // must catch up to.
    await page1.goto(state.url);
    await waitForReady(page1);
    await waitForSettled(page1);
    // The text board's link (a db.command link: a center click) and the
    // editor field, by its tag — identity, not geometry (ADR-0160).
    await clickMorphCenter(page1, 'demo.morph.home.link.text');
    await waitForDeltasGE(page1, (await deltas(page1)) + 1);
    await sleep(400);
    const dataTyped = await canvasData(page1); // the baseline: post-nav, pre-focus
    const before = await deltas(page1);
    await clickTag(page1, 'field');
    await waitForDeltasGE(page1, before + 1);
    await page1.keyboard.type('hello');
    await waitForDeltasGE(page1, before + 6);
    // settle before capturing the baseline: the deltas gate counts received
    // batches, and a batch in flight (or split) would make this a mid-typing
    // capture window 2 can never converge to (it plays the whole log)
    await waitForSettled(page1);
    const dataAfterType = await canvasData(page1);

    // ---- window 2: catch-up replay converges (decision 1) ---------------
    const page2 = await state.context.newPage();
    page2.on('pageerror', (e) => console.log('  [page2 pageerror]', e.message));
    await page2.goto(state.url);
    await waitForReady(page2);
    await waitForSettled(page2);
    const data2 = await canvasData(page2);
    check(state, 'window 2 catches up by log replay', data2 === dataAfterType);

    // Type on window 2; window 1 converges.
    const before2 = await deltas(page2);
    await clickTag(page2, 'field');
    await waitForDeltasGE(page2, before2 + 1);
    await page2.keyboard.type('!');
    await waitForDeltasGE(page2, before2 + 2);
    let data1b;
    const t0 = Date.now();
    while (Date.now() - t0 < 8000) {
      data1b = await canvasData(page1);
      const data2b = await canvasData(page2);
      if (data1b !== dataAfterType && data1b === data2b) break;
      await sleep(200);
    }
    check(state, 'window 2 input; window 1 converges', data1b === (await canvasData(page2)));

    // ---- the scroll gesture: wheel + drag-pan (ADR-0055) ---------------
    // Wheel over an empty stretch of board: provisional pan per tick, one
    // commit on settle — the origin is database state, so window 2 must
    // converge by replay, not by gesture.
    const beforeScroll = await canvasData(page1);
    await moveToLogical(page1, 300, 150);
    await page1.mouse.wheel(0, 60);
    await sleep(900); // the 150ms settle + the commit round trip
    const dataScrolled = await canvasData(page1);
    const data2s = await waitForCanvasMatch(page2, dataScrolled);
    check(
      state,
      'wheel pan commits as database state; window 2 converges',
      dataScrolled !== beforeScroll && data2s === dataScrolled,
    );

    // Drag-pan: press on empty board (the plane wins the press), drag with
    // provisional feedback, release — one semantic commit. Against the
    // wheel's direction: that row moved the origin down, so this drag must
    // move the page back (the clamp floor is real state; the interactive
    // scroll slack widens the far ceiling, ADR-0258).
    const beforeDrag = await canvasData(page1);
    await moveToLogical(page1, 300, 30);
    await page1.mouse.down();
    await moveToLogical(page1, 270, 6);
    await page1.mouse.up();
    await sleep(900);
    const dataDragged = await canvasData(page1);
    const data2d = await waitForCanvasMatch(page2, dataDragged);
    check(
      state,
      'drag-pan commits as database state; window 2 converges',
      dataDragged !== beforeDrag && data2d === dataDragged,
    );
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
