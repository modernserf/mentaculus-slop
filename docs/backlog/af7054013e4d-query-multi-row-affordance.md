# #af7054013e4d — Query view multi-row selection affordance

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0313, ADR-0316 (selection closeout deferral)
- **Depends on**: —
- **Blocks**: —

## Task

The state layer already carries card-many `ui.screen.selected` values, and the standard `db.query` view highlights every row that is a member of the screen's selection set. What remains is presentation/gesture affordance:

- a visible multi-row selection gesture in the query view (e.g. shift-click or marquee over rows) committing through `ui.screen.select.toggle`/`set` rather than the single-row click default;
- a clear/multi-row selection cue beyond per-row highlight (the existing `ui.style.selected()` tint is the v1 feedback);
- deciding whether a configured `db.query.select` command receives one row or can fan out over a set.

Keep the row-hit walk (`db.query.row_at`) and the single-row default unchanged until this lands.
