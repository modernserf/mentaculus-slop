# #80ad18a4dffa — Re-board the demo around types

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: [ADR-0253](../adr/0253-type-boards-and-doc-captions.md) — type boards and doc captions
- **Depends on**: —
- **Blocks**: —
- **Executed by**: the type-boards workstream (charter: [docs/workstreams/type-boards.md](../workstreams/type-boards.md))

## Task

Execute ADR-0253: reorganize `mnt/demo.mnt`'s boards around types and convert the caption strategy from `demo.doc` documents to `db.doc`-on-the-subject rendered by `db.doc.view`. The board inventory, naming scheme, and caption mechanics are decided there; this item is the work.

Slices, in dependency order:

1. **`db.doc.view` params** — declare `db.doc.view.card.style()`, `db.doc.view.heading.style()`, `db.doc.view.body.style()` (defaults `ui.style.card()`, `ui.doc.style.heading()`, `ui.doc.style.body()`); derive the header band's height from the heading style's line height + 8; extend the view's tests; re-bless the affected goldens.
2. **Caption conversion** — write `db.doc` + `db.label` onto every captioned board and morph, mint the `demo.caption.*` renderer morphs, delete the `demo.doc` caption morphs; then retire `demo.doc` and `demo.doc.styled` and update ADR-0200/0091's depiction notes.
3. **Renames and merges** — retire the `gallery` tier (`demo.board.gallery.*` → type-first idents, pinned `db.id`s kept), dissolve `gallery.editors`/`gallery.pretty`/`gallery.doc`/`gallery.source`/`gallery.views` into their type boards, slim the graphics showcase.
4. **New boards** — `demo.board.schema`, `.log`, `.branch`, `.morph`, `.screen`, `.view`, `.frame`, `.pattern` (moved off graphics), with topic docs, source-view specimens, and editors per the ADR inventory; regroup home's link grid by cluster.
5. **Goldens and docs** — re-bless every moved or churned board golden, rewrite `browser.md`'s demo-content section, sync the ADR index lines that reference gallery boards.

The board-name identifier scheme (and the golden re-bless) mean slices 3–5 churn together; landing 1–2 first keeps the caption mechanics proven before the structural churn.
