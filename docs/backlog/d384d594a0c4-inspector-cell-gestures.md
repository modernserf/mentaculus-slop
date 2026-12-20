# #d384d594a0c4 — Inspector cells as drag and drop targets, and the value-cell click

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0147 (the cell preset), ADR-0148, ADR-0149 (the pane reflow and cell actions); `docs/browser.md`
- **Depends on**: #e7bcceeafbdd (tear-off refinements — the screen-layer landing rule the drops reuse)
- **Blocks**: —

## Question

Two halves over the inspector morph tier's cells (board, value, view, and the `+` beside it).

The gesture half: the cells become drag and drop targets, reusing the existing tear-off/drop machinery — dropping a torn-off value on the value cell re-points `ui.morph.value` (one stamped transaction, the `demo.view.as.apply` re-point precedent), dropping a view on the view cell re-points the view, dropping a board reference on the board cell navigates; possibly the cells are drag sources too (dragging the value cell tears the value out). Each cell then has both a click and a drop semantics to define.

The open question is the click. Board cell click opens the history menu; view cell click opens the view picker — for consistency, should the value cell's click also open a picker, and a picker of what? Values are not enumerable in general, so a value picker would need a roster (recent values? constructors? named specimens?) or it is not a picker at all; today the click mounts the value's editor (`demo.value.edit`). Decide whether consistency wins (click = pick, with the editor reachable another way) or the asymmetry stands — value click = editor, because there is nothing to enumerate — and whether the answer changes what the click should do once drops exist.
