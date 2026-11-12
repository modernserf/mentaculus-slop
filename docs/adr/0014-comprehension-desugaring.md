# ADR-0014: Comprehension desugaring

- **Status**: Accepted
- **Date**: 2026-09-25

## Context

Comprehensions — `[x for ...predicates...]` and, since ADR-0005, the map pair form
`{k => v for ...predicates...}` — are collection written in expression position.
language.md has long stated their relationship to the collection calls as an
*equivalence*: `[x for ...]` is "equivalent to" `list.collect(list, [x]::
... end)`, but the docs were careful not to call it a desugaring, because the
two forms sat on opposite sides of an asymmetry the language had not
resolved: the comprehension appears in **expression** position while the
equivalent collect call is a **statement**-position predicate. There was no
sanctioned way to put a predicate call in expression position, so the sugar had no
expansion — the two forms were merely asserted to correspond. Open question
#20 tracked the mapping and carried that hedge.

Forces:

- **ADR-0013 removed the asymmetry.** The splat `@` is pure desugaring: a
  predicate call lifted into expression position via a fresh variable and a hoist.
  An expression-position collection can now *be* a predicate call, exactly.
- **ADR-0006 fixed the argument layout.** `list.collect(list, predicate)` puts the
  output/subject first and the clause in tail position, so a splat-lifted
  collect has an unambiguous slot for the fresh variable.
- **ADR-0005 already used the clause shape.** The map pair binding was
  decided as a two-parameter inline clause (`[k, v]::`), so the collect-call
  form is the settled spelling of "collection" in both cases; only the
  expression-position bridge was missing.

## Decision

**Comprehensions are pure desugaring** — the same character of rewrite as
ADR-0013, chained through it:

```
list = [x for predicate(y), another_goal(x, y)]
```

is exactly

```
list = @list.collect([x]::
    predicate(y)
    another_goal(x, y)
end)
```

which desugars (ADR-0013) to: a fresh variable `out`; the hoisted call
`list.collect(out, [x]:: predicate(y) another_goal(x, y) end)` immediately before
the innermost enclosing predicate; then `=(list, out)`. The fresh variable lands
in the collect's first argument — the output/subject slot (ADR-0006) — with
the clause in tail position. Map comprehensions are the same rewrite over
ADR-0005's pair binding: `m = {k => v for predicate(y), another_goal(x, y)}` is
exactly `m = @map.collect([k, v]:: predicate(y) another_goal(x, y) end)`.

Details:

- **Semantic identity, not a front-end rewrite.** The parser preserves
  comprehensions as dedicated AST nodes (pinned by a doc test), exactly as
  ADR-0012's infix arithmetic parses to operators rather than being rewritten
  to boxes. The desugaring explains what a comprehension *means*; it is not a
  parser transform.
- **Composition is free.** ADR-0013's hoisting is textual and
  innermost-first, so a comprehension nested inside another splat composes
  without new rules: the comprehension's collect hoists before the enclosing
  splatted predicate, which hoists before its own enclosing predicate.
- **Solution behavior.** `list.collect` always succeeds (zero solutions
  collect to the empty list), so the splatted expression yields exactly one
  solution; under backtracking, the enclosing predicate re-runs the collect. The
  collected elements' multiplicity comes from the comprehension body's predicates,
  inside the collect.
- **What this does not decide.** The comprehension's binding grammar is
  untouched: whether the pre-`for` slot may be a general expression
  (`[n * n for ...]`) rather than a variable bound by the body predicates,
  fresh-variable rules for the body pattern, nested patterns, and broader
  structured bindings all remain open in question #20. This ADR resolves
  #20's equivalence-vs-desugaring framing only.

## Consequences

- **One collection mechanism, one expression-position escape hatch.**
  Comprehensions are now exact sugar over `list.collect`/`map.collect` plus
  the splat; language.md presents the desugaring rather than an equivalence,
  and question #20 is narrowed to the binding grammar.
- **The comprehension's free variables are the hoist site's.** Because the
  desugaring is textual, the body predicates see exactly the enclosing scope at
  the point of use — no capture rules beyond ADR-0013's.
>
> **Amendment (2026-11-11, ADR-0033):** this prose is now literally true. An
> interim plan pin made comprehension bodies clause-local (the collect's
> alpha-rename was believed to detach shared aliases); ADR-0033's
> capture-as-extra-arguments mechanism restores the original reading — free
> names resolve through the enclosing scope at lowering. See
> [ADR-0033](0033-inline-clause-capture.md).
- ADR-0005's map pair binding now composes with the splat: `{k => v for ...}`
  is collection in expression position with the same one-mechanism story as
  lists.
