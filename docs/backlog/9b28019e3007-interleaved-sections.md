# #9b28019e3007 — Interleaved section children

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0054, ADR-0067
- **Depends on**: —
- **Blocks**: exact painter's order within a section

## Task

Allow primitives after child sections in paint order. Today a section's primitives precede its child sections, and the harness checks that constraint at emission. Interleaving lifts the primitives-precede-sections authoring constraint; the reconciler's diff half owns paint-order refinement. This gives exact painter's order within a section.
