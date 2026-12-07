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

## Verdict 6 — the client paint's anatomy (Chromium, idb substrate): wasm raster, not blit

`web/e2e/repaint.cjs` extended to print the paint spans' `rasterMs`/`blitMs`
extras (the marks carried them; the probe never printed them). Steady state
per drag, pre-ADR-0097:

| span (steady state per drag)   | total   | raster  | blit    |
| ------------------------------ | ------- | ------- | ------- |
| commit paint (full-screen)     | ~39 ms  | ~39 ms  | ~0–1 ms |
| ghost paints (6 per rAF frame) | ~240 ms | ~237 ms | ~2–3 ms |

**The paint cost is ~97% wasm rasterization** — `comp.paint` writing all
2136×1326 device pixels into a fresh framebuffer per call — not the blit
path: the canvas re-`width` assignment, the `ImageData` wrap, and
`putImageData` are 0–3 ms noise. The lever is rasterizing less, not blitting
smarter. And the raster is grossly larger than what changes: paints are
bounds-clipped (every fill's device pixels pass the clip test, the section
walk intersects each section's bounds into the clip on the way down), so a
section whose bounds miss a changed region paints nothing there; the move
commit's delta is one morph-scoped message (`UpsertSection` on the moved
frame), and the ghost forms move known rects.

## Verdict 7 — the client paint after ADR-0097 (Chromium, idb substrate)

ADR-0097 gave the compositor a persistent backing store and a dirty
accumulator fed at the mutation ingresses (morph-scoped bounds for
upsert/draw/delete/reorder/focus — canvas-plane coordinates through the
parent chain — whole-canvas for reads-unknown uploads, the theme, and the
provisional pan; the overlay ghosts note old ∪ new bands, and the ring's
ghosting also notes the ring section's suppressed bounds). `paint_delta`
clears the dirty union's exact floor/ceil device cover and repaints every
intersecting subtree clipped to it; the client blits only the reported rects
(one `putImageData` each, into a persistent scratch `ImageData`, canvas
`width`/`height` reassigned only on a real dimension change). A native
equivalence test pins every message/gesture step to byte-identical-to-full
(`render::tests::incremental_paint_equals_full_paint` — it caught two real
defects en route: nested sections' dirty rects needed the parent chain's
translation, and the clear's inflated ring had to shrink to the exact
rasterizer cover).

`web/e2e/repaint.cjs`, steady state per drag:

| span (steady state per drag)          | before 0097 | after 0097 |
| ------------------------------------- | ----------- | ---------- |
| deliverBatch (move commit, wasm)      | ~195–200 ms | unchanged  |
| commit paint                          | ~39 ms      | **~28 ms** |
| ghost paints (per drag, 6 rAF frames) | ~240 ms     | **~75 ms** |
| idb.put (the echo)                    | ~1 ms       | unchanged  |
| drag wall                             | ~695 ms     | ~575 ms    |

- The commit paint's dirty union is the caption morph's old ∪ new bounds —
  the probe's morph is a 320×160 frame (~77% of the 480×280 canvas), so the
  commit paint lands at ~28 ms; the native bench measures the same shape
  (full 7.8 ms vs delta 3.4 ms, 2 rects). A smaller morph's commit paints
  proportionally less; the ghost frames (the dominant per-drag paint term)
  fell 3.2× because a ghost only repaints its old ∪ new band.
- The machine half is untouched — the remaining per-commit term is the
  ~200 ms wasm `deliverBatch` (verdict 4's proportional interpretation, the
  language workstream's domain).
- Native: `bench_move_render_font_gallery` now prints the compositor's
  paint halves (full vs delta) as the regression meter for this half.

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

## Verdict 5 — the idb echo after ADR-0096 (Chromium, idb substrate)

ADR-0096 replaced the whole-blob echo — one record per machine re-`put` per
append, O(log) per commit, O(n²) over a session — with **per-unit records**
(key `[machine, seq]`: the magic at −1, one encoded frame per record ≥ 0), a
chunk-list in-memory image (the per-append whole-log realloc and `slice()`
clone leave the machine's span), and a **microtask-coalesced flush**: the
queue drains in a readwrite transaction created before the turn ends, so a
quiescent batch's frame still issues its own transaction while boot's seed
burst coalesces into one. `web/e2e/repaint.cjs`, steady state per drag:

| span (steady-state per drag)     | before 0096 | after 0096 |
| -------------------------------- | ----------- | ---------- |
| deliverBatch (move commit, wasm) | ~200 ms     | ~195 ms    |
| idb.put (the echo)               | ~190–290 ms | **~1 ms**  |
| commit paint (full-screen)       | ~39 ms      | unchanged  |
| ghost paints (per rAF frame)     | 30–45 ms    | unchanged  |
| drag wall                        | ~720 ms     | ~700 ms    |

- The `idb.put` mark keeps its name for probe continuity; its `bytes` is the
  flushed payload and its `log` the in-memory length — the probe's log(KB)
  column reads the latter (~1.33 MB here) and stays meaningful as the session
  grows.
- The deliverBatch delta (~200 → ~195 ms) is the whole-log realloc/clone
  leaving the span — within run noise at 1.3 MB, but the O(n²) term is gone
  with it.
- The per-turn flush keeps decision 7's durability posture in kind: the
  transaction is created before the turn ends; a crash loses uncommitted tail
  frames whole, recovered by the parse's torn-tail truncation.
- Boot's echo — N frames × growing-blob puts under the old shape — collapsed
  to one coalesced transaction; the boot wall is unchanged within noise
  (wasm boot dominates).
- The v1 → v2 migration rides the upgrade transaction (`web/e2e/migration.cjs`
  exercises it end-to-end: a real boot's records reseeded as a v1 whole-blob
  record must migrate and replay byte-identically; a damaged blob fails the
  open loudly, preserving decision 7's torn-tail/loud split).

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
3. **Substrate incrementality** (the idb echo) — **landed as ADR-0096**
   (per-unit records, chunk-list image, microtask-coalesced flush): the echo
   fell ~190–290 → ~1 ms per commit (verdict 5); reload still replays the
   full log byte-identically (persistence + migration probes green).
4. **Client paint reuse** (~40 ms commit paint, ~245 ms across a drag's six
   ghost frames) — **landed as ADR-0097**: the compositor's backing store +
   dirty-rect rasterization, the client blitting per-rect (verdicts 6–7).
   The commit paint fell ~39 → ~28 ms (the probe morph's own bounds are
   77% of the canvas — proportionality, not overhead), the ghost frames
   ~240 → ~75 ms per drag, drag wall ~695 → ~575 ms. Goldens untouched;
   incremental output pinned byte-identical to full by test.
5. NOT worth pursuing (measured away): reconcile diff-walk fast paths,
   render-skip-on-no-presented-touch, whole-plane re-invocation memo — the
   diff walk is 0.3 ms; any change there optimizes noise. Also measured
   away by verdict 6: blit-path tuning (persistent ImageData, canvas-width
   skip) — the blit is 0–3 ms of a 39 ms span.
