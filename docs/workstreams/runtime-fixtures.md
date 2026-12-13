# Workstream: runtime-fixtures

Charter (seeded from triage in the primary workspace): separate the three test layers currently tangled in `src/runtime.rs` — driver machinery, user-level feature walkthroughs, and demo boot/content checks — so runtime tests rely on a dedicated fixture machine instead of `demo.*` entities, feature semantics live in `.mnt` test attrs rather than native walkthroughs, and only a small, explicitly demo-coupled boot suite may depend on `docs/demo.mnt` content.

## Problem

`src/runtime.rs` is carrying tests from three different layers under one `#[cfg(test)]` module:

- **Driver/runtime machinery** — assembly, plane/frame behavior, delivery, focus translation, pan clamping, quiet-batch deltas, bit-identical repaint, chrome shadow, selection ring, embed, and drops.
- **User-level feature walkthroughs** — slideshow, basic editors, command editor, bitmap constructor, value/entity editors, REPL UI, query view, gallery, view-as, and inspector actions.
- **Demo boot/content smoke tests** — `seeds_and_renders_the_board`, seed-once behavior, demo navigation, and the wire boot/reload checks.

The demo namespace is acting as a global fixture. Roughly 50 of the 91 `#[test]` entries call `demo_entities()` or carry a `DemoSeed`; roughly 40 name a `demo.*` entity directly. Even tests whose actual claim is machinery — “the plane is the driver's,” “the shadow is `position + (3,3)`,” “a quiet batch emits nothing” — establish a world by resolving demo boards, morphs, and chrome. Editing demo content therefore breaks basic functionality tests, which is exactly the coupling this workstream removes.

The coupling is also visible in production shape: `DemoSeed` and `demo_entities()` live in `runtime.rs` although only tests consume them, and `src/render/mod.rs` test modules call `demo_entities()` too. The runtime is carrying a test fixture in its public surface.

This drifts from the documented layer contract. `docs/testing.md` describes `runtime.rs` tests as machinery tests — capture-set routing, the grab, pan clamps, quiet-batch rendering, bit identity — and assigns user-level interaction semantics to `.mnt` test attrs. Invariant 15 constrains Rust expectations to values read from the machine rather than transcribed demo values; it does not yet constrain demo _entity identity_, which is the remaining gap.

## Decisions already made at triage (do not relitigate)

- **The layer split is the fix; JavaScript e2e is not the destination for feature semantics.** Browser e2e asserts the shell loop — real input, convergence, persistence, reset — and deliberately does not assert handler internals or database transitions. Moving slideshow/editor/REPL walkthroughs to Playwright would be slower, less precise, more demo-coupled (e2e boots the real demo and currently navigates by real demo links), and would duplicate `.mnt` coverage. Feature semantics move to `.mnt` test attrs; a single thin e2e row is added only where the browser loop itself is the claim.
- **`runtime.rs` tests become fixture-driven machinery tests.** They establish their own screen, board, morphs, views, and commands from a test-only source, using `fixture.*` identifiers and never resolving `demo.*` entities.
- **Demo content is not a test fixture.** `docs/demo.mnt` is application content. Only the demo's own `.mnt` test attrs, the screenshot goldens, and a small allowlisted demo boot suite may depend on its names or shapes. Basic machinery tests must survive any demo edit.
- **A separate fixture machine preserves ADR-0087.** Add `fixture_machine()` beside `template_machine()`, loading the glossary plus a test-only fixture source once per run and cloning it per test. Keep `template_machine()` for the allowlisted demo boot suite and screenshot paths.
- **Fixture vocabulary is minimal and test-named.** The fixture source provides `ui.screen.root`, a fixture board, fixture morphs, and only the views/commands the machinery tests actually need: a plain box view, an editor view, a chrome view, a tear/drop view, and an embed view. Core `ui.*` commands are preferred; a fixture command is added only when the machinery claim needs one. Fixture entries never enter `docs/demo.mnt`.
- **Feature walkthroughs are deleted or migrated, not preserved wholesale.** The slideshow editor and remote already have strong `.mnt` tests on their feature entities; the runtime walkthroughs are mostly duplicates of that handler contract plus compositor staging. Delete the duplicates, migrate only genuinely missing semantics into the owning entity's test attrs, and keep runtime tests that prove the delivery path with fixture views.
- **The demo boot suite stays deliberately content-coupled but narrow.** It asserts boot/seed/render/serialize and quiet-batch behavior, not “19 morphs,” home-link order, or other content counts. Content shape assertions belong in `docs/demo.mnt`’s own tests or the goldens.
- **The perf probes are probes, not assertions.** The three `#[test]` benchmarks that load `load_disk_machine()` and present demo gallery boards leave the ordinary `cargo test` surface or become explicitly ignored; they may use demo content because their subject is a measurement, not a contract.
- **The boundary is enforced, not merely documented.** Either split the runtime test module into a fixture-only `driver_tests` module and an allowlisted `demo_boot_tests` module, or add a source-scanning drift test that fails when the fixture-only module names `demo.` or calls `demo_entities()`. The same treatment eventually applies to `src/render/mod.rs`’s `demo_entities()` callers.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The fixture seam and its source.** Where the test-only source lives (`src/test-fixtures.mnt`, `tests/fixtures.mnt`, or an in-crate constant), how `fixture_machine()` loads and caches it, whether fixture entries get any parser/validator coverage, and how the fixture source stays out of the browser boot and the documented language surface. Name the Rust fixture helpers (`fixture_driver`, `fixture_entities`, etc.) and their stable ids.
- **The fixture vocabulary contract.** Which entities and views are genuinely shared machinery fixtures, their names and namespaces (`fixture.*` versus another test namespace), the unavoidable `ui.screen.root` singleton, and whether fixture views should live in a separate source or under `#[cfg(test)]` support. Include the fixture command boundary: core `ui.*` commands first, fixture commands only with a stated machinery claim.
- **The migration inventory and the fate of each runtime test.** Classify every test into machinery-test / feature-test / demo-boot / delete / perf-probe; identify which feature gaps actually need new `.mnt` attrs versus which runtime tests are redundant; identify which machinery tests need a fixture view versus a pure datom fixture; and name the e2e row, if any, that earns a place.
- **The boundary guardrail and the demo boot suite’s exact claims.** Module split versus source scan, the allowlist, what the boot suite may assert (non-empty render, no warnings, quiet second render, log serialization, seed-once), and how `DemoSeed`/`demo_entities()` retire or move to test support. State whether `src/render/mod.rs`’s demo fixture use is migrated in this workstream or recorded as follow-up.
- **The `.mnt` destination for feature tests.** Which feature walkthroughs migrate into existing entity test attrs versus new attrs, how fixtures/mints are staged under the runner’s rollback, and the convention for deleting runtime duplicates without losing unique coverage. The slideshow pair is the first worked example.

## Slices

1. **ADR: the test-layer split and the demo boundary** — the layer policy, the “demo content is not a fixture” rule, the fixture machine seam, the feature-tests-to-`.mnt` decision, the e2e thin-row posture, and the enforcement plan. Update the ADR index in `DESIGN.md`.

2. **Fixture seam + guardrail** — add the test-only fixture source, `fixture_machine()`, `fixture_driver()`, and the minimal fixture entities/views; split or annotate the runtime test module; add the drift/source-scan guardrail. No demo references in the fixture-only module.

3. **Machinery migration** — move the machinery tests onto fixtures: assembly/plane, quiet batches and bit identity, delivery drops, focus translation, caret hoisting, pan clamping, chrome shadow/suppression/failure containment, select-mode ring/policy, embed, and tear/drop dispatch. Preserve each test’s claim; delete content-derived counts and demo-specific coordinates where the fixture does not need them.

4. **Feature migration and demo boot suite** — delete runtime feature walkthroughs that duplicate `.mnt` tests; add the genuinely missing feature attrs on their owning entities; reduce the demo boot tests to the allowlisted structural/serialization claims; move or ignore the perf probes; record any `render/mod.rs` follow-up.

5. **Docs + landing** — `docs/testing.md` gains the fixture rule and the demo boundary invariant; `docs/DESIGN.md` records the ADR index lines and any testing-policy summary; `docs/WORKPLAN.md` gets the landed row. If an e2e row lands, `web/README.md` and the drift test move with it. Prettier over the lot.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. If any browser probe or helper changes, `npm run test:e2e` (or the documented equivalent) is also expected. No goldens should change from this workstream; if a fixture migration causes a paint change, stop and record why before re-blessing.

## Shared-file sync (at merge)

- `docs/testing.md` — the fixture rule, the demo-content boundary invariant, the runtime-test layer description, and the browser-e2e thin-row wording.
- `docs/DESIGN.md` — the ADR index lines and any testing-policy summary entry.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/glossary.mnt` / `docs/demo.mnt` — only the test attrs migrated to their owning entities; no fixture entities in the demo file.
- `src/runtime.rs`, `src/glossary.rs` (the fixture seam), and, if touched, `src/render/mod.rs`.
- `web/README.md` — only if an e2e row lands and its `check` names change.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters. `docs/workstreams/runtime-fixtures.md` itself is this charter.

Status: merged into main on 2026-12-13.
