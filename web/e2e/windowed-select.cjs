// The windowed-select posture over the real browser (ADR-0250/0251/0252):
// select mode arms the board layer's windowed posture while screen chrome
// stays always windowed and interactive. Rows exercise the palette toggle
// dispatch in select mode, body clicks navigating, a field taking the caret
// and typing, a slider sliding, the machinery window bar moving the morph,
// the resize ring's corner resizing it, and peer convergence by log replay.
// Locators are identity (ADR-0160): morphs by ident through the rects hook,
// tagged controls and fields by tag through the sections hook; the bar and
// ring points are derived from the frame rect by the chrome geometry
// helpers, never spelled as absolute coordinates.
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
  rectOf,
  pxPerLogical,
  morphBarCenter,
  morphRingCorner,
  dragCss,
  moveToLogical,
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

    // A peer window joins early; the final row asserts it converged by log
    // replay through every committed leg below.
    const peer = await state.context.newPage();
    peer.on('pageerror', (e) => console.log('  [peer pageerror]', e.message));
    await peer.goto(state.url);
    await waitForReady(peer);
    await waitForSettled(peer);

    // Palette select toggle dispatches in browse and arms the board tool.
    const beforeSelect = await deltas(page);
    await clickTag(page, 'select');
    await waitForDeltasGE(page, beforeSelect + 1);
    const dataSelect = await waitForCanvasChange(page, dataHome);
    await waitForSettled(page);
    check(state, 'palette select toggle arms select mode', dataSelect !== dataHome);

    // Body click in select mode: a visible command link's body press/release
    // delivers its click and navigates to the text board.
    const beforeNav = await deltas(page);
    const dataBeforeText = await canvasData(page);
    await clickMorphCenter(page, 'demo.morph.home.link.text');
    await waitForDeltasGE(page, beforeNav + 1);
    await sleep(300);
    const dataText = await waitForCanvasChange(page, dataBeforeText);
    await waitForSettled(page);
    check(state, 'body click navigates in select mode', dataText !== dataBeforeText);

    // Palette dispatch in select mode: the home button navigates back.
    const beforeHome = await deltas(page);
    const dataBeforeHome = await canvasData(page);
    await clickTag(page, 'home');
    await waitForDeltasGE(page, beforeHome + 1);
    await sleep(300);
    const dataHomeAgain = await waitForCanvasChange(page, dataBeforeHome);
    await waitForSettled(page);
    check(state, 'palette dispatch navigates in select mode', dataHomeAgain !== dataBeforeHome);

    // Pan the home board to bring the colors link into the viewport, then
    // body-click it in select mode to reach the color gallery (the color
    // editor's sliders and fields are then visible in the viewport). With
    // the interactive scroll slack (ADR-0258) the ceiling is past the
    // content, so wheel to the link's column rather than to max pan (which
    // would park the link left of the viewport).
    await moveToLogical(page, 200, 200);
    await page.mouse.wheel(400, 0);
    await sleep(900);
    await waitForSettled(page);
    await waitForRect(page, 'demo.morph.home.link.colors', (q) => q.x >= 0 && q.x < 480 && q.y >= 0 && q.y < 320);
    const beforeColors = await deltas(page);
    await clickMorphCenter(page, 'demo.morph.home.link.colors');
    await waitForDeltasGE(page, beforeColors + 1);
    const opaque = await rectOf(page, 'demo.morph.color.opaque');
    await waitForSettled(page);
    if (!opaque || opaque.w <= 0) throw new Error('the color editor did not present');
    const ident = 'demo.morph.color.opaque';

    // Field takes the caret and types in select mode: click the first
    // channel input (tagged by its channel label, scoped to the editor
    // morph), type a digit, and observe the repaint.
    const fieldBase = await deltas(page);
    await clickTag(page, 'r', ident);
    await waitForDeltasGE(page, fieldBase + 1);
    await waitForSettled(page);
    const beforeKey = await deltas(page);
    const beforeKeyCanvas = await canvasData(page);
    await page.keyboard.type('7');
    await waitForDeltasGE(page, beforeKey + 1);
    await waitForSettled(page);
    const dataTyped = await canvasData(page);
    check(
      state,
      'field takes the caret and types in select mode',
      dataTyped !== beforeKeyCanvas,
    );

    // Slider drag in select mode: drag the first channel track (color
    // editor geometry: slider x 16..w-52, row y 40..60) toward its middle.
    let r = await rectOf(page, ident);
    let { box, scale } = await pxPerLogical(page);
    const sliderFrom = {
      x: box.x + (r.x + 32) * scale,
      y: box.y + (r.y + 50) * scale,
    };
    const sliderTo = {
      x: box.x + (r.x + 140) * scale,
      y: box.y + (r.y + 50) * scale,
    };
    const beforeSlider = await canvasData(page);
    await dragCss(page, sliderFrom, sliderTo);
    await waitForSettled(page);
    const dataSlider = await canvasData(page);
    check(state, 'slider slides in select mode', dataSlider !== beforeSlider);

    // Bar move in select mode: drag the outside-the-frame window bar.
    r = await rectOf(page, ident);
    ({ scale } = await pxPerLogical(page));
    const bar = await morphBarCenter(page, ident);
    const beforeMove = await canvasData(page);
    await dragCss(page, bar, {
      x: bar.x + 30 * scale,
      y: bar.y + 20 * scale,
    });
    const moved = await waitForRect(
      page,
      ident,
      (q) => Math.abs(q.x - (r.x + 30)) < 3 && Math.abs(q.y - (r.y + 20)) < 3,
    );
    await waitForSettled(page);
    const dataMoved = await canvasData(page);
    check(
      state,
      'bar drag moves the window in select mode',
      moved.x !== r.x && moved.y !== r.y && dataMoved !== beforeMove,
    );

    // Corner resize in select mode: drag the top-left ring corner nub
    // outward (the morph stays inside the viewport; the bar does not cover
    // the corner nub outside the frame's width).
    r = await rectOf(page, ident);
    ({ scale } = await pxPerLogical(page));
    const corner = await morphRingCorner(page, ident, 'tl');
    const beforeResize = await canvasData(page);
    await dragCss(page, corner, {
      x: corner.x - 20 * scale,
      y: corner.y - 10 * scale,
    });
    const resized = await waitForRect(
      page,
      ident,
      (q) => q.w >= r.w + 18 && q.h >= r.h + 8,
    );
    await waitForSettled(page);
    const dataResized = await canvasData(page);
    check(
      state,
      'corner drag resizes the window in select mode',
      resized.w >= r.w + 18 && resized.h >= r.h + 8 && dataResized !== beforeResize,
    );

    // Palette browse toggle still dispatches while select mode stands.
    const beforeBrowse = await deltas(page);
    const dataBeforeBrowse = await canvasData(page);
    await clickTag(page, 'browse');
    await waitForDeltasGE(page, beforeBrowse + 1);
    const dataBrowsed = await waitForCanvasChange(page, dataBeforeBrowse);
    await waitForSettled(page);
    check(state, 'palette browse toggle dispatches in select mode', dataBrowsed !== dataBeforeBrowse);

    // The peer stays converged through every commit by log replay.
    const dataFinal = await canvasData(page);
    const dataPeer = await waitForCanvasMatch(peer, dataFinal);
    check(state, 'windowed-select state converges in a peer window', dataPeer === dataFinal);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
