# ADR-0270: The view-param inspector pass — the adjustable contract, the inventory, and the excluded families

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

Views declare their morph-side params as `ui.view.param` datoms ([ADR-0080](0080-declared-morph-params.md)) and mount their own editor below the inspector ladder through `ui.view.inspector` / `ui.view.inspector_handle` ([ADR-0144](0144-the-view-inspector-clause.md), [ADR-0145](0145-the-pane-extension.md)), with the post-commit fit pass sizing the pane from the measured section extent ([ADR-0261](0261-the-post-commit-fit-pass.md), [ADR-0262](0262-the-depth-fit-geometry.md)). Coverage was uneven: `db.command` had its label field and style picker ([ADR-0146](0146-the-db-command-editor.md)), `demo.editor.bitmap` its encoding-derived controls ([ADR-0227](0227-bitmap-editor-params-and-controls.md)), `demo.match3` its tileset picker, and `string.editor` its Commit/Reset buttons — while the plain `bitmap` and `pattern` views declared `bitmap.scale()` / `pattern.scale()` with no surface, `db.doc.view` declared its three style params for every topic doc and caption with no picker, and `db.query` declared `limit` with no stepper. The charter (`docs/workstreams/param-inspector.md`, backlog `#c8649c827837`) asked for one pass deciding, per declaring view, which params are user-adjustable presentation and landing the surfaces; machinery-owned and view-internal declarations stay out by contract, not oversight.

## Decision

**The pass is a per-view decision plus landing, recorded in this record and [ADR-0271](0271-standard-view-param-inspector-sections.md); the adjustable contract qualifies a declaration, and everything else is excluded by a stated family.**

### The adjustable contract

A declared param earns an inspector surface when it is:

- **presentation-affecting** — changing it changes the view's rendered tree (a zoom, a style, a layout width), never merely its stored state or plumbing;
- **typed** — the declaration carries its type through the attr's `db.attr.type` (the value space is the attr's, not an opaque blob);
- **defaultable or behaviorally absent** — absence renders the declared constant default or a documented behavioral absence that the surface can display and restore;
- **gesture-shaped** — a single discrete gesture maps to one stamped, declaration-guarded typed command (`ui.view.param.set`, and for a no-default param `ui.view.param.unset` where restoration is needed), never a streaming per-move commit.

The ADR-0146 editor and ADR-0227 panel are the worked precedents the contract generalizes: a view's section is its own code, the declaration is the gate, and undo/audit ride the command stamp unchanged.

### The inventory

- **`bitmap`** — `bitmap.scale()` is adjustable: the declared integer zoom, constant default 1, range 1..32 on the bitmap editor's halving/doubling step walk. A zoom section mounts with `-`/`+` mini steppers (tags `zoom out` / `zoom in`) and a readout; each click expands one `ui.view.param.set(morph, bitmap.scale(), next)`.
- **`pattern`** — `pattern.scale()` is adjustable on the same terms (constant default 1, range 1..32, halving/doubling walk, the same zoom section tags). `demo.editor.pattern` declares the same attr with its working default 8 and gains the same zoom section.
- **`db.doc.view`** — all three style params are adjustable: `db.doc.view.card.style()` (default `ui.style.card()`), `db.doc.view.heading.style()` (default `ui.doc.style.heading()`), and `db.doc.view.body.style()` (default `ui.doc.style.body()`). Each gets a row-table style picker over a curated, disjoint roster: card `[ui.style.card, ui.style.panel]`; heading `[ui.doc.style.heading, ui.doc.style.caption]`; body `[ui.doc.style.body, ui.doc.style.code, ui.doc.style.link]`. A row click resolves the full ident tag to its slot's attr and expands `ui.view.param.set`; the default renders are byte-identical.
- **`db.query`** — `db.query.limit()` is adjustable: a numeric stepper over the int limit, floor 1, step 1, absence displayed as `all`; `+` starts a bound at 1, `-` is disabled at 1 or while absent, and an `all` action clears the attr back to behavioral unbounded through `ui.view.param.unset(morph, db.query.limit())`. `db.query.filter()` and `db.query.select()` **stay out** by contract: they take predicate clauses and command boxes — query authoring belongs to the stored-query editor ([#8b865df6910d](../backlog/8b865df6910d-db-query-editor.md)); the inspector does not become a clause editor.
- **`db.command`** — unchanged; its `db.label` and `db.command.button_style` surfaces already land from ADR-0146.
- **`demo.editor.bitmap`** — unchanged; its four params already have the ADR-0227 section.
- **`demo.match3`** — unchanged; its `demo.match3.tileset()` already has the tileset picker section.
- **`demo.db.entity.table`** — `demo.db.entity.table.column()` is adjustable: a numeric stepper over the float attr-column width, step ±10 logical pixels, floor 40, cap 200, displaying the integer floor; each click expands one `ui.view.param.set`.
- **`demo.editor.pattern`** — `pattern.scale()` is adjustable (inherits the standard pattern zoom section, default 8).

### Excluded by contract

- **Edit-state families** — `*.buffer`, `.caret`, `.anchor`, `.error`, `.focus`, `.rows`, and `string.editor.scroll` / `.column`: view-internal state, the ADR-0082/0248 edit model. `string.editor` already owns its Commit/Reset inspector actions; `value.editor`, `db.entity.editor`, and `color.editor` declare only this family and mount no param section.
- **Machinery-owned geometry** — `ui.board.viewport()` (`ui.board`): scroll state the assembly owns and commits per gesture, not a user-tuned presentation param.
- **Picker configuration** — `ui.picker.rows()`, `.select()`, `.label()`, `.mark()`: mounted by opening commands and configured per morph as picker machinery, not user-tuned in a section.
- **Form content and state** — `demo.form.bitmap` and `demo.form.pattern` declare their own authored field values (`width`, `height`, `encoding`) plus `focus`/`error`. The form controls already edit the authored content; the declarations are the form's subject state, not presentation params of a morph's view.
- **Palette configuration and plumbing** — `demo.palette.rows()` is a rows-query config and `demo.palette.target()` is the editor morph plumbing for the pick; neither is a user-tuned presentation param.
- **Slideshow state** — `demo.slideshow.*` declares no `ui.view.param` at all; its `slides`/`cursor` attrs are authored show data and present state, not view params. Nothing to surface.

### Boundaries and stance

- **Query authoring boundary** — the `db.query` limit stepper is presentation narrowing; filter/select authoring stays with the stored-query editor (#8b865df6910d), noted in that item.
- **Morph-tier fields untouched** — in-palette value/view/geometry re-pointing fields remain [#1014f622dab4](../backlog/1014f622dab4-morph-view-editing.md); this pass is the per-view param sections under the inspector ladder's fixed tier.
- **No new component vocabulary** — the sections compose the existing presets and trees: `ui.button.mini` steppers, `ui.style.panel` cards on the pane's 12..124 grid, and the ADR-0146 row-table picker pattern. The slider ([ADR-0176](0176-the-slider-and-the-slide-gesture.md)) stays for continuous domains; these values are discrete. No shared stepper component or generic field abstraction is minted: the zoom walk is duplicated as small per-attr helpers (`bitmap.scale.down`/`.up`, `pattern.scale.down`/`.up`, with the demo bitmap editor keeping its existing pair) because the duplication is a handful of lines and the ADR finds it tolerable; the table width stepper is the same two-line shape.
- **One new command** — `ui.view.param.unset(morph, attr)` is the retract sibling of `ui.view.param.set`, with the same view/view-param declaration guard and command shape, added because a no-default behavioral param (`db.query.limit`) cannot be returned to its absence through a value-setting command.

## Consequences

**Easier:** the declaring standard views' user-facing presentation params are adjustable on the glass, each write is one stamped, undoable, declaration-guarded transaction, and the inspector fit pass absorbs every new section without machinery changes. The contract gives future param declarations a stated test for whether they warrant a section, and excluded families stop being ambiguous omissions.

**Harder:** the doc-browser style pickers rely on curated rosters, so adding a new doc style to a picker is a roster edit (the param itself still accepts any style through the declaration); the section geometry is authored in clause code and pinned by tests; `ui.view.param.unset` permanently widens the param write vocabulary (with the same declaration-only gate as set).

**Follow-up work:** query authoring stays [#8b865df6910d](../backlog/8b865df6910d-db-query-editor.md), morph view editing [#1014f622dab4](../backlog/1014f622dab4-morph-view-editing.md); `#c8649c827837` closes with this pass — no untracked remainder.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
