# ADR-0004: Map/Set Key Semantics

- **Status**: Accepted
- **Date**: 2026-09-21

## Context

Brace collections in Mentaculus are a single structure that doubles as map and set: `{a, b}` is a set, `{a => 1, b => 2}` is a map. Collection primitives (`map.collect`, `{x for ...predicates...}`) need to insert solutions as keys, and collected predicates frequently still have unbound variables at collection time. Two forces bear on the key design:

- **Total ordering.** All values admit a total ordering (a language invariant), and maps are sorted structures. An unbound variable in a key position has no stable ordering against other values; any ordering by variable id would be unstable under unification.
- **Values never mutate.** If unbound variables were permitted as keys, unification could retroactively change a map's contents — e.g. after inserting `{foo(a), foo(b)}` with `a` and `b` unbound, unifying `a = b` would collapse the set from two items to one, mutating an "immutable" value.

Precedent supports restricting key groundness: SWI-Prolog dicts allow variables only in values, never in key positions; SWI's `ordsets` demands ground terms; Prolog's `setof/3` is notorious for duplicate-variable hazards with unbound keys.

This ADR decides key semantics at the *semantics* level only. At the time of writing it did not change the concrete-syntax front end (the lexer had no `=>` token and the parser had no map-pair form yet); enforcement has since landed in [ADR-0005](0005-map-pair-syntax.md). It does not settle map unification.

## Decision

1. **Representation.** A map is an immutable sorted structure `BTreeMap<Value, Option<Value>>` — key plus optional value. Key-only items are set members; items written with `=>` carry a value. This single structure subsumes both sets and maps.

2. **`=>` denotes a key-value item; a bare item is key-only.** Mixed forms are allowed — e.g. an EAV-like bag: `{width() => 10, height() => 20, class("foo"), class("bar")}`.

3. **Keys are ground at insertion.** A key must contain no *bindable* (unbound) variables. Inserting a term with a bindable variable in key position **fails the insertion** (predicate failure, consistent with Prolog failure semantics — not a runtime exception; the failure-vs-error taxonomy is question #4 and this ADR explicitly defers that distinction to it). **Values may freely contain variables.**

4. **Placeholders are allowed in key position.** `_` (and multiple `_`s) are permitted as keys; each placeholder occurrence is fresh and distinct — two placeholder keys are never equal. So `{_, _}` is a two-item set.

5. **Box keys compare by database-entity identity.** Every `foo(_)` box literal references the *same* database value (via `db.ident("foo")`); box literals do not create entities. Structurally identical box literals therefore denote the same key and dedupe: `{foo(1), foo(1)}` is a one-item set.

6. **Rationale from the relational model.** Keying a clause store by (name, arity, [type discriminators]) is exactly Prolog's predicate-indicator plus first-argument indexing. Clause indexing becomes a *user* of this same map primitive with ground summary keys — not a separate mechanism.

The motivating scenario resolves itself under ground keys: `{foo(a), foo(b)}` with `a`/`b` unbound **cannot be constructed at all** — the second insertion fails because `a` is bindable in key position. The would-be contradiction of the set shrinking from two items to one when `a = b` unifies is therefore moot.

Examples in Mentaculus syntax:

```
{}                                      // the empty map/set
{1, 2, 3}                               // a set: three key-only items
{foo() => 1, bar() => 2}                // a map: two key-value items
{width() => 10, height() => 20, class("foo"), class("bar")}   // mixed: an EAV-like bag
{_, _}                                  // two items: each _ is fresh
{foo(1), foo(1)}                        // one item: box literals dedupe by entity identity
```

## Consequences

**Easier:**

- Stable sorted iteration: keys are always ground, so the total ordering is well-defined at every point in a map's life.
- Cheap equality and dedup: entity-id identity for box keys and ground keys make key comparison structural and deterministic.
- Clause indexing falls out of the primitive (decision 6) rather than requiring a parallel store.

**Harder / follow-ups:**

- **Map unification is deferred** — how (and whether) maps unify (`{X => 1} = {a => Y}`) is a new open question (tracked in DESIGN.md as question 31). Ground keys make naive structural map unification meaningful but its semantics are undecided.
- Collecting a solution whose key is still unbound at insertion time fails the insertion — collection predicates must bind their key positions (or use `_` placeholders) before collection.
- The `=>` token was specified here without front-end enforcement at the time of writing: the lexer then had no `=>` token (it lexed as `=` followed by `>`) and the map AST node had no pair form. Enforcement has since landed — see [ADR-0005](0005-map-pair-syntax.md) (dedicated map-pair syntax: the lexer has a `=>` token and the map AST carries a pair form).
- The failure-vs-error taxonomy for a failed key insertion is deferred to question #4 (error taxonomy).
