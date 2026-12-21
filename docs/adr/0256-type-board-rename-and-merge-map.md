# ADR-0256: The type-board rename and merge map

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0253 fixes the inventory and the naming scheme (`demo.board.<topic>`, `gallery` tier retired) and asks this record to hold the execution-time ident map and the inventory drift: which boards rename or dissolve, where their exhibits move, which morphs are renamed or retired, how pinned ids and goldens move, and the concrete choices made while executing the roster.

## Decision

1. **Board rename map.** Pinned board `db.id`s survive every rename; idents and golden paths move with the ident:
   - `demo.board.gallery.button` → `demo.board.command`
   - `demo.board.gallery.query` → `demo.board.query`
   - `demo.board.gallery.source` → `demo.board.entity`
   - `demo.board.gallery.repl` → `demo.board.repl`
   - `demo.board.gallery.test` → `demo.board.test`
   - `demo.board.gallery.value` → `demo.board.value`
   - `demo.board.gallery.embeds` → `demo.board.embeds`
   - `demo.board.gallery.bitmap` → `demo.board.bitmap`
   - `demo.board.gallery.sound` → `demo.board.sound`
   - `demo.board.gallery.song` → `demo.board.song`
   - `demo.board.gallery.font` → `demo.board.font`
   - `demo.board.gallery.drops` → `demo.board.drops`
   - `demo.board.gallery.style` → `demo.board.style`
   - `demo.board.gallery.theme` → `demo.board.theme`
   - `demo.board.gallery.color` → `demo.board.color`
   - `demo.board.gallery.animation` → `demo.board.animation`
   - Showcases keep their names: `demo.board.graphics`, `demo.board.clock`, `demo.board.games`, `demo.board.drops`, `demo.board.slideshow`, plus home `demo.board`.

2. **Dissolved boards and entities.** `demo.board.gallery.editors`, `.pretty`, `.doc`, `.views`, and `.embeds.pan` are deleted (their pinned ids are retired and never reused), as are `demo.doc` and `demo.doc.styled`. All old `demo.doc`/`demo.doc.styled` caption morphs are deleted and replaced by `demo.caption.*` morphs, including the home document (`demo.caption.board`). The `.pan` board's single panned embed moves onto `demo.board.embeds`; its golden retires with the board. `demo.morph.home.doc`, `demo.morph.text.showcase`, `demo.doc.specimen`'s old caption siblings, and the animation `demo.card` label morphs are deleted.

3. **Distribution of exhibits.** `gallery.doc`'s markup-role, wrap, and styled prose becomes crafted-doc specimen entities (`demo.text.specimen.roles`, `.wrap`, `.styled`, `.compact`) and topic docs on text; its `db.doc.view` specimen (`demo.doc.specimen`) moves onto text. `gallery.editors` splits: the value view/editor go to value, the entity view/editor to entity, the input-preset exhibits to frame, `string.editor` to text, and its doc/topic prose into the board docs. `gallery.pretty`'s threshold specimens move onto value. `gallery.views`' view-size/card/shape exhibits move onto the graphics showcase; the view board is a new board holding `ui.view`'s topic doc, `db.doc.view`'s own source view, and the registry flip exhibit (the specimen plus its three `demo.view.set` buttons moved off value). The bitmap editor duplicate on graphics retires in favor of the gallery bitmap editor, which becomes `demo.morph.bitmap.editor`; the graphics bitmap/pattern/query/navigation buttons retire from graphics.

4. **New boards.** `demo.board.schema`, `.log`, `.branch`, `.morph`, `.screen`, `.view`, `.frame`, and `.pattern` are minted with new pinned ids, topic docs (`db.doc.view` over the type entities), source-view specimens, and co-located editors (`db.entity.editor` on schema/entity, the existing form/views on pattern/frame). `demo.board.pattern` receives the pattern specimen, editor, and form moved off graphics.

5. **Morph idents.** Gallery-tier morph idents drop the `.gallery.` segment: `demo.morph.gallery.repl.*` → `demo.morph.repl.*`, `demo.morph.gallery.font.*` → `demo.morph.font.*`, `demo.morph.gallery.style/theme/color/animation.*` → `demo.morph.style/theme/color/animation.*`; `demo.morph.gallery.editors.value` → `demo.morph.value.specimen`, `demo.morph.gallery.editors.string` → `demo.morph.text.editor.string`, `demo.morph.gallery.value.specimen` → `demo.morph.view.specimen`, its select buttons `demo.morph.view.select.{value,entity}`, `demo.morph.graphics.query` → `demo.morph.query.specimen`, and the pattern morphs `demo.morph.pattern.{specimen,editor,form}`. `demo.morph.graphics.bitmap.editor`/`.bitmap` retire; `demo.morph.graphics.gallery` stays the showcase morph. The `demo.gallery.*` exhibit views are not the board tier and keep their names (`demo.gallery`, `.preset`, `.pressed`, `.input`, `.style.twin`, `.style.radii`).

6. **Home links and goldens.** Home's link grid regroups into four columns by cluster (language: text, value, schema, entity, query, command, log, branch; interface: repl, morph, embeds, screen, view, frame, style, font; media: bitmap, pattern, color, theme, sound, song, animation, test; showcases: graphics, clock, games, drops, slideshow) — 29 buttons total, the link to a dissolved board deleted, eight new links minted (`schema`, `log`, `branch`, `morph`, `screen`, `frame`, `pattern`, `song`). Goldens re-path wholesale to the carrier ident (`demo.board.<topic>.png`), the text board and eight new boards gain goldens, and all board/morph goldens are re-blessed intentionally under ADR-0065's posture; old golden files for dissolved boards/renamed carriers are removed.

7. **Inventory drift recorded.** Four small deviations from ADR-0253's prose roster: `gallery.embeds.pan` merges into `demo.board.embeds` (one embeds golden, no pan board); the view board is net-new while its roster's `gallery.views` exhibits go to graphics; the test board carries topic docs for `test.view`, `test`, `test.run`, and `test.screenshot`; the value board adds a `db.error.type_mismatch(...)` value-view specimen beside its `db.error` topic doc. Showcase boards all receive a uniform board caption too.

8. **Docs sync.** `docs/browser.md`'s demo-content section and standard-view paragraphs, `docs/stdlib.md`'s doc-view relation paragraph, `docs/adr/0200`, `docs/adr/0091`, and `docs/adr/0065` carry amendment notes; the backlog item #80ad18a4dffa closes at merge with the work landed.

## Consequences

**Easier**: the board roster reads type-first and every vocabulary type has a page; old board/source/editor exhibits are findable under the type they teach; the rename map records every retired ident so stale references fail visibly.

**Harder**: this is a wholesale golden re-bless and a pinned-id retirement for dissolved boards; old sessions keep the old boards until a hard reset (seed-once, ADR-0058), while the new demo file's strict freshness probes force the definition re-land.

**Follow-up work**: none — this record closes the inventory drift for ADR-0253.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
