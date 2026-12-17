# ADR-0002: Color Values, Theme Slots, and Bitmask Patterns

- **Status**: Accepted (note: `color`'s `db.schema(shape())` membership and the bare `shape` schema were later superseded by the `db.shape` attr — see [ADR-0003](0003-type-expressions.md))
- **Date**: 2026-09-20

## Context

Open questions #24 (dash/stroke pattern) and #25 (color representation) in [DESIGN.md](../DESIGN.md) blocked concrete work on UI styling entities. Constraints bearing on the decision:

- The environment's aesthetic is deliberately **chunky, logical-pixel retro** (see `ui.position`); classic Mac QuickDraw conventions are a natural reference — 1-bit pen/halftone patterns and palette-indexed colors.
- All state lives in the EAVT database; style entities (`ui.text.style`, `ui.line.style`, `ui.rect.style`) are shared, referenced by id, and their color attrs are typed `color()`.
- `color` is declared with `db.schema(shape())`: instances are structured box values.
- Themes must let a whole UI be recolored without rewriting every style entity, and per the system's entity model they should be first-class database values rather than a special mechanism.

Two forks were resolved by operator ruling:

1. **Theme referencing**: UI style color attrs reference theme colors **symbolically** — the theme's slot values themselves are legal `color` values, resolved against the current theme at draw time (echoing classic Mac palette-index conventions).
2. **Pattern representation**: a pattern is a **1-bit mask over a variable-size square grid** of logical pixels, stored as `bytes()` — not a fixed 8×8 structure and not a list of dash lengths.

## Decision

**Color representation** (resolves #25). The `color` type is the union:

- `color.rgba(r, g, b, a)` — three `int()` channels (0–255) plus `float()` alpha (0.0–1.0); `color.rgba(255,255,255,1.0)` is white;
- `color.transparent()` — a distinct color value meaning "not rendered" (e.g. a rect with no visible fill);
- the four **theme slot** values `color.background()`, `color.foreground()`, `color.tint()`, `color.tone()` — each is itself a `color` value (see below).

`color` declares `db.schema(db.schema())`: it is the parent schema for color values, with instances `color.rgba(...)` and `color.transparent()` declaring `db.schema(color())`.

**Themes.** `color.theme` is an entity with four attrs — `color.background()`, `color.tint()`, `color.tone()`, `color.foreground()` — each typed `color.rgba()`: a theme must define its slots in terms of real colors, not other theme slots (no slot→slot nesting). A typical light theme: background white, tint yellow, tone indigo, foreground black.

**Symbolic slots.** The four slot entities serve double duty: they are schema attrs of `color.theme` (typed `color.rgba()`) _and_ they are `color` values legal anywhere a `color` is expected. UI color style attrs (`ui.style.stroke_color`, `ui.style.fill_color`, `ui.style.text_color`) are typed `color()`, so they admit all six color forms — but in practice they usually hold a symbolic slot selector. The renderer resolves slot selectors against the current theme at draw time, so switching the global theme recolors everything without rewriting style entities.

**Patterns** (resolves the bitmask half of #24). A `pattern` is a 1-bit mask over a variable-size square grid of logical pixels: a structured entity with a `pattern.size` attr (width and height, in logical pixels) and a `pattern.data` attr (the bytes holding the mask bits) — it declares `db.schema(db.schema())` with those two attrs. Patterns are shared entities referenced by id, usable both as stroke pattern and as fill pattern. Classic Mac patterns are the 8×8 special case. `ui.style.stroke_pattern` and `ui.style.fill_pattern` are typed `pattern()`.

**Dash-style** stays open: the bitmask pattern is a halftone/pen concept, not dash lengths. Whether a separate dash-length mechanism is needed remains question #24 (narrowed).

## Consequences

- Style color attrs admit `color | color theme slot`; renderers need a **current-theme context** to resolve slot selectors at draw time. How the active theme is chosen globally is a new open question (#28, owned by `browser.md`).
- Themes cannot cascade — slots must be `color.rgba` values; a theme referencing another theme's slots is invalid.
- ~~Bit patterns' byte packing is deferred~~ — superseded by [ADR-0216](0216-the-pattern-view.md): the packing is pinned row-major, top-left origin, whole-byte-padded rows, MSB-first, bit 1 = ink; the concrete `bytes` literal syntax landed via ADR-0027.
- Dash-length styling has no representation yet; question #24 remains open in narrowed form.
- If theme switching is later implemented per-element rather than globally, the draw-time resolution rule will need revisiting.
