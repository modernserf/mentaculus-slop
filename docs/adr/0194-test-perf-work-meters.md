# ADR-0194: Test-performance work meters and ignored timing probes

- **Status**: Accepted
- **Date**: 2026-12-15

## Context

[ADR-0193](0193-loader-basis-scan-and-golden-seam.md) removed the three measured test-suite bottlenecks (per-lookup checkout replay in the loader, whole-checkout clones on fork paths, and duplicate disk loads in the golden path), bringing the suite from 171.4s to ~9-11s parallel wall. Nothing yet prevents the same shapes from creeping back as the glossary, demo, and route corpora grow.

Wall-clock assertions are not the right guard here. The suite runs on shared machines and under parallel test scheduling; [ADR-0087](0087-shared-template-test-machine.md) records that per-test `--report-time` inflates ~2× under contention, and the repo has no CI test job — the merge gate (`bin/submit-workstream`) runs `cargo test` locally in a sandbox. A hard timing threshold would either be flaky or so loose it misses the regressions worth catching.

The failure modes that actually recur in this codebase are countable work shapes: a full `Db::checkout()` log replay per identifier lookup, a deep `Checkout::clone()` per fork/checkpoint instead of the shared `Arc<Checkout>` handle, a duplicate `load_disk_machine()` in a golden path, or an explosion in interpreter steps/forks. Those can be asserted deterministically, while real timings remain a human measurement surface.

## Decision

**Guard test performance with deterministic work-budget tests, and record wall time only through ignored `bench_*` probes.**

1. **Test-only work counters.** `src/perf.rs`'s `perf::count` module exposes thread-local counters — `db_checkouts`, `checkout_clones`, `disk_loads`, `asks`, `solver_steps`, `forks`, `writes`, `snapshots`, `view_clones` — accumulated only inside `count::record(|| …)`. Bumping is a thread-local active-flag check; in non-test builds the whole module compiles to inline no-ops, so instrumentation sites (`Db::checkout`, the manual `Checkout::clone`, `load_disk_machine`, `Machine::begin_query`/`step`/`fork_alternative`/`transact`/`snapshot`, and the shared-view helper) carry no release/wasm cost and need no `cfg(test)` gates. Thread-local state keeps parallel tests from cross-contaminating, and `record` restores enclosing state on exit or panic.

2. **Budget tests assert work invariants, not milliseconds.** The budgets are set generously above the measured baseline (~3× on step counts) so legitimate feature growth does not trip them; what fails is a return of the deep-copy/replay shape:
   - `glossary::tests::loader_compiles_without_checkout_replay` loads `docs/demo.mnt` over a populated glossary basis and asserts one `db_checkouts` at the public wrapper entry (zero per identifier lookup) and zero deep checkout clones in the loader.
   - `glossary::tests::glossary_test_attrs_pass` wraps the 512-outcome runner and asserts one boot checkout, zero disk loads, `view_clones >= forks`, deep checkout clones bounded by `snapshots + writes + 64` (the deliberate rollback/own-write/load-setup clones plus headroom, never per fork), and `solver_steps <= 100_000` (baseline ~30k).
   - `render::route_publication::synthetic_trees_conform` wraps the synthetic route sweeps and asserts zero DB replays and disk loads, deep checkout clones bounded by `asks + writes + snapshots + 64` (baseline: one per query entry, none per fork), `view_clones >= forks`, and `solver_steps <= 200_000` (baseline ~61k).
   - `emit::tests::screenshot_goldens_match` warms the run-shared template first (so the count is test-order-independent) and asserts `check_goldens` performs zero `load_disk_machine` calls, catching any reintroduced manifest/per-scene reload.

3. **Ignored timing probes are the measurement record.** The three existing `#[ignore = "perf probe, not an assertion; run with --ignored"]` render probes in `src/runtime.rs` stay. Four probes cover the suite's other measured hotspots: `glossary::tests::bench_template_load`, `glossary::tests::bench_glossary_test_attrs`, `render::route_publication::bench_route_sweep`, and `emit::tests::bench_check_goldens`. Each prints average wall time plus the work counts; run one explicitly with `cargo test <probe> -- --ignored --nocapture`. No wall-clock assertion is ever added to the ordinary `cargo test` surface.

## Measurement record

Measured 2026-12-15 on the sandbox host (10 logical CPUs), test profile `opt-level = 3`; the full-suite runs were sequential with no concurrent probes.

- Full suite: **713 passed, 7 ignored; 10.56s parallel wall, 20.51s serial (`--test-threads=1`)**. The four new tests are one ordinary budget test (`loader_compiles_without_checkout_replay`) and four ignored probes; the budget assertions add no measurable wall time.
- `bench_template_load`: **54ms/load** (3 fresh loads, 8093 datoms); per load `db_checkouts=1` (the boot materialization), `checkout_clones=2` (assemble + load view advance), `disk_loads=1`. The loader compile itself does no checkout replay.
- `bench_glossary_test_attrs`: **1.40s/run** (512 outcomes); per run `db_checkouts=1`, `checkout_clones=1437`, `solver_steps=30182`, `forks=8329`, `writes=912`, `snapshots=523`, `view_clones=34589`.
- `bench_route_sweep`: **1.39s total** (rules 309ms, nested 417ms, overlapping 134ms, assembled 254ms, tagged 275ms); `db_checkouts=0`, `checkout_clones=1920`, `asks=1920`, `solver_steps=60727`, `forks=18024`, `view_clones=62647`.
- `bench_check_goldens`: **1.46s/run** (25 goldens); per run `db_checkouts=0`, `disk_loads=0`, `checkout_clones=255`, `asks=185`, `solver_steps=1800`, `forks=1119`, `writes=42`, `snapshots=3`, `view_clones=2418`.

## Consequences

**Easier:**

- A reintroduced full-log replay in the loader, deep checkout clone on fork/checkpoint paths, duplicate golden disk load, or order-of-magnitude solver-work regression fails an ordinary `cargo test` run with the offending counts in the failure message.
- Human performance checks have a fixed, discoverable set of probes whose output includes both wall time and work counts, so a reviewer can see whether a slowdown is real work or machine noise.
- The guard stays deterministic and parallel-safe, consistent with the suite's determinism precondition; it adds no CI dependency and no timing flake surface.

**Harder:**

- The budget constants are tied to the current fixed corpora (glossary/demo for the test-attr runner, the synthetic route trees); a legitimate corpus or fixture expansion can require raising a budget, which must be done with a re-measurement rather than reflexively.
- Any new hot path worth guarding needs its own counter and a budget assertion at the seam that owns the work; the counters are test-only, so an integration/benchmark harness outside the crate's unit tests would need its own measurement.
- `perf::count` adds a small amount of instrumentation at core interpreter/db call sites; the active-flag check is cheap and compiled out of non-test builds, but the call sites remain part of the code's surface.

**Follow-up work:**

- None deferred: the implemented counters, budget tests, and probes cover the three measured bottlenecks from ADR-0193. New measured hotspots reopen their own budget assertions and probes rather than extending this ADR's list by default.
