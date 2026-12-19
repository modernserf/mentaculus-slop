# Workstream: type-boards

Charter (seeded from triage in the primary workspace): execute [ADR-0253](../adr/0253-type-boards-and-doc-captions.md) — re-board the demo around its vocabulary. One board per type or tight type cluster, each carrying the same anatomy (topic docs, specimens, editors, captions); captions stored as `db.doc` on the subject and rendered by `db.doc.view`; `demo.doc`/`demo.doc.styled` retire; the `gallery` board tier retires; the vocabulary's viewless types (`db.schema` and friends) get their first boards.

## Problem

The demo's 29 boards grew in two strata that organize around _components_, not _types_: the four originals predate ADR-0065, and the `gallery.*` tier that followed made one page per view. The seams: the graphics board is a junk drawer (shapes, the query view, the bitmap and pattern editors, eight navigation buttons); the editors gallery mixes three unrelated editors; the pretty gallery is the values board's second page. Roughly a third of the vocabulary's types — `db.schema`, `db.attr`, `db.constraint`, `db.op`, `db.commit`, `db.tx.history`, `db.branch`, `db.checkout`, `ui.morph`, `ui.screen`, `pattern`, and more — have no board, because a board was implicitly gated on having a custom view to exhibit.

Captions are second-hand too: board and exhibit prose is hand-authored into documents rendered by `demo.doc` — the demo-private passive doc-value view ADR-0200 kept demo-only — stored on anonymous morphs detached from the things they describe (24 caption morphs today, most anonymous). `db.doc.view` (ADR-0200/0201) now renders any entity's `db.doc` with live links; the captions were its only remaining competitor, and the passive value view's last consumer dissolves with this re-boarding.

## Decisions already made at triage (do not relitigate)

ADR-0253 is the record; its decisions bind the whole workstream:

- **Type-board anatomy.** Topic docs (`db.doc.view` morphs over the type entities — the page's prose is the vocabulary's own), specimens (the type's own views over stored instances), editors (co-located), captions. A type needs no custom view to earn a board. Closely related types share a page; the demo's own vocabulary keeps its showcase boards under existing names, the labeled minority.
- **Captions are `db.doc` on the subject**, rendered by a sibling `db.doc.view` morph whose value names it; the subject's `db.label_of` names the caption header; header suppression rejected. Caption morph idents are mechanical — `demo.caption.` plus the subject ident minus its leading `demo.`. `demo.doc` and `demo.doc.styled` retire (ADR-0200 amended; ADR-0091's styled-variant depiction moves to the body-style param).
- **`db.doc.view` gains three declared params** — `db.doc.view.card.style()` (default `ui.style.card()`), `db.doc.view.heading.style()` (default `ui.doc.style.heading()`), `db.doc.view.body.style()` (default `ui.doc.style.body()`, promoting ADR-0091's arity overload); the header band's height derives from the heading style's line height plus the 8-pixel gap.
- **The `gallery` tier retires; boards are `demo.board.<topic>`** — the ADR's inventory is the baseline roster (~24 type boards + showcases; new: schema, log, branch, morph, screen, view, frame, pattern). Pinned `db.id`s survive renames; idents and golden paths move; the re-bless is wholesale declared churn (ADR-0065's posture). Dissolved outright: `gallery.editors`, `gallery.pretty`, `gallery.doc`, `gallery.source`, `gallery.views`, and the tier itself.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The `db.doc.view` param contract.** The three param entities' schema/doc entries and placement beside the view; the band-derivation arithmetic (where the heading style's line height comes from and how the 40-pixel default reproduces exactly); defaults riding `ui.view.param.of` vs. per-morph `ui.view.param.set` overrides; the link-click mint path (`ui.morph.create` sets no params — confirm defaults render identically to today, so browsing is unchanged); what tests pin the contract; the exact amendment text for ADR-0200 (the passive value view's retirement) and ADR-0091 (the styled variant's depiction moves).
- **Caption conventions.** The first-doc read stands; bare-string vs. block captions for one-liners; caption morph geometry (beneath the subject? subject width or a fixed band? the cascade's 88-pixel poster); which subjects carry `db.label`s; how board captions' headers read against the boards' existing `db.label`s; whether every specimen gets a caption or only where prose earns its keep.
- **The rename/merge map and inventory drift.** The execution-time ident map as a recorded table (ADR-0253's roster as baseline; any deviation lands here — e.g. the frame board's exhibit choices, the value board's `db.error` exhibit, home's link-grid grouping); the golden re-bless policy (wholesale, intentional, per slice); the dissolved boards' entities (deleted, their pinned ids never reused) and `demo.doc`/`demo.doc.styled` retirement mechanics.

## Slices

1. **ADRs** — land the reserved-range records: the `db.doc.view` param contract with the ADR-0200/0091 amendments; the caption conventions; the rename/merge map. Update `docs/DESIGN.md`'s ADR index; note any backlog rows the records touch.
2. **`db.doc.view` params** — declare the three params, derive the header band from the heading style, extend the view's test attrs, re-bless the doc-gallery golden; confirm every existing `db.doc.view` morph renders byte-identically under defaults before any demo content moves.
3. **Caption conversion** — write `db.doc`/`db.label` onto the captioned boards and morphs, mint the `demo.caption.*` renderers, delete the `demo.doc` caption morphs; retire `demo.doc` and `demo.doc.styled` (entries, tests, gallery exhibits re-pointed); re-bless the caption-bearing boards.
4. **Renames and dissolutions** — retire the `gallery` tier per the recorded map (pinned ids kept), dissolve `gallery.editors`/`gallery.pretty`/`gallery.doc`/`gallery.source`/`gallery.views` into their boards, slim the graphics showcase; regroup home's link grid; re-path and re-bless the moved goldens.
5. **New boards** — `demo.board.schema`, `.log`, `.branch`, `.morph`, `.screen`, `.view`, `.frame`, and `.pattern` (moved off graphics) with topic docs, source-view specimens, and editors per the inventory; their board goldens.
6. **Docs, backlog, closeout** — rewrite `docs/browser.md`'s demo-content section and the gallery references across the standard-view paragraphs; sync `docs/stdlib.md` where `db.doc.view`'s contract is documented; full-gate pass and golden reconciliation; close [#80ad18a4dffa](../backlog/80ad18a4dffa-demo-type-boards.md) or record its remainder; record the charter status at merge.

## Out of scope

- New standard views for the viewless types — boards ride `db.doc.view` + `db.entity` + the existing editors; promoting demo views to stdlib vocabulary.
- `db.doc.view` interactive-contract changes beyond the params: links, browse click, tear-off, and the empty-card degrade stand as ADR-0200/0201 decided.
- Structured-text editing of `db.doc` ([#3b636c2883bd](../backlog/3b636c2883bd-structured-text-editing.md)), the doc-layout source map ([#7fd125ee7bd3](../backlog/7fd125ee7bd3-doc-layout-source-map.md)), display-state galleries ([#9fa660eba64e](../backlog/9fa660eba64e-display-state-galleries.md)).
- Content changes to the showcase boards beyond what re-organization requires; a home-board redesign beyond the regrouped links and the uniform board caption.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. `render-demo` drift: every changed board golden is an intentional re-bless — re-bless per slice, reconcile at closeout. The work is expected to be `.mnt`-only (`db.doc.view` lives in `mnt/stdlib/db.mnt` in-language); no wasm rebuild unless `src/` changes, and then the usual `bin/build-dist` + `node web/smoke-node.cjs` applies.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for the reserved range; [#80ad18a4dffa](../backlog/80ad18a4dffa-demo-type-boards.md) closed or remaindered.
- `docs/browser.md` — the demo-content section rewritten around type boards; the `db.doc.view` param contract; `demo.doc` references retired.
- `docs/stdlib.md` — the `db.doc.view` contract's param documentation, if it describes the render.
- `docs/adr/0200`, `docs/adr/0091`, `docs/adr/0065` — amendment notes as the reserved-range ADRs direct.
- `mnt/stdlib/db.mnt` — the params, the view's rewritten doc, tests. `mnt/demo.mnt` — boards, morphs, captions, home. `docs/screenshots/` — re-blessed goldens.
- `docs/backlog/80ad18a4dffa-demo-type-boards.md` — owned by this workstream; closed or remaindered at merge.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/type-boards.md` is this charter (status recorded at merge).

Status: merged into main on 2026-12-19.
