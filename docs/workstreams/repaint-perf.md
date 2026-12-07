# Workstream: repaint-perf

Charter (seeded from triage in the primary workspace): investigate and improve the post-drag repaint latency — dragging a morph (the reported case: the character editor morph on the font gallery board) takes seconds to settle in the browser, where the architecture budget was "one quiescent render per gesture commit, imperceptible". The workstream owns the measurement infrastructure, the root-cause verdicts, and the ADRs for whatever scoping/caching decisions land.

## Problem

A move drag commits once on release: the compositor's `pointerUp` emits `ui.event.moved`, the handler moves the morph, and `Driver::render` re-invokes **every view on the presented board** and reconciles the whole tree (ADR-0040's whole-plane stance, no dependency tracking) to produce the deltas. On the font gallery that render is expensive, and the browser pays it again per delta batch for the full-screen repaint.

## Triage evidence (measured, native release profile)

The probe is landed as `bench_move_render_font_gallery` (`src/runtime.rs`): boot the disk machine, present `demo.board.gallery.font`, render, paint, then move one morph and render again.

- Initial whole-plane render: **~240 ms** (463 messages).
- Move-commit render (drag release): **~240 ms — for ONE delta message**. The cost is per-batch fixed, independent of delta size.
- Compositor paint of the full screen at 3×: **~10 ms**. The client's paint is not the bottleneck natively.
- Phase breakdown (instrumented run at triage, since removed): ids/assembly/envelope ≈ 5 ms; board view invocations ≈ 66 ms; **`reconciler.reconcile` ≈ 145 ms** — the single largest cost, paid on every commit.
- Per-morph view invocation on the gallery: `demo.morph.gallery.font.table` (`ui.font.instance()` character table, ~112 glyph swatches) ≈ **52 ms**; `demo.morph.gallery.font.editor` (character editor) ≈ 9 ms; headline specimen ≈ 2.5 ms; caption ≈ 1 ms; body specimen ≈ 3 ms.

The browser runs the same code as wasm32 (release, opt-level 3, no SIMD target features) — expect a 2–4× multiplier on the ~240 ms native, and the reported "several seconds" says something beyond one render is involved. Suspects, ranked:

1. **Whole-plane re-invocation + whole-tree reconcile per quiescent batch** (ADR-0040 stance). Every drag commit pays ~145 ms reconcile + ~66 ms view invocations natively regardless of what changed.
2. **The `ui.font.instance` character table view** (~52 ms native): per-codepoint swatch construction/layout; glyph bitmaps rasterize uncached (only the face data has `faces::FaceCache`).
3. **The browser substrate's IndexedDB binding**: `openIdb`'s `append` copies the ENTIRE log and re-`put`s the whole blob on every machine append (worker.js) — O(log length) per commit, O(n²) over a session. Chromium SharedWorkers withhold OPFS sync access handles, so the idb path is the default there; WebKit rides the cheap OPFS path.
4. **Client paint without dirty rects**: every delta batch (and every drag-ghost animation frame) re-rasterizes the full screen into a fresh `ImageData` and `putImageData`s it, and `paint()` also re-sets `canvas.width/height` (backing-store reallocation) on every call.
5. Unknown: whether the move commit's deliver loop iterates to quiescence more than once per gesture.

## Plan

Measure before fixing; each verdict recorded in the workstream's notes, each decision as an ADR (range 0094–0098 reserved).

1. **Browser reproduction with marks** — wrap `deliverBatch`, `applyBatch`, `comp.paint`, and the substrate `append` in `performance.mark/measure` (temporary instrumentation, web/client.js + worker.js); drag the editor morph on the font gallery; capture the timeline on Chromium (idb path) and WebKit (OPFS path). Verdict: how the ~240 ms native splits in wasm, and whether the idb full-log re-put dominates.
2. **Log-size scaling probe** — a native test timing a move-commit render against log length (replay the demo N times or append no-op frames): does reconcile or the substrate grow with the log? Explains "seconds" late in a session if so.
3. **Reconcile deep-dive** — profile the 145 ms: the shadow walk vs resource resolution (style/font/theme uploads) vs the delta decision. `cargo flamegraph` on the bench probe, or phase timers behind an env flag if the flamegraph is ambiguous.
4. **Character-table deep-dive** — where the 52 ms go in the `ui.font.instance` view: glyph metrics reads, text layout, box construction, raster.
5. **Fix ADRs + implementation**, chosen by the evidence. Candidate directions (to be ADR'd, not pre-decided):
   - **Dirty-scoped re-invocation**: per-morph memo keyed on the transaction(s) whose datoms the view's inputs read — conservative invalidation first (any commit re-invokes readers of touched entities), full read-tracking later if the conservative form isn't enough. An ADR-0040 amendment if it lands.
   - **Reconcile fast path**: reuse shadow subtrees for morphs whose invocation result is unchanged (the reconciler already diffs; make the walk skippable per subtree), and/or skip the render entirely when a batch touched no presented attr.
   - **Glyph/face raster cache** keyed on face + codepoint + zoom (machine or client side; the compositor's paint is cheap natively, so likely machine-side view cost first).
   - **Substrate incrementality**: per-frame keys in the idb binding instead of one blob re-put, or coalesced puts (ADR-0051 decision 7's documented weakening may need amending).
   - **Client dirty-rect painting + ImageData/backing-store reuse** in `paint()`.
6. **Regression meter** — `bench_move_render_font_gallery` stays as the perf canary; the workstream extends it (log-length scaling, more boards) as probes land. Goldens byte-identical unless an ADR deliberately changes paint semantics.

## Gates

`cargo test` green throughout (the bench probe included); `cargo +nightly fmt`; `npx prettier --check "**/*.md"`; screenshot goldens byte-identical unless an ADR records a paint-semantics change (then `render-demo --bless` with the ADR cited); the browser harness (`web/e2e`) green after any client.js/worker.js instrumentation or change.
