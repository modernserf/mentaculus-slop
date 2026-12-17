# ADR-0172: View as re-points the target — the pick changes the selected morph's view

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

[ADR-0086](0086-view-registry-view-as.md) built the view registry and the view-as picker, and [ADR-0137](0137-view-as-matches-the-menu-morphs.md) amended its row click from a transform-in-place to **spawn-a-presentation**: picking a view asserted a fresh morph at the picker's frame, carrying the target's value under the chosen view, and closed the menu. The target was never re-pointed, so browsing a value's views accumulated presentations — the windows reading.

Since [ADR-0149](0149-the-cell-actions.md) the view cell has absorbed view as, making the picker the inspector's direct view-editing surface. In that position the spawn gesture is backwards: the inspector names a selected morph and exists to edit _that_ morph, but picking a view leaves it untouched and creates a second morph carrying the same value. The user's decision (2026-12-13): selecting a view in the view cell's menu should change the selected morph's view, not create a new morph.

## Decision

**The view-as row click is one fits-guarded stamped transaction — `demo.view.as.apply(picker, chosen)` — that re-points the target's view, closes the menu, and returns the selection to the target.**

- **The view write is retract-carry.** The batch reads the target's current `ui.morph.view` and retract/asserts it to `chosen`; when the clicked row is already the current view the pair is empty (the same no-op suppression as `demo.view.set`, [ADR-0059](0059-typed-commands.md)'s commit-path rule). The target's value, geometry, parent, and any stored params are untouched.
- **The menu closes in the same transaction.** The picker's five morph attrs (value, view, position, size, parent) retract exactly as the spawn did. One stamped transaction means undo restores the old view **and** the menu.
- **The selection returns to the target.** The picker was mounted selected; the batch retracts whatever selection stood and asserts the target as the screen's selection (no write when the target already stands). The inspector therefore lands on the morph it just edited, displaying the new view — the in-place feedback the spawn could not give.
- **The fits guard is unchanged.** `ui.view.fits(chosen, v)` guards the batch before any write, so an incompatible pick declines silently and leaves the menu standing untouched ([ADR-0086](0086-view-registry-view-as.md)'s edit-time invariant).
- **`demo.view.as.apply` is resurrected; `demo.view.as.spawn` retires.** The name is accurate again — the pick _applies_ a view — and the picker handler no longer mints a fresh id (`uuid.now` leaves the walk; the batch stays pure). The picker's mount (`demo.morph.view.as`, the cascade, the handoff, the fitting-row enumeration, the labeling, the current-row mark) is untouched.
- **Stored params stay dormant.** The target may carry params its old view declared. They are not retracted: the new view reads only the attrs it declares (`ui.view.param.of` reads the morph's attr first, then the declaration's default), so the leftovers are inert extra data rather than a second write rule. This is `demo.view.set`'s re-pointing behavior, deliberately chosen over the spawn's value + view-only content rule — that rule governs a _fresh_ presentation, not an existing morph's own extra data.
- **The create menu's spawn is not affected.** `demo.create.picker`'s pick still executes a constructor and its stamped close. ADR-0137's menu-uniformity argument was about opening and closing menus; it does not require every menu's product to be a new morph. The windows reading remains for creates and other spawn flows, not for changing an existing morph's view.

## Consequences

**Easier**: the view cell now edits the selection in place — one click opens the menu, one row changes the selected morph's presentation and returns the inspector to it; the undo story is one transaction restoring both the view and the menu; there is no duplicate morph to close after trying a view.

**Harder**: view-as no longer offers "show this value another way while keeping the original" through the cell; that gesture, if wanted, is a copy followed by view-as on the copy (or a future explicit spawn action). The target's old-view params persist as dormant data, so a new view declaring the same attr inherits the old value rather than its default — accepted as the re-pointing semantics; a param-clearing pass belongs with the in-palette field work if it earns a consumer.

**Follow-up work**: none required by this reversal. The re-pointing fields ([ADR-0086](0086-view-registry-view-as.md)'s remaining slice) and `ui.view.init`'s deferred trigger keep their recorded conditions; the view cell's pick is now the in-place re-point that slice anticipated.

## Amendment (2026-12-14, the plus affordance)

[ADR-0187](0187-view-as-to-add.md) answers the "harder" note: the inspector's explicit `+` action adds a fresh presentation of the same value under the chosen view while the cell keeps this record's re-point semantics. This record's batch, mount, fits guard, selection return, and dormant-params stance are unchanged; the picker carries a per-morph intent marker so the two picks share one row walk.

## Amendment (2026-12-16, the standard picker)

[ADR-0210](0210-the-standard-picker-view.md) and [ADR-0211](0211-picker-mount-and-one-stamp-picks.md) replace the four demo pickers with the standard `ui.picker()` view (config: `ui.picker.rows`, `.select`, `.label`, `.mark`; shared `ui.picker.query`/`row_command`/`command`/`row_sections`/`mount`/`run` and `ui.morph.close_batch`) and one-stamp picks stamped with the semantic command. The local ids named in this record retire or reshape accordingly: `demo.create.picker`/`demo.create.rows`/`demo.create.items`/`.of` become `ui.picker` config plus `ui.picker.row_command`/`mints`; `demo.history.picker`/`demo.history.rows` become `ui.picker` with `demo.history.query`/`.mark` and the reshaped `demo.history.pick(menu, board)`; `demo.view.picker`/`intent`/`replace`/`add`/`row_sections` and `demo.morph.view.mount` dissolve into `ui.picker` configs, `demo.view.query`/`.mark`/`.label`, and `ui.picker.mount`; `demo.slideshow.picker`/`demo.slideshow.picker.rows`/`demo.slideshow.row_index` become `ui.picker` with `demo.slideshow.available()` and `demo.slideshow.add(picker, board)`. The semantic conventions this record established carry forward: the registry (`db.create`/`db.create.type`), the identifier-label and `db.label` fallback conventions, the mint-at-the-gesture rule, the create writer, and the view-as apply/add products.
