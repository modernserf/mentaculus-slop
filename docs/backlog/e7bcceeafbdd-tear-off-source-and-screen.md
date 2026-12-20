# #e7bcceeafbdd — Tear-off refinements: source-sized ghost and spawn, screen-layer tear-off landing

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/doc-browser.md`; ADR-0141, ADR-0201, ADR-0202
- **Depends on**: —
- **Blocks**: —

## Task

The doc-browser link drag deliberately reuses the existing tear-off machinery unchanged: the ghost spans the stamped link section's bounds, the spawned morph takes that stamped size, and landing follows the existing board/sub-board/drop rules. (ADR-0202 gave the click path screen-level placement; these drag-side refinements remain.) The deferred refinements named by the charter remain:

- **Source-morph-sized ghosts/spawns** — a link fragment's line-height rect is the stamped size today; a larger preview/source-sized spawn (or explicit per-stamp sizing policy) is a tear-off bundle/machinery extension.
- **Screen-layer tear-off** — a tear-off released over screen-parented chrome or outside a board currently follows the existing board resolution/decline rules; spawning at the screen layer is a separate placement rule. The proposed placement policy: the screen layer is the **default landing** — a release over no particular target spawns the morph screen-parented at the release point — while board-layer landings happen only by dropping onto board targets (a sub-board window, or a view whose drop clause accepts); a non-accepting frame still declines rather than spawning.
