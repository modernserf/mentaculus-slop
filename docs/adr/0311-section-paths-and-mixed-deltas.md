# ADR-0311: Section-only paths and mixed-child deltas

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[ADR-0067](0067-routing-publication.md) publishes `ui.route.hit` and its sibling clauses over the assembled element tree, with paths described as the child-index list from the root — the reconciler's tree-position story. In practice the two sides disagreed about _which_ children those indices count: the compositor's `Section.children`, the reconciler's `sec_i`, the assembly's owner tables ([ADR-0057](0057-screen-chrome-drop-shadow.md), [ADR-0260](0260-outset-chrome-shadows.md)), and `Reconciler::shadow_paths` index **sections among sections**, while the published clauses walked the raw mixed `ui.section` children list and counted primitives too. The primitives-precede-sections authoring constraint hid most of the divergence by keeping primitives in a prefix (existing route tests still compared winners by paint order, not path equality, and fixture views with leading primitives had offset clause paths). Once primitives can sit between sections, a primitive insertion would shift every later raw index and break both routing publication and driver path tables.

Interleaving also changes what the delta half can say cheaply. The prior reconciler matched child sections pairwise by section index or by a pure permutation of section self-props (`ReorderChildren`), and emitted primitives in one per-section op list. With mixed children, a section child's position relative to primitives is part of paint order; a section permutation and a primitive crossing are different mutations and should not force each other's messages.

The fork: standardize section-only paths (matching the compositor, reconciler, and driver tables) or all-child raw indices (requiring new primitive slots in every owner table and path consumer), and decide how mixed-child deltas name a primitive crossing versus a pure permutation.

## Decision

### 1. Routing and owner paths index sections only

A path is a list of child-section indices: at each level, index among that section's `ui.section` children, skipping primitives entirely. This matches `Section.children` and the reconciler's `sec_i`, so:

- section ids, `shadow_paths`, the driver's frame/owner tables ([ADR-0057](0057-screen-chrome-drop-shadow.md), [ADR-0260](0260-outset-chrome-shadows.md)), scroll metadata, tear-stamp paths, and embed paths remain section-only and unchanged;
- inserting or removing a primitive never shifts a section's path;
- well-ordered trees without primitives keep their existing paths, and trees with a primitive prefix or interleaving now have the one canonical section-only path on both sides.

Every published clause that descends by index is aligned to filter children to `ui.section` before indexing: `ui.route.at`, `ui.route.hit.walk`/`ui.route.hit.children` (the walk enumerates child sections only, preserving their list order and original paint positions), `ui.route.origin`/`ui.route.origin.at`, `ui.route.bar_for_frame`/`ui.route.ring_for_frame`/`ui.route.press.gate` ordering lookups, and all clauses built on them (`press`, `release`, `key`, `local`, `frame`, etc.). The route-publication differential walk builds section-only paths, and the published clauses carry `.mnt` tests covering a tree with primitives before and between sections. The compositor's routing order is already section-list order; primitives remain invisible to routing and focus ([ADR-0052](0052-capture-set-event-vocabulary.md)).

### 2. Mixed-child delta rules

`Section.children` remains the section-only list. The reconciler's shadow continues to hold `ShadowNode`s in exact tree order and resolves them into the legacy or ordered `Draw` form of ADR-0310:

- **Primitive crossing a section** — when a section's ordered pattern changes (a primitive moves across a child section, or a primitive is added/removed/reordered relative to sections), the parent emits one replacement `Draw`. In ordered form the `Draw` contains `Child { index }` slots at the exact paint positions; in legacy form it reverts to primitives only. The child section's id, subtree, and `Section.children` list are untouched, so the child emits no structural delta of its own.
- **Pure permutation** — a sequence change of child sections whose self-prop signatures (`position`, `size`, `capture`, `caret`) form the same multiset remains a pure permutation and emits `ReorderChildren`. Because ordered-form `Child` slots name indices into `Section.children`, the same `Draw` pattern remains valid under a pure permutation: no `Draw` is emitted for a section-only reorder, even in an interleaved section. A primitive sequence or interleaving change is not a pure permutation; it is a `Draw` change.
- **Add/remove child section** — in legacy form, `UpsertSection` (children list) alone, as today. In ordered form, `UpsertSection` plus a `Draw` if the `Child` slot pattern changed (it always does when a slot is added/removed); if the section was and remains all-primitives-first with no `Child` slots, no `Draw` is added.
- **Other own-prop edits** — unchanged: `UpsertSection`, with any op-pattern change as a `Draw`. Deleted subtrees still emit `DeleteSection` for the dropped child id.

First-emission ids remain identical to the static emitter's discipline (root first, sections pre-assigned pre-order at parent entry, resources at reference time); `DrawOp::Child { index }` carries no protocol id so it does not consume the counter, and primitive ops remain anonymous.

### 3. Differential corpus and work budget

[ADR-0067](0067-routing-publication.md)'s differential corpus gains interleaved cases: a synthetic interleaved rule facet (primitives before, between, and after capturing sections, plus a crossing-order overlap) and a fixture view/morph in `src/test_fixtures.mnt` under `fixture.*` (not demo content, [ADR-0309](0309-the-route-corpus-fixture-roster.md)) swept by both the point×kind and gesture corpora. The section-only path walk, the clause-vs-compositor agreement, and the wave-2 gesture arms are all re-proven on those cases. ADR-0194's deterministic work-counter assertions remain on the ordinary test run with the same budget envelope; no wall-clock assertion is added.

### 4. Amendments

Append-only amendment pointers are added to [ADR-0054](0054-view-runtime-morph-presentation.md) (section-only paths as the reconciler/assembly tree-position contract, ordered-form `Draw` as the mixed-child delta shape) and [ADR-0067](0067-routing-publication.md) (section-only path contract and the interleaved differential corpus additions).

## Consequences

**Easier:** one path contract serves compositor, reconciler, driver tables, and published routing clauses; primitive insertion stops perturbing section identity or routing; pure section permutations stay one cheap `ReorderChildren` even inside interleaved sections; the delta shapes stay minimal and testable.

**Harder:** every published route clause that indexes children must filter primitives to `ui.section`, a small ongoing discipline with the differential corpus as the backstop; `ui.route.hit.children`'s argument is the section-children list, documented as such.

**Follow-up work:** none created. The consumer migrations remain the named downstream items ([#9ea9e3f075cb](../backlog/9ea9e3f075cb-slideshow-polish.md), [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md)).
