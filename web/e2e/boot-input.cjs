// Boot + the editor input loop over the real browser: the ADR-0053 gesture
// (click → focus → keys → commands → deltas → repaint) with the text
// board's button and the editor field both located by ident through the
// rects hook — the only hardcoded geometry left is the offsets *inside*
// each target morph, documented at the call sites.
'use strict';

const {
  start,
  stop,
  check,
  sleep,
  waitForReady,
  waitForDeltasGE,
  waitForCanvasChange,
  canvasData,
  deltas,
  clickMorph,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForDeltasGE(page, 1); // the viewport batch: resized + repainted
    const data1 = await canvasData(page);
    check(state, 'boot + catch-up + paint', data1.length > 2000, `${data1.length} bytes of PNG`);

    // The text board's home-board button (offset 48,20: mid-button). A
    // click-only section loses its press to the plane's pan capture, so the
    // button captures the press too — the click commit navigates.
    await clickMorph(page, 'demo.morph.home.link.text', 48, 20);
    await waitForDeltasGE(page, (await deltas(page)) + 1); // the navigation round-trip
    await sleep(400); // the presented board's repaint

    // The editor field (offset 76,6: inside the buffer's first cell band).
    const before = await deltas(page);
    await clickMorph(page, 'demo.editor', 76, 6);
    await waitForDeltasGE(page, before + 1); // the click's focus round-trip
    await page.keyboard.press('End'); // unmapped key — drops, harmless
    await page.keyboard.type('hello');
    await waitForDeltasGE(page, before + 6); // five keys + the click
    const dataTyped = await waitForCanvasChange(page, data1);
    check(state, 'input loop: click → type → deltas → repaint', true, `${dataTyped.length} bytes`);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
