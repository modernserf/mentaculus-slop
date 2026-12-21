# ADR-0286: Drops write the draft — the drop clause stays, its accepted command changes

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

ADR-0142 pinned `ui.view.drop` as a pure single-solution clause returning the command the release executes, and the table's reference drop clause originally returned `demo.db.entity.table.set(entity, attr, value)` — an immediate per-attr DB set-replace. With the editable table's whole-table draft, drops must no longer write the subject: Commit is the sole writer. The shared geometry walk must stay shared so render, click, and drop hit-test the same cells.

## Decision

### 1. Acceptance stays the same pure clause

`ui.view.drop(cmd, morph, pt, value)` remains a pure hit-test:

- Reads the morph size, declared column width param, subject box, and draft rows through `rows.of`.
- Hit-tests the frame-local point with `demo.db.entity.table.cell.at`, accepting either the attr or value cell of a row (both belong to the row's draft value); the identity row, gaps, padding, and out-of-range rows fail (silent decline).
- Reads the row's current attr; a blank added row declines. Reads `db.attr.type` off the attr and checks the dropped value with `type.check`. A non-fit declines silently (zero solutions; the tear falls through).
- Returns `demo.db.entity.table.drop(morph, row-index, value)`.

Dropped values are already typed (they come from a tear or stored data); no parse is involved. The command itself re-checks the row exists, has a live attr, and passes `type.check` as a guard, so a stale drop declines.

### 2. The accepted command writes one draft cell

`demo.db.entity.table.drop(morph, row, value)` (shape `[ui.morph(), int(), value()]`) replaces the row's value buffer with `string.render(value)` — the canonical source expression — sets caret and anchor to the buffer's grapheme length, clears the row's removed flag, and writes the draft through `state.moves` with no subject writes. A stored rejection error clears because the rows changed. Other rows and pending draft edits are preserved; focus is unchanged. One stamped transaction per drop, undoable with the rest of the draft.

### 3. Commit is the only subject writer

Drops leave the subject untouched; the pending draft shows the dropped value until Commit applies all edited/dropped rows in one stamped transaction, or Reset discards them. `demo.db.entity.table.set` remains as a demo helper/test vocabulary but is no longer returned by the drop clause.

## Consequences

**Easier**: drop acceptance and geometry remain the same shared walk; drops compose with typing, attr picks, and pending edits in the same draft; a dropped value gets the same canonical buffer a user would type; all-or-nothing Commit covers dropped edits too.

**Harder**: a drop is not visible in the subject until Commit (by design); the buffer canonicalization is the source form `string.render(value)` rather than the old pretty-printed display text; dropped values must still be validated at Commit because the draft can be edited after the drop.

**Follow-up work**: none beyond phase 2 in [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md); drag accept/decline cues remain with the gesture-feedback line.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
