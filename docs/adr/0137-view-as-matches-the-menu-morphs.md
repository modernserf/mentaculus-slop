# ADR-0137: View as matches the menu morphs — the pick spawns and closes

- **Status**: Accepted
- **Date**: 2026-12-11

## Context

The phase-1 review verdict ([ADR-0136](0136-the-create-menu-mounts-as-a-morph.md)) rebuilt the new flow's menu as a regular morph and recorded the follow-up: "view as" should match — its row click currently **transforms the picker in place** ([ADR-0086](0086-view-registry-view-as.md): the picker morph becomes the target's value under the chosen view, selection staying through the transform so view as iterates). The user's semantics for both menus: picking creates a new morph for the picked item and closes the menu.

## Decision

**The view-as row click is one fits-guarded stamped transaction — `demo.view.as.spawn(picker, chosen, fresh)` — that asserts a fresh presentation morph and retracts the picker: the menu closes, the product takes its place.**

- **The spawn carries value + view + frame**: the fresh morph holds the target's value under the chosen view (the transform's content rule, unchanged — the new view's params start absent and derive at render) at the **picker's own frame** (position, size, chrome parenting — the transform kept the picker's geometry too; standard views lay out to frame width, and the ring resizes after). The picker's five morph attrs retract — the menu closes — and selection moves to the fresh morph (or lands on it if nothing stood).
- **One transaction, the invariant story unchanged**: `ui.view.fits(chosen, v)` guards the batch (failure the silent decline — the invariant checkable at edit time), so a declined pick leaves the menu standing untouched; there is no close-then-fail ordering to regret. Where the new flow's pick is two transactions (the stamped morph close, then the generic constructor command — the constructors cannot know menus exist), the spawn is view-as's own purpose-built command and encapsulates the whole pick: no extra transaction, no geometry-after-close problem, and undo of the pick restores the menu exactly.
- **The ids**: `fresh` is minted at the gesture (`uuid.now` in the picker's handler walk — the mint-at-the-gesture rule; the batch clause stays pure). The target is never re-pointed, as before.
- **Iteration changes, accepted**: the transform walked one shell through the registry ("view as iterates"); spawn-and-close means each pick leaves a real presentation morph standing. Trying another view re-runs view as on the selection — the spawned presentation carries the same value — and leaves the previous presentation standing beside the new one. Each stop is stamped and undoable; cleanup is the ordinary morph close. This is the standard windows reading, and the one semantic difference from ADR-0086 this record amends.
- **`demo.view.as.apply` retires**, replaced by `demo.view.as.spawn`; the picker's mount (`demo.morph.view.as`, the mode handoff, the cascade, the fitting-row enumeration, the labeling) is untouched.

## Consequences

**Easier**: both menus read identically — open a menu morph, pick, the menu closes and the thing you picked for exists; the pick is one stamped transaction whose undo is exact (the menu returns); the transform's value/view-only content rule and the fits-guard carry over verbatim.

**Harder**: view-as no longer iterates in place — browsing a value's views leaves presentations behind until closed (the windows reading's cost); the spawned presentation inherits the menu's frame, so an editor presentation opens in a tall card until resized (the transform's accepted geometry answer, unchanged).

**Follow-up work:** none new — the menu idiom is now uniform across the inspector's two menus, and phase 2's form constructor rides the same shape (menu → form → product).

## Amendment (2026-12-13): the pick re-points the target

[ADR-0172](0172-view-as-repoints-the-target.md) reverses this record's spawn-and-close for view as: once the view cell absorbed the picker ([ADR-0149](0149-the-cell-actions.md)), the inspector's view-editing surface should change the selected morph, not duplicate it. The row click is now `demo.view.as.apply(picker, chosen)` — one fits-guarded stamped transaction retract-carrying the target's `ui.morph.view` to the chosen view (empty when already current), closing the picker in the same transaction, and returning the selection to the target. `demo.view.as.spawn` retires and the picker handler no longer mints a fresh id; the mount, registry, fits-guard, row enumeration, and current-row mark are untouched. The target's value, geometry, and stored params survive; the windows reading stands for creates and other spawn flows, not for view as.

## Amendment (2026-12-14, the plus affordance)

[ADR-0187](0187-view-as-to-add.md) brings this record's spawn-and-close product back under the inspector's explicit `+` action, as `demo.view.as.add(picker, chosen, fresh)` composed over the standard `ui.morph.create` writer: the picker's frame and parent, value + view only, menu closed and fresh morph selected in one stamped transaction. The cell's replace pick is unchanged; this record stays the source of the frame and no-params rules.
