# ADR-0285: The attr picker and inspector actions — roster, mount/pick, and the extension card

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

Attr cells in the editable table are selects: a pick changes a row's current attr in the draft only, while Add attr and Remove attr are draft mutations and Commit/Reset live in the inspector extension. The table needs a concrete roster query, picker configuration following ADR-0210/0211's mount/run contract, and an inspector section layout that keeps the existing column-width stepper.

## Decision

### 1. The attr roster

- `demo.db.entity.table.attr.list(attrs, table)` binds the sorted, deduplicated list of attrs offered by the picker: every attr present on the table's subject (`db.datom(e, a, _)` where `a` is a `db.attr()`) plus every attr listed by the subject's schemas (`db.datom(e, db.schema(), s)`, `db.datom(s, db.schema.attr(), a)`). Attrs are deduplicated through a map set and returned by `map.keys`, so order is the standard value ordering.
- Already-present attrs remain in the roster; no collision or cardinality filtering happens at pick time. Picking an attr that is already present is allowed and Commit's card-one/unique/requiredness checks decide. This answers the roster/collision question: the picker is a selector over the subject's current vocabulary and its declared schemas, not a constraint solver.
- `demo.db.entity.table.attrs()` is the stored rows query (`db.query.rows(row, table)`) yielding that list; `demo.db.entity.table.attr.label(s, attr)` labels rows through `db.ident_of`; `demo.db.entity.table.attr.mark()` is the optional mark query returning the focused row's current attr so the picker's mark gutter shows the present choice.

### 2. Picker mount and the select command

- **`demo.db.entity.table.attr.open(table, row, picker)`** — the open command: writes focus `[row, "attr"]` through the state moves, finds the presenting screen with `ui.screen.of`, constructs the subject-open select config box `demo.db.entity.table.attr.pick(row)`, and calls `ui.picker.mount` with width 200, the `attrs()` rows query, label clause, mark query, and `ui.picker.select` config. `ui.picker.mount` owns the cascade/parent/height-fit/selection handoff.
- **`demo.db.entity.table.attr.pick(picker, row, attr)`** — the picker's select command (shape `[picker, row, attr]`): reads the table from `ui.morph.value(picker, table)`, replaces the row's current attr with the chosen attr in the draft rows (clearing its removed flag, preserving buffer/caret/anchor), writes draft state with no subject writes, and returns the screen selection to the table. Selection arithmetic retracts any old non-table selection and asserts the table, so both a direct execution and `ui.picker.run`'s close walk compose without a duplicate retract (`ui.picker.fresh` dedupes the close entry).
- Clicking an attr cell in the table handle executes `demo.db.entity.table.attr.open`; the picker row click runs through the standard `ui.picker` handler and `ui.picker.run`, closing the menu and committing the pick in one stamped transaction. No type check occurs at pick time; the value cell renders its live type error and Commit blocks if the new attr's type disagrees.

### 3. Inspector section

`ui.view.inspector` paints a `136×92` `ui.style.panel()` card extending the existing column stepper:

- Top row: the existing `column` caption and `-`/`+` mini steppers at the same coordinates (tags `column narrower` / `column wider`), each click still expanding `ui.view.param.set(morph, demo.db.entity.table.column(), stepped)` clamped 40..200.
- Action rows: two 54-wide mini buttons per row at x 12 and x 70: **Commit** (`tag "commit"`) and **Reset** (`tag "reset"`) at y 48, then **Add attr** (`tag "add attr"`) and **Remove attr** (`tag "remove attr"`) at y 70. Their labels are Commit, Reset, Add attr, Remove attr; the tags are the lowercase space-separated dispatch names and do not collide with pane tags.
- `ui.view.inspector_handle` maps clicks by tag to the typed commands: column buttons to `ui.view.param.set`, `commit` to `demo.db.entity.table.commit(morph)`, `reset` to `demo.db.entity.table.reset(morph)`, `add attr` to `demo.db.entity.table.add(morph)`, and `remove attr` to `demo.db.entity.table.remove(morph)`; unclaimed tags fail. The walk returns commands; the inspector extension executes them.

The card fit is handled by the post-commit fit pass (ADR-0261/0262); 92 pixels sits well within the pane budget and the existing column section's geometry is unchanged.

## Consequences

**Easier**: attr picking reuses the standard picker mount/handler/run unchanged, mark and label configs follow `ui.picker` conventions, Add/Remove/Commit/Reset are direct typed commands, and the inspector section keeps the established stepper geometry and mini-button vocabulary.

**Harder**: the roster only offers attrs present on the subject or its schemas (adding an unlisted attr needs a schema or the attr to be present); a large schema roster can still overflow the vision without picker scrolling (#18125); the card is a hardcoded arrangement rather than a shared row layout; Add/Remove tags/geometry are pinned by the executable test.

**Follow-up work**: column-gap drag deferred to [#4b847d8f8318](../backlog/4b847d8f8318-entity-table-column-drag.md); combobox/datalist unification deferred to [#2088e9f8ca9d](../backlog/2088e9f8ca9d-datalist-combobox-unification.md); picker scrolling remains [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md).

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
