# #6df006a61586 — Move the entity editor's action bar into inspector controls

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/workstreams/multiline-text.md`; ADR-0082, ADR-0144, ADR-0146, ADR-0103
- **Depends on**: #789314146e4e (the editable entity table consolidation — this item's bar question folds into that redesign's Commit/Reset-in-inspector facet)
- **Blocks**: —

## Question

`string.editor` renders its Commit and Reset controls in the view's inspector extension section (the `ui.view.inspector` / `ui.view.inspector_handle` precedent — `db.command`'s label/style controls and the bitmap editor's tool/zoom/color panel), leaving the morph frame as content only. `db.entity.editor` still draws its add/save/reset bar in the morph frame (ADR-0082's table). Should its bar move to its inspector extension section too, so editor actions have one home across the standard editors?

Consider the action labels (Commit replacing "save" for consistency) and the row/error-band layout; whether add-row belongs with the other actions; reachability when chrome is hidden (neither editor has a keyboard Commit chord yet); the inspector extension already staying live in both modes through the palette exemption; and the test/golden and ADR-0082 documentation changes. Reopen once the `string.editor` controls have been lived with, or when a second editor wants the same action component.
