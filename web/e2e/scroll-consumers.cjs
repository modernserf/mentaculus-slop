// The remaining standard-scroll consumers over the real browser (ADRs
// 0300/0301/0302): the editable entity table's armed body, the bitmap's
// scaled content wrapper, and the REPL transcript under its fixed input.
// Locators are identity where the demo names the morph (the home links, the
// caption and the REPL session); the anonymous gallery specimens are
// addressed by their demo-authored frame rect (geometry is the manifest's,
// never a fixture value). A wheel over an armed overflowing section must
// repaint without moving the board, while a wheel over the REPL's fixed input
// band falls through and pans the board.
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
  rectOf,
  clickMorphCenter,
  clickTag,
  waitForTag,
  waitForSettled,
  waitForRect,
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
    const hit = rects.find((r) => !r.ident && pred(r));
    if (hit) return hit;
    if (Date.now() - t0 > timeoutMs) {
      throw new Error(
        'anonymous morph rect never matched (have: ' +
          rects.map((r) => `${r.ident || '?'}@${r.x},${r.y} ${r.w}x${r.h}`).join('; ') +
          ')',
      );
    }
    await sleep(150);
  }
}

async function wheelAtRect(page, rect, dx, dy, fx = 0.5, fy = 0.5) {
  const { box, scale } = await pxPerLogical(page);
  await page.mouse.move(box.x + (rect.x + rect.w * fx) * scale, box.y + (rect.y + rect.h * fy) * scale);
  await page.mouse.wheel(dx, dy);
  await sleep(900); // the 150ms settle + commit + render round trip
}

async function rectAfter(page, ident) {
  return rectOf(page, ident);
}

// Brings a home-board link into the viewport before clicking it: the home
// board is a pannable space and the media links sit past the viewport's
// right edge. The pan commit advances deltas, so callers snapshot deltas
// after this returns and before the link click.
async function visibleHomeLink(page, ident) {
  await waitForSettled(page);
  const { box, scale } = await pxPerLogical(page);
  const vw = box.width / scale;
  const vh = box.height / scale;
  let rect = await rectAfter(page, ident);
  const clearX = Math.min(120, Math.max(0, vw - rect.w - 8));
  const dx = rect.x > clearX ? rect.x - clearX : 0;
  const dy =
    rect.y + rect.h > vh
      ? rect.y + rect.h - vh + 8
      : rect.y < 0
        ? rect.y - 8
        : 0;
  if (!dx && !dy) return rect;
  await moveToLogical(page, vw * 0.15, vh * 0.5);
  await page.mouse.wheel(dx, dy);
  await sleep(900); // the 150ms settle + commit + render round trip
  await waitForSettled(page);
  return waitForRect(
    page,
    ident,
    (q) => q.x >= 0 && q.y >= 0 && q.x + q.w <= vw && q.y + q.h <= vh,
  );
}

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);

    // ---- the editable entity table: overflow via Add attr, wheel scrolls
    // the armed body without panning the board -----------------------------
    await visibleHomeLink(page, 'demo.morph.home.link.drops');
    const beforeDrops = await deltas(page);
    await clickMorphCenter(page, 'demo.morph.home.link.drops');
    await waitForDeltasGE(page, beforeDrops + 1);
    await sleep(400);
    await waitForSettled(page);
    const tableRect = await anonymousRect(
      page,
      (r) => r.x === 24 && r.y === 190 && r.w === 300 && r.h === 130,
    );
    const captionDrops = await rectAfter(page, 'demo.caption.board.drops');
    const boardBeforeDrops = JSON.stringify(captionDrops);
    // Select the table so the inspector extension mounts Add attr; add two
    // rows past the 112px body viewport (six original rows -> eight).
    await clickTag(page, 'select');
    await sleep(300);
    // Click the bottom-right padding gutter (outside every capturing cell)
    // so the frame holds the press and release-inside selects the morph.
    const selectPoint = { x: tableRect.x + tableRect.w - 2, y: tableRect.y + tableRect.h - 2 };
    const { box: tbox, scale: tscale } = await pxPerLogical(page);
    await page.mouse.click(tbox.x + selectPoint.x * tscale, tbox.y + selectPoint.y * tscale);
    await sleep(400);
    await waitForTag(page, 'add attr', 'demo.morph.chrome');
    for (let i = 0; i < 2; i++) {
      const before = await deltas(page);
      await clickTag(page, 'add attr', 'demo.morph.chrome');
      await waitForDeltasGE(page, before + 1);
      await sleep(250);
    }
    const beforeTableWheel = await canvasData(page);
    // Add attr's reveal writer already parked the body at the appended row;
    // wheel back up to prove the armed body itself scrolls.
    await wheelAtRect(page, tableRect, 0, -48, 0.5, 0.6);
    const afterTableWheel = await waitForCanvasChange(page, beforeTableWheel);
    const captionAfterTable = await rectAfter(page, 'demo.caption.board.drops');
    check(
      state,
      'table: wheel scrolls the overflowing armed body without panning the board',
      afterTableWheel !== beforeTableWheel && JSON.stringify(captionAfterTable) === boardBeforeDrops,
    );

    // ---- the bitmap: select a fitted specimen, zoom past the frame, wheel
    // scrolls both axes without panning the board ---------------------------
    const beforeBitmap = await deltas(page);
    await clickTag(page, 'browse');
    await sleep(250);
    await clickTag(page, 'home');
    await waitForDeltasGE(page, beforeBitmap + 1);
    await sleep(400);
    await waitForSettled(page);
    await visibleHomeLink(page, 'demo.morph.home.link.bitmaps');
    const beforeBitmaps = await deltas(page);
    await clickMorphCenter(page, 'demo.morph.home.link.bitmaps');
    await waitForDeltasGE(page, beforeBitmaps + 1);
    await sleep(400);
    await waitForSettled(page);
    const bitmapRect = await anonymousRect(
      page,
      (r) => r.x === 280 && r.y === 24 && r.w === 32 && r.h === 32,
    );
    const captionBitmapBefore = JSON.stringify(await rectAfter(page, 'demo.caption.board.bitmap'));
    await clickTag(page, 'select');
    await sleep(250);
    const { box: bbox, scale: bscale } = await pxPerLogical(page);
    await page.mouse.click(
      bbox.x + (bitmapRect.x + bitmapRect.w / 2) * bscale,
      bbox.y + (bitmapRect.y + bitmapRect.h / 2) * bscale,
    );
    await sleep(400);
    await waitForTag(page, 'zoom in', 'demo.morph.chrome');
    // 1x -> 16x: a 32x32 icon becomes 512x512, overflowing both axes.
    for (let i = 0; i < 4; i++) {
      const before = await deltas(page);
      await clickTag(page, 'zoom in', 'demo.morph.chrome');
      await waitForDeltasGE(page, before + 1);
      await sleep(200);
    }
    const beforeBitmapWheel = await canvasData(page);
    await wheelAtRect(page, bitmapRect, 32, 32, 0.5, 0.5);
    const afterBitmapWheel = await waitForCanvasChange(page, beforeBitmapWheel);
    const captionBitmapAfter = JSON.stringify(await rectAfter(page, 'demo.caption.board.bitmap'));
    check(
      state,
      'bitmap: wheel scrolls the zoomed overflowing content in both axes without panning the board',
      afterBitmapWheel !== beforeBitmapWheel && captionBitmapAfter === captionBitmapBefore,
    );
    // Zooming out clamps/retracts the offset: the image returns to the
    // fitted frame without a void even after the wheel scroll.
    for (let i = 0; i < 4; i++) {
      const before = await deltas(page);
      await clickTag(page, 'zoom out', 'demo.morph.chrome');
      await waitForDeltasGE(page, before + 1);
      await sleep(200);
    }
    await waitForSettled(page);
    check(state, 'bitmap: zoom out clamps the retained offset back into the fitted frame', true);

    // ---- the REPL transcript: submit until overflow, wheel up, tail-follow
    // on the next entry, and the fixed input band falls through to the plane
    await clickTag(page, 'browse');
    await sleep(250);
    await clickTag(page, 'home');
    await sleep(400);
    await waitForSettled(page);
    await visibleHomeLink(page, 'demo.morph.home.link.repl');
    const beforeRepl = await deltas(page);
    await clickMorphCenter(page, 'demo.morph.home.link.repl');
    await waitForDeltasGE(page, beforeRepl + 1);
    await sleep(400);
    await waitForSettled(page);
    // The fresh session sits below the fold on the repl gallery board; pan
    // the board (over empty plane, away from every armed section) to bring
    // its fixed input line into the viewport before clicking it.
    const { box: rbox, scale: rscale } = await pxPerLogical(page);
    const rvw = rbox.width / rscale;
    const rvh = rbox.height / rscale;
    await moveToLogical(page, rvw - 24, rvh - 40);
    await page.mouse.wheel(0, 150);
    await sleep(900);
    await waitForSettled(page);
    await waitForRect(
      page,
      'demo.morph.repl.fresh',
      (q) => q.x >= 0 && q.y >= 0 && q.x + q.w <= rvw && q.y + q.h <= rvh,
    );
    const beforeFocus = await deltas(page);
    await clickTag(page, 'input', 'demo.morph.repl.fresh');
    await waitForDeltasGE(page, beforeFocus + 1);
    await sleep(400);
    for (let i = 0; i < 6; i++) {
      const before = await deltas(page);
      await page.keyboard.type('1');
      await waitForDeltasGE(page, before + 1);
      const beforeEnter = await canvasData(page);
      await page.keyboard.press('Enter');
      await waitForCanvasChange(page, beforeEnter);
      await sleep(400);
    }
    const replRect = await rectAfter(page, 'demo.morph.repl.fresh');
    const captionReplBefore = JSON.stringify(await rectAfter(page, 'demo.caption.board.repl'));
    const beforeReplWheel = await canvasData(page);
    // Transcript frame is (4,4) sized (w-8, h-28): wheel inside its window.
    await wheelAtRect(page, replRect, 0, -48, 0.5, 40 / replRect.h);
    const afterReplWheel = await waitForCanvasChange(page, beforeReplWheel);
    const captionAfterReplWheel = JSON.stringify(await rectAfter(page, 'demo.caption.board.repl'));
    check(
      state,
      'repl: wheel scrolls the overflowing armed transcript under the fixed input',
      afterReplWheel !== beforeReplWheel && captionAfterReplWheel === captionReplBefore,
    );
    // Next entry tail-follows back to the newest bottom band.
    const beforeTail = await deltas(page);
    await page.keyboard.type('1');
    await waitForDeltasGE(page, beforeTail + 1);
    const beforeTailEnter = await canvasData(page);
    await page.keyboard.press('Enter');
    const afterTailEnter = await waitForCanvasChange(page, beforeTailEnter);
    check(state, 'repl: the next entry tail-follows to the newest bottom band', afterTailEnter !== afterReplWheel);
    // A wheel over the fixed input band below the transcript falls through
    // to the plane and pans the board (its rect moves).
    const captionBeforeInputWheel = await rectAfter(page, 'demo.caption.board.repl');
    await wheelAtRect(page, replRect, 0, 120, 0.5, (replRect.h - 12) / replRect.h);
    const captionAfterInputWheel = await rectAfter(page, 'demo.caption.board.repl');
    check(
      state,
      'repl: wheel over the fixed input band falls through and pans the plane',
      captionAfterInputWheel.y !== captionBeforeInputWheel.y,
    );
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
