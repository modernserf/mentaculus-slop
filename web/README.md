# The Mentaculus browser shell

The ADR-0051 deployment: the machine runs in a SharedWorker (the WASM core),
display windows are thin clients over protocol messages, and the frame log
lives in origin storage. One board, its morphs, editable in place — the
browser vertical slice.

## Run

```sh
./web/build.sh          # cargo build --release --target wasm32-unknown-unknown, copied to web/
python3 web/serve.py 8123   # any static server works; .wasm must serve as application/wasm
```

Open <http://localhost:8123/> in a browser. Click into the editor morph and
type — every visible character is a routed event → handler → command →
transaction → re-render → delta round-trip. Open a second window on the same
origin: it catches up by replaying the worker's message log and stays
converged (decision 1). Reload: the IndexedDB/OPFS log replays (decision 2).

## Deploy (GitHub Pages)

The shell is pure static hosting, so a Pages deploy is just assembly plus a
workflow: `bin/build-dist` lays out the artifact (shell files at the root,
boot sources at `mnt/` — mirroring `serve.py`'s mapping (ADR-0230) — and
`.github/workflows/deploy.yml` builds the WASM core, gates on
`web/smoke-node.cjs`, and publishes via `actions/deploy-pages` on every push
to `main`. One-time setup in the repo settings: Pages → Source = **GitHub
Actions**. The layout works at a project subpath because `worker.js`
resolves the boot sources against its own URL rather than the domain root —
the same bytes serve from `serve.py` locally and from
`<user>.github.io/<repo>/`. Pages caches (~10 min) replaces the dev
server's `no-store`; the stdlib's freshness probe and the reset button
remain the staleness remedies.

## Layout

| File                 | Role                                                                                                                                                                                                                                                                                     |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `mentaculus-wasm.js` | The shared loader: one module, two instantiations (worker session, window compositor)                                                                                                                                                                                                    |
| `worker.js`          | The SharedWorker host: substrate bindings, machine session, ports, catch-up, broadcast                                                                                                                                                                                                   |
| `client.js`          | The window: canvas paint, pointer/keyboard capture → wire events                                                                                                                                                                                                                         |
| `index.html`         | The page                                                                                                                                                                                                                                                                                 |
| `serve.py`           | Static server with the right MIME + no-cache headers; maps `/mnt/*` onto the repo's `mnt/` (the boot sources, ADR-0088/0230)                                                                                                                                                             |
| `build.sh`           | Builds `mentaculus_core.wasm` from the Rust lib                                                                                                                                                                                                                                          |
| `smoke-node.cjs`     | The wasm build's first gate: boot/deliver/replay in node, no browser                                                                                                                                                                                                                     |
| `e2e/`               | The end-to-end probes (Playwright): isolated runs — one server, one browser context (a fresh substrate) each — covering the editor input loop, multi-window, scroll gestures, reload/reset, the web REPL loop including its define flow (ADR-0063), and match-3 step playback (ADR-0225) |

## Architecture notes

- **The ABI** (`src/web.rs`) is hand-rolled `extern "C"` (revision 2): bytes
  in as `(ptr, len)` via `ment_alloc`; returns stage in an output buffer and
  come back as `(ment_out_ptr, length)`. The loader refuses a module whose
  `ment_abi_version()` is not 2. No C struct returns cross the boundary,
  and **no JS values do either** — the import object is `env`-only. (uuid's
  `js` randomness feature would pass a `js_sys::Uint8Array` object through
  wasm-bindgen's externref machinery, which the hand-rolled ABI does not
  carry; the id seam `src/ids.rs` builds RFC 9562 v7 values over a raw
  entropy import instead, and uuid is built for wasm32 without its rng
  features.)
- **Storage** (decision 2): OPFS sync access handles where the SharedWorker
  realm exposes them (write+flush per frame), IndexedDB otherwise (the
  acceptance note's binding). The frame codec lives in Rust
  (`src/storage.rs`); the substrate stores and retrieves bytes only, and the
  torn-tail posture rides `parse_log`'s `valid_len`.
- **The wire** (`src/wire.rs`): protocol messages and events as serde JSON;
  structured clone over the MessagePort after that (decision 4).
- **The audio bridge** (ADR-0174): `sound.play` is a machine effect, so the
  worker drains its play queue after each batch through the
  `env.ment_host_audio` import and posts one `{type:'audio'}` message — out
  of band, beside the message log, which is why replay and catch-up are
  silent. Exactly one window performs (the audio owner; the first port
  attached, handing off when a window says `{type:'bye'}` on `pagehide`),
  and `client.js` holds the bridge: base64 → `AudioBuffer` at the sound's
  own rate, a decoded-buffer cache keyed by content (the worker's
  "this owner already has that content" memo is fed by the window's
  `{type:'audio.have'}` acknowledgement after a decode, and healed by
  `audio.forget`), one master `GainNode` under every voice carrying the
  screen's `ui.screen.volume` and `ui.screen.muted` as **live** parameters
  (so a mute silences what is already sounding), and a bounded hold until
  autoplay's gesture gate opens. The window instantiation supplies a stub
  for the import (it runs no machine), and the seam's native half — which
  plays, and whether the mix alone warrants a batch — lives in
  `src/audio.rs` so it is testable on the host.
- **The transport's refill** (ADR-0183/0185): the same owner pulls music
  instead of the machine pushing it. While a transport plays, `client.js`
  keeps a half-second horizon on a 100 ms timer and posts
  `{type:'refill', from, to, epoch}`; the worker (owner only) calls
  `ment_audio_refill`, which clamps the raw frame window, applies the
  DB-resident `song.plan`, mints a voice per play, and drains the ordinary
  audio batch — so the answer is the same targeted `{type:'audio'}` message,
  now carrying `voice`/`at` on each scheduled play and the transport basis
  (`{playing, rate, frames, start, looping, run}`) beside the mix. The owner
  schedules at `at / rate` on its `AudioContext` clock, keys a node registry
  by voice, and cancels future voices with `src.stop()` on a stop or seek
  (`src.stop()` before a scheduled start means the cue never sounds).
  `ment_audio_state` returns the same batch shape with no plays; the worker
  posts it on owner election, so a reload or a handoff learns what to play.
  The playhead is the browser's: the scene declares
  `ui.section.playhead(ui.playhead(origin, frames))` and the client sets the
  phase through `ment_compositor_playhead` before each paint. The step phase
  (ADR-0225, amended by ADR-0233) is the third declared ephemeral phase:
  `ui.section.step` declares `ui.step(nonce, steps, duration_ms[, mode])`
  (clamp or wrap) with frame child sections, the compositor latches the
  browser clock per (section, nonce) through `ment_compositor_step_phase`,
  selects the visible frame (clamping or wrapping), and exposes
  `ment_compositor_stepping` for the client's rAF loop; reduced motion and
  the reference path paint clamp's final frame or wrap's resting frame. The
  palette cycle phase (ADR-0234) is the fourth: `ui.section.cycle` declares
  `ui.cycle(period_ms, origin, run)` and rotates a `theme2` bitmap's
  slot-to-color mapping on the same paint clock with a per-section latch
  (phase 0 static under reduced motion and the reference path), the
  compositor's `stepping` gate staying alive while a multi-entry cycle runs.
- **Wakes and the seeded environment** (ADR-0231): the display loop's
  second trigger is an explicit wake entry, never a hidden timer in the
  machine. The worker keeps one `setTimeout`, armed only while a presented
  view declares `ui.view.tick(ms)` (the session's `tickMs()` export reports
  the clamped fastest interval after every render); the callback calls
  `session.wake(Math.floor(Date.now() / 1000))` and broadcasts the resulting
  deltas, and boot/reset/restart disarm it. Each render pass carries one
  seeded Unix second into every view invocation, read in-language through
  the reserved-head `env.unix(out)`; the reference driver pins the seed and
  never ticks.
- **Conformance by construction**: each window instantiates the same Rust
  rasterizer the goldens pin (`src/render/`), so browser painting matches
  `render-demo`'s bytes by construction.
- **The wasm stack** (`.cargo/config.toml`): the machine's view invocation
  recurses, and the linker default (1 MB) overflows in the browser — the
  config raises the wasm stack to 32 MB. Load-bearing; do not remove.
- **Vocabulary evolution (dev-phase posture)**: the stdlib's freshness
  probe names the current vocabulary's newest requirement
  (`ui.cycle`, `ui.view.tick`, and `env.unix` today), so a log recorded by
  an older core re-lands the
  source on boot; `repair_screen` then defaults newly required
  screen attrs (a recorded frame — it runs once and replays
  deterministically). Repaired sessions keep their data but predate the
  current demo seed; the page's **reset session** button clears the
  substrate and re-boots every window onto a fresh timeline, and the page's
  **restart worker** button closes the SharedWorker so a fresh one spawns
  over the same log — the stale-worker remedy (a stale worker keeps its
  spawn-time module across reloads while any window holds it; the status
  line names the verdict `stale worker` when the worker's build stamp
  predates the window's core). Real schema
  migration over logs is unsolved (the retention/GC future, DESIGN.md #7).
- **Sliders** (ADR-0176): `ui.section.slider` crosses the wire as the
  decoded range bounds on the protocol `Section`, and the compositor
  classifies a press on a slider-stamped section as the slide gesture — the
  press jumps the thumb, moves ghost it through the existing gesture-rect
  channel, and the release commits one `ui.event.slid(value, tag)` (the
  client's `sliderFrame` binding marks the drag so the ghost holds until the
  commit's batch, then clears it). The arithmetic lives in the compositor,
  the in-language `ui.slider.thumb_x` its render-side twin; the client
  carries no third copy. Browse mode only — the assembly arms the capture
  there, so select mode leaves the slider event-transparent.
- **Boot sources (ADR-0088/0230)**: the worker fetches the five
  `mnt/stdlib/*.mnt` files plus `mnt/demo.mnt` from the serving origin at
  every session creation — boot and reset alike — so an edited `.mnt` file
  lands on the next reset with no wasm rebuild. The six named sources ride
  one JSON bundle across ABI v2 (`ment_session_new(log, sourcesJson, dev)`);
  the stdlib files load in one combined transaction, the demo separately
  after the face seed. A failed fetch or load fails the boot loudly (no
  bundled fallback): `serve.py` (or any static server mapping `mnt/`) is
  required at the boot moment. Load semantics are unchanged — the stdlib's
  freshness probe, the demo's seed-once posture, dev mode's force re-land.

- **Boot feedback (ADR-0188)**: the shell's boot status is browser-local
  chrome, not Mentaculus state. The worker posts out-of-band
  `{type:'status', phase, label}` messages at each boot/reset boundary —
  `opening-log`, `loading-core`, `fetching-sources`, `replaying-log`,
  `ready`, plus `resetting` on reset and `restarting` on restart — and keeps
  the active one so a port joining mid-boot sees it immediately. The window
  adds its own phases (`connecting`, `compiling-core`, `replaying-scene`,
  `painting`), shows the status line's phase label (with a CSS-only
  indeterminate mark that keeps moving while either realm blocks in WASM),
  and shows a `#boot-overlay` placeholder over the empty `#frame` until the
  first authoritative paint hides it and merges into the existing
  `live · core …` / `stale worker …` verdict. Errors surface their message
  in the status line (`boot failed: …` / `reset failed: …`), reset and
  restart controls disable while a transition is in flight and guard
  duplicate requests worker-side, and the status line is an
  `aria-live="polite"` status region with static marks under
  `prefers-reduced-motion`. Readiness (`window.__mentaculusReady`) still
  fires only on the first paint.
- **Frame captures** (an ADR-0054 decision-3 correction found by this
  shell): focus targets morph _frames_ (decision 6), and keys route through
  the focused section's capture set (ADR-0052) — so the driver gives each
  frame the union of its view subtree's capture sets. The view's own
  sections still win topmost-first; the frame catches what leaks (the
  morph's empty areas).

## Tests

```sh
node web/smoke-node.cjs     # fast, no browser: boot, deliver, rects, reload replay
npm install                 # playwright is the root package.json's one devDependency
npm run pw:install          # npx playwright install chromium (once)
npm run test:e2e            # every probe
```

(A global install works too: `NODE_PATH=<playwright node_modules> node
web/e2e/run.cjs`.)

The probes are isolated: each script spawns its own server and Chromium with
one browser context (a fresh substrate per probe), and locates by identity,
never geometry (ADR-0160): morphs by ident through the rects hook
(`window.__mentaculusRects`), tagged sections by tag through the sections
hook (`window.__mentaculusSections`) — both shipped with every batch, the
helpers' `clickTag` failing loudly on zero or multiple matches (scope by
owning morph when a screen genuinely carries collisions). A single probe's
rows:

- `boot-input.cjs`: boot phases surface in the shell chrome · status resolves to the build-stamp verdict · boot overlay clears on first paint · boot + catch-up + paint · input loop: click → type → deltas → repaint · layer chord: chrome hides · layer chord: chrome returns · spring chord: hold arms select · spring chord: release restores browse · error text surfaces in the status line
- `inspector.cjs`: mode toggle arms select · select-mode press selects and rings · mode and selection converge by log replay · toggle back to browse; window 2 converges by replay · browse acts on the selection: close commits · the browse close converges by replay · screen picker activates the dark screen · screen picker returns to the root screen
- `windows.cjs`: window 2 catches up by log replay · window 2 input; window 1 converges · wheel pan commits as database state; window 2 converges · drag-pan commits as database state; window 2 converges
- `persistence.cjs`: wheel pans the board · reload replays the stored log — pan included · restart disables controls and shows its phase · restart settles back to the live verdict and re-enables controls · restart worker respawns over the same log (pan survives) · reset disables controls and shows its phase · reset settles back to the live verdict and re-enables controls · reset boots a fresh timeline (the original canvas, fresh log)
- `migration.cjs`: fresh v2 boot stores per-unit records (magic first) · v1 shape seeded (one whole-blob record) · migrated replay matches the fresh boot canvas · post-migration shape: v2 records, the logs store gone · probe threw
- `repl.cjs`: repl: click → type → enter → the transcript commits · repl entries commit as database state; window 2 converges · repl: enter-again walks the parked stream to fail() · repl fail() converges across windows · repl: a definition buffer defines through the command flow · repl: the defined predicate dispatches and prints · repl define + call converge across windows
- `match3.cjs`: a gap click commits and the cascade plays through frames · playback settles on the changed final frame · a second window replays and converges on the settled frame
- `animation.cjs`: the looping sprite plays and wraps without transactions · the cycle specimens rotate without transactions · reduced motion paints the animation static
- `string-editor.cjs`: string editor: typing, newline, and soft wrap render · string editor: click-to-caret and drag-select place the caret and selection · string editor: paste ingress inserts normalized text · string editor: arrow navigation scrolls the caret into view · string editor: wheel scrolls the overflowing field in place · string editor: Commit writes the value and converges by replay · string editor: Reset disposes the draft and converges by replay
- `windowed-select.cjs`: palette select toggle arms select mode · body click navigates in select mode · palette dispatch navigates in select mode · field takes the caret and types in select mode · slider slides in select mode · bar drag moves the window in select mode · corner drag resizes the window in select mode · palette browse toggle dispatches in select mode · windowed-select state converges in a peer window
- `selection.cjs`: palette marquee row arms the band tool · graphics board presents under the marquee tool · marquee band selects both shapes · shift bar-press toggles a selected member · bar drag moves every selected member together · inspector close fans out over the selection · selection state converges in a peer window
- `scroll-consumers.cjs`: table: wheel scrolls the overflowing armed body without panning the board · bitmap: wheel scrolls the zoomed overflowing content in both axes without panning the board · bitmap: zoom out clamps the retained offset back into the fitted frame · repl: wheel scrolls the overflowing armed transcript under the fixed input · repl: the next entry tail-follows to the newest bottom band · repl: wheel over the fixed input band falls through and pans the plane
- `scroll-experience.cjs`: scroll: thumb drag scrubs the armed content without panning the board · scroll: Alt-drag scrolls armed content without panning the board · scroll: plain drag inside armed content still reaches the view handler · scroll: wheel over the intercepted armed section scrolls without panning · scroll: wheel over empty board pans the plane
- `repaint.cjs`: boot paints · gallery present: deliver + paint · drag commits land · probe threw

The SharedWorker's console messages do not surface in every headless harness
— delivery outcomes ride the batch logs into the page console instead (the
`view runtime:` lines).
