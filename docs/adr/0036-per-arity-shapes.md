# ADR-0036: `db.shape` is per-arity

- **Status**: Accepted
- **Date**: 2026-11-12

## Context

`db.shape` is declared as an ordinary attr and carries no `db.constraint.one()` — by the database's own conventions (EAVT attrs are cardinality-many; cardinality-one is opt-in via the constraint), the attr permits several values per entity. The docs nonetheless said it "holds one value": a single type list `[T1, ..., Tn]`, with the warning that repeating the attr "would mean two independent shapes". The warning presumed multiplicity had no meaning — two shapes on one entity could only be ambiguous.

Two forces broke that presumption:

- `text.link` (ADR-0035) wants an optional label slot — the wiki-style `[[target]]` / `[[target|label]]` pair. The type-expression grammar has no rest-parameter notation, so a variadic shape could not encode it (database.md § Types: true-variadic shapes are documented, not encoded); the fallback was a sibling `text.ref` inline case. But a finite set of arities on one entity is neither variadic nor single — it is two independent shapes that never compete: a 1-item box can only match the 1-slot shape, a 2-item box the 2-slot shape.
- The language's universal disambiguation key is (name/entity, arity). Clauses: one clause per (name, arity); more than one arity-matching clause is `db.error.ambiguous_clause`. Wherever multiplicity exists, arity is part of the key, and same-arity multiplicity is the error case.

Also in favor: nothing reads `db.shape` yet (ADR-0034 leaves item conformance to `type.check`, future), so the convention changes before its first consumer; and `db.index` already uses multiplicity as meaning ("repeated once per index kind").

## Decision

**A `db.shape` datom governs boxes of one arity: its own length.** An entity may carry several `db.shape` datoms — one per arity, at most one per arity. The shape list's length is the key: `[T1]` governs 1-item boxes, `[T1, T2]` governs 2-item boxes; the empty shape `[]` (already carried by `ll.nil`) governs 0-item boxes. Two shapes of the same length on one entity are the shape-analog of `db.error.ambiguous_clause` — rejected by the glossary validator. `type.check`'s box rule becomes: select the head entity's shape whose length matches the box's arity; no such shape, the box does not match that schema ref. True-variadic entities (`list`, `map` — unbounded arity) still document their element constraint in prose; per-arity encoding is for finite arity sets.

The first user is `text.link`'s optional label (ADR-0035, amended): `db.shape([value()])` and `db.shape([value(), list.of(union(string(), text.inline()))])`. The 1-slot form is the entity mention — the label synthesizes by the view from a 0-item-box target's `db.ident`.

## Consequences

- Prose aligned with declaration: `db.shape` was already cardinality-many by declaration; "holds one value" becomes "holds one value per arity". Merge semantics (#34): cardinality-one attrs are the merge-problematic case; `db.shape` joining the cardinality-many side is neutral-to-helpful.
- The glossary validator enforces the distinctness invariant (and thereby catches same-arity duplicate declarations, which previously passed silently).
- Predicate signatures (future) meet the same question — multi-arity predicates are first-class, and their per-arity signatures now have a home.
- Rejected: variadic `db.shape` (rest-parameter notation — the positional grammar explicitly lacks it); a sibling `text.ref` inline case for the mention (one concept, two cases, two render paths — the label-less link is the same concept once shapes can declare it).
