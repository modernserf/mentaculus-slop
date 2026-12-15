# ADR-0087: One template machine per test run — the shared fixture seam

- **Status**: Accepted
- **Date**: 2026-12-06

## Context

The `cargo test` suite has become slow again: 65s wall parallel, **253.4s serial** (measured with `--test-threads=1`; the per-test `--report-time` numbers from a parallel run inflate ~2× under 8-way contention and must not be read as CPU cost). The test-performance workstream's chunk-2/3 measurement isolated where that serial time goes.

The native harness's setup is [`glossary::load_disk_machine`](../../src/glossary.rs): read `docs/glossary.mnt` (716KB) and `docs/demo.mnt` (227KB), parse and interpret both onto one fresh machine. Parsing is cheap — the full glossary lexes+parses in 64ms (`render-glossary` measured end to end). The 2.16s (measured, single test run) is the **interpreter** applying the 944KB of transactions.

That 2.16s setup is paid again and again. Instrumenting `load_disk_machine` with a temporary counter and running the suite serially counted **87 load executions per suite run**: every runtime driver test's `driver()`, all 20 reconcile tests' `demo_machine()`, the emit tests, the doc_tests, and — inside a single test — `check_goldens`' per-scene `render_board`/`render_screen`, which each construct `Driver::new(load_disk_machine())` (the goldens test alone executes 13 loads; its 28.6s serial is 13 × 2.16s plus almost nothing else, confirming the attribution). 87 × 2.16s ≈ 188s ≈ **74% of the suite's serial execution** is re-deriving the identical starting state.

The fix candidate is sharing, and the measurement says sharing is nearly free:

- `Machine` is `Clone`; `Db::clone` deep-copies the `BTreeSet<Datom>` log (ADR-0064's snapshot clone) and rebuilds derived caches lazily. A clone of the fully-loaded machine measured **~0.2ms** — five orders of magnitude under the load.
- A clone of a just-loaded machine is semantically indistinguishable from a fresh load: `load_disk_machine` is a pure function of the two disk files, and every test receives a private machine it may mutate freely.

Two mechanical obstacles stand in the way of the obvious shape — one shared template, cloned per test:

- `Machine` is `!Sync` (so it cannot sit directly in a `std::sync::OnceLock` shared across test threads): `Db.sink` is `Option<Box<dyn LogSink>>`, and the trait object carries no `Send`. But the sink is `None` for every in-memory machine (ADR-0064 documents that the snapshot clone's only client clones in-memory machines), and the one implementor, `FrameLog`, is `std::fs::File + PathBuf + u32` — all `Send`.
- The per-scene loads hide inside production-shaped functions (`render_board`, `render_screen`) that take only a scene id and load internally, so a fixture-level seam cannot reach them without a signature change.

The alternative rejected: `thread_local!` templates (one load per test thread, ~8 per run). It avoids the `Send` question but keeps paying the 2.16s eight times and forks the fixture seam into per-thread state; the `Send` fix is one supertrait with a trivially sound justification. Also rejected: leaving it alone and optimizing the load itself — even a 2× faster load leaves ~95s of redundant re-derivation, and the load is paid once per run under sharing anyway.

## Decision

**Test fixtures share one template machine; every test and every scene clones it.**

1. **`LogSink: Send`** — the trait gains a `Send` supertrait (`pub trait LogSink: std::fmt::Debug + Send`). `FrameLog` is file-backed and `Send`; the boxed `None` case is vacuously fine. `Machine` (and `Db`) become `Send`. No unsafe anywhere; concurrent _use_ of a machine remains prevented by ordinary ownership.

2. **A template seam** in the test support layer (`glossary.rs`'s `#[cfg(test)]` support, next to `load_disk_machine`):

   ```rust
   /// The run-shared template: the disk machine loaded once per test
   /// binary, cloned per test/scene (~0.2ms) instead of re-derived
   /// (2.16s) — ADR-0087.
   pub(crate) fn template_machine() -> crate::interp::machine::Machine {
       static TEMPLATE: std::sync::OnceLock<std::sync::Mutex<Machine>> =
           std::sync::OnceLock::new();
       TEMPLATE
           .get_or_init(|| std::sync::Mutex::new(load_disk_machine()))
           .lock()
           .expect("template lock")
           .clone()
   }
   ```

   The clone holds the lock for its ~0.2ms; contention across 8 test threads is noise. `load_disk_machine` stays public for production callers and any test that genuinely wants a second independent load.

3. **`render_board`/`render_screen` take the machine** — `render_board(machine, scene)` / `render_screen(machine, screen)` instead of loading internally. Every caller passes what it would have loaded: the CLI subcommands pass `load_disk_machine()` (behavior unchanged), `check_goldens` passes `template_machine()` per golden scene — preserving today's one-fresh-machine-per-scene semantics exactly, with no scene ever seeing another's transactions.

4. **The mechanical sweep** — every test call site of `load_disk_machine()` (`runtime::tests::driver`, the `demo_machine()` helpers in `reconcile`/`emit`, the doc_tests, the route-publication tests) switches to `template_machine()`.

`render_isolated` and the driver tests need no change beyond the source of the machine: `Driver::new` takes the machine by value as before, now receiving a clone.

## Consequences

- The suite's serial floor drops by ~188s → **~65s serial** (87 clones ≈ 18ms + one 2.16s load per run), projecting to a **~15–18s parallel wall** once implemented (chunk 4 re-measures; the remaining serial mass is genuine interp work — the route-conformance sweeps in `render::route_publication` and the driver walks — not setup).
- The dev-loop property is kept: the template is loaded **from disk once per test-binary run**, so editing `docs/glossary.mnt` and re-running tests still picks the edit up rebuild-free (the property `load_disk_machine`'s doc states); the drift tests continue to pin the bundled copies.
- Test isolation is unchanged — stronger, formally: every test already received a private machine; now that privacy is a measured 0.2ms clone of a bit-identical state rather than a re-derivation that could in principle drift between loads (it cannot today — the files are static — but the clone makes the sameness structural).
- `Machine: Send` becomes a crate-wide fact, usable by future multi-machine work (the web shell's per-window machines, batch tooling) without new unsafe or contortions.
- What gets harder: a `Mutex` in the fixture seam is a new lock in test code — acceptable at 0.2ms hold times, and the template must never be handed out by reference (it can't be; the lock guards it). The `render_board`/`render_screen` signature change touches the CLI paths and `check_goldens`; the re-bless flow must be smoke-tested in chunk 4 (`render-demo --bless` then a byte-identical golden check).
- The 2.16s load cost itself is now paid once per run and no longer worth optimizing for the suite's sake; if the boot path ever needs to be faster (REPL startup, wasm boot), that is a separate, non-structural matter with its own measurement.
- Measurement hygiene for the follow-up chunks: compare suites **serially** (`--test-threads=1`) or via wall-clock of the parallel run; per-test `--report-time` under parallelism inflates ~2× under contention and overstates per-test costs.
- **Measured outcome (chunk 4)**: serial 253.4s → 71.0s, parallel wall 64.9s → 40.0s (642 tests, 0 failed; re-bless byte-identical). The serial saving matches the projection; the parallel-wall projection (15–18s) did not — the largest remaining test (`demo_view_trees_conform`, 25.3s serial) is a single-test tail that bounds the parallel wall at ~25s regardless of thread count. See WORKSTREAM.md chunk 4 for the full breakdown.

## Amendments

- **ADR-0193**: `golden_scene` now takes the caller's fresh template clone instead of calling `template_machine()` internally; `check_goldens` scans the manifest from one template clone and passes a fresh clone per golden, dropping its duplicate `load_disk_machine()`.
