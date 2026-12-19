# ADR-0257: The window bar label — a layered name walk

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0250 decision 1 reads the window-bar label from the morph's `db.doc` (structured docs flattened to their text), falling back to the presenting view's `db.ident`. ADR-0255 changed what `db.doc` on a morph means: captions are now stored as `db.doc` on their subject, rendered by a sibling `db.doc.view` morph. A select-mode bar therefore carries paragraph prose instead of a title, and through the fit rule (`window_label`/`bar_section` in `src/runtime.rs`) every animation-board specimen's bar is omitted outright because its caption prose cannot fit the 32-pixel bar. The title no longer names the window it moves.

The forces: the bar must name the presented entity as briefly and specifically as the display vocabulary can, without inventing a new stored name; `db.label` is the universal optional display name and `db.label_of` is its established display walk; and the fit rule, read-only posture, and 4px lead pad all stand.

## Decision

1. **The bar label is a layered name walk.** `window_label` reads, in order: the morph's `db.label`; the value entity's `db.label_of` — its `db.label`, else its registered `db.ident` — excluding `db.label_of`'s rendered-value fallback, because a bar never carries a rendered value; the presenting view's registered `db.ident`; and finally the view entity's uuid. `db.doc` leaves the walk entirely. The value entity is read through `db.entity`'s subject rule: a 0-item box (an entity ref) names that entity itself, a completed box names its head entity, and a non-box value is out of contract and skips straight to the view-ident layer.

2. **The fit rule stands.** `bar_section` measures the resolved label in the active bar-label style and emits the machinery text op only when the label plus its 4px lead pad fits the bar width; a label that does not fit is omitted outright, with no ellipsis and no truncation. An empty label emits no text op.

3. **Why this order.** A morph's own `db.label` is the most specific name an author can give the window (`looping sprite`, `live`, a link's label). A morph without one but presenting an entity is named by that entity's display name — a caption morph rendering a board's doc titles the board's `db.label` (`text`), while a morph over an unlabeled entity reads its registered ident. A morph presenting a non-entity value or an unregistered entity falls to its view's ident (`demo.inspector`) and then the view uuid, matching ADR-0250's last-resort shape. The expected demo outcomes: the screen golden's chrome bar stays `demo.inspector` (no `db.label`, string value, view ident); caption morphs title `text` (the board's `db.label`); animation and REPL specimen morphs title their own labels (`looping sprite`, `live`); home's link buttons title their labels instead of `db.command`.

4. **Copies carry the title only when the label was copied.** `demo.morph.copy` re-asserts every datom of the source except `ui.morph.position` and `ui.morph.parent`, so a source `db.label` rides the copy and the copy's bar shows it. `db.ident` is deliberately not copied (a name is identity, not content): an unlabeled copy titles by the value entity's label/ident or the view's ident, never by the source morph's ident.

5. **`Ids` and test pins.** `Ids` gains the resolved `db.label` attr beside `db.morph_value`/`db.morph_view`. `window_bar_label_fits_or_is_omitted` is re-pinned to the new walk — morph label precedence, value-entity `db.label` then registered `db.ident`, completed-box head, non-box skip, `db.doc` ignored, view-ident fallback, uuid fallback, and omission on a narrow bar — and the demo acceptance outcomes are pinned in the demo boot suite and by the screen golden staying byte-identical. The bar/ring geometry rows of the differential corpus do not carry label ops and stay unchanged.

6. **Amendments.** ADR-0250 decision 1's label-source sentence is amended: the label reads the layered walk above, not `db.doc`; the fit rule, styles, and geometry stand. `docs/browser.md`'s window-chrome and pure-local paragraphs and `mnt/stdlib/ui.mnt`'s bar-label style docs are synced to the new source.

## Consequences

**Easier**: a window's bar names the thing the window presents in every demo posture — chrome, captioned boards, specimens, and link buttons — with zero view code and no new stored vocabulary; caption prose can live on its subject without flooding or omitting the bar.

**Harder**: the label depends on render-time entity reads (`db.label`, `db.ident`, and the value's box head) rather than one attr, so a morph with no label and a non-entity value falls back to its view ident; authors who want a specific title must set `db.label`, which is the label convention ADR-0255 already established.

**Follow-up work**: label editing remains [#0121594caf87](../backlog/0121594caf87-label-disambiguation-and-editing.md); the window-chrome remainder (close box, z-order, hover cursors) remains [#1ae114b06ae4](../backlog/1ae114b06ae4-window-chrome-remainder.md). Neither is reopened by this record.
