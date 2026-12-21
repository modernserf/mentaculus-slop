# Workstream: route-corpus-fixtures

Charter (seeded from triage in the primary workspace): finish the demo-boundary split by migrating [src/render/mod.rs](../../src/render/mod.rs)'s `route_publication` corpus off `template_machine()`/`demo_entities()` onto `fixture_machine()`, and close [#611137e47346](../backlog/611137e47346-runtime-fixture-remainders.md). Triage narrowed that item: its tear/drop table half is superseded by ADR-0277/0278/0292/0296, and only the route corpus remains.

## Problem

ADR-0170/0171 split the test layers and made demo content off-limits to machinery tests, but recorded `src/render/mod.rs`'s route-publication tests as the last named exception. Today `route_publication` imports `template_machine()` and `demo_entities()`; `demo_view_trees_conform` renders seven demo morphs (link text/buttons, editor, card, shape, inspector, REPL) and `wave2_demo_trees_conform` renders three more, while `synthetic_trees_conform` and the ignored `bench_route_sweep` use the same demo-bearing machine for synthetic trees only. `demo_entities()`/`DemoSeed` also stay public in `src/runtime.rs` because of those two render tests plus the allowlisted `demo_boot_tests`. The exception survives in `docs/testing.md` Invariants 15/16, in the fixture-module guardrail's comment, and in the consequences of ADR-0170/0171.

The fixture machine already exists ([src/test_fixtures.mnt](../../src/test_fixtures.mnt), ADR-0171), and its tear views and scroll views show how to add test-only views without new standard vocabulary. What is missing is a decision on the real-tree roster: ADR-0170 called the demo trees a presentation record, while the synthetic corpus already covers every rule facet of `ui.route.hit`. Deleting the real-tree sweeps would trade that record away; replacing them piecemeal without a roster would invent scope in implementation. ADR-0309 is reserved to settle it before the fixture edit.

## Decisions already made at triage (do not relitigate)

- **ADR-0170/0171's layer policy stands.** Machinery tests build their world from `fixture_machine()` and name no `demo.*` entity; demo content is application content. This workstream removes the last recorded exception, it does not narrow the rule to accommodate it.
- **The table half is closed.** ADR-0277/0278's `fixture.tear`, `.sized`, `.override`, and `.tear.drop` views plus fixture-driver tests cover the tear/landing/drop machinery; ADR-0292/0296 put inspector and entity-table semantics in `.mnt` tests beside their subjects. No fixture table view is built. The two accepted ADRs carry append-only amendment pointers from triage; do not rewrite their prose.
- **The differential claim is preserved.** `route_publication` compares the published `ui.route.hit` clause's winner against the compositor's hit test. Keep the tree/point/kind sweeps, the rule-facet corpus, and ADR-0194's deterministic work counters; only the machine and the real-tree fixtures change.
- **Synthetic tests need no new fixture data.** `synthetic_trees_conform` and `bench_route_sweep` build their trees from glossary idents and can switch machines unchanged. The demo-tree tests are the only ones needing fixture views/morphs.
- **Fixture additions stay test-only.** New views and morphs go into `src/test_fixtures.mnt` under `fixture.*` (or the unavoidable `ui.screen.root` singleton), with `db.doc`, pinned ids, and the ordinary loader path. No new standard vocabulary, no demo entries, no changes to `mnt/stdlib/*.mnt` or `mnt/demo.mnt`.
- **No production or visual change.** No edits to `ui.route.hit`, the compositor, the emitter, the runtime driver, or the browser shell. Goldens must stay byte-identical; this is a test-layer change.
- **`demo_entities()` retires to test support.** Once route publication stops calling it, it and `DemoSeed` become `#[cfg(test)]` support for `demo_boot_tests` only (ADR-0171 decision 7). Its guardrail comment stops naming route publication as an exception.
- **Close the item only at the end.** [#611137e47346](../backlog/611137e47346-runtime-fixture-remainders.md) stays open through the workstream; its file and DESIGN index row go away in the closeout slice once the corpus, docs, and amendments land.

## ADR question (decide in ADR-0309, don't relitigate the lean)

- **The fixture-tree roster.** Which fixture views and morphs replace the ten demo trees — keep them minimal (a tagged/capturing card, an editor, a link-bearing doc, and a chrome pane, for example) or mirror each demo kind so the presentation record stays as broad as before? Pin the exact `fixture.*` entries and the two real-tree test rosters, and state which coverage is intentionally dropped. Decide whether any demo-tree coverage remains as an explicit allowlist (lean: none) and how the fixture views carry the captures/tags/overlap shapes the sweeps need.
- **The record and its invariants.** Pin the append-only amendment text for ADR-0170/0171 and the exact `docs/testing.md` edits: Invariant 15's "demo-coupled assertions remain only …" sentence and Invariant 16's "recorded `render/mod.rs` route corpus" exception both change when the exception closes. Decide whether the module comment in `src/runtime.rs` and any `docs/workstreams/runtime-fixtures.md` historical note need pointers.
- **Proof and budget.** Record how the migrated tests still prove clause/compositor agreement over real view-produced trees and that ADR-0194's work meters and step budgets still hold on the fixture machine; wall-clock timings stay in `#[ignore]` probes only.

## Slices

1. **ADR-0309** — land the reserved-range ADR resolving the roster and amendment questions above, including the fixture entry list and the invariant edits; add its ADR index row in `docs/DESIGN.md`. No fixture data or test changes in this slice.
2. **Machine swap and fixture data** — move `synthetic_trees_conform` and `bench_route_sweep` to the fixture machine; add the ADR-decided fixture views and morphs to `src/test_fixtures.mnt` with pinned ids, docs, and any required `FixtureSeed` handles in `src/runtime.rs`. Keep the synthetic sweeps byte-for-byte equivalent in coverage.
3. **Real-tree migration** — re-express `demo_view_trees_conform` and `wave2_demo_trees_conform` over the fixture roster, keeping both clause-vs-compositor sweeps and the ADR-0194 counters. No `template_machine()` or `demo_entities()` remains in `route_publication`.
4. **Test-support retirement** — move `demo_entities()`/`DemoSeed` to `#[cfg(test)]` support for `demo_boot_tests`, update the guardrail comment, and confirm the driver fixture-module scan still passes.
5. **Docs, amendments, and closeout** — apply the ADR-0309 amendments to ADR-0170/0171, update `docs/testing.md` Invariants 15/16 and any references that still name route publication as an exception, run the full gates, confirm goldens are byte-identical, close [#611137e47346](../backlog/611137e47346-runtime-fixture-remainders.md) (file and index row), mint any newly discovered deferrals, and record this charter's status at merge.

## Out of scope

- The tear/drop table view and its superseded follow-up; ADR-0277/0278/0292/0296 are the record.
- New standard vocabulary, `mnt/stdlib/*.mnt` or `mnt/demo.mnt` edits, demo ident re-points, and golden re-blessing.
- Changes to `ui.route.hit`, the compositor's hit test, the emitter, the runtime driver, the browser shell, or browser e2e rows.
- Rewriting historical ADR prose beyond append-only amendment pointers, and reopening ADR-0170/0171's layer policy.
- Broad test-fixture taxonomy work beyond the route roster (ADR-0296 is landed).

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Screenshot goldens must be byte-identical; no wasm rebuild is expected for `#[cfg(test)]`-only changes. ADR-0194's work-counter assertions stay in the ordinary test run; timing probes stay `#[ignore]`d.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR-0309's index row and the backlog index row removal when the item closes.
- `docs/testing.md` — Invariants 15/16 and the headless-driver paragraph's exception list.
- `docs/adr/0170-the-test-layer-split-and-the-demo-boundary.md` and `docs/adr/0171-the-fixture-machine-seam.md` — ADR-0309's append-only amendment pointers; no rewriting of accepted prose.
- `src/test_fixtures.mnt`, `src/runtime.rs`, `src/render/mod.rs` — fixture views/handles, test-only support for `demo_entities()`/`DemoSeed`, and the fixture-only route corpus.
- `docs/backlog/611137e47346-runtime-fixture-remainders.md` — closed on landing (file deleted, index row removed); newly discovered deferrals minted as separate hash-addressed items with index rows.
- `docs/workstreams/route-corpus-fixtures.md` is this charter (status recorded at merge). Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.

Status: merged into main on 2026-12-21.
