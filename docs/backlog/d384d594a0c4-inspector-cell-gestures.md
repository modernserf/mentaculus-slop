# #d384d594a0c4 — Inspector cells: board/view selects, the value input, and drag/drop

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0147 (the cell preset), ADR-0148, ADR-0149 (the pane reflow and cell actions), ADR-0141/0142 (the tear-off and drop machinery); the abandoned first pass of the `cell-gestures` workstream; `docs/browser.md`
- **Depends on**: #789314146e4e (the editable entity table's select-versus-input vocabulary and buffered edit state; retry after it lands)
- **Blocks**: —

## Question

The inspector's morph-tier cells are click-only glass in a system with a general tear-off/drop machinery. The `cell-gestures` first pass implemented a design where the value cell's click opened a value picker; that interaction model was rejected and the workstream abandoned. The insight that rejected it comes from the editable entity table (#789314146e4e): the **board and view cells should be selects/dropdowns**, while the **value cell should be an input**. What does each cell's click, edit, drag, and drop contract become under that model, and which pieces of the first pass survive?

### What landed from the first pass

- **The zero-delta tear click (ADR-0273).** A zero-delta tear release delivers the grabber-addressed `ui.event.click` when the grabber captures `ui.event.click`; a captureless stamped section still commits nothing. The machinery half of the aborted work landed independently and lets a clickable cell also be a drag source ([ADR-0273](../adr/0273-the-zero-delta-tear-click.md), amending ADR-0141).
- **Drops onto the pane remain view-side only.** The release fold already ranks chrome frames above planes and runs the deepest frame's view's `ui.view.drop` clause; `demo.inspector` carries no clause today. Drops onto the pane need no machinery change, only a view clause and per-region commands.

### The revised lean (to decide at the retry's triage)

- **Board cell = select.** Click opens the board picker/history menu; a pick changes the presented board.
- **View cell = select.** Click opens the view-as picker; a pick replaces the selection's view (and `+` keeps the add intent, [ADR-0187](../adr/0187-view-as-to-add.md)).
- **Value cell = input.** Click places a caret and typing edits the value (the expression round-trip, `string.parse.value`), not a value picker. Where its edit state lives (a morph-level draft vs. the presenting morph's value), how Commit/Reset reach it (the view's inspector extension section is the standard Commit/Reset home, [ADR-0248](../adr/0248-the-string-editor.md)), and type-checking/error display are open.
- **Drag/drop.** Cells may still accept drops and be drag sources (the zero-delta click removes the click conflict); per-region accept contracts need re-ruling against the select/input model.
- **Superseded from the first pass.** The value-picker roster click (`demo.morph.value.open`/`demo.value.apply`), the editor-path subject amendment (`+` pick mounts a subject editor), and the find seat's flat-roster dispatch are not landed and are not assumed here. The `db.query.limit` picker cap and the pane drop clause may be reusable where they still fit. Search and broader value enumeration remain [#0bc4de95e55b](0bc4de95e55b-find-omnibox.md)'s task; scrolling remains [#18125cab0e0a](18125cab0e0a-inner-scrolling-experience.md).

### Open facets for the retry

- The visual language distinguishing a select cell (board/view) from an input cell (value), consistent with the entity table's attr-select/value-input distinction (#789314146e4e).
- Whether cell edits share the entity table's whole-draft Commit/Reset model or each editor commits on its own; reachability when chrome is hidden waits on shortcut systematization (no new keyboard chords).
- The per-region drop accept commands and whether cell drag sources are value-only or apply to the select cells too.
- What the panel geometry/goldens change (the first pass did not move them; the select/input chrome may).
