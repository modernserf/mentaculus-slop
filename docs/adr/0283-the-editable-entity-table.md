# ADR-0283: The editable entity table — whole-table draft, cell chrome, and focus

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

Phase 1 of [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md) turns `demo.db.entity.table` from a read-only tear-off/drop-target demonstration into the editable entity table so it can be reviewed before phase 2 promotes it as `db.entity` and retires `db.entity`/`db.entity.editor`. The triage fixed the interaction model: one whole-table draft in declared morph params, per-datom rows, typed value inputs, attr selects, draft-writing drops, and Commit/Reset in the inspector extension. What remained was the row/draft representation, the focus and caret model, and the static visual grammar distinguishing select cells from input cells and conveying edited/error/removed marks.

## Decision

### 1. Whole-table draft in declared params

`demo.db.entity.table` declares three params through `ui.view.param`:

- **`demo.db.entity.table.rows()`** — no-default list of row records, absent deriving from the subject through `demo.db.entity.table.rows.of`. One row per `db.datom` in EAVT order:
  `[original-attr, original-value, current-attr, value-buffer, caret, anchor, removed]`.
  The buffer is the value expression in canonical source form (`string.render`); `original-value` is the derived subject value (`fail()` on an appended row); `removed` is `ok()` when the row is marked for retraction else `fail()`. Added rows use `fail()` for the original attr/value and `fail()` for the current attr until a pick lands.
- **`demo.db.entity.table.focus()`** — a `[row-index, field]` pair with the constant default `[0, "value"]`; `field` is `"value"` or `"attr"`. The focused value cell owns the caret, selection highlight, and field chrome; the focused attr cell is the target of attr picks and Remove attr.
- **`demo.db.entity.table.error()`** — no-default stored database-rejection value (`db.error.constraint`, recorded through `demo.db.entity.table.reject`). Parse/type failures are live render state over the draft, not stored here; this param holds only a caught commit rejection.

Derivation reads the subject with the `db.entity` subject rule (`box(val, e, _)`: 0-item box is the entity itself, completed box its head, non-box degrades to the empty frame). `rows.of` is one clause shared by render, handle, drop, and commands. `demo.db.entity.table.edit(morph, rows, focus)` writes the draft state retract-carried with no-op suppression and clears a stored rejection when the rows change.

### 2. Geometry and chrome

The cell geometry stays the old table's single layout: 4-logical-pixel padding, the identity row at `(4, 4)` `(w - 8) × 14`, one 18-pixel row stride from `y = 22`, the attr cell at `x = 4` width `attrw`, the value cell at `x = 8 + attrw` width `w - 8 - attrw - 4`, all bands 14 logical pixels. The existing `demo.db.entity.table.cells` inspector/test walk remains as the read-only descriptor helper; `demo.db.entity.table.cell.at` is the shared draft-row hit-test returning `[row-index, field]`.

The visual grammar:

- **Table/container and identity row**: the table frame keeps the one-pixel `demo.style.table.border()` border. The identity row remains a bordered drag-stamped cell showing the quoted UUID.
- **Attr cells are selects**: bordered `demo.style.table.border()` with a drawn three-bar select chevron in `ui.style.mark()` at the right edge. There is no editable buffer chrome.
- **Value cells are inputs**: unfocused value cells render flat text (no cell border or field chrome); the focused value cell paints the one field chrome `ui.input.body.style()` and draws its selection rect with `ui.style.field.select()` and its caret prop with the sole `ui.section.caret` annotation. Text uses `ui.input.body.text()` measurements (`ui.field.index.at`/`ui.field.edit`) so press, drag, and typing agree.
- **Marks are render state over the draft**: an edited strip (`demo.style.table.edited()`, tone fill) appears on a cell whose current attr/buffer differs from the derived datum; an error strip (`demo.style.table.error()`, tint fill) appears on a value cell that fails parse/type validation (`demo.db.entity.table.row.bad`/`cell.value`), on matched cells for a stored constraint rejection (`demo.db.entity.table.error.hits`), and on the identity row for any stored rejection as the table-level mark; a row marked for retraction draws a foreground strike bar (`demo.style.table.removed()`). No mark is stored beyond the draft state and the error value.

### 3. Focus, caret, and drag sources

Focus is a declared param, not display state: the render emits exactly one caret annotation when the focused cell is a live value cell, so the frame caret hoist paints it and the focused-row discipline (ADR-0111) holds. Click/press on a value cell places the caret through `ui.field.index.at` and collapses the anchor; drag extends the selection; key events pipe through `ui.field.edit` with `ui.input.body.text()`. Key edits ride `ui.field.burst.token` over the `rows` attr with a row-buffer extractor so bursts group like other text fields (ADR-0266). Enter declines in the view handler (never commits). No keyboard shortcut or Commit chord is added; Commit's reachability when inspector chrome is hidden remains an accepted gap until keyboard shortcuts are systematized.

Every cell keeps the tear-off stamp: the identity row tears the entity ref under `demo.db.entity.table`; attr and value cells tear the row's value under the tear policy (`box(value)` under `demo.db.entity.table`, otherwise `value()`). The cells capture `{pointer.down, pointer.move, click}` (value cells also `key`), so ADR-0273's zero-delta tear-release click delivers click-to-edit in select mode, while a nonzero tear drag still tears a copy. Presses on the border/padding still arrange the morph. Unfocused value cells carry no chrome so the flat-text table remains readable; focus is set by the gesture (`ui.focus(morph)` plus the draft focus write).

### 4. Render and handle shape

`ui.view.render` reads size/value, the column width param, the draft rows/focus/error params, and emits the container frame, identity cell, and one attr+value section pair per row through `demo.db.entity.table.row.sections`/`rows.sections`. The handle dispatches pointer.down to `demo.db.entity.table.press.edit`, pointer.move to `drag.edit`, keys to `key.edit` (with Enter declined), and untagged/tagged clicks to `demo.db.entity.table.click` (attr cell opens the picker; value cell runs press/edit). Each effectful step is guarded by a pure precondition before the command executes, so a click on padding or a key over an attr focus is a silent no-op.

## Consequences

**Easier**: one row record and one draft param set carry every gesture; render, drop hit-test, attr pick, and commit share `rows.of`/`cell.at`/`cell.value`; the user sees select chevrons, focused field chrome, and edit/error/removal marks without new components; draft writes are one typed command per gesture and Commit is the only subject writer.

**Harder**: the row record is seven fields and every handler must preserve the row order; live render marks recompute `string.parse.value`/`type.check` per render; value cells are custom-drawn instead of using `ui.input.body`, so press/caret arithmetic must stay paired with `ui.input.body.text()` measurement; dirty/removed rows remain in the grid until Commit/Reset.

**Follow-up work**: the column-gap drag for `demo.db.entity.table.column` is deferred to [#4b847d8f8318](../backlog/4b847d8f8318-entity-table-column-drag.md); datalist/combobox unification for the attr picker is deferred to [#2088e9f8ca9d](../backlog/2088e9f8ca9d-datalist-combobox-unification.md); picker scrolling remains [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md); write-path attr-type enforcement landed as [ADR-0295](0295-declared-attr-type-enforcement.md). Only `demo.board.drops` re-blesses for the rest chrome change.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
