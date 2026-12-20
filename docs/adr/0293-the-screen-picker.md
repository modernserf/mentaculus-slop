# ADR-0293: The screen picker — the roster row, the mark, and the activation pick

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

ADR-0289 makes the screen a stored active tier and ADR-0290 gives the inspector a screen row; the row needs its own picker surface, roster, labels, current-row mark, and pick transaction consistent with the standard `ui.picker()` and the history menu.

## Decision

1. **Roster and query.** `demo.screen.query()` is a subject-open stored query whose rows are every entity carrying `db.schema(ui.screen())` — the screen roster membership — in entity-id order (the EAVT/AVET walk). It includes the root singleton, the dark root, fixture screens, and any future stamped screen; no separate screen-creation vocabulary is minted.
2. **Row labels and mark.** `demo.screen.label` reads the screen's `db.label` else its `db.ident` else `?` (names over ids, no rendered-value fallback). `demo.screen.mark` returns the active carrier when a marker stands, else the picker's subject screen (the current screen, defaulting to `ui.screen.root`), so the current row always paints the mark swatch.
3. **The pick is activation.** `demo.screen.open(screen, menu)` mounts a standard `ui.picker()` through `ui.picker.mount` with subject the current screen, width 200, rows `demo.screen.query()`, label `demo.screen.label()`, mark `demo.screen.mark()`, select `demo.screen.pick()`, cascading and selected. `demo.screen.pick(menu, chosen)` (`[ui.morph(), ui.screen()]`) vetoes the current screen's row (zero solutions — the menu stands, nothing commits, the history menu's current-row posture) and otherwise applies the `ui.screen.activate(chosen)` expansion; `ui.picker.run` closes the menu in the same stamped transaction. Undo restores the prior marker and the menu.
4. **Chrome and state per screen.** Picking a screen swaps the root assembly to that screen's stored viewport, theme, board, history, mode, selection, hidden layers, and chrome. A screen with no inspector morph renders without the pane. The screen picker itself is a screen-parented window on whichever screen is current; after a pick the old screen's menu closes as part of the same transaction, so no orphan menu survives the switch.
5. **Tests and goldens.** Screen-roster/label/mark/pick tests live on the demo entries (including the screen-switch driver test through the real delivery path); the two screen goldens re-bless for the inspector re-flow, while board goldens stay unless their pixels genuinely drift.

## Consequences

**Easier**: the screen becomes navigable with the same standard picker the inspector already uses for history and view-as; the marker's uniqueness discipline and the picker's one-stamp close give undo and audit for free; the current-row veto matches history's established posture.

**Harder**: screen visibility is now `db.schema(ui.screen())` membership, so a screen that is not stamped does not appear in the picker (the membership also enforces required size/origin attrs); the picker row's label falls to ident when no `db.label` is stored (the singleton shows `ui.screen.root`), which is honest but not a friendly name until a label is authored. Screen creation/rename remains out of scope.
