# Workstream: test-perf

Charter (seeded from triage in the primary workspace): implement the test-performance investigation's findings — remove the loader's full-checkout replay per identifier resolution, make the interpreter's task read-view snapshots cheap so fork-heavy clausal code stops cloning the whole database, and clean up the redundant disk loads in the golden paths. This is the successor to ADR-0087's template-machine sharing: the suite that ADR-0087 brought to ~40s parallel has grown to **171.4s** (712 tests) as the glossary and demo corpora grew, and the remaining cost is now two algorithmic traps rather than fixture setup.

## Problem

Triage measurements on the current tree (10 logical CPUs, `cargo test -- -Z unstable-options --report-time`, test profile `opt-level = 3`; the three `bench_*` probes ignored):

- **Baseline full run: 171.4s wall**, sum of per-test durations 769s. Just 26 tests ≥ 1s account for 754s; 18 tests ≥ 10s account for 731s. The slowest are `demo_data_seeds_once_and_forks_skip_loudly` (150.8s), `demo_view_trees_conform` (139.4s), `synthetic_trees_conform` (76.7s), `glossary_test_attrs_pass` (61.4s), `durable_reload_log_serializes` (42.6s), `wave2_demo_trees_conform` (36.0s), `screenshot_goldens_match` (29.5s), plus a block of `emit`/`doc_tests` tests at ~17s each.
- Per-test `--report-time` durations inflate under parallel contention (e.g. `demo_view_trees_conform` is 61.9s isolated vs 99.6s in the fixed full run; `rollback_restores_state_between_tests` is 3.8s isolated vs 18.3s full). Isolated timings are the honest CPU-cost measure; full parallel wall is the gate measure.

### Root cause 1 — the loader replays the whole log per identifier lookup

`load_glossary_into`'s pass 2 calls `id_existing` (`src/glossary.rs`), whose fallback for any name not already in `pending` is `db.entities_by_value(DB_IDENT, ...)`. On `Db`, that delegates to `Db::checkout()` (`src/db.rs`), which **replays the entire log into fresh EAVT/AEVT/AVET/VAET indexes on every call**.

Temporary phase instrumentation (removed after triage) measured:

- Loading `docs/glossary.mnt` onto a fresh machine: parse 13ms, pass 1 7ms, pass 2 compile 5.8ms, transact 13ms — ~37ms total.
- Loading `docs/demo.mnt` onto the glossary basis: pass 2 compile **10.4s** against 3,394 datoms; **18.9–36.7s** against a basis already carrying faces/demo (5,698–8,139 datoms).
- A full `template_machine()` load took **10–15s**; cloning the loaded template afterward is only ~0.4–0.9ms.
- `demo_data_seeds_once_and_forks_skip_loudly`, which reloads demo definitions over growing bases, took **119s isolated**.
- `check_goldens` calls `load_disk_machine()` and then `golden_scene` calls `template_machine()` per golden, paying two full loads; `tmp_render_font_gallery` does the same.

A temporary candidate fix — pre-seeding `pending` once with the basis's `db.ident` records from `checkout.datoms(None, Some(DB_IDENT), None)` — reduced template init to **0.36–0.53s**, demo pass 2 compile to **~5ms**, `demo_data_seeds_once…` to **1.4s**, `durable_reload_log_serializes` to **1.5s**, `screenshot_goldens_match` to **2.7s**, `tmp_render_font_gallery` to **2.1s**, and the full test binary from **171.4s to 103.4s**.

### Root cause 2 — every task snapshot deep-clones the whole checkout

After the loader fix, the dominant cost is interpreter scheduling state. `Machine.view` is a full `Checkout` (four `BTreeSet` indexes over ~5.6k–8.1k datoms), deep-cloned in:

- `capture_task` (`src/interp/machine.rs`) — once per task capture;
- `fork_alternative` — once per forked alternative;
- `for_each_solution` — once per `list.collect`/`map.collect`/`collect_while` drive checkpoint.

Temporary instrumentation over the route-publication sweeps showed:

- `rules` sweep: 444 solves, 12,452 steps, **4,440 forks**, 8,012 task captures, **12,896 view clones = 1.59s of 3.34s (48%)**.
- `nested` sweep: **23,707 view clones = 3.39s of 6.81s (50%)**.
- Other measured pieces are minor: `stored_clause_body` ~2%, `call_clause` + rename ~2–3%, unification/occurs check ~2–3%.
- The route walk's recursive multi-clause dispatch forks heavily, so the expanded inspector tree (18 sections, 116 probe points, 1,392 solves) takes **~61–64s isolated**, ~45ms/solve, while tiny two-section trees are ~4–7ms/solve.
- `glossary_test_attrs_pass` after the loader fix is **~11.2s isolated**: 0.36s load, 10.3s solve over 512 test outcomes, with snapshots/restores only 0.5s total. Its slow clauses (`demo.inspector` repeated, `color.theme`, `type.check`, `color.editor`, `db.entity.editor.submit`, `demo.db.entity.table`) show the same fork-heavy pattern.

### Root cause 3 — duplicate golden-path loads

`emit::check_goldens` (`src/emit.rs`) loads the disk machine for the manifest, then every `golden_scene` clone-loads the template; `emit::tests::tmp_render_font_gallery` also starts from `load_disk_machine()` and then `golden_scene` uses `template_machine()`. This is now sub-second after the loader fix, but it is pure duplication and obscures which machine is the test fixture seam.

## Decisions already made at triage (do not relitigate)

- **Fix the loader by resolving existing identifiers from one basis scan, with identical semantics.** Existing `db.ident` records participate in resolution exactly as before (same name→id precedence, same reserved/core rules, same mismatch/collision/fork errors, same idempotent-load diff). No source-format, validator, idempotence, or error-message change; no new minting rule.
- **Make immutable task read snapshots cheap.** The reversal invariant is that a task's read view is an immutable basis snapshot advanced only by that task's own writes (`Machine::transact` advances `view` to the fresh session basis; forks inherit it). The workstream makes sharing that immutable snapshot cheap (implementation mechanism is an ADR question below) rather than re-architecting query execution. `Machine` rollback snapshots (ADR-0064) must continue to restore every observable field, including the view.
- **No coverage reduction.** The route differential corpus keeps its sweeps, the glossary candidate suites keep running every test attr, and goldens stay byte-identical. Speed comes from eliminating duplicated work, not from trimming assertions.
- **Cleanup rides the existing template seam.** Golden paths that need the demo fixture use the ADR-0087/ADR-0170 template seam rather than introducing a third loader or cache; `load_disk_machine()` stays for CLI and genuinely fresh loads.
- **Scope stays on measured hotspots.** Broad interpreter work (bytecode/IR caching for `stored_clause_body`, removing or optimizing the occurs check, redesigning the scheduler) is out of scope unless a slice's measurement shows it is required; if so it needs its own ADR decision in the reserved range.
- **Measure before and after, serially and in parallel.** Record isolated per-test timings and full-suite wall time (`--test-threads=1` and default), and do not treat parallel `--report-time` inflation as CPU cost (ADR-0087's measurement-hygiene note). Any new probes stay `#[ignore]` perf probes, not wall-clock assertions.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Snapshot representation and write-path semantics.** How should immutable task read views be shared: `Arc<Checkout>` in `Machine.view` with copy-on-write only at the own-write advance (`self.view = Arc::new(self.checkout.clone())`), persistent `im` collections inside `Checkout`, or another representation? State exactly which clones (`view` in `capture_task`/`fork_alternative`/`for_each_solution`, and `ParkedTask.snapshot`) share the handle, whether `Machine::clone`/rollback still yields independent snapshots, and whether writes/rollback can ever observe aliasing. Include the rejected alternatives and the expected effect on the two measured hotspots.
- **Whether adjacent scheduler clone costs are in this workstream or deferred.** `capture_task` and `fork_alternative` also clone `ChoicePoint` vectors/predicates and task predicates. After the view-sharing change, measure whether these remain material; if they do, decide whether they land here (with tests) or become a named backlog deferral with a reopen trigger.
- **Loader resolver shape.** Is the one-time `pending` seed the right implementation, or a dedicated `IdentResolver`/threaded checkout snapshot? Specify the behavior for duplicate/shadowed `db.ident` names (last-entity/first-entity rule must match today's `entities_by_value().first()`), unknown-ident errors, `load_disk_machine` vs `load_glossary_into` callers, and where regression tests (equivalence, fork/mismatch, idempotence, and optionally a load-time probe) live.
- **Golden-path machine seam.** Should `golden_scene` take a machine/session (so `check_goldens` and tests pass one clone each) or keep constructing one internally from `template_machine()` while `check_goldens` only drops its redundant `load_disk_machine()`? State the API change and the fresh-per-golden isolation guarantee (ADR-0101) both options preserve.
- **Regression meter and measurement record.** Whether to keep/add ignored probes (e.g. a template-load probe or route-sweep timer), where the before/after numbers live (ADR consequences and/or a notes section), and whether to refresh the stale `Cargo.toml` test-profile comment (`~18s` claim) with the measured steady-state result.

## Slices

1. **ADR: task read-view snapshots** — record the representation, sharing points, CoW write path, rollback isolation argument, and rejected alternatives; note any ADR-0064 wording the implementation makes stale. (A second ADR in the reserved range may record the loader resolver or measurement disposition if the answers above warrant it; unused reserved numbers are burned.)
2. **Loader identifier resolution** — replace the per-lookup `db.entities_by_value` fallback in `load_glossary_into`'s compile path with a single basis-ident scan or equivalent resolver; keep `id_existing`'s precedence and error semantics exact; add tests pinning existing-ident resolution, shadow/fork/mismatch behavior, reload idempotence, and the re-land/skip paths (`demo_data_seeds_once…`, `stale_vocabulary…`, `durable_reload…` stay green); measure template init, demo load, and full-suite wall before/after.
3. **Cheap task view snapshots** — implement the ADR's sharing mechanism in `src/interp/machine.rs` (and any `Checkout` support in `src/db.rs`); add engine tests pinning fork isolation (a write in one task is invisible to sibling forks, own-write view advance still visible to self, `for_each_solution` restores caller view, `Machine::snapshot`/`restore` rollback still isolates db/checkout/view); measure route sweeps and `glossary_test_attrs_pass` before/after; address any residual measured clone hotspot per the ADR.
4. **Golden-path load cleanup and measurements** — route `check_goldens`/`golden_scene`/`tmp_render_font_gallery` through the ADR-decided single-load/template seam so no test path double-loads the demo machine; keep goldens byte-identical (`screenshot_goldens_match` green); keep or add the ADR-decided ignored probes; record measured before/after numbers and update the `Cargo.toml` test-profile comment if stale.
5. **Docs, backlog remainder, and landing** — update `docs/testing.md` only where the measurement/fixture contract gains a decision; mint backlog items for any measured follow-up deliberately deferred (e.g. IR cache, scheduler clone costs beyond view sharing); ensure `docs/DESIGN.md` ADR index and any ADR amendment pointers are in the merge-time shared-file sync; run gates; hand off for review.

## Out of scope

- Trimming route-publication coverage, golden count, or glossary test attrs to make the suite faster.
- General interpreter optimization (bytecode/IR caching, occurs-check redesign, changing dispatch or unification semantics) beyond what the ADR range explicitly decides from measurement.
- Browser/wasm boot performance and repaint performance (separate workstreams; the loader fix will benefit boot indirectly but no shell changes are expected).
- Parallel-test scheduling policy or CI thread-count tuning.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test` (all 709+ tests green; the 3 `bench_*` probes remain ignored), `npx prettier --check "**/*.md"`. Goldens must remain byte-identical (a golden byte diff means an unintended behavior change — stop and investigate before re-blessing). No wasm shell rebuild is expected unless a transitive API change reaches it; if it does, `./web/build.sh` and `node web/smoke-node.cjs` join the gates.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index line(s) for the reserved range (and any ADR-0064/0087 amendment pointers).
- `docs/testing.md` — only if a decision changes the documented test/measurement contract.
- `Cargo.toml` — refresh the test-profile timing comment if the workstream updates it.
- `docs/adr/0064-test-runner-rollback.md` / `docs/adr/0087-shared-template-test-machine.md` — append-only amendment pointers only, if the ADR decides they are needed.
- Backlog items minted for deferred measured remainder (if any), and their `docs/DESIGN.md` index rows.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/test-perf.md` itself is this charter.

Status: merged into main on 2026-12-15.
