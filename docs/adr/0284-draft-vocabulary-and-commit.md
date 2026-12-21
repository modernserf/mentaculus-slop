# ADR-0284: Draft vocabulary and Commit — rows/focus/error params and the pure draft commands

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

[ADR-0283](0283-the-editable-entity-table.md) fixes the editable entity table's rows, chrome, and focus. The table needs a small command vocabulary so every gesture writes the whole-table draft in one stamped transaction, and Commit must parse and type-check the draft and apply it to the subject as one set-replace transaction. The `db.entity.editor` precedent (`rows`/`focus`/`error` declared params, `edit`/`reset`/`reject` commands) is the shape, but the table's draft is per-datom with attr re-keying and whole-set card-many semantics rather than an attr-box text buffer.

## Decision

### 1. Param helpers and draft state writes

All new vocabulary is demo-level (`mnt/demo.mnt`); no stdlib vocabulary changes.

- `demo.db.entity.table.rows` / `.focus` / `.error` — the declared params from ADR-0283, with `rows.of` and `focus.of` reading the stored param or deriving/defaulting.
- `demo.db.entity.table.param.moves(moves, morph, attr, value)` — generic retract-carried param write with no-op suppression; `demo.db.entity.table.param.retract(moves, morph, attr)` yields the single retract or `[]`.
- `demo.db.entity.table.state.moves(moves, morph, rows, focus)` — the shared draft writer: compares the incoming rows/focus with current derived/stored values, emits moves only for changed params, and retracts any stored rejection error when the rows change (focus-only changes leave the rejection mark standing).
- `demo.db.entity.table.edit(morph, rows, focus)` — the command wrapping `state.moves`; called by press, drag, typing, add, remove, attr pick, and drop handlers. A same-state edit expands to the empty batch (no-op suppression).

### 2. Row helpers

Pure row predicates keep render and Commit in agreement:

- `demo.db.entity.table.cell.value(value, attr, buffer)` — parses `buffer` with `string.parse.value`, reads the attr's `db.attr.type`, and checks the parsed value with `type.check`.
- `demo.db.entity.table.row.bad(row)` — live parse/type error test: removed rows are not bad; a blank attr with an empty buffer is not bad; a blank attr with a non-empty buffer is bad; otherwise the row is bad iff `cell.value` fails.
- `demo.db.entity.table.row.attr.edited(row)` / `.row.value.edited(row)` — edited-mark tests (current attr differs from original; buffer differs from `string.render(original-value)` or a new row's non-empty buffer).
- `demo.db.entity.table.row.tear(v, row)` — cell tear value: original stored value when present, else the parsed draft value when valid, else the raw buffer.
- `demo.db.entity.table.cell.at(out, rows, w, attrw, pt)` — half-open cell hit-test over the same 18-pixel row geometry (`[row-index, field]`).
- `demo.db.entity.table.marks(out, width, edited, error, removed)` — shared marker-rect builder.

### 3. Draft mutation commands

- **`demo.db.entity.table.add(morph)`** — appends `[fail(), fail(), fail(), "", 0, 0, fail()]` to the rows, moves focus to `[new-row-index, "attr"]`, and clears a stored rejection via the state writer. It is a draft mutation, not a subject transaction.
- **`demo.db.entity.table.remove(morph)`** — targets the focused row's current attr (or its original attr when current is blank) and marks every row whose current attr equals the target for retraction; for a blank added row it marks only that focused row. Marks are draft state until Commit, and a card-many attr's whole row set is marked together. (The whole-attr choice answers the card-many question: Remove attr names the attribute, not a single datom; individual value edits and duplicates give card-many set control.)
- **`demo.db.entity.table.reset(morph)`** — retracts the rows/focus/error params without touching the subject; an already-clean table expands to the empty batch.

Every command is a `db.command()` member with a pure batch clause, one stamped transaction per gesture through `db.command.execute`.

### 4. Commit

**`demo.db.entity.table.commit(morph)`** is the sole writer of the subject's datoms. Its pure batch clause:

1. Reads the subject entity and `rows.of`.
2. Runs `demo.db.entity.table.desired` (a recursive fold `desired.walk`) over the rows: removed rows are skipped; a row with blank attr and blank buffer is dropped as an abandoned added row; a blank attr with non-empty buffer or any invalid parse/type row fails the fold; valid rows accumulate deduplicated `[current-attr, value]` pairs in row order.
3. Computes the current subject pairs `[attr, value]` in `db.datom` EAVT order and emits retracts for current pairs not desired and asserts for desired pairs not current — the per-attr set-replace as a net diff (wholesale set replacement, card-many replaced whole, attr re-keying naturally one retract/assert pair), no-op suppressed.
4. Appends disposal of the rows/focus/error params, and vetoes (zero solutions) when the computed batch is empty — a clean table with no draft params commits nothing.

Successful Commit therefore writes the subject diff and disposes the draft in one stamped transaction; the render re-derives canonical rows from the committed subject. Parse/type failures veto the whole command before any write (the draft and live marks stand). A database constraint rejection from the commit throws; the inspector walk catches it (ADR-0287) and records the rejection without touching the subject, so all-or-nothing holds. Undo of the commit transaction restores both the subject and the disposed draft state.

### 5. Reset/Commit ownership

Commit and Reset live only in the inspector extension section; the frame stays content only. Enter never commits and no new chord is added. `demo.db.entity.table.commit` is also directly executable/testable as a typed command, so command tests can inspect expansion, veto, and stamped transactions without going through the pane.

## Consequences

**Easier**: one state writer and one fold serve all draft gestures and Commit; attr re-key, card-many replacement, and single-value edits are the same diff; no table-specific storage or engine changes; draft disposal in the commit transaction makes undo restore the draft as a side effect of subject undo.

**Harder**: rows are a seven-item positional list rather than named fields; the whole-table draft is authoritative, so manually replacing the rows param with a subset retracts the omitted subject attrs at Commit; Clean Commit is a veto rather than an empty stamped transaction; the command vocabulary is demo-level until phase 2 decides what promotes.

**Follow-up work**: phase 2 in [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md) promotes/retires vocabulary and moves the draft model under the standard `db.entity` view; commit-time `type.check` remains a render-time guard; write-path enforcement landed as [ADR-0295](0295-declared-attr-type-enforcement.md).

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
