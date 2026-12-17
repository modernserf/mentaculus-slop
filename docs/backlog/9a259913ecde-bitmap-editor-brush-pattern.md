# #9a259913ecde — Bitmap editor brush pattern

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0227 (out of scope at triage)
- **Depends on**: #a6e571bd7d5f (brush size footprint)
- **Blocks**: —

## Question

A brush pattern would stamp a `pattern` mask at each stroke cell instead of a flat ink value. The forcing fork is footprint-vs-ink semantics: does a pattern replace the stroke cell (a sprite stamp, set bits paint ink and clear bits leave paper untouched), or does it act as an ink transfer mask over the existing pixels (and if so which `bitmap.blit` mode — copy/or/xor/bic)? The pattern's square size and the stroke's Bresenham walk need a footprint predicate shared with brush size, and the editor would need a pattern picker control. No consumer exists yet; decide together with brush size when a drawing surface needs masks.
