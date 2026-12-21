# #b0296afe9c8d — Selection ordering and z-order operations

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0313, ADR-0316 (selection closeout deferral)
- **Depends on**: #995be649093f (morph z-order)
- **Blocks**: —

## Question

The selection set is unordered: `ui.screen.selected` is a datom set, marquee hits follow the frame walk's assembled entity order, and the torn-off `ui.selection` snapshot's membership is EAVT order. Selection-level ordering operations — moving a selection to front/back, stepping members in z-order, or exposing a marquee/rank order — wait on the morph z-order model (#995be649093f), which decides whether painter's order is entity order, a stored rank, or another attr. Lean: do not store selection order in the selection entity (the snapshot is a copy; the screen set is a set); any ordering op should be a z-order command fan-out over the selected members once #995be649093f pins the rank vocabulary.
