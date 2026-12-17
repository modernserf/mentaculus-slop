# ADR-0216: The pattern view — a tile-specimen card, the declared zoom, the shared tiling, and the pinned packing

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

`pattern` is a 1-bit mask over a square grid, stored as `pattern.size` and `pattern.data` and referenced by id from `ui.style.fill_pattern` / `ui.style.stroke_pattern` (ADR-0002). It is also a schema — `db.schema(db.schema())`, the same shape `bitmap` has — so it can be a view's subject under the default-view punning convention (ADR-0093). Until now it was inert as a view: a pattern could be seen only inside another view's fill.

Two facts about the current code made the view's design concrete. The raster already tiles patterns: `src/render/scene.rs`'s `Pattern` packs row-major, top-left origin, rows padded to whole bytes, MSB-first — byte-for-byte the classic Mac convention for the 8×8 case — and `src/reconcile.rs` uploads the mask by id. The family doc still said the packing order was deferred, a drift the view record closes: the editor and constructor slices build on a stated contract, not a provisional one.

The precedents this view copies: `color()` is the punned value view (ADR-0166) with a one-parameter interface (`bitmap.scale`, ADR-0075's zoom param) and the empty-card degrade; `color.theme.slots` and `color.editor.layout` are shared geometry clauses rendered and tested through one predicate (ADR-0167/0177).

## Decision

1. **`pattern` is its own default view.** The entry gains `db.schema(ui.view())`, `ui.view.of(pattern())`, and a `ui.view.render` clause. It captures nothing and has no `ui.view.handle` — read-only and event-transparent, the standard-view posture.

2. **The render is a tile-specimen card.** A full-frame `ui.style.card()` rect under the content; a 4-pixel inset tile field above a 14-logical-pixel caption line in the body face at `(4, h - 18)`, carrying `W×H`. The mask's ink cells draw as `ui.rect` primitives in `color.foreground()` over the card — background bits let the card show through — at the integer zoom `pattern.scale` (each mask bit is `scale × scale` logical pixels, clipped at the field's right and bottom edges). The field is `(w - 8) × (h - 24)`; too-small frames and a zoom or size that cannot tile fall through to the empty card.

3. **The zoom is the declared param `pattern.scale`, type int, constant default 1.** Declared on `pattern()` via `ui.view.param`, read through `ui.view.param.of` in the render and overridable as morph extra data — the `bitmap.scale` precedent. The demo tile editor declares its own working default on its view.

4. **One shared geometry clause — `pattern.view.tiles(out, n, data, aw, ah, s)`.** It decodes the mask bits from `data` (using the pinned packing via `bytes.at` and `int.*`), computes the tiled ink-cell rects `[x, y, cw, ch]` for an `aw × ah` field at zoom `s`, and clips the right/bottom edge cells. The render maps the rects to `ui.rect` primitives and the entry's test pins the predicate directly (`2×2` mask `$80_00`, field `8×4`, zoom 2 → `[[0,0,2,2],[4,0,2,2]]`), so paint and test share the arithmetic.

5. **Square grids only, degrade to empty card.** The render matches `pattern.size(p, bitmap.size(n, n))` with the same `n` in both slots; a non-square size, a missing/malformed entity, or a non-pattern value renders the empty card (`ui.style.card()` over the whole frame) rather than stretching or failing. The subject check is `db.datom(p, db.schema(), pattern())` on the value's box head, the `color` view's posture.

6. **The packing doc is pinned.** `pattern`'s glossary doc replaces the deferred sentence with the row-major, top-left, whole-byte-padded, MSB-first contract (bit 1 = ink, `pattern.data` exactly `stride × size` bytes), and the view's spec names it. `docs/stdlib.md`'s note that packing was a separate rider updates to cite the record.

7. **The review surface is the graphics board.** A `demo.morph.graphics.pattern` specimen (value `demo.pattern.gray50()`, view `pattern()`, `pattern.scale(4)`, 80×80) joins `demo.board.graphics` beside the shape and bitmap specimens, carrying its own golden `docs/screenshots/demo.morph.graphics.pattern.png`. The board is off-screen at boot, so every pre-existing golden stays byte-identical.

## Consequences

- A pattern is now presentable wherever a morph's view is `pattern()`, with no stored style or helper entity; the view's arithmetic is scale-driven in-language and uses the raster's existing fill contract unchanged.
- The tiling uses one `ui.rect` per visible ink cell, so a large zoom/field combination can emit many primitives; the specimen's declared zoom 4 and 80×80 frame keep the golden compact, and a future raster-side pattern zoom would let the view collapse to one fill rect without changing the specimen or the API.
- The view does not edit: the bit-level editor is the next slice (`demo.editor.pattern` in the demo layer, the `demo.editor.bitmap` precedent), and `pattern.get`/`pattern.set`/`pattern.fill` are that slice's vocabulary.
- The pinned packing is now stated where consumers look first; the raster's "provisional" comments can cite ADR-0216 instead of deferring.

## Doc sync landed with this record

`docs/glossary.mnt`: the `pattern` entry's view clause, params, doc, and tests; `pattern.scale` and `pattern.view.tiles`; `docs/demo.mnt`: the graphics-board specimen and its golden; `docs/browser.md`: the pattern family's view prose; `docs/stdlib.md`: the packing rider line; `docs/DESIGN.md`: the ADR index row; the rest of the workstream's slices are gated on human review of this one.
