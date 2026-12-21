// The e2e runner: every probe is an isolated run — its own static server,
// its own Chromium, one browser context (a fresh substrate). Sequential,
// so the shared port and one Chromium at a time are safe. Run:
//   NODE_PATH=<playwright node_modules> node web/e2e/run.cjs
'use strict';

const { spawnSync } = require('child_process');
const path = require('path');

const PROBES = ['boot-input.cjs', 'windows.cjs', 'persistence.cjs', 'migration.cjs', 'repl.cjs', 'inspector.cjs', 'match3.cjs', 'animation.cjs', 'string-editor.cjs', 'windowed-select.cjs', 'selection.cjs', 'scroll-consumers.cjs', 'scroll-experience.cjs', 'repaint.cjs'];

let failed = 0;
for (const probe of PROBES) {
  console.log(`\n=== ${probe} ===`);
  const r = spawnSync(process.execPath, [path.join(__dirname, probe)], {
    stdio: 'inherit',
    env: process.env,
  });
  if (r.status !== 0) failed++;
}
console.log(failed ? `\n${failed} probe(s) FAILED` : '\nall probes PASS');
process.exitCode = failed ? 1 : 0;
