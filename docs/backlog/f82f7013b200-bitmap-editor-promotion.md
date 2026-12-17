# #f82f7013b200 — Promote demo.editor.bitmap to a standard bitmap.editor view

- **Kind**: decided, dormant
- **Status**: reopen when a second consumer for the pixel editor appears
- **Origin**: ADR-0075 decision 8; ADR-0227
- **Depends on**: a second consumer
- **Blocks**: —

## Question

`demo.editor.bitmap` remains the demo's pixel editor while the standard-view promotion rule waits for a second consumer. Its controls now ride the declared params and inspector clause (ADR-0227), and its painting pipeline is `demo.bitmap.paint` + the shared `bitmap.*` builtins. Promotion would move the view, params, helper predicates, and editor commands into standard vocabulary (`bitmap.editor()`, `bitmap.editor.scale`/`.tool`/`.slot`/`.color` et al.) with the standard `db.editor` naming and the glossary's clause tests. No second consumer exists; the item stays dormant until one appears or a promotion sweep reaches it. Names are not minted here to avoid colliding with a future ADR.
