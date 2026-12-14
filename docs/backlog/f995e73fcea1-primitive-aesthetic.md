# #f995e73fcea1 — The retrofantastical aesthetic in the rendering primitives

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0090
- **Depends on**: —
- **Blocks**: #a7146c2b48a2, #472ce67e7cc6

## Question

The corner-rounding half is decided (ADR-0090): quantized-ellipse staircases on the logical grid, with hand-tuned per-radius overrides reserved for when a used radius hurts. What remains open is the aesthetic's wider manifestation in the primitives — primitive look beyond corners, dither usage, and chrome treatment. See `docs/browser.md`'s UI Primitives and the `ui.text`/`ui.line`/`ui.rect`/`ui.image` entries.
