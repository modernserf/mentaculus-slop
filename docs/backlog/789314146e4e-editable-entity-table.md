# #789314146e4e — Consolidate db.entity and db.entity.editor into one editable table

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0082 (the standard editors), ADR-0141 (the tear-off drag prop), ADR-0142 (the drop clause); `docs/browser.md`
- **Depends on**: #6df006a61586 (the entity editor's action bar — absorbed here), #9a46bfeacfcd (declared attr-type enforcement backs drop acceptance)
- **Blocks**: —

## Question

Three entity presentations exist: `db.entity` (the read-only source view), `db.entity.editor` (the editable table over the attr-box-list buffer), and the demo drop-targets view `demo.db.entity.table` (ADR-0141/0142 — cells tear off and accept drops, the attr column's width a declared view param; this is the "demo table"). Should the default and the editor consolidate into one editable table view — and if so, does `db.entity`'s default presentation become editable (against the source view's read-only posture), does one new entity replace both, and what re-points (the registry, the demo's entity board, the create flows)?

The proposed interaction model, each facet needing confirmation:

- **Cells are drag & drop** — the ADR-0141 precedent: the identity row tears the entity, a cell tears its value (the drop policy's view per ADR-0142), and drop acceptance checks the attr's declared `db.attr.type` before replacing the attr's whole set.
- **Click a value cell to edit in place** — enter commits, escape resets — replacing the all-rows-buffered attr-box-list model (or deciding the per-row buffer survives); a database rejection records on the cell, not a second transaction's error band.
- **Visual state marks edited and error cells** — the editor's single error band generalizes to per-cell marks.
- **Commit / Reset live in the inspector extension section** — the `string.editor` controls precedent, absorbing #6df006a61586's action-bar question.
- **Click an attr cell** for the attr picker, with a "Remove attr" intent (the whole-set retract), and an **Add attr** button in the inspector.
- **Drag the column gap** to adjust the attr column width — the declared param made draggable, pure-local like the slider gesture (ADR-0176).

Decide the consolidation shape, the edit model (per-cell versus buffer), what retires (`db.entity.editor`, the demo table absorbed into the standard view), and the ADR-0082 rewrite that follows; if the table scrolls, its scroll posture rides the inner-scrolling item (#18125cab0e0a).
