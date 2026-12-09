# ADR-0041: Pattern vocabulary scope — filters join the planned unit, negation and aggregation stay user-space

- **Status**: Accepted
- **Date**: 2026-11-13

## Context

ADR-0021 built the planned unit `db.query` on conjunction-only `db.datom` patterns and deliberately deferred the vocabulary question (#53): which filter predicates over bindings join the vocabulary, and whether negation and aggregation exist as patterns. The fork is really three different questions wearing one number, because the candidates differ in kind:

- **A filter is a pointwise test on a solution already in hand** — `age > 18`, `type.check(v, text)`. It inspects bindings only, never the database; it can only remove solutions, never add or reshape them. It stays inside conjunction's monotone, tractable core.
- **A negation is a set-level absence test** — `not db.datom(e, attr.email, _)`. For each candidate it must run a sub-query to completion and establish that _no_ row matches. It is quantified, non-monotone, and a statement about the absence of data rather than a constraint on a value.
- **An aggregation reshapes solution multiplicity** — group bindings and collapse each group to one solution. It changes what a unit's solutions _are_, not just which ones survive.

Both negation and aggregation are already expressible in user space today — negation-as-failure via the failure convention and the control constructs (`try db.datom(e, attr.email, _) then fail else true end` as a clause body), aggregation as group-then-collect over the list machinery. So #53 was never about expressiveness; it was about whether the **planner** sees these forms and can optimize across them.

Forces:

- **Filters give the planner power at zero semantic cost.** Admitting comparisons lets the planner fold a comparison into index selection: a filter `>(v, 18)` on a value slot upgrades an AEVT range-plus-filter into a range _starting at 18_ — squarely within ADR-0021's charter (the planner picking a better index from more information). Stored values carry a total order (type-tag-first, ADR-0037), so ranges are well-defined even across mixed types.
- **The placement rule filters need is one the planner already computes.** A filter can only be evaluated once its variables are bound, and "which patterns bind which variables" is exactly the dependency analysis join ordering already performs. A misplaced filter fails loudly (an unbound comparison has no solutions), so even a buggy placement cannot silently corrupt answers.
- **Negation is the first pattern the planner may not freely permute.** Placed before the pattern that binds its variable, `not db.datom(e, attr.email, _)` degenerates to "are there no emails at all?" — and unlike a misplaced filter, a misplaced negation **succeeds silently with wrong answers** (flounding). Admitting it means amending ADR-0021's reorder contract with its first safety exception, not just adding a pattern form.
- **Negation drags a sub-language in with it.** Which outer variables parameterize the absence test? `not db.datom(e, attr.email, _)` hangs on `e` but not on other bindings — Datomic needed a separate `not-join` construct precisely because inferring the shared variables is ambiguous. Admitting negation means designing that scoping story, plus the closed-world commitment it implies (absence in the checkout's snapshot — "never had an email" and "email was retracted" are indistinguishable), plus the stratified-negation safety fragment it steps up to.
- **Aggregation collides with the order contract.** A unit's solutions stream in planner-deterministic order, and `list.collect` composes with that. Aggregation inside the unit would define group order and multiplicity against a planner-chosen arrangement — moving the order guarantee from "deterministic, sort afterwards" to a design problem. Group-then-collect in user space already works and keeps the unit's meaning untouched.
- **The v1 planner has no measured need for any of this.** Shape-class ranking (ADR-0040 keeps it) plus filter-range folding covers the realistic join shapes. Speculative machinery with no consumer is what ADR-0040 declined for statistics; the same discipline applies here.

## Decision

**Filter patterns join the planned unit's vocabulary. Negation and aggregation stay user-space — decided, not deferred.**

- **A filter pattern is a box headed by a pointwise builtin** whose arguments are pattern variables or ground terms: the comparison family (`=`, `!=`, `<`, `>`, `<=`, `>=`, `==`) and `type.check`. The set is closed; new filter forms are ADR material, exactly like new pattern forms. (Disambiguation against the attr-headed datom patterns of [ADR-0120](0120-attr-headed-datom-patterns.md) is static at lowering — a head resolving to a recorded attr is a datom pattern, a pointwise-builtin head a filter.)
- **Semantics**: a filter evaluates once its variables are bound — it tests the candidate solution pointwise and removes it on failure. Filters never add solutions, so filter placement among safe positions cannot change the unit's solution set (purity), and planner-determinism holds untouched.
- **The reorder contract gains a placement rule, not an exception.** The planner must place every filter after the patterns that bind its variables; beyond that constraint it permutes freely as before. A filter whose variables no pattern binds is a malformed query — thrown at unit entry (the pattern-box validation precedent: wrong heads and arities throw), never a silent fail.
- **Filter variables do not extend `out`.** Only `db.datom` pattern variables are bound out; a filter consumes bindings, it does not introduce them.
- **Range folding is a correctness-neutral planner optimization.** A comparison on a pattern's value slot may fold into index selection (range start/bounds) when the value ordering permits; unfolded filters remain correct fallbacks. Whether folding lands with the filter vocabulary or follows measurement is an implementation-sequence choice, not a semantic one.
- **Negation stays user-space.** Negation-as-failure over the failure convention and control constructs, composed in clause bodies. The planned unit's reorder contract keeps zero exceptions, and the closed-world question is not opened. If a measured need arises (an "entities lacking X" shape too hot for user-space composition), it reopens as its own ADR carrying the scoping design — this ADR does not pretend the user-space form is as convenient or as optimizable, only that the cost of admission is not yet paid for.
- **Aggregation stays user-space.** Group-then-collect over the list machinery; the unit's solutions remain one-per-conjunction-solution, in planner-deterministic order, sort-afterwards for presentation.

## Consequences

- **`db.query` gains its first non-datom pattern form.** Pattern validation extends: filter heads are recognized at unit entry, variable-binding analysis runs across the pattern list (needed for the placement rule and the unbound-filter throw regardless), and the join gains a pass-through test level (a filter is a deterministic test at one level of the join odometer — pass, descend; fail, backtrack). Prototype follow-up in [`src/interp/builtins.rs`](../../src/interp/builtins.rs) `db_query`.
- **The comparison filters are potentially free.** With range folding, `db.datom(e, a, v)` + `>(v, 18)` costs the same as the folded range alone; without folding, the filter still removes candidates before `out`-unification. The user-space alternative (test the bindings after the unit) materializes every row first — the vocabulary change is a real efficiency win, not just syntax.
- **ADR-0021's reorder contract is refined in place**: permutation freedom is reduced only where silent-wrong-answers would otherwise be possible, and the reduction is a placement rule the planner can check statically, not a runtime hazard.
- **The closed-world and stratification questions stay closed.** No `not-join` design, no CWA statement, no safety-fragment citation — until a reopening ADR argues for them.
- **#53 resolves** in database.md; T2.2 lands in [WORKPLAN.md](../WORKPLAN.md). T2 is now decided except for its post-T3 and post-T6 rows (2.4 self-hosted planner, 2.5 text index).
