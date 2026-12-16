# ADR-0025: DB-resident clauses — dispatch fallback, idempotent load, and the builtin migration tiers

- **Status**: Accepted
- **Date**: 2026-11-09

## Context

ADR-0022(e) recorded a deliberate fork: the prototype interpreter keeps a session clause store in place of code-in-DB — "`some.clause(p):: ... end` registers `clause(some.clause(p), [...])`, and calls resolve against it … both tables are the seeds of `db.idents` and DB-resident code, and migrate when the database wires in." ADR-0023(e) added a sharp edge with the same forward note: clause bodies bake head ids at definition time, and "code-in-DB's store-source-and-re-lower subsumes the edge."

The storage half of code-in-DB now exists end-to-end:

- The glossary loader compiles clause items to `clause(params, predicates)` box values — an anonymous `[params]:: … end` item asserts the `predicate` attr, a named `test():: … end` item asserts the attr named by its head (language.md § Glossary entry format) — and `:load` commits the datoms in one transaction, syncing the ident table.
- The value→IR read side already exists: `stored_clause_body` / `stored_goals` (`src/interp/builtins.rs`) reconstruct runnable IR from a stored clause value, including the control constructs (matched by name through the ident table, exactly to survive the loader's minted v7 ids). Today its only consumer is the glossary test runner (`#[cfg(test)]`).

What is missing is the dispatch bridge: `Machine::dispatch` consults the static builtins, then the session store (`HashMap<(name, arity), Term>` — one clause per key, replace semantics), then throws does-not-exist. The database is never consulted; a loaded `predicate()` attr is inert data, so `upto(3, x)` after `:load` still throws even though the entity, its doc, its clause, and its test all sit in the basis.

Three forces shape the fix:

- **ADR-0021's boundary holds.** Binding-shape dispatch is engine information, and `db.datom`/`db.query` remain the database's language surface — but dispatch is _engine code_, not language surface, so it may use the engine-internal `Checkout` lookups directly. "No Datalog evaluator: joins and recursion across user clauses come from the existing predicate machinery" is honored exactly: the engine consults stored clause _data_; the predicate machinery (rename/unify/splice) runs it.
- **The data model already admits multi-clause predicates.** Repeated `predicate()` attrs on one entity are just repeated field occurrences (database.md), and the loader accepts them today. The machine cannot run them: the store holds one clause per `(name, arity)` and `call_clause` is explicitly no-choicepoint. Dispatch fallback surfaces this immediately.
- **`:load` is assert-only.** Re-loading an edited file reuses the entity id (`id_existing`) and asserts a _second_ `predicate()` datom — alongside the stale one. Benign for inert data (a wart), fatal for dispatch semantics. ADR-0009's discipline — "a transaction asserting a new value carries the retract of the old" — is the fix shape.

## Decision

Landed (stage 1): the dispatch fallback, the idempotent loader, the `db.error.ambiguous_clause` case, and the `example.double` glossary entry as the load-and-dispatch specimen — `:load docs/glossary.mnt`, then `example.double(out, 21)` binds `out` to 42, and the entry's `test()` attr runs through the glossary test runner over the same dispatch path.

> **Amendment (2026-11-16, wave-3 planning):** stages 2 and 3 are decided in detail in [ADR-0048](0048-code-in-db-landing.md), which supersedes this ADR's sketches where they differ: clause alternatives are ADR-0045-forked tasks (not the sketched `Resume::Clause` choicepoint — it predates the task-table kernel), define replaces the arity family (the store's replace semantics is what unifies), the session store retires as a dispatch source rather than becoming a cache, and `db.error.ambiguous_clause` retires with its thrower.

> **Amendment (2026-12-16, derived-vocab):** the quick roster and updated tier boundary are decided in [ADR-0198](0198-quick-roster-tier-boundary.md) after the enablers of [ADR-0197](0197-derived-vocab-enablers.md) closed the four language gaps; the Tier-M table above remains the historical audit record.

### 1. Dispatch fallback (the bridge)

Dispatch order becomes: **static builtins → session store → DB clauses → does-not-exist miss.** The DB arm, on store miss:

1. Resolve the head name → entity id via the session ident table (ADR-0023 forward map). Unknown name → the unchanged does-not-exist throw.
2. Read the entity's `predicate()` attr values from the checkout (`attr_values`, index order — EAVT, so deterministic).
3. Keep the clauses whose param count equals the call arity. None → dispatch miss (the same convention as `range.to`'s value-arity miss).
4. Exactly one → reconstruct via `stored_clause_body` and run through `call_clause` (alpha-rename, unify, splice — no new semantics).
5. More than one arity-matching clause → Stage 1 throws a multiple-clauses error rather than silently picking one. Honest, and it flags the re-load-stacking case Stage 2 replaces.

Recursion works for free: a DB clause's body calls dispatch again (store → DB), so DB-resident predicates recurse exactly as session-defined ones do. No memoization in this slice — reconstruction is deterministic, and the bytecode cache (ADR-0007, source-hash keyed) is a later, different layer.

`test()` attrs stay dispatch-inert — they remain the test runner's domain.

### 2. Idempotent `:load`

The load diff is per `(entity, attr)`, against the current basis: values the file carries but the basis lacks are asserted; values the basis holds but the file no longer carries are retracted in the same transaction (ADR-0009's carry-the-retract discipline); values on both sides are untouched (re-asserting one would make `db.datom` match it twice, and a same-`(e, a, v)` retract + re-assert in one tx is impossible by construction — TEAV orders Assert before Retract as the final tiebreak, so replay would end retracted). The diff being per key, not per item, is load-bearing for repeated attrs (`db.index`, `db.schema`, …): a per-item pass would retract each earlier value as the next arrives. This fixes the duplicate-attr wart for inert data too, and is what makes "edit the file, re-load" a working development loop. ADR-0023(e)'s staleness edge closes for loaded code as a side effect: a re-load re-resolves every baked head id. Renamed-away entities linger (a head change mints a new entity; the append-only log has no tombstone story in this slice).

Supporting change: the loader's clause compiler numbers variable ids from a per-clause-compile counter (`VarId::scoped`) instead of the process-global allocator, so identical clause text compiles to identical stored values across loads — the untouched-side rule depends on value equality, which the global counter broke for every clause. Var ids are scope-local (nested clause literals and comprehension binding clauses get their own counters, matching ADR-0015's scoping); storing them is safe because every runtime consumer of a stored clause alpha-renames it before unification (`call_clause`).

### 3. Precedence and collisions

- The session store shadows DB clauses: a REPL definition wins over a loaded one for the session. (The store is the seed, the DB the destination — ADR-0022(e); the long-term inversion — defines transact, the store becomes a cache — is Stage 3, not this slice.)
- Static builtins are never shadowed by DB clauses, unchanged. A `predicate()` attr on a builtin-headed entity is legal _data_ that never dispatches; the validator lint may note it.
- `Predicate::Define` keeps writing to the session store. The lowering collision check (no definitions headed by builtin names) is unchanged.

### 4. Stage 2 — clause choicepoints

Add a clause choicepoint (`Resume::Clause`) over the entity's arity-matching `predicate()` clauses in index order: try clause k, and on backtrack advance to k+1. This is the Prolog clause-database moment — user predicates become genuinely multi-clause and multi-solution (today the only multi-solution source is a generator inside the body). It also makes the traditional derivations expressible (`<=(A, B)` as two clauses). The session store keeps its replace semantics (ADR-0022(e) as amended); store and DB are documented to differ in multiplicity until Stage 3 unifies them.

### 5. Stage 3 (optional, later) — defines transact

`Predicate::Define` becomes a transaction asserting the `predicate()` attr; the session store becomes a write-through cache of DB-resident code; `db.retract` removes a clause live. This completes the ADR-0022(e) migration ("migrate when the database wires in") and retires the fork.

## The builtin audit — what could stop being built-in

Criterion for "needs to be native": the predicate either _is_ a primitive concept (unification, enumeration, collection, effects, the raw index, writes), _needs engine introspection_ (binding shapes, quiescence), _performs byte/numeric-level work with no predicate-level derivation_, or is a special form (its arguments are unevaluated predicates — lowering owns it, not dispatch). Everything else is policy over primitives and belongs in the glossary once the bridge lands.

**Tier K — kernel; keep native regardless of derivability** (the user's "`<` in terms of `>`" class lives here: derivable, but the derivation buys nothing and costs hot-path indirection plus error-message drift):

| Surface                          | Why native                                                                                                                                                                                                                 |
| -------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `=`/2                            | Unification is the kernel everything else derives from.                                                                                                                                                                    |
| `!=`/2                           | Negation-as-failure. _Fully derivable_ (`try =(A,B) then fail() else ok() end` — equivalent semantics, backtracking erases partial `=` bindings), but it is _the_ negation primitive; one arm.                             |
| `< > <= >=`                      | Numeric total-ordering kernel (ADR-0024: infix comparisons are numeric). One shared helper. `<=(A,B)` ≡ `try <(A,B) then ok() else =(A,B) end` is equivalent but pointless.                                                |
| `+ - *`                          | Numeric kernel over the value model; no predicate-level derivation exists.                                                                                                                                                 |
| `ok`/0 `fail`/0                  | Control atoms; `ok`'s value readings (boolean/option/result, question #45) are pinned by arity.                                                                                                                            |
| `range.to`/3 `range.through`/3   | The enumeration primitive itself (ADR-0017); the membership-test termination guard is engine-internal.                                                                                                                     |
| `list.collect`/2 `map.collect`/2 | The collect mechanism (concurrency, input-order join). `map.collect` is additionally the sorted-map-construction primitive in predicate form — maps build at insertion; there is no other way to build one from variables. |
| `apply`/2                        | The meta-call — dispatch through values (clause form, box form, dynamic).                                                                                                                                                  |
| `throw`/1 `log`/1                | Effects (ADR-0011); `catch`/`provide`/`use` stay lowering-level special forms.                                                                                                                                             |
| `db.datom`/3                     | The raw index surface (ADR-0021: "this predicate and db.query are its language surface").                                                                                                                                  |
| `db.transact`/1 `db.retract`/1   | Writes; the op is a datom component (EAVT), not value data, so `db.retract` is not derivable over `db.transact` without inventing an op-tagged value form.                                                                 |
| `string.concat`/3                | Byte-level primitive; the string family rides the engine-pinned `unicode-segmentation` (#49).                                                                                                                              |

**Tier M — migratable to glossary clauses once this ADR lands**, with the derivation and what full parity needs:

| Surface       | Derivation                                                          | Gap to full parity                                                                                                                                                                                                                                                                      |
| ------------- | ------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `test.eq`/2   | `try =(E,R) then ok() else throw(report("…")) end`                  | The mismatch message embeds rendered values; needs a display-into-string predicate. Essential semantics derivable today.                                                                                                                                                                |
| `test.ok`/1   | Enumerate wrapped predicate to quiescence; succeed iff ≥ 1 solution | Needs solution counting: `list.collect` + a `list.len` predicate (small addition), and the report carries the count.                                                                                                                                                                    |
| `test.fail`/1 | Mirror: any solution throws                                         | Same counting gap; report carries the count.                                                                                                                                                                                                                                            |
| `range`/2     | `range.to(out, min, max)` after projecting the stored range value   | Needs `range.min`/`range.max` projection predicates (nearly free — `range_member` already projects by name + items natively) or box-pattern params (open question #5).                                                                                                                  |
| `db.query`/2  | Semantically a join over `db.datom` walks                           | **Stays native by decision** (ADR-0021): planning needs binding shapes the language cannot observe. A user-space naive join is a legitimate reference clause once brace maps compile as clause terms; question #54 (self-hosted planner) is the eventual inversion, not a v1 predicate. |

Migration mechanics per entry: remove the dispatch arm, remove the name from `HEAD_NAMES` (un-reserving it for definitions), add the glossary `predicate()` attr + `test()` assertions. The test runner self-hosts from there — the clauses live in the glossary text it already loads. Bootstrapping is benign: the runner loads the whole file before running any entry.

## Landed: the Tier-M migration (the test.* clauses)

`test.ok`/`test.fail`/`test.eq` are now glossary clauses; the dispatch arms and `HEAD_NAMES` entries are gone (the heads un-reserve — a session define of `test.eq` is legal and shadows the glossary clause per the precedence). Message parity is exact: `test.ok: <predicate> had no solutions`, `test.fail: <predicate> had <n> solution(s)` (pluralization via `=` on the count), `test.eq: expected <e>, received <r>`.

Two deviations from the audit table's sketch, both discovered in the implementation:

- **`list.count(n, predicate)` instead of `list.collect` + `list.len`.** `list.collect`'s second argument is pinned by ADR-0014's desugaring to a clause-as-one-slot-callable (the comprehension's element slot) — it cannot also host the wrapped-predicate body-run semantics (`test.ok`'s contract: call forms run their call; clause values run their body with params free) without breaking comprehension semantics. The honest primitive is the wrapped-predicate enumerate-and-count: same `for_each_solution` mechanism, no materialized list. `list.len` is NOT added — nothing in this slice needs it; it remains future stdlib.
- **`string.display(out, value)`** fills the message-formatting gap exactly as the audit anticipated (it is the old `wrapped_goal_label`): display rendering into a string, always succeeds.

Infrastructure the migration surfaced, all general:

- **`Idents::register` seeds the derivation's reverse entry even when the name is forward-known.** `goal_value` bakes derivation ids into machine-materialized clause data regardless of forward resolution; for a `:load`'ed name the forward map holds the minted v7, so the derivation-baked boxes resolved to nothing (broken for ANY loaded name materialized into clause data, not just test.* — stage 1 never exercised it).
- **The loader's var-id counter threads through nesting.** Nested clause literals and comprehension binding clauses continued their own counters, colliding with the enclosing clause's ids; `value_to_term` re-embeds stored ids live, so two scopes sharing a number merged two distinct variables at reconstruction. One deterministic sequence per top-level clause (identical text still compiles to identical values — the idempotence filter is unaffected), distinct ids across nesting levels.
- **`stored_clause_body` alpha-renames at re-embed** (call_clause's discipline). Its old safety argument — stored ids are allocator-fresh — died with the global counter; the property that actually holds is that every re-embed renames, making stored ids safe to store and to splice.
- **Reports match by name, and `report` is a glossary entry.** Clause-constructed reports carry the glossary's minted v7 id; the runner's detail path (and the tests) resolve the report head through the ident table instead of comparing the uuid5 constant. The entry makes stdlib.md's `report` db.shape claim true in the data file for the first time.

The entry `test()` attrs self-host (positive paths only — a nested `test.fail(test.ok(fail()))` would propagate test.ok's _throw_ through test.fail, since a throw inside a wrapped predicate is an error, not a failure; the negative paths are pinned by machine-level tests over `run_loaded`, a harness that loads the real glossary before asking).

### Landed: the lift converters (boolean/option/result)

The lift vocabulary went straight to DB-resident clauses — not a migration (they were never builtins; the audit criterion is the point: policy over primitives belongs in the glossary once the bridge lands). stdlib.md "Booleans, options, and results" owns the semantics; the record here covers the engine-side supports the landing surfaced, both general:

- **The loader's catch handler compiles in the enclosing clause's scope.** `lower_catch` pushes no scope — handler head, handler body, and catch body lower in the current scope (the pinned v1 handler-scope stance) — and the machine's materialized catch box serializes handler predicates with the enclosing clause's var ids (unify.rs's Catch arm, "enclosing-scope co-reference survives"). The loader's bare-variable handler arm compiled the handler clause in a fresh scope, breaking both (`err:: out = fail(err) end` inside a stored clause could not bind the clause's `out` — the exact shape `result` needs). The loader now special-cases `catch` in clause terms: handler and body compile in the current scope, matching the interpreter and the machine's stored shape; ordinary clause literals keep their fresh scopes (the clause-literal precedent, pinned by test).
- **`apply` rejects clause values at the box form too.** A wrapped-predicate reconstruction that materializes its argument box resolves the predicate var inside it, so `value_to_term` re-embeds a clause value as a plain clause-headed box term — apply's box form would dispatch the miss `clause/<n+2> does not exist` where the dynamic arm gives the honest `type_mismatch("predicate", "clause")`. The box form now gives the same throw: a clause value is not callable at any apply form (calling stored clauses is dispatch's job, ADR-0025; apply's clause-value arm upgrade remains a possible follow-up).

The determinism assertion needed a concrete error value: `db.error.multiple_solutions` joined the enum (stdlib.md "Errors"; the "joins when concrete need appears" path, as `db.error.constraint` did). `result` reifies it into its fail slot — it always yields exactly one solution; `boolean`/`option` throw it.

## Consequences

- **What becomes easier**: `upto`-style entities become live definitions — the storage example in language.md finally executes; the glossary becomes incrementally executable stdlib (Tier M entries migrate without touching the engine); `:load` becomes a real development loop (edit, re-load, call) instead of accumulating duplicate attrs; ADR-0023(e)'s staleness edge closes for loaded code; Stage 2 delivers multi-clause predicates with a determinism story (index order).
- **What becomes harder or newly pinned**: the DB sits on the dispatch-miss path (engine-internal read; builtin/store hits unchanged); stored clause bodies inherit the loader's grammar limits (no brace maps or nested clause literals as terms yet — comprehensions inside clause bodies already compile); store and DB differ in clause multiplicity until Stage 3; Stage 1's multiple-matching-clause throw is a visible, temporary semantic (Stage 2 replaces it).
- **Follow-up work this creates**: Stage 2's `Resume::Clause` (which also retires `db.error.ambiguous_clause`'s only thrower); the remaining Tier M candidates — `range`/2 over `range.min`/`range.max` projections; a validator lint for `predicate()` attrs on builtin-headed entities; `list.len` as future stdlib (nothing needs it yet); eventually Stage 3 (defines transact) and the bytecode cache's relationship to reconstruction (ADR-0007) — the reconstruction step is where a future cache would hang.
- **Doc updates on acceptance**: DESIGN.md ADR index + question table; language.md's call/dispatch section and the DB-notation example (now executable — its `upto`-style form defines and dispatches); database.md's code-in-DB section (first slice landed); ADR-0022(e)/0023(e) stay historically accurate (the fork and its closure are both recorded).
