# Workstream: try-or

Charter (seeded from triage in the primary workspace): **the `or` guard-chain syntax** — implement [ADR-0245](../adr/0245-try-or-chain.md): add `or` as the seventh hard keyword and the flat `try B1 then B2 (or B3 then B4)* [else B5] end` chain, desugared by the parser into right-nested `TryThenElse` nodes. The formatter canonicalizes single-`TryThenElse` else branches into `or` arms and the corpus re-churns once. One slice.

## Problem

The `try`/`then`/`else` soft cut is the language's only conditional, so guard dispatch is written as `else` containing another `try`, paying a `try`, an indentation level, and an `end` per arm. The corpus has 127 `else` → `try` links across `mnt/stdlib/*.mnt` and `mnt/demo.mnt`, with chains five to six levels deep (`demo.mnt` slideshow handler, `repl.mnt` key handler, `ui.mnt` field key handler, `db.mnt` command dispatch). [ADR-0245](../adr/0245-try-or-chain.md) chose `or` over hugging `else try` (cosmetic only) and over reusing `else` as the arm marker (the arm boundary would be invisible until a later `then`).

## Decisions already made at triage (do not relitigate)

ADR-0245 is the record. The load-bearing ones:

- **Flat chain grammar.** `try B1 then B2 (or B3 then B4)* [else B5] end`; each block is a predicate sequence sharing the enclosing scope; one `end` closes the chain. `or` is legal only after a then-block in a try/then chain — never after `try ... and ... end`, never a general connective. `else` remains exclusively the terminal fallback; else-less chains yield zero solutions on total try failure.
- **Exact desugaring, no engine change.** A chain is right-nested `TryThenElse`: `try A then B or C then D else E end` ≡ `try A then B else try C then D else E end end`. The parser builds nested `Ast::TryThenElse` nodes; no new AST variant, lowering rule, runtime behavior, or stored serialization shape (`try_then_else(...)` boxes stay nested). The nested `else try` spelling remains legal input; the flat chain is canonical.
- **`or` is the seventh hard keyword.** `KEYWORDS` / `TokType::Or`; this amends ADR-0030(5)'s closed-six sentence by reference. Bare `or` is reserved everywhere (strop `` `or` `` for names named `or`); dotted names like `int.or` are unaffected; `or` is a hard separator that operator lookahead never crosses.
- **The formatter owns the canonical spelling.** Keyword-anchored chain (`try`/`then`/`or`/`else`/`end` at construct indent, bodies one deeper); an `else` block that is exactly one `TryThenElse` flattens recursively into an `or` arm. Comments preserve by ADR-0235's attachment rules; value-equality and idempotence gates re-prove the walk. One-time corpus reformat flattens the ~127 nested sites plus fixtures; `format --check` enforces flat thereafter. `try ... and ... end` is untouched.
- **Docs and grammar sync in the same pass.** `docs/language.md` (Concrete Syntax keyword statements and Try blocks), `.agents/skills/mentaculus-code/references/syntax-cheatsheet.md`, and `editors/vscode/syntaxes/mentaculus.tmLanguage.json`'s keyword list (drift-tested against `KEYWORDS`).

**Non-goals (this workstream):** changing try/and semantics or the soft-cut/concurrent else-once semantics, adding a general boolean/disjunction `or` connective or predicate, supporting `or` after `try ... and ... end`, the rejected `else ... then` alternative, new `elif`/`ortry` tokens, a runtime/desugaring IR change, or any lint rule change.

## ADR questions

None — ADR-0245 decided the design at triage. If formatter comment attachment around `or`/`else`/removed `end` boundaries surfaces a case ADR-0235's rules genuinely do not resolve, stop and amend by ADR from the reserved range before touching the walk; do not silently diverge.

## Phases

### Slice 1 — the chain, the formatter, and the corpus

1. **Lexer + parser** — add `TokType::Or` and the seventh keyword; extend `parse_try_block` to parse `(or B then B)*` arms and desugar to right-nested `Ast::TryThenElse`; keep `try ... and ... end` unchanged; hard-separator lookahead stops at `or`. Parser/lexer tests: chain with and without terminal `else`, flat+nested equivalence, nested `else try` still parses, `or` outside a chain errors, `or` after `try/and` errors, strop `` `or` `` reachable, dotted `int.or` unaffected, operator lookahead across `or`. Update the lexer keyword drift test.
2. **Formatter** — render the chain keyword-anchored at one indent; flatten a single-`TryThenElse` else branch recursively into `or` arms in canonical form; preserve comment runs per ADR-0235 attachment; fixtures cover flat/broken chains, else-less, comments around arm boundaries, an else containing extra items plus a try (stays nested), and untouched `try/and`. Value-equality + idempotence over fixtures.
3. **Corpus reformat** — run the formatter over `mnt/stdlib/*.mnt`, `mnt/demo.mnt`, `src/test_fixtures.mnt`, `src/formatter_fixtures.mnt`; the ~127 nested `else try` sites flatten. All glossary tests stay green (semantics unchanged), screenshot goldens byte-identical.
4. **Docs + sync** — update `docs/language.md` (seven-keyword statements, Try blocks chain form/desugar/nested legality), the syntax cheat sheet (keyword list, try-block idiom, strop note for `or`), and the TextMate grammar keyword list; `#c401e12398b0` closes at merge. `cargo fmt`/`build`/`test`; prettier; `format --check` and `lint --deny all` green.

Commit: `try-or: the or guard-chain syntax and corpus reformat`

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`, formatter value-equality and idempotence gates over corpus and fixtures, and screenshot goldens byte-identical (the parser desugar and reformat are semantics-preserving).

## Shared-file sync (at merge)

- `docs/DESIGN.md` — nothing beyond the triage edits (ADR-0245 indexed, item minted); `#c401e12398b0` closes at merge.
- `src/lexer.rs`, `src/parser.rs`, `src/formatter.rs`, `src/formatter_fixtures.mnt`, `src/test_fixtures.mnt`; `mnt/stdlib/*.mnt`, `mnt/demo.mnt` (the one-time reformat); `docs/language.md`, `.agents/skills/mentaculus-code/references/syntax-cheatsheet.md`, `editors/vscode/syntaxes/mentaculus.tmLanguage.json`.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- The `mnt/` corpus edits are formatter churn plus no semantic change; the usual caveat applies if another workstream is mid-flight on `mnt/` edits.

Status: merged into main on 2026-12-19.
