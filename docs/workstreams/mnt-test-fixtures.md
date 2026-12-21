# Workstream: mnt-test-fixtures

Charter (seeded from triage in the primary workspace): replace repeated hand-rolled `db.transact` fixture setup in `.mnt` test attrs with shared in-language fixtures — extending the existing `test.*` family and adding domain-specific fixtures beside their subjects — while keeping direct transactions where the transaction itself is the claim.

## Problem

A triage pass over the `.mnt` test corpus found roughly 340 test attrs containing `db.transact` blocks (core 17, db 44, ui 58, media 38, repl 6, demo 178). Many of those writes are deliberate subject matter — transaction-log, constraint, undo, history, and state-transition tests — but a large share are incidental fixture setup: minting a screen/board/morph world, a bitmap/sound/song/theme entity, a slideshow deck, a match-3 game, an editable-table morph, or a form/editor morph before rendering or delivering an event.

The corpus already has a fixture vocabulary with established precedent: `test.screen` and `test.deliver` in core (`mnt/stdlib/core.mnt`), `db.entity.editor.fixture` in `mnt/stdlib/db.mnt`, and `demo.test.inspector.world` / `demo.test.character.editor.world` in `mnt/demo.mnt`. `docs/testing.md` states the fixture rule (mint fresh, touch nothing shared; ADR-0064 rollback makes cleanup unnecessary), and [ADR-0118](../adr/0118-test-factoring.md) says a repeated world becomes a helper when splitting leaves ≥3 sibling tests opening the same fixture. Even so, several places still hand-roll what an existing fixture or a small helper would express in one call, and many domains have no fixture at all.

At the same time, the `db.create` / `db.create.type` constructor registry is easy to confuse with a fixture mechanism. Its members (`demo.morph.new.*`) are user-facing create flows carrying cascade positioning, selection handoff, mode handling, command stamping, and undo entries; they are demo-layer application commands, not test setup. Using them as general fixtures would couple unrelated behavior tests to constructor internals and alter transaction-log state.

Triage also found that the existing fixture seams are underused in specific spots: `test.screen` is hand-rolled in several tests that need a screen/board; `db.entity.editor.fixture` is used by the submit tests but not by the sibling add/reset/rows-of tests; and the demo worlds follow the `demo.test.*.world` precedent set by the inspector and character-editor fixtures.

## Decisions already made at triage (do not relitigate)

- **Fixtures are in-language predicates, not constructors.** A fixture helper mints fresh ids with `uuid.now` and writes the minimal datoms with `db.transact` (or applies a pure command batch clause such as `ui.morph.create` / `ui.morph.spawn` when geometry/params policy should stay shared). It never mutates shared glossary/demo entities, and it relies on runner rollback for isolation — no cleanup code.
- **Registered constructors stay out of the general fixture path.** `db.create` / `db.create.type` members are used only in tests whose claim is the create flow or its aftermath (the existing constructor tests and create-menu tests). No new `db.create` constructor entries are minted for test setup, and unrelated tests must not depend on a constructor to arrange their world. If a test genuinely needs a created product with the real create side effects, that is a constructor-flow test; otherwise use a fixture helper.
- **Layering matches the existing vocabulary.** Generic interaction fixtures live in the `test.*` family in `mnt/stdlib/core.mnt`; domain fixture helpers live beside their subject family in the owning stdlib file (`repl.*`, `bitmap.*`, `pattern.*`, `sound.*`, `song.*`, `color.theme.*`, `ui.picker.*`, `db.tx.history.view.*`), following `db.entity.editor.fixture`'s precedent; demo-specific worlds live under `demo.test.*` (`demo.test.slideshow.world`, `demo.test.match3.world`, etc.), following `demo.test.inspector.world` and `demo.test.character.editor.world`. Existing `test.board` is the routing-tree fixture, so an entity-board helper must not collide with that name.
- **Reuse before adding; factor on repetition.** First reuse existing fixtures and extend them where a parameter makes them fit (for example `test.screen` variants for non-zero origin, a reused board, or a second screen; `db.entity.editor.fixture` for add/reset/rows-of). Add a new helper when a setup repeats across sibling tests (ADR-0118's ≥3 rule) or when a generic shape (the standalone/mounted morph fixture) recurs broadly across files.
- **Keep subject-matter transactions inline.** Direct `db.transact` stays in transaction-log, constraint, undo/conflict, branch/merge, history-seeding, mutation-as-behavior (slideshow remove/re-seed, match3 swap/deal, editable-table edits, form/editor command transitions), spy-hook, malformed-data, and one-off probe tests. A generic morph fixture may replace incidental morph plumbing inside those tests without replacing the behavior-protecting writes.
- **Preserve every assertion and all coverage.** This is a test refactor: no behavior changes, no dropped assertions, no reduced interaction coverage, no changes to application vocabulary or constructors. Screenshot goldens must stay byte-identical; a paint drift means a fixture accidentally changed behavior and must stop the work.
- **Scope is the `.mnt` test runner layer only.** Do not touch `src/test_fixtures.mnt` or the Rust `fixture_machine()`/driver fixture seam (ADR-0170/0171); that is the native runtime machinery fixture, a separate layer. This workstream changes `mnt/stdlib/*.mnt`, `mnt/demo.mnt`, and any fixture helpers owned by those files.

## Migration inventory (starting point)

- **Reuse existing fixtures.** Replace hand-rolled screen/board setup with `test.screen` (or its small companion) in `db.mnt`'s `db.command.execute`, `ui.mnt`'s `ui.screen.move` / `ui.screen.navigate` / `ui.screen.of` / `ui.screen.presenting` / `ui.screen.activate` / `ui.view.complete` / font tests, and `demo.mnt`'s `demo.screen.query`. Reuse `db.entity.editor.fixture` in `db.entity.editor.add`, `.reset`, and `.rows.of` (parameterize the editor size/state as needed).
- **Generic `test.*` helpers.** A standalone morph fixture (`uuid.now` + view/value/size, optional position/parent) is the highest-volume repetition across core, db, ui, media, and demo render/command tests. Decide its exact name, arities, and whether it writes required attrs directly or applies a pure create/spawn batch.
- **Stdlib domain fixtures.** Repeated worlds: `repl.session` bootstrap plus `repl.entry` records; `bitmap` size/encoding/data entities; `pattern` entities; `sound` entities (five required attrs); `song` entities (rate/frames/events); `color.theme` four-slot entities; `ui.picker` parent-board + labelled-row morphs + picker morph; `db.tx.history.view` screen/history-morph setup (history-seeding transactions stay inline).
- **Demo world fixtures.** `demo.test.slideshow.world` for the slideshow command/view/remote suite; `demo.test.match3.world` for the match-3 render/click/undo suite; `demo.test.db.entity.table.world` (or morph/subject helpers) for the table command and gesture suite; `demo.test.form.bitmap.world` and `demo.test.form.pattern.world` for form render/input/commit tests; `demo.test.bitmap.editor.world` and `demo.test.pattern.editor.world` for the editor render/deliver/command tests. Single-use cases (gallery style specimens, animation views, palette pair if it stays at two tests) stay inline per ADR-0118 unless a generic morph fixture is enough.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The generic `test.*` fixture vocabulary.** Exact names and signatures for the standalone/mounted morph fixture (and any screen/board companion), where they live, how they represent optional extra data/params, whether they stamp `db.schema(ui.morph())` membership (ADR-0295) or write only what the test needs, and whether they apply the pure `ui.morph.create`/`ui.morph.spawn` batch or transact literal triples. State how `test.board`'s existing name is avoided and whether the helpers document optional `test()` attrs or rely on consumer coverage.
- **Domain fixture placement and contract.** Which fixture helpers become documented entries in their owning stdlib files, their naming (`family.fixture` versus another namespace), their doc/executable-test obligations, and how much parameterization (geometry, data, selection, extra attrs) each takes without becoming a second application API. State the rule for when a sibling-test repetition earns a domain fixture versus when the generic morph helper suffices.
- **Demo world fixture boundaries.** Exact `demo.test.*` worlds and their output slots/parameters for slideshow, match3, editable table, forms, and bitmap/pattern editors; which of the repeated writes are fixture setup versus subject-matter transitions; and whether any of the existing `demo.test.*` fixtures should be widened or left untouched. Confirm that this workstream adds no demo application vocabulary and no constructors.
- **Constructor versus fixture boundary.** Restate the `db.create`/`db.create.type` registry as application flow, not fixture machinery: which existing tests legitimately execute constructors (the constructor/open-menu tests), whether any migration candidate should use an existing constructor (and why not, if it adds selection/cascade/undo side effects), and confirm no new constructors are registered for tests.
- **Migration acceptance and documentation.** The final classification of migrated versus retained inline transactions, how the new fixture vocabulary is documented in `docs/testing.md` / `docs/stdlib.md` (if at all), whether ADR-0118 or ADR-0064 needs an amendment pointer, and what backlog remainder (if any) is recorded for deliberately deferred single-use or niche cases.

## Slices

1. **ADR: `.mnt` test fixture taxonomy** — record the fixture/constructor boundary, the generic `test.*` helper contract, domain and demo fixture placement/naming, documentation/test obligations, and migration acceptance rules; amend ADR-0118/0064 pointers if needed and update the DESIGN ADR index.
2. **Generic fixtures and existing-fixture reuse** — add the core `test.*` morph/screen helpers, reuse and extend `test.screen`, reuse `db.entity.editor.fixture`, and migrate the non-demo generic test sites named in the inventory; verify every migrated test's assertions are unchanged.
3. **Stdlib domain fixtures** — implement and migrate the repl session/entry, media (bitmap/pattern/sound/song/theme), `ui.picker`, and `db.tx.history.view` fixtures; keep transaction/constraint/history-seeding behavior tests inline.
4. **Demo world fixtures** — implement and migrate the `demo.test.*` worlds for slideshow, match3, editable table, forms, and bitmap/pattern editors; keep mutation-as-behavior transactions inline and leave single-use cases inline unless the generic morph fixture handles them cleanly.
5. **Docs, backlog, and landing** — document any new public fixture vocabulary in `docs/testing.md` and `docs/stdlib.md` as the ADR decides; mint backlog items for any deferred remainder; run the gates; reconcile `docs/DESIGN.md` ADR/backlog indexes; hand off for review.

## Out of scope

- Changing application behavior, constructors, commands, view rendering, or screenshots.
- The Rust runtime fixture machine (`src/test_fixtures.mnt`, `fixture_machine()`, `driver_tests`) or browser e2e probes.
- Removing or reducing assertions, test attrs, golden carriers, or coverage to simplify fixtures.
- A general test-runner or rollback redesign (ADR-0064 already provides the isolation).
- Promoting test fixtures into the user-facing `db.create` constructor registry.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Goldens must remain byte-identical; no wasm/browser gate is expected unless a transitive change requires it.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for the reserved range and any backlog index rows created/closed.
- `docs/testing.md` — the fixture-helper vocabulary, placement/coverage convention, and the constructor-versus-fixture boundary if the ADR records standing policy.
- `docs/stdlib.md` — any new documented fixture entries or fixture-family notes (only if the ADR puts them in the documented language surface).
- `mnt/stdlib/core.mnt`, `db.mnt`, `ui.mnt`, `media.mnt`, `repl.mnt`, and `mnt/demo.mnt` — fixture helpers and migrated test attrs, entries kept sorted by ident and formatted.
- ADR amendments/pointers as decided (ADR-0064/0118) — append-only, not rewrites of historical records.
- Any deferred work minted as backlog items with index rows; `docs/workstreams/mnt-test-fixtures.md` is this charter (status recorded at merge).
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.

Status: merged into main on 2026-12-21.
