# #f33dfa488972 — Measurement and wrap primitives; doc-view self-host

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0079
- **Depends on**: —
- **Blocks**: layout vocabulary for view code; the doc view as clauses

## Task

Land `ui.text.measure` and `ui.text.wrap` over the published metrics, then re-express `db.doc.view` in language over them — the ADR-0033-style dogfood. Run-aware flow is the hard part. The stack shape landed with ADR-0079; measurement itself remains.

**Partial delivery (ADR-0247).** The multiline-text workstream landed the native wrap/line observation seam `ui.field.wrap` returning `ui.field.line(start, end, text)` records over the published metrics, shared by the multiline field's render, hit-test, caret, selection, and scroll walks. Still deferred: the in-language measurement/wrap surface (`ui.text.measure`/`ui.text.wrap`) and `db.doc.view`'s self-host over them.
