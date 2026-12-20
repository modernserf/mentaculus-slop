# #d384d594a0c4 — Inspector cells as drag and drop targets, and the value-cell click

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0147 (the cell preset), ADR-0148, ADR-0149 (the pane reflow and cell actions), ADR-0141/0142 (the tear-off and drop machinery); `docs/browser.md`
- **Depends on**: #e7bcceeafbdd (tear-off refinements — the screen-layer landing rule and source-sized spawn the drag-source half lands under), #0bc4de95e55b (the find omnibox — the value picker's roster)
- **Blocks**: —

## Question

Two gesture halves over the inspector morph tier's cells (board, value, view, and the `+` beside it), plus the standing click question. The deep-dive established the machinery facts both halves hang on; what remains is three decisions.

### The machinery facts

- **Drops onto the pane are view-side only — no machinery change.** The tear-off release's containment fold (`tear_release`) already ranks chrome frames above plane frames, carries chrome frames in the table (`board: None`, root-coordinate conversion handled), and runs the deepest frame's view's `ui.view.drop` clause. The pane declines today only because `demo.inspector` carries no clause — ADR-0142's "chrome hosting no drop-carrying views" is current fact, not enforcement. The pane's view gaining a drop clause makes the cells drop targets as a demo/view-side change; the ADR amendment is a record, not a mechanism.
- **Drag sources on the cells need a machinery amendment.** A press on a drag-stamped section is consumed by the tear ("machinery's, consuming, nothing commits at the press"), and the client's tear release explicitly commits no click — "v1 a cell click is nothing (the zero-delta suppression)". Stamping drag on the cells would kill their select-mode clicks, regressing ADR-0186's cells-live-in-both-modes posture. The ADR-0201 two-sibling workaround does not transfer: overlapping siblings mean only the topmost grabs, and the cells must click in _both_ modes (there the browse-click/select-tear split is the desired semantics; here it is not). The enabling fix: **a zero-delta tear release delivers the grabber-addressed click** — the ADR-0251 body release-inside precedent, generalized; the existing consumer is unaffected (the demo table's cells capture nothing), and the doc-links sibling workaround could migrate onto it later.

### Decision 1 — the drop contract (ready to build)

The pane's view gains `ui.view.drop` (`[cmd, morph, pt, value]`, pure, single-solution) hit-testing the fixed tier through the same geometry walk the render uses. Per region: the **value cell** accepts any value and re-points the selection's `ui.morph.value` through a new demo typed command (the `value.editor.submit` retract-carried shape, minus the buffer); the **view cell** accepts a value naming a view entity (a box or ref whose entity carries `ui.view.render`), fits-guarded through `ui.view.fits(view, the selection's value)` — the direct re-point `demo.view.as.apply` minus the picker; the **board cell** accepts a board reference and navigates (the `demo.history.pick` shape minus the menu close, the same-board veto riding); the `+` region and everything else yield zero solutions — the silent decline, which composes with #e7bcceeafbdd's default: the pane is a candidate frame that declined, so the screen-layer spawn does not fire over it and a drop over the pane's dead space cancels (today's behavior over the pane is already decline). No selection: every region declines, mirroring the captureless-disabled cells. Each accept is one stamped transaction, the machinery executing the returned command box. One open facet: a value dropped on the value cell whose current view does not fit — adapt the presentation (re-point to the registry default) or degrade silently like `value.editor.submit` does? Lean: degrade — view adaptation is view-as's gesture, not the drop's.

### Decision 2 — drag sources (gated)

Tearing the value out of the value cell (a copy under the tear policy's view, the pick button's whole-morph lift staying distinct) waits on the zero-delta click-synthesis amendment above, and lands under #e7bcceeafbdd's refinements — a 112×18 cell ghost spawning a source-sized value morph is exactly the spawn-size question that item owns.

### Decision 3 — the click (the consistency question, sharpened)

The consistent reading: each cell's click opens the picker over the domain its content names. Board cell → the history menu (a board picker, marked). View cell → the view picker. Value cell → a **value picker** — whose roster is the omnibox's enumeration of existing values, the find seat's work (#0bc4de95e55b). The asymmetry is not a wart; it is a missing roster whose seat is already reserved two rows above. So the value cell keeps its editor mount until the omnibox lands, and the real decision is the editor's future home when the click re-points: (a) the asymmetry stands permanently (find stays in its own seat, value click = editor forever); (b) the click becomes the value picker and the editor mount moves to a second mini action beside the value cell (the ADR-0186 split-row precedent); (c) the picker itself carries the edit intent (an "edit" row or affordance). Optional refinement for the picker: fits-filter the roster against the selection's current view. Rejected: a "recent values" stopgap roster — derivation cost (the `ui.screen.history` lesson) and recency is not obviously the right ordering.
