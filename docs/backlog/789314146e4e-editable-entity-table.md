# #789314146e4e — Consolidate db.entity and db.entity.editor into one editable table

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0082 (the standard editors), ADR-0141 (the tear-off drag prop), ADR-0142 (the drop clause), ADR-0283–ADR-0288 (phase 1 landing); the editable-table triage pass; `docs/browser.md`
- **Depends on**: — (declared attr-type enforcement landed as [ADR-0295](../adr/0295-declared-attr-type-enforcement.md); the table's commit-time `type.check` is a render-time guard above it)
- **Blocks**: typed attr writes backed by real rejection

## Task

**Staged consolidation.** Phase 1 landed in the `editable-entity-table` workstream: `demo.db.entity.table` is now the editable table with a whole-table draft, typed value inputs, attr selects, draft-writing drops, and Commit/Reset/Add attr/Remove attr in its inspector extension section (see "Phase 1 landed" below). Phase 2 runs only after that work is reviewed: bless the updated table as `db.entity`'s presentation, retire the old read-only `db.entity` view and `db.entity.editor` (its attr-box-list buffer, frame action bar, and `db.entity.editor.*` vocabulary), re-point the registry, the demo's entity board, and the create/edit flows, and rewrite ADR-0082.

### Ruled at triage

- **Whole-table draft, not per-cell submit.** The edit state is a morph-level draft over the whole table (declared params, deriving from the subject when absent, the `db.entity.editor` `rows`/`focus`/`error` posture): rows stay per-datom in `db.datom` EAVT order, each buffered row keeping its original attr, current attr, value buffer, and caret/anchor state. Value-cell typing and attr-cell picks both write the draft; Enter never submits; Commit / Reset are the only flush/discard gestures and live in the view's inspector extension section (absorbing #6df006a61586's action-bar question; the old frame bar retires in phase 2). Multi-cell and multi-attr edits flush in one stamped transaction. Per-cell marks (edited/error) are render state over the draft.
- **Value cells are typed inputs, committed as the attr's set.** A value cell edits its attr's value expression (the `string.parse.value` round-trip half); Commit type-checks it against `db.attr.type` through `type.check` and applies the per-attr set-replace (`demo.db.entity.table.set`'s wholesale shape, card-many replaced whole). Parse/type failures mark the cell and block the commit; all-or-nothing holds.
- **Changing an attr cell re-keys one datom.** An attr cell is a select over a `ui.picker` attr roster, and a pick writes the draft only. Commit retracts the datom under its original attr and asserts the same value under the chosen attr (`[e, old_attr, v]` → `[e, new_attr, v]`); card-many and collision constraints decide at commit. Changing an attr is uncommon — its main use is choosing the attr on a newly added row. **Add attr / Remove attr** are inspector actions and draft mutations (append a blank row / mark rows for retraction), not transactions.
- **Drops edit the draft.** The drop clause still hit-tests the same cell walk, checks the dropped value against `db.attr.type` through `type.check`, and declines silently on a non-fit; its accepted command writes the value into the draft cell (one stamped transaction on the view's params) instead of replacing the attr's DB set. Commit is the sole writer of the subject's datoms.
- **Drag sources stay.** Cells keep the tear-off stamp (ADR-0141), and the zero-delta tear-release click synthesis landed as ADR-0273, so an editable cell can both click and tear.
- **No new keyboard shortcuts.** Enter does not commit and no Commit chord is added; Commit's reachability when the inspector chrome is hidden is an acknowledged gap until keyboard shortcuts are systematized (no per-view chord here).

### Phase 1 landed (editable-entity-table workstream)

- **ADRs 0283–0288** decide the whole-table draft row/params/focus/chrome model (0283), draft vocabulary and Commit expansion (0284), attr roster/picker/inspector card (0285), draft-writing drop command (0286), parse/type and constraint rejection attribution plus undo (0287), and verification/goldens/deferred boundaries (0288).
- **`mnt/demo.mnt`**: `demo.db.entity.table` replaced with the editable view (rows/focus/error params, select markers, focused field chrome, live edit/error marks, click/press/drag/key handlers, picker config/command, drop-to-draft clause, Commit/Reset/Add/Remove commands), plus tests for render, real hit-test editing, picker pick, drops with pending edits, parse/type/constraint failures, all-or-nothing, reset, undo, and inspector controls. No stdlib vocabulary changed.
- **Docs/goldens**: `docs/browser.md` entity-table paragraph rewritten; `docs/screenshots/demo.board.drops.png` re-blessed; `docs/DESIGN.md` ADR index synced.
- **Deferrals minted**: column-gap drag [#4b847d8f8318](4b847d8f8318-entity-table-column-drag.md); datalist/combobox unification [#2088e9f8ca9d](2088e9f8ca9d-datalist-combobox-unification.md). Existing deferrals remain: picker scrolling [#18125cab0e0a](18125cab0e0a-inner-scrolling-experience.md), inspector cell gestures [#d384d594a0c4](d384d594a0c4-inspector-cell-gestures.md), keyboard shortcuts [#b49094bc4d8e](b49094bc4d8e-undo-shortcut-targeting.md). (Engine attr-type enforcement landed as [ADR-0295](../adr/0295-declared-attr-type-enforcement.md).)

### Phase 2 remainders (scope after review)

- **Promote the table as `db.entity`**: bless the reviewed `demo.db.entity.table` behavior (or its extracted standard vocabulary) as the `db.entity` presentation; decide which draft/helper commands become standard vocabulary versus staying demo/views.
- **Retire the old read-only `db.entity` view and `db.entity.editor`**: remove the old source-view render clauses/beam, `db.entity.editor`'s attr-box-list buffer, frame action bar, and `db.entity.editor.*` params/commands; re-point the view registry, `demo.board.entity` and other specimens, the create/edit flows, and any tests/docs referencing them.
- **Rewrite ADR-0082** around the one editable entity table and record the final retirement inventory and re-point sites; keep the existing `db.entity.view`/`db.entity` references coherent with phase 2's vocabulary choice.
- **Close this item** only when phase 2 lands; phase 1's review stays open here until then.

### Still open (phase 1 ADR questions resolved)

- Cell chrome distinction — resolved in ADR-0283 (drawn select chevron, flat unfocused value text, focused field chrome, edited/error/removal strips; datalist unification deferred).
- Error attribution — resolved in ADR-0287 (live parse/type value-cell marks and veto, stored constraint rejection matched to cell rows plus identity-row table mark, cleared on edit/Reset/Commit).
- Focus and selection model — resolved in ADR-0283 (`[row, field]` focus param default `[0, "value"]`, unique focused value caret).
- Column-gap drag — deferred to #4b847d8f8318.
- Phase 2 inventory and ADR-0082 rewrite — scoped at merge of phase 1, tracked in the remainders above.
