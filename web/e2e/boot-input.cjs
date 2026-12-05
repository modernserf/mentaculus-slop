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
  waitForRects,
  waitForSettled,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);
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

    // The layer chord (ADR-0076): Cmd/Ctrl+I toggles chrome — the
    // inspector's way back that cannot depend on the palette (the palette
    // is the thing hidden). The rects table is the authoritative
    // presentation record; the canvas repaints twice.
    const beforeChord = await deltas(page);
    await page.keyboard.press('ControlOrMeta+i');
    // the gates poll the asserted state, not a delta count — a driver
    // batch may split, so "the Nth delta" is not always "the chord's batch"
    const hidden = await waitForRects(
      page,
      (idents) => !idents.includes('demo.morph.chrome'),
    );
    check(
      state,
      'layer chord: chrome hides',
      !hidden.includes('demo.morph.chrome'),
      hidden.join(','),
    );
    const dataHidden = await waitForCanvasChange(page, dataTyped);
    await page.keyboard.press('ControlOrMeta+i');
    const shown = await waitForRects(page, (idents) =>
      idents.includes('demo.morph.chrome'),
    );
    check(
      state,
      'layer chord: chrome returns',
      shown.includes('demo.morph.chrome'),
      shown.join(','),
    );
    await waitForCanvasChange(page, dataHidden);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
