// Boot + the editor input loop over the real browser: the ADR-0053 gesture
// (click → focus → keys → commands → deltas → repaint) with the text
// board's button and the editor field both located by identity through the
// hooks — the button by morph ident (the frame is the button), the field
// by its tag (ADR-0160). No geometry is spelled.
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
  clickTag,
  waitForRects,
  waitForSettled,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  try {
    // Record the chrome's phase transitions from the moment the shell
    // boots (ADR-0188): the closed token rides #status[data-phase], so the
    // probe never couples to CSS or exact animation frames.
    await page.addInitScript(() => {
      window.__statusPhases = [];
      const attach = () => {
        const el = document.getElementById('status');
        if (!el) return;
        const record = () => {
          const phase = el.dataset.phase || '';
          const seen = window.__statusPhases;
          if (phase && seen[seen.length - 1] !== phase) seen.push(phase);
        };
        record();
        new MutationObserver(record).observe(el, {
          attributes: true,
          childList: true,
          characterData: true,
          subtree: true,
        });
      };
      if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', attach);
      else attach();
    });
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);
    await waitForDeltasGE(page, 1); // the viewport batch: resized + repainted
    const chrome = await page.evaluate(() => ({
      phases: window.__statusPhases || [],
      text: document.getElementById('status-text').textContent,
      token: document.getElementById('status').dataset.phase,
      overlayHidden: document.getElementById('boot-overlay').hidden,
    }));
    check(
      state,
      'boot phases surface in the shell chrome',
      chrome.phases.includes('replaying-scene') &&
        chrome.phases.includes('compiling-core') &&
        chrome.phases.includes('painting'),
      chrome.phases.join(' → '),
    );
    check(
      state,
      'status resolves to the build-stamp verdict',
      /^(live|stale worker) · core /.test(chrome.text) &&
        (chrome.token === 'live' || chrome.token === 'stale'),
      chrome.text,
    );
    check(state, 'boot overlay clears on first paint', chrome.overlayHidden === true);
    const data1 = await canvasData(page);
    check(state, 'boot + catch-up + paint', data1.length > 2000, `${data1.length} bytes of PNG`);

    // The text board's home-board button, addressed as the morph it is
    // (a db.command link — the frame is the button): a center click. A
    // click-only section loses its press to the plane's pan capture, so
    // the button captures the press too — the click commit navigates.
    await clickMorphCenter(page, 'demo.morph.home.link.text');
    await waitForDeltasGE(page, (await deltas(page)) + 1); // the navigation round-trip
    await sleep(400); // the presented board's repaint

    // The editor field, by its tag (ADR-0159 stamped it, ADR-0160 reads
    // it): the click focuses the field wherever the palette sits.
    const before = await deltas(page);
    await clickTag(page, 'field');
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
    // The chords' Control keydown/up springs open and closed as a side
    // effect (the spring chord below intercepts the same modifier), so
    // straggler batches are still repainting the scene — let it stabilize
    // before the baseline capture, or the hold's repaint can byte-match
    // the transient mid-chord frame and "never change".
    await waitForSettled(page);
    const dataShown = await canvasData(page);

    // The spring chord (ADR-0084): hold Control — select mode stands for
    // the gesture's duration (the rings assemble into the scene, the
    // canvas repaints), release restores browse (they drop). The delta
    // gates are the authoritative record — the machinery-side mode datum
    // is pinned by the driver tests and the smoke; here the chord drives
    // the real key events end to end. (The editor's caret is still
    // blinking from the input loop, so the canvas waits are the same
    // best-effort repaint evidence the layer legs run.)
    const beforeSpring = await deltas(page);
    await page.keyboard.down('Control');
    await waitForDeltasGE(page, beforeSpring + 1);
    const dataSpring = await waitForCanvasChange(page, dataShown);
    check(state, 'spring chord: hold arms select', true, 'rings assemble');
    await page.keyboard.up('Control');
    await waitForDeltasGE(page, beforeSpring + 2);
    await waitForCanvasChange(page, dataSpring);
    check(state, 'spring chord: release restores browse', true, 'rings drop');

    // The error path surfaces the message in the chrome rather than only a
    // bare `boot failed` (ADR-0188): drive the same worker→client message
    // handler with a synthetic error so the probe needs no network fault.
    await page.evaluate(() =>
      window.onWorkerMessage({ data: { type: 'error', message: 'probe boot failure' } }),
    );
    const failed = await page.evaluate(() => ({
      text: document.getElementById('status-text').textContent,
      token: document.getElementById('status').dataset.phase,
      overlayHidden: document.getElementById('boot-overlay').hidden,
      overlayText: document.getElementById('boot-overlay-text').textContent,
    }));
    check(
      state,
      'error text surfaces in the status line',
      failed.text.includes('probe boot failure') &&
        failed.token === 'error' &&
        !failed.overlayHidden &&
        failed.overlayText === 'failed',
      failed.text,
    );
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
