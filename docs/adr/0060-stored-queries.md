# ADR-0060: Stored queries — the punned `db.query` vocabulary and `db.query.view`

- **Status**: Accepted
- **Date**: 2026-12-01

## Context

ADR-0021 split query access into three layers — engine-internal index access, the engine-owned planned unit (`db.datom`/`db.query`), and user-space vocabulary — and anticipated its own consumer: "views/morphs want reads that react to transactions." Nothing stored or reusable existed at the high layer yet. Every view that listed data spelled its reads by hand, and the UI had no general listing control — the same gap ADR-0059 found for mutation before `db.command` and `db.command.view`.

The shape follows the typed-command analogy directly. A command value is a box headed by a `db.command()` member; the member implements the pure `db.command.batch` expansion clause; `db.command.execute` runs it; `db.command.view` is the standard control whose morph-side extra data completes context and drives the gesture. The query side wants the mirror image: a schema of query heads, a pure rows clause, a runner, and a standard view whose morph's value is the query and whose extra data narrows and displays the results.

Three design questions:

- **What is a stored query's clause?** Two candidate contracts: pattern-data expansion (the clause computes a pattern list handed to the builtin `db.query` — engine-visible shape, the exact `db.command.batch` structural twin) versus a clause body over the full read vocabulary (one solution per result row).
- **Whose params are the filters?** The user's sketch: "additional params on the morph add to the query (e.g. applying additional clauses as filters) and control how results are displayed." What exactly rides the morph versus the query value?
- **What is the name?** The obvious ident, `db.query`, is taken — it is ADR-0021's builtin, landed in the interpreter, its name pinned as reserved vocabulary. The ident namespace is flat (ADR-0047): one name, one entity.

Forces:

- Dispatch is head+arity against the engine's builtin table; glossary datoms are documentation. The `predicate.builtin` marker itself is "documentation, not semantics," kept in exact-set sync with the engine table by a drift test — so a builtin head carrying extra schema datoms does not affect dispatch or the drift test.
- The reserved vocabulary's ids are pinned to their UUIDv5 derivations (ADR-0023(c)): a reserved head needs no `db.id` and may not carry one (ADR-0050). Whatever entity wears the `db.query` name, its identity is already fixed and stable.
- Multi-schema membership is legal — an entity can satisfy multiple schemas, or none — and the metaclass precedent exists (`db.schema` is itself a schema; `predicate.builtin` extends `predicate` through `db.schema.extends`).
- Punning is house style: `db.command.view` is a view entity _and_ a callable predicate (its own bare clause is its `predicate()` attr); `ui.event` idents are overloaded by arity (the 0-item case box vs. the payload box); schema refs double as type expressions; `db.command` hosts a schema, an attr, and predicates under one prefix.
- The two clause contracts differ in evaluation semantics, not just shape: the planned unit is permuted by the planner with planner-deterministic order; a clause body evaluates in clause order through the ordinary predicate machinery (ADR-0045's forked tasks, branch-path solution order). A call whose contract depends on its argument's shape would make the order guarantee ambiguous at the call site.
- Liveness is already structural: the ADR-0054 render loop re-invokes every presented view per quiescent batch, so a view that reads the checkout re-answers its query after every transaction. Incremental maintenance is the later optimization ADR-0021 names, and it needs engine-visible query shape — a clause body is opaque to the engine.
- Event delivery is section-local and the section envelope stays compositor-side (ADR-0052): the in-language handler receives `(morph, event)` with the point in the addressed section's coordinates and no section identity. Row-level hit-testing must therefore happen in view code.

## Decision

### 1. `db.query` is both the planned unit and the stored-query schema

The ident is punned. One entity, one id (the reserved derivation — no `db.id` minted, none allowed), many roles, disambiguated by arity and position:

| Spelling                        | Role                                       | Mechanism                                         |
| ------------------------------- | ------------------------------------------ | ------------------------------------------------- |
| `db.query(out, [pattern, ...])` | the planned unit (ADR-0021's middle layer) | arity-2 call → the builtin table                  |
| `db.query()`                    | entity ref / schema ref / type expression  | the 0-item box                                    |
| `db.query`                      | the schema of stored query heads           | `db.schema(db.query())` membership datoms         |
| `db.query.rows(...)`            | the rows clause members implement          | named clause attr, the `db.command.batch` pattern |
| `db.query.run(rows, q)`         | the stored query's runner                  | a separate head — decision 3                      |

The `db.query` entity keeps `db.schema(predicate.builtin())` and gains `db.schema(db.schema())` plus `db.schema.attr_required(db.query.rows())`. The drift test is unaffected: the marker still tracks the builtin table exactly (the added datoms are schema machinery, not predicate claims), and the entity is not a member of itself, so the requiredness lands on members only. The pun buys more than the name: the schema ref and the dispatch head agree on one id by construction, the type-expression grammar reads `db.query()` as a schema ref by the plain rule (`color()`'s rule), and no id minting is needed.

### 2. A query value is a box headed by a member implementing `db.query.rows`

The clause's parameters are the leading **row slot** followed by the query box's items; it succeeds once per result row, the row slot binding the row value (usually an entity). The clause is **pure** — it reads the checkout and performs nothing, because the view runs it inside `ui.view.render` (ADR-0054's discipline applied to reads). The body is the full read vocabulary — `db.datom` patterns, `db.query` units, joins over other clauses, comprehensions — ADR-0021's high layer as a stored, inspectable value; richer reports compose the planned unit inside the clause where the engine can still plan it.

The leading output slot mirrors `db.command.batch`'s batch slot, so the subject-open arithmetic is uniform: params = items + 1 is a complete query; params = items + 2 is subject-open — the missing first parameter is the presenting screen, completed by the executing view at render time. "The morphs on the presented board" is authored `demo.board_morphs.query()` and re-parents freely, the ADR-0059 context story with reads instead of writes. Members carry `db.shape` for their items (the `ui.screen.navigate` precedent), so query values are typed box values.

### 3. `db.query.run(rows, q)` is the runner — `db.command.execute`'s read-side twin

The runner is an ordinary DB-resident glossary predicate: destructure the box, read the head's `db.query.rows` clause, apply it over the box's items through a `list.collect`. The determinism discipline **inverts**: zero solutions is an empty result, not a veto, and many solutions is the point — no single-solution assertion, and nothing commits. The runner is not reserved (reads need no gate; a definition replaces it as policy, like `db.command.execute`). It does not complete: a box short of its clause's arity throws the same full-item-list check `db.command.execute` spells, because completion is the executing view's job — the CQRS division of labor. Order is evaluation-deterministic (clause order; planner-deterministic within embedded `db.query` units) — callers wanting a specific order sort afterwards, the ADR-0021 note carried over. Purity rides the rows clause's contract and is enforced the way render purity is: by contract, with per-morph failure containment catching violations' throws.

### 4. `db.query.view` is the standard listing view

The morph's `ui.morph.value` is the query value. The render pipeline: **complete** (subject-open against `ui.screen.of`'s screen) → **run** → **filter** (each `db.query.view.filter` clause applied conjunctively per candidate row, after the query runs — `list.filter`, order-preserving) → **limit** (truncate to the first `db.query.view.limit` survivors via `collect.take` over a list producer) → **render** one row section per survivor at a 16-logical-pixel band (`ui.doc.style.body`'s line height), labeled by `db.query.view.label` — a two-parameter clause `[s, row]::` — falling back to the row's bare-string `db.doc` ("a bare row reads as its doc"), else the empty string. Zero rows render an empty tree; the limit truncates silently. The morph's size clips the rows.

One capturing card section spans the morph — `{pointer.down, click}`, the ADR-0055 authoring rule — and the row sections capture nothing: delivery is section-local and the section envelope stays compositor-side, so the handler re-runs the read pipeline (pure reads, repeatable) and computes the clicked row from the event's y over the half-open 16-pixel bands (`db.query.view.row_at`). When the morph carries `db.query.view.select` — a `db.command()` member — the handler builds `head(screen, row)` (the subject-plus-payload shape: the select command's `db.command.batch` clause takes the presenting screen and the clicked row after the batch slot) and hands it to `db.command.execute`; the transaction stamps the completed command, ADR-0059's audit story intact. There is no default: without the attr, clicks do nothing. The standard selection vocabulary (`ui.screen.select`) remains ADR-0059's follow-up, untouched here.

Morph-side params are extra data (the `db.command.view.label` model): the query value names what to ask — reusable, re-parentable, shareable across morphs — while the morph decides how this presentation narrows and displays it. Filters apply post-query on purpose: pushdown would need engine-visible shape (decision 5's evolution path), and at Mentaculus scale post-filtering is honest user-space composition over the middle layer.

### 5. `ui.view.complete` factors the shared subject-open completion

Both standard views complete values against a clause attr with the same arity arithmetic, so the walk becomes one predicate: `ui.view.complete(out, value, attr, morph)` — pass the value through when complete, prepend `ui.screen.of`'s screen when subject-open, throw `db.error.type_mismatch` when the value is neither or when its head implements no such clause. `db.command.view`'s completion clause shrinks onto it (behavior pinned by the button's existing test), and `db.query.view`'s render and handler share it. The "+1 complete, +2 subject-open" rule is uniform because both clause attrs carry a leading engine-facing slot (`batch`, `row`).

> **Amendment (2026-12-07, [ADR-0093](0093-view-punning.md)):** decision 4's `db.query.view` merged into the `db.query` schema entity — the second pun on the ident, one name now covering the planned unit, the stored-query schema, and the default listing view — and the morph-side attrs re-named one hop shallower: `db.query.filter`/`db.query.limit`/`db.query.label`/`db.query.select`. The pipeline and the `ui.view.complete` factoring are unchanged.

## Consequences

**Easier:**

- Listing is authoring a value: a query member is a box head with a pure rows clause, a query morph is that value plus display params — the code-as-data stance ADR-0059 gave mutations, now for reads.
- Saved questions are live by construction: the render loop re-answers after every transaction; no query machinery is built for it. Incremental maintenance stays available as the later optimization, needing only an engine-visible method on the same schema.
- The type grammar, the subject-open convention, the extra-data model, and the policy story all reuse landed mechanisms verbatim — the vocabulary is one schema attr, one runner, one view, five extra-data attrs, and a factored completion predicate.
- `ui.view.complete` is generic over the clause attr, so future context-supplying views inherit the completion story without copying the button's arity walk.

**Harder:**

- Rows-clause purity is by contract, not engine-enforced — same as render purity, but two places now carry the discipline.
- Filters do not push down; a highly selective filter over an expensive query re-runs the full query per render. Acceptable at scale; the fix is the pattern-expansion method, not a v1 complication.
- Row rendering is label text only in v1. Per-row custom views need a render contract for bare values — `ui.view.render` takes a morph entity and cannot ride one — recorded as question #60 rather than solved here.
- The pun's arity discipline is permanent: `db.query/2` is the planned unit forever, so the runner lives one head over. Calls whose order guarantee matters must name the head they mean — which is the point.

**Follow-up work this creates:**

- **Engine-visible stored queries** (question #61): an optional pattern-expansion method beside `db.query.rows` whose clause computes a planned pattern list — the door to filter pushdown, incremental (live-query) maintenance, and the self-hosted planner consuming stored queries. Addable without changing the value shape: the runner prefers the engine-visible form when present.
- **`ui.screen.select`** (ADR-0059's own follow-up): the default `db.query.view.select` head, with highlight rendering reading the selection as ordinary state.
- **Demo migration**: a demo query member and a query morph on a demo board, replacing hand-spelled listings the way ADR-0059 retired the hand-spelled navigations.
- **Structured-doc label fallback** and the row-view seam (question #60) when the first per-row-rich consumer appears.

## Rejected alternatives

- **`db.select` / `db.report` / `db.relation` for the schema name**: a parallel name avoids the collision by paying for a minted id, a second prefix, and a permanent glossary split between the planned unit and the stored form of the same concept. `db.relation` additionally overclaims set semantics a clause body does not provide; `db.report` implies formatted output, which is the view's job.
- **Renaming the builtin instead**: ADR-0021 pinned `db.query` as the working name and the interpreter landed it; renaming a reserved head to free the name for a schema inverts the cost — the vocabulary would fork every existing call site.
- **Pattern-data expansion as the v1 contract**: engine-visible and the exact `db.command.batch` structural twin, but the v1 pattern vocabulary is conjunction-plus-filters only (ADR-0041), authoring raw patterns with stored varrefs by hand is hostile, morph-side clause filters do not compose with pattern data, and the filter-pattern `db_query` extension (WORKPLAN 2.6) is unlanded. It stays the evolution path (question #61).
- **`db.query/2` doubling as the runner** (dispatch on argument shape): dispatch is head+arity, and a box headed by a query member is _distinguishable_ from a pattern list — but one head serving both contracts would make the order guarantee ambiguous at every call site. The runner is one head over, and the runner's shape check declines a raw pattern list cleanly (`list` is a box whose head implements no rows clause).
- **Row clicks addressed per row section** (each row capturing, its section identity delivered in-language): the section envelope stays compositor-side (ADR-0052) — the handler would receive a section-local point with no row identity. One capturing card with in-view hit-testing is the shape the delivery model supports.
- **Filter params inside the query value** (extra box items instead of morph extra data): conflates the reusable question with the per-presentation narrowing — the stale-on-re-parent mistake ADR-0059 rejected for command context. One query value serves many morphs; filters are the morph's decision.
