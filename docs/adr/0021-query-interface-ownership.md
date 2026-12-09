# ADR-0021: Query interface ownership — the database owns the planned datom-pattern interface

- **Status**: Accepted
- **Date**: 2026-11-04

## Context

Previous iterations put a low-level interface on the database — direct access to the index projections — and implemented the high-level query layer in user space. With the interpreter-era design underway, the fork reopens: should the database own its high-level interface and do its own query planning?

Forces:

- **Index membership policy is DB-resident and schema-coupled** (ADR-0007). AVET is opt-in per attr, evaluated per transaction, and tracked in `AttrMeta`. Which index can serve a pattern depends on that state, so a user-space planner must either duplicate the knowledge or silently degrade to scans — and query behavior would shift under unrelated `db.index` schema edits.
- **Binding-shape dispatch is engine information.** Which slots of a pattern are bound at call time decides everything (probe vs. range vs. scan), and the language has no groundness-introspection predicates (`nonvar`/`ground`) — user-space dispatch cannot even observe binding shapes.
- **The database is already its own query consumer.** `db.constraint.unique` is enforced lookup-before-commit via AVET; `db.schema.attr_required` scans members (ADR-0020); `db.ident` resolution; the bytecode cache looks up by source hash AVET-style (ADR-0007). The engine cannot call user space for these — query machinery exists either way; the question is whether it stays private or becomes the contract.
- **Reads are pure.** A task holds a basis checkout as a fixed snapshot, and reading against it is pure (language.md, "The effects model"). A query evaluated as one unit against one checkout is genuinely side-effect-free.
- **But predicate ordering is observable.** Effects interleave with predicates, and `list.collect` collects in input order. No planner — engine- or user-owned — may reorder a clause body's predicates. This bounds what "the database does its own planning" can mean.
- **Live queries, later**: views/morphs want reads that react to transactions, and incremental re-evaluation requires the database to understand query shape. A user-space query is opaque — re-runnable only as a whole. Not needed for v1, but it shapes the boundary now.
- **Prior art**: Datomic, DataScript, and Datahike all ship the query engine in the library. Mentaculus is already Datomic-shaped (datoms, EAVT/AEVT/AVET/VAET, `db.ident`, the transaction log).

## Decision

The database owns the **middle** of a three-layer split — and only the middle:

- **Low — index access** (EAVT/AEVT/AVET/VAET cursors and point lookups; today's `Checkout` API: `attr_values`, `entities_with`, `entities_by_value`). Stays **engine-internal**. Not exposed as language predicates in v1; promotion later only on demonstrated, measured need (the Datomic `datoms` power-user API is the precedent, not the default).
- **Middle — the planned datom-pattern interface.** Engine-owned, and the database's language surface:

- **Pattern predicate** `db.datom(e, a, v)` — unifies entity, attribute, and value against the checkout's basis view (retracted datoms absent). Each call is planned from its binding shape: all bound → EAVT membership probe; attribute + value bound → AVET when declared, else AEVT + filter; attribute bound, value free → AEVT range; entity bound → EAVT range; nothing bound → scan. Solutions stream in **index order** — deterministic, since stored values carry a total order — which composes with `list.collect`'s input-order guarantee and the language's concurrent-solutions model.
- **Planned unit** `db.query(out, [pattern, ...])` (ADR-0006 argument order, output first) — succeeds once per solution of the conjunction, `out` bound to the variable bindings. Evaluated against one checkout, the unit is pure, so the planner may **permute patterns within the unit** for selectivity. This is the only place reordering is allowed; clause bodies stay programmer-ordered.
- `db.query`'s solution order is **planner-deterministic** (same query + same checkout ⇒ same plan ⇒ same order), not programmer-predictable; callers wanting a specific order sort afterwards.
- **No new concrete syntax**: patterns are ordinary boxes — code as data — so nothing here blocks on the notation question (#2). A _stored_ query stays ground via the id-carrying variable-reference convention (database.md, "Values and groundness"). (Amended by [ADR-0120](0120-attr-headed-datom-patterns.md): attr-headed boxes join the pattern positions — `db.datom/1` and this unit's pattern list — as compile-time sugar over the same `db.datom/3` calls.)
- **No Datalog evaluator is built.** The engine plans primitive patterns only; joins and recursion across user clauses come from the existing predicate machinery and backtracking. History-positioned reads (`as-of`) go through basis selection (ADR-0008); a transaction-slot pattern variant is a possible later extension, not v1. `db.datom`/`db.query` are the working names.

- **High — query vocabulary** (pulls, entity→map readers, filters, application queries). **User-space clauses** over the middle: inspectable, editable, code-as-data. The prior iterations' mistake was not having a low-level interface — it was having _only_ it, which made every join programmer-planned. Vocabulary stays user space; planning moves inside.

Engine-internal query consumers — constraint enforcement, requiredness scans, ident resolution, bytecode-cache lookup — use the same machinery: one lookup implementation.

## Consequences

- The engine gains a planner. Per-pattern index selection is cheap and safe; join ordering _within_ a `db.query` unit needs cardinality estimates, so a statistics source becomes an open question (per-attr counts as maintained derived data vs. computed on demand). Correctness never depends on statistics — only reorder quality does.
- The v1 pattern vocabulary is conjunction-only. Which filter predicates over bindings join the vocabulary, and whether negation and aggregation exist as patterns, are open questions — deliberately not solved here.
- The self-hosted planner stays possible without changing this contract: the engine could call an in-language planner predicate with (patterns, exposed statistics) and ship an engine-default planner — planning as code-as-data without giving up the contract. Far future; noted so the boundary is not mistaken for a permanent engine monopoly.
- User-space vocabulary composes pattern predicates in programmer-chosen order (observable), while `db.query` reorders internally — both are documented choices, not accidents.
- Live/incremental query maintenance for the browser remains available as a later optimization: query shape is engine-visible.
- Keeping the low layer internal means no accidental full-scan APIs in user space: hot paths go through `db.query`, and the planner — not the programmer — owns index choice.
