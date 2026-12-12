// The inspector ladder pane over the real browser (ADR-0083): the mode
// toggle arms select mode (the toggle and its marks are database state),
// a select-mode press selects a morph and the ring paints, the peer
// window converges by log replay, and the toggle back to browse converges
// too. The chrome is located by ident through the rects hook — the only
// hardcoded geometry is the offsets *inside* the palette, documented at
// the call sites (the toggle row: browse x 8-64, select x 66-122 at
// y 22-42; ADR-0083's ladder bands).
'use strict';

const {
  start,
  stop,
  check,
  sleep,
  waitForReady,
  waitForDeltasGE,
  waitForCanvasChange,
  waitForCanvasMatch,
  canvasData,
  deltas,
  clickMorph,
  waitForSettled,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page: page1 } = state;
  page1.on('pageerror', (e) => console.log('  [page1 pageerror]', e.message));
  try {
    await page1.goto(state.url);
    await waitForReady(page1);
    await waitForSettled(page1);
    const data1 = await canvasData(page1);

    // The select toggle (frame-local 85, 32 — the select state's card,
    // x 66-122 of the toggle row y 22-42). The click executes
    // ui.screen.mode.set; the marks repaint.
    const before = await deltas(page1);
    await clickMorph(page1, 'demo.morph.chrome', 85, 32);
    await waitForDeltasGE(page1, before + 1);
    const dataSelect = await waitForCanvasChange(page1, data1);
    check(state, 'mode toggle arms select', true, `${(await deltas(page1)) - before} deltas`);

    // A press on the doc morph (offset 60, 30 — inside its
    // frame, a home-board morph so no navigation is needed) — select
    // mode commits the selection at the press and the machinery ring
    // paints (ADR-0070/0074).
    const beforeSel = await deltas(page1);
    await clickMorph(page1, 'demo.morph.home.doc', 60, 30);
    await waitForDeltasGE(page1, beforeSel + 1);
    const dataSelected = await waitForCanvasChange(page1, dataSelect);
    check(state, 'select-mode press selects and rings', true);

    // ---- window 2: mode and selection are database state ---------------
    const page2 = await state.context.newPage();
    page2.on('pageerror', (e) => console.log('  [page2 pageerror]', e.message));
    await page2.goto(state.url);
    await waitForReady(page2);
    await waitForSettled(page2);
    const data2 = await canvasData(page2);
    check(
      state,
      'mode and selection converge by log replay',
      data2 === dataSelected,
    );

    // Toggle back to browse: the marks repaint, the ring drops (the
    // assembly reverts), and the peer converges by replay.
    const beforeBrowse = await deltas(page1);
    await clickMorph(page1, 'demo.morph.chrome', 30, 32);
    await waitForDeltasGE(page1, beforeBrowse + 1);
    const dataBrowse = await waitForCanvasChange(page1, dataSelected);
    await waitForSettled(page1);
    check(
      state,
      'toggle back to browse; window 2 converges by replay',
      (await waitForCanvasMatch(page2, dataBrowse)) === dataBrowse,
    );
    await sleep(200);

    // The actions are live in browse (ADR-0085): the palette reads the
    // selection, never the mode. The close button (frame-local 104, 125 —
    // the actions row x 84-124, y 116-134, re-homed by ADR-0148's
    // re-flow) closes the doc the select-mode press left selected; the
    // commit broadcasts and the peer converges by replay. No deltas at all
    // means the old mode guard is still gating — the delta gate is the
    // assertion.
    const beforeClose = await deltas(page1);
    await clickMorph(page1, 'demo.morph.chrome', 104, 125);
    await waitForDeltasGE(page1, beforeClose + 1);
    const dataClosed = await waitForCanvasChange(page1, dataBrowse);
    check(state, 'browse acts on the selection: close commits', true);
    await waitForSettled(page1);
    check(
      state,
      'the browse close converges by replay',
      (await waitForCanvasMatch(page2, dataClosed)) === dataClosed,
    );
    await sleep(200);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
