# ADR-0003: Type Expressions

- **Status**: Accepted
- **Date**: 2026-09-21

## Context

The design uses types everywhere — `db.attr.type(...)` values like `db.attr.type([int(), int()])` or `db.attr.type(pattern())` — but no `type()` entity, grammar, or matching rules were defined. The shapes of box-valued entities (e.g. `color.rgba`'s four channels) existed only implicitly. Two design forks had to be resolved:

1. **What is a type?** The tempting answer — predicates-as-types, where a "type" is a predicate that accepts values — was rejected: static analysis of predicate bodies requires comparing _types with other types_ over bindings that have no values yet. If types are programs, that comparison is impossible or undecidable.
2. **How do box shapes get encoded?** The shapes were previously implied nowhere in the data; they needed a declarative home. The pre-existing bare `shape` concept — a schema that box-valued entities declared (`db.schema(shape())`) and a `shape(...)` record-type constructor in type position — was folded into the new attr: `db.shape` namespaced under `db.` like sibling attrs, and box-ness is carried by the attr itself rather than a separate schema.

## Decision

- **Types are data**: a closed declarative grammar of _type expressions_ — primitive refs (`int()`, `float()`, `string()`, `bytes()`), `value()` as the top ("any") type, schema refs (`color()`), `box()`, fixed-length list types (`[int(), int()]`), parameterized constructors (`list.of(t)`, `map.of(k, v)` — no `set.of`; maps double as sets), `union(...)`, and type variables (bare variables in type position, unified at the type level). _(Since extended by [ADR-0294](0294-schema-edge-discipline.md): `predicate()` joins the closed grammar as the callable ref — the clause-value check.)_
- **`db.shape` attr** (namespaced under `db.` like sibling attrs; supersedes the bare `shape` schema and `shape(...)` constructor — an entity carrying `db.shape` has box instances, and no separate shape schema exists): the declarative type shape of a box-valued entity, one datom holding a list of type expressions — purely positional, possibly containing type variables. Named shape items are not needed; anonymous inline record types were rejected (a box type is named by its schema and checked through members' `db.shape`).
- **`db.type()` schema marker**: entities whose instances may appear in type-expression position are members of `db.type` — declared directly (`union`, `list.of`, `map.of`) or inherited through schema subsumption. _(Since amended by [ADR-0294](0294-schema-edge-discipline.md): `predicate` joins the direct list, and the inherited path is the composed membership walk through the metaschema — not extends-only closure.)_
- **Schema subsumption**: a schema may extend another via `db.schema.extends` (`value: db.type`, `db.schema: db.type`); membership is the transitive closure over extends edges. This is the Rust-supertrait reading of "schema = interface". It is distinct from `db.schema` membership, which is the metaclass relation ("instances of"), not inheritance. _(Since amended by [ADR-0294](0294-schema-edge-discipline.md): only `db.schema: db.type` remains a core edge — the metaschema is the sole bridge — and membership closure composes `db.schema` and extends edges, matching the runtime walk.)_
- **Two matching rules**: entity values match by _schema membership_ (the `db.schema(X())` datom is the evidence); box values match by the _`db.shape` of the head ident_, transitively through schemas.
- **Schema = interface** (Rust-trait reading, including clause attrs as required methods); **`db.shape` = struct**; **schema membership = implements**. Schema-as-enum — the union of entities declaring a schema — comes free from membership.
- **Value conformity is a predicate**: `type.check(expr, value)` walks the declarative grammar. Checking is an ordinary predicate callable in-language, while the expression it walks remains analyzable data.
- **Static analysis of predicate bodies** is a separate best-effort pass, Hindley-Milner-flavored: unconstrained variables are `value()`; variables constrained on both sides must have compatible inferred types. Consistent with the standing position that a full typechecker is deferred — primitives and schemas get us quite far.

Rejected alternatives: `db.schema.type(...)` as a second clause-carrying mechanism (folded into `db.shape`); map literals in type position (left illegal — `map.of(k, v)` for homogeneous maps; records are expressed by naming a schema whose members carry `db.shape`, so a bare anonymous record constructor is unnecessary and was rejected); predicates-as-refinements (a dynamic-only refinement layer — deferred, not load-bearing).

## Consequences

- Type↔type compatibility over unbound bindings is now possible: types are comparable data, so a best-effort static pass over predicate bodies is well-defined.
- Conformity checking stays dynamic and in-language; the language remains dynamically typed at runtime.
- User-defined type constructors are deferred — the grammar is closed and system-defined.
- Open: the precise **compatibility relation** for the static pass (subtype-directional vs. intersection/unification-based). Tracked in [database.md](../database.md) open questions; needed before static analysis is specified in detail, not for this change.
- The linked-list worked example (`db.shape([t, ll(t)])`, with `ll.nil` carrying the empty shape `db.shape([])`) in [database.md](../database.md) Types is the reference encoding of parameterized types.

> **Amended by [ADR-0298](0298-named-type-aliases.md):** zero-item named alias refs join the grammar; an entity carrying `db.type.alias(target)` resolves transparently to its target expression in every type position.
