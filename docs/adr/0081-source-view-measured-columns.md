# ADR-0081: The source view's measured columns and pretty data

- **Status**: Accepted
- **Date**: 2026-12-05

## Context

ADR-0077 landed `string.render.pretty` but explicitly left `db.entity.view` out — decision 6: "no changes to `db.entity.view` (its variable-height row walk is the natural follow-up this ADR enables but does not decide)." ADR-0079 landed `ui.layout` and left the two-column row walks alone for the opposite reason: "fixed gutter columns are grid-shaped, not flex-shaped," and cramming them into justify/gap would distort both. ADR-0078 stage 3 then landed `font.measure` — the in-language measurement primitive the source view's fixed 96-logical-pixel gutter was openly waiting on (the view's own doc said "measured column widths wait on the measurement primitives' in-language surface").

All three pieces now exist, and the fixed gutter's costs are the ones ADR-0077 named. The ident column is 96 logical pixels wide whether the attrs need 40 (`test()`) or 200 (a long dotted ident) — wasted space on one side, a starved value column on the other. And value cells render flat single-line through `string.render`, so a stored query's definition — the very content the view exists to tabulate — reads truncated past the frame edge. The view's subject is code; the pretty printer's motivating example was the view's own blind spot.

## Decision

**`db.entity.view` adopts the pretty printer and the layout predicate: the ident column measured to the widest attr, the data column the wider of a 96-logical-pixel floor and the morph's remaining width, value cells broken at composite delimiters one body band per line, and the rows stacked by `ui.layout`.**

1. **The ident column is measured, not fixed.** Each row's attr renders through `string.render` (the canonical flat form — attrs are idents, always single-line), `font.measure` measures the rendered ident in `ui.doc.style.body`'s face, and the column width is the max over the rows (a `collect_while` fold before any row is laid — the geometry must be uniform). The ident text sits at `ui.position(4.0, 2.0)` as before; the data column starts one 4-logical-pixel body gutter past the column.

2. **The data column width is `max(96.0, w − v_x − 4.0)`** — the wider of the 96-logical-pixel floor and the morph's remaining width inside the 4-logical-pixel right gutter. The floor is the fixed gutter this layout replaces: the value column never narrows past the plausible minimum the view already carried, so a wide ident squeezes the data column only down to the floor and the frame clips the overflow (the standing clip contract, not a fit-to-container rule).

3. **Value cells render through `string.render.pretty` at the data column's width.** The output splits on newlines and `db.entity.view.data_lines(out, lines, x, w)` — a new glossary entry, the `value.view.lines` mirror with the data column its x — wraps each line in a 14-logical-pixel band sized to the full row width, the `ui.text` at `ui.position(x, 2.0)` in `ui.doc.style.body`. `ui.layout` packs the bands into the row; the row section's height is 14 × lines and its children are `[attr text, line stack]` — the primitive preceding the child section, the authoring constraint honored. Flat-first means a value that fits renders exactly one band: every previously-fitting row keeps its 14-pixel height, only its x moves.

4. **The rows stack through `ui.layout`** under the declared frame extent at gap 0 — the render clause's shape now `value.view`'s verbatim (background rect, one layout stack). `db.entity.view.row_sections` reshapes in place: signature `(secs, rows, w)`, the threaded `y` accumulator retired — the wrap-and-build shape ADR-0079's consumers adopted (each row carries its own size; the positions are readable back off the layout output for hit tests). The walk's two passes are a measure fold and the emit walk, both `collect_while` — no recursion.

5. **The two-column inner row stays a grid.** The ident and data texts are hand-placed inside the row section, not flex children — the columns are orthogonal to the stack axis, and justify/gap have nothing to say about a two-spans-keep-their-own-widths relation. This adopts measurement per view rather than a shared column-guide vocabulary: one consumer demonstrated need for measured columns, not for a second predicate (ADR-0079's own test for introducing one). `db.query.view` and `test.view` keep their fixed gutters until one of them demonstrates the same need.

> **Amendment (2026-12-07, [ADR-0093](0093-view-punning.md)):** the `db.entity.view` named throughout merged into the `db.entity` schema entity itself — a schema entity is its own default view. The measured columns, the pretty data cells, and the row walk (`db.entity.row_sections`, `db.entity.data_lines`) are unchanged.

## Consequences

Glossary-only: the view entry, the walk reshape, and the new `db.entity.view.data_lines` wrapper — no engine, protocol, emitter, reconciler, or compositor changes. The vocabulary ledger: one entry gained, none retired (glossary 476 → 477). `gallery/source.png` re-blessed — the entity form's ident column widens to the specimen's widest attr (`db.attr.type()`) and the completed-box form's long values grow bands — every other golden byte-identical. ADR-0077's decision 6 and ADR-0079's decision 6 are amended for `db.entity.view` specifically; the flat form's canonical standing is untouched (the stored datom value is unchanged, the pretty form presentation-only, canonical-form-equivalent by ADR-0077's contract). The per-render cost gains a measure pass over the attrs and a `font.measure` per row — prototype-priced, the ADR-0054 render-once-per-quiescent-batch discipline unchanged; the metric identity is by construction, the view measuring and painting in the same face the published metrics publish.
