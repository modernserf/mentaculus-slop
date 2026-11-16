# ADR-0046: Streams — the producer convention (no first-class stream value)

- **Status**: Accepted
- **Date**: 2026-11-16

## Context

Question #48 (stdlib.md) — first-class stream value vs. predicate convention for producers — is wave 2's last open item (T8.4), and the reason it waited is retired: T1 landed the machinery producers ride. `collect_while(result, final_state, init_state, predicate)` collects in production order over a producer clause of exactly three parameters `[state0, item, state]`, completing on `collect.stop` or exhaustion (ADR-0044 decisions 5–6); cancellation is per-task and silent; the task-table scheduler slots solutions by construction order regardless of completion order (ADR-0045). Infinite ranges iterate only under bounded collection or cancellation (ADR-0017 §5). Take-first-n exists only as a documented wrapper-clause pattern; `string.graphemes` explicitly punts ("a list value, not a stream — stream producers are #48").

The fork: does lazy production become a _value_ — a `stream` box wrapping a producer and its state, with a `stream.next` builtin and a vocabulary namespace — or is the producer clause itself the whole story?

Forces:

- **Clause values are already data.** ADR-0033 made the anonymous clause environment-free and serializable (capture pairs ride the clause serialization), and `apply([args], predicate)` calls it. The pull protocol is therefore already vocabulary: `apply([state0, item, state], producer)` maps a state to item-and-next-state solutions — exactly what a `stream.next` builtin would wrap. A first-class value would box what is already a value.
- **Snapshots are dynamic; state is data.** A producer call reads the task's current snapshot (ADR-0011 decision 1), and reads are a pure function of it (ADR-0045 decision 6). A stored stream that captured its basis at construction would violate snapshot determinism on every later pull, so a first-class stream could not safely memoize its snapshot — the convention (state travels as data, snapshot stays dynamic) is the only discipline that composes with tasks.
- **A new value type is not free.** A reserved box wrapping a live producer raises groundness (is a half-pulled stream ground?), ordering (where does it sort?), and printer round-trip (a clause nested inside a stream value) questions — each answerable, all machinery cost for a wrapper `apply` already provides.
- **Backtracking discipline favors explicit state.** Collections are one-solution and re-collect from `init_state` (ADR-0044 decision 6). A `stream.next` that advanced hidden internal state would fight that discipline — which state does a backtrack restore? — unless the state is an explicit slot, at which point the "stream" is again just (clause, state) data.
- **No consumer on the roadmap demands a value.** `db.datom` streams solutions as predicate solutions (ADR-0021); browser events (7.4) arrive from outside the computation, whose natural channel is the effect machinery — the servicing handler's queue is the stream; future file/text I/O is effect-backed (the base-handler pattern, ADR-0044 decision 3). Nothing pending needs to pattern-match, type-check, or store a stream value.
- **The stdlib's derived-vocabulary direction.** ADR-0033 lifted the blocker on stdlib derived vocabulary as glossary clauses (3.5's migration); take-first-n graduating from documented wrapper pattern to named clause fits that direction and exercises `collect_while` end-to-end with zero engine code.

## Decision

### 1. The producer convention is the stream story — no first-class stream value

A **producer** is a clause value of exactly three parameters `[state0, item, state]` (ADR-0044 decision 5's pinned shape): it maps a state to zero or more (item, next-state) solutions. The state is an ordinary value; the producer is an ordinary clause value; both compose, serialize, and store like any value. The language grows no `stream` type, no reserved box, and no `stream.*` namespace — the value-model surface stays closed unless need forces it open (the ADR-0019 precedent: no uuid primitive type).

### 2. The pull protocol is `apply` — spelled, not built

One pull is `apply([state0, item, state], producer)`: call the producer with the current state; each solution binds item and the next state; zero solutions is exhaustion — ADR-0044 decision 5's exhaustion rule read at one pull. No `stream.next` builtin exists: the protocol is already vocabulary, and a wrapper would add nothing but a name.

Composition is in-language — code-as-data doing the work a combinator library would otherwise do:

- **map/filter** over a stream: a producer whose body transforms (or fails, for filter) and carries the state through;
- **zip**: a producer whose state is the pair of sub-states and whose body pulls each sub-producer once by `apply`;
- **concatenation**: a producer whose state names the active sub-producer, switching on exhaustion.

Any of these can graduate to a named glossary clause when concrete need appears; none is builtin.

### 3. Consumers: `collect_while` is the builtin consumer; derived consumers are glossary clauses

The bounded-collection builtin remains the only engine-level consumer of producers. The derived consumer vocabulary lands as DB-resident glossary clauses (the ADR-0033 direction; 3.5's migration era):

- `collect.take(result, final_state, init_state, n, producer)` — take-first-n as a named clause, retiring the documented wrapper pattern. Signature per ADR-0006: outputs first (`result`, `final_state`), then the inputs (`init_state`, `n`), the producer in tail position — the first three slots read as `collect_while`'s. `final_state` binds the **rest**: the producer's state positioned after the taken items, the resumption point (a subsequent take from that state continues the stream) — the count is derivable from `result`, the rest is not derivable at all. Exactly `min(n, available)` pulls are made: the count is checked before each pull, so an infinite producer terminates after n pulls with no interrupted call — ADR-0044 decision 5's interrupted-call rule satisfied vacuously — and a producer shorter than n ends the collection by exhaustion. `n = 0` collects nothing and binds `final_state` to `init_state`.

Naming: the `collect` family — `collect.stop` and `collect.take` are the two vocabulary heads over the collection machinery.

### 4. Environment-sourced sequences are effects, not values

A sequence originating outside the computation — UI events (7.4), file lines, clock ticks — is a producer backed by a `use` effect: each pull sends one event and the servicing handler answers with (item, next-state); the handler's internal queue is the stream's storage, never exposed as a value. Snapshot determinism is preserved: handler answers are environment inputs, the same channel as `random` (ADR-0018) and `uuid.now` (ADR-0019). This is why no stream value is needed: the two kinds of sequence — pure re-computable producers and environment-sourced effect sequences — share the clause shape and differ only in what services a pull.

### 5. Reopen triggers

The decision is revisited on concrete need, not speculation:

- **Stored, resumable mid-stream state** — a workload persisting producers and their states into the DB, resumed in later sessions, would want a first-class linking story; the clause serialization already carries capture pairs (ADR-0033), so the data side exists. Only the need is missing.
- **Multiplexed event consumption** — if browser event handling (7.4) needs interleaving or fairness semantics across several event sequences beyond one handler queue, a stream value or a dedicated event vocabulary may become the cleaner shape.

## Consequences

- **#48 closes with one new vocabulary entry and zero engine changes.** `collect.take` is a glossary clause with executable tests; the drift tests keep the protocol honest. _(Landed with the ADR: the entry, with take, resume, exhaustion, and zero-count tests.)_
- **The docs' forward references resolve**: `string.graphemes`' "stream producers are #48" note resolves to this convention; the stdlib skeleton row graduates to a Producers section.
- **Laziness exists where it matters.** `collect_while` avoids materializing; infinite ranges iterate only under bounded collection (ADR-0017 §5), now demonstrated end-to-end by `collect.take` over an unbounded producer.
- **No new value-model questions open.** Producers are clause values and states are values — both already sort, serialize, and round-trip. The cost a first-class stream would have paid (groundness, ordering, printer round-trip, the snapshot-memoization footgun) is never incurred.
- **Backtracking stays uniform.** A collection re-collects from `init_state` (ADR-0044 decision 6); an `apply`-pulled stream re-pulls from whatever state value the program holds — the program's state variable is the resumption point, exactly as data should be.
- Deferred, unchanged: named derived clauses beyond `collect.take` (zip, map-over-stream) land with concrete need as glossary clauses (3.5's era); the browser event vocabulary (7.4) cites decision 4's effects-as-streams reading when it is written.
