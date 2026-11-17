# ADR-0022: Prototype interpreter scope — tree-walking REPL over a desugared IR, DFS kernel, day-one pins

- **Status**: Accepted
- **Date**: 2026-11-05

## Context

The documentation phase has converged: 21 ADRs decide the data model, syntax, and the major semantics (effects, errors, collections, ranges, query ownership). The concrete-syntax front end is landed and test-enforced (`src/lexer.rs`, `src/parser.rs`); the value model (`src/value.rs` — immutable values, total ordering, runtime vars) and an in-memory database slice (`src/db.rs` — transactions, checkouts, constraints) exist. Nothing evaluates yet: `main` still prints its own hello-world.

The full architecture is too much surface to build in one step: the bytecode cache (ADR-0007), code-in-DB and `db.ident` resolution (database.md), the `provide`/`use` effect system with cooperative cancellation (ADR-0011), concurrent multi-solution predicates (language.md), and the planned `db.datom`/`db.query` interface (ADR-0021). A vertical slice is needed that produces running programs early and does not foreclose the decided architecture.

Several engine decisions must also be made on day one that no ADR or open question has pinned — each gates the unifier or the predicate loop, and each has a defensible default:

- Occurs check on or off.
- Map unification (question #31, explicitly deferred by ADR-0004).
- Numeric crossings: int/float mixing in arithmetic and comparison; `/` on two ints.
- What calling an unknown ident does — fail or throw.
- Where named clauses and box-head idents live when there is no live database yet.

## Decision

**(a) The prototype (v1) is a tree-walking interpreter over a desugared IR, driven by a CLI REPL.** No bytecode (ADR-0007's cache keys by compiler version, so the tree-walker is simply the first compiler — nothing foreclosed), no browser UI (ADR-0010's display protocol is transport-independent and unaffected), no `provide`/`use`, no database-backed code storage. Deferred with their owning ADRs intact: effect handlers (ADR-0011), cooperative cancellation and `collect_while` (ADR-0011), real concurrent solution computation (language.md), `db.datom`/`db.query` wiring (ADR-0021 — `db.rs`'s `Checkout` already exists, so this is incremental), code-in-DB.

**(b) The kernel is a depth-first backtracking enumerator with sequential conjunction.** Multi-solution predicates yield solutions by DFS; try/and is ordinary conjunction for now (the ADR-0030(6) block syntax). This is a documented simplification, not a semantic fork: the decided contracts are preserved — `list.collect`'s input order is exactly what DFS produces, and in pure programs (no effects) solution interleaving is unobservable. When effects land, ADR-0011's machinery (concurrent producers, cancellation at effect boundaries, production-order `collect_while`) is implemented over the same kernel. v1 programs must not rely on interleaving or cancellation.

> **Amendment (2026-11-14, ADR-0045):** the DFS-only stance is superseded — the
> prototype kernel becomes ADR-0045's task table plus cooperative
> effect-boundary scheduler, with pure-program observational equivalence as the
> invariant replacing this bullet's simplification. "Sequential conjunction"
> survives narrowed: conjunction goals stay left-to-right; sibling _solutions_
> of a goal are the concurrent units. The v1 caveat "programs must not rely on
> interleaving or cancellation" retires as T1.3/T1.4 land. The decided
> contracts above stand unchanged. _(Since landed (T1.4): the concurrent
> kernel is the prototype's kernel — the equivalence criterion held (the
> pre-existing suite passed on the task table unchanged), and the four
> effect-ordering tests that pinned DFS log sequences were re-pinned to the
> deterministic schedule per ADR-0045 decision 5's non-contractual ruling.)_

**(c) Unification and arithmetic pins** (v1 stances; revisitable through their open questions):

- **Occurs check: on.** `im` collections are persistent — cyclic terms cannot be constructed without it, and `X = foo(X)` would loop the walker. The cost is acceptable; there is no flag.
- **Map unification (placeholder for question #31):** maps unify when both sides are maps with equal key sets; values unify pairwise; a non-ground key fails per ADR-0004; a map against a non-map fails. Question #31 stays open — this is a placeholder so the engine has _a_ behavior, not the answer.

> **Amendment (2026-11-11, ADR-0032):** the placeholder is ratified as the
> rule — question #31 is closed. Exact key sets, pairwise value unification,
> keys that never bind (ground on both sides or the match fails), set members
> only with set members, map vs. non-map fails. See
> [ADR-0032](0032-map-unification.md) for the full decision.

- **Numerics are strict:** int and float are distinct; no cross-unification (`1` does not unify with `1.0`). Arithmetic: int op int stays int; any float operand promotes the result to float. `/` always yields float (exact integer division, if wanted later, is a stdlib predicate). Comparisons accept int/float mixed (numeric comparison) and throw `db.error.type_mismatch` on non-numeric operands.
- **`!=(a, b)` succeeds iff `a` and `b` fail to unify** (the Prolog `\=` reading; also a placeholder stance).

> **Amendment (2026-11-05, phase-① planning):** phase ① implements the int subset of these pins. Floats and the `/` box (`//3`) are deferred: the front end is untouched (`/` and float literals still parse — ADR-0012's operator set stands), but lowering rejects float literals and `/` dispatch-misses at runtime. The float pins above apply unchanged when floats land.
>
> **Amendment (2026-11-10, ADR-0026):** the deferral is retired. Floats landed per ADR-0026 — literals lower, `/` dispatches IEEE division (always float), `==` joins the comparison tier, `float/1` exists — with the pins above standing unchanged (strict numerics, promotion, `/` always float, numeric comparisons). The pins' inf/NaN edges (zero divisor, overflow, NaN equality) are decided there.

**(d) An unknown predicate fails.** Calling an ident with no matching clause or builtin yields zero solutions — plain failure, consistent with the fail/throw split (ADR-0011: fail = zero solutions). Not a throw.

> **Amendment (2026-11-05, phase-① planning):** (d) is superseded. An unknown predicate — no matching builtin (or, in phase ②, clause), including an arity miss — **throws** a does-not-exist error (rendered at the REPL root boundary as `Error: <head>/<arity> does not exist` until standard error rendering lands in phase ④). This matches SWI-Prolog's existence-error behavior and keeps the fail/throw split intact: failure remains reserved for predicates that exist and fail (control flow); a dispatch miss is an error.

**(e) The session store stands in for the database.** The REPL keeps (i) an ident→uuid table — box literal heads resolve through it, minting UUIDv7 (ADR-0007) on first use, so structurally identical literals share an entity and ADR-0004's box-key identity holds; and (ii) a named-clause store — `some.clause(p):: ... end` registers `clause(some.clause(p), [...])`, and calls resolve against it. This is a recorded fork from code-in-DB (database.md); both tables are the seeds of `db.idents` and DB-resident code, and migrate when the database wires in.

> **Amendment (2026-11-05, phase-② planning):** the session store is
> formalized. Ident ids come from `idents::id(name)` — deterministic UUIDv5
> from a fixed namespace, not minted UUIDv7 — matching `idents.rs`'s
> precedent and giving cross-session stability (the "minting UUIDv7" wording
> above is superseded). Store semantics pinned for the prototype: one clause
> per (name, arity); a definition _replaces_ any prior definition of the same
> (name, arity) (REPL reconsult reading); a definition whose head collides
> with a builtin head is rejected at lowering; definitions register
> left-to-right as entries evaluate. Multi-clause alternatives per (name,
> arity) are not provided — that resolution question is owned by the future
> code-in-DB ADR, where this store migrates.
>
> **Amendment (2026-11-05, phase-⑤ planning):** the ident table's read-side
> migration begins: the machine owns a real session database (`Db` plus one
> live `Checkout` — the session basis, persisted across REPL entries),
> seeded with `db.ident` datoms for every core ident through `Db::new()`,
> and committed user idents sync into the printer's reverse-ident table, so
> entity uuids render by name. The clause store and the phase-④ native
> message table stay put — code-in-DB is deferred with its owning ADR, and
> they migrate together with the ident table's write side.
>
> **Amendment (2026-11-06, phase-⑥ planning):** the ident table's write side
> migrates for _resolution_: written names resolve through the session ident
> table's forward map (name → id), a projection of the committed `db.ident`
> datoms per ADR-0023, demoting the phase-② stance "ident ids come from
> `idents::id(name)`" to the fallback for unrecorded names (and pinned to the
> derivation for the reserved vocabulary — ADR-0023(c)). The clause store and
> message table stay put with their owning ADRs (ADR-0023(e) records the
> clause-staleness edge this leaves; code-in-DB subsumes it).

**(f) REPL interaction:** the top level is a predicate. Solutions are enumerated interactively — print the top-level variables' bindings per solution, prompt for the next (`;`). A value printer renders values back to concrete syntax and must round-trip the parser (a standing test target).

**(g) Builtin surface for v1** (target; lands in the phase order below): the operator boxes (the ADR-0012 set), `ok()`/`fail()`, `apply`, the try blocks (soft cut + conjunction), `list.collect`, `map.collect`, `range.to`/`range.through` (ADR-0017), `string.concat`, `catch`/`throw`, and `log(value)` — the one effect. `log` writes one rendered value to stdout and succeeds; the handler machinery it would ride on is deferred, so it ships as a native builtin marked as an effect for later migration.

> **Amendment (2026-11-05, phase-⑤ planning):** the surface gains
> ADR-0021's middle layer — `db.datom/3` (the pattern predicate: binding-shape
> dispatch through `Checkout::datoms`, all eight shapes, reads are
> snapshot-at-call) and `db.query/2` (the planned unit: data-in/data-out,
> `out` unified with the variable bindings as a map keyed by id-carrying
> variable references; the v1 planner ranks shape classes with no
> statistics — the placeholder stance for #52; #55's AVET non-retro-indexing
> was observed end-to-end and unchanged until superseded by ADR-0039
> (retro-indexing on declaration)) — plus the **write stand-ins**
> `db.transact/1` and `db.retract/1`: native builtins, one transaction per
> call, auto-minted UUIDv7 command id (the stand-in approves itself — the
> placeholder stance for #9 until the command/approval ADR lands). The
> write stand-ins are the **fourth prototype stand-in** (after the ident
> table, the clause store, and the phase-④ message table); they migrate when
> the command/approval and code-in-DB ADRs land, and this amendment decides
> nothing about the real transaction surface. Id-carrying variable
> references render by name, exempt from the round-trip guarantee exactly
> like the printer's `<box:id>` placeholder (notation owned by #2/#5).
> _(Since decided (ADR-0049): the command is a value recorded in the
> transaction's `db.tx.command` attr — no command entity, no minted id; the
> stand-ins migrate at T4.2.)_

**(h) Errors keep their decided shape.** `throw` is native; a throw reaching the root boundary becomes `db.error.unhandled` (ADR-0016) and the REPL prints it. `catch`/`throw` stay in v1 — dynamic-scope matching by unification is cheap and an early engine test. Only `provide`/`use` (ADR-0011) is cut.

**(i) Lowering is an explicit desugaring layer.** AST → IR applies the decided rewrites: operators to splat-hoisted predicate calls (ADR-0012/0013), comprehensions to `list.collect`/`map.collect` (ADR-0014/0015), clause literals to `clause(...)` boxes. The interpreter evaluates the IR in a new `interp` module tree (`lower`, `ir`, `unify`, `machine`, `builtins`, `printer`, `repl`). The IR is exactly the input a future bytecode compiler would consume, so lowering is not throwaway work.

## Consequences

- **A running system early.** Phase ① makes `log("Hello, world!")` — and backtracking demos like `range.to(x, 1, 3), log(x)` — work; each later phase lands user-visible behavior.
- **The desugarings gain an executable oracle.** The ADR-0012/0013/0014/0015 rewrites are currently enforced only as parse-shape drift tests; interpreting the IR turns them into semantic tests (e.g. `a + b` ≡ `@+(a, b)` observed in results, not just in parse trees).
- **Concurrency-observable behavior is temporarily absent.** Production-order collection, interleaving via effects, and cancellation do not exist in v1; programs must not rely on them. The ADR-0011 contracts stand — this is a deferral, not a redesign.
- **The session store is scaffolding.** Code-in-DB, `db.ident` resolution, and schema-aware box heads arrive when the database wires in (ADR-0007, ADR-0021); until then ident→uuid minting is per-session and not persistent.
- **Question #31 remains open.** The v1 map-unification stance is recorded here as a placeholder, so a future resolution supersedes a pinned behavior rather than filling a silent gap.
- **Phase plan:** ① kernel (unifier + DFS + operator boxes) + REPL + `log` → hello world; ② session store (named clauses) + backtracking over ranges; ③ collections + comprehensions; ④ `catch`/`throw` + standard error values; ⑤ `db.datom`/`db.query` wiring against `db.rs`'s checkout.
