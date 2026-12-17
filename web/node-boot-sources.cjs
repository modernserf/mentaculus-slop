// Node-side boot-source reader for the wasm probes (smoke-node and the
// buffer probes): mirrors the worker's live fetch — the five stdlib files
// plus the demo source — from the repo's mnt/ directory.
'use strict';

const fs = require('fs');
const path = require('path');

const STDLIB_FILES = ['core.mnt', 'db.mnt', 'ui.mnt', 'media.mnt', 'repl.mnt'];

function readBootSources(repoRoot = path.join(__dirname, '..')) {
  const read = (rel) => fs.readFileSync(path.join(repoRoot, rel), 'utf8');
  return {
    stdlib: STDLIB_FILES.map((name) => {
      const rel = `mnt/stdlib/${name}`;
      return { path: rel, text: read(rel) };
    }),
    demo: { path: 'mnt/demo.mnt', text: read('mnt/demo.mnt') },
  };
}

module.exports = { readBootSources, STDLIB_FILES };
