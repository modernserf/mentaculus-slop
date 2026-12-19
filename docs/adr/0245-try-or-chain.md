# ADR-0245: The `try`/`or` guard chain — `or` as the seventh hard keyword

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

The `try`/`then`/`else` soft cut (ADR-0030(6)) is the language's only conditional, and guard dispatch is written as an `else` arm containing another `try`:

```
try
    event = ui.event.click(_, "controls")
then
    ...
else
    try
        event = ui.event.click(_, "add")
    then
        ...
    else
        try
            event = ui.event.click(_, "new")
        then
            ...
        end
    end
end
```

Each arm of a dispatch chain costs a `try`, an `else`-owned indentation level, and a closing `end`. A survey of `mnt/stdlib/*.mnt` and `mnt/demo.mnt` finds 127 `else` → `try` links, with chains five to six levels deep (`mnt/demo.mnt`'s slideshow handler, `mnt/stdlib/repl.mnt`'s key handler, `mnt/stdlib/ui.mnt`'s field key handler, `mnt/stdlib/db.mnt`'s command/preset dispatch). The guard structure disappears inside staircase whitespace and the closing `end` run.

Flattening is semantically exact: a chain is a sequential fallback over soft-cut guards, identical to the nested spelling. Three syntaxes were weighed:

- **Hug `else try` in the formatter** — removes neither the extra `try`/`end` nor the indentation level; cosmetic only.
- **Reuse `else` as the arm marker** (`try A then B else C then D else E end`) — adds no keyword, but the arm boundary is invisible at `else` until a later `then`; every `else` line looks like the terminal fallback until scanned ahead.
- **`or` as the arm keyword** — announces the boundary at the start of the line and pairs naturally with `and` in `try ... and ... end`: `and` joins blocks inside one try, `or` chains fallback arms. Chosen.

Forces bearing on the decision:

- **The keyword set is closed at six** (`end`, `for`, `try`, `then`, `else`, `and`) by ADR-0030(5): adding a keyword is a notation decision, recorded here, not an incidental lexer edit.
- **No engine change is needed.** Desugaring a chain to right-nested `TryThenElse` nodes preserves the soft-cut semantics exactly, including the concurrent else-once decision of ADR-0045; the stored-clause serialization shapes (`try_then_else(...)` boxes) stay nested and unchanged.
- **`or` is currently a legal bare identifier.** Making it a hard keyword requires stropping (`` `or` ``) for names named `or`; dotted names such as `int.or` are ordinary identifier tokens and are unaffected. The corpus has no bare `or` ident.
- **The formatter owns the canonical spelling.** Existing nested chains must re-churn once, like the formatter and hug workstreams, under the value-equality and idempotence gates.

## Decision

**A `try`/`then` chain gains `or` arms, and `or` becomes the seventh hard keyword: `try B1 then B2 (or B3 then B4)* [else B5] end` is the flat guard chain.**

1. **Syntax.** The chain starts with `try B1 then B2` and continues with zero or more `or Bn then Bn+1` arms, followed by an optional terminal `else Bk` and one `end`. Each block is a separator-delimited predicate sequence sharing the enclosing scope, exactly as today. `or` is legal only after a then-block in a try/then chain; it is not valid after a `try ... and ... end` block, never forms a chain with `and`, and is not a general disjunction connective. `else` remains exclusively the terminal fallback; an else-less chain yields zero solutions when every arm's try block fails. The mid-keywords (`and`, `then`, `or`, `else`) and `end` are hard separators: operator lookahead never crosses them.

2. **Semantics.** `try A then B or C then D else E end` is exactly `try A then B else try C then D else E end end` (right-associated into the else branch). The parser desugars a chain into nested `Ast::TryThenElse` nodes; no new AST variant, lowering rule, runtime behavior, or stored serialization shape is introduced. The nested `else try` spelling remains legal input; the flat chain is its canonical source form.

3. **`or` is the seventh hard keyword.** `src/lexer.rs`'s `KEYWORDS` grows to seven (`end`, `for`, `try`, `then`, `else`, `and`, `or`) and `TokType` gains `Or`. This amends ADR-0030(5)'s closed-six sentence by reference. Bare `or` is reserved everywhere; `int.or` (a dotted identifier) is unaffected; names named `or` are written with stropping (`` `or` ``). Lexer tests, the `docs/language.md` keyword statements, `.agents/skills/mentaculus-code/references/syntax-cheatsheet.md`, and the VSCode TextMate grammar's keyword list all update in the same pass (the grammar list is drift-tested against `KEYWORDS`).

4. **Formatter and corpus.** The formatter renders a chain with `then`/`or`/`else`/`end` at the construct's indent and bodies one level deeper, one `end` closing the chain (ADR-0235's keyword-anchored block rule). An `else` block that is exactly one `TryThenElse` is flattened recursively into an `or` arm in the canonical form; comment runs preserve by the existing attachment rules, and the value-equality and idempotence gates must re-prove the walk with comments around arm boundaries. The corpus (including fixtures) re-churns once to the flat form and `format --check` enforces it thereafter. `try ... and ... end` is untouched.

5. **Documentation and ledger.** `docs/language.md`'s Try blocks section gains the chain form, the keyword statements read seven, and the parser/formatter fixtures gain chain cases (broken and flat, else-less, comments, nested non-single try staying nested, `try/and`). The backlog item minted alongside this ADR closes at the workstream's merge. The vocabulary ledger: one new hard keyword, no new language vocabulary values, no lowering or runtime change.

## Consequences

**Easier:** a guard dispatch chain is flat — arms aligned at the same indent, one `end` at the bottom, no nested `try`/`end` wallpaper; the boundary is visible at line start via `or`, and `try ... and ... end` / `try ... then ... or ... then ... else ... end` read as the two try constructs' keyword pairs.

**Costs accepted:** the hard-keyword set grows from six to seven and bare `or` identifiers require stropping; ADR-0030(5)'s closed-six sentence is amended by reference; one-time corpus churn across the 127 nested `else try` sites plus fixture updates; the nested `else try` spelling stays legal but non-canonical, so a hand-written nested chain is reformatted flat on the next format pass.
