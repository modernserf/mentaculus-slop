// Multi-selection over the real browser (ADR-0313/0314/0315/0316): the
// marquee tool arms from the palette's third mode row, an empty-plane band
// selects both graphics shapes, a shift bar-press toggles one out, a bar
// drag moves the selection's co-members together, and the inspector's close
// fans out over the set — every commit converging in a peer window.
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
  clickMorphCenter,
  clickTag,
  waitForSettled,
  waitForRect,
  waitForRects,
  rectOf,
  pxPerLogical,
  morphBarCenter,
  dragCss,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);
    const dataHome = await canvasData(page);

    // The marquee mode row dispatches through the palette and arms the
    // band posture.
    const beforeMarquee = await deltas(page);
    await clickTag(page, 'marquee');
    await waitForDeltasGE(page, beforeMarquee + 1);
    const dataMarquee = await waitForCanvasChange(page, dataHome);
    await waitForSettled(page);
    check(state, 'palette marquee row arms the band tool', dataMarquee !== dataHome);

    // Navigate to the graphics board (body click still delivers) where the
    // two selectable shapes sit.
    const beforeNav = await deltas(page);
    const dataBeforeNav = await canvasData(page);
    await clickMorphCenter(page, 'demo.morph.home.link.graphics');
    await waitForDeltasGE(page, beforeNav + 1);
    await waitForRect(page, 'demo.morph.graphics.shape.a', () => true);
    const dataGraphics = await waitForCanvasChange(page, dataBeforeNav);
    await waitForSettled(page);
    check(state, 'graphics board presents under the marquee tool', dataGraphics !== dataBeforeNav);

    // Band select: press empty plane left of the shapes and drag past both.
    const a = await rectOf(page, 'demo.morph.graphics.shape.a');
    const b = await rectOf(page, 'demo.morph.graphics.shape.b');
    const { box, scale } = await pxPerLogical(page);
    const x0 = Math.min(a.x, b.x) - 24;
    const y0 = Math.min(a.y, b.y) - 12;
    const x1 = Math.max(a.x + a.w, b.x + b.w) + 12;
    const y1 = Math.max(a.y + a.h, b.y + b.h) + 12;
    const beforeBand = await deltas(page);
    const dataBeforeBand = await canvasData(page);
    await dragCss(
      page,
      { x: box.x + x0 * scale, y: box.y + y0 * scale },
      { x: box.x + x1 * scale, y: box.y + y1 * scale },
    );
    await waitForDeltasGE(page, beforeBand + 1);
    await sleep(250);
    const dataBand = await waitForCanvasChange(page, dataBeforeBand);
    await waitForSettled(page);
    check(state, 'marquee band selects both shapes', dataBand !== dataBeforeBand);

    // Shift bar-press toggles shape a out of the set (bar = chrome arm).
    const bar = await morphBarCenter(page, 'demo.morph.graphics.shape.a');
    const beforeToggle = await deltas(page);
    const dataBeforeToggle = await canvasData(page);
    await page.keyboard.down('Shift');
    await page.mouse.click(bar.x, bar.y);
    await page.keyboard.up('Shift');
    await waitForDeltasGE(page, beforeToggle + 1);
    await sleep(250);
    const dataToggled = await waitForCanvasChange(page, dataBeforeToggle);
    await waitForSettled(page);
    check(state, 'shift bar-press toggles a selected member', dataToggled !== dataBeforeToggle);

    // Re-select both with the band, then drag shape a's bar: both frames
    // take the same delta in one commit.
    const aAgain = await rectOf(page, 'demo.morph.graphics.shape.a');
    const bAgain = await rectOf(page, 'demo.morph.graphics.shape.b');
    const beforeBand2 = await deltas(page);
    await dragCss(
      page,
      {
        x: box.x + (Math.min(aAgain.x, bAgain.x) - 24) * scale,
        y: box.y + (Math.min(aAgain.y, bAgain.y) - 12) * scale,
      },
      {
        x: box.x + (Math.max(aAgain.x + aAgain.w, bAgain.x + bAgain.w) + 12) * scale,
        y: box.y + (Math.max(aAgain.y + aAgain.h, bAgain.y + bAgain.h) + 12) * scale,
      },
    );
    await waitForDeltasGE(page, beforeBand2 + 1);
    await waitForSettled(page);

    const barAgain = await morphBarCenter(page, 'demo.morph.graphics.shape.a');
    const dataBeforeMove = await canvasData(page);
    await dragCss(page, barAgain, { x: barAgain.x + 30 * scale, y: barAgain.y + 20 * scale });
    const movedA = await waitForRect(
      page,
      'demo.morph.graphics.shape.a',
      (q) => Math.abs(q.x - (aAgain.x + 30)) < 3 && Math.abs(q.y - (aAgain.y + 20)) < 3,
    );
    const movedB = await waitForRect(
      page,
      'demo.morph.graphics.shape.b',
      (q) => Math.abs(q.x - (bAgain.x + 30)) < 3 && Math.abs(q.y - (bAgain.y + 20)) < 3,
    );
    await waitForSettled(page);
    const dataMoved = await canvasData(page);
    check(
      state,
      'bar drag moves every selected member together',
      movedA.x !== aAgain.x && movedB.x !== bAgain.x && dataMoved !== dataBeforeMove,
    );

    // Close fans out over the set: both shapes leave the frame table.
    const beforeClose = await deltas(page);
    const dataBeforeClose = await canvasData(page);
    await clickTag(page, 'close');
    await waitForDeltasGE(page, beforeClose + 1);
    await waitForRects(
      page,
      (idents) =>
        !idents.includes('demo.morph.graphics.shape.a') &&
        !idents.includes('demo.morph.graphics.shape.b'),
    );
    await sleep(250);
    const dataClosed = await waitForCanvasChange(page, dataBeforeClose);
    check(state, 'inspector close fans out over the selection', dataClosed !== dataBeforeClose);

    // Peer convergence through every commit by log replay.
    const peer = await state.context.newPage();
    peer.on('pageerror', (e) => console.log('  [peer pageerror]', e.message));
    await peer.goto(state.url);
    await waitForReady(peer);
    await waitForSettled(peer);
    const finalData = await canvasData(page);
    const peerData = await waitForCanvasMatch(peer, finalData);
    check(state, 'selection state converges in a peer window', peerData === finalData);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
