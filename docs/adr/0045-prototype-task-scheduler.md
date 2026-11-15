# ADR-0045: Prototype execution architecture — tasks, the cooperative effect-boundary scheduler, and the concurrency stance

- **Status**: Accepted
- **Date**: 2026-11-14

## Context

ADR-0022(b) shipped the kernel as a depth-first backtracking enumerator with a documented promise: "when effects land, ADR-0011's machinery (concurrent producers, cancellation at effect boundaries, production-order `collect_while`) is implemented over the same kernel", with v1 programs forbidden from relying on interleaving or cancellation. Wave 2 collects on that promise (work plan T1.3/T1.4), and the machine must be refactored before it can: today the `Machine` is one flat DFS walk — one goal deque, one choicepoint stack, one subst (`src/interp/machine.rs`) — with no unit a cancel flag could attach to and no place a scheduler could sit.

ADR-0011 already decided the _semantics_ of concurrency — tasks as the unit of solution computation, cooperative cancellation observed at effect boundaries, silent cancellation, collectors join, throw propagation as cancellation. ADR-0001 defers the deployment architecture (Rust server vs. WASM). What is missing is the prototype's _execution stance_: what a task is in the interpreter, when the scheduler may switch between tasks, how the solution-order contracts survive concurrent completion, and what the refactor guarantees about programs that use none of it.

Forces:

- **Observability is effects-only.** In a pure program, solution interleaving is unobservable (ADR-0022(b)) — completion order leaks only through the effect channel. The scheduler is therefore free, but its freedom must never show in results.
- **Order contracts are language contracts.** `list.collect`'s input order, `db.query`'s planner-deterministic order, and `collect_while`'s production order (ADR-0011 decision 7, ADR-0044 decision 5) are promises the engine must keep regardless of scheduling.
- **Handlers are dynamic scope, not message passing.** ADR-0034's splice semantics run the handler body in the sending context — there is no receiver task to route to, nothing to block on. Any queue-or-suspend machinery would contradict the decided resume rules.
- **Determinism is testability.** A scheduler whose interleavings vary run-to-run makes effect-ordering tests flaky. ADR-0018 decision 4 accepts scheduling-dependence of handler-call sequences _in the language contract_, which does not require the prototype's actual schedule to be nondeterministic.
- **ADR-0001 stays uninfluenced.** A single-threaded, portable executor keeps both deployment options open.

## Decision

### 1. The machine becomes a task table driven by a scheduler; a task owns its execution state

A **task** (ADR-0011 decision 2's notion) is one solution-branch's evaluation: its own goal deque, choicepoint stack, subst, cancel flag, and basis snapshot. The `Machine` shrinks to the task table, the shared environment (session clause store, ident table, session database, output sink), and the scheduler. The REPL's solution stream is the root task driven to quiescence; collectors spawn producer tasks and join them. The fork points are choicepoint alternatives: **sibling solutions of one goal are the concurrent units** ("solutions are computed concurrently" — language.md). Conjunction stays sequential in the narrow sense — goals in one body prove left-to-right (ADR-0022(b)'s wording survives narrowed); it is branches over one goal that interleave.

### 2. Single-threaded, cooperative: yield points are effect boundaries; the base policy is depth-first with switching

One OS thread; no preemption; no async runtime. A task runs until it terminates, produces a solution, or reaches an effect boundary. **Effect boundaries are the only switching points**: when a task reaches a send, the scheduler may step other ready tasks (fixed round-robin order) before resuming it — nested sends apply the same rule recursively. Everything else runs to completion, so sibling branches without effects deliver in branch order and the root enumeration order is unchanged. This one rule is what makes the refactor safe and useful at once:

- **Pure programs cannot observe the scheduler.** No sends means no switching; execution is exactly today's DFS. Existing DFS-order tests are the acceptance criterion (decision 5).
- **Effectful programs get real interleaving.** Sibling branches' sends interleave deterministically — the observable content of "solutions are computed concurrently", and the work plan's T1.4 deliverable.

Cancellation flag checks follow the same geography: a send is not serviced for a cancelled task — the task terminates there (ADR-0011 decision 2), which is also the stand-ins' check (ADR-0044 decision 7). The backtracking/quantum reaping ADR-0011 mentions as a liveness optimization is not built: an abandoned pure producer runs to termination and its discarded results are unobservable; join waits, correctly. Reaping quanta are future optimization, not semantics. One clarification pinned with the machinery (T1.3): **join drops cancelled tasks** — ADR-0011 decision 4's "the task is dropped" — a parked producer a collector no longer drives is removed, not stepped to termination. The no-reaping stance governs tasks in the scheduler's rotation that cancellation has NOT reached; drop-at-cancellation is what keeps take-first-n over an infinite pure producer (`range.to(n, 0, _)`, ADR-0017 §5's advertised use) terminating instead of diverging inside the join.

### 3. Handlers execute inline in the sending task — effects never cross task boundaries

No queues, no suspension, no blocking: the committed handler body is spliced and runs to its resume point within the sending task's step. ADR-0018 decision 4's "handler-call sequence is scheduling-dependent" reduces to arrival order — which task reaches its send first is a scheduling fact, and the schedule is deterministic (decision 5). Because nothing ever blocks, join (ADR-0011 decision 4) cannot deadlock: a collector signals cancellation to its producer tree and steps it to quiescence; a cancelled task terminates at its next send or at completion.

### 4. Solution-order contracts are enforced by slotting, not scheduling

Collectors assign each solution the branch position of the task that produced it: `list.collect`/`map.collect` assemble results by construction order regardless of completion order, `collect_while` consumes in its producer's production order, and `db.query`'s order is the planner's (ADR-0021), untouched. Under the base policy delivery is already branch-ordered, so slotting is belt-and-suspenders — it becomes load-bearing only if a future policy switches at solution boundaries.

### 5. The prototype's schedule is deterministic and non-contractual

The policy — depth-first with effect-boundary round-robin, fixed task order — is fixed code, so effect-ordering tests assert exact log sequences. The language contract promises none of it: programs observe scheduling only through effects (ADR-0011 decisions 1 and 3), handler sequences under concurrency are scheduling-dependent by contract (ADR-0018 decision 4), and the policy may change without a semantics change. What _is_ contractual, and replaces ADR-0022(b)'s DFS-only stance:

**Pure-program observational equivalence — for programs that perform no effects, the concurrent kernel is indistinguishable from the DFS kernel.**

### 6. Snapshots are per task; the session checkout remains the single writer

A task clones the basis checkout at spawn (persistent collections — effectively O(1)) and reads it for its lifetime: the call-time-snapshot semantics become task-lifetime snapshot semantics. Writes go through the session checkout (the write stand-ins, with ADR-0044 decision 7's cancel check) — single-threaded, so the log stays linear. A task never sees a write that postdates its spawn, which is the decided snapshot-purity reading made structural.

### 7. Timeouts are scheduled cancellations; no timeout vocabulary this wave

A racing deadline is implemented as a scheduled cancellation — the scheduler observes the deadline at yield points and cancels the losing tree (ADR-0011 decision 7: a timeout is external cancellation, not a clause-level signal). A pure computation past its deadline cannot be stopped — the no-wall-clock-bound rule stands. User-facing timeout/duration vocabulary is not designed (the time family, question #40, owns `duration`); this wave lands the mechanism and its tests, not the surface. _(Since landed (T1.3): the mechanism is in the prototype — the deadline arms at scheduler level, sends/write stand-ins/collect yield points observe it, and the deterministic poles (already-past → partial and silent; far-future → full) are tested. It becomes per-task when the task table lands.)_

## Consequences

- **ADR-0022(b) is superseded in part** (amendment noted there): DFS-only retires, sequential conjunction survives narrowed to within-body ordering, and the v1 caveat "programs must not rely on interleaving or cancellation" retires as T1.3/T1.4 land.
- **The refactor is mechanical but load-bearing.** Extracting task state from `Machine` touches every frame-manipulation path; decision 5's equivalence plus the existing suite is what keeps it honest. The REPL's `;` enumeration and `for_each_solution` ride the root task's machinery rather than their bespoke path, with behavior preserved by the same criterion.
- **Interleaving becomes demonstrable and testable.** Sibling branches' sends interleave under the fixed policy, so concurrent-producer log-ordering tests (two branches logging, a collector joining) are executable and deterministic.
- **Cancellation latency is bounded by the next effect boundary**, not by wall time — a pure abandoned producer finishes before its join completes. Correctness is unaffected; ADR-0011's liveness note remains unimplemented optimization.
- **WASM-safe by construction**: no threads, no async runtime, no preemption — ADR-0001's options both remain open.
- The stream question (#48, 8.4) decides against this backdrop at wave's end: producers are predicates; whether they need a first-class value wrapper is now answerable with the machinery real.
