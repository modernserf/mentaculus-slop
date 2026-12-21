# ADR-0287: Commit errors, constraint rejection attribution, and undo

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

Commit can fail in two distinct ways: a cell's value expression may fail to parse or to conform to the attr's declared type (pre-commit validation), or the database may reject the resulting transaction because of a constraint (card-one duplicate, unique collision, missing required attr). ADR-0284 fixed the batch diff; this record fixes how each failure is attributed, how all-or-nothing and the draft are preserved, and how undo behaves.

## Decision

### 1. Parse/type failures are live per-cell state and veto Commit

`demo.db.entity.table.cell.value(value, attr, buffer)` parses with `string.parse.value` and checks `type.check` against `db.attr.type`. `demo.db.entity.table.row.bad` evaluates it per row; render paints the value cell's `demo.style.table.error()` mark from that live state (removed rows are not bad; a blank added row with empty buffer is not bad; a blank attr with non-empty buffer is bad). Commit runs the same validation through `desired.walk`; any bad row makes the fold fail, so the Commit command has zero solutions — no transaction, subject untouched, draft kept, and the live mark stays visible. Focus-only changes and clicking other cells do not clear live marks; the state changes only when the row buffer/attr changes. All-or-nothing holds because no batch ever expands for an invalid draft.

### 2. Database constraint rejections are caught by the inspector walk

The pure commit batch does not pre-check constraints; the engine decides them at commit and throws `db.error.constraint(entity, attr, constraint)` (requiredness mapped to `db.schema.attr_required()`, cardinality to `db.constraint.one()`, uniqueness to `db.constraint.unique()`). The rejected transaction commits nothing, so the subject is intact and the draft still stands.

Because Commit is invoked through `ui.view.inspector_handle` and executed by `demo.inspector.extension`, the extension wraps the command execution in a `catch(db.error(err):: ... end)` handler: when the returned command box is `demo.db.entity.table.commit(table)`, it executes `demo.db.entity.table.reject(table, err)` in a second stamped transaction; otherwise it rethrows the error unchanged. `reject` writes `err` retract-carried into `demo.db.entity.table.error()`. This is the same two-transaction catch-and-record posture as `db.entity.editor.reject`, generalized at the extension's execution seam without changing the standalone command contract (a direct `db.command.execute` of Commit still throws the constraint loudly).

### 3. Error attribution

- **Matched cells**: `demo.db.entity.table.error.hits(attr, original_attr, err)` is true when `err` is a `db.error.constraint(_, ea, _)` whose `ea` equals the row's current or original attr. Render marks both cells of every matched row with the error strip; this covers card-one/unique/requiredness rejections named by attr (including a re-key collision on the target attr and a retracted required attr whose rows name it).
- **Table-level mark**: whenever any stored rejection exists, the identity row also wears the error strip as the table-level mark, covering constraint errors whose attr names no current row (e.g., an entity-level rejection).
- **Clearing**: any draft-changing edit (rows change), Reset, or a successful Commit retracts the stored rejection; focus-only moves do not clear it. A subsequent successful commit disposes all draft params in the same transaction as the subject diff.

### 4. Undo

Commit is one stamped transaction carrying the subject diff and the draft disposal (rows/focus/error retracts). Undo through `db.tx.undo` compensates the transaction's recorded effect datoms, so undoing a Commit restores the subject datoms and re-asserts the disposed draft params, returning the exact pre-commit editing state. Reset produces no subject writes, so undo of a Reset restores only the draft params. Rejections are their own stamped transaction; undo removes the recorded error without touching subject or draft.

## Consequences

**Easier**: every failure is visible and attributable before or at commit; parsing/type checking is one live predicate shared by render and Commit; rejected commits require no duplicate constraint logic in-language; all-or-nothing is guaranteed by engine transaction semantics and the draft survives both kinds of failure; undo recovers draft as well as subject.

**Harder**: the extension now has a table-commit-specific rejection branch (a demo-level integration seam) and `reject` writes a second transaction, so one rejected Commit press is two transactions in history (the rejected attempt leaves no transaction, only the error write); live per-cell parse/type marking reruns per render; error attribution relies on the constraint error naming the subject attr.

**Follow-up work**: commit-time `type.check` remains a render-time guard; declared attr-type enforcement landed as [ADR-0295](0295-declared-attr-type-enforcement.md); in-view conflict resolution remains [#bd45163454d5](../backlog/bd45163454d5-undo-resolution-surface.md); phase 2 vocabulary decisions remain in [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md).

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
