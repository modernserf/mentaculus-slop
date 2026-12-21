// The scroll-experience probes (ADRs 0317..0321) over the real browser:
// thumb scrubbing, modifier content drag, view-bound drag fall-through, and
// the view-intercepted scroll exhibit on the demo scroll board.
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
  clickMorphCenter,
  waitForSettled,
  moveToLogical,
  pxPerLogical,
} = require('./helpers.cjs');

async function allRects(page) {
  return page.evaluate(() => window.__mentaculusRects || []);
}

async function anonymousRect(page, pred, timeoutMs = 8000) {
  const t0 = Date.now();
  for (;;) {
    const rects = await allRects(page);
    const hit = rects.find((r) => pred(r));
    if (hit) return hit;
    if (Date.now() - t0 > timeoutMs) {
      throw new Error(
        'morph rect never matched (have: ' +
          rects.map((r) => `${r.ident || '?'}@${r.x},${r.y} ${r.w}x${r.h}`).join('; ') +
          ')',
      );
    }
    await sleep(150);
  }
}

async function visibleHomeLink(page, ident) {
  await waitForSettled(page);
  const { box, scale } = await pxPerLogical(page);
  const vw = box.width / scale;
  const vh = box.height / scale;
  const rects = await allRects(page);
  const rect = rects.find((r) => r.ident === ident);
  if (!rect) throw new Error(`no home link rect for ${ident}`);
  const clearX = Math.min(120, Math.max(0, vw - rect.w - 8));
  const dx = rect.x > clearX ? rect.x - clearX : 0;
  const dy =
    rect.y + rect.h > vh ? rect.y + rect.h - vh + 8 : rect.y < 0 ? rect.y - 8 : 0;
  if (!dx && !dy) return rect;
  await moveToLogical(page, vw * 0.15, vh * 0.5);
  await page.mouse.wheel(dx, dy);
  await sleep(900);
  await waitForSettled(page);
  await sleep(150);
  return rect;
}

async function dragLogical(page, from, to, steps = 4) {
  const { box, scale } = await pxPerLogical(page);
  await page.mouse.move(box.x + from[0] * scale, box.y + from[1] * scale);
  await page.mouse.down();
  for (let i = 1; i <= steps; i++) {
    await page.mouse.move(
      box.x + (from[0] + ((to[0] - from[0]) * i) / steps) * scale,
      box.y + (from[1] + ((to[1] - from[1]) * i) / steps) * scale,
    );
  }
  await page.mouse.up();
}

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);

    await visibleHomeLink(page, 'demo.morph.home.link.scroll');
    const beforeNav = await deltas(page);
    await clickMorphCenter(page, 'demo.morph.home.link.scroll');
    await waitForDeltasGE(page, beforeNav + 1);
    await sleep(400);
    await waitForSettled(page);

    const intercept = await anonymousRect(page, (r) => r.x === 252 && r.y === 24 && r.w === 200 && r.h === 60);
    const regions = await anonymousRect(page, (r) => r.x === 24 && r.y === 24 && r.w === 200 && r.h === 120);
    const dragMorph = await anonymousRect(page, (r) => r.x === 24 && r.y === 164 && r.w === 200 && r.h === 60);

    // ---- thumb scrub on the overflowing intercept roster -------------------
    const boardBeforeThumb = JSON.stringify(await allRects(page));
    const beforeThumb = await canvasData(page);
    const { box: tbox, scale: tscale } = await pxPerLogical(page);
    const thumbX = intercept.x + intercept.w + 6; // right-edge outset strip
    const thumbY0 = intercept.y + 10;
    const thumbY1 = intercept.y + 42;
    await page.mouse.move(tbox.x + thumbX * tscale, tbox.y + thumbY0 * tscale);
    await page.mouse.down();
    await page.mouse.move(tbox.x + thumbX * tscale, tbox.y + thumbY1 * tscale, { steps: 5 });
    await page.mouse.up();
    await sleep(400);
    const afterThumb = await waitForCanvasChange(page, beforeThumb);
    check(
      state,
      'scroll: thumb drag scrubs the armed content without panning the board',
      afterThumb !== beforeThumb && JSON.stringify(await allRects(page)) === boardBeforeThumb,
    );

    // ---- modifier content drag on the two-region exhibit ------------------
    await waitForSettled(page);
    const boardBeforeDrag = JSON.stringify(await allRects(page));
    const beforeDrag = await canvasData(page);
    await page.keyboard.down('Alt');
    await dragLogical(page, [100, regions.y + 46], [100, regions.y + 12], 5);
    await page.keyboard.up('Alt');
    await sleep(400);
    const afterDrag = await waitForCanvasChange(page, beforeDrag);
    check(
      state,
      'scroll: Alt-drag scrolls armed content without panning the board',
      afterDrag !== beforeDrag && JSON.stringify(await allRects(page)) === boardBeforeDrag,
    );

    // ---- plain drag inside the drag exhibit reaches the view handler ------
    await waitForSettled(page);
    const boardBeforeViewDrag = JSON.stringify(await allRects(page));
    const beforeViewDrag = await canvasData(page);
    await dragLogical(
      page,
      [dragMorph.x + 80, dragMorph.y + 10],
      [dragMorph.x + 140, dragMorph.y + 14],
      5,
    );
    await sleep(400);
    const afterViewDrag = await waitForCanvasChange(page, beforeViewDrag);
    check(
      state,
      'scroll: plain drag inside armed content still reaches the view handler',
      afterViewDrag !== beforeViewDrag &&
        JSON.stringify(await allRects(page)) === boardBeforeViewDrag,
    );

    // ---- wheel over the view-intercepted section stays in place -----------
    await waitForSettled(page);
    const boardBeforeWheel = JSON.stringify(await allRects(page));
    const beforeWheel = await canvasData(page);
    const { box: wbox, scale: wscale } = await pxPerLogical(page);
    await page.mouse.move(
      wbox.x + (intercept.x + intercept.w / 2) * wscale,
      wbox.y + (intercept.y + intercept.h / 2) * wscale,
    );
    await page.mouse.wheel(0, -120);
    await sleep(900);
    const afterWheel = await waitForCanvasChange(page, beforeWheel);
    check(
      state,
      'scroll: wheel over the intercepted armed section scrolls without panning',
      afterWheel !== beforeWheel && JSON.stringify(await allRects(page)) === boardBeforeWheel,
    );

    // ---- wheel over empty board still pans (fall-through) -----------------
    const beforePan = JSON.stringify(await allRects(page));
    await moveToLogical(page, 440, 320);
    await page.mouse.wheel(0, 120);
    await sleep(900);
    await sleep(200);
    const afterPan = JSON.stringify(await allRects(page));
    check(state, 'scroll: wheel over empty board pans the plane', afterPan !== beforePan);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
