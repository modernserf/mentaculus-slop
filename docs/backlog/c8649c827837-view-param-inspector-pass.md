# #c8649c827837 — Surface declared view params in inspector sections

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0080 (declared morph params), ADR-0144 (the view inspector clause), ADR-0227 (the bitmap editor's controls)
- **Depends on**: —
- **Blocks**: —

## Task

A pass through the views: for each view declaring `ui.view.param` params, decide which are user-adjustable presentation params and mount the view's own `ui.view.inspector` section exposing them — steppers, pickers, and style pickers per the ADR-0227 component precedents, one stamped `ui.view.param.set` per gesture. Known first examples: `bitmap.scale()` (the plain `bitmap` view's zoom — the demo pixel editor's inspector panel has steppers, but the plain view declares the param with no surface) and `pattern.scale()`. Candidates to decide in the pass: `db.doc.view`'s three style params (card/heading/body), `db.query`'s filter/limit (though the editing-of-queries side belongs to the stored-query editor, #8b865df6910d). Excluded: edit-state params (`*.buffer`/`.caret`/`.anchor`/`.error`, `string.editor.scroll`) — view-internal state, not presentation — and machinery-owned geometry (`ui.board.viewport`). Per-view decisions record themselves in the pass; goldens re-bless where a depiction gains chrome.
