# ADR-0164: The style specimen views — `ui.rect.style`, `ui.line.style`, and `ui.text.style` as their own default views

- **Status**: Accepted
- **Date**: 2026-12-12

## Context

The three style schemas were the last stored data the UI could not show. Every other schema family has a presentation — `ui.font` specimens its instances, `bitmap` swatches its bytes, `db.entity` tabulates anything — but a `ui.rect.style`, `ui.line.style`, or `ui.text.style` entity had no view at all: you could look at something wearing a style, never at the style. A style gallery was impossible for the same reason, and every new style entity was minted blind.

The mechanical situation is easy, because all three idents already carry two of the three roles the punning convention (ADR-0093) allows: each is the family **schema** (`db.schema(db.schema())`, with `db.schema.attr` listing the family's attrs) and the primitive's **style-slot attr** (`db.attr.type(family())`, `db.constraint(db.constraint.one())`). The **view** role is the third, exactly `ui.font`'s shape: `db.schema(db.schema())`, `db.schema(db.attr())`, `db.schema(ui.view())`, `ui.view.of`, `ui.view.render`. So none of the four views costs a new ident or a pinned id.

Two constraints bear on the render contracts:

- **Punned views stay minimal and honest.** The four renders are the specimen alone, plus the text specimen's label line (the `ui.font` row precedent). Labels, grids, captions, and twin demonstrations live on the demo board.
- **The flags question is open** (DESIGN.md #23). `font_style` is hardcoded empty in the style shadow — neither the bundled faces nor the protocol express bold or italic — so the text specimen may show face, size, and color, and must not imply a cut that does not exist.

## Decision

1. **Each of the three style schemas is its own default view.** `ui.rect.style`, `ui.line.style`, and `ui.text.style` gain `db.schema(ui.view())`, `ui.view.of(<family>())`, and a `ui.view.render` clause, beside their existing schema and attr roles. Their `db.attr.type` becomes `union(<family>(), map())` — the style slot's inline form (ADR-0163) — so the documented type of the slot states the union.

2. **The render contracts.**

   - **`ui.rect.style`** — the specimen is the subject worn by one `ui.rect` over the whole frame: fill, stroke, pattern, and corner radius read at a glance.
   - **`ui.line.style`** — one horizontal stroke across the frame, wearing the subject. The geometry states the outset rule the primitive already documents (`ui.line`): the painted band is `[y, y + stroke_width)`, so a centered segment sits at `y = (h - stroke_width) / 2`, and the far end **insets by the stroke** (`x = w - stroke_width`) so the whole pen is inside the frame rather than clipping its own end. A subject with no `ui.style.stroke_width` reads 1.0 — the paint path's own default — so the geometry never disagrees with the pixels.
   - **`ui.text.style`** — the shared pangram (ADR-0165) in the subject over a `ui.style.card` backdrop, under a label line carrying the subject's rendered form and the **unwrapped measurement** of that pangram in it (the `ui.font` row's label shape). The backdrop and the label are why a background-colored style stays legible. The sample wraps through `ui.doc.view`'s body-style parameter at the frame's width.
     - **The measure walk is strict**, so a style naming no face or size paints (the renderer's defaults: the app face at 16) but cannot be measured. Rather than throw, the specimen draws that sample **unwrapped** in the subject and labels it `renderer defaults` — the specimen stays total, and the label never invents a number.
     - **The flags deferral is stated in the entry**: `ui.style.font_style`'s representation is open (#23) and the renderer hardcodes empty, so the specimen shows face, size, and color only.

3. **The degrade rule is `db.entity`'s.** A value that does not declare the family schema — a string, an entity of another kind — renders the **empty card** (`ui.style.card` over the frame), never a render failure. The subject check is the schema-membership read (`box` then `db.datom(e, db.schema(), family())`), so a future case of any family works without touching the view.

4. **The registry stamps are all four, and `ui.font`'s omission is fixed.** `ui.view.of(color())` (ADR-0166), `ui.view.of(ui.rect.style())`, `ui.view.of(ui.line.style())`, `ui.view.of(ui.text.style())` all hold. `ui.font` — the family specimen — was the one standard view with no `ui.view.of` datom; that is a **wart, not deliberate unlistedness**: a standard view that the view-as picker would skip is a bug in the registry, and `ui.font.instance` already carried its stamp. One datom on `ui.font`, nothing else in this batch.

## Consequences

- The style schemas are self-presenting, which is what the gallery board (and any future style picker) needs. Rendering tests live in each entry's `test()`; the gallery board is the pixel-exact review surface.
- No screen golden moves: the new home link sits at x 528, off-screen at boot (the ADR-0157 finding), the graphics board page is not a golden, and the only blessed file is the new board's.
- The `union` in each `db.attr.type` is the first place the docs state the style slot's two spellings; a strict reader of the type set now sees the inline form.
- The text specimen's two branches are a real cost: a style without face or size takes a different render path. The alternative — throwing, or fabricating metrics — traded a small branch for a lie.
- The entries' `test()` clauses exercise the **glossary** styles (`ui.style.card`, `ui.style.panel`, `ui.style.background`, `ui.doc.style.*`, and locally minted ones), because the glossary test runner's machine carries no demo data; the `demo.style.*` spellings are covered by the gallery board, whose golden is the pixel-exact pin.
- `ui.font` joins the picker's roster, which is one more view the view-as picker can offer over a `ui.font()` value.
