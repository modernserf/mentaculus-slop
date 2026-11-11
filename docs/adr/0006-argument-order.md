# ADR-0006: Argument Order

- **Status**: Accepted
- **Date**: 2026-09-22

## Context

Prolog's conventional layouts put caller-supplied inputs before outputs: `length(List, N)`, difference-list predicates that take the accumulator as the last argument and thread the output through it, and `collect`-style predicates with the result last. This language deliberately inverts that: predicates are read as equations and assignments, so `add(sum, a, b)` should mirror `sum = a + b`.

Forces bearing on the choice:

- **Assignment-shaped reading.** The primary value being produced (or the primary subject of the clause) belongs where the left-hand side of an assignment goes: first. `add(sum, a, b)` reads as `sum = a + b`; `=(a, b)` reads as `a = b`.
- **Higher-order predicates in tail position.** Clause-valued arguments — the predicate passed to `list.collect(list, predicate)` or `apply([args], predicate)` — belong at the end, where a block or lambda naturally sits in other languages. `apply([n], range.to(0, 10))` ≡ `range.to(n, 0, 10)` reads left-to-right as "apply n to the range". *(Example updated 2026-09-29 to the range forms of [ADR-0017](0017-range-values-and-goals.md), which retired the original `int.in_range` spelling.)*
- **Left partial application.** With inputs after the output/subject, supplying a prefix of the arguments leaves the output (or the remaining inputs) unfilled: partial application applies to the left, which is the useful direction (`range.to(1, 10)` partially applied from `range.to(n, 1, 10)` waits on the subject).
- **Existing doc examples already follow this layout.** `list.collect(list, predicate)`, `apply([args], predicate)`, and the examples above were written before the rule was stated; this ADR makes the implicit rule explicit. No example changes are required.

This is intentionally a departure from Prolog convention. It will make direct migration of Prolog idioms and library layouts harder; that cost is accepted for the reading direction above.

## Decision

1. **Outputs and the primary subject come first; caller-supplied inputs come after; clause-valued arguments go in tail position.** `add(sum, a, b)` mirrors `sum = a + b`. "Output *or primary subject*" is the rule: input-only, predicate-style clauses such as `range.to(5, 1, 10)` read as subject-first (`5` is the value being tested) without contradicting the layout. The predicate argument of a higher-order clause is the last argument: `list.collect(list, predicate)`, `apply([args], predicate)`.

2. **Partial application applies to the left.** This is a consequence of rule 1, stated so it is discoverable: applying a clause to a prefix of its arguments fills the leading (output/subject) positions. A partially applied clause with its output unfilled is a waiting producer; one with only trailing inputs unfilled is a waiting consumer.

3. **Multi-mode clauses place the most-constructed value before its constituent parts.** When one clause name serves both construction and deconstruction modes, the constructed value is the first argument and the pieces follow — the same layout in both modes:

    ```
    box(constructed, tag, list)      // structure: build a box from tag and list
    box(foo(1, 2, 3), tag, list)     // destructure: take a box apart
    ```

## Consequences

**Easier:**

- Goals read as equations and assignments: the produced value is where `=` puts it. `add(sum, a, b)` and `=(a, b)` both read left-to-right.
- Higher-order calls read as "subject, then the code that processes it"; inline clause bodies sit in tail position where blocks are expected.
- Partial application has a single, predictable direction (left), which makes point-free-style definitions uniform.

**Harder / follow-ups:**

- Prolog idioms and library layouts do not transfer directly; every predicate carried over from Prolog practice must be checked against the convention (reversed argument order, accumulators moved from the tail).
- Existing predicates were checked against the rules: `collect_while(result, init_state, predicate)` conforms (constructed result first, predicate in tail position); the try/then/else soft cut (ADR-0030(6) block syntax) has no outputs and is unaffected.
- **Follow-up — splat predicate-lift operators.** Provisional prefix operators `@` / `@@` have been sketched for lifting predicates into expression position. Their names, concrete operators, and precise semantics (desugaring, fresh-variable hygiene, hoisting order, multi-solution and failure behavior) are **not decided here**; they are tracked as open question #32 in [DESIGN.md](../DESIGN.md). Nothing in this ADR's decision depends on them.
