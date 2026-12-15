# ADR-0192: Shared immutable task read views — `Arc<Checkout>` with copy-on-write on the task's own write

- **Status**: Accepted
- **Date**: 2026-12-15

## Context

[ADR-0045](0045-prototype-task-scheduler.md) decision 6 gave every task a database read view: a basis checkout captured at fork and advanced only by that task's own writes. A write by another task stays invisible to a parked reader. `Machine.view` and `ParkedTask.snapshot` implemented that view as a full `Checkout` value — four `BTreeSet` indexes over the loaded corpus (5.6k–8.1k datoms in the demo-bearing machine) — deep-cloned at every task capture, fork, and `for_each_solution` checkpoint.

The test-performance triage isolated that clone as the dominant cost after the loader fix: 48–50% of the route-publication sweeps' time, with 12,896 view clones in the `rules` sweep and 23,707 in `nested`. The expanded inspector tree took ~61–64s isolated largely because recursive multi-clause dispatch forks heavily and every fork cloned the whole checkout.

## Decision

**Task read views are immutable basis snapshots shared through `Arc<Checkout>`; mutations only ever replace the handle on the task's own write.**

1. **Representation.** `Machine.view` and `ParkedTask.snapshot` (and `ParkedQuery.view`, carried through `Solutions::park`/`Machine::resume_query`) become `Arc<Checkout>`. The `Checkout` itself keeps its ordinary `BTreeSet` indexes and read interface; deref coercion leaves every read site (`attr_values`, `datoms`, `entities_by_value`, `recorded_attr_ids`) unchanged.
2. **Sharing points.** All read-side snapshots clone the handle, never the indexes: `capture_task`, `fork_alternative`, `for_each_solution`'s saved view, `Machine::ask`'s initial view and `load_machine_with`'s advance, and `Machine::clone` (hence `snapshot`). The four measured clone sites are the task capture, the forked child, the drive checkpoint, and `ParkedTask.snapshot`; all now share the same immutable allocation while no write intervenes.
3. **Copy-on-write advance.** The sole mutation point is the task's own successful write advance. After `db.transact` commits, `Machine::transact` installs `Arc::new(self.checkout.clone())`, a fresh immutable snapshot of the advanced session basis. Nothing mutates a `Checkout` reached through a shared `Arc` — `self.checkout` remains the separate mutable session basis — so aliasing is impossible by construction: a sibling fork or parked task keeps its older handle and never observes the write; a fork made after the write inherits the advanced handle; the writing task's subsequent reads see its own datom. `Machine::snapshot`/`restore` (ADR-0064) still capture and restore the handle as a field; a later write replaces the restored handle rather than mutating its shared contents, so rollback isolates db, checkout, and view.
4. **Rejected alternatives.**
   - **Persistent `im` collections inside `Checkout`.** Would make every index insert/remove structurally shared and make all clones cheap, but rewrites the four `BTreeSet` index implementations and their range/removal paths across `src/db.rs`, and changes write-path cost for every transaction to solve a read-snapshot cost. The read view is immutable between own writes, so one `Arc` at the view boundary buys the same clone sharing for far less surface.
   - **Cloning `Checkout` only in `capture_task`/fork but not in drives.** Leaves `for_each_solution` and parked-query checkpoints paying the deep clone and does not address the measured sites uniformly.
   - **Sharing the mutable session `Checkout` behind a lock or refcount.** Would expose other tasks' writes and break ADR-0045 decision 6's spawn-snapshot semantics.
   - **Re-architecting query execution around per-call row materialization.** Out of scope; the scheduler already materializes rows at call time and only needs the view handle to be cheap.
5. **Adjacent scheduler clone costs.** After view sharing, the remaining route-sweep cost is genuine interpreter work (dispatch, unification, stored-clause reconstruction); the `ChoicePoint` vector / `Predicate` / task-predicate clones are not separately dominant in the post-change measurements and fall under the charter's out-of-scope general-interpreter optimization. They are deferred to a dormant backlog item with a reopen trigger rather than folded into this workstream. The existing dormant bytecode-compiler item (`#ff85b09bc78a`) already owns the stored-clause IR-cache deferral.

## Consequences

**Easier:**

- Fork-heavy code clones an 8-byte `Arc` header per task capture/fork instead of four index sets over thousands of datoms. Isolated route sweeps and glossary test attrs drop by an order of magnitude (recorded in [ADR-0193](0193-loader-basis-scan-and-golden-seam.md)).
- The read-view invariant is now explicit in the type: shared snapshots are immutable; the only advance is a fresh allocation.

**Harder:**

- A write still deep-clones the session checkout into a fresh `Arc` (one clone per own write); writes are rare relative to forks, and this is the deliberate copy-on-write cost.
- Anyone adding a new mutation of `Machine.view` must replace the `Arc` (`Arc::new(self.checkout.clone())`), never obtain `&mut Checkout` from the shared allocation. The `view` field is `pub(crate)` and tests pin the write-advance/isolation behavior, but this is a new discipline to keep.
- [ADR-0064](0064-test-runner-rollback.md)'s parenthetical calling the view's clone cheap via persistent collections is stale; ADR-0064's snapshot/restore contract itself is unchanged (see the amendment pointer there).

**Follow-up work:**

- Dormant backlog item for adjacent scheduler clone costs (choicepoint/predicate/task-predicate cloning) with a measured reopen trigger.
- Workstream measurement record and full-suite timings live in [ADR-0193](0193-loader-basis-scan-and-golden-seam.md).
