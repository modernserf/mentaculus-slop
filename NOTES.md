# Repaint-perf workstream — measurement notes

The charter (WORKSTREAM.md) measures before fixing; each probe's verdict lands
here, each decision as an ADR (0094–0098 reserved). All native numbers are
release-profile test runs on the workstream sandbox (aarch64 Linux, Rust
1.101-nightly); browser numbers are the `web/e2e/repaint.cjs` probe on headless
Chromium (SharedWorker ⇒ IndexedDB substrate), which is also the regression
meter for the browser half.

## Verdict 1 — the move-commit render's phases (native)

`MENT_PERF_PHASES=1 cargo test bench_move_render_font_gallery` — env-gated
phase timers (`src/perf.rs`) in `Driver::render` and `Reconciler::reconcile`.

A move-commit render (one caption moved, 1 delta message) costs ~245–250 ms,
split:

| phase                             | time    | share |
| --------------------------------- | ------- | ----- |
| assembly (ids + view invocations) | ~66 ms  | 27%   |
| reconcile — `resolve_tree`        | ~179 ms | 73%   |
| reconcile — diff walk             | ~0.3 ms | ~0%   |
| envelope + sends                  | ~20 µs  | ~0%   |

**The reconciler's diff — ADR-0040's "whole-tree reconcile" stance, triage
suspect 1 — is free.** The walk that decides deltas costs 0.3 ms against a
463-message emission. The cost is entirely `resolve_tree`: re-decoding the
element tree into shadow shapes and re-resolving every referenced resource,
every emission, with no dedup.

### resolve_tree anatomy (per emission, counters in `perf::resolves`)

- **12,393 glyph-bitmap resolves** and **131 face-shadow builds** per
  emission. Every `ui.text` op resolves its style entity fresh
  (`resolve_style`); a text style's resolution re-resolves the face shadow
  (`resolve_face`) — the face table's cached metrics _plus_ a full
  per-glyph `resolve_bitmap` walk (attribute reads + byte decode + `to_vec`
  copy per glyph). 131 text styles × ~95 glyphs ≈ 12.4k bitmap decodes
  where ~190 distinct resources exist: **~66× duplicated decode work per
  emission**, pure function of machine state (`&Machine` — immutable during
  resolve), so within-emission memoization is semantically invisible.
- The gallery's two bundled faces each have ~95 character entities.

## Verdict 2 — log-length scaling (native): flat

`bench_move_render_log_scaling`: 1,600 invisible frames (a scratch entity's
position flip-flop — 2 datoms/frame, nothing presented reads it) accumulated
behind the same repeated move-commit render:

| noop frames | log bytes | move render |
| ----------- | --------- | ----------- |
| 100         | 17 KB     | ~248 ms     |
| 400         | 68 KB     | ~248 ms     |
| 1,600       | 272 KB    | ~251 ms     |

**No native log-length term** in the measured range (0 → 1,600 frames): the
BTreeSet log's lookups are O(log n) and drowned by the fixed resolve cost.
Frame economics: ~170 bytes per trivial frame — the durable log grows ~170 B
per gesture commit, which is what the browser substrate's per-commit cost
scales with (verdict 3).

## Verdict 3 — the browser timeline (Chromium, idb substrate)

`web/e2e/repaint.cjs`: boot → present the font gallery → six caption drags
(pointer down, five rAF-paced moves, release), marks collected from
`window.__perf` (worker `deliverBatch`/`idb.put` spans merged with the
window's paint spans). Pre-fix numbers first; the **after-ADR-0094/0095**
columns follow.

| span (steady-state per drag)     | before        | after       |
| -------------------------------- | ------------- | ----------- |
| deliverBatch (move commit, wasm) | ~580 ms       | **~200 ms** |
| first commit's deliverBatch      | ~1.1 s        | ~405 ms     |
| native move-commit render        | ~245 ms       | **~82 ms**  |
| idb.put (whole-log echo)         | ~280–1,750 ms | unchanged   |
| commit paint (full-screen)       | ~38 ms        | unchanged   |
| ghost paints (per rAF frame)     | 30–45 ms      | unchanged   |

- **Boot to first paint: ~10 s** (unchanged — boot pays the demo machine's
  seed transactions, face uploads per glyph, and the catch-up replay on top
  of one whole-plane render).
- The wasm multiplier on the machine half is ~2.4× native and consistent
  pre/post fix — no browser-specific blowup in the resolve path.
- **idb.put: ~190–290 ms steady state** (the pre-fix tail reached 1.75 s
  under queued load) re-putting the ~1.3 MB boot log every frame. The echo
  is now the largest per-commit cost in the browser — the substrate ADR is
  next.
- Not measured: the WebKit/OPFS path (no WebKit harness here; OPFS
  appends are sync write+flush per frame, expected cheaper than the idb
  echo — ADR-0051 decision 7's split).

**The "several seconds to settle" report is the sum of several halves**: a
~0.6 s commit render (wasm), the idb echo stacking behind it, ghost paints
per frame — and, until this workstream's probe exposed it, the ghost-clear
defect below which **silently dropped the commit batch's repaint
entirely**, so the display caught up only on the _next_ interaction's
batches. A slow machine multiplies every term.

## Defects found en route

1. **Ghost-clear race (fixed here, `web/client.js` `clearGhost`)**: a
   previous drag's commit batch can land after the next press has begun
   (the machine render is slow); `clearGhost` unconditionally wiped the
   live gesture's section ids, after which the ghost seam's `paintOutline`
   threw at the wasm ABI (u64 id crossing as BigInt) — aborting that
   batch's paint (commit repaint lost) or, mid-gesture, killing the new
   ghost's every frame. Fix: `clearGhost` returns early when a gesture is
   live or the ids are already cleared. The e2e suite and the repaint probe
   are green with it.
2. **Off-screen morphs route to nothing** (noted, not fixed — interaction
   semantics, not repaint): the character editor morph's stored position
   (x 656) lies beyond the 480-wide viewport; a press there captures
   nothing and no events are sent. The probe drags the caption morph
   instead (identical commit cost — the whole-plane re-invocation).

## Verdict 4 — the character-table view's ~52 ms (native): proportional interpretation

`bench_char_table_row_anatomy` times the view's in-language pieces in
isolation (ADR-0094/0095 landed):

| piece                                                                      | per call |
| -------------------------------------------------------------------------- | -------- |
| `ui.font.instance.pitch` (3 datom reads + sum)                             | ~260 µs  |
| `ui.font.instance.row` (glyph lookup, 2 datom reads, 3 renders, 5 concats) | ~281 µs  |
| `ui.font.instance.rows` (the full ~94-row recursion)                       | ~53 ms   |
| `view_tree` (the whole table morph invocation)                             | ~55 ms   |

ADR-0095's counters prove the entity-lookup quadratic is gone (`glyph_scanned`
per emission: 8,742 → one ~94-entity build walk, then 0). What remains is
**~94 rows × ~560 µs of genuine interpretation** — the row clause and the
rows recursion each ~280 µs of goals (datom reads, string render/concat
chains, section/map construction) at the interpreter's per-goal floor
(~20–80 µs on these mixes). The `db.datom` reads themselves are index-served
and the attr boxes carry parsed uuids; nothing duplicated remains.

The remaining lever is the interpreter's per-goal floor — the language
workstream's domain, not this one. After ADR-0094 the move-commit render
stands at ~82 ms native: ~53 ms this view's proportional interpretation,
~16 ms resolve, the rest assembly/envelope.

## Fix status, ranked by this evidence

1. **Within-emission resource memo in `resolve_tree`** — **landed as
   ADR-0094**: the ~179 ms resolve phase fell to ~16 ms (style resolves
   189→15, face builds 131→2, bitmap decodes 12,393→187); the move-commit
   render fell ~245 → ~82 ms native, ~580 → ~200 ms in the browser.
2. **Character-table view's glyph lookup** — **landed as ADR-0095** (the
   engine-side character table, shared with the face-shadow build): the
   per-row quadratic lookup is gone (counters: 8,742 candidate reads → one
   ~94-entry build per invalidation). Verdict 4 records what remains:
   proportional interpretation at the interpreter's per-goal floor — out of
   this workstream's scope, not a duplication defect.
3. **Substrate incrementality** (the idb echo): per-frame keys or
   coalesced puts — an ADR-0051 decision 7 amendment. Now the largest
   browser per-commit cost (~200 ms machine half, ~190–290 ms echo, ~40 ms
   paint); grows more valuable every frame of a session. Next up.
4. **Client paint reuse** (~40 ms commit paint, ~245 ms across a drag's six
   ghost frames): backing-store/ImageData reuse + dirty-rect painting.
   Smaller, browser only.
5. NOT worth pursuing (measured away): reconcile diff-walk fast paths,
   render-skip-on-no-presented-touch, whole-plane re-invocation memo — the
   diff walk is 0.3 ms; any change there optimizes noise.
