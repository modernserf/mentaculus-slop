# ADR-0253: Type boards and doc captions — the demo re-boarded around its vocabulary

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

The demo's 29 boards grew in two strata that no longer agree. The four originals (`text`, `graphics`, `clock`, `games`) predate ADR-0065; the `gallery.*` tier that followed organized one page per _view component_. Both strata organize boards around _components_, not _types_, and the seams show: the graphics board is a junk drawer (shapes, the query view, the bitmap and pattern editors, eight navigation buttons); the editors gallery mixes three unrelated editors; the pretty gallery is the values board's second page. Meanwhile roughly a third of the vocabulary's types — `db.schema`, `db.attr`, `db.constraint`, `db.op`, `db.commit`, `db.tx.history`, `db.branch`, `db.checkout`, `ui.morph`, `ui.screen`, `pattern`, and more — have no board at all, because a board was implicitly gated on having a custom view to exhibit. A board needs docs and source views before it needs a bespoke view.

Captions have the same second-hand quality. Board and exhibit prose is written as hand-authored documents rendered by `demo.doc` — the demo-private passive doc-value view (ADR-0200 kept it demo-only on the second-consumer bar) — stored on anonymous morphs detached from the things they describe. Nothing links the caption to its subject, the prose drifts from the vocabulary's own `db.doc`, and the anonymous boxes cannot carry labels or be captioned themselves.

Since ADR-0200/0201, `db.doc.view` renders any entity's `db.doc` with live entity links and empty-card degradation. The caption consumer was the last user of the passive value view; the second-consumer bar is now met in the negative — the captions' consumer dissolves.

## Decision

1. **Boards are organized around types.** One board per type or tight type cluster — closely related types share a page (`ui.font` + `ui.font.instance` + `ui.font.character`; the three style schemas; `repl.session` + `repl.entry`; `db.schema` + `db.attr` + `db.constraint` + `db.type`). Every type board carries the same anatomy: **topic docs** — `db.doc.view` morphs whose values are the type entities, so the page's prose is the vocabulary's own; **specimens** — stored instances rendered by the type's own view(s); **editors** — the type's editor view, co-located; **captions** — per decision 2. A type needs no custom view to earn a board: docs plus the source view plus an editor are content enough, which is how `db.schema` and friends get pages. The demo's own vocabulary (the drawing views, the clock, match-3, the drop tables, the slideshow, `test.view`) keeps its showcase boards under their existing names — now the clearly-labeled minority.

2. **Captions are `db.doc` on the subject, rendered by `db.doc.view`.** Board captions and morph captions alike: the prose is stored as a `db.doc` datom _on the board or morph being captioned_, and a sibling morph renders it — `ui.morph.view(db.doc.view())`, `ui.morph.value(<subject entity>)`. The subject's `db.label_of` names the caption (so captioned morphs carry `db.label`s); its `db.doc.view` links are live for free; a param-styled heading keeps captions compact (decision 3). Header suppression is rejected for now — the header is what makes a caption name its subject; revisit if a real caption needs headlessness. The anonymous caption morphs gain idents under a mechanical scheme — `demo.caption.` prefixed with the subject's ident minus its leading `demo.` — so `demo.morph.repl.live`'s caption is `demo.caption.morph.repl.live` and the repl board's is `demo.caption.board.repl`. `demo.doc` and `demo.doc.styled` retire: their caption morphs convert, the doc gallery's exhibits move to the text board under `db.doc.view`, and ADR-0200's posture is amended — the passive value view had exactly one remaining consumer, and this removes it (`text.of` normalization concern dissolves with the view; ADR-0091's styled-variant depiction moves to `db.doc.view`'s body-style param). A caption on a re-boarded REPL page reads:

        demo.morph.repl.live(
            db.id("01a23790-0000-7000-8000-0000000000c1")
            db.schema(ui.morph())
            db.label("live")
            db.doc("a session a few entries deep -- navigate, evaluate, inspect")
            ui.morph.view(repl.session())
            ui.morph.position(point(288.0, 24.0))
            ui.morph.size(size(288.0, 208.0))
            ui.morph.parent(demo.board.repl())
            ui.morph.value(demo.repl.session.live())
        )

        demo.caption.morph.repl.live(
            db.id("01a23790-0000-7000-8000-0000000000c2")
            db.schema(ui.morph())
            ui.morph.view(db.doc.view())
            ui.morph.position(point(288.0, 240.0))
            ui.morph.size(size(288.0, 88.0))
            ui.morph.parent(demo.board.repl())
            ui.morph.value(demo.morph.repl.live())
        )

3. **`db.doc.view` gains three declared params**, the standard `ui.view.param` machinery (per-morph overrides through `ui.view.param.set`, no new protocol): `db.doc.view.card.style()` — `ui.rect.style()`, default `ui.style.card()`; `db.doc.view.heading.style()` — `ui.text.style()`, default `ui.doc.style.heading()`; `db.doc.view.body.style()` — `ui.text.style()`, default `ui.doc.style.body()`, promoting ADR-0091's arity overload into a param. The header band's height derives from the heading style's line height plus the 8-pixel gap (the 40-pixel band at the default), so compact captions shrink the whole header, not just the glyphs. Everything else is unchanged: first-doc read, `text.of` normalization, live entity links, empty-card degrade.

4. **The `gallery` tier retires; boards are `demo.board.<topic>`.** The topic is the type ident (`demo.board.bitmap`, `demo.board.sound`, `demo.board.morph`) or the cluster's name (`demo.board.schema`, `demo.board.log`, `demo.board.style`, `demo.board.font`, `demo.board.repl`, `demo.board.frame`, `demo.board.text`, `demo.board.value`); `ui.board`'s own page is `demo.board.embeds`, the one collision (`demo.board.board` is unacceptable). Renames re-path the board goldens — the carrier's ident names the file — so every moved board re-blesses in the same pass. The target inventory, roster first:

   - **demo.board.text** — `text.block`, `text.inline`, `string` (with `ui.justify`, `ui.direction`, `ui.doc.link` as secondary topic docs); the markup-role exhibits as `db.doc.view` morphs over specimen entities with crafted docs; the reference editor; `string.editor`. Absorbs `gallery.doc`.
   - **demo.board.value** — `value`, `range`, `ord.ordering`, `db.error` topic docs; the value-kind specimens and the pretty-breaking thresholds (`gallery.pretty` merges in); `value.editor`.
   - **demo.board.schema** (new) — `db.schema`, `db.attr`, `db.constraint`, `db.type` topic docs; `db.entity` source views of schema instances; `db.entity.editor` over one.
   - **demo.board.entity** — the source cluster: entity-form and completed-box-form `db.entity` exhibits (`gallery.source` moves in); `db.entity.editor`.
   - **demo.board.query** — `db.query` topic doc; the label/filter/limit specimens.
   - **demo.board.command** — `db.command`, `ui.button.preset`, `db.create` topic docs; the preset specimens (`gallery.button`).
   - **demo.board.log** (new) — `db.op`, `db.commit`, `db.tx.history`, `db.index`, `db.basis` topic docs; the `db.tx.history.view` specimen (a view with no board today); source views of stored commits.
   - **demo.board.branch** (new) — `db.branch`, `db.checkout` topic docs; source views. A docs-plus-source board, by design.
   - **demo.board.repl** — `repl.session`, `repl.entry`, `repl.entry.kind` topic docs; fresh and live session specimens, each captioned on the morph.
   - **demo.board.morph** (new) — `ui.morph` topic doc; a source view of a real morph; `db.entity.editor` over one — a morph is data, made visible.
   - **demo.board.embeds** — `ui.board` topic doc; the embed and pan specimens (`gallery.embeds` + `.pan`).
   - **demo.board.screen** (new) — `ui.screen`, `ui.screen.layer` topic docs; a source view of `ui.screen.root`.
   - **demo.board.view** (new) — `ui.view` topic doc; `db.doc.view()`'s own source; the registry flip exhibit — one specimen walked through `value` / `db.entity` / `db.query` (moves off the values board).
   - **demo.board.frame** (new) — `ui.section`, `ui.primitive`, `ui.event`, `ui.event.mod`, `ui.drag`, `ui.field.line`, `ui.input.preset` topic docs; exhibits via the demo views that emit them.
   - **demo.board.style** — `ui.rect.style` + `ui.line.style` + `ui.text.style` cluster (`gallery.style`, content unchanged minus caption).
   - **demo.board.font** — `ui.font` + `ui.font.instance` + `ui.font.character` cluster (`gallery.font`).
   - **demo.board.bitmap** — `bitmap`, `bitmap.encoding`; the encoding specimens and `demo.editor.bitmap` (`gallery.bitmap`).
   - **demo.board.pattern** (new board; moves off graphics) — `pattern` topic doc; the tile specimen; `demo.form.pattern` / `demo.editor.pattern`.
   - **demo.board.color** — `color` + `color.editor` (`gallery.color`). **demo.board.theme** — `color.theme` (`gallery.theme`). **demo.board.sound** — `sound`, `sound.encoding` (`gallery.sound`). **demo.board.song** — `song` (`gallery.song`).
   - **demo.board.animation** — `ui.step.mode` topic doc; the loop and cycle specimens, their `demo.card` labels converted to per-morph caption docs (`gallery.animation`).
   - **demo.board.test** — the `test.view` specimen and the test vocabulary's topic docs (`gallery.test`).
   - **Showcases, names unchanged**: `demo.board.graphics` (slimmed to the `demo.shape`/`demo.gallery`/`demo.card` exhibits; the query flip and the bitmap/pattern editors move out), `demo.board.clock`, `demo.board.games`, `demo.board.drops`, `demo.board.slideshow`. Home (`demo.board`) keeps its name, gains the uniform board caption, and regroups its link grid by cluster.

   Dissolved outright: `demo.doc`, `demo.doc.styled`, `demo.board.gallery.editors` (distributed to the type boards), `demo.board.gallery.pretty`, `demo.board.gallery.doc`, `demo.board.gallery.source`, `demo.board.gallery.views` (split between `demo.board.view` and the graphics showcase), and the `gallery` tier itself. Board entities keep their pinned `db.id`s across renames; idents and goldens move.

## Consequences

**Easier**: every type gets a page by default, and onboarding a new type follows one pattern instead of a judgment call; prose lives in the vocabulary — one source of truth, no hand-written captions drifting from their subjects; captions are live-linked and themed through `db.doc.view` for free; the boards become a genuine catalog of the language, not just of the demo's components.

**Harder**: the re-boarding re-seeds roughly thirty boards and re-blesses nearly every board golden — declared churn under ADR-0065's posture, but wholesale; `browser.md`'s demo-content section and the gallery references in ADR-0065, ADR-0091, and ADR-0200 need syncing (this record amends them); `db.doc.view`'s render contract changes (three params, derived header band), so its tests and the doc-gallery golden churn too; named caption morphs grow the demo's entity count by roughly one caption per captioned subject.

**Follow-up work**: the re-boarding itself — `db.doc.view` params, the caption conversion, the renames and merges, the new boards, the golden re-bless, and the doc sync — is tracked in [#80ad18a4dffa](../backlog/80ad18a4dffa-demo-type-boards.md). Home-board link regrouping rides the same pass. The seed-once lifecycle (ADR-0058) applies unchanged: stored sessions keep the old boards until a hard reset.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
