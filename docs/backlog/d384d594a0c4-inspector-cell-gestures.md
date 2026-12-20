# #d384d594a0c4 — The inspector interface: the screen/board/morph/view navigator and cell gestures

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0147 (the cell preset), ADR-0148, ADR-0149 (the pane reflow and cell actions), ADR-0141/0142 (the tear-off and drop machinery), ADR-0083/0085/0186/0187; the abandoned first pass of the `cell-gestures` workstream; the triage discussion superseding it; `docs/browser.md`
- **Depends on**: the `inspector-nav` workstream; the picker roster's overflow handling at home density rides the `morph-scroll` workstream's ADR-0279 picker-roster slice (or the ADR-approved alternative)
- **Blocks**: —

## Task

The inspector's fixed tier becomes the one **navigator for the presentation hierarchy** — screen → board → morph → view — with each level a picker bound to one state atom, and mutation on explicit controls rather than on the pickers. The rejected `cell-gestures` first pass re-pointed `ui.morph.value` from a value picker; this model separates navigation from mutation: pickers choose what is presented/selected, `edit` and `+` are the routes to modifying the selected morph's contents.

### Ruled at triage

- **The row order is the contract.** Mode toggle; screen picker row; board picker row; back/home/forward; new/find/undo; rule; value picker + `edit`; put/copy/close; view picker + `+`; extension below. Exact coordinates, widths, bands, and rules are decided in the workstream's layout ADR.
- **Screen is a real tier.** The screen row is a picker over screens; the active screen is stored in the database as a presence marker attr (`db.constraint.one` + `db.constraint.unique`, value the attr's own 0-item box, so at most one entity carries it). Absent means `ui.screen.root`. Switching is one stamped transaction carrying the retract/assert swap (same-transaction swap is allowed by `check_constraint_unique`); the driver reads the marker per assembly, keeping `set_presented` as the test/golden override. Per-screen state (board, selection, mode, history, origin, theme, hidden layers) rides along because it already lives on the screen entity. Each screen owns its chrome morph; screen creation is out of scope.
- **Board stays history for now.** The board row keeps ADR-0150's history menu; back/home/forward are unchanged. An all-boards roster is deferred to its own backlog item.
- **Value cell = morph picker, not an editor.** Its click opens a picker over the **selectable morphs** — everything selectable in select mode: screen-parented morphs, the presented board's morphs, and (recursively) morphs of boards actually embedded under `ui.board` — excluding `ui.view.palette`-skipped views and cycle-degraded embeds. A pick runs `ui.screen.select` (the selection moves); it never changes the selected morph's `ui.morph.value`. The field displays the selected morph's value (`string.render`) as today.
- **`edit` and `view +` are explicit content routes.** `edit` edits the selected morph entity (its attrs, `ui.morph.value` included — `demo.morph.edit`'s `db.entity.editor` target). `view +` stays ADR-0187's add-presentation: a new morph with the same value under the chosen view; choosing an editor view is one workflow among many, not a special case. No editor detection or value-entity editor branch remains: `demo.value.edit` and its dispatch clause retire.
- **View cell unchanged.** The view cell still re-points the selected morph's view (ADR-0172) and `+` still adds a presentation over the same value (ADR-0187).
- **Drag/drop stays in scope as the cells' second gesture.** ADR-0273's zero-delta tear click is landed, and drops onto the pane remain view-side (`ui.view.drop`); the per-cell drag payloads and per-region accept commands are decided in an ADR. Drops do not re-enter the rejected value-repoint model unless the ADR explicitly rules otherwise.
- **Mode-free activeness holds.** Controls are active by state/selection, never mode; damaged selections stay enabled and no-op one read deep; the empty state is painted by the cells/controls themselves (the ADR-0085/0148 posture). The find seat stays reserved/captureless-disabled (#0bc4de95e55b).

### Still open (workstream ADRs)

- **Screen tier:** active attr/command naming; screen roster membership (stamp `db.schema(ui.screen())` on real screens, or another marker); zero-marker fallback and malformed multi-marker posture; the driver read seam and its browser/wasm consequences; screen row content; chrome-per-screen behavior when a screen has no inspector morph; whether `activate` normalizes the marker.
- **Layout and visual grammar:** selector vs action chrome (chevron selectors vs rounded buttons; bundled-face glyph availability); field/button widths and the value+edit split; labels (`edit` vs `edit morph`, label-is-tag keying); rules/gaps; whether the fixed 190 pane holds (both layouts are eight rows) and the extension origin/fit; chrome seeds; all pinned coordinates, tests, and screen goldens.
- **Morph picker roster:** the exact closure walk and order (screen chrome vs board vs embed grouping), row labeling (the ADR-0257 window-bar label walk versus value rendering), duplicate disambiguation, whether the inspector lists itself, current-row marking and no-selection rows, the standard-picker config/mount/pick semantics, and overflow density (home has ~30+ morphs) — coordinated with the `morph-scroll` picker scrolling or the approved alternative.
- **Drag/drop contracts:** which cells stamp `ui.section.drag` and what each drags (screen/morph/value/view references); each region's drop accept command (navigation/selection/re-point versus mutation); the pane's `ui.view.drop` clause and region geometry; decline over dead space and composition with screen landing; zero-delta click coexistence; undo/audit stamps.

### Superseded from the abandoned first pass

The value picker that re-pointed `ui.morph.value`, the value-cell input model, the editor-ness marker and subject-editor add-product amendment, and the find seat's flat-roster dispatch are not carried forward. The landed zero-delta tear click (ADR-0273) and the view-side drop observation remain; the pane drop clause and per-region commands are re-derived under the new model.
