# #4b847d8f8318 — Entity table attr-column drag gesture

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0283; `docs/workstreams/editable-entity-table.md`; phase 1 of #789314146e4e
- **Depends on**: —
- **Blocks**: —

## Question

The editable entity table's attr-column width (`db.entity.column`, default 100, clamped 40..200) is adjustable only through the inspector's ±10 steppers through the standard table. ADR-0176's pure-local slider/drag gesture could make the column gap draggable directly on the table: a draggable gap section between the attr and value columns, a provisional ghost/threshold, one `ui.view.param.set` on release, and pure local geometry shared with the cell walk. Should the gap become a drag source, and if so what are its hit band, ghost, minimum/cap clamps, and unit snapping? Phase 1 deliberately deferred it to keep the draft and picker surface reviewable on its own.
