# ADR-0013: Splat desugaring

- **Status**: Accepted
- **Date**: 2026-09-25

## Context

The splat operators were sketched (ADR-0006 follow-up) for lifting a predicate call
into expression position, so a helper call can supply one argument of a larger
call. The front end landed: `@` and `@@` lex and parse as prefix operators
over a predicate call. The evaluation semantics stayed open as question #32: exact
desugaring, fresh-variable hygiene, hoisting order for multiple splats, and
multi-solution and failure behavior — plus whether splat-after (`@@`) earns
its syntax cost.

Two forces forced the question:

- **ADR-0012 made splat-before load-bearing.** Infix arithmetic in expression
  position is sugar for a splat-hoisted predicate call (`a + b` ≡ `@+(a, b)`), so
  ADR-0012's sugar is only as exact as the splat semantics underneath it. An
  "approximately this" answer was no longer good enough.
- **Splat-after strains the relational reading.** `foo(1, 2, @@bar(3, 4))` has
  the lifted predicate consume an output of a call that already ran — an ordering
  with no clear re-run behavior under backtracking, and no motivating use.
  Symmetry alone does not pay for a second operator.

## Decision

**(a) `@` is pure desugaring** — a syntax-level rewrite with no expression
semantics of its own. `foo(1, 2, @bar(3, 4))` is exactly:

1. Introduce a compiler-fresh variable `out` (distinct per hoist site;
   nested splats each get their own).
2. Hoist the lifted predicate immediately before its innermost enclosing call:
   `bar(out, 3, 4)`.
3. Replace the splatted expression with `out`: `foo(1, 2, out)`.

Splat hoisting is textual: a splat hoists immediately before its innermost
enclosing predicate; sibling splats hoist in left-to-right textual order; nested
splats therefore hoist innermost-first. There is no commit and no
take-first — the rewrite is freely backtracking: multiple solutions of the
lifted predicate yield multiple solutions of the enclosing call. Failure
propagation is identical to the desugared form: a failing lifted predicate fails
before the enclosing call runs.

The `@` prefix is allowed in any expression position (argument position is
the motivating case); the hoist target is the innermost enclosing predicate.

**(b) Splat-after (`@@`) is dropped from the language.** Nothing needs it;
its after-hoisting semantics were the unresolved half of question #32.
Because nothing depends on it, removal is not a break: reintroduction, if
ever wanted, would be a new ADR.

**(c) The front end stays permissive.** With the `@@` token gone from the
lexer, text like `@@bar(3, 4)` lexes as two `@` operator tokens and parses as
a nested splat-before — `@(f(g))` shape — rather than a syntax error. The
concrete-syntax layer does not police this.

## Consequences

- **ADR-0012's infix-arithmetic sugar is exact.** `a + b` ≡ `@+(a, b)` is now
  a precise identity under the desugaring above, not an approximation.
- **Expression position is non-deterministic by design.** A splatted
  expression's multiplicity is its predicate's; evaluating an "expression" can
  yield many results under backtracking. This is a feature of the relational
  model, not an accident of the sugar.
- **The `@@` operator no longer exists.** The lexer's maximal-munch arm is
  gone; the glossary loses its `@@(` entry; documentation presents `@` only.
- Question #32 is resolved. ADR-0006's follow-up bullet, which deferred to
  question #32, is answered by this ADR without contradiction.
