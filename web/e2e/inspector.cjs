// The inspector ladder pane over the real browser (ADR-0083): the mode
// toggle arms select mode (the toggle and its marks are database state),
// a select-mode press selects a morph and the ring paints, the peer
// window converges by log replay, and the toggle back to browse converges
// too. Locators are identity (ADR-0160): the palette's controls by tag
// through the sections hook (the dispatch names ADR-0126 stamped), the
// select-mode press by morph ident (it addresses the morph as a whole).
'use strict';

const { start, stop, check, sleep, waitForReady, waitForDeltasGE, waitForCanvasChange, waitForCanvasMatch, canvasData, deltas, clickMorphCenter, clickTag, waitForTag, waitForSettled } = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page: page1 } = state;
  page1.on('pageerror', (e) => console.log('  [page1 pageerror]', e.message));
  try {
    await page1.goto(state.url);
    await waitForReady(page1);
    await waitForSettled(page1);
    const data1 = await canvasData(page1);

    // The select toggle, by its tag (ADR-0160): the click executes
    // ui.screen.mode.set; the marks repaint.
    const before = await deltas(page1);
    await clickTag(page1, 'select');
    await waitForDeltasGE(page1, before + 1);
    const dataSelect = await waitForCanvasChange(page1, data1);
    check(state, 'mode toggle arms select', true, `${(await deltas(page1)) - before} deltas`);

    // A press on the doc morph — addressed as the morph (the select-mode
    // press selects the whole frame), a center click inside it, a
    // home-board morph so no navigation is needed — select mode commits
    // the selection at the press and the machinery ring paints
    // (ADR-0070/0074).
    const beforeSel = await deltas(page1);
    await clickMorphCenter(page1, 'demo.caption.board');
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
    check(state, 'mode and selection converge by log replay', data2 === dataSelected);

    // Toggle back to browse: the marks repaint, the ring drops (the
    // assembly reverts), and the peer converges by replay.
    const beforeBrowse = await deltas(page1);
    await clickTag(page1, 'browse');
    await waitForDeltasGE(page1, beforeBrowse + 1);
    const dataBrowse = await waitForCanvasChange(page1, dataSelected);
    await waitForSettled(page1);
    check(state, 'toggle back to browse; window 2 converges by replay', (await waitForCanvasMatch(page2, dataBrowse)) === dataBrowse);
    await sleep(200);

    // The actions are live in browse (ADR-0085): the palette reads the
    // selection it displays, whatever the mode. The close button, by its
    // tag, closes the doc the select-mode press left selected; the commit
    // broadcasts and the peer converges by replay. No deltas at all means
    // the old mode guard is still gating — the delta gate is the
    // assertion.
    const beforeClose = await deltas(page1);
    await clickTag(page1, 'close');
    await waitForDeltasGE(page1, beforeClose + 1);
    const dataClosed = await waitForCanvasChange(page1, dataBrowse);
    check(state, 'browse acts on the selection: close commits', true);
    await waitForSettled(page1);
    check(state, 'the browse close converges by replay', (await waitForCanvasMatch(page2, dataClosed)) === dataClosed);
    await sleep(200);

    // The screen picker (ADR-0289/0293): the screen cell opens the roster,
    // picking the dark screen activates it (its own chrome renders), and
    // picking the root row returns. Every step is a real routed click and
    // a stamped transaction.
    const beforeScreenPicker = await deltas(page1);
    await clickTag(page1, 'screen', 'demo.morph.chrome');
    await waitForDeltasGE(page1, beforeScreenPicker + 1);
    await waitForTag(page1, 'ui.screen.root.dark');
    const beforeDark = await deltas(page1);
    await clickTag(page1, 'ui.screen.root.dark');
    await waitForDeltasGE(page1, beforeDark + 1);
    await waitForTag(page1, 'screen', 'demo.morph.chrome.dark');
    check(state, 'screen picker activates the dark screen', true);
    const beforeBack = await deltas(page1);
    await clickTag(page1, 'screen', 'demo.morph.chrome.dark');
    await waitForDeltasGE(page1, beforeBack + 1);
    await waitForTag(page1, 'ui.screen.root');
    const beforeRoot = await deltas(page1);
    await clickTag(page1, 'ui.screen.root');
    await waitForDeltasGE(page1, beforeRoot + 1);
    await waitForTag(page1, 'screen', 'demo.morph.chrome');
    check(state, 'screen picker returns to the root screen', true);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
