# ADR-0313: Selection sets, the select command family, and the portable `ui.selection`

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

`ui.screen.selected` was cardinality-one: a screen could name one picked value, so a second shift-click had no state to land in and every command the inspector routed over "the selection" acted on one morph. The multi-select half of [#1014f622dab4](../backlog/1014f622dab4-morph-view-editing.md) was blocked on the state model, and the design tension — a selection is ephemeral draft state, yet manipulating it as a value wants an entity with identity — had two candidate shapes: a live screen-pointed `ui.selection` entity or card-many datoms on the screen plus a portable snapshot minted only by a gesture.

Triage settled the shape (card-many screen state, tear-off-only snapshot) and left this record the exact command surface, reader migrations, and the `ui.selection` schema.

## Decision

### 1. Selection is card-many screen state

`ui.screen.selected` drops `db.constraint.one()` and keeps `db.attr.type(value())`. Each selected value is one datom on the screen; absence is the empty set. The EAVT store is already a set, so duplicates do not exist (asserting an already-selected datom is a no-op), and a non-morph pick — a query row, say — shares the one vocabulary. Machinery that rings frames filters to morph refs (a value carrying `ui.morph.parent`); a non-morph member simply does not ring. The screen never points at a selection entity: no union type, no mint/dissolve at set-size boundaries, no reachability scan.

### 2. The command family replaces, toggles, sets, and clears whole sets

- `ui.screen.select(screen, picked)` is **replace-the-set**. Its batch binds via the shared pure helper `ui.screen.select.moves(batch, screen, picks)` (a list of values): every current selected value not wanted retracts, every wanted value not current asserts, retractions precede assertions, and a set equal to the current membership expands to `[]`. Picked-already-a-member is therefore never retracted-and-reasserted (the same-EAV pair would net to absence); all current members retract only when they are not in the wanted set. The single-pick command delegates to the same helper with `[picked]`.
- `ui.screen.select.set(screen, picks)` takes a list (`list.of(value())`) and replaces the whole set — the machinery's marquee commit and any multi-value writer use it.
- `ui.screen.select.toggle(screen, picked)` is the shift modifier's commit: a member retracts, a non-member asserts, one command, one transaction.
- `ui.screen.select.clear(screen)` retracts every selected datom; empty set expands to `[]`.
- `ui.screen.select` is also a namespace node (`db.namespace`) so the `.set` / `.toggle` / `.clear` members record under its dotted prefix; it remains the command entity (the punning convention).

No command emits a same-EAV retract/assert pair. An unchanged writer returns `[]`, and machinery call sites (`machinery_select`, the marquee commit) check set equality before executing so no stamp-only transaction pollutes history.

### 3. One-assuming readers become set iterations

- `ui.morph.close_batch` retracts every `ui.screen.selected` datom naming the closed morph (not one); closing one member leaves the rest selected. Closing a morph that presents a `ui.selection` snapshot also retracts the snapshot entity's `db.schema(ui.selection())` and `ui.selection.morph` membership datoms — selection liveness is command discipline, fenced from store retention ([ADR-0008](0008-branching-transaction-log.md), [#cc11059e7ad9](../backlog/cc11059e7ad9-retention-liveness.md) decides which transactions survive, not which entities are meaningful).
- `ui.morph.create` and `ui.picker.mount` replace the whole selection with the new morph through the shared moves helper.
- `ui.morph.close_batch`, the display assembly's ring/bar/scroll-thumb tone reads, and `ui.screen.select.moves` iterate sets.
- `demo.shape`'s self-select persists `ui.screen.select`, so a click on a shape replaces any multi-selection with that shape.
- The query view passes the screen's selected-value list to `db.query.row_sections`; a row draws the highlight when it is a member of the list (previously equality with one picked value).
- `ui.screen.origin`/pan history and every other single-assuming read are unchanged; selection is the only card-many attr here.

### 4. The portable `ui.selection` is minted by the tear-off gesture only

`ui.selection` is a punned standard schema/view/namespace entity. `ui.selection.morph` is its card-many membership attr (`db.attr.type(ui.morph())`, no `constraint.one`), holding the snapshot's member morph refs. A selection entity carries **no** `position`, `size`, or `parent` attr: members keep their own parents, so a selection is a value grouping, not a container with geometry.

- `ui.selection`'s punned view renders the snapshot as a `ui.style.card` full-bleed backdrop with one 14-logical-pixel body row per membership datom (EAVT order), each row the member morph's `ui.morph.value` in `string.render` canonical form (a damaged/missing value reads `"?"`). It captures nothing (read-only glass). A value that is not a selection entity (no `ui.selection.morph` datom) or a selection with no members degrades to the empty card — the standard-view degrade posture, never a render throw. It declares `ui.view.of(ui.selection())`.
- `ui.selection.spawn(morph, selection, members, parent, point, size)` is the tear-off writer: it asserts the standard five morph attrs on the fresh morph (value = the fresh selection ref), asserts `db.schema(selection, ui.selection())`, asserts one `ui.selection.morph(selection, member)` per member, and stamps one transaction. Two fresh ids are minted at the gesture by machinery (the tear machinery is the call site, the `ui.morph.spawn` rule).
- The producer is a `ui.section.drag` stamp: the inspector's value cell carries `ui.drag(member_list, ui.selection(), bounds_size)` when more than one value is selected (the ordinary value/view drag stays for one selection). The tear machinery recognizes the stamped view `ui.selection()` and routes the release through `ui.selection.spawn` instead of `ui.morph.spawn`, minting both ids at release. Promotion by gesture, never by render: the render supplies the member refs, the release mints the entity. The snapshot is a copy; later changes to the live screen selection do not touch it, and pickup is how members change planes.
- Liveness is command discipline, not GC: closing the presenting morph retracts the snapshot's membership and schema datoms via `ui.morph.close_batch`; closing a member morph does not mutate the snapshot (it is a snapshot, not a live set).

### 5. Derived geometry only: one bounds walk

`ui.selection.bounds(out, screen)` is the shared pure bounds walk over the screen's selected morph refs: it reads each selected value carrying `ui.morph.parent`, `ui.morph.position`, and `ui.morph.size`, and binds `out` to `[point(min_x, min_y), size(max_x - min_x, max_y - min_y)]` in the members' stored parent-relative coordinates (mixing board and screen members is intentional: translation is parent-agnostic, a uniform delta applies verbatim). Non-morph members and damaged morphs are skipped; no morph members fails (absence, the inspector's generic tier floors). The walk is the one geometry source for the value cell's tear-off ghost size and any inspector/handler read; no box is stored to go stale.

## Consequences

Easier: multi-selection is ordinary datoms — additive assertions and retractions, no set-size transitions, no liveness scan; the command family has one diff helper so every writer shares no-op suppression; the portable selection entity is a snapshot value whose schema stays tiny.

Harder: every reader that assumed "the one selection" must either iterate or explicitly take a first/representative member; the palette's select-half presentation becomes count-based at set sizes above one; `ui.screen.select` gains namespace children under a command ident (the punning convention). The snapshot entity has no automatic lifetime; a caller that closes a presenting morph outside `ui.morph.close_batch` would leak its membership datoms — the shared close walk is the discipline, and retention remains ADR-0008's policy (fenced note on [#cc11059e7ad9](../backlog/cc11059e7ad9-retention-liveness.md)).

Follow-up work: in-palette re-pointing fields remain [#1014f622dab4](../backlog/1014f622dab4-morph-view-editing.md)'s narrowed remainder; group-morph vocabulary and selection ordering are out of scope.
