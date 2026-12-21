# ADR-0037: Ordering vocabulary — the `ord.*` family

- **Status**: Accepted
- **Date**: 2026-11-12

## Context

Every value admits the total ordering — type-tag-first, fixed NaN placement (glossary `value`, `src/value.rs`) — and that ordering already sorts map keys, brace collections, index keys, and `list.sort` output. But it is unreachable as a _predicate_: the infix comparisons are numeric by decision (ADR-0024(5) — `1 < "a"` succeeding by type-tag accident was the rejected reading), so no vocabulary exists for asking the standard-order relation between two arbitrary values. Downstream consumers wait: bytes' comparison needs (ADR-0028 decision 8 explicitly deferred to "#56 owns ordering predicates"), generic algorithms that branch on relative order, and any future sort-by-alternative-ordering work that wants a spelling for the standard order as one option among several.

ADR-0024(5) sketched the family (`ord.cmp(compare, a, b)`, `ord.min(min, a, b)`, …) and deferred it to stdlib work, tracked as question 56. The forks:

- **What is the three-way result?** A comparator returns less/equal/greater. Ints `-1/0/1` sort for free but make `=`-comparisons cryptic (`o = -1` reads as arithmetic accident, not "less"); the engine's enum precedents (`db.error`, ADR-0016; `text.block`/`text.inline`, ADR-0035) are schema-backed boxes — pattern-matchable, self-documenting, and already type-expression-ready.
- **How wide is the family?** ADR-0024 named `cmp` and `min`; the wrapper predicates (`lt`/`le`/`gt`/`ge`) give the heterogeneous reading the infix operators deliberately refuse — `ord.lt(1, "a")` is meaningful (ints precede strings), and `=` already covers equality, so no `ord.eq/2`.
- **Comparator abstraction?** Higher-order comparison (sort-by-key, clause-valued comparators) is buildable since ADR-0033 landed clause values, but drags higher-order builtin semantics into this ADR. It is not needed by anything here.
- **String collation?** "Follows collation rules rather than code-point order" was the #56 sketch, but which rules (UCA? locale parameterization?) is a real decision with a Unicode dependency, and nothing downstream forces it yet — the text index (#33) is T6-era work.

## Decision

1. **The three-way result is an enum: `ord.ordering`.** An enum-type schema (the ADR-0016 pattern): `db.schema(ord.ordering())` members extending `ord.ordering()` via `db.schema.extends`, the enum extending `db.type()` — so `ord.ordering()` is a type expression and a receiver head (`ord.ordering(o):: …` type-member-matches any ordering value, ADR-0034). Three cases, **0-item boxes** (the uuid-value shape — the result carries no payload beyond which case it is): _(Since superseded by [ADR-0294](0294-schema-edge-discipline.md): the case→enum and enum→`db.type` extends edges are dropped — cases join once by `db.schema`, and the enum is a type expression through the metaschema.)_

   - `ord.lt()` — the first value orders before the second.
   - `ord.eq()` — the values order equal (which, per the `src/value.rs` invariant, means `=` succeeds: the ordering's Equal coincides with value equality).
   - `ord.gt()` — the first value orders after the second.

   The enum and its cases are **core-seeded** (`SCHEMA_MEMBERSHIP_SEEDS`/`SCHEMA_EXTENDS_SEEDS`, the `db.error` precedent): the engine constructs ordering values in a bare session, so the type edges must exist before any `:load`. Case heads join `VALUE_HEAD_NAMES` — constructed boxes render by name, and `ord.lt()` box literals in source resolve to the pinned derivation.

2. **Case and predicate share a name, arity-disjoint.** `ord.lt` is both the ordering case (0-item box value) and the wrapper predicate `ord.lt(a, b)` — the `ok`/`fail` precedent (arity-0 always-succeeds goal and arity-1 option box under one name). The bijection is exact: `ord.lt(a, b)` succeeds iff `ord.cmp(o, a, b)` succeeds with `o = ord.lt()`. No `ord.eq/2` — `=` already is the value-ordering equality (ADR-0026), so a wrapper would duplicate it.

3. **The family, native builtins** (the `bytes.*` landing path: static table, `db.schema(predicate.builtin())` glossary entries with executable tests, no `predicate()` clause):

   > Amended by [ADR-0038](0038-ordering-family-as-glossary-clauses.md): only `ord.cmp` landed native; the wrappers and selectors are DB-resident glossary clauses over it (the `boolean`/`option`/`result` path), and their heads left the reserved builtin set. The vocabulary, arity split, and semantics below stand unchanged.
   - `ord.cmp(out, a, b)` — out unifies with the ordering value of `a` against `b`. Exactly one solution for ground inputs.
   - `ord.min(out, a, b)` / `ord.max(out, a, b)` — out unifies with the lesser/greater input. A tie unifies out with the **first** argument — deterministic by construction, and safe because a tie means the values are `=`-equal, so either unifies.
   - `ord.lt(a, b)` / `ord.le(a, b)` / `ord.gt(a, b)` / `ord.ge(a, b)` — subject-first predicate style (the `range.to` reading of ADR-0006): succeed or fail, never throw.

4. **The family has no strict input slots — it cannot.** Every value admits the ordering, so there is no type to mismatch: no `type_mismatch` throw exists anywhere in the family (the lists/maps convention applies to type-restricted families; this one is total). The only failure is an **unresolved input** — an unbound operand fails the predicate (the order-sensitivity discipline: `ord.cmp(o, u, 1), u = 0` fails; `u = 0, ord.cmp(o, u, 1)` proceeds). Out slots unify (binding when unbound, checking when bound).

5. **NaN and the cross-type readings come free.** The family delegates to the value ordering unchanged: NaN has its fixed placement (`ord.cmp(o, nan, 1)` is `ord.gt` — IEEE totalOrder's canonical NaN sorts greatest), and the type tags order wholesale — ints precede floats precede strings precede bytes precede boxes precede maps (the tag order of `src/value.rs`). All ints order before all floats: `ord.cmp(o, 1.5, 2)` is `ord.gt` — numerically less, tag-wise after. Numeric cross-type comparison is the infix operators' business (ADR-0024), never this family's. Nothing here re-derives what `cmp_values` already does.

6. **Strings compare by code-point order — collation is a separate family, later.** `ord.*` over strings is `str`'s scalar-value order (which is UTF-8 byte-lexicographic; the same order the map-key and index machinery already applies). Collated string comparison — case-insensitive, locale-aware, natural-sort — is a **different ordering**, exactly as numeric comparison is a different ordering from the standard one: it gets its own vocabulary under its own decision, not an option flag on `ord.*`. Undefined today; nothing blocks on it. ADR-0024(5)'s "string-comparison predicates following collation rules" rider is superseded by this framing — when collation lands it will not be an `ord.*` member.

7. **Comparator abstraction is out of scope.** Higher-order comparison (sort-by-key, clause-valued comparators, `list.sort` with an alternative ordering) is deferred — buildable since ADR-0033, but a separate decision about higher-order builtin surface. This ADR fixes only the standard-order vocabulary that names the ordering every value already admits.

## Consequences

- The standard ordering is callable for the first time: `ord.cmp(o, a, b)` branches, the wrappers filter, `ord.min`/`ord.max` select — heterogeneous comparisons (`ord.lt(1, "a")`) are expressible without the infix type-tag accident.
- Bytes' deferred comparison note (ADR-0028 decision 8) closes: `ord.cmp`/`ord.lt` are the bytes comparison; no `bytes.compare` was ever needed.
- Eight builtin heads (`ord.cmp/min/max/lt/le/gt/ge` callable; `ord.lt/eq/gt` also value heads) join the reserved vocabulary; the glossary grows nine entries (`ord.ordering`, the three cases — `ord.lt`/`ord.gt` doubling as the wrapper predicates — and `ord.cmp/min/max/le/ge`), and the exact-set drift tests grow with them in the same pass.
- The core schema graph grows eight seed edges (enum membership + extends, per case); the seed-count test adjusts via the constants, not by hand.
- Doc updates this ADR retires conditions on: stdlib.md's bytes bullet ("ordering as predicates waits on #56") and `list.sort` bullet ("still-open vocabulary"), the `<`/`>`/`<=`/`>=` glossary entries' "(question 56)" riders, language.md's operator-entities paragraph, DESIGN.md's dependency map and open-questions table, and WORKPLAN.md's 8.1 row.
- Follow-ups: comparator-driven generic algorithms (a separate ADR when a consumer appears); collated string comparison (own decision, own family); enumeration modes for `ord.min`/`ord.max` deliberately not granted — the family is deterministic, and generators over orderings are the sort machinery's business, not this vocabulary's.
