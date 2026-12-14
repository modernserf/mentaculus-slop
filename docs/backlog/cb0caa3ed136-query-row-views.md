# #cb0caa3ed136 — Query row views

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0060
- **Depends on**: —
- **Blocks**: per-row rich query results

## Question

Per-row custom views for `db.query` results need a render contract for bare values — `ui.view.render` takes a morph entity and cannot ride one. Either a row-render clause interface on the row view, or a render-contract extension admitting values where the render clause takes a morph. v1 renders label text only, falling back to the row's bare-string `db.doc` (ADR-0060). Reopen with the first per-row-rich consumer; that consumer suggests an ADR.
