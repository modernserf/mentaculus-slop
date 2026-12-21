# ADR-0118: Test factoring — one behavior per test, described; fixtures factored when splitting makes the repetition

- **Status**: Accepted
- **Date**: 2026-12-09

## Context

The corpus's test attrs grew into walkthroughs: the board/inspector interaction test in `docs/demo.mnt` is ~306 lines covering ten behaviors in one clause; `demo.character.editor.drag.move`'s test is six repetitions of the execute → read → assert triple differing only in the command and expected value; three glossary tests exceed 120 lines (`db.entity` 181, `db.entity.editor.submit` 147, `test.view` 120); on the Rust side `select_mode_is_machinery_policy` is ~460 lines and `the_basic_editors_walk_the_workflow` ~264. The runner already runs every test attr on an entity in datom order with per-test rollback ([ADR-0064](0064-test-runner-rollback.md)), and a `test` attr carrying exactly one ground string parameter is a described test whose description renders in place of the clause ([ADR-0072](0072-test-description.md)) — so splitting is supported machinery-side today. What was undecided: when to split, when to factor a repeated step into a helper predicate and where such helpers live, and whether failure disambiguation needs captions on individual assertions.

## Decision

**Split first: one behavior per test, described. Factor a fixture into a helper clause only when splitting made several sibling tests repeat it verbatim. No captions — the description plus one-behavior-per-attr makes them unnecessary.**

1. **The split bar is behaviors, not lines.** An attr that sequences multiple gestures or state transitions (arm select → pickup → copy → close; save → edit → set-replace → parse failure → recovery) splits at the behavior seams, each attr described (`test("pickup mounts the selection on the screen")::`) and self-sufficient: it re-establishes every datum it depends on, because the runner's rollback returns the machine to the pristine post-load state between attrs. Length alone does not split: a single render walk (apply the view clause once, decompose the tree, assert the regions) is one behavior regardless of assertion count — `db.entity`'s 181-line tree walk and `test.view`'s 120-line walk stay whole; their length is the tree, not a sequence. Failure disambiguation falls out: a failing attr's name _is_ the behavior that broke, so the assertion-caption question resolves to "not needed" — no optional message argument joins the assertion vocabulary, and no engine change lands.

2. **The description is the location mechanism.** Described attrs render their string in the view and the gate reports (ADR-0072), and the runner's outcome carries it. Datom order sorts described attrs alphabetically by description, not source order — order among attrs carries no meaning (independence is machinery), so descriptions are written to read as a list of the entity's behaviors, not as a numbered sequence.

3. **Factored fixtures are the consequence of splitting, not a goal in itself.** When the split leaves ≥3 sibling tests opening the same world verbatim (the inspector's screen/board/inspector/shape fixture; the character editor's morph-plus-synthetic-glyph fixture; the entity editor's subject-plus-editor fixture), the fixture becomes one helper clause the tests call, outputs-first per ADR-0006, mints targeting its head slots directly (the `test.screen` precedent — an effect's binding lands on the unification root, and the rollback makes the shared fixture free). Helper clauses live in the file of their subjects, under a `demo.test.*` namespace in the demo file (the gallery's `demo.test.specimen` namespace) and beside their subject family in the glossary (`db.entity.editor.fixture` — the `test.*` family stays the generic interaction fixtures: `test.screen`, `test.deliver`). A test that is not split keeps its fixture inline: self-containment is worth more than deduplication until a split makes the repetition.

4. **The same convention in Rust.** A walkthrough `#[test]` splits into one `#[test]` per behavior — the function name is the description — with a shared setup `fn` re-establishing the staged state each behavior needs (driver, demo seed, navigation, select-mode arm). Rust tests are process-independent already; the only factoring is the staging prefix the split makes repetitive.

## Consequences

- The named walkthroughs land split: `drag.move`'s six repetitions become three described attrs (advance/bearing/baseline — the repetition was really three behaviors), the inspector walkthrough ten, the submit test nine, and the two Rust walkthroughs one test per stage, each re-arming its own state.
- The cost is deliberate re-staging: a behavior that depended on a walkthrough's earlier stages now re-establishes them (arm select, press-select, drag to the reference position). That code is the test's own arrangement, named and local — cheaper to trust than an implicit prefix consumed from 200 lines up.
- The runner, `test.view`, and `glossary_test_attrs_pass` need nothing: multiple described attrs per entity are the supported shape (ADR-0071's one row per test attr in datom order; the deliberate-fail specimen exemption is by entity and unaffected).
- The convention governs new tests: write the behavior, describe it, keep it self-sufficient; split when a second behavior shows up; factor the fixture when the split makes the third repetition.

## Amendments

- **ADR-0296**: the fixture rule's concrete vocabulary — generic `test.*` helpers, `<family>.fixture` beside subjects, and `demo.test.*.world` demo worlds — with optional `extras` pairs and the constructor-versus-fixture boundary. The ≥3-sibling repetition bar stands.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
