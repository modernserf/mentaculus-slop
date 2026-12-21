# ADR-0064: Per-test rollback in the glossary test runner

- **Status**: Accepted
- **Date**: 2026-12-02

## Context

The glossary test runner (`run_test_attrs`, `src/glossary.rs`) executes every `test()` attr clause on **one shared machine**, in EAVT datom order, loaded from `docs/glossary.mnt` and `docs/demo.mnt`. `for_each_solution` checkpoints only the execution state (predicates, choicepoints, subst, resuming) — by design, since transactions are effects under [ADR-0011](0011-effects-and-cancellation.md)'s model and are never rolled back by backtracking. Everything else a test does therefore **persists** into every later test: database writes, entropy draws (`uuid.now`, `random`, transaction-id stamping), ident-table registrations.

The consequences, all live today:

- Tests restore shared state manually — the demo tests' trailing `demo.editor.clear(e, ui.morph.value())` lines — a discipline enforced by review, not machinery.
- A test that throws mid-way leaks its writes into every later test: failures cascade, and the failure messages point at the wrong test.
- `random` draws are cumulative across the suite: a test's draws depend on what ran before it, so a `random`-using test is order-dependent and not individually repeatable. (`uuid.now` and transaction ids stamp clock UUIDv7s via `ids::now_v7` — unique regardless of position, so they carry no order dependence.)
- The runner's own effects paragraph asked for "its own fixture story" for write-side assertions — but the story already grew organically: demo entries ([ADR-0058](0058-demo-data-as-source.md)) mint per-test state entities via `uuid.now` and assert through `db.datom`, writes running through the base command handler ([ADR-0049](0049-command-approval-flow.md)). The paragraph is stale; the machinery it wanted is one snapshot away.

## Decision

The runner snapshots the machine before each test clause and restores it after:

1. **What is snapshotted**: `db`, `checkout`, `view` (persistent collections — the clones are cheap), the ident table, the draw source (`rng`, the splitmix64 state behind `random`/`random.in_range`), and scheduler residue (tasks, drives, detours, guard state). The test's outcome is captured _before_ the restore, so failure details render against the failing state. `uuid.now` and tx ids need no snapshot — they stamp clock UUIDv7s, unique regardless of position.
2. **The fixture rule becomes "mint fresh, touch nothing shared."** A test needing mutable state transacts a fresh entity minted by `uuid.now`. Manual restoration is deleted from `docs/demo.mnt`, not imitated — cleanup code is redundant under rollback and its presence suggests the wrong discipline.
3. **The draw source is per-test.** Every test sees the same seed regardless of what ran before it: tests are order-independent, and a `random`-using test is individually repeatable. A test that must pin _specific_ random values provides a handler over the head — [ADR-0018](0018-random-source.md)'s seeded-handler pattern, in-language — rather than the runner establishing handlers. The runner never provides anything; the base environment is the test environment.
4. **The effects posture is restated**: writes already run at this layer (the base approver commits on the session basis — the loaded file _is_ the fixture), `uuid.now`/`random` draw from the checkpointed source, and the stale runner paragraph is rewritten to say so.

## Consequences

**Easier**: cleanup code disappears; independence is guaranteed by machinery rather than review discipline; a failing test cannot cascade into later tests; the suite's machine no longer accumulates a transaction per test; tests are repeatable individually, which makes the runner's failure output trustworthy.

**Harder / limits**: this layer structurally cannot test persistence-across-tests — by design; a claim about durable effects belongs to a higher tier (driver or browser tests). The snapshot must cover every mutable machine field, which is an ongoing obligation: a field added to `Machine` without joining the snapshot silently reintroduces order dependence. The snapshot/restore pair should live on `Machine` with a unit test that mutates each field group and asserts restoration.

**Follow-up work**:

- Implement `Machine` snapshot/restore; wire into `run_test_attrs`.
- Delete the manual restoration lines in `docs/demo.mnt`; rewrite the runner's effects paragraph.
- Land the interaction-test helper vocabulary (a screen-fixture helper and a deliver-event helper packaging the provide/use idiom) as glossary entries when the first batch of interaction tests lands — see [testing.md](../testing.md), and [ADR-0065](0065-gallery-boards.md) for the gallery side.
- Migrate the language-visible behavior tests from `src/interp/builtins.rs` onto their documented glossary entries (the migration rule in [testing.md](../testing.md)).

## Amendments

- **ADR-0192**: the view's clone is now cheap through a shared immutable `Arc<Checkout>` with copy-on-write on the task's own write, not through persistent collections; the snapshot/restore field contract and rollback isolation are unchanged.
- **ADR-0296**: the interaction-fixture follow-up landed as the `test.*` vocabulary (`test.screen`/`.at`/`.on`, `test.morph`, `test.deliver`) plus domain and demo fixtures beside their subjects; rollback isolation and the per-test snapshot contract are unchanged.
