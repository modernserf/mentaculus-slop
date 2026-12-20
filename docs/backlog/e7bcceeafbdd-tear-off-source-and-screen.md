# #e7bcceeafbdd — Tear-off refinements: source-sized ghost and spawn, screen-layer tear-off landing

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/doc-browser.md`; `docs/workstreams/tear-off-landing.md` (the executing workstream); ADR-0141, ADR-0201, ADR-0202
- **Depends on**: —
- **Blocks**: #d384d594a0c4 (its landing-rule facet)

## Task

The doc-browser link drag deliberately reuses the existing tear-off machinery unchanged: the ghost spans the stamped link section's bounds, the spawned morph takes that stamped size, and landing follows the existing board/sub-board/drop rules. (ADR-0202 gave the click path screen-level placement; these drag-side refinements remain.) The refinements, with the placement policy settled at the tear-off-landing triage:

- **Screen-layer landing is the default — boards are no longer a tear-off landing surface.** The no-frame release spawns screen-parented at the ghost's released top-left (root coordinates are screen coordinates, no conversion); board landings happen only through explicit targets (an embed window's structural mount, or a view whose drop clause accepts), decline stays decline (a release over a declining frame — chrome, a plain morph, a non-accepting clause — does not fall through to the screen default), and reaching the presented board is put's job (ADR-0134 — tear, then put). Amends ADR-0142's "release over no frame spawns on the presented board".
- **`ui.morph.spawn`'s parent slot widens** to `ui.morph.parent`'s own union `union(ui.board(), ui.screen(), ui.morph())` (the ADR-0180 create precedent), not a `db.schema.extends` container family (parked in #30e845d3b2a4); the spawn keeps its no-selection posture and the "keeps neither" doc prose is amended.
- **Source-morph-sized ghosts/spawns** — the spawn size becomes policy data with a fallback chain: a view-declared natural tear-off size (the per-(value, view) default, so stamp sites don't repeat it), overridable per stamp (an optional size on the `ui.section.drag` bundle), falling back to the stamped section bounds (today's behavior). The ghost grows to the spawn rect at grab — ADR-0142's honesty line (the ghost's size is the written size) survives; the drag previews the landing.
- **Adoption** — doc links adopt the reading-sized card first (the motivating line-height-sliver case); the other stamps (palette/theme swatches, the color editor swatch, `demo.db.entity.table` cells) adopt the declared size or keep bounds opportunistically in the workstream's demo slice.
