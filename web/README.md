# The Mentaculus browser shell

The ADR-0051 deployment: the machine runs in a SharedWorker (the WASM core),
display windows are thin clients over protocol messages, and the frame log
lives in origin storage. One board, its morphs, editable in place — the
WORKPLAN T7 vertical slice.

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

## Layout

| File                 | Role                                                                                                                                                                                                                       |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `mentaculus-wasm.js` | The shared loader: one module, two instantiations (worker session, window compositor)                                                                                                                                      |
| `worker.js`          | The SharedWorker host: substrate bindings, machine session, ports, catch-up, broadcast                                                                                                                                     |
| `client.js`          | The window: canvas paint, pointer/keyboard capture → wire events                                                                                                                                                           |
| `index.html`         | The page                                                                                                                                                                                                                   |
| `serve.py`           | Static server with the right MIME + no-cache headers                                                                                                                                                                       |
| `build.sh`           | Builds `mentaculus_core.wasm` from the Rust lib                                                                                                                                                                            |
| `smoke-node.cjs`     | The wasm build's first gate: boot/deliver/replay in node, no browser                                                                                                                                                       |
| `test-shell.cjs`     | The end-to-end probe (Playwright): all seventeen rows, including the editor input loop, multi-window, scroll gestures, reload, the web REPL loop, and the REPL's define flow (ADR-0063: type a definition, enter, call it) |

## Architecture notes

- **The ABI** (`src/web.rs`) is hand-rolled `extern "C"`: bytes in as
  `(ptr, len)` via `ment_alloc`; returns stage in an output buffer and come
  back as `(ment_out_ptr, length)`. No C struct returns cross the boundary,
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
- **Conformance by construction**: each window instantiates the same Rust
  rasterizer the goldens pin (`src/render/`), so browser painting matches
  `render-demo`'s bytes by construction.
- **The wasm stack** (`.cargo/config.toml`): the machine's view invocation
  recurses, and the linker default (1 MB) overflows in the browser — the
  config raises the wasm stack to 32 MB. Load-bearing; do not remove.
- **Vocabulary evolution (dev-phase posture)**: the bundled glossary's
  freshness probe names the current vocabulary's newest requirement
  (`screen.origin` today), so a log recorded by an older core re-lands the
  bundled source on boot; `repair_screen` then defaults newly required
  screen attrs (a recorded frame — it runs once and replays
  deterministically). Repaired sessions keep their data but predate the
  current demo seed; the page's **reset session** button clears the
  substrate and re-boots every window onto a fresh timeline. Real schema
  migration over logs is unsolved (the retention/GC future, DESIGN.md #7).
- **Frame captures** (an ADR-0054 decision-3 correction found by this
  shell): focus targets morph _frames_ (decision 6), and keys route through
  the focused section's capture set (ADR-0052) — so the driver gives each
  frame the union of its view subtree's capture sets. The view's own
  sections still win topmost-first; the frame catches what leaks (the
  morph's empty areas).

## Tests

```sh
node web/smoke-node.cjs     # fast, no browser
NODE_PATH=<playwright node_modules> node web/test-shell.cjs   # all thirteen rows
```

`test-shell.cjs` rows: boot + catch-up + paint · input loop (click → type →
deltas → repaint) · window 2 catches up by log replay · window 2 input and
window 1 converge · wheel pan commits as database state, window 2 converging ·
drag-pan committing on release, window 2 converging · reload replays the
stored log — pan included. The SharedWorker's
console messages do not surface in every headless harness — delivery
outcomes ride the batch logs into the page console instead (the
`view runtime:` lines).
