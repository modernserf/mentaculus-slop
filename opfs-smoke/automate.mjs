// The self-runner for the OPFS flush smoke test — automates one kill-mode
// row end-to-end against a real browser process: launch (persistent
// profile), drive the control page (persist → write → optional
// graceful/torn step), kill per the mode, relaunch on the same profile,
// Verify, and print the results row. Unclean kills are `SIGKILL` on the
// browser process — no cleanup, no handlers, the gold-standard crash.
//
// Usage: node automate.mjs <chromium|firefox|webkit> <scripted|hardkill|midwrite|graceful|torn>
// Needs `playwright` resolvable (npm install playwright) and the harness
// served on http://localhost:8130/ (python3 -m http.server 8130).
import { createRequire } from 'module';
import { mkdirSync, rmSync } from 'fs';
import { execSync } from 'child_process';

const require = createRequire('/tmp/');
const { chromium, firefox, webkit } = require('playwright');

const ENGINE = process.argv[2] || 'chromium';
const MODE = process.argv[3] || 'scripted';
const BASE = 'http://localhost:8130/';
const runStamp = `${ENGINE}-${MODE}-${process.pid}`;
const PROFILE = `/tmp/opfs-profiles/${runStamp}`;
const N_FRAMES = 50;

const engines = { chromium, firefox, webkit };
const browserType = engines[ENGINE];
if (!browserType) {
  console.error('unknown engine: ' + ENGINE);
  process.exit(2);
}

// Chromium-specific flags; Firefox/WebKit reject unknown chromium args.
const LAUNCH_ARGS = ENGINE === 'chromium' ? ['--no-sandbox', '--disable-dev-shm-usage'] : [];

const log = (s) => console.error('[runner] ' + s);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function launch() {
  const context = await browserType.launchPersistentContext(PROFILE, {
    headless: true,
    args: LAUNCH_ARGS,
  });
  const page = await context.newPage();
  await page.goto(BASE, { waitUntil: 'load' });
  return { context, page };
}

// Wait until the event log contains a marker (the page logs every stage).
async function waitEvent(page, marker, timeoutMs = 20000) {
  await page.waitForFunction((m) => document.getElementById('events').innerText.includes(m), marker, { timeout: timeoutMs });
}

async function driveWrite(page, n) {
  await page.fill('#write-n', String(n));
  await page.click('#btn-write');
  await waitEvent(page, 'write complete');
  const state = await page.textContent('#flushed-state');
  log('write done: ' + state.trim());
  return state;
}

async function hardKill() {
  // SIGKILL every process of this run's browser — nothing graceful
  // survives. The run stamp is unique per run and appears in the browser
  // cmdline regardless of how each engine spells its profile flag
  // (chromium --user-data-dir, firefox -profile, …). grep -v grep keeps
  // the probing pipeline's own lines out.
  const listing = execSync(`ps -eo pid,command | grep -F '${runStamp}' | grep -v grep || true`).toString().trim();
  // Forensic record: what matched, with full command lines, survives the
  // kill in a file (a self-kill would lose buffered stdout).
  const matched = listing
    .split('\n')
    .filter((l) => l.trim())
    .map((l) => {
      const pid = l.trim().split(/\s+/)[0];
      return { pid, cmd: l.trim() };
    });
  execSync(`printf '%s\n' ${JSON.stringify(listing)} > /tmp/kill-debug.log || true`);
  const self = String(process.pid);
  const targets = matched.filter((m) => m.pid !== self);
  log('SIGKILLing ' + targets.length + ' process(es): ' + targets.map((t) => t.pid).join(' '));
  if (targets.length) execSync(`kill -KILL ${targets.map((t) => t.pid).join(' ')}`);
  await sleep(800);
}

async function readVerdict(page) {
  // The verify button; then wait for the verdict to leave 'verifying…'.
  await page.click('#btn-verify');
  await page.waitForFunction(
    () => {
      const t = document.getElementById('verdict').textContent;
      return !t.includes('verifying…') && !t.includes('not yet run');
    },
    null,
    { timeout: 40000 },
  );
  const verdict = await page.textContent('#verdict .big');
  const lines = await page.textContent('#verdict pre');
  const record = await page.evaluate(() => JSON.parse(localStorage.getItem('opfs-flush-smoke-v1') || '{}'));
  return { verdict: verdict.trim(), lines: lines.trim(), record };
}

async function main() {
  rmSync(PROFILE, { recursive: true, force: true });
  mkdirSync(PROFILE, { recursive: true });

  log(`launching ${ENGINE} (profile ${PROFILE})`);
  const { context, page } = await launch();
  const ua = await page.evaluate(() => navigator.userAgent);
  const version = context.browser() ? context.browser().version() : (ua.match(/(Chrome|Firefox|Version)\/[\d.]+/) || ['unknown'])[0];
  log('engine: ' + ua + ' — version ' + version);

  try {
    await waitEvent(page, 'writer connected', 15000);
  } catch {
    const events = await page.textContent('#events');
    const noWorker = events.includes('SharedWorker unavailable');
    console.log(
      JSON.stringify(
        {
          date: new Date().toISOString().slice(0, 10),
          engine: ENGINE,
          mode: MODE,
          verdict: noWorker ? 'CANNOT HOST — no SharedWorker in this engine build' : 'writer never connected — see event log',
          events: events.trim().split('\n').slice(0, 5),
        },
        null,
        2,
      ),
    );
    await context.close().catch(() => {});
    process.exit(0);
  }
  const capUa = await page.textContent('#cap-table');
  log('writer connected; capabilities include UA row: ' + (capUa.includes('Chrome') ? 'chromium-like' : capUa.includes('Firefox') ? 'gecko-like' : 'other'));

  // eviction-protection request (page delegates to the window when the
  // worker navigator lacks it)
  await page.click('#btn-persist');
  await waitEvent(page, 'storage.persist');

  // --- the write phase -------------------------------------------------
  await driveWrite(page, N_FRAMES);

  // --- the kill, per mode ----------------------------------------------
  if (MODE === 'scripted') {
    await page.click('#btn-close-port');
    await waitEvent(page, 'port closed');
    log('port closed — worker should die (decision-1 lifetime contract)');
    await context.close();
  } else if (MODE === 'hardkill') {
    log('SIGKILL the browser process tree');
    await hardKill();
  } else if (MODE === 'midwrite') {
    await page.click('#btn-forever');
    // let it stream a while, then kill mid-flight
    await page
      .waitForFunction(
        () => {
          const r = JSON.parse(localStorage.getItem('opfs-flush-smoke-v1') || '{}');
          return r.progress && r.progress.flushed >= N_FRAMES + 20;
        },
        null,
        { timeout: 20000 },
      )
      .catch(() => log('progress threshold not observed before kill (slow stream?)'));
    log('SIGKILL mid-write');
    await hardKill();
  } else if (MODE === 'graceful') {
    await page.click('#btn-graceful');
    await waitEvent(page, 'graceful close:');
    log('graceful close done');
    await context.close();
  } else if (MODE === 'torn') {
    await page.click('#btn-torn-flushed');
    await waitEvent(page, 'torn frame injected');
    await context.close();
  } else {
    console.error('unknown mode: ' + MODE);
    process.exit(2);
  }

  // --- the recovery: relaunch on the SAME profile, verify ---------------
  await sleep(800);
  log('relaunching on the same profile');
  const { context: context2, page: page2 } = await launch();
  await waitEvent(page2, 'writer connected');

  let result;
  if (MODE === 'scripted' || MODE === 'hardkill' || MODE === 'midwrite') {
    // an unclean death: the harness verify plays the post-reload replay
    result = await readVerdict(page2);
  } else {
    // graceful / torn: the writer already closed cleanly or injected;
    // verify is still the read-back instrument
    result = await readVerdict(page2);
  }

  const flushed = result.record && result.record.progress ? result.record.progress.flushed : null;
  const binding = result.record && result.record.progress ? result.record.progress.binding : null;
  const recovered = (result.lines.match(/frames recovered: <\w*>(\d+)|frames recovered: (\d+)/) || [])[1] || (result.lines.match(/frames recovered: \D*(\d+)/) || [])[1] || '?';
  console.log(
    JSON.stringify(
      {
        date: new Date().toISOString().slice(0, 10),
        engine: ENGINE,
        browserVersion: version,
        ua: ua,
        mode: MODE,
        binding,
        flushed,
        recovered,
        verdict: result.verdict.replace(/\s+/g, ' '),
      },
      null,
      2,
    ),
  );
  console.error('--- verdict detail ---\n' + result.lines.replace(/<[^>]+>/g, ''));

  await context2.close().catch(() => {});
  rmSync(PROFILE, { recursive: true, force: true });
  process.exit(0);
}

main().catch((e) => {
  console.error('[runner] FAILED: ' + (e.stack || e.message || e));
  process.exit(1);
});
