# ADR-0097: The client paints dirty rects — the compositor keeps a backing store and rasterizes only what changed

- **Status**: Accepted
- **Date**: 2026-12-07

## Context

The repaint-perf workstream's verdict 6 (NOTES.md) split the browser's paint
spans after ADR-0094/0095/0096 landed: per drag commit, the full-screen paint
costs ~39 ms — **raster ~39 ms, `putImageData` ~0–1 ms** — and the six
per-rAF ghost frames cost ~240 ms — **raster ~237 ms, blit ~2–3 ms**. The
paint cost is ~97% wasm rasterization (`Compositor::paint` writing all
2136×1326 device pixels into a fresh framebuffer every call), not the blit
path: the canvas re-`width` assignment, the `ImageData` wrap, and
`putImageData` are all noise against it. The fix is rasterizing less, not
blitting smarter.

The rasterizer's work is grossly larger than what changes. Paints are
bounds-clipped: every fill's device pixels must pass `clip.contains`, and the
section walk intersects each section's bounds into the clip on the way down
(ADR-0010 decision 2) — a section whose bounds miss a region paints nothing
there, so its whole subtree is skippable. What changes is also known
precisely at the compositor's mutation ingresses: the reconciler's deltas are
morph-scoped messages (`UpsertSection` for a moved position, `Draw` for
replaced ops, `DeleteSection`, `ReorderChildren`), and the gesture feedback
forms move known rects (the drag outline's translated bounds, the ring's
overriding rect, the provisional pan's plane).

The fork:

- **Blit-path tuning** (persistent scratch `ImageData`, skip the canvas
  re-`width`): measured away by verdict 6 — the blit side is 0–3 ms of a
  39–40 ms span; nothing material lives there.
- **Client-side dirty tracking with per-section repaints in JS**: the client
  cannot re-rasterize sections — the rasterizer is the wasm compositor's,
  and the goldens pin exactly that renderer (a JS reimplementation forks
  paint semantics between native and browser).
- **Compositor backing store + dirty-rect rasterization**: the compositor
  accumulates dirty rects where state mutates, keeps the last paint's
  framebuffer, and repaints only the dirty union — clearing it, walking the
  tree in paint order skipping bounds-disjoint subtrees, clipping the painter
  to the union. The client blits only the reported rects.
- **Move rasterization to the browser's scene-graph** (`ctx` primitives per
  section): retires the shared rasterizer — the same golden-fork rejection,
  at far larger cost.

## Decision

The compositor owns the incremental paint. `Compositor` gains a dirty
accumulator and a persistent backing framebuffer, and exposes
`paint_delta(canvas, scale)`: it clears the dirty union in the backing store,
repaints every section whose bounds intersect the union (same paint order,
same walk, painter clip = section-chain clip ∩ dirty union — overlays, the
ring ghost and drag outline, still paint after the scene), and reports the
dirty rects in device pixels. `Compositor::paint` keeps its exact full-repaint
semantics — goldens, tests, and the native demo renderer are untouched — and
does not consume the accumulator; the browser client moves to `paint_delta`
exclusively.

Dirty sources, at the mutation ingresses:

- `UpsertSection` — old ∪ new bounds (subtree paints live inside the
  section's bounds: children are clipped to every ancestor bound).
- `Draw` — the section's bounds (ops paint under the section's clip).
- `DeleteSection` — the removed subtree root's bounds, read before removal.
- `ReorderChildren` — the parent's bounds (paint order changed underneath).
- `SetFocus` — old ∪ new focus bounds (the caret is the visible change).
- `UploadStyle`/`UploadPattern`/`UploadBitmap`/`UploadFace`/`SetTheme` —
  whole canvas (readership is unknown without the dependency tracking
  ADR-0040 declined; conservative now, refinable later).
- Gesture forms — outline: old ∪ new translated bounds; ring ghost: old ∪
  new overriding rect; provisional pan: whole canvas (everything under the
  plane moves).
- First paint, canvas dimension change, catch-up `apply_log` — whole canvas.

The raster restrict is the union's bounding box; the reported rects are the
individual list (coalescing into the bounding box past a small cap) — gaps
between reported rects were repainted but not dirty, so their content is
unchanged and skipping the blit there is exact. Reported device rects are
inflated one pixel on every side (clamped): over-cover blits pixels whose
backing and canvas content already agree; under-cover would drift.

The web seam is `ment_compositor_paint_delta`, staging one buffer: a header
(rect count, framebuffer dims), the device rects, then rect-major row-packed
RGBA bytes read off the backing store. The client keeps one scratch
`ImageData` (reallocation only on dimension change), copies each rect's rows
into it, and issues one `putImageData` per rect using the dirty-rectangle
form — and assigns `canvas.width`/`height` only when dimensions actually
change (the assignment clears the canvas backing store). A paint with zero
dirty rects does no raster work and no blit at all.

Correctness is a test, not an argument: a native equivalence walk applies
message and gesture sequences and, after every step, requires the backing
store to equal a fresh full `paint` byte for byte.

## Consequences

- Paint cost becomes proportional to changed area. The move-commit paint
  rasterizes one morph's old ∪ new bounds instead of the screen (verdict 7
  records the measured collapse); the six ghost frames rasterize an outline
  band; pan feedback stays whole-canvas because everything moves.
- The blit path's constants stop mattering (0–3 ms), but the per-rect
  `putImageData` shape removes the residual: no full-screen copy, no
  per-paint canvas reallocation.
- Warnings on partial repaints may be fewer than on full ones — a skipped
  subtree is never re-checked. Warnings are diagnostics of the last walk,
  not paint semantics; accepted drift, recorded here.
- The conservative whole-canvas uploads (styles, theme, resources) keep
  bulk-content edits at full-paint cost. Shrinking them needs read tracking
  per section — the same ADR-0040 amendment a cross-emission resolve memo
  would need; out of scope until measured as a problem.
- The goldens stay byte-identical by construction (they never call
  `paint_delta`), and the equivalence test pins incremental output to full
  output for every message and gesture shape, so a browser/native paint fork
  cannot open silently.

## Amendment (2026-12-21, ordered paint): the child-slot draw op stays inside the pinned dirty ingresses

[ADR-0310](0310-ordered-paint-list.md) adds `DrawOp::Child { index }` to the ordered paint list without adding a new message ingress: a primitive crossing a child section is a replacement `Draw` (dirtying the containing section's bounds as before), child-section set changes remain `UpsertSection` plus, in ordered form, a `Draw`, and a pure section permutation remains `ReorderChildren` (dirtying the parent). The compositor's paint and paint-delta walks share the same one ordered `paint_section` walk, so the backing-store equivalence test holds over interleaved trees as over legacy ones. This ADR's accepted prose is unchanged.
