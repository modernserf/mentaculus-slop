# ADR-0167: The theme view's render — a card, an identity line, and four slots

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

[ADR-0166](0166-the-color-view.md) gave `color` a swatch view and explicitly left `color.theme` unviewed: a palette wants a four-swatch composite, not a single fill. The ingredients are all landed — [ADR-0093](0093-view-punning.md)'s pun, [ADR-0163](0163-inline-styles.md)'s inline style, the button preset family ([ADR-0102](0102-button-presets.md)), and the four required slot attrs on `color.theme` — so the only question is the composite's render contract.

Two details force a decision rather than a convention:

- Render and drop must agree on where a swatch is. A render that laid out slots one way and a drop clause that hit-tested another would accept a release over paint that is not there; ADR-0142 makes the shared walk an explicit contract.
- The label sits _inside_ a swatch whose fill is one of the theme's four colors. One of those colors _is_ the foreground: a foreground-colored label on the foreground swatch is invisible, so the label needs a contrast rule.

## Decision

**`color.theme` is its own default view: a card carrying the entity's ident in a small headline style, a four-swatch row, and a `use` button.**

1. **The pun.** The `color.theme` entry gains `db.schema(ui.view())`, `ui.view.of(color.theme())`, and a `ui.view.render` clause. Its identity line reads the subject's `db.ident` — the theme's name, not its uuid. A subject that does not declare `db.schema(color.theme())` degrades to the empty card (`db.entity`/ADR-0166's posture): the card rect alone, no identity, no swatches, no button, never a render failure. The entry's `test()` pins both branches and the registry stamp.

2. **The card.** The frame's whole rect carries the `demo.style.card` recipe — background fill, a 2-logical-pixel tone stroke, 6-pixel rounded corners — spelled as an inline style map (ADR-0163): the glossary machine has no demo entities, so the recipe is written once in the view and once in the demo's named style. The card does not resize its frame: a frame shorter than the row simply clips its children at the section's bounds, the ordinary per-morph containment rule (ADR-0054).

3. **The shared geometry is `color.theme.slots(rows, theme)`.** One DB-resident predicate yields the four rows as `[attr, value, label, x, y]` in the brief's order — `bg` (`color.background`), `ti` (`color.tint`), `to` (`color.tone`), `fg` (`color.foreground`) — at x 4, 40, 76, 112 and y 22, each a 32×32 logical-pixel square. Render builds the swatch sections from those rows; the drop clause hit-tests the same rows. The predicate's own `test()` pins the label order and coordinates, so a future geometry edit cannot disconnect hit-testing from paint.

4. **The swatch is a section, not a bare rect.** Each swatch section stamps `ui.section.drag(ui.drag(value, color()))` — the slot's real `color.rgba` value, with `color`'s swatch view as the tear-off presentation (ADR-0141). Its rect's fill is the slot value itself, under a 1-pixel foreground border; the fill stays symbolic at the resource level (ADR-0002), so a theme switch recolors the swatch without a re-render. The two-letter label is a `ui.text` inside the swatch, in `headline.small` — except the foreground swatch's label, whose inline style keeps the face and size but uses `color.background()` as its text color. That is the contrast rule: ink on the three light slots, paper on the foreground slot.

5. **`headline.small` is a text style entity.** It declares `db.schema(ui.text.style())`, sets `ui.style.font_face(font.headline.regular())` at native 1× (`ui.style.font_size(16.0)`) and `ui.style.text_color(color.foreground())`. No face table, no `ui.font` change, no new cut: the brief's "entity db.ident is headline.small" is the label style's name. It sets the identity line, and it is the face and size behind every two-letter label (the foreground label's inline map is that style with its ink inverted).

6. **`use` is a `ui.button.mini` on the identity line.** The preset is applied with a params map at `point(w - 32, 0)`, width 28, tag `"use"`, and `{pointer.down, click}` capture — the mini band's own 18-pixel height, the tag the view's handle clause dispatches on (decided in ADR-0168).

## Consequences

- A palette is presentable without a new face, style slot, or machinery: the composite is one render clause over a shared row walk, and the demo's gallery board is its review surface.
- The two spellings of the card recipe (inline here, named in `demo.style.card`) can drift; the gallery's golden catches a visual drift, and the view's test pins the inline form's attrs.
- A short frame clips the swatch row rather than reflowing it. The gallery's morphs are seeded large enough; a resized morph is the owner's business, exactly as every other view's frame is.
- The foreground label's inverted inline map is a second spelling of `headline.small`'s face and size. Restyling the entity moves the identity line and three labels; the fourth follows only if its face/size are edited too — accepted to keep the contrast rule local and visible.
- No screen golden moves: the gallery board is off-screen at boot and the graphics board is not a golden.

## Amendment (2026-12-16, the theme constructor)

[ADR-0214](0214-the-theme-constructor.md) widens the identity line's read from `db.datom(theme, db.ident(), name)` to `db.label_of(name, theme)` — stored `db.label`, else `db.ident`, else the rendered value — so a slots-only duplicate minted by `demo.morph.new.color.theme` (no `db.ident`, no `db.label`) still renders its swatches instead of failing the render clause. Named themes render byte-identically; the card, geometry, contrast rule, and `use` button are unchanged.
