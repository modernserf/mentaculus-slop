# ADR-0094: Within-emission resource memo in the view runtime's resolve

- **Status**: Accepted
- **Date**: 2026-12-07

## Context

The repaint-perf workstream's phase probes (NOTES.md verdict 1) split the
~250 ms native move-commit render into ~66 ms of view invocations and ~180 ms
of `resolve_tree` — the reconciler's decode half, which re-resolves the
element tree into shadow shapes and every referenced resource on **every
emission**, including the no-op-strength per-drag commit that produces one
delta message. The diff walk that actually decides deltas costs 0.3 ms; the
resolve phase is 99.8% of the reconcile cost.

The anatomy (the `perf::resolves` counters): every `ui.text`/`ui.line`/
`ui.rect` op resolves its style entity fresh; a text style's resolution
re-resolves the face shadow behind it, and the face shadow re-resolves every
glyph's bitmap. One emission of the font gallery — five morphs, ~95-glyph
faces — performs 189 style resolves, 131 face-shadow builds, and **12,393
glyph-bitmap decodes** where ~190 distinct resources exist: ~66× duplicated
work, dominated by EAVT attribute reads and value-index scans per decode.

Resolution is a pure function of the machine: `resolve_tree` reads `&Machine`
(immutably — no view execution happens inside the walk), so resolving the
same entity twice in one emission cannot produce different values. The
existing cross-emission posture already treats resources this way: the walk's
resource refresh compares each entity's resolved content against the last
upload and re-uploads only on change — the comparison itself is what forces
the per-emission re-decode today.

The fork:

- **Whole-emission skip** — if no presented datom changed, skip resolve
  entirely and reuse the previous shadow. Cheapest, but wrong at the seams:
  the shadow must still refresh resources whose entities changed (a style
  edit from another window lands in the same batch), and "presented" needs
  the read tracking the architecture deliberately lacks (ADR-0040's
  whole-plane stance). Conservative approximations re-introduce the same
  decode work whenever any datom lands.
- **Within-emission memo** — resolve each distinct entity once per
  `Reconciler::reconcile` call, sharing the resolved shadow across every op
  that references it. Semantically invisible by purity; bounded by the
  emission's lifetime; no invalidation problem (the memo dies with the
  walk).
- **Cross-emission memo with invalidation** — keep resolved resources
  across emissions, invalidate per commit by touched entities. Requires
  exactly the read/dependency tracking ADR-0040 declined to build, for a
  further win the within-emission memo already banks (the distinct-entity
  set is small).

## Decision

The resolve half gains a per-emission memo: a `Resolver` context — the
machine reference plus `entity → ShadowRes` and `entity → FaceShadow` maps —
threaded through `resolve_tree`'s walk. Style, pattern, bitmap, theme, and
face-shadow resolution consult the memo first; a miss resolves and inserts.
The memo's lifetime is one `reconcile` call: resolution stays a pure
function of the machine, resource refresh and upload semantics are untouched
(the walk still compares every referenced entity's content against the last
upload — it now compares shared clones instead of independent decodes), and
cross-emission behavior is unchanged.

This is a performance decision with no protocol, wire, or paint-semantics
content: goldens must stay byte-identical, delta logs must stay identical.

## Consequences

- The font gallery's per-emission decode work drops from ~12.4k bitmap
  resolves to ~190 (each distinct entity once): the ~180 ms resolve phase
  falls to low single-digit ms native, and the whole move-commit render to
  roughly the view-invocation cost. The same code is the wasm machine half,
  so the browser's ~580 ms commit deliverBatch falls proportionally
  (measured in NOTES.md after landing).
- Clone sharing costs remain: memo hits return clones of the resolved
  shadow (small — glyph bitmaps are tens of bytes), replacing repeated
  index reads and decodes; measured net win, no `Arc` plumbing.
- The conservative stance survives: every referenced entity is still
  resolved fresh each emission, so cross-window edits, face edits, and
  style edits land with exactly the pre-memo behavior and granularity
  (ADR-0078 decision 3's per-entity re-upload rule untouched).
- If the remaining per-emission cost ever matters again (a board whose
  distinct-resource set is itself large), the next step is the
  cross-emission memo — an ADR-0040 amendment with real read tracking, not
  a silent cache.
- The `perf::resolves` counters stay: the memo's effect is visible in the
  phase line (bitmap resolves per emission should sit near the
  distinct-entity count).
