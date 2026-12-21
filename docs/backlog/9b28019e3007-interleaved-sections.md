# #9b28019e3007 — Interleaved section children

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0054, ADR-0067; the 7.9 paint-order refinement named in ADR-0051; triaged as `docs/workstreams/interleaved-sections.md` with ADRs 0310–0312 reserved
- **Depends on**: —
- **Blocks**: exact painter's order within a section

## Task

Allow primitives after child sections in paint order. Today a section's primitives precede its child sections, and the harness checks that constraint at emission. Interleaving lifts the primitives-precede-sections authoring constraint; the reconciler's diff half owns paint-order refinement. This gives exact painter's order within a section.

## Triage note

The goal is settled; the mechanism was explicitly deferred ("a compositor refinement (7.3's territory)" in `src/emit.rs`, "7.9's paint-order refinement" in ADR-0051). The `interleaved-sections` workstream settles the message shape, the section-path/index contract, and the delta-equivalence rules in ADRs 0310–0312 before code; no demo view is converted here. This item closes when those slices land. The consumers [#9ea9e3f075cb](9ea9e3f075cb-slideshow-polish.md) and [#18125cab0e0a](18125cab0e0a-inner-scrolling-experience.md) stay open downstream.
