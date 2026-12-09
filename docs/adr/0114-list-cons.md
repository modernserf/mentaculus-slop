# ADR-0114: `list.cons` — the list structural view and the structural-view family boundary

- **Status**: Accepted
- **Date**: 2026-12-09

## Context

Decomposing a list takes two predicates and an intermediate variable:

```
list.first(x, l)
list.rest(rest, l)
```

The pattern appears roughly twenty times across `docs/glossary.mnt` and `docs/demo.mnt` — recursive walkers, row/column descents, filter pipelines — each site inventing a `rest`-flavored variable and doubling the call noise. Meanwhile [ADR-0006](0006-argument-order.md)'s out-first convention and the `box/3` entry already established the structural-view pattern for boxes: one predicate, the value slot deciding the mode — resolved, the predicate decomposes (unresolved slots bind, resolved ones check); unresolved, it constructs. Lists are boxes (head id `list()`), but `box/3` exposes only the id+items view; there is no head+tail view, and no construct direction for lists at all — `[h, ...t]` has no spread syntax, and the only way to build a list from a head and a tail is `list.append`.

The forces:

- **The structural-view precedent is exact.** `box/3` (`box(v, id, items)`) holds iff `v` unifies with the box whose head id is `id` and whose items are `items`; a resolved `v` decomposes, an unresolved `v` constructs (order-sensitive — construction needs concrete slots). A list-shaped `v` decomposes through the same predicate, yielding the `list()` id and the item list. The head+tail view is the same reading one level of interpretation deeper, and the call sites want exactly it.
- **Two failure disciplines meet in one namespace.** The `list.*` operation family (stdlib.md § Lists) is strict: a non-list operand throws `db.error.type_mismatch("list", received)`, and emptiness fails the predicate. The structural-view family (`box/3`) never throws: a non-box `v`, a compound box in the id slot, a non-list in the items slot — all fail the predicate, zero solutions. `list.cons` lives in the `list.*` namespace but is structurally `box/3`'s predicate; which discipline governs is a real fork.
- **The empty list.** A cons cell has a head; `[]` has none. Decomposition of `[]` must either fail (the `list.first`/`list.rest` behavior verbatim) or bind some sentinel.

## Decision

**`list.cons(cons, head, tail)` is the list structural-view predicate — `box/3`'s mode discipline over the head+tail view — and it inherits `box/3`'s never-throws failure discipline, not the list-operation family's strict-throw. `list.first` and `list.rest` stay; `list.cons` replaces only the paired spellings.**

- **Signature is `list.cons(cons, head, tail)`** — the structural view first, exactly `box/3`'s `v` slot (ADR-0006 out-first). `list.cons(c, h, t)` holds iff `c` unifies with the list whose first item is `h` and whose tail is `t`.
- **A resolved `c` decomposes.** `h` unifies with the first item and `t` with the rest — unresolved slots bind, resolved ones check, plain unification either way (`box/3`'s decompose mode verbatim; `list.cons([1, 2, 3], h, t)` binds `h = 1`, `t = [2, 3]`). A non-list `c` — any non-list value — fails the predicate.
- **An unresolved `c` constructs.** `h` must resolve to a value and `t` to a list, and the built list unifies into `c` (`list.cons(c, 1, [2, 3])` binds `c = [1, 2, 3]`). Order-sensitive like `box/3`'s construct mode: an unresolved `h` or `t`, or a non-list `t`, fails the predicate — no suspension, no choicepoint. Construction needs concrete items; that is the same order-sensitivity `box/3` accepted for the id slot, and the resolution order is always `c`, then the input slots.
- **The failure discipline is `box/3`'s never-throws.** The family boundary runs through the _reading_, not the namespace: a predicate whose job is to decompose or construct a value by unification belongs to the structural-view family, whatever its name prefix. `list.cons` is `box/3`'s head+tail reading — a non-list `c`, a non-list `t` in construct mode, an unresolved slot in construct mode all fail silently, zero solutions, never a throw. The strict-throw convention keeps governing the _operations_ — predicates that take a list operand and compute (`list.length`, `list.at`, `list.append`, …); `list.cons` computes nothing, it _is_ the list. Consequence: `list.cons` is usable as a test and a generator without `catch` scaffolding, matching how `box/3` is used.
- **The empty list fails decomposition.** `list.cons([], h, t)` has zero solutions — the `list.first(x, [])` failure verbatim. No sentinel head, no `fail()`-value binding; absence and emptiness fail the predicate, the ordinary signal, and the caller lifts via `option` when a value is wanted (the family convention `list.first`'s doc already states).
- **`list.first` and `list.rest` stay.** Single-item access and tail-only access remain idiomatic — `list.first` is the option-lift vocabulary's workhorse (`option(o, list.first(l))`), and neither alone needs the cons view. Their entries gain a cross-reference to `list.cons`, not a deprecation. The replacement pass rewrites only paired decompositions: every `list.first(x, l)` paired with `list.rest(rest, l)` over the same list becomes one `list.cons(cell, x, rest)`, including the `try`/`then`-wrapped recursive walkers. Lone `list.first` calls (the "head of whichever list has one" picks, single-item extraction, the option/result doc examples) stay.

## Consequences

**Easier**: the roughly twenty paired-decomposition sites collapse to one call each, killing the intermediate `rest` variables and the two-line boilerplate; list construction from a head and a tail exists without `list.append`; the glossary entry's executable tests pin both modes and every failure case; the structural-view family now covers both of Mentaculus's compound values uniformly (`box/3` for the id+items view, `list.cons` for the head+tail view).

**Harder**: two failure disciplines now share the `list.*` namespace — a reader must know that `list.cons` fails silently where `list.length` throws on a non-list (the entries' `db.doc`s carry the boundary, and this ADR is the citation); the construct mode is order-sensitive, so `list.cons(c, h, t)` with unbound `h` fails where a lazier unification reading might suspend — the same limitation `box/3` has always had, now in two places.

**Follow-up work**: none planned — if a third structural view ever appears (a map's key+value+rest view, say), it should join this family and cite this ADR's boundary rule.
