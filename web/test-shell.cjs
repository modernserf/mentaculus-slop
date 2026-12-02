// The ADR-0051 shell's end-to-end probe: a real Chromium, the real
// SharedWorker, the real WASM core, the real IndexedDB binding. Asserts the
// whole loop — boot over the substrate, catch-up replay, paint, routed
// input → machine → handler → command → render → deltas → repaint, and the
// decision-1 invariants: multi-window convergence and reload persistence.
//
// Run: NODE_PATH=<playwright node_modules> node web/test-shell.cjs
// (see web/README.md). Artifacts land in target/shell-test/.

const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');
const { chromium } = require('playwright');

const PORT = 8199;
const URL = `http://127.0.0.1:${PORT}/index.html`;
const OUT = path.join('target', 'shell-test');

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function waitForReady(page, timeoutMs = 20000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    if (await page.evaluate(() => window.__mentaculusReady === true)) return;
    await sleep(200);
  }
  throw new Error('the shell never painted (window.__mentaculusReady stayed false)');
}

async function canvasData(page) {
  return page.evaluate(() => document.getElementById('screen').toDataURL('image/png'));
}

async function waitForCanvasChange(page, prev, timeoutMs = 8000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    const now = await canvasData(page);
    if (now !== prev) return now;
    await sleep(150);
  }
  throw new Error('the canvas never changed');
}

async function deltas(page) {
  return page.evaluate(() => window.__mentaculusDeltas || 0);
}

/// The event round-trip (event → machine → handler → command → render →
/// deltas → repaint) crosses two postMessage hops — wait it out before the
/// next input, exactly the classic-Mac latency posture.
async function waitForDeltasGE(page, atLeast, timeoutMs = 8000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    if ((await deltas(page)) >= atLeast) return;
    await sleep(100);
  }
  throw new Error(`deltas never reached ${atLeast}`);
}

async function waitForCanvasMatch(page, otherData, timeoutMs = 8000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    const now = await canvasData(page);
    if (now === otherData) return now;
    await sleep(150);
  }
  throw new Error('the canvas never converged with the peer window');
}

async function main() {
  fs.mkdirSync(OUT, { recursive: true });
  const server = spawn('python3', ['web/serve.py', String(PORT)], { stdio: 'ignore' });
  try {
    await sleep(800);
    const browser = await chromium.launch();
    const context = await browser.newContext({ viewport: { width: 1100, height: 760 } });

    const fails = [];
    const check = (name, ok, detail = '') => {
      console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? ' — ' + detail : ''}`);
      if (!ok) fails.push(name);
    };

    // ---- window 1: boot, catch-up, paint --------------------------------
    const page1 = await context.newPage();
    page1.on('console', (m) => {
      if (m.type() === 'error') console.log('  [page1 console.error]', m.text());
    });
    page1.on('pageerror', (e) => console.log('  [page1 pageerror]', e.message));
    await page1.goto(URL);
    await waitForReady(page1);
    await waitForDeltasGE(page1, 1); // the viewport batch: resized + repainted
    const shot1 = path.join(OUT, 'window1-initial.png');
    await page1.screenshot({ path: shot1 });
    const data1 = await canvasData(page1);
    check('boot + catch-up + paint', data1.length > 2000, `${data1.length} bytes of PNG`);

    // ---- the interactive loop: click into the editor, type --------------
    // The editor morph lives on the text board since the demo went
    // three-board (ADR-0055): click the home board's "text" button first,
    // then the editor field at (24, 400), 232×16 logical — below the
    // showcase doc. Type; the buffer text must change on screen.
    const box = await page1.locator('#screen').boundingBox();
    const devW = await page1.evaluate(() => document.getElementById('screen').width);
    const pxPerLogical = box.width / (devW / 3); // CSS px per logical px
    await page1.mouse.click(box.x + 72 * pxPerLogical, box.y + 436 * pxPerLogical);
    await waitForDeltasGE(page1, await deltas(page1) + 1); // the navigation round-trip
    await sleep(400); // the presented board's repaint
    const before = await deltas(page1);
    await page1.mouse.click(box.x + 100 * pxPerLogical, box.y + 406 * pxPerLogical);
    await waitForDeltasGE(page1, before + 1); // the click's focus round-trip
    await page1.keyboard.press('End'); // unmapped key — drops, harmless
    await page1.keyboard.type('hello');
    await waitForDeltasGE(page1, before + 6); // five keys + the click
    const dataTyped = await waitForCanvasChange(page1, data1);
    const shot2 = path.join(OUT, 'window1-typed.png');
    await page1.screenshot({ path: shot2 });
    check('input loop: click → type → deltas → repaint', true, `${dataTyped.length} bytes`);

    // ---- multi-window: catch-up replay converges (decision 1) -----------
    const page2 = await context.newPage();
    page2.on('pageerror', (e) => console.log('  [page2 pageerror]', e.message));
    await page2.goto(URL);
    await waitForReady(page2);
    const data2 = await canvasData(page2);
    const dims2 = await page2.evaluate(() => {
      const c = document.getElementById('screen');
      return { w: c.width, h: c.height };
    });
    const dims1 = await page1.evaluate(() => {
      const c = document.getElementById('screen');
      return { w: c.width, h: c.height };
    });
    console.log('  dims page1 =', JSON.stringify(dims1), 'page2 =', JSON.stringify(dims2),
      'dataLen1 =', dataTyped.length, 'dataLen2 =', data2.length);
    check('window 2 catches up by log replay', data2 === dataTyped);

    // Type on window 2; window 1 converges.
    const box2 = await page2.locator('#screen').boundingBox();
    const before2 = await deltas(page2);
    await page2.mouse.click(box2.x + 100 * pxPerLogical, box2.y + 406 * pxPerLogical);
    await waitForDeltasGE(page2, before2 + 1);
    await page2.keyboard.type('!');
    await waitForDeltasGE(page2, before2 + 2);
    let data1b, data2b;
    const t0 = Date.now();
    while (Date.now() - t0 < 8000) {
      data1b = await canvasData(page1);
      data2b = await canvasData(page2);
      if (data1b !== dataTyped) break;
      await sleep(200);
    }
    console.log('  page1 deltas =', await deltas(page1), 'page2 deltas =', await deltas(page2),
      'page1 changed =', data1b !== dataTyped, 'match =', data1b === data2b);
    const data1c = data1b;
    check('window 2 input; window 1 converges', data1c === data2b && data1c !== dataTyped);

    // ---- the scroll gesture: wheel + drag-pan (ADR-0055's pure-local pan)
    // Wheel over an empty stretch of board: provisional pan per tick, one
    // commit on settle — the origin is database state, so window 2 must
    // converge by replay, not by gesture.
    const beforeScroll = await canvasData(page1);
    await page1.mouse.move(box.x + 300 * pxPerLogical, box.y + 150 * pxPerLogical);
    await page1.mouse.wheel(0, 60);
    await sleep(900); // the 150ms settle + the commit round trip
    const dataScrolled = await canvasData(page1);
    check('wheel pans the board', dataScrolled !== beforeScroll);
    const data2s = await waitForCanvasMatch(page2, dataScrolled);
    check('wheel pan commits as database state; window 2 converges', data2s === dataScrolled);

    // Drag-pan: press on empty board (the plane wins the press), drag with
    // provisional feedback, release — one semantic commit. The drag goes
    // against the wheel's direction: the text board's extent barely exceeds
    // the viewport, so the wheel row has already pushed the origin to its
    // clamp — dragging further that way is a no-op commit by construction.
    const beforeDrag = await canvasData(page1);
    await page1.mouse.move(box.x + 300 * pxPerLogical, box.y + 30 * pxPerLogical);
    await page1.mouse.down();
    await page1.mouse.move(box.x + 270 * pxPerLogical, box.y + 6 * pxPerLogical, { steps: 5 });
    await page1.mouse.up();
    await sleep(900);
    const dataDragged = await canvasData(page1);
    check('drag-pan commits on release', dataDragged !== beforeDrag);
    const data2d = await waitForCanvasMatch(page2, dataDragged);
    check('drag-pan commits as database state; window 2 converges', data2d === dataDragged);

    // ---- reload: the log survives (decision 2's IndexedDB binding) ------
    await page1.reload();
    await waitForReady(page1);
    const dataReloaded = await waitForCanvasMatch(page1, dataDragged);
    check('reload replays the stored log — pan included', dataReloaded === dataDragged);

    // ---- reset: a fresh timeline on demand -------------------------------
    // The stored session predates the current vocabulary (or the user just
    // wants a clean slate): the worker clears the substrate, re-boots, and
    // every window drops its compositor cache and catches up on the new
    // timeline. The fresh seed's canvas is the original boot's canvas —
    // same viewport, fresh log, typed text and pan gone.
    await page1.click('#reset');
    await waitForCanvasMatch(page1, data1);
    check('reset boots a fresh timeline (the original canvas, fresh log)', true);
    await waitForCanvasMatch(page2, data1);
    check('reset converges across windows', true);

    // ---- the web REPL (ADR-0062): click, type, enter, walk --------------
    // The home board's REPL morph: (280, 200), 288×224 logical — the input
    // line at its bottom edge, the "> " prompt always drawn. Click the
    // field, type a goal, enter: the transcript bands commit through the
    // driver's stamp-observed boundary (entries are database state, so
    // window 2 must converge by replay). Enter-again walks the parked
    // stream — one solution per gesture, then fail().
    const fieldX = box.x + 320 * pxPerLogical;
    const fieldY = box.y + 410 * pxPerLogical;
    await page1.mouse.click(fieldX, fieldY);
    await waitForDeltasGE(page1, await deltas(page1) + 1); // focus round-trip
    const beforeRepl = await deltas(page1);
    await page1.keyboard.type('1 + 1');
    await waitForDeltasGE(page1, beforeRepl + 5); // five keystrokes, five commands
    const dataTypedRepl = await waitForCanvasChange(page1, data1);
    const shotRepl = path.join(OUT, 'window1-repl-typed.png');
    await page1.screenshot({ path: shotRepl });
    await page1.keyboard.press('Enter'); // submit: the boundary evaluates
    const dataEntered = await waitForCanvasChange(page1, dataTypedRepl);
    const shotReplEntered = path.join(OUT, 'window1-repl-entered.png');
    await page1.screenshot({ path: shotReplEntered });
    check('repl: click → type → enter → the transcript commits', true,
      `${dataEntered.length} bytes; shots window1-repl-*.png`);
    const data2r = await waitForCanvasMatch(page2, dataEntered);
    check('repl entries commit as database state; window 2 converges', data2r === dataEntered);
    await page1.keyboard.press('Enter'); // enter-again: `;` — the parked stream exhausts
    const dataFailed = await waitForCanvasChange(page1, dataEntered);
    const shotReplFailed = path.join(OUT, 'window1-repl-failed.png');
    await page1.screenshot({ path: shotReplFailed });
    check('repl: enter-again walks the parked stream to fail()', true);
    await waitForCanvasMatch(page2, dataFailed);
    check('repl fail() converges across windows', true);

    // ---- the define flow (ADR-0063 decision 5): type a definition, enter
    // (string.parse classifies it, repl.session.define commits), then call
    // it — the transcript records input + the defined call's output, and
    // window 2 converges by replay (definitions are policy-interposable
    // transactions like any command).
    const beforeDefine = await deltas(page1);
    await page1.keyboard.type('sq(n, out):: out = n * n end');
    await waitForDeltasGE(page1, beforeDefine + 26); // the definition's keystrokes
    await page1.keyboard.press('Enter'); // the define commit
    const dataDefined = await waitForCanvasChange(page1, dataFailed);
    check('repl: a definition buffer defines through the command flow', true);
    const beforeCall = await deltas(page1);
    await page1.keyboard.type('sq(7)');
    await waitForDeltasGE(page1, beforeCall + 5);
    await page1.keyboard.press('Enter'); // the call evaluates
    const dataCalled = await waitForCanvasChange(page1, dataDefined);
    const shotReplCalled = path.join(OUT, 'window1-repl-called.png');
    await page1.screenshot({ path: shotReplCalled });
    check('repl: the defined predicate dispatches and prints', true,
      `${dataCalled.length} bytes; shot window1-repl-called.png`);
    await waitForCanvasMatch(page2, dataCalled);
    check('repl define + call converge across windows', true);

    await browser.close();

    console.log(fails.length ? `\n${fails.length} FAILED` : '\nall rows PASS');
    process.exitCode = fails.length ? 1 : 0;
  } finally {
    server.kill();
  }
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
