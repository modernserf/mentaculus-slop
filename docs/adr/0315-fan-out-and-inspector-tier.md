# ADR-0315: Selection fan-out commands and the inspector's selection tier

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

Once selection is card-many ([ADR-0313](0313-selection-sets-and-commands.md)), the inspector's commands — move, pick/put, copy, close, edit, view, `+` — can no longer assume one morph, and the morph tier must present a set honestly. Triage pinned the lean: every selection-level command commits per-member batches in **one transaction** under one stamp (one undo unit), branching per member's parent where direction matters; the inspector shows `(n) selected` in the value cell and `(n) views` when views diverge, pickers collapse/fan out deliberately, and `+` cascades per member. This record settles which heads are standard `ui.selection.*` vocabulary, which stay demo orchestration, and the tier mechanics.

## Decision

### 1. Standard `ui.selection.*` fan-out heads (stdlib)

Three pure-batch command heads live in the standard library and are one-transaction fan-outs over the screen's selected morph refs (non-morph selected values are skipped by close/move/view-set where a morph attr is required):

- **`ui.selection.move(screen, anchor, point(new_x, new_y))`** — the move commit's co-member expansion. Read the anchor's current `ui.morph.position`; delta = new − old. If `anchor` is currently selected and there is at least one other selected morph ref, apply the same delta to every selected morph ref's stored `ui.morph.position` (parent-agnostic: board and screen members share the delta verbatim, as triage settled), suppressing unchanged positions per member; otherwise behave exactly as `ui.morph.place(anchor, point(new_x, new_y))`. Retractions precede assertions; an empty diff is `[]`. The stamp records intent — `ui.selection.move` when the selection moved, `ui.morph.place` when only the anchor moved — following the `ui.screen.move` three-heads-one-move spirit. The machinery move commit routes through this head when the dragged morph is in a multi-member selection.
- **`ui.selection.close(screen)`** — folds `ui.morph.close_batch` over every selected morph ref, deduplicating the close entries (each close also retracts the member's selection datom; closing all selected leaves the empty set). Non-morph selected values cannot be closed and remain selected.
- **`ui.selection.view.set(screen, view)`** — the view-set fan-out. For every selected morph ref require `ui.view.fits(view, value)` (a non-fitting member vetoes the whole command — the pure-batch failure veto, no partial write); retract/assert `ui.morph.view` per member where it changes; empty diff `[]`.

### 2. Demo-level selection orchestration

The demo keeps ownership of commands whose body is demo vocabulary (pickup's embed target, copy's screen mount, edit's cascade, view picker mounting) and adds selection-level siblings that compose pure expansions into one batch:

- **`demo.selection.pickup(screen, direction)`** (`direction` is the painted tag `"pick"` or `"put"`): per selected morph ref branch on its parent. `"pick"` applies `demo.morph.pickup`'s expansion only to board-parented morphs (screen-parented members are unchanged); `"put"` applies it only to screen-parented morphs (board-parented members unchanged). Mixed sets therefore do the directional half of the action and leave the other half alone — triage's mixed-pick law. Unpresented members are skipped (their expansion fails), absence never a throw.
- **`demo.selection.copy(screen, new_ids)`** — `new_ids` is a fresh id list minted at the gesture by the dispatch (`ui.picker.mints`), one per selected morph ref in selection order. Each copy follows `demo.morph.copy`'s contract (copy all attrs except parent/position, mount on presenting screen, converted root + 12,12) but the per-member selection writes are suppressed; one trailing selection set-replace selects the new copies.
- **`demo.selection.edit(screen, editors)`** — `editors` is a fresh id list minted at the gesture, one per selected value (selection values in EAVT order). Each editor gets `ui.morph.value` = that selected value, view `db.entity()`, parent the screen, and a cascade position following `demo.morph.edit`'s count (existing `db.entity`/`value.editor` screen morphs + index), size `320 × (36 + 18 × datom_count)`. The new editor list replaces the selection (multi editors selected; one selection behaves exactly as the old single edit).
- **`demo.selection.view.as(screen, picker)`** and **`demo.selection.view.add(screen, picker)`** — mount a `ui.picker` over `demo.selection.view.query(screen)` (views in the registry whose `ui.view.of` shape fits **every** selected morph value), with label `demo.view.label`, mark `demo.selection.view.mark(screen)` (the shared current view when every selected morph carries it; none otherwise), and select config `demo.selection.view.apply` / `demo.selection.view.add`. Pick replaces the selected morphs' views through `ui.selection.view.set` in one transaction, closes the picker, and returns the selection to those morphs; add mints one fresh presentation per selected value (the picker's `ui.picker.mints` supplies one id per remaining shape slot when a single list slot is not mintable — the demo handler mints the ids at row click through a wrapper command — and the same wrapped picker run stamps one transaction). `+` mounts the same picker with the add config.
- The view cell picker's pick for a single selection keeps `demo.view.as.apply`; for a multi selection the cell opens the selection view picker. `demo.morph.pick` (value picker) uses `ui.screen.select`'s replace, so picking one collapses the set — the click-through rule.

### 3. The inspector tier

- **Value cell**: with exactly one selected value it renders that value's `string.render` form (unchanged, so single-selection goldens and tests stay identical). With `n > 1` selected values it renders `string.render` of `n` plus `" selected"` (e.g. `2 selected`). With none it keeps the empty state `?` captureless-disabled. A damaged single selection keeps the `?` enabled stale posture; a multi selection stays enabled.
- **View cell**: with one morph whose view resolves, the view's `db.ident` (unchanged); with `n > 1` selected morphs whose views are not all identical, `string.render` of `n` plus `" views"`; all identical renders that ident. Damaged/missing stays `?`. Enabled exactly when a selection exists.
- **Drag payloads**: the value cell drags the single selection's value under its view as before; with `n > 1` it drags `ui.drag(members_list, ui.selection(), size)` where `members_list` is the selected morph refs and the size is `ui.selection.bounds`'s width/height (falling back to the cell's `(w, h)` if bounds fail) — the tear-off producer of ADR-0313's portable snapshot. The view cell drags the shared view ref under `value()` only when one view stands; divergent multi views carry no drag stamp (disabled-by-absence, the existing convention). Screen/history cells unchanged.
- **Actions**: pick/put label reads the set: `"put"` when every selected morph is screen-parented (or no board member exists), `"pick"` otherwise (a mixed set paints pick; each direction acts on its half per §2). Edit, copy, close, view, `+` are enabled whenever a selection exists, mode-free. The extension slot mounts only when exactly one morph is selected and its view declares `ui.view.inspector`; a multi selection's generic tier stands (no stacked editors in v1).
- **Geometry**: the shared `ui.selection.bounds` walk is the only derived-bounds source; the fixed tier does not reinstate the retired prose geometry line — the bounds ride the tear-off stamp size and the tests/tools that read them, matching ADR-0148's retired-line decision.
- **Placement**: the fixed tier keeps ADR-0290's eight-row order; the mode stack grew from one toggle row to three at the top (ADR-0314), shifting all rows and the fixed pane height to 234. The value/edit, actions, and view/+ rows stay as ADR-0290 placed them, shifted down 44.

## Consequences

Easier: move/close/view-set share standard heads with one stamp per gesture; the demo composes pickup/copy/edit/view-picker over pure expansions; single-selection rendering is unchanged byte-for-byte where the tier is concerned; the selection snapshot is a pure tear-off producer with no live link.

Harder: selection-level commands must deduplicate close entries and skip unpresented/non-morph members; the edit/copy/add gestures mint variable-length id lists at the handler before committing; multi-view add needs a handler-minted wrapper because a list shape slot is one mint; the extension/tier stays deliberately one-selection for view-specific editor cards.

Follow-up work: group-morph vocabulary, a union drag handle, group resize, selection ordering/z-order, and query multi-row affordance remain out of scope (the first three minted as/under existing backlog items in the closeout slice).
