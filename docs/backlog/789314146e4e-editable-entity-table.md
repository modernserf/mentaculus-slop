# #789314146e4e — Consolidate db.entity and db.entity.editor into one editable table

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0082 (the standard editors), ADR-0141 (the tear-off drag prop), ADR-0142 (the drop clause); the editable-table triage pass; `docs/browser.md`
- **Depends on**: #d384d594a0c4 (the zero-delta tear-release click synthesis — editable drag-stamped cells need it; the `cell-gestures` workstream owns that amendment), #9a46bfeacfcd (declared attr-type enforcement; the table's commit-time `type.check` is the interim guard)
- **Blocks**: typed attr writes backed by real rejection

## Task

**Staged consolidation.** Phase 1 (the next workstream) updates `demo.db.entity.table` into the editable standard table. Phase 2 runs only after that work is reviewed: bless the updated table as `db.entity`'s presentation, retire the old read-only `db.entity` view and `db.entity.editor` (its attr-box-list buffer, frame action bar, and `db.entity.editor.*` vocabulary), re-point the registry, the demo's entity board, and the create/edit flows, and rewrite ADR-0082. The workstream charter and its ADRs carry phase-1 detail; this item retains the ruled model below and all phase-2 work.

### Ruled at triage

- **Whole-table draft, not per-cell submit.** The edit state is a morph-level draft over the whole table (declared params, deriving from the subject when absent, the `db.entity.editor` `rows`/`focus`/`error` posture): rows stay per-datom in `db.datom` EAVT order, each buffered row keeping its original attr, current attr, value buffer, and caret/anchor state. Value-cell typing and attr-cell picks both write the draft; Enter never submits; Commit / Reset are the only flush/discard gestures and live in the view's inspector extension section (absorbing #6df006a61586's action-bar question; the old frame bar retires in phase 2). Multi-cell and multi-attr edits flush in one stamped transaction. Per-cell marks (edited/error) are render state over the draft.
- **Value cells are typed inputs, committed as the attr's set.** A value cell edits its attr's value expression (the `string.parse.value` round-trip half); Commit type-checks it against `db.attr.type` through `type.check` and applies the per-attr set-replace (`demo.db.entity.table.set`'s wholesale shape, card-many replaced whole). Parse/type failures mark the cell and block the commit; all-or-nothing holds.
- **Changing an attr cell re-keys one datom.** An attr cell is a select over a `ui.picker` attr roster, and a pick writes the draft only. Commit retracts the datom under its original attr and asserts the same value under the chosen attr (`[e, old_attr, v]` → `[e, new_attr, v]`); card-many and collision constraints decide at commit. Changing an attr is uncommon — its main use is choosing the attr on a newly added row. **Add attr / Remove attr** are inspector actions and draft mutations (append a blank row / mark rows for retraction), not transactions.
- **Drops edit the draft.** The drop clause still hit-tests the same cell walk, checks the dropped value against `db.attr.type` through `type.check`, and declines silently on a non-fit; its accepted command writes the value into the draft cell (one stamped transaction on the view's params) instead of replacing the attr's DB set. Commit is the sole writer of the subject's datoms.
- **Drag sources stay.** Cells keep the tear-off stamp (ADR-0141), so editing clicks on drag-stamped cells require the zero-delta tear-release click synthesis (#d384d594a0c4); until that amendment lands, cell clicks and tear drags conflict in select mode.
- **No new keyboard shortcuts.** Enter does not commit and no Commit chord is added; Commit's reachability when the inspector chrome is hidden is an acknowledged gap until keyboard shortcuts are systematized (no per-view chord here).

### Still open (workstream ADRs)

- **Cell chrome distinction.** Attr cells (pick from a list) and value cells (type an expression) share the drop contract but have different edit grammars, and both need legible static affordances (today's demo cells are plain bordered windows). A drawn select marker for attrs versus field chrome for values is the lean; a later unification onto a datalist/combobox morph (input plus a suggestion list filtered by input, values narrowed by the attr's type) is deferred, not this workstream.
- **Error attribution** under all-or-nothing: parse/type failures per cell pre-commit; which cell wears a DB constraint rejection, or whether that is a table-level mark.
- **Focus and selection model** for the buffered table (which cell's caret is hoisted, the focused-row param).
- **Column-gap drag** for the attr-column width (the declared param made draggable, pure-local like the slider gesture, ADR-0176) if kept in phase 1; the inspector's ±10 steppers already exist.
- **Phase 2 inventory and ADR-0082 rewrite** — the exact retirement list, re-point sites, and doc changes; scoped at merge of phase 1.
