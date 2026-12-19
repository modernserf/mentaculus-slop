# #cfa020ef6d80 — The inspector pane's post-commit fit pass

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/inspector-fit.md` (charter); ADR-0145 (the height-mechanism question deferred to the redesign slice); the ADR lands in the inspector-fit workstream's reserved range
- **Depends on**: —
- **Blocks**: —

## Task

The inspector's frame height is a seed-time constant (136×318: fixed pane 190 + EXT 128, ADR-0145/0148) that nothing writes at runtime: taller sections clip at the extension mount, and shorter ones leave an unpainted band the pane holds over board content below it. The decided mechanism is the **post-commit fit pass**: after every committed batch, machinery invokes a fit walk in-language (the `ment_layer_toggle` machinery-executes-vocabulary seam) that reads the presenting screen's inspector morph and its selection, invokes the selected view's `ui.view.inspector` clause (pure, first-solution, deterministic), measures the section tree's bottom-most extent, and stamps `ui.morph.size` only when it differs (no-op suppression). One seam for every write point — ADR-0145's select-gesture staleness disqualifier dissolves; the selection-funnel alternative is not built. The fit is derived, never declared: no `ui.view.inspector_height` attr (the bitmap editor's encoding-conditional section proves a per-view constant wrong). Frame height is floored at the fixed pane alone (no selection or no clause — the unpainted band retires) and capped at the viewport budget (overrun still clips).

What remains: the ADRs (trigger seam, measure definition and home, floor/cap/clamp, ordering and termination), the measure helper and fit command with tests, the machinery/driver hook, the seed retirement, the pinned-test and golden churn, and the docs sweep. Tracked debt: a fit that changes something stamps a second transaction after the gesture's — one gesture, two undo steps — until #0f6ca5b1ed9e (undo effect grouping) lands. The fixed-pane shrink and the mid-slot question are deliberately out of scope (#11420cbb9e00).
