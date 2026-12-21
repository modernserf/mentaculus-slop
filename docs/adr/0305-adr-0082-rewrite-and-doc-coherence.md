# ADR-0305: Rewriting ADR-0082, affected-record amendments, docs, and backlog close

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[#789314146e4e](../backlog/789314146e4e-editable-entity-table.md) asks for ADR-0082 to be rewritten around the single editable entity table once the consolidation lands, with the old source-view and `db.entity.editor` vocabulary coherently retired. Several historical ADRs name the retired views or the old source-view layout. Living docs (`browser.md`, `stdlib.md`, `testing.md`, `DESIGN.md`) still describe the old presentations and fixture names.

## Decision

### 1. ADR-0082 rewrite form and history preservation

ADR-0082 is rewritten **in place** (the backlog's explicit instruction) around `value.editor`, the one editable `db.entity` table, `string.parse.value`, and the inspector's create actions. Its title, Context, Decision, and Consequences describe the current standard editors: `value.editor`'s single-line field, `db.entity`'s whole-table draft table with typed value cells, attr picker, drop-to-draft, Commit/Reset/Add/Remove, rejection attribution, and the create/edit flows. The old attr-box-list `db.entity.editor` design and its amendments are represented by a retained **History** section summarizing the superseded stages and pointing at ADR-0283 through ADR-0288 and ADR-0303/0304; the full old prose remains in version history. No second editor record is minted.

### 2. Append-only amendment pointers

Each historical ADR that names a retired view or the old source-view layout receives an append-only amendment blockquote pointing to ADR-0303/0304 (and ADR-0305 where docs/backlog close is meant). Historical prose is not otherwise rewritten. The inventory includes ADR-0053, 0062, 0069, 0071, 0072, 0073, 0077, 0079, 0081, 0086, 0093, 0103, 0111, 0112, 0118, 0126, 0127, 0135, 0138, 0139, 0141, 0142, 0146, 0149, 0178, 0180, 0181, 0213, 0253, 0256, 0266, 0270, 0271, 0278, 0290, 0296, and 0300 where their text names `db.entity.editor`, the old `db.entity` source render/interiors, `demo.db.entity.table`, or the retired fixture.

### 3. Living doc sync

- **`docs/browser.md`**: the standard source-view paragraph becomes the standard entity-table paragraph (the one `db.entity` view, params, chrome, picker, drops, Commit/Reset, inspector card, scroll); the standard editors paragraph drops `db.entity.editor` and describes `db.entity` as the editable table; the inspector `edit` route names `db.entity`; the demo-content editor list names `db.entity`; scroll consumers and test-view references update to the surviving names.
- **`docs/stdlib.md`**: `string.render`/`string.render.pretty` no longer claim the old source-view columns; the fixture list renames `db.entity.editor.fixture` to `db.entity.fixture` and removes `demo.test.db.entity.table.world`; a database-vocabulary note records the blessed `db.entity` table vocabulary.
- **`docs/testing.md`**: the fixture vocabulary list reflects `db.entity.fixture` replacing the retired fixture and world.
- **`docs/DESIGN.md`**: ADR index rows for 0303–0305; ADR-0082 row retitles to the editable entity table; ADR-0142/0149 descriptions name the standard `db.entity` consumer instead of the retired demo/editor names; the closed backlog row for #789314146e4e is removed.

### 4. Goldens and backlog close

Goldens are re-blessed only for the carriers whose pixels change after the re-point and are recorded in [ADR-0304](0304-retirement-and-repoint-inventory.md). Backlog [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md) is closed on landing: its file is deleted and its index row removed. No new backlog items are minted; the existing deferrals for column-gap drag, datalist/combobox unification, picker scrolling, inspector cell gestures, and keyboard shortcuts remain open.

## Consequences

**Easier**: the authoritative editor record describes the table users actually see; historical records keep their text and gain a single pointer to the consolidation; living docs and fixture taxonomy describe one entity presentation.

**Harder**: rewriting ADR-0082 in place loses the old decision-by-decision text from the primary record (preserved in version history and the retained history section); every living-doc mention of the retired names must be audited by grep/tests; board goldens must be reviewed and blessed deliberately.

**Follow-up work**: only the pre-existing deferred items above; no new gap was discovered in the consolidation.
