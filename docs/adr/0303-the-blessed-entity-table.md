# ADR-0303: Blessing the editable entity table as the standard `db.entity` view

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

Phase 1 of [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md) proved the editable entity table as `demo.db.entity.table` (ADR-0283 through ADR-0288, with the armed scrolling body of ADR-0300). Three entity presentations still coexist: the read-only measured source view `db.entity`, the old attr-box-list `db.entity.editor`, and the editable table. The approved consolidation is one editable presentation under the existing `db.entity` pun. The table must move out of demo content into standard vocabulary without depending on demo attrs, styles, or fixtures, and the whole-table draft/commit interaction stays as landed.

## Decision

### 1. One view entity, keeping `db.entity`'s identity

`db.entity` remains the punned schema-entry view: same pinned id, `db.schema(ui.view())`, `ui.view.of(box())`, and `db.entity` `db.doc`. Its render/handle/drop/inspector clauses become the landed phase-1 editable table, and it declares the same three draft params plus the column width:

- `db.entity.rows()` — no default; absent derives one `[original-attr, original-value, current-attr, value-buffer, caret, anchor, removed]` row per `db.datom` in EAVT order through `db.entity.rows.of`.
- `db.entity.focus()` — default `[0, "value"]`; fields `"value"` and `"attr"`.
- `db.entity.error()` — no default; the caught database-rejection value.
- `db.entity.column()` — default `100.0`, clamped 40..200.

The subject rule stays `db.entity`'s: a 0-item box is the entity itself, a completed box its head, a non-box degrades to the empty frame. `db.entity` stays the total fallback view as well as the default view of any entity, and its default view of the `db.entity` schema entry is the table over the schema itself. The read-only source rendering and its measured-column/pretty-data helpers retire; there is no second entity presentation.

### 2. Promoted standard vocabulary

Every entry moves from `mnt/demo.mnt` into `mnt/stdlib/db.mnt`, keeping its pinned id and its phase-1 behavior, renamed under the subject family:

- **View and params**: `db.entity` with `db.entity.rows`, `.focus`, `.error`, `.column`, and the `.rows.of`, `.focus.of` reads.
- **Styles**: `db.entity.style.border`, `.edited`, `.error`, `.removed` — the table chrome and render-state variance, placed beside the view because they have no consumer outside the table and need no shared `ui.style.*` home yet (`demo.style.table.*` retires).
- **Geometry and hit-testing**: `db.entity.cell.at`, `db.entity.marks`, `db.entity.error.hits`, `db.entity.row.sections`, `db.entity.rows.sections`, `db.entity.row.tear`, `db.entity.tear`, `db.entity.column.down`, `.column.up`.
- **Draft and commit**: `db.entity.edit`, `.reset`, `.commit`, `.reject`, `.drop`, `.add`, `.remove`, `.remove.walk`, `db.entity.param.moves`, `.param.retract`, `.state.moves`, `.changed`, `db.entity.cell.value`, `.row.bad`, `.row.attr.edited`, `.row.value.edited`, `.desired.walk`, `.desired`.
- **Picker and inspector**: `db.entity.attrs`, `.attr.list`, `.attr.label`, `.attr.mark`, `.attr.pick`, `.attr.open`.
- **Scroll**: `db.entity.scroll`, `.scroll.moves`, `.reveal`.
- **Gesture walks/handlers**: `db.entity.press`, `.drag`, `.key`, `.press.edit`, `.drag.edit`, `.key.edit`, `.click`, `.value.ready`.
- **Fixture**: `db.entity.fixture` replaces both `db.entity.editor.fixture` and `demo.test.db.entity.table.world`. Its default shape mints a subject carrying `db.label` `"alpha"` and a table morph over it; the parameterized arities take `[attr, value]` subject pairs and extra morph datoms, following the `demo.test.db.entity.table.world` shape. Tests use existing standard typed attrs (`db.label` string card-one, `repl.session.caret` int card-one, `db.doc` string/many) rather than demo specimen attrs or new test-only attrs.

`db.entity.set` (the old demo per-attr set command), `demo.db.entity.table.cells`, `.cell_rest`, `.cell` (the old descriptor walk), and every `demo.db.entity.table.*` / `demo.style.table.*` name retire. Drops write the draft; Commit is the sole subject writer.

### 3. Machinery boundary

No engine, protocol, emitter, reconciler, or compositor change. The promotion is vocabulary relocation and renaming, with the phase-1 interaction, scroll arming, commit-time `type.check` guard (above ADR-0295's write enforcement), and all-or-nothing rejection attribution unchanged.

## Consequences

**Easier**: standard consumers (registry, create/edit flows, boards, fixtures, docs) have one entity view; dome-level content owns only demo specimens and boards; the fixture is standard vocabulary usable by stdlib tests.

**Harder**: `db.entity` grows a large helper family and its test attr carries the full table suite; the table's render still reads draft params and re-runs parse/type checks per render; old stored morphs referencing the retired `demo.db.entity.table` or `db.entity.editor` view ids no longer resolve.

**Follow-up work**: column-gap drag [#4b847d8f8318](../backlog/4b847d8f8318-entity-table-column-drag.md), datalist/combobox unification [#2088e9f8ca9d](../backlog/2088e9f8ca9d-datalist-combobox-unification.md), picker scrolling [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md), and keyboard shortcuting [#b49094bc4d8e](../backlog/b49094bc4d8e-undo-shortcut-targeting.md) stay deferred; inspector cell gestures landed earlier with `inspector-nav` ([ADR-0292](0292-the-cell-drag-drop.md), closing the old #d384d594a0c4 item); retirement and re-points are fixed in ADR-0304 and the ADR-0082 rewrite in ADR-0305.
