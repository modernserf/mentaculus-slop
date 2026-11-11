# ADR-0005: Map Pair Syntax

- **Status**: Accepted
- **Date**: 2026-09-21

## Context

[ADR-0004](0004-map-keys.md) specified `=>` at the *semantics* level — a key-value item inside a brace collection — and explicitly deferred front-end enforcement ("the lexer has no `=>` token and the parser has no map-pair form yet"). Landing the enforcement raises a syntax-level fork the earlier ADR did not settle: is `=>` an **operator** (with a prefix box form like `=(a, b)`, an operator-table entry, and thereby possibly a first-class pair *value*), or **dedicated map-pair syntax**?

Forces bearing on the fork:

- Maps are the only structure with a value-carrying item form. Nothing else in the language needs `=>` — lists, clauses, and calls all have positional forms.
- The operator reading would admit pairs anywhere an expression is allowed (`=>(a, b)` in prefix position, `[a => b]` in a list), inventing a pair *value* the semantics layer has no meaning for. It would also put `=>` in the operator set, committing question #2's operator-set breadth (and a new database entity for the operator box) before any evaluator exists.
- Map comprehensions need to bind both sides of collected solutions — `map.collect` accepts a two-parameter inline clause — so the pair form wants a comprehension reading too.
- Whatever the concrete syntax, key groundness stays a *dynamic* concern: ADR-0004's ground-at-insertion rule is evaluator behavior at insertion time, not a property a parser can check on source text.

## Decision

1. **Dedicated syntax, not an operator box.** `=>` is map-pair syntax. It does not become an operator: there is no `=>(a, b)` prefix form, no operator-table entry, and no database entity. Pairs are structurally impossible outside brace literals — the AST has no general pair expression. Consequences of this framing: `=>` outside a brace literal is a **parse error**, and a nested pair in value position (`{a => b => c}`) is a **parse error**, not a silent left- or right-association.

2. **Precedence: separators cut items; the pair arrow spans full expressions.** The `=>` split sits below separators and above the infix layer. Separators (commas/newlines) cut between items first; within an item, the key side and the value side are each full expression-parser results, and `=>` never enters the infix Pratt table. So `{a + b => c * d, e}` has two items: the pair `a + b => c * d` and the bare item `e`. Like the `::` clause marker, the arrow may be preceded by separators, so a key and its `=>` may be split across a newline within one item. This is the only reading under which map literals parse sensibly: binding `=>` tighter than infix would shred `{a + b => c}` into `a + (b => c)` — a nonsensical map. It is stated plainly here so the precedence ladder is unambiguous.

3. **Map comprehensions take a pair binding.** `{k => v for ...predicates...}` is collection written in expression position, equivalent to `map.collect(map, [k, v]:: ...predicates... end)` — the inline clause takes a two-parameter list, one name for the key and one for the value. The bare form `{x for ...}` is unchanged: key-only collection with a single-identifier binding. *Amended by [ADR-0015](0015-comprehension-binding-slots.md): binding slots are clause-head slots, so the original bare-identifier restriction on both pair sides (and its `{foo(x) => y for ...}` parse error) is lifted — pair sides are full expressions, exactly as clause heads allow.* Broader structured bindings are governed by the clause-head grammar (ADR-0015); pattern-form questions remain open under the pattern-matching grammar question.

4. **Key groundness stays dynamic (ADR-0004 reaffirmed).** The parser accepts variables in key position — `{x => 1}` parses. Rejection of *bindable* keys is semantic insertion failure, enforced later by the evaluator, never by the parser. `_` remains legal as a key, fresh per occurrence.

Examples:

```
{width() => 10, height() => 20, class("foo")}    // mixed: pairs and a bare item
{a + b => c * d}                                 // key and value are full expressions
{k => v for predicate(y), another_goal(x, y)}         // ≡ map.collect(map, [k, v]:: ... end)
{_, _ => 1}                                      // `_` legal as a key; parses
```

Parse errors (front end rejects, in the `parser_rejects_malformed` style):

```
a => b                        // `=>` outside braces
{a => b => c}                 // nested pair in value position
// `{foo(x) => y for predicate(x)}` was listed here as a parse error; it now
// parses — binding slots are clause-head slots (ADR-0015)
```

> **Amendment (2026-09-25, [ADR-0015](0015-comprehension-binding-slots.md)):**
> comprehension binding slots are clause-head parameter slots, so the
> decision-3 bare-identifier restriction on pair sides is lifted and the
> corresponding parse error above is retired.

## Consequences

**Easier:**

- ADR-0004's examples (`{foo() => 1, bar() => 2}`, `{_, _}`, mixed EAV bags) are now written exactly as specified, and the front end enforces them — ADR-0004's enforcement caveat is closed.
- Map comprehensions can express key-value collection in expression position, symmetric with `list.collect`'s `[x for ...]` form.

**Harder / follow-ups:**

- No new operator entity and no operator-set commitment: question #2's "breadth of the operator set" is untouched by this decision.
- **Pairs are not first-class values.** They exist only as map entries; `[a => b]` and `f(a => b)` do not parse. A future first-class pair type would be a new decision (and would likely revisit this one).
- **Duplicate-key policy** (`{a => 1, a => 2}`) and **insertion-failure behavior** for bindable keys remain semantic-layer questions — deferred until an evaluator exists. This change deliberately pins neither; no front-end test may encode a policy for them.
- Question #20's "single identifier binding" is narrowed: map comprehensions now also accept the `k => v` pair binding (this ADR). Fresh-variable rules and any broader structured bindings stay open under #20. *(Amended by [ADR-0015](0015-comprehension-binding-slots.md): this historical trail ends here — question #20 is now fully resolved, with the binding grammar settled as clause-head slots and pattern-form questions owned by the pattern-matching grammar open question.)*
