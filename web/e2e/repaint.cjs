// The repaint-perf workstream's browser reproduction (WORKSTREAM.md plan
// step 1): boot, present the font gallery board, then drag the character
// editor morph the reported way — pointer down, a handful of rAF-paced
// moves, release — and read the timeline marks back off
// window.__perf (worker deliverBatch + idb.put spans merged in, window
// paint spans local). The verdict data: how the native ~240 ms
// move-commit render splits in wasm, whether the IndexedDB whole-log
// re-put grows across a drag session (the O(n²) substrate suspect), and
// what the gesture's per-frame ghost paints cost. Chromium rides the idb
// path (SharedWorkers withhold OPFS sync handles); the WebKit/OPFS
// contrast needs a WebKit harness — noted, not covered here.
'use strict';

const {
  start,
  stop,
  check,
  sleep,
  waitForReady,
  waitForDeltasGE,
  waitForSettled,
  rectOf,
  clickMorph,
  pxPerLogical,
} = require('./helpers.cjs');

async function dragMorph(page, ident, dxLogical, dyLogical, steps = 5) {
  const rect = await rectOf(page, ident);
  const { box, scale } = await pxPerLogical(page);
  const sx = box.x + (rect.x + rect.w / 2) * scale;
  const sy = box.y + (rect.y + rect.h / 2) * scale;
  const ex = sx + dxLogical * scale;
  const ey = sy + dyLogical * scale;
  await page.mouse.move(sx, sy);
  await page.mouse.down();
  for (let i = 1; i <= steps; i++) {
    await page.mouse.move(sx + ((ex - sx) * i) / steps, sy + ((ey - sy) * i) / steps, {
      steps: 1,
    });
    await sleep(16); // rAF-paced: the ghost coalesces to one paint per frame
  }
  await page.mouse.up();
}

(async () => {
  const state = await start();
  const { page } = state;
  page.on('console', (m) => {
    const t = m.text();
    if (t.includes('view runtime') || t.includes('panic') || t.includes('perf probe') || m.type() === 'error') {
      console.log('  [console]', m.type(), t.slice(0, 200));
    }
  });
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);
    const boot = await page.evaluate(() => ({
      pmarks: window.__perf.pmarks.splice(0),
      wmarks: window.__perf.wmarks.splice(0),
    }));
    const bootPaint = boot.pmarks.filter((m) => !m.ghost);
    const bootMs = bootPaint.reduce((a, m) => a + m.ms, 0);
    const bootRaster = bootPaint.reduce((a, m) => a + (m.rasterMs || 0), 0);
    const bootBlit = bootPaint.reduce((a, m) => a + (m.blitMs || 0), 0);
    check(
      state,
      'boot paints',
      bootPaint.length >= 1,
      `${bootPaint.length} paints, ${bootMs.toFixed(0)} ms total (raster ${bootRaster.toFixed(0)}, blit ${bootBlit.toFixed(0)})`,
    );

    // Navigate to the font gallery (the home board's fonts link,
    // mid-button), then settle — the present is one whole-plane
    // deliverBatch + paint on the browser.
    const before = await page.evaluate(() => window.__mentaculusDeltas);
    console.log('  [probe] deltas before nav:', before);
    // Offset 120,20: mid-button, right of the viewport-fixed chrome the
    // button column boots behind (the text link's precedent).
    await clickMorph(page, 'demo.morph.home.link.fonts', 120, 20);
    await waitForDeltasGE(page, before + 1);
    await waitForSettled(page);
    console.log('  [probe] deltas after nav:', await page.evaluate(() => window.__mentaculusDeltas));
    const present = await page.evaluate(() => ({
      pmarks: window.__perf.pmarks.splice(0),
      wmarks: window.__perf.wmarks.splice(0),
    }));
    const presentDeliver = present.wmarks.filter((m) => m.name === 'deliverBatch');
    const presentPaint = present.pmarks.filter((m) => !m.ghost);
    if (presentDeliver.length) {
      const d = presentDeliver.reduce((a, m) => a + m.ms, 0);
      const p = presentPaint.reduce((a, m) => a + m.ms, 0);
      check(state, 'gallery present: deliver + paint', true,
        `deliverBatch ${d.toFixed(0)} ms, paint ${p.toFixed(0)} ms`);
    }

    // Arm select mode (the chrome toggle's select card, frame-local 85,32):
    // select-mode frames opt into ui.event.moved, so a press over the
    // editor frame drags the morph (ADR-0070 decision 2).
    const beforeMode = await page.evaluate(() => window.__mentaculusDeltas);
    console.log('  [probe] deltas before mode:', beforeMode);
    await clickMorph(page, 'demo.morph.chrome', 85, 32);
    await waitForDeltasGE(page, beforeMode + 1);
    console.log('  [probe] deltas after mode:', await page.evaluate(() => window.__mentaculusDeltas));
    await sleep(300);

    // The reported drag: the character editor morph. Its stored position
    // (x 656) sits beyond the 480-wide viewport — off-screen, so a press
    // there routes to nothing. The commit cost is the same for any
    // presented morph (the whole-plane re-invocation), so the probe drags
    // the visible caption morph and the timeline reads identically for
    // the machine half; the editor's drag differs only in the ghost's
    // rect.
    const editor = 'demo.morph.gallery.font.caption';
    const rows = [];
    for (let i = 0; i < 6; i++) {
      const dir = i % 2 === 0 ? 1 : -1;
      const d0 = await page.evaluate(() => window.__mentaculusDeltas);
      const t0 = Date.now();
      await dragMorph(page, editor, 40 * dir, 30 * dir);
      const gestureMs = Date.now() - t0;
      // The commit render on wasm is the thing under measurement — slow by
      // hypothesis; wait it out generously.
      await waitForDeltasGE(page, d0 + 1, 60000);
      await waitForSettled(page, 200, 60000);
      const wall = Date.now() - t0;
      const marks = await page.evaluate(() => ({
        p: window.__perf.pmarks.splice(0),
        w: window.__perf.wmarks.splice(0),
      }));
      const deliver = marks.w.filter((m) => m.name === 'deliverBatch');
      const puts = marks.w.filter((m) => m.name === 'idb.put');
      const commitPaints = marks.p.filter((m) => !m.ghost);
      const ghosts = marks.p.filter((m) => m.ghost);
      const sum = (arr) => arr.reduce((a, m) => a + m.ms, 0);
      rows.push({
        drag: i + 1,
        wallMs: wall,
        deliverMs: sum(deliver),
        batches: deliver.length,
        putMs: sum(puts),
        putBytes: puts.length ? (puts[puts.length - 1].log ?? puts[puts.length - 1].bytes) : 0,
        paintMs: sum(commitPaints),
        paintRaster: commitPaints.reduce((a, m) => a + (m.rasterMs || 0), 0),
        paintBlit: commitPaints.reduce((a, m) => a + (m.blitMs || 0), 0),
        ghostFrames: ghosts.length,
        ghostMs: sum(ghosts),
        ghostRaster: ghosts.reduce((a, m) => a + (m.rasterMs || 0), 0),
        ghostBlit: ghosts.reduce((a, m) => a + (m.blitMs || 0), 0),
      });
      console.log(
        `  drag ${i + 1} (${dir > 0 ? '+' : '-'}40,${30 * Math.abs(dir)}): gesture ${gestureMs} ms, wall ${wall} ms, deltas ${d0}→${await page.evaluate(() => window.__mentaculusDeltas)}`,
      );
    }
    console.log('\n  drag-session timeline (Chromium, idb substrate):');
    console.log(
      '  drag  wall(ms)  deliverBatch(ms)  batches  idb.put(ms)  log(KB)  paint(ms)=raster+blit  ghost(frames/ms)=raster+blit',
    );
    for (const r of rows) {
      console.log(
        `  ${String(r.drag).padStart(4)}  ${r.wallMs.toFixed(0).padStart(8)}  ` +
          `${r.deliverMs.toFixed(0).padStart(16)}  ${String(r.batches).padStart(7)}  ` +
          `${r.putMs.toFixed(0).padStart(11)}  ${(r.putBytes / 1024).toFixed(0).padStart(7)}  ` +
          `${r.paintMs.toFixed(0).padStart(9)}=${r.paintRaster.toFixed(0)}+${r.paintBlit.toFixed(0)}  ` +
          `${r.ghostFrames}/${r.ghostMs.toFixed(0)}=${r.ghostRaster.toFixed(0)}+${r.ghostBlit.toFixed(0)}`,
      );
    }
    check(state, 'drag commits land', rows.length === 6 && rows.every((r) => r.batches >= 1));
  } catch (e) {
    check(state, 'probe threw', false, e.message);
  } finally {
    await stop(state);
  }
})();
