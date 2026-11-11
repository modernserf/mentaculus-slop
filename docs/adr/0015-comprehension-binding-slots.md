# ADR-0015: Comprehension binding slots are clause-head slots

- **Status**: Accepted
- **Date**: 2026-09-25

## Context

[ADR-0014](0014-comprehension-desugaring.md) settled comprehensions as pure
desugaring over the splat and the collect calls, but deliberately left the
**binding grammar** open in question #20: whether the pre-`for` slot may be a
general expression (`[n * n for ...]`) rather than a variable bound by the
body predicates, what the fresh-variable rules are, and whether nested patterns or
other structured bindings are allowed. Separately, [ADR-0005](0005-map-pair-syntax.md)
(decision 3) restricted the map-comprehension pair binding — both sides of
`{k => v for ...}` must be bare identifiers, with `{foo(x) => y for ...}` as a
parse error. Two restrictions, stated in two places, with no principled
boundary between what a binding slot accepts and what anything else in the
language accepts.

The principled boundary already exists: comprehensions desugar to collect
calls whose inline clauses have parameter lists — **clause heads**. Clause
heads have settled grammar, fresh-variable rules, and expression forms. The
comprehension's binding slots sit exactly where those clause-head parameters
sit.

Operator decision (2026-09-25, recorded here): expressions are allowed in the pre-`for`
slot, "just as they are in a clause head" — and the scope is **all**
comprehension binding slots, not just the list form.

## Decision

**Every comprehension binding slot is exactly a clause-head parameter slot.**

```
list = [n * n for int.between(1, 3, n)]     // list form: expression head
set  = {x for predicate(y)}                      // bare map form: unchanged grammar
m    = {foo(x) => y for predicate(x)}            // pair sides: full expressions
```

- **(a) One rule, inherited.** The pre-`for` slot, the bare map form's slot,
  and both sides of the pair form each accept whatever a clause-head
  parameter slot accepts — grammar, fresh-variable rules, and pattern forms
  are inherited from clause heads, not redefined for comprehensions.
  `[n * n for int.between(1, 3, n)]` parses, and so does
  `{foo(x) => y for predicate(x)}`.
- **(b) Collected value.** The collected value per solution is the collect
  call's fresh argument unified against the head slot; solutions whose head
  cannot be produced contribute nothing. This is the relational filter
  reading, and it is a consequence of clause-head unification rather than a
  new comprehension rule — the evaluator owns the detail.
- **(c) ADR-0005 amended.** ADR-0005's decision-3 restriction ("both sides of
  the binding must be bare identifiers", with `{foo(x) => y for ...}` as a
  parse error) is lifted. ADR-0005 is edited in place with a pointer here:
  leaving its parse-error list intact would make a living doc factually
  wrong, since the front end no longer rejects what it lists. ADR-0005's
  other decisions (dedicated `=>` syntax, precedence, dynamic key
  groundness) are untouched.
- **(d) Residual pattern questions.** Questions about *pattern* grammar in
  heads — nested patterns, structure vs. names — are owned by the existing
  "Pattern-matching grammar vs. db.idents" open question in language.md
  (deliberately untracked in DESIGN.md, no question number). Question #20
  itself is fully resolved by this ADR together with ADR-0014.

## Consequences

- **Question #20 is resolved.** The comprehension grammar fork — opened when
  comprehensions were introduced, narrowed by ADR-0014 to the binding
  grammar — is closed.
- **One rule instead of a comprehension-specific grammar.** There is nothing
  to learn about comprehension bindings beyond what clause heads already
  allow; docs, parser, and future evaluator all point at the same definition.
- **ADR-0005's pair-form restriction is gone.** The parser's three
  comprehension-identifier checks are lifted; the front end no longer rejects
  `{foo(x) => y for predicate(x)}` or `[n * n for ...]`.
- **Expression heads compose with ADR-0012's infix sugar in heads**
  (`[a + b for ...]` parses as any other clause-head expression would).
- Structured-binding ambitions narrower than clause heads are off the table:
  any future extension must go through the clause-head grammar (and the
  pattern-matching open question), not through comprehension-specific
  syntax.
