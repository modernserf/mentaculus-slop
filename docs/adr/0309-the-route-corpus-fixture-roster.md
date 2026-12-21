# ADR-0309: The route-corpus fixture roster — closing the demo-tree exception

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[ADR-0067](0067-routing-publication.md) publishes the compositor's hit test as `ui.route.hit` clauses and pins the agreement with a differential corpus in `src/render/mod.rs`'s `route_publication` module. The synthetic corpus covers every rule facet — paint order, transparent middles, the wildcard overlay, the ancestor clip, zero sizes, half-open edges, deep nesting, overlapping siblings, tags, and the windowed bar/ring pairing. The real-tree sweeps (`demo_view_trees_conform` and `wave2_demo_trees_conform`) rendered demo morphs by resolving `demo_entities()` on `template_machine()`.

[ADR-0170](0170-the-test-layer-split-and-the-demo-boundary.md) and [ADR-0171](0171-the-fixture-machine-seam.md) made the fixture machine (`glossary::fixture_machine()` over `src/test_fixtures.mnt`) the world for machinery tests and made demo content application content. They recorded `render/mod.rs`'s route publication as the last named exception, kept `DemoSeed`/`demo_entities()` public for it, and left the real-tree roster undecided. Triage narrowed [#611137e47346](../backlog/611137e47346-runtime-fixture-remainders.md) to that corpus: the tear/drop table half is superseded by ADR-0277/0278/0292/0296, the layer policy stands, and the differential claim (clause winner equals compositor winner, the full point/kind sweep, the rule-facet corpus, and ADR-0194's deterministic work counters) is preserved.

## Decision

### 1. No demo-tree allowlist; the fixture roster replaces the presentation record

No real-tree route sweep renders a `demo.*` entity any more. The old corpus's structural shapes are re-expressed over fixture entries in `src/test_fixtures.mnt` under `fixture.*` (the existing `ui.screen.root` singleton remains the only unavoidable shared ident). Every new entry carries a pinned id and `db.doc`; the fixture source stays test-only (never bundled, never demo content), and no standard vocabulary changes.

**New fixture entries:**

- `fixture.board.route` — an unpresented board (`db.schema(ui.board())`, `db.label("route fixtures")`) parenting the new route morphs so the driver tests' presented-board and screen-chrome expectations stay untouched.
- `fixture.card` — a `ui.view()` over `value()`: one full-size section tagged `card`, capturing `{pointer.down, click}`, with a card rect and a value text; its handle selects the morph on click (`ui.screen.select`), mirroring the demo shape's click-to-select.
- `fixture.pane` — a `ui.view()` over `value()`: a panel-backed full-size section carrying nested tagged controls — click-capturing `browse` and `select` toggles (dispatching `ui.screen.mode.set`), a click-capturing `history` cell carrying a drag stamp (`ui.drag("history", fixture.card())`), a captureless `find` cell, a click-capturing `value` cell, and a click-capturing `view` cell — so the tag, capture, nested-tag, and drag-stamp shapes the inspector used are present as fixture views.
- `fixture.doc` — an entity with `db.label("Fixture Doc")` and a `db.doc` paragraph containing an entity `text.link(fixture.card(), ["the card"])` and an inert string link, so the stdlib `db.doc.view()` renders a non-capturing root with live tagged link overlays and drag stamps.
- `fixture.repl.session` and `fixture.repl.entry` — a `repl.session` with one `repl.entry` input, so the stdlib `repl.session()` view renders its scrolling transcript section, extent spacer, prompt, and the tagged `input` field capturing `{pointer.down, pointer.move, key}`.
- Morphs parented to `fixture.board.route`: `fixture.morph.link` (view `db.command()`, value `ui.screen.navigate(fixture.board.route(), {})`, `db.label("fixture link")`, 148×30), `fixture.morph.doc` (view `db.doc.view()`, value `fixture.doc()`, 232×100), `fixture.morph.card` (view `fixture.card()`, value `"route card"`, 96×40), `fixture.morph.pane` (view `fixture.pane()`, value `"pane"`, 136×208), and `fixture.morph.repl` (view `repl.session()`, value `fixture.repl.session()`, 288×144).

**Reused fixture entries:** `fixture.morph.editor` (`fixture.editor`, the field with its `field` tag and caret/selection walk), `fixture.morph.box.a` (`fixture.box`, the untagged capturing card), and the synthetic trees built from glossary idents.

**`FixtureSeed`** gains the five new morph handles `link`, `doc`, `card`, `pane`, and `repl`; its existing fields keep their names and meanings.

**The two real-tree rosters:**

- `fixture_view_trees_conform` (renamed from `demo_view_trees_conform`): `("link", seed.link)`, `("doc", seed.doc)`, `("card", seed.card)`, `("editor", seed.editor)`, `("box", seed.box_a)`, `("pane", seed.pane)`, `("repl", seed.repl)` — each rendered through `render_isolated` and swept point × kind against both `ui.route.hit` and the compositor.
- `wave2_fixture_trees_conform` (renamed from `wave2_demo_trees_conform`): `("pane", seed.pane)`, `("card", seed.card)`, `("box", seed.box_a)` — the gesture sweep (press, move, drag release, re-press/click, scroll, focused key) over the tag/capture/drag shapes.

The synthetic tests (`synthetic_trees_conform`, `wave2_assembled_conforms`, and the ignored `bench_route_sweep`) move to `fixture_machine()` with no tree or assertion changes.

**Intentionally dropped:** the second identical link-button render (the demo's two home links shared one `db.command` shape), the demo's specific labels and transcript entries, the inspector's full twenty-plus tag roster and exact geometry, and any assertion whose subject was demo content rather than routing shape. The shape coverage kept is: a command-button render with `{pointer.down, click}` captures; a link-bearing `db.doc.view` tree with tagged click overlays and drag-stamp sections under a captureless root; a tagged capturing card; an untagged capturing box; the field with `field` tag, pointer/key captures, and caret/selection; a nested-tag chrome pane with click-only captures, a captureless disabled tag, and a drag-stamped cell; and the scrolling REPL transcript with a tagged input field.

### 2. Proof and work budget

Both real-tree tests keep the full clause-vs-compositor differential: every section's rect probes (corners, center, interior points) × the whole routed kind sweep in `fixture_view_trees_conform`, and the scripted gesture sequence in `wave2_fixture_trees_conform`. `synthetic_trees_conform` keeps ADR-0194's work-counter assertions unchanged on the fixture machine: `asks > 0`, `forks > 0`, `view_clones >= forks`, zero DB replays, zero disk loads, deep checkout clones within `asks + writes + snapshots + 64`, and `solver_steps <= 200_000`. Wall-clock timings remain only in the `#[ignore]` `bench_route_sweep` probe.

### 3. Retirement of the demo handle surface

With no route test importing them, `DemoSeed` and `demo_entities()` become `#[cfg(test)]` support for `demo_boot_tests` only (the boot suite and its stale-definition probe). The guardrail comment in `src/runtime.rs` stops naming route publication as an exception: the boot suite is the sole exception outside the scanned `driver_tests` module, and the render route corpus is fixture-only. `docs/workstreams/runtime-fixtures.md` is another workstream's historical charter and stays untouched; this ADR and the amendments below are its record.

### 4. Amendments and documentation edits

Append-only amendment pointers are added to [ADR-0170](0170-the-test-layer-split-and-the-demo-boundary.md) and [ADR-0171](0171-the-fixture-machine-seam.md) stating that the route-publication exception is closed by this ADR, the corpus is fixture-only, and `DemoSeed`/`demo_entities()` are `#[cfg(test)]` boot-suite support. Their accepted prose is not rewritten.

`docs/testing.md` changes:

- The headless-driver bullet's tail becomes "`src/render/mod.rs`'s route corpus is fixture-driven and names no demo entity."
- Invariant 15's demo-coupled sentence becomes "Demo-coupled assertions remain only where demo drift is the declared signal: the demo boot suite (Invariant 16), the golden drift test, and the screenshot manifest (Invariant 6)."
- Invariant 16 drops "and the recorded `render/mod.rs` route corpus" from the demo-dependent list, leaving the demo boot suite, the demo's own `.mnt` attrs, and the screenshot goldens.

## Consequences

**Easier:** the demo boundary has no recorded test exception; editing `mnt/demo.mnt` can no longer change a route-publication sweep's world; `DemoSeed`/`demo_entities()` disappear from the non-test surface; the route corpus's real trees now document the fixture vocabulary rather than demo content.

**Harder:** real-tree route coverage is now maintained against the fixture roster; a new structural shape worth sweeping must be added to `src/test_fixtures.mnt` and the roster, which is the intended fixture friction. The fixture machine carries a dedicated unpresented route board so its morphs do not disturb the driver tests' scene expectations.

**Follow-up:** none created by this decision. The route corpus is complete and [#611137e47346](../backlog/611137e47346-runtime-fixture-remainders.md) closes with its landing.
