# ADR-0012: Fixed operator set

- **Status**: Accepted
- **Date**: 2026-09-25

## Context

The language's arithmetic and comparison operators were implicit: the parser enforced a precedence ladder (`parse_cmp` → `parse_add` → `parse_mul` → `parse_unary`), but no document enumerated _which_ operators exist, what each infix form means, or whether authors can define their own. Open question #2's "breadth of the operator set" sub-question tracked the gap, and language.md's Concrete Syntax Status note listed it as still open.

Forces:

- **Operators are boxes.** The decided model is that operators are ordinary boxes in prefix position (`a = b` ≡ `=(a, b)`). An infix operator's meaning is therefore whatever the box named by its symbol does — which the evaluator, not the front end, resolves.
- **No overload pressure.** ADR-0005 set the precedent that distinct semantics get dedicated syntax or functions rather than operator overloading (map pairs got `=>` instead of overloading `=`). String concatenation wants the same treatment.
- **User-definable infix is a trap.** Prolog's `op/3` style declarations make programs unreadable without a symbol table; the front end should stay a pure concrete-syntax layer.

## Decision

The language has a **fixed, enumerated infix operator set**. There is no mechanism for authors to define infix operators.

Comparison operators — **mutually non-associative**, lowest precedence:

- `=` (unification), `!=`, `<`, `>`, `<=`, `>=`

Additive operators — **left-associative**:

- `+`, `-`

Multiplicative operators — **left-associative**:

- `*`, `/`

Unary operator: `-` (folded into numeric literals; otherwise `PrefixOp`).

Comparison operators are two-argument predicates: `x < y` ≡ `<(x, y)` — the box succeeds or fails, it binds nothing. The additive and multiplicative boxes compute: following ADR-0006 argument order their output argument comes first (`+(sum, a, b)`), so infix arithmetic in expression position is sugar for a splat-hoisted predicate call — `a + b` ≡ `@+(a, b)`, lifting `+(out, a, b)` and substituting the fresh output (`a = b + c * d` ≡ `=(a, @+(b, @*(c, d)))`). Splat-before is decided in ADR-0013 (pure desugaring); the sugar is exact. Precedence and associativity are exactly what `src/parser.rs` enforces (comparisons bind below additive, additive below multiplicative).

**Not operators**: `=>` is map-pair syntax (ADR-0005), not an operator; `@` is the splat prefix operator (ADR-0013), outside this set.

**Deliberately absent:**

- Logical `&&` / `||` — conjunction and disjunction are predicates (the try blocks — conjunction and the soft cut, ADR-0030(6) block syntax), not infix operators.
- String concatenation — **`+` is int/float only**. Concatenation is a stdlib predicate, `string.concat(out, a, b)` (output first, ADR-0006), keeping operator boxes monomorphic in intent (per ADR-0005's no-overloading precedent).
- Bitwise and shift operators — no current need.

**Prefix position stays permissive.** The front end accepts any operator in prefix position (`a + *b` parses as `a + PrefixOp("*", b)`); an operator followed (across separators) by `(` parses as a box literal instead — the box-head carve-out documented in language.md's splat note. The evaluator rejects nonexistent operator boxes. Semantic validity of operator heads is not the concrete-syntax layer's job.

> **Amendment (2026-12-12, [ADR-0154](0154-the-grouping-paren.md)):** the carve-out's after-a-complete-expression half is decided by line and paren shape — a newline before the operator is the item signal (box-head, unconditionally); on the same line an argument list is the item and a single closing expression is a grouped operand continuing infix. Item-start and operand-start heads — the data spellings `+(1, 2)` and `-(x)` included — are unchanged, and grouped parens `( expr )` are grammar.

## Consequences

- **No user-definable infix, ever, without revisiting this ADR.** The infix set above is closed; new operators require an ADR and a parser change.
- **The evaluator owns operator-box resolution.** A parsed `+(a, b)` may still fail at evaluation time (wrong argument types, or a symbol with no box definition); the front end guarantees only that it parses.
- **`string.concat` enters the stdlib** as a predicate with output-first argument order (ADR-0006) (`docs/stdlib.md`, "Structured text" family alongside the text API).
- Question #2 narrows: the operator-breadth sub-question is resolved by this ADR; the notation question itself stays open for the unimplemented remainder.

> **Extended by [ADR-0024](0024-operator-entities.md):** each fixed operator is a database
> entity — the symbol is its `db.ident`, and glossary entries carry the docs
> and executable tests; comparisons are numeric-order predicates (ints and floats,
> deliberately not the standard value ordering); and the box-head carve-out
> applies uniformly, so a complete expression ends before an operator-headed
> item. The evaluator still owns call resolution; the entries never become
> the execution path.
