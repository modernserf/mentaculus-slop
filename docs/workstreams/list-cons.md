# Workstream: list-cons

Charter (seeded from triage in the primary workspace): add `list.cons(cons, head, tail)` — the list structural-view predicate, `box/3`'s reading over lists — to the stdlib and glossary, and replace the codebase's paired `list.first` + `list.rest` decompositions with single `list.cons` calls.

## Problem

Decomposing a list today takes two predicates and an intermediate variable:

```
list.first(x, l)
list.rest(rest, l)
```

The pattern appears roughly twenty times across `docs/glossary.mnt` and `docs/demo.mnt` — recursive walkers, row/column descdents, filter pipelines — each site inventing a `rest`-flavored variable and doubling the call noise. Meanwhile `box/3` already established the structural-view pattern for boxes: one predicate, `v` deciding the mode — resolved, it decomposes (unresolved slots bind, resolved ones check); unresolved, it constructs. Lists are boxes (head id `list()`), but `box/3` exposes only the id+items view; there is no head+tail view, and no construct direction for lists at all (`[h, ...t]` has no spread syntax — the only way to build a list from a head and a tail today is `list.append`).

## Decisions already made at triage (do not relitigate)

- **Signature is `list.cons(cons, head, tail)`** — the structural view first, exactly `box/3`'s `v` slot (ADR-0006 out-first). `list.cons(c, h, t)` holds iff `c` unifies with the list whose first item is `h` and whose tail is `t`.
- **`box/3`'s mode discipline, mirrored exactly.** A resolved `c` decomposes: `h` unifies with the first item, `t` with the rest (unresolved slots bind, resolved ones check — plain unification either way). An unresolved `c` constructs: `h` must resolve to a value and `t` to a list, and the built list unifies into `c` — order-sensitive like `box/3`'s construct mode (construction needs concrete items).
- **The failure discipline is `box/3`'s never-throws, not the list-family strict-throw.** `list.cons` is the structural-view predicate — the `box/3` family — not a list operation on list operands: a non-list `c`, a non-list `t` in construct mode, an unresolved slot where construction needs a concrete value, and empty-list decomposition (no head — the `list.first` failure verbatim) all fail the predicate, zero solutions, never a throw. The ADR records the family boundary.
- **`list.first` and `list.rest` stay.** Single-item access (`list.first`) and tail-only access stay idiomatic; `list.cons` replaces only the paired spellings. Their entries gain a cross-reference to `list.cons`, not a deprecation.
- **Replacement scope: paired decompositions only.** Every `list.first(x, l)` immediately followed by (or paired with) `list.rest(rest, l)` over the same list becomes `list.cons(cell, x, rest)` — including the `try`/`then`-wrapped recursive-walker sites. Lone `list.first` calls (the option/result lift examples, the "head of whichever list has one" pick, single-item extraction) stay.

## ADR questions (decide in the ADR, don't relitigate the lean)

- **Family boundary**: why the never-throws discipline despite living in the `list.*` namespace (the structural-view reading vs. the operation reading — `box/3`'s precedent verbatim).
- **Empty list**: decomposition fails (no head), matching `list.first`/`list.rest` — not head = `fail()` or some sentinel.
- **Construct mode strictness**: unresolved `head`/`tail` in construct mode fail (order-sensitive, `box/3`'s precedent) — no suspension/choicepoint machinery.

## Slices

1. **ADR: `list.cons` and the structural-view family boundary** — the mode discipline, the failure-discipline decision, the empty-list rule, `list.first`/`list.rest` retained. DESIGN.md ADR index updated in the same slice.
2. **Engine + glossary entry** — `list_cons` builtin (mirroring `box3`), machine dispatch, builtin-name registry; the `list.cons` glossary entry (`db.doc` + executable tests, alphabetically between `list.concat` and `list.count`); stdlib.md § Lists bullet; cross-reference sentences in the `list.first`/`list.rest` entries.
3. **Replacement pass** — every paired `list.first` + `list.rest` site in `docs/glossary.mnt` and `docs/demo.mnt` rewritten as one `list.cons`; drift tests and glossary `test()` attrs pass unchanged in meaning.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index line for the ADR.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.
