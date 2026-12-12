# ADR-0024: Operator entities

- **Status**: Accepted
- **Date**: 2026-11-09

## Context

ADR-0012 fixed the operator set and made operators ordinary boxes in prefix position (`a = b` ≡ `=(a, b)`), with the evaluator owning call resolution. But operators had no database presence: no `db.ident` datoms, no docs, no tests. The glossary validator explicitly exempted operator heads from ident resolution ("builtin boxes, never entries" — the `OPERATORS` bypass), so doc and glossary examples using operator forms never drift-checked against real entries. Meanwhile the identity machinery already implied the answer: entity ids are `uuid_v5(MENTACULUS_NS, name-bytes)` (`src/idents.rs`), and the lowerer registers operator heads under the symbol string itself — `idents::id("+")` _is_ the operator's id, it was just never reflected in the database. The `@(` splat entry is existing precedent for a symbol-headed entity.

Two further facts shaped the decision. The glossary's `test()` attrs are the _executable_ unit tests of the entities they document (the glossary test runner enumerates them), so operator entries can pin behavior in infix form. And the prototype's comparisons were pinned int-only (ADR-0022(c)) with their relation to the standard value ordering (the type-tag-first total order that sorts map keys and indexes) left unstated.

Forces:

- **The symbol is the natural ident.** The infix sugar's desugaring target is the symbol-headed box (ADR-0012); renaming operators to identifier-like names (`op.plus`) would insert a mapping table between the syntax and the entity, breaking the transparency ADR-0012 keeps, for no stability gain — a symbol string is as stable an identity anchor as a name.
- **Entries should not become the execution path.** Static dispatch resolves operator calls first; a defining clause in the entry would be shadowed for the fixed set (and an arithmetic self-definition is circular). The `range.to` precedent applies: the builtin is the implementation, the entry documents and pins it.
- **Comparison semantics were ambiguous.** The standard ordering exists for keys and sorting; using it for infix predicates would make `1 < "a"` succeed by type-tag accident. Numeric comparison — the intuitive reading of `<` — is the decided semantics, with the standard-order and string-collation readings left to dedicated predicates.

## Decision

1. **Operator symbols are db.ident strings.** The fixed set (`=` `!=` `<` `>` `<=` `>=` `+` `-` `*` `/`) joins `@` as database entities. Symbols are valid `db.ident` _values_ but are not writable as bare source identifiers: an operator token outside box-head position is an operator (ADR-0012's permissive prefix rule), so using an operator and referring to one never collide. Identity is `uuid_v5(MENTACULUS_NS, symbol)` — the same derivation as any name, so loader-minted ids agree with `idents::id` by construction.

   > **Amendment (2026-12-12, [ADR-0154](0154-the-grouping-paren.md)):** the box-head carve-out this decision rides is now decided by line and paren shape after a complete expression — a newline before the operator is the item signal (so the single-argument entries here, `>=(db.doc("ge"))` and friends, sequence as separate items); on the same line an argument list is the item and a single closing expression is a grouped operand continuing infix. Item-start and operand-start heads are unchanged.

2. **Each operator has a glossary entity**: `db.doc` + `db.schema(predicate())` + `test()` attrs whose assertions are written in infix form (the glossary test runner executes them). No defining clauses — see forces.
3. **`+()` is the operator-as-value.** The bare-id box rule gives the value reference form: `apply([sum, 2, 3], +())` ≡ `+(sum, 2, 3)`. Database lookup by the symbol string is the other route. No new syntax.
4. **One `-` entity, overloaded by arity** (the `ok`/`fail` precedent): binary subtraction and unary prefix share it. Unary minus folds numeric literals at parse; a prefix `-(x)` over a non-literal is ordinary box data, and calling it dispatch-misses (no unary builtin — pinned by ADR-0022).

   > **Amendment (2026-11-10, ADR-0026(9)):** the dispatch-miss stance is
   > retired. Negation is the output-first predicate `-(out, x)` (int stays int
   > with a checked `-i64.MIN` overflow throw; float negation is exact);
   > prefix `-x` over a non-literal splat-hoists it in expression position
   > (the ADR-0013 discipline extended to prefix), and the bare
   > one-argument call `-(x)` still has no arm — negation needs an output
   > slot — so it dispatch-misses (`-/1 does not exist`); `apply([out],
-(x))` is the explicit form.

5. **Comparison operators are numeric-order predicates**: ints and floats compared numerically, mixed int/float allowed; a non-numeric operand throws `db.error.type_mismatch`; a NaN operand fails the predicate (IEEE reading). This is deliberately **not** the standard value ordering (type-tag-first, NaN fixed placement) that orders map keys, indexes, and collections. The standard-order predicate family (`ord.cmp(compare, a, b)`, `ord.min(min, a, b)`, …) and string-comparison predicates following collation rules are future stdlib work — tracked as question 56.
6. **`/` is seeded, not implemented.** The entry documents the deferral (the call dispatch-misses with `db.error.does_not_exist`, ADR-0022 phase 1); division semantics — int division mode, float division, zero divisor — stay undecided. The entry exists so every fixed-set symbol is a resolvable ident. No `test()` attr: nothing runnable to pin.

   > **Amendment (2026-11-10, ADR-0026(3)):** implemented. `/` always
   > yields float (IEEE division after promotion; zero divisor yields
   > ±inf, `0 / 0` yields canonical NaN — no error case); the entry now
   > carries `db.schema(predicate.builtin())` and executable tests. Exact
   > integer division remains future stdlib vocabulary.

7. **The validator exemption is dropped.** `OPERATORS` no longer bypasses ident resolution, and operator occurrences collect as head references — infix `BinaryOp` and prefix `PrefixOp` ops included — so glossary and doc examples using operator sugar _require_ the entries: the drift checks are load-bearing.
8. **Dispatch is unchanged** (ADR-0012's principle preserved): static builtins resolve operator calls; the entries never become the execution path.

## Consequences

- Operators are documented, schema-typed, and unit-tested where the rest of the vocabulary is; the fixed set's implemented behavior is pinned by executable examples in infix form (`test.eq(3, 1 + 2)`).
- Every operator occurrence in the glossary now resolves against a real entity; removing an operator entry (or the whole set) fails the build.
- Metaprogramming gets a handle on operators without new syntax: `+()` as a value, `db` lookup by symbol string.
- Float comparisons are decided numerically but unexercisable until float literals lower (ADR-0022); float arithmetic likewise throws until then. Integer overflow (plain-string throw pending an ADR-0016 case) and the NaN-fail rule are intentionally unpinned by `test.*` — a throw is not a failure — and remain documented-only until the error model grows.
- Question 56 tracks the ordering vocabulary: the `ord.*` standard-order family and string collation predicates. Infix stays numeric.
- ADR-0012's "no user-definable infix" is untouched: the entry set is as closed as the symbol set — new operators still require an ADR and a parser change.
