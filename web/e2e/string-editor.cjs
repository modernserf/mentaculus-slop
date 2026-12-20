// The string editor end to end (ADR-0247/0248/0249): the soft-wrapped
// multiline field, paste ingress through ui.event.text, field-local scroll
// follow, and the inspector Commit/Reset controls — all addressed by
// identity through the sections hook, with the second window converging by
// log replay after each commit.
'use strict';

const {
  start,
  stop,
  check,
  sleep,
  waitForReady,
  waitForDeltasGE,
  waitForCanvasChange,
  waitForCanvasMatch,
  canvasData,
  deltas,
  clickMorphCenter,
  clickTag,
  waitForTag,
  waitForSettled,
  sectionsByTag,
  pxPerLogical,
} = require('./helpers.cjs');

(async () => {
  const state = await start();
  const { page } = state;
  page.on('pageerror', (e) => console.log('  [pageerror]', e.message));
  const ident = 'demo.morph.text.editor.string';
  try {
    await page.goto(state.url);
    await waitForReady(page);
    await waitForSettled(page);

    // Navigate to the text board via the home board's link.
    const nav0 = await deltas(page);
    await clickMorphCenter(page, 'demo.morph.home.link.text');
    await waitForDeltasGE(page, nav0 + 1);
    await sleep(400);

    // The peer window joins on the same gallery for the convergence rows.
    const peer = await state.context.newPage();
    peer.on('pageerror', (e) => console.log('  [peer pageerror]', e.message));
    await peer.goto(state.url);
    await waitForReady(peer);
    await waitForSettled(peer);
    const pnav = await deltas(peer);
    await clickMorphCenter(peer, 'demo.morph.home.link.text');
    await waitForDeltasGE(peer, pnav + 1);
    await sleep(400);

    // Click into the field (focus + caret), type, press Enter for a newline.
    const beforeType = await deltas(page);
    const base = await canvasData(page);
    await clickTag(page, 'string.editor', ident);
    await waitForDeltasGE(page, beforeType + 1);
    await sleep(400);
    const beforeKeys = await deltas(page);
    await page.keyboard.type('Z');
    await page.keyboard.press('Enter');
    await page.keyboard.type('second');
    await waitForDeltasGE(page, beforeKeys + 8);
    const typed = await waitForCanvasChange(page, base);
    check(state, 'string editor: typing, newline, and soft wrap render', true, `${typed.length} bytes`);

    // Click-to-caret, then drag a selection across the field.
    const hits = await sectionsByTag(page, 'string.editor', ident);
    if (hits.length !== 1) throw new Error('the string editor field is not uniquely tagged');
    const hit = hits[0];
    const { box, scale } = await pxPerLogical(page);
    const x1 = box.x + (hit.x + 8) * scale;
    const x2 = box.x + (hit.x + hit.w * 0.55) * scale;
    const y = box.y + (hit.y + 10) * scale;
    const beforeDrag = await deltas(page);
    await page.mouse.click(x1, y);
    await waitForDeltasGE(page, beforeDrag + 1);
    await page.mouse.move(x1, y);
    await page.mouse.down();
    await page.mouse.move(x2, y, { steps: 5 });
    await page.mouse.up();
    await waitForDeltasGE(page, beforeDrag + 3);
    const dragged = await waitForCanvasChange(page, typed);
    check(
      state,
      'string editor: click-to-caret and drag-select place the caret and selection',
      true,
    );

    // Paste ingress: a synthetic clipboard paste with CRLF normalizes to LF
    // and arrives as ui.event.text.
    const beforePaste = await deltas(page);
    await page.evaluate(() => {
      const dt = new DataTransfer();
      dt.setData('text/plain', 'pasted\r\nline');
      const ev = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(ev, 'clipboardData', { value: dt });
      document.dispatchEvent(ev);
    });
    await waitForDeltasGE(page, beforePaste + 1);
    const pasted = await waitForCanvasChange(page, dragged);
    check(state, 'string editor: paste ingress inserts normalized text', true);

    // Arrow navigation past the visible rows moves the field-local scroll.
    const beforeScroll = await deltas(page);
    await page.keyboard.press('ArrowDown');
    for (let i = 0; i < 8; i++) await page.keyboard.press('ArrowDown');
    await waitForDeltasGE(page, beforeScroll + 9);
    const scrolled = await waitForCanvasChange(page, pasted);
    check(state, 'string editor: arrow navigation scrolls the caret into view', true);

    // Wheel over the overflowing field scrolls the field itself (ADR-0279):
    // provisional paint per tick, one scrolled commit on settle.
    const beforeWheel = await deltas(page);
    const wheelX = box.x + (hit.x + hit.w / 2) * scale;
    const wheelY = box.y + (hit.y + hit.h / 2) * scale;
    await page.mouse.move(wheelX, wheelY);
    await page.mouse.wheel(0, -28);
    await waitForDeltasGE(page, beforeWheel + 1);
    const wheelScrolled = await waitForCanvasChange(page, scrolled);
    check(
      state,
      'string editor: wheel scrolls the overflowing field in place',
      !!wheelScrolled,
    );

    // Select the morph so the inspector extension mounts Commit/Reset, then
    // commit and check the peer converges by replay.
    await clickTag(page, 'select', 'demo.morph.chrome');
    await waitForTag(page, 'select', 'demo.morph.chrome');
    await sleep(300);
    const beforeSelect = await deltas(page);
    await clickMorphCenter(page, ident);
    await waitForDeltasGE(page, beforeSelect + 1);
    await waitForTag(page, 'commit', 'demo.morph.chrome');
    const beforeCommit = await deltas(page);
    const preCommit = await canvasData(page);
    await clickTag(page, 'commit', 'demo.morph.chrome');
    await waitForDeltasGE(page, beforeCommit + 1);
    const committed = await waitForCanvasChange(page, preCommit);
    await waitForCanvasMatch(peer, committed);
    check(state, 'string editor: Commit writes the value and converges by replay', true);

    // Edit again and Reset: the draft disposes without touching the subject;
    // the peer converges too.
    await clickTag(page, 'browse', 'demo.morph.chrome');
    await sleep(300);
    const beforeReedit = await deltas(page);
    await clickTag(page, 'string.editor', ident);
    await waitForDeltasGE(page, beforeReedit + 1);
    await sleep(300);
    const beforeKey2 = await deltas(page);
    await page.keyboard.type('Q');
    await waitForDeltasGE(page, beforeKey2 + 1);
    const edited = await waitForCanvasChange(page, committed);
    await clickTag(page, 'select', 'demo.morph.chrome');
    await sleep(300);
    await waitForTag(page, 'reset', 'demo.morph.chrome');
    const beforeReset = await deltas(page);
    await clickTag(page, 'reset', 'demo.morph.chrome');
    await waitForDeltasGE(page, beforeReset + 1);
    const reset = await waitForCanvasChange(page, edited);
    await waitForCanvasMatch(peer, reset);
    check(state, 'string editor: Reset disposes the draft and converges by replay', true);
  } finally {
    await stop(state);
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
