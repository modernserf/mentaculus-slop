# Workstream: db-label

Charter (seeded from triage in the primary workspace): add a universal **display label** attribute, `db.label` — an optional, nonexclusive string for human-facing identification — migrate the existing board and command label attrs onto it, and add the label/ident display helpers (`label_of`, `ident_of`, and a qualified disambiguation form) so surfaces stop spelling their own fallback walks.

## Problem

Mentaculus has `db.ident` as the code-facing name (it maps names to ids and participates in resolution) and `db.doc` as prose documentation, but no general display name for an entity. The need is already expressed in three different ways:

- `demo.board.label` is a board entity's display name, read by the inspector, the history menu, and the slideshow's board-name walk; ADR-0155 explicitly deferred a standard board-title attribute (following ADR-0055).
- `db.command.label` is a stored string on a `db.command` morph (the button's label), with a view-specific fallback to the command head's `db.ident` name.
- Synthesized fallback walks live at their call sites: `demo.slideshow.board.name` falls from `demo.board.label` to `string.render` of the uuid, the inspector falls to `"?"`, and `demo.create.row_label` names a constructor from its type head's ident (with `string.render` fallback).

A display label is **not** an identifier in the resolution sense. Labels may collide, are optional, and are never resolved by name to find an entity. `db.ident` stays the exclusive code-facing symbol; `db.doc` stays prose. A single `db.label` attr plus shared display helpers lets arbitrary entities carry a human name and lets surfaces fall back consistently.

## Decisions already made at triage (do not relitigate)

- **The attr is `db.label`.** Not `db.name` (it would collide conceptually with `db.ident` and namespace naming), not `db.title` (document/window-shaped; awkward for buttons, commands, and morphs). It is a universal optional entity attr: `db.schema(db.attr())`, `db.attr.type(string())`, `db.constraint(db.constraint.one())`. No uniqueness constraint, no requiredness, no namespace semantics, no AVET index. Labels may collide; nothing resolves by label.
- **`demo.board.label` and `db.command.label` migrate to `db.label`.** `fixture.board.label` migrates too. `db.query.label` is **not** a label attr — it is a `[s, row]` predicate clause for per-row display text — and stays untouched. Nothing else migrates: `ui.button.label.style` and friends are style attrs, and `demo.gallery.*.label` etc. are local/derived labels.
- **The `db.command` view keeps its view-specific fallback walk.** `db.command.label_of` remains the button's display walk: stored `db.label` on the morph first, otherwise the command head's synthesized name. Whether the fallback reads the command head's `db.ident` or `db.label_of(head)` is an ADR question. `db.command.submit`/`db.command.edit` write `db.label` on the morph; the view's `ui.view.param` declaration moves from `db.command.label` to `db.label`.
- **The predicate family splits three ways.** `db.label_of(s, e)` gives the effective display name (stored `db.label` → entity `db.ident` → rendered entity). `db.ident_of(s, e)` gives the code-facing ident name with the same rendered fallback. A separate disambiguation helper emits `"<label> - <ident>"` when both are present, otherwise `db.label_of`. The qualified form is **not** baked into `db.label_of` — every board and button would become noisy. Exact names, signatures, and edge cases are ADR questions.
- **Document mentions stay code-facing.** Label-less `text.link` entity mentions currently synthesize from `db.ident`; keep that. Doc references name the entity's symbol; human-facing UI surfaces display `db.label`. The ADR states this explicitly.
- **Adopt helpers only where existing fallbacks align.** `demo.slideshow.board.name` can delegate to `db.label_of` (its existing fallback renders the uuid); `demo.create.row_label` stays domain-specific unless its type-expression fallback aligns; the inspector's `"?"` fallback stays a caller policy (the generic helper is total, and a surface can prefer its own absence text). No generic label editor UI or new edit command is in scope; the existing `db.command` editor keeps working by writing `db.label`.
- **No collision-aware disambiguation yet.** The qualified helper lands with executable tests; automatically appending an ident only when a list's labels collide waits for a concrete surface that needs it. No AVET index or lookup-by-label vocabulary is added.
- **Paint stays put.** The migration changes attribute names, not the rendered label strings; every existing screenshot golden must stay byte-identical.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The predicate contracts and names.** Exact names, arities, and output-first argument order; `db.label_of`'s total fallback chain and whether the final fallback is `string.render(e)`; whether `db.ident_of` fails when unrecorded or always renders a fallback; the disambiguation helper's name (`db.label_with_ident` vs `db.qualified_label` vs similar) and exact string contract (separator, `label == ident`, missing ident, empty label, non-entity inputs). Every predicate entry ships with executable `test()` attrs over fixture entities covering all branches.
- **Command-view integration.** How `db.command` declares `ui.view.param(db.label())` now that the attr is generic; whether absence and the empty-string commit keep ADR-0146's behavior; whether `db.command.label_of` keeps its name or becomes a clearer view-specific helper; whether its fallback uses the command head's `db.ident` or `db.label_of(head)`; and all glossary/demo/browser prose that names `db.command.label`.
- **Attribute identity and migration.** Whether `db.label` mints a fresh pinned id (the lean) or reuses an existing label attr entity; what happens to the retired `demo.board.label` and `db.command.label` attr entities and their glossary entries; how source-seeded demo/fixture data and any persisted logs carrying old attr ids are handled (reseed/reset or migration); updating `src/runtime.rs`'s fixture label lookups and any tests asserting entity attr sets/counts.
- **Where the helpers land and their first consumers.** Placement in `docs/glossary.mnt` beside `db.ident`/`db.doc` and `db.label`; whether `db.label_of` has a real first consumer in this workstream (the slideshow board name is the likely one) beyond its test attrs; whether the qualified helper has a consumer now or ships test-only; and whether `demo.slideshow.board.name` retires or delegates. State whether `text.link`'s ident synthesis is intentionally left unchanged.
- **Doc and follow-up closure.** Where the database doc describes labels (extend the Ident section or add a Labels subsection), the browser doc's command-label prose, and the note resolving ADR-0155's deferred board-title follow-up. Confirm the glossary namespace/coherence checks for `db.label` and any new `db.*` predicate idents.

## Slices

1. **ADR: the `db.label` vocabulary** — record the attr shape and non-resolution stance, the predicate family and fallback walks, the command-view integration, attr identity/migration, docs mentions stay on `db.ident`, and the resolution of ADR-0155's board-title follow-up.
2. **Vocabulary + helpers** — add `db.label` and the `db.label_of` / `db.ident_of` / qualified-label glossary entries with executable test attrs over fixture entities (label present, ident-only, neither, label==ident, collisions, non-entity input).
3. **Migration sweep** — replace `demo.board.label` and `db.command.label` datoms/reads/writes across `docs/demo.mnt`, `docs/glossary.mnt`, `src/test_fixtures.mnt`, and `src/runtime.rs`; move `db.command`'s `ui.view.param` declaration and editor writes to `db.label`; adapt `demo.slideshow.board.name`; leave `db.query.label` and `db.command.label_of`'s command-specific fallback intact; verify `cargo test` and `cargo run -- render-demo` drift (all goldens byte-identical).
4. **Docs + landing** — update `docs/database.md`, `docs/browser.md`, and glossary cross-references; run prettier over the touched markdown; record the workstream's landed slices and shared-file sync.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus `cargo run -- render-demo` drift: every existing golden must stay byte-identical (attribute rename, same painted strings). No web wire change is expected; no wasm rebuild is required unless Rust fixture/runtime code changes demand one.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index row and any glossary summary/ident prose updates; note ADR-0155's board-title follow-up is resolved.
- `docs/database.md` — the `db.label` / label-vs-ident vocabulary section.
- `docs/browser.md` — the `db.command` label prose and any display-label mentions.
- `docs/glossary.mnt` — `db.label`, the label/ident/disambiguation predicate entries with test attrs, and the migrated board/command docs and cross-references.
- `docs/demo.mnt` — the board/command label migrations and adapted synthesized name walks.
- `src/test_fixtures.mnt`, `src/runtime.rs` — fixture label attr and tests.
- `docs/adr/0155-the-slideshow-record.md` — optional pointer/annotation if the workstream's ADR records the deferred follow-up's resolution (append-only amendment pattern; do not rewrite decision text).
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/db-label.md` itself is this charter.

Status: merged into main on 2026-12-15.
