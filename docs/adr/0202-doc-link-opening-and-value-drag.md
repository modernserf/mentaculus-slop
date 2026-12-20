# ADR-0202: Doc link clicks open a screen-level morph; drags tear off under `value()`

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

ADR-0200 and ADR-0201 gave `db.doc.view` live entity link overlays: a browse click re-pointed the morph's `ui.morph.value` in place through `ui.morph.set_value`, and a select drag tore the target entity off under `db.doc.view()`. Two follow-up choices reverse those interaction decisions:

- A browse click should **open a new morph on the screen level**, preserving the source morph, at the source's size and the palette copy's placement convention (converted position + (12, 12)).
- A dragged link item should be **rendered by `value()`**, the universal default view, rather than the doc browser.
- `ui.morph.set_value` was minted solely for the superseded in-place click and has no remaining consumer.

The click also needs the presenting-screen walk from any source plane (including an embedded sub-board). ADR-0133's outward walk is demo-level, while `db.doc.view` is standard glossary vocabulary loaded and tested standalone; ADR-0133 named the first non-palette consumer as its promotion trigger.

## Decision

1. **Browse click opens a fresh screen-level morph.** `db.doc.view`'s handler keeps its link recomputation and tag resolution, then resolves the presenting screen and chain offset through **`ui.morph.presenting`**, computes `position = source position + offset + (12.0, 12.0)`, reads the source's `ui.morph.size`, mints a fresh id at the gesture (`uuid.now`), and executes **`ui.morph.create(new, target, db.doc.view(), screen, position, [[ui.morph.size(), size(w, h)]])`**. The standard create writer mounts the morph on the screen, carries the source's size, and selects the new morph (retracting a standing mode in the same transaction). Source morph value, view, parent, position, size, and displayed document stay untouched. One stamped transaction, so undo removes the new morph and restores the previous selection; a same-target click opens another morph (no same-target suppression). An unpresented source declines silently; stale/bad tags and non-entity targets stay no-ops; a target entity with no `db.doc` still opens (the new morph renders the empty card). This is cascade placement only, not copy semantics: no source attrs are cloned.

2. **Drags tear off under `value()`.** The drag-only overlay's stamp changes from `ui.drag(target, db.doc.view())` to `ui.drag(target, value())`. The existing tear-off machinery is unchanged: the ghost spans the link fragment, release resolution and drop clauses still read the target value, and the spawn lands on the resolved board at the fragment size with `value()` as its view. The accepted consequences: a label-only target entity renders as `name()` or `<box:uuid>` under `value()` (no `db.label_of` lookup), and source-sized/screen-layer tear-off refinements remain deferred in backlog item #e7bcceeafbdd (closed by ADR-0277/0278).

3. **`ui.morph.set_value` is retired.** The glossary entity, its tests, and its documentation references are removed; no standard command replaces it. The in-place re-point command has no remaining consumer.

4. **The outward walk is promoted to standard vocabulary.** `demo.morph.presenting(screen, offset, entity, seen)` becomes **`ui.morph.presenting(screen, offset, entity, seen)`** in the glossary (ADR-0133's promotion trigger met by the doc-browser click). `demo.morph.copy` and `demo.morph.pickup` call the standard clause; the walk's semantics, branch order, cycle guard, and first-found multi-embed resolution are unchanged.

5. **Amendments.** ADR-0201 decisions 3 and 4 are superseded by this record; ADR-0200's click paragraph is amended; ADR-0133 records the promotion; ADR-0141's amendment names the `value()` drag view. The layout seam (`ui.doc.links`), two sibling overlays, capture posture, tag payload, and passive-view guarantees from ADR-0201 stand unchanged.

## Consequences

**Easier**: clicks never destroy the browsed source; opened documents persist across board navigation at the always-presented screen layer; drags yield a plain value morph usable as a value token without tying the drag to the doc browser; one standard outward walk serves palette and doc gestures alike.

**Harder**: repeated clicks from the same source accumulate morphs at the same offset (exactly overlapping duplicates); each click is a create transaction (undo removes the new morph rather than restoring a previous document); the standard `db.doc.view` handler now mints an id and depends on the promoted outward walk; the retired `ui.morph.set_value` leaves no generic value-repoint vocabulary.

**Follow-up work**: backlog item #e7bcceeafbdd (closed by ADR-0277/0278) still carries source-sized ghost/spawn and screen-layer tear-off placement for drags; [#0fa024f55ef2](../backlog/0fa024f55ef2-doc-link-affordances.md) still carries external/non-entity targets and hover/cursor/accept cues.

## Amendment (2026-12-20, ADR-0277 and ADR-0278)

Decision 2's drag view is superseded by the consumer adoption in [ADR-0278](0278-the-tear-off-sizing-policy.md): the drag-only overlay now stamps `ui.drag(target, db.doc.view())` and `db.doc.view` declares `ui.view.tear.size(size(240.0, 120.0))`, so a line-height link fragment tears off as a reading-sized doc card. [ADR-0277](0277-the-tear-off-landing-policy.md) changes the no-frame landing to a screen-parented spawn at the ghost's released top-left, so the torn card lands on the screen layer by default; the click path (decision 1) and the retired `ui.morph.set_value` (decision 3) stand unchanged.
