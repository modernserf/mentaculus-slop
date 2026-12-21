# ADR-0288: Verification, goldens, and deferred boundaries for the editable table

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

The editable table changes rendered content and adds a command/picker/inspector surface. The repository's gates are the executable `.mnt` glossary tests, the screenshot golden suite, Markdown/`.mnt` formatters, and the static lint (`--deny all`), plus docs and backlog synchronization. Several items in the charter were explicitly left to ADRs or deferred: the column-gap drag, datalist/combobox unification, picker scrolling, engine-side attr-type enforcement, inspector cell gestures, and phase-2 promotion/retirement.

## Decision

### 1. Tests and verification

The table's tests in `mnt/demo.mnt` cover, in executable `test()` attrs and glossary helpers:

- **Render**: identity row drag stamp and geometry, attr select marker, unfocused flat value cell, focused value-cell chrome and sole caret, derived canonical buffer, non-box empty card, and error-mark strips.
- **Real hit-test editing**: frame-local click on the value cell (derived from `cell.at`/geometry), clicking places the caret and focus; typing backspace/insert updates the draft through the handler; Enter declines without writing the subject; Commit via `ui.view.inspector_handle` writes the subject and disposes the draft; Reset discards the draft without touching the subject.
- **Attr picker**: clicking an attr cell opens a `ui.picker` with the roster query/select/mark config; picking a row through the picker handler (real row hit-test) updates the draft attr only, closes the picker, and returns selection to the table.
- **Drops**: `ui.view.drop` accepts fitting drops on both cells of a row, declines non-fits, identity row, and padding; accepted commands write the draft cell with canonical text and preserve prior draft edits; Commit writes all accumulated edits in one stamped transaction.
- **Commit failures and undo**: parse failure and type failure mark the value cell live, veto Commit, and keep the draft; Reset clears; a card-one collision through the inspector extension records `demo.db.entity.table.error`, marks the matched cells, leaves the subject and draft intact, and Reset clears it; a successful re-key commit and its `db.tx.undo` restore both subject and draft; Remove attr on a card-many attr marks every row and Commit retracts the whole set.
- **Inspector and helpers**: section size/tags, every action tag expands the expected command, unclaimed tags decline, column stepper still expands `ui.view.param.set` and rejects undeclared attrs; command/helper unit tests pin rows/focus/desire/drop/remove/error-hits/marks/ready behavior.

### 2. Goldens

`docs/screenshots/demo.board.drops.png` is re-blessed for the table's rest chrome change (attr select markers, flat value cells with focused field chrome on the first row, identity row border); no other golden changes. The golden's two tables (default and `column(140.0)`) cover the layout at both attr widths.

### 3. Deliberately deferred boundaries

- **Column-gap drag** for `demo.db.entity.table.column` is not in phase 1; the inspector ±10 steppers remain the adjustable surface. Minted as [#4b847d8f8318](../backlog/4b847d8f8318-entity-table-column-drag.md).
- **Datalist/combobox unification** of the attr select with a filtered input is deferred; minted as [#2088e9f8ca9d](../backlog/2088e9f8ca9d-datalist-combobox-unification.md).
- **Picker scrolling** stays [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md).
- **Engine attr-type write enforcement** landed as [ADR-0295](0295-declared-attr-type-enforcement.md); commit-time `type.check` is a render-time guard.
- **Inspector cell gestures** landed later with `inspector-nav` ([ADR-0292](0292-the-cell-drag-drop.md)); the old #d384d594a0c4 item is closed.
- **No keyboard shortcuts** are added; Commit reachability with hidden inspector chrome is an accepted gap until keyboard shortcuts are systematized (notably [#b49094bc4d8e](../backlog/b49094bc4d8e-undo-shortcut-targeting.md)).

### 4. Documentation and backlog sync

`docs/browser.md`'s entity-table paragraph is rewritten for the editable table (draft params, marks, picker, drops, Commit/Reset, inspector card). `docs/stdlib.md` is unchanged because no stdlib vocabulary changed. `docs/DESIGN.md` gains the ADR index rows for 0283–0288. Backlog [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md) records the phase-1 landing notes and keeps phase-2 remainders (promote as `db.entity`, retire old view/editor vocabulary, re-point registry/demo/create flows, rewrite ADR-0082) open for review.

## Consequences

**Easier**: the editable table's contract is executable-tested at both pure helper and delivered gesture levels; only one golden needs re-blessing; deferred work has explicit backlog homes; phase 2 can start from a reviewed surface without unpicking demo vocabulary from stdlib.

**Harder**: the table's tests add runtime to the glossary suite; the live render/commit validation cost is repeated per render; the golden stabilizes the chosen cell chrome/marks; several follow-up items track real gaps (column drag, picker scroll/combobox, keyboard reachability, engine enforcement).

**Follow-up work**: all deferred/phase-2 items listed above; upon phase-1 review approval, run phase 2 per #789314146e4e and rewrite ADR-0082.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
