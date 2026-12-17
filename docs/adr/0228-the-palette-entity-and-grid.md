# ADR-0228: The palette entity and the swatch-grid view

- **Status**: Accepted
- **Date**: 2026-12-17

## Context

The rgba8 editor posture needs a color picker, but the standard `ui.picker()` row model cannot show colors: its 14px text bands are labels, not swatches. The palette must be a grid of swatches, launched as a morph (the create/view-as/history menu posture, ADR-0144 decision 4's carve-out for choices that cannot fit the pane). The content must be a stored, authorable entity — a set of `color.rgba` values plus a stored query — so palettes are swappable and extensible on the picker's config model. Demo-level naming (`demo.palette.*`) holds until a second consumer appears (the stdlib promotion rule).

## Decision

**`demo.palette()` is a punned schema-and-view over a palette content entity; the content carries an ordered color list, a stored query yields the rows, and the render paints a four-column grid from one shared cell walk.**

1. **The entity schema.** `demo.palette()` is the schema (`db.schema(db.schema())`, `db.schema.attr_required(demo.palette.colors())`) and the default view (`ui.view.of(demo.palette())`, `db.schema(ui.view())`). The content attr is `demo.palette.colors` (`list.of(color.rgba())`, cardinality one): one datom holding the authored swatch list in grid row-major order. The list attr is chosen over multi-datom `demo.palette.color` members because palette order is meaningful (the grid's layout), the palette is one authored unit, and a reorder/replace is one attr write; the stored query still turns the list into swatch rows for the view and for any future consumer. The seed palette `demo.palette.swatches` holds sixteen opaque colors in four rows (grayscale, warm, green/cyan, cool). Palette editing/authoring is not in v1 ([#3a91096fcdc6](../backlog/3a91096fcdc6-palette-authoring.md)).

2. **The stored query is `demo.palette.query()`** — a `db.query()` entity (`db.shape([demo.palette()])`) with `db.query.rows(row, pal):: db.datom(pal, demo.palette.colors(), colors), list.member(row, colors)`, subject-open so it completes through the existing `ui.picker.query` walk. The view declares two morph params (`ui.view.param` no-default form): `demo.palette.rows` (`db.query()`, the rows config, the picker's config model) and `demo.palette.target` (`ui.morph()`, the editor morph a pick writes). The morph's `ui.morph.value` is the palette content entity; the grid is derived, never a stored list of rows.

3. **The grid geometry is one shared predicate.** `demo.palette.cells(cells, colors)` yields `[color, x, y]` rows row-major, four columns, 24×24 swatches, 4px gaps, 8px padding (pitch 28): x = 8 + (i mod 4) × 28, y = 8 + floor(i / 4) × 28, skipping rows that fail `type.check(color.rgba(), c)`. `demo.palette.height(h, n) = 12 + ceil(n / 4) × 28` computes the mounted frame's height (124px wide, 124px tall for the 16-swatch seed). Both render and the pick handler's hit-test call `cells`, so paint and hit-testing cannot drift (the `color.theme.slots` pattern).

4. **The render.** `ui.view.render` reads `ui.morph.size`, the palette value, and `demo.palette.rows`; completes and runs the rows query through `ui.picker.query` + `db.query.run`; builds the cells; and returns a root section of the frame's size capturing `{pointer.down, click}` under a full-bleed `ui.style.card()` rect, with one captureless swatch section per cell at its `(x, y)` — an inline-style `ui.rect` filled with the literal color under a 1px foreground border. Each swatch section stamps `ui.section.drag() => ui.drag(c, color())`: swatches tear off as real `color.rgba` morphs under the swatch view (the theme-view precedent, nearly free here). No text labels; the grid is the content.

5. **The handler is the pick's first half (ADR-0229).** `ui.view.handle` matches an untagged `ui.event.click(point(px, py))`, re-runs the rows/cells pipeline, finds the cell containing the point (half-open 24×24 rect), reads `demo.palette.target`, builds `cmd = demo.palette.pick(morph, c)` — the pick command carries the palette morph and expands the editor's color write plus the selection return — and runs `ui.picker.run(morph, cmd)`; the successful pick sends `ui.focus(target)`. A click outside every cell is the catch-all no-op; a malformed/non-color row is skipped by `cells`; the palette stays open on no match.

6. **Tests.** `.mnt` test attrs pin: the query's list-member rows in authored order; the cells walk for five colors (four columns, 28px pitch, wrap) and the height formula; the render's root capture set, card + swatch child count, swatch position/size, and tear-off drag bundle `(color, color())`; and the pick writing the editor's declared color, closing the palette (view/value/config retracted), restoring the screen selection to the editor, and leaving no target datom behind.

## Consequences

**Easier:** a palette is data plus a query; the grid reuses the picker's query completion and pick executor without adopting text rows; the shared cell predicate makes hit-testing a pure read; swatches tear off for free; the demo-level namespace keeps standard-vocabulary promotion waiting for a second consumer.

**Harder:** one `list.of(color.rgba())` attr means palette membership is not individually queryable by datom (a future query over "palettes containing color X" would need a list-membership walk or a schema change); the grid has no scroller and clips past the frame; non-color rows are silently skipped; palette authoring remains a follow-up.

**Follow-ups:** palette authoring and swappable palettes ([#3a91096fcdc6](../backlog/3a91096fcdc6-palette-authoring.md)); the workstream's other out-of-scope items remain in [#a6e571bd7d5f](../backlog/a6e571bd7d5f-bitmap-editor-brush-size.md), [#9a259913ecde](../backlog/9a259913ecde-bitmap-editor-brush-pattern.md), [#a9db5b59d14c](../backlog/a9db5b59d14c-bitmap-resize-form.md), [#53ca7e9d13d1](../backlog/53ca7e9d13d1-bitmap-eyedropper.md), and [#f82f7013b200](../backlog/f82f7013b200-bitmap-editor-promotion.md).
