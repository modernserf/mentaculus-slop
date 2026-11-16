# ADR-0011: Effects, cancellation, and the fail/throw taxonomy

- **Status**: Accepted
- **Date**: 2026-09-24

## Context

Goals may have multiple solutions, and those solutions are computed concurrently. Several control-flow features depend on _stopping_ that computation — take-first-n, timeouts racing a predicate, `collect_while` — but the language has never said what "cancel" means: what guarantees the abandoned branches get, whether their observable effects still happen, and how stopping interacts with joining.

At the same time, two error-adjacent mechanisms were conflated in the docs:

- **fail** — `fail()`, zero solutions — which control flow already consumes (the try/then/else soft cut picks the else block, conjunction prunes, collection skips);
- **throw** — the abortive escape of `throw`, caught by `catch` — which the docs called "nonlocal control flow" without saying how it relates to concurrency or to failure.

And the `provide`/`use` pair raised a scope question: which operations are _dynamically scoped effects_ handled by enclosing receivers, and which are plain pure computation? Randomness, current time, and database access all sat in this ambiguous zone. Finally, the open questions asked what happens when a `throw` finds no `catch`, or a `use` finds no `provide` (#22), and what the exact contract of `collect_while` is (#19).

Forces:

- **Determinism of collection.** `list.collect` preserves input order even though solutions complete concurrently (language.md); any cancellation story must not leak completion order into results.
- **No silent effects after abandonment.** A cancelled branch must not afterward print, write, or otherwise make itself visible.
- **A usable taxonomy.** Programs need to distinguish "no answer here" from "abort this whole subtree" without a deep error-class hierarchy.
- **Bounded join.** Stopping a collection must actually stop the producing tasks, not leave them blocked on a handler that will never be serviced.

## Decision

### 1. Effects only via `provide`/`use`

All effectful operations are dynamically scoped handlers provided by an enclosing `provide` and invoked with `use`. Randomness, current time, and — ultimately — database writes via commands are effects: `use` sends a predicate to the enclosing handler, the handler performs it, and control resumes at the use site. The top level of a program provides the base handlers.

**Database reads are not effects.** A task holds a _basis checkout_ (ADR-0008) — a fixed snapshot of the database — and reading against that snapshot is a pure function of it. In particular the special case deserves stating plainly: **a predicate is a DB lookup, and DB lookups are pure**, because they read the task's snapshot, not the live database. DB _writes_ go through commands (the existing design), which are effects performed at the top boundary.

This keeps evaluation inside a task deterministic: given the same snapshot and the same handler answers, pure computation cannot diverge.

### 2. Cancellation is cooperative, observed at effect boundaries

Cancelling a task sets a flag. The task may run pure computation arbitrarily further — the semantics put no wall-clock bound on it — but it **terminates without performing the next `use` effect it reaches**. The guarantee is "no further effects after cancellation," not a timely stop.

As an implementation note (liveness, not semantics): the scheduler can also check the flag at backtracking and quantum boundaries so abandoned tasks are reaped promptly. That is an optimization; a conforming program can only observe the effect-boundary guarantee.

A **task** here is the unit of concurrent solution computation — one solution's evaluation, with its own cancel flag and its own basis snapshot. This is a semantic notion only; ADR-0001 still defers the execution architecture.

### 3. Cancellation is silent

Collection returns what it collected. Cancelled branches are simply absent from results: no cancellation counters, no status values, no partial-solution markers. A cancelled task has no observable effect (decision 2), so its absence is the only trace.

### 4. Collectors join

Stopping a collection — `collect_while`'s stop condition, take-first-n, a timeout winning a race — signals cancellation to the producer task tree and **joins to quiescence**: the collector does not return until every producer task has terminated. A cancelled task's pending `use` is never serviced; the task is dropped, not left blocked on a handler. Join-before-return is what makes "collection is the join point" (language.md) hold even for early stop.

### 5. Throw propagation is cancellation

A `throw` bubbles up from its call site toward a matching `catch` (which one, when several nest, is receiver-selection order — deliberately still open as question #21; _since resolved by [ADR-0034](0034-receiver-heads.md): innermost-first by head match, with head-match commitment and ordinary failure for a committed receiver's body_), **cancelling sibling tasks as it goes** — the throw aborts the whole computation below the matching `catch`, not just the sender. When the catch matches (by unification), its handler runs with the thrown predicate's bindings and control resumes after the catch block, as already described in language.md.

An **unhandled throw** is one that bubbles to the root: the whole computation fails and all tasks are torn down. **Unmatched `use` behaves symmetrically** — a `use` with no enclosing `provide` bubbles the same way. _(Since pinned by [ADR-0044](0044-effect-handler-machinery.md): the raw send services no `catch` on the way out — at the root boundary it renders `db.error.unhandled`, slot 0 carrying the sent predicate.)_ In practice, programs establish catch-all error boundaries at the top and treat reaching the root as a bug.

### 6. Minimal taxonomy: fail vs. throw

Two signals, no more:

- **Fail** — zero solutions. A value-level signal consumed by ordinary control flow: the try/then/else soft cut runs the else block, conjunction prunes that path, collection skips it. Failing is _normal_; it never escapes a scope by itself.
- **Throw** — an abortive escape carrying an arbitrary predicate value, dispatched by `catch` via unification (decision 5).

Everything richer — error classes, standard error-value schemas, stack traces, catch-vs-fail interplay diagnostics — is **deferred to the prototype**; this ADR fixes only the two-way split. Note this deliberately leaves #21 (what happens when a _matching_ handler itself fails) open: the taxonomy says what fail and throw are, not how receivers recover. _(Since resolved by [ADR-0034](0034-receiver-heads.md): a committed receiver's body failure is ordinary failure; decline is spelled with the existing signals — rethrow or delegation by re-`use` — never a third one.)_

### 7. `collect_while` contract

collect_while(result, init_state, predicate)

Argument order follows ADR-0006: the output collection first, the initial state second, the producing clause in tail position. _(Since refined by [ADR-0044](0044-effect-handler-machinery.md): the signature is `collect_while(result, final_state, init_state, predicate)` — the final state is a named output slot per ADR-0006's outputs-first order; the three-argument spelling never ships. The producer clause's shape is pinned there too — `[state0, item, state]`, with exhaustion completing the collection and the interrupted call contributing nothing.)_ The clause is state-carrying: each solution receives the accumulated state and the next solution's bindings, threading state between solutions.

- **Production order.** Solutions are collected in the order the producer produces them — deliberately different from `list.collect`'s input order (which is deterministic by construction position). `collect_while` is for streams where production order _is_ the meaningful order (take the first n events, stop at a timeout); the divergence from `list.collect` is intentional and docs should call it out.
- **Stop condition.** The clause signals **continuation** by falling through: its solution is appended and the state (its final bindings) carries to the next iteration. It signals **completion** by calling `collect.stop(final_state)`, which throws an abortive escape (decision 5's throw) caught by the collection machinery; the final state and the collection so far become the result. Stop is _control flow_, not failure — `fail()` at the stop position means "skip this solution and keep going," which is exactly why stop cannot be spelled as failure.
- **Cancellation and join.** When the stop escape fires, remaining producer tasks are cancelled (decision 2) and the collector joins (decision 4) before returning.
- **Derived primitives.** Take-first-n is a wrapper clause that counts solutions and calls `collect.stop` at n. _(Since named (T8.4, [ADR-0046](0046-streams-producer-convention.md)): the glossary clause `collect.take`.)_ A timeout race is _not_ a clause-level signal: the timeout externally cancels the producer tree (decision 2) and returns what was collected (decision 3).

## Consequences

- **The determinism story is preserved.** Pure computation inside a task is a function of its snapshot and handler answers; cancellation removes tasks without observable traces; collection order is fixed by construction or by production, never by completion timing.
- **Cancellation is unobservable by the cancelled.** There is no "am I cancelled?" query — observing cancellation would itself be an effect, which decision 2 forbids. Tasks that must clean up do so with effects performed _before_ the boundary where cancellation stops them; this is a real constraint on effectful task design.
- **Unhandled throw = total failure.** Because a throw cancels siblings and bubbles to the root, a stray throw tears down the program. This is deliberate: it motivates catch-all error boundaries at the top and keeps "forgot the catch" loud instead of silently swallowed. #22 is resolved in this sense — both uncaught `throw` and unmatched `use` bubble to the root.
- **Implementation notes.** Tasks carry a cancel flag and a basis snapshot; scheduler flag checks at backtracking/quantum boundaries are a liveness measure; `collect.stop` is a distinguished escape caught by the collection machinery, implemented like `throw` with a reserved tag so user code cannot intercept it accidentally (a deliberate `catch` unifying against the reserved tag remains possible — that is how top-level error boundaries distinguish real errors from control flow).
- **Deferred to the prototype**: error classes and standard error-value schemas (the residue of #4), handler-failure propagation and receiver-selection order (#21 — _since resolved by [ADR-0034](0034-receiver-heads.md)_), and the execution architecture (ADR-0001). Questions #31 (map unification) and #32 (splat semantics) are unrelated to this record and remain open.
