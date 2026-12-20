# #370f88a12d6c — History group rows: per-member expansion

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: History undo-unit rows (ADR-0267); ADR-0207
- **Depends on**: — (undo-unit rows landed by ADR-0267)
- **Blocks**: —

## Task

Expand a collapsed history group row to show its member transactions (the newest-first unit list currently collapses a maximal contiguous group run into one anchor row labeled by `db.tx.history.label`). Deferred by ADR-0264/0267: decide whether expansion is inline disclosure, a drill-down view, or per-member rows behind an affordance, while keeping ungrouped row click gestures and member anchors addressable through `db.tx.undo(tx)`/`db.tx.undo.group(anchor)`.
