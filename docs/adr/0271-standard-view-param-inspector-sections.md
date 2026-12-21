# ADR-0271: The standard-view param inspector sections — geometry, the style pickers, and the test and golden record

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

[ADR-0270](0270-the-view-param-inspector-contract.md) decided the adjustable contract and the per-view inventory. What remained for the landing was the concrete section geometry inside the pane's extension (extension-local coordinates, the pane's inner grid x 12–124, `ui.style.panel` cards), the styling enumeration and pick/dispatch mechanics for `db.doc.view`, the numeric stepper behavior and clearing story for `db.query.limit` and `demo.db.entity.table.column`, and the test shape proving each surface plus the presence and fit contracts.

## Decision

### Section geometry

All four section shapes sit on the 136-wide panel card with the pane's inner grid; primitives precede child sections.

- **Zoom section** (`bitmap`, `pattern`, `demo.editor.pattern`) — a 136×40 panel card: the `zoom` caption band at (12, 6) sized 112×14; `-` and `+` `ui.button.mini` cards at (12, 22) and (100, 22), width 24, capturing `{pointer.down, click}` and tagged `"zoom out"` / `"zoom in"`; the readout section at (44, 24) sized 52×14 showing `"<z>x"` in `ui.doc.style.body`. The handle maps the two tags through the attr's pure `down`/`up` half/double walk (range 1..32) to `ui.view.param.set(morph, scale_attr, next)`. Content extent 40; fit target 230.
- **Doc-style picker section** (`db.doc.view`) — a 136×144 panel card with three stacked slot blocks of 14-logical-pixel bands: `card` caption y 4 and rows y 18, 32; `heading` caption y 46 and rows y 60, 74; `body` caption y 88 and rows y 102, 116, 130. Each row is a 112×14 capture-`{pointer.down, click}` section at x 12, labelled through `db.label_of` with the style's display label, carrying the `ui.style.selected` highlight under the current style's label, and stamped with the style's full `db.ident` name as its tag (the ADR-0146 style-picker convention). The three rosters are disjoint (`card`: `ui.style.card`, `ui.style.panel`; `heading`: `ui.doc.style.heading`, `ui.doc.style.caption`; `body`: `ui.doc.style.body`, `ui.doc.style.code`, `ui.doc.style.link`), so a tag resolves to exactly one slot's attr before expanding `ui.view.param.set`. The list rows use the pure walk `db.doc.view.style.rows`, and the rosters are the pure predicates `db.doc.view.card.styles`, `.heading.styles`, `.body.styles`. Content extent 144; fit target 334, two logical pixels under the 336 cap.
- **Query-limit section** (`db.query`) — a 136×42 panel card: `limit` caption at (12, 8), controls at y 24 (`-` at x 12 width 24, readout at (38, 26) width 32, `+` at x 72 width 24, `all` at x 98 width 26). Absent limit reads `all`; `-` is captureless-disabled at the floor 1 or while absent, `all` is captureless-disabled while absent, and the up/down buttons capture `{pointer.down, click}` with tags `"limit down"` / `"limit up"` / `"limit all"`. `-` expands `ui.view.param.set(morph, db.query.limit(), n - 1)` (guarded at `n > 1`), `+` expands `set(..., n + 1)` or `set(..., 1)` from absent, and `all` expands `ui.view.param.unset(morph, db.query.limit())`. Content extent 42; fit target 232.
- **Table-column section** (`demo.db.entity.table`) — the same 136×42 stepper card with the `column` caption and a readout of the floored width in logical pixels; tags `"column narrower"` / `"column wider"`; the pure `demo.db.entity.table.column.down`/`.up` helpers step by 10 and clamp to 40..200; each click expands `ui.view.param.set`.

### The param write pair and the fit pass

- **`ui.view.param.unset`** — the retract sibling of `ui.view.param.set` ([ADR-0146](0146-the-db-command-editor.md)): a `db.command()` member whose batch asserts the morph's view declares the attr (either `ui.view.param` arity), then retracts the attr's present value (empty batch when absent) — one stamped, declaration-guarded transaction. It exists because clearing `db.query.limit` restores behavioral unboundedness, which no value-setting call can express. The declaration remains the only gate.
- **Style labels** — `ui.style.card`, `ui.style.panel`, `ui.doc.style.heading`, `ui.doc.style.caption`, `ui.doc.style.body`, `ui.doc.style.code`, and `ui.doc.style.link` gain `db.label` display names (`card`, `panel`, `heading`, `caption`, `body`, `code`, `link`) for the picker labels; tags remain the full idents, and no render changes (styles are not painted as morph values in any golden).
- **Fit pass confirmed** — every new section's content extent is measured by `ui.section.extent` through the existing post-commit fit pass; the tallest (doc style pickers, 144) leaves two pixels under the 336 cap, so no fixed-height assumption or cap change is needed and overrun remains a clip at the cap. A fit test asserts the doc picker and query limit sections' fitted heights.

### Test shape

Each landed section's view carries executable clause tests: the section tree's size and `ui.tree.tags` roster, the handle's command expansion for every control, command execution and stored-param readback, the clamp/floor/clear behavior, the decline of unclaimed tags, and the declaration guard rejecting an attr the view does not declare (zero solutions, no datom). The existing inspector tests continue to pin the presence/no-selection guards (`demo.inspector.extension` declines with no selection and clause-less views; `demo.inspector.fit.height` floors at 190 with no selection or a clause-less selection) and the extension walk's declared-param writes. The row walk, rosters, zoom/column helpers, and `ui.view.param.unset` carry their own glossary test attrs.

### Golden reconciliation

The sections themselves change no depiction: they mount only under a selected morph's extension, board-carrier goldens suppress chrome, the root screen carriers have no selection, and no existing view render clause changed (the style labels are not painted). One board golden drifts for the vocabulary-prose reason: `docs/screenshots/demo.board.view.png` depicts `db.doc.view`'s own source (the `demo.morph.view.doc` source-view specimen), so the added `db.doc` paragraph and the new inspector/param datoms on the entry move that source listing; it is re-blessed deliberately as the only golden change. No wasm rebuild is needed: the only `src/` change is the glossary-entry-count pin in `src/doc_tests.rs` (833 → 842 for the nine new vocabulary entries), a test-only constant.

## Consequences

**Easier:** the standard views' adjustable params are reachable in the pane with uniform `ui.button.mini` steppers and the existing row-table picker; the inspector's true-fit pane sizes them without new machinery; the pure helpers make the increment walks testable and reusable.

**Harder:** section layout is hardcoded per clause and pinned by tests rather than a shared layout walk; the doc picker rosters are code lists that must be edited when the doc role vocabulary grows; clearing a param is a second command head in the write vocabulary.

**Follow-up work:** none untracked — the query authoring boundary stays [#8b865df6910d](../backlog/8b865df6910d-db-query-editor.md), morph view editing [#1014f622dab4](../backlog/1014f622dab4-morph-view-editing.md), and `#c8649c827837` is closed by this pass.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
