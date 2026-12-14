# #995be649093f — Morph layering and z-order

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0058
- **Depends on**: —
- **Blocks**: overlapping-morph UI

## Question

Stacking today is structural: the board plane under the chrome, painter's order as ascending entity-id within a parent (ADR-0058's one-mint-pass discipline makes demo file order the stacking order). Overlapping board morphs have no layer control. What is the model — a stored layer attr the assembly sorts by (the CSS z-index lesson), explicit stacking commands, plane subdivision, or keep painter's order and rule overlap out? Research other systems (CSS z-index, painter's algorithms, z-buffers, scene graphs) before deciding. The narrow escape-hatch sub-question keeps its expected answer: no — the drag ghost is browser-side local feedback, outside the scene.
