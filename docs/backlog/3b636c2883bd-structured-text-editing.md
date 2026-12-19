# #3b636c2883bd — Structured-text editing for db.doc: edit model and operations

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/workstreams/multiline-text.md`; `docs/browser.md`; ADR-0035
- **Depends on**: #7fd125ee7bd3 (doc layout source map)
- **Blocks**: —

## Question

Rung 5 of the text-editing ladder: WYSIWYG editing of a structured `db.doc` (blocks of inline boxes, no markup in strings, ADR-0035). The central fork is the edit model:

- **Flat editable projection** — an ephemeral plain-text buffer plus formatting spans and block boundaries; reuses the plain-text field walks with ordinary grapheme offsets; commit rebuilds the `text.*` boxes. Cheaper, but requires a round-tripping projection and has to hide structure (link targets, list structure).
- **Structure-native buffer** — the document tree is the buffer; caret and anchor become structured addresses (block, inline path, offset); every field operation generalizes to path-aware walks. One source of truth, more work in the field engine.

Either way, the work includes formatting commands (em/strong/code/link wrap and unwrap over a selection), block operations (paragraph/heading/list items, split and merge on Enter/Backspace), link target editing or picking, selection across runs, commit and rejection semantics, and the write-half sibling of `db.doc.view`. Resolve the edit model in an ADR; the source-address observer above supplies hit-testing and caret placement.
