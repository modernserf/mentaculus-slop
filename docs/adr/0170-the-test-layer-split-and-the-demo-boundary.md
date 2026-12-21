# ADR-0170: The test-layer split and the demo boundary

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

`src/runtime.rs` carried one `#[cfg(test)]` module mixing three layers: driver/runtime machinery (assembly, planes and frames, delivery, focus translation, pan clamps, quiet-batch deltas, bit-identical repaint, chrome shadow, selection ring, embeds, tears and drops), user-level feature walkthroughs (slideshow, editors, command editor, bitmap constructor, value/entity editors, REPL UI, query view, gallery, view-as, inspector actions), and demo boot/content smoke tests. The demo namespace had become a global fixture: roughly fifty of the ninety-one tests called `demo_entities()` or carried a `DemoSeed`, and around forty named a `demo.*` entity directly. Tests whose claim was pure machinery — "the plane is the driver's", "the shadow is `position + (3,3)`", "a quiet batch emits nothing" — established their world by resolving demo boards, morphs, and chrome, so a demo content edit could break a basic functionality test. Production shape had drifted with it: `DemoSeed` and `demo_entities()` sat in `runtime.rs` although only tests consumed them, and `src/render/mod.rs`'s route-publication tests called them too.

This contradicts the documented layer contract in [testing.md](../testing.md): `runtime.rs` tests are **machinery** tests — capture-set routing, the grab, pan clamps, quiet-batch rendering, bit identity — while user-level interaction semantics belong to `.mnt` test attrs. Invariant 15 constrains Rust expectations to values read from the machine rather than transcribed demo values, but it did not constrain demo **entity identity**, which was the remaining gap.

The triage decisions that frame this ADR are settled and not relitigated here: JavaScript e2e is not the destination for feature semantics (it asserts the shell loop, not handler internals); `runtime.rs` tests become fixture-driven; demo content is not a test fixture; a separate fixture machine preserves [ADR-0087](0087-shared-template-test-machine.md)'s template seam; the fixture vocabulary is minimal and test-named; feature walkthroughs are deleted or migrated rather than preserved wholesale; the demo boot suite stays content-coupled but narrow; and the boundary is enforced, not merely documented.

## Decision

**The runtime test module is split into a fixture-only machinery suite and an allowlisted demo boot suite, and demo content stops being a general fixture.**

1. **The layer policy is binding.** A `runtime.rs`-adjacent driver test may assert only machinery claims and must build its world from the fixture machine. A claim that survives re-expression as a `test()` attr on a documented entity belongs in `.mnt` — the migration rule testing.md already states. Feature walkthroughs deleted by this workstream are the claim's `.mnt` test attrs first and the reachable entity second; a genuinely uncovered semantic is migrated onto its owning entity's test attrs, not preserved as a native walkthrough.

2. **Demo content is application content.** `docs/demo.mnt` is not a fixture. Only the demo's own `.mnt` test attrs, the screenshot goldens, and a small allowlisted demo boot suite may depend on its names or shapes. A basic machinery test must survive any demo edit.

3. **The fixture world is a separate machine.** `glossary::fixture_machine()` loads the glossary plus a test-only fixture source (`src/test_fixtures.mnt`, [ADR-0171](0171-the-fixture-machine-seam.md)) once per run and clones it per test, exactly the [ADR-0087](0087-shared-template-test-machine.md) seam. `template_machine()` (glossary plus demo) remains for the demo boot suite, the screenshot paths, and `render/mod.rs`'s route publication. The two machines never mix: no fixture entry enters `docs/demo.mnt`, and no fixture test resolves a demo entity.

4. **The boundary is enforced.** The fixture-only module is `driver_tests`; the demo-coupled boot suite is `demo_boot_tests`. A source-scanning drift test (`driver_tests::the_fixture_module_names_no_demo_entity`) reads `runtime.rs`, isolates the `driver_tests` module, and fails when it names a demo entity ident or the demo handle resolver. The enforcement is a test, not a review convention.

5. **The demo boot suite is deliberately narrow.** It asserts boot, seed-once, re-land, boot repair, render completeness, quiet second render, and log serialization. It does not assert content counts, home-link order, or morph geometry — those belong in `docs/demo.mnt`'s own attrs or the goldens. `DemoSeed` and `demo_entities()` remain only for this suite and for `render/mod.rs`'s recorded follow-up.

6. **The perf probes are probes.** The three `#[test]` benchmarks that load the disk machine and present demo gallery boards are `#[ignore]`d. Their subject is a measurement, not a contract, and they may use demo content when run explicitly with `--ignored`.

7. **The e2e posture is thin-row.** Browser e2e continues to assert the shell loop — real input, convergence, persistence, reset — and does not gain handler-internal or database-transition assertions. A single new e2e row is added only where the browser loop itself is the claim; no feature walkthrough moves into Playwright. No row was required by this workstream.

## Consequences

- A demo edit can no longer break a machinery test; conversely, a machinery edit is tested on a world that names no application content. The fixture source is the machinery tests' contract surface, and it is small enough to read in one sitting.
- The suite lost the feature walkthroughs as native tests. Their claims are carried by the owning entities' `.mnt` test attrs (the slideshow pair already had a stronger suite; the editors, REPL, gallery, view-as, and inspector actions have described attrs and delivered-event tests), and the driver tests that prove a delivery path use fixture views rather than the demo's. Redundant duplication was the point; whatever coverage the deletion removed without an `.mnt` attr is recorded in the workstream's migration inventory.
- The tear/drop table suite is not yet re-expressed over a fixture table view. The drop dispatch machinery remains covered by `a_bogus_view_slot_fails_the_stamp_decode`, the embed drop/put paths, and the `.mnt` drop-clause tests that stayed on their entities; a dedicated fixture table is a named follow-up rather than a silent loss.
- `src/render/mod.rs`'s route-publication tests still use `demo_entities()` and `template_machine()`. That is recorded as a follow-up: the route corpus's demo trees are a presentation record ([testing.md](../testing.md) Invariant 15's tail), and re-expressing them over fixtures is a separate slice.
- The ignored perf probes no longer sit on the ordinary `cargo test` surface; their numbers remain reproducible with `cargo test -- --ignored bench_`.

> **Amendment (2026-12-21, [ADR-0277](0277-the-tear-off-landing-policy.md)/[ADR-0278](0278-the-tear-off-sizing-policy.md)/[ADR-0292](0292-the-cell-drag-drop.md)/[ADR-0296](0296-mnt-test-fixture-taxonomy.md)):** the tear/drop table half of the recorded follow-up is superseded: fixture tear views and fixture-machine driver tests now cover the tear/landing/drop machinery, and the inspector/entity-table semantics live in `.mnt` tests beside their subjects. The remaining route-publication half is narrowed in [#611137e47346](../backlog/611137e47346-runtime-fixture-remainders.md). This record keeps its text as history.

> **Amendment (2026-12-21, [ADR-0309](0309-the-route-corpus-fixture-roster.md)):** the recorded route-publication follow-up is closed: `src/render/mod.rs`'s route corpus renders only the fixture roster on `fixture_machine()` (no demo-tree exception remains), and `DemoSeed`/`demo_entities()` are `#[cfg(test)]` support for the demo boot suite alone (decision 7). This record keeps its text as history.
