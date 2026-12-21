# ADR-0259: The caption header style

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0255 makes captions `db.doc` on the subject rendered by `db.doc.view`, whose header rides `db.doc.view.heading.style()` — defaulting to `ui.doc.style.heading()`, the headline family's large cut at 32px with a 40-pixel header band. The animation board's 88-logical-pixel-tall morph captions retain roughly 32 pixels of body for ~80 characters of prose (clipped today), and captions render the identical anatomy as topic docs, so nothing distinguishes an annotation from a page heading. The forces: the header style is already a declared morph param (ADR-0254), so captions can override it as a plain morph datom with no new view, param, or protocol; the default must stay byte-identical for topic docs, the doc browser, and non-caption `db.doc.view` morphs; and the demo's caption roster is uniform (`demo.caption.*`).

## Decision

1. **A caption role style joins the `ui.doc.style.*` roster.** `mnt/stdlib/ui.mnt` declares `ui.doc.style.caption()` beside the existing role styles: `db.id` pinned like its siblings, `db.schema(ui.text.style())`, `ui.style.font_face(font.headline.regular())`, `ui.style.font_size(16.0)` (1×, 16px line height), and `ui.style.text_color(color.foreground())` — the same voice as the bar-label and button-label styles, distinct from the 32px heading. Its `db.doc` block documents the role and its caption consumer, and a `test()` attr pins the face, size, and color datoms. Being a style entity, it is not re-exported into a new role table or view; the entry is sorted with the `ui.doc.style.*` family in `ui.mnt`.

2. **Every `demo.caption.*` morph overrides the heading style with it.** Each of the 37 caption morphs (30 board captions, two REPL morph captions, five animation morph captions) gains the plain morph datom `db.doc.view.heading.style(ui.doc.style.caption())` — the `demo.db.entity.table.column()` override precedent (a declared param value stored directly on the morph). The caption morphs' stored sizes stand; the shorter header band (16px line plus 8px gap = 24px) gives the body a line more room without resizing. The override is uniform across the whole `demo.caption.*` roster, not selective.

3. **Defaults are unchanged; only caption-bearing goldens move.** `db.doc.view.heading.style()`'s declared default stays `ui.doc.style.heading()`, so topic docs, the doc browser specimen, and every non-caption `db.doc.view` morph render byte-identically. The caption morphs' headers shrink from the 32px/40px heading to the 16px/24px caption, so the caption-bearing goldens (every board carrier with a caption and the screen carriers that depict the home board's caption) are re-blessed wholesale as intentional churn under ADR-0065's posture; the morph-only carriers and non-caption scenes stay unchanged.

4. **Amendment and docs.** ADR-0255 is amended: caption headers override `db.doc.view.heading.style()` with `ui.doc.style.caption()` across the demo roster, while its conventions and defaults stand. `docs/browser.md`'s caption and doc-view sentences and `docs/stdlib.md`'s standard-view/style notes record the new role, and `db.doc.view`'s own doc notes the caption override is a morph datom, not a new view.

## Consequences

**Easier**: captions read as annotations distinct from page headings and get more body room in their 88px poster frames; the style is ordinary vocabulary referenced by one morph datom, so authors can swap or restyle it; the `db.doc.view` default contract is untouched.

**Harder**: the demo has one more pinned style entity and 37 additional morph datoms; the caption-bearing goldens re-bless, which is deliberate churn; a future caption style change touches the demo roster uniformly rather than a view-level default.

**Follow-up work**: display-state caption galleries remain [#9fa660eba64e](../backlog/9fa660eba64e-display-state-galleries.md); no new backlog item is minted.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
