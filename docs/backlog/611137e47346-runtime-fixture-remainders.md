# #611137e47346 — Fixture-only route corpus

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0170, ADR-0171; ADR-0277, ADR-0278, ADR-0292, ADR-0296 (the superseded table half)
- **Depends on**: —
- **Blocks**: the demo boundary invariant's completion

## Task

The runtime-fixtures split recorded two follow-ups under this item (formerly titled "Runtime fixtures: the table view and the route corpus"). Triage narrows it to the second one; the hash stays.

**The table half is superseded.** ADR-0170's deleted demo table tear/drop suite asked for a fixture table view. ADR-0277/ADR-0278 instead landed `fixture.tear`, `fixture.tear.sized`, `fixture.tear.override`, and `fixture.tear.drop` in `src/test_fixtures.mnt` with fixture-machine driver tests over the real compositor/delivery path (tear spawn, landing, decline, clause acceptance), and ADR-0292/ADR-0296 moved the inspector/entity-table tear and drop semantics into `.mnt` tests beside their subjects. The old suite's machinery claims are covered; a dedicated fixture table would duplicate them. Nothing is left to build for this half.

**The route corpus is the remaining work.** `src/render/mod.rs`'s `route_publication` module (the ADR-0067 differential corpus) still imports `template_machine()` and `demo_entities()`. `demo_view_trees_conform` and `wave2_demo_trees_conform` render demo morphs (link text/buttons, editor, card, shape, inspector, REPL); the synthetic-tree tests and the ignored perf probe use the same demo-bearing machine but build only synthetic trees. Migrate the module to `fixture_machine()`: the synthetic tests need only a machine swap, while the real-tree sweeps need fixture views and morphs in `src/test_fixtures.mnt` that preserve the presentation record ADR-0170 named. Keep the clause-vs-compositor comparison and the rule-facet coverage unchanged; no new standard vocabulary and no production route/compositor changes.

Once no `route_publication` test resolves demo entities, ADR-0171 decision 7's remaining half lands: `demo_entities()`/`DemoSeed` retire to `#[cfg(test)]` support (the demo boot suite in `src/runtime.rs` still uses them), and the guardrail comment there stops naming route publication as an exception. `docs/testing.md` Invariants 15/16 and the append-only amendment notes on ADR-0170/ADR-0171 must reflect the closed exception. The fixture-tree roster and those amendment details are the ADR question reserved as ADR-0309; decide them before the bulk fixture edit.

Non-goals: demo ident renames, new standard vocabulary, screenshot re-blessing, browser e2e changes, and any change to `ui.route.hit` or compositor hit-testing.

Close this item when the route corpus is fixture-only, the agreed fixture-tree coverage and doc/ADR amendments have landed, goldens are byte-identical, and the full gates pass.
