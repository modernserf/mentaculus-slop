// Persistence over the substrate (ADR-0051 decision 2): a pan committed as
// database state survives a reload by log replay and survives a worker
// restart the same way (the restart is a fresh spawn over the same log),
// and the page's reset button boots a fresh timeline — the original canvas
// back, typed state and pan gone. One window; convergence across windows
// is windows.cjs's.
'use strict';

const {
  start,
  stop,
  check,
  sleep,
  waitForReady,
  waitForCanvasMatch,
  canvasData,
  moveToLogical,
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
    const data1 = await canvasData(page);

    // A pan beyond the fold — database state after the settle's commit.
    await moveToLogical(page, 300, 150);
    await page.mouse.wheel(0, 60);
    await sleep(900);
    const dataScrolled = await canvasData(page);
    check(state, 'wheel pans the board', dataScrolled !== data1);

    // The reload: a fresh page, the same substrate — the stored log
    // replays, pan included.
    await page.reload();
    await waitForReady(page);
    const dataReloaded = await waitForCanvasMatch(page, dataScrolled);
    check(state, 'reload replays the stored log — pan included', dataReloaded === dataScrolled);

    // Restart: the worker closes itself and a fresh one spawns over the
    // same log (the stale-worker remedy, in the UI) — the catch-up is a
    // new full replay, the pan survives. Gated on the catch-up counter:
    // the canvas already matches, so only a fresh replay proves the
    // replacement happened.
    const catchupsBefore = await page.evaluate(() => window.__mentaculusCatchups || 0);
    await page.click('#restart');
    const restartBusy = await page.evaluate(() => ({
      disabled: document.getElementById('restart').disabled,
      token: document.getElementById('status').dataset.phase,
      overlayHidden: document.getElementById('boot-overlay').hidden,
    }));
    check(
      state,
      'restart disables controls and shows its phase',
      restartBusy.disabled && !restartBusy.overlayHidden,
      restartBusy.token,
    );
    await page.waitForFunction(
      (n) => (window.__mentaculusCatchups || 0) > n,
      catchupsBefore,
      { timeout: 60000 },
    );
    const dataRestarted = await waitForCanvasMatch(page, dataScrolled, 60000);
    const restartDone = await page.evaluate(() => ({
      disabled: document.getElementById('restart').disabled,
      token: document.getElementById('status').dataset.phase,
      overlayHidden: document.getElementById('boot-overlay').hidden,
    }));
    check(
      state,
      'restart settles back to the live verdict and re-enables controls',
      !restartDone.disabled &&
        (restartDone.token === 'live' || restartDone.token === 'stale') &&
        restartDone.overlayHidden,
      restartDone.token,
    );
    check(
      state,
      'restart worker respawns over the same log (pan survives)',
      dataRestarted === dataScrolled,
    );

    // Reset: the worker clears the substrate and re-boots; every window
    // catches up on the fresh timeline — the original boot's canvas back.
    // The fresh boot's catch-up is heavy (faces upload per glyph, ADR-0078)
    // and can outlast the default poll on a cold run, so this leg waits
    // longer.
    await page.click('#reset');
    const resetBusy = await page.evaluate(() => ({
      disabled: document.getElementById('reset').disabled,
      token: document.getElementById('status').dataset.phase,
      overlayHidden: document.getElementById('boot-overlay').hidden,
    }));
    check(
      state,
      'reset disables controls and shows its phase',
      resetBusy.disabled && !resetBusy.overlayHidden,
      resetBusy.token,
    );
    await waitForCanvasMatch(page, data1, 60000);
    const resetDone = await page.evaluate(() => ({
      disabled: document.getElementById('reset').disabled,
      token: document.getElementById('status').dataset.phase,
      overlayHidden: document.getElementById('boot-overlay').hidden,
    }));
    check(
      state,
      'reset settles back to the live verdict and re-enables controls',
      !resetDone.disabled &&
        (resetDone.token === 'live' || resetDone.token === 'stale') &&
        resetDone.overlayHidden,
      resetDone.token,
    );
    check(state, 'reset boots a fresh timeline (the original canvas, fresh log)', true);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
