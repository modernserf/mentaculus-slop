// The web REPL loop end to end (ADR-0062/0063): click → type → enter →
// the transcript commits → enter-again walks the parked stream → a
// definition defines through the command flow → the call dispatches and
// prints. Entries are database state, so a second window converges by
// replay after each commit.
'use strict';

const {
  start,
  stop,
  check,
  waitForReady,
  waitForDeltasGE,
  waitForCanvasChange,
  waitForCanvasMatch,
  canvasData,
  deltas,
  clickMorph,
  waitForSettled,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page: page1 } = state;
  page1.on('pageerror', (e) => console.log('  [page1 pageerror]', e.message));
  try {
    await page1.goto(state.url);
    await waitForReady(page1);
    const peer = await state.context.newPage();
    peer.on('pageerror', (e) => console.log('  [peer pageerror]', e.message));
    await peer.goto(state.url);
    await waitForReady(peer);

    // The REPL morph's input line: offset (40, 210) — the field at the
    // morph's bottom edge, the "> " prompt always drawn.
    const clickField = async (page) => {
      const before = await deltas(page);
      await clickMorph(page, 'demo.morph.repl', 40, 210);
      await waitForDeltasGE(page, before + 1); // the focus round-trip
      return deltas(page);
    };

    const preRepl = await canvasData(page1); // the baseline: pre-focus
    const beforeRepl = await clickField(page1);
    await page1.keyboard.type('1 + 1');
    await waitForDeltasGE(page1, beforeRepl + 5); // five keystrokes, five commands
    const dataTypedRepl = await waitForCanvasChange(page1, preRepl);
    await page1.keyboard.press('Enter'); // submit: the boundary evaluates
    const dataEntered = await waitForCanvasChange(page1, dataTypedRepl);
    check(state, 'repl: click → type → enter → the transcript commits', true);
    const data2r = await waitForCanvasMatch(peer, dataEntered);
    check(state, 'repl entries commit as database state; window 2 converges', data2r === dataEntered);

    await page1.keyboard.press('Enter'); // enter-again: `;` — the parked stream exhausts
    const dataFailed = await waitForCanvasChange(page1, dataEntered);
    check(state, 'repl: enter-again walks the parked stream to fail()', true);
    await waitForCanvasMatch(peer, dataFailed);
    check(state, 'repl fail() converges across windows', true);

    // The define flow (ADR-0063 decision 5): type a definition, enter
    // (string.parse classifies it, repl.session.define commits), then call
    // it — the transcript records input + the defined call's output.
    const beforeDefine = await deltas(page1);
    await page1.keyboard.type('sq(n, out):: out = n * n end');
    await waitForDeltasGE(page1, beforeDefine + 26); // the definition's keystrokes
    await page1.keyboard.press('Enter'); // the define commit
    const dataDefined = await waitForCanvasChange(page1, dataFailed);
    check(state, 'repl: a definition buffer defines through the command flow', true);
    const beforeCall = await deltas(page1);
    await page1.keyboard.type('sq(7)');
    await waitForDeltasGE(page1, beforeCall + 5);
    await page1.keyboard.press('Enter'); // the call evaluates
    const dataCalled = await waitForCanvasChange(page1, dataDefined);
    check(state, 'repl: the defined predicate dispatches and prints', true);
    await waitForCanvasMatch(peer, dataCalled);
    check(state, 'repl define + call converge across windows', true);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
