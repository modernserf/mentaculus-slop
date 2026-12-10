# ADR-0121: Attr-pattern head validation — the compiled seam's attr table

- **Status**: Accepted
- **Date**: 2026-12-09

## Context

[ADR-0120](0120-attr-headed-datom-patterns.md) pinned the attr-headed datom pattern's _semantics_ — "the argument head must resolve to a recorded attr entity at lowering; an unknown ident or a non-attr resolution is a load error; a variable head is a load error" — but the _mechanism_ was left open, because the obvious implementation does not exist yet:

- `Idents` resolution is not recordedness. ADR-0023's resolution rule derives a UUIDv5 id for any unrecorded name, so "the head resolves" is true for typos; the strict reading needs a set of _recorded_ attr entity ids to resolve against.
- `lower()` takes no machine and no view. The interpreter's lowering is a pure AST→IR pass over an ident table; nothing in its signature can answer "is this entity a recorded attr?".

Two conformant shapes were on the table (either satisfies ADR-0120 if errors are loud at load/define):

1. **Thread an attr set into lowering** — from the glossary loader's declared-attr closure (the `db.schema(db.attr())` entities the load knows about), and from the live view at REPL define time. Errors land exactly where ADR-0120 pinned them: load and define.
2. **Runtime head validation at dispatch** — a `db.datom/1` builtin arm validating the box head against the machine's view at call time, the `db_query` pattern-validation precedent (ADR-0041's "wrong heads and arities throw"). Errors land at first call, and ADR-0120's "at lowering" wording would need amending.

Two further forces narrow the fork:

- **There are two compilers, not one.** The interpreter lowers to IR (`interp/lower.rs`); the glossary loader compiles clause bodies to stored _values_ (`compile_clause_term`), mirroring the lowering shape-for-shape by design (ADR-0025's Tier-M discipline). Whatever mechanism lands must serve both, or the two spellings diverge — one compiler admitting the sugar the other rejects (or worse, storing the sugar past the desugaring discipline).
- **`db.query` pattern-list members share the mechanism.** ADR-0120 admits the attr-headed shape at two positions; validating them "at the same seam as `db.datom/1`" versus "riding the existing unit-entry validation" is the second ADR question this ADR answers. Note the unit entry _already_ throws for non-`db.datom` member heads — the existing strictness that [ADR-0041](0041-pattern-vocabulary-scope.md)'s filter patterns will extend — so member validation has an existing home with its own timing.

A detail that shapes any threading design: `db.attr` is _not_ a reserved ident. The glossary defines it as an ordinary entry with its id pinned in source, so the marker value inside `db.schema(db.attr())` datoms is the glossary's `db.attr` entity id, not the UUIDv5 derivation a bare session derives. A probe for "the attr marker" must resolve the name the way resolution actually works — the log's `db.ident` record when one exists, the derivation otherwise — or the two compilers' values and the probe's expectation fork.

## Decision

**Head validation is static, at lowering, in both compilers: the recorded-attr table threads from each compiled seam's own read snapshot.** ADR-0120's load-error semantics stand as written; no amendment is needed.

- **The table** is the set of recorded attr ids — entities carrying `db.schema(db.attr())` — snapshotted once per compile by `Checkout::recorded_attr_ids`. The marker probe resolves `db.attr` through the log's `db.ident` record (the glossary's pinned id) and falls back to the v5 derivation when no record exists (the bare-session case, where `Db::new()` seeds no `db.attr` ident). The snapshot discipline matches the reads it guards: validation is against what the seam's own reads would serve, no fresher, no staler.
- **The interpreter's lowering** (`lower_with_attrs`) validates `db.datom/1` arguments against the threaded table: unknown head → `AttrPatternUnknown`, recorded-but-not-attr → `AttrPatternNotAttr`, a non-box argument or a >2-slot pattern → `AttrPatternShape`. The real seams thread their snapshots: REPL evaluate and the runtime submit path against the session basis, `string.parse`'s definition form against the task's read view (reads ride the view, ADR-0045 decision 6). The bare `lower` entry lowers with an **empty table** — a caller that cannot see a database rejects the sugar loudly rather than silently passing it through; test callers keep the bare entry.
- **The glossary loader** validates at its own compile: a prepass over the file (after pass 1's id assignment, before pass 2's compilation) unions the load target's basis attrs with the file's own `db.schema(db.attr())` declarations — position-independent, since a clause may sit before the entry declaring the attr it reads, and the file's staged datoms are not yet in the basis the compilation resolves against. The loader's failures are `LoadError`s; the load refuses, same as any other compile error.
- **`db.query` members validate at the same seam** — attr resolution is the one mechanism, applied at lowering in both positions (the ADR question answered per the lean: they should, and now do). But the _failure surface_ for non-pattern members is not the sugar's: a member whose head is not a recorded attr lowers as ordinary data and the unit-entry validation keeps its existing strictness (the `does_not_exist` throw for wrong heads — ADR-0041's precedent, which filter patterns will extend by recognizing their own heads at this same member seam). Only recorded-attr heads rewrite; `db.datom` boxes pass through; everything else is untouched. The disambiguation stays static, attr resolution wins.
- **The runtime is untouched.** Dispatch stays `db.datom/3`-only by arity; the builtin table gains no arm; the IR and the stored clause values carry only canonical `db.datom/3` calls and boxes — the sugar never reaches storage, dispatch, the printer, the bytecode-cache key, or undo (ADR-0120's storage discipline holds by construction, not by a runtime rewrite that must be careful).

## Consequences

**Easier**: errors are loud at load/define — the strongest failure mode ADR-0120 pinned, with no typo-becomes-empty-query window and no silent pass-through; the desugaring discipline is structural (both compilers emit only canonical shapes); the planner, undo, and stored-query vocabularies are untouched; the two compilers stay one mechanism by sharing the table's _shape_ (a set of recorded attr ids) even though one compiles to IR and the other to values.

**Harder**: lowering now depends on the caller's read snapshot — every compiled seam must thread a table, and a seam that forgets gets the empty-table strictness (loud, but a load error where a working sugar was expected; the real seams are few and all have a machine or a checkout at hand). The loader gains one prepass over the file's items per load (a few hundred item inspections — noise against the compile itself). The marker probe's two-case resolution (record or derive) is a wrinkle the reserved vocabulary does not have; it is confined to `recorded_attr_ids`.

**Follow-up work**: ADR-0041's filter patterns, when they land, recognize their pointwise-builtin heads at this same member seam (the unit-entry vocabulary grows; the lowering's rewrite does not). A reserved-head `db.attr` would collapse the marker probe to a constant — not worth the vocabulary churn today; the probe is one helper. The second number of the reserved range (0122) stays burned.
