# ADR-0166: The color view — `color` as a swatch, and the render that needed no stored style

- **Status**: Accepted
- **Date**: 2026-12-12

## Context

`color` is a value vocabulary: `color.rgba(...)`, `color.transparent()`, or one of the four `color.theme` slot selectors, resolved against the current theme at draw time (ADR-0002). It is also a schema — `db.schema(db.schema())`, with each case entity (`color.tint`, `color.rgba`, …) a member — so it can be a view's subject under the punning convention (ADR-0093).

The gap this view closes is the one that forced ADR-0163. A color could not be shown at a rect **at all**: a `ui.rect`'s style slot named a stored style entity, and a render is a pure read (ADR-0054), so the scene could not mint the style a color would need. Every literal color a demo wanted cost another stored entity — which is also why `ui.style.background` exists for a fill-only style (ADR-0100).

Two more observations at the time of writing:

- The real-render color vocabulary was theme slots only. `Color::Rgba` and `Color::Transparent` carried `#[cfg_attr(not(test), allow(dead_code))]`: `color.rgba` appeared in the demo solely inside theme _definitions_, never as a style's color. A color view is the first producer of a literal RGBA in a real render.
- The naive swatch is invisible in two of its most interesting cases: `color.transparent()` draws nothing, and `color.background()` draws exactly the page. A viewer cannot tell "not there" from "the page".

## Decision

1. **`color` is its own default view.** The entry gains `db.schema(ui.view())`, `ui.view.of(color())`, and a `ui.view.render` clause — the pun's second role, beside the schema.

2. **The render is a swatch: the value as the fill, plus a 1-logical-pixel `color.foreground()` border.** The border is inset (border-box, like every rect stroke), and it is the drawn proof that the morph is there — transparent and backdrop-matching swatches become visible, and the swatch stays legible on any theme. The stated consequence, documented rather than fixed: a 1×1 or 2×2 frame paints the border and no fill, because an inset 1px stroke on a 1px box _is_ the box.

3. **The style is inline, and there is nothing else.** The fill rides the primitive's inline style map (ADR-0163) — `ui.style.fill_color() => value`, `ui.style.stroke_color() => color.foreground()`, `ui.style.stroke_width() => 1.0` — because the value **is** the whole style datum. No entity is minted, nothing is stored, and the swatch is a pure function of the morph's value and size.

4. **A symbolic slot stays symbolic.** `color.tint()` is carried into the resource as the slot, not as the RGBA it currently resolves to, because resolution is the compositor's at draw time (ADR-0002, ADR-0100). A theme switch recolors every swatch with no re-render of the scene; the Rust test pins that the uploaded style's fill is `Color::Tint`, not a resolved triple.

5. **Subject check and degrade.** The subject is a box whose head declares `db.schema(color())` — `db.datom(head, db.schema(), color())` — so a future color case works without touching the view. Anything else (an int, a string, an entity of another family) renders the **empty card** (ADR-0164's rule, `db.entity`'s posture), never a render failure.

6. **The `allow(dead_code)` retires.** The demo's swatch row is `Color::Rgba`'s and `Color::Transparent`'s first real-render consumer, so the attributes come off rather than being kept for a claim that is no longer true.

## Consequences

- A color renders with no stored entity, which is the capability ADR-0163 was decided for; the inline form's first real consumer is also its proof (the twin exhibit computes one from a stored style, ADR-0163, but the swatch is what the vocabulary needed).
- The swatch is deliberately not a picker and not editable: a color value has no stored state, and changing it is changing whatever carries it.
- `color.theme` stays unviewed. A palette wants a four-swatch composite, not a single fill, and its shape (four named slots resolved together) is its own decision when something needs it.
- The gallery board's swatch row is the review surface for the border's worth: transparent, background, the two palette slots a theme distinguishes, a literal RGBA, foreground — left to right, each with its border.
