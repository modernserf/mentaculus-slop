# #3a91096fcdc6 — Palette authoring and swappable rgba8 palettes

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0228 / ADR-0229 (v1 seed content only)
- **Depends on**: —
- **Blocks**: —

## Task

The rgba8 palette view ([ADR-0228](../adr/0228-the-palette-entity-and-grid.md)) ships with one seeded palette (`demo.palette.swatches`) and a stored query; its content is authorable data but v1 offers no editing surface and the editor's launch command always opens the seed. What remains: a palette picker/chooser or morph param naming which palette entity to open (swappability), adding/removing/reordering colors through typed commands, and creating or naming new palette entities (the palette constructor precedent). Keep the names demo-level until a second consumer justifies stdlib promotion, and reuse `demo.palette.cells`/`demo.palette.height` for any edited-palette geometry. Out of scope of the bitmap-editor workstream; no UI built yet.
