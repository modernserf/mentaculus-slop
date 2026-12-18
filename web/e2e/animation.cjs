// The looping step and palette cycle phases over the real browser
// (ADR-0233, ADR-0234): navigate to the animation gallery page, verify the
// looping sprite plays and wraps and the cycled theme2 specimens rotate with
// no transactions in the log, then switch prefers-reduced-motion on and
// verify both paint static. Locators are identity (ADR-0160): morphs by ident
// through the rects hook; canvas crops come from the compositor's own canvas.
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
  rectOf,
} = require('./helpers.cjs');

/// A canvas crop of a morph frame (logical rects × PAINT_SCALE 2 device px),
/// as a PNG data URL — lets a row observe one specimen rather than the whole
/// gallery page whose combined lcm may be much longer than the test budget.
async function cropMorph(page, rect) {
  return page.evaluate(
    ({ x, y, w, h }) => {
      const src = document.getElementById('screen');
      const S = 2; // PAINT_SCALE in client.js
      const cv = document.createElement('canvas');
      cv.width = Math.max(1, Math.round(w * S));
      cv.height = Math.max(1, Math.round(h * S));
      cv.getContext('2d').drawImage(
        src,
        Math.round(x * S),
        Math.round(y * S),
        cv.width,
        cv.height,
        0,
        0,
        cv.width,
        cv.height,
      );
      return cv.toDataURL('image/png');
    },
    rect,
  );
}

async function waitForQuietDeltas(page, quietMs = 300, timeoutMs = 8000) {
  const t0 = Date.now();
  let last = await deltas(page);
  let quietSince = null;
  while (Date.now() - t0 < timeoutMs) {
    await sleep(80);
    const d = await deltas(page);
    if (d === last) {
      if (quietSince === null) quietSince = Date.now();
      if (Date.now() - quietSince >= quietMs) return d;
    } else {
      quietSince = null;
      last = d;
    }
  }
  throw new Error('deltas never quieted after navigation');
}

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);

    // Home's animation link navigates to the gallery page.
    const beforeNav = await deltas(page);
    await clickMorphCenter(page, 'demo.morph.home.link.animation');
    await waitForDeltasGE(page, beforeNav + 1);
    const spriteIdent = 'demo.morph.gallery.animation.loop';
    const waterIdent = 'demo.morph.gallery.animation.cycle.water';
    const spriteRect = await rectOf(page, spriteIdent);
    const waterRect = await rectOf(page, waterIdent);
    const d0 = await waitForQuietDeltas(page);

    // Sample both specimens for ~1.8s (step 160ms × 4 frames; cycle 200ms ×
    // 4 entries), recording each distinct consecutive crop.
    const spriteSeq = [];
    const waterSeq = [];
    const t0 = Date.now();
    while (Date.now() - t0 < 1800) {
      const s = await cropMorph(page, spriteRect);
      const w = await cropMorph(page, waterRect);
      if (spriteSeq.length === 0 || spriteSeq[spriteSeq.length - 1] !== s) spriteSeq.push(s);
      if (waterSeq.length === 0 || waterSeq[waterSeq.length - 1] !== w) waterSeq.push(w);
      await sleep(45);
    }
    const d1 = await deltas(page);

    const spriteRepeated = spriteSeq.some((v, i) => spriteSeq.indexOf(v) < i - 1);
    check(
      state,
      'the looping sprite plays and wraps without transactions',
      spriteSeq.length >= 4 && new Set(spriteSeq).size >= 3 && spriteRepeated && d1 === d0,
      `${new Set(spriteSeq).size} distinct frames, ${spriteSeq.length} changes, deltas ${d0}\u2192${d1}`,
    );
    check(
      state,
      'the cycle specimens rotate without transactions',
      new Set(waterSeq).size >= 3 && d1 === d0,
      `${new Set(waterSeq).size} distinct phases, deltas ${d0}\u2192${d1}`,
    );

    // Reduced motion pins both phases at their static posture: the sprite at
    // its resting frame, the cycle at phase 0.
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await sleep(500);
    const s1 = await cropMorph(page, spriteRect);
    const w1 = await cropMorph(page, waterRect);
    await sleep(400);
    const s2 = await cropMorph(page, spriteRect);
    const w2 = await cropMorph(page, waterRect);
    const whole1 = await canvasData(page);
    await sleep(250);
    const whole2 = await canvasData(page);
    check(
      state,
      'reduced motion paints the animation static',
      s1 === s2 && w1 === w2 && whole1 === whole2,
    );
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
