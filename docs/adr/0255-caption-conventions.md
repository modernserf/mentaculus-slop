# ADR-0255: Caption conventions — subject prose, mechanical renderers, and geometry

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0253 replaces the hand-authored `demo.doc` caption morphs with `db.doc` on the subject rendered by a sibling `db.doc.view` morph, and leaves the local conventions to this record: how captions are written, what they are named, how headers read, where the caption morph sits, and which subjects earn one. The demo already has `db.label` on every board (short lowercase labels like `buttons`, `values`, `sources`) and `db.label_of` is the header source, so the conventions must compose with existing labels rather than rename the board vocabulary wholesale.

## Decision

1. **Captions are subject prose; the first-doc read stands.** A board caption is the board entity's `db.doc` datom; a morph caption is the morph's `db.doc` datom. The caption morph's `ui.morph.value` is the subject entity and its view is `db.doc.view`. The first-doc datom in value order is the caption, bare strings are valid one-paragraph captions (`db.doc`'s union), and structured block lists serve multi-role/multi-paragraph prose. No caption is duplicated into the board's children as a value document.

2. **Mechanical caption idents and sibling rendering.** A caption morph's ident is `demo.caption.` plus the subject's ident minus its leading `demo.`: `demo.caption.board.text` captions `demo.board.text`, `demo.caption.morph.repl.live` captions `demo.morph.repl.live`. Old anonymous/pre-scheme caption morphs are deleted (pinned ids never reused) and new caption morphs are minted with pinned ids. The caption morph sits on the same board as its subject (board parent for boards, board parent for specimens), renders `db.doc.view`, and carries no params unless the caption deliberately compacts its header.

3. **Headers name their subject; labels are kept.** Every board carries `db.label`; every captioned morph carries `db.label` naming the specimen (`live`, `fresh`, `looping sprite`). The caption's header is the subject's `db.label_of` display name — header suppression stays rejected. Renamed boards keep their existing short labels where they had one (`demo.board.command` stays `buttons`, `demo.board.entity` stays `sources`, `demo.board.value` stays `values`, `demo.board.style` stays `styles`, etc.); new boards carry their topic name (`schema`, `log`, `branch`, `morph`, `screen`, `frame`, `pattern`, `view`); home stays `home`. Home's link labels mirror those board labels.

4. **Geometry.** Board captions keep each board's existing caption-card slot (the old caption frame or the home document column), so the board prose sits where the board's readers expect it; new boards place the board caption in the standard 232-wide left column at `(24, 24)` (152–184 high as the prose needs). Morph captions sit directly beneath their subject: same `x`, `y = subject.y + subject.height + 8`, width `max(subject.width, 160)` logical pixels (a floor for tiny specimens), height the 88-logical-pixel poster band. A caption whose prose exceeds its frame clips at the frame like any morph; authors size the caption.

5. **Which subjects carry captions.** Every board carries a uniform board caption. Morph captions are reserved for specimens whose prose earns its keep: the REPL's fresh/live session specimens (`demo.morph.repl.fresh`/`.live`), and the animation specimens whose `demo.card` labels converted into per-morph captions (loop, mixed, and the three cycle specimens). Not every specimen gets a caption; a specimen that speaks for itself through its own view (a `db.doc.view` specimen showing a subject's doc, a source table, a swatch row) does not.

## Consequences

**Easier**: caption prose lives on the subject and can be read by any `db.doc.view` caller; headers are consistent with the vocabulary's label convention; caption idents are predictable and machine-checkable; geometry is local to the subject.

**Harder**: each captioned subject needs a `db.label` to avoid falling back to its ident; morph captions grow entity count and board layout area; the old caption morph ids are retired and not reusable.

**Follow-up work**: none beyond ADR-0253's execution; display-state caption galleries remain the open backlog item #9fa660eba64e.

**Amended 2026-12-21 (ADR-0259)**: caption conventions gain the dedicated header style — `ui.doc.style.caption()` (headline regular at 1×, 16px, foreground) is declared in `ui.mnt` and every `demo.caption.*` morph overrides `db.doc.view.heading.style()` with it as a plain morph datom. The `db.doc.view` default stays `ui.doc.style.heading()`, so non-caption docs and the doc browser remain byte-identical.
