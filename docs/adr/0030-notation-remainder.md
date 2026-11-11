# ADR-0030: Notation remainder — closed surfaces, printer contracts, and control-construct blocks

- **Status**: Accepted
- **Date**: 2026-11-11

## Context

Question #2 (concrete syntax/notation) stayed open for "the unimplemented remainder" after the front end landed and the operator set was fixed (ADR-0012, ADR-0024). With the interpreter through phase ⑥ and code-in-DB (T3) approaching, the remaining notation edges needed decisions before they became data migrations: string escapes, numeric legibility, source conventions, the keyword surface, the control-construct syntax, stropping, the program-file format, and the printer's round-trip contracts.

Several of these were already true in code but never recorded as decisions; one (the control constructs) had a genuine design fork: `try_and`/`try_then_else` were parsed as ordinary calls and claimed by head-name match at lowering — an invisible reservation, shadowable by user clauses and unextended by stropping.

## Decision

**(1) String escapes are closed at five: `\"`, `\\`, `\n`, `\t`, `\u{...}`.** The escape takes 1–6 hex digits in braces denoting a Unicode scalar value; surrogates (D800–DFFF) and values above 0x10FFFF are parse errors. Raw UTF-8 bytes — including CR and raw newlines — are legal string content without escapes: reading is byte-exact, no normalization (the string-model stance). `\r` is deliberately not a mnemonic escape: it is content, not syntax.

**(2) The printer renders control characters as `\u{...}`.** The canonical printed form uses the four mnemonic escapes for `"`, `\`, LF, TAB; renders the remaining C0 controls (0x00–0x1F) and DEL (0x7F) as `\u{hex}` (lowercase, unpadded — `\u{d}`, `\u{1f}`); and prints everything else as raw UTF-8. Raw CR in a string is legal input content and prints visibly as `\u{d}` — visibility without abandoning byte-exact reading.

**(3) Numeric `_` separators.** Ints and floats accept `_` between two digits (`1_000`, `1_000.000_1`) — the bytes literal's rule (ADR-0027) applied to numerics; a `_` with a non-digit on either side (leading, trailing, adjacent to the decimal point, doubled) is a lex error. The printer's canonical form has no separators. Literal error spans point at the offending character (the dot or the misplaced `_`), not the whole literal.

**(4) Source conventions, pinned.** Source is UTF-8; spans are byte offsets (mirroring the `span` value of #43); LF is the line convention — CR is ordinary inter-token whitespace (CRLF-edited sources parse), but raw CR inside a string literal is content; `//` comments end at LF (line comments only — no block comments); unknown escapes are parse errors. All previously implicit, now documented as decisions.

**(5) The hard-keyword set is closed at six: `end`, `for`, `try`, `then`, `else`, `and`.** No new hard keyword without a notation ADR. Previously the set was two (`end`, `for`) plus an invisible lowering reservation on the call heads `try_and`/`try_then_else`/`catch` — parsed as ordinary calls, claimed by head-name match, silently shadowing user clauses of the same name.

**(6) Control-construct blocks: the try syntax is THE syntax; the call forms retire.**

```
try B1 and B2 end              // conjunction — sequential in the prototype
                               // (ADR-0022(b)); ADR-0011's concurrent
                               // reading lands over the same node
try B1 then B2 end             // the soft cut, else-less: try failure
                               // yields zero solutions
try B1 then B2 else B3 end     // the full soft cut
```

- Blocks are separator-delimited predicate sequences sharing the enclosing scope (the retired call forms' documented block discipline — block variables co-refer with surrounding predicates).
- The constructs are predicate-position only: expression position (arguments, map keys, comprehension bindings) is a lowering error (`ControlConstructPosition`), not silent data — the retired call forms' inert-box expression reading is gone with the forms themselves.
- The mid-keywords and `end` are hard separators: operator lookahead never crosses them (they are keyword tokens, not operators).
- A bare `try B1 end` (no mid-keyword) is a parse error — a lone block is not a construct.
- `catch(handler, [body...])` keeps its call form (untouched): its shape — clause + body — reads naturally as a call.
- **The retired heads survive as serialization shapes, engine-reserved.** The stored-clause value form of the constructs is unchanged: `try_then_else(tryBlock, thenBlock, elseBlock)` and `try_and(aBlock, bBlock)` boxes (what the machine's reconstruction path consumes). Those two heads therefore stay in the reserved set (definitions rejected) so a stored construct box can never collide with a user clause; a source-level call spelled `try_and(...)` is an ordinary call that dispatch-misses. `try_and` the *name* is otherwise free — a user clause under a different arity is definable, and stropping reaches the keyword names.

**(7) Stropping: backtick-quoted identifiers, wide grammar.** `` ` `` + a non-empty run of any characters except backtick and newline + `` ` ``. The stropped text IS the name — no escape syntax inside (the documented limitation: names containing a backtick or newline are unwriteable and unrenderable). Legal anywhere an ident is legal: variable, box head, clause head, `db.ident`. This is also the printer's canonical form for any name that is not bare-eligible (full ident charset, not a keyword, not a reserved numeric literal `inf`/`nan`): the reverse-ident table's output must re-parse, so a committed `db.ident` named `end`, `foo-bar`, or `+` renders as `` `end` ``, `` `foo-bar` ``, `` `+` ``. Stropping and the keyword blocks compose: `` `try` `` is an ordinary variable even with `try` a hard keyword.

**(8) Stored source is DB notation.** A program file is a sequence of glossary-style entries — predicates and clause literals appear inside entry values (glossary.mnt is the exemplar, its `test()` clauses the precedent). The REPL is the interactive surface, not the file format; there is deliberately no separate "program text" syntax.

**(9) Printer notation contracts ratified.** The round-trip guarantee (`parse_top(render(v))` for all renderable values) has exactly three standing exemptions: the `<box:id>` placeholder (an entity whose head uuid has no name in the rendering context's reverse-ident table — should not occur in normal flow, must not crash the printer); id-carrying variable references (`db.query` output keys, rendered by written name — re-parsing mints a fresh variable, display-only); and names with no renderable form (containing a backtick or newline — the printer falls back to the placeholder family rather than emitting silently unround-trippable source).

## Consequences

- **Question #2 resolves.** The notation surfaces are closed and documented; the enforced subset in language.md's Concrete Syntax section is the contract, drift-tested. What remains open is vocabulary, not notation (the pattern-matching grammar is #5's question).
- **The keyword blocks replace the call forms everywhere.** The glossary's executable clauses (test.ok/test.fail/test.eq, boolean/option/result, the construct entries) now use the block syntax; the construct entries' `db.doc`s describe the block syntax and note their heads are serialization shapes, not callables.
- **The lowering claim set shrinks to `catch`.** `try_and`/`try_then_else` source calls become ordinary (unresolvable) calls; the AST carries dedicated variants (`TryAnd`, `TryThenElse`) that only the parser's block grammar produces, and the glossary loader compiles them to the serialization boxes directly.
- **`ControlBlockShape` dies with the call forms.** The block grammar's errors are parse errors (bare try, missing `end`); the one lowering error is the position check.
- **Stropping is load-bearing for the printer, not just sugar.** Without it, a committed ident named outside the bare charset breaks the round-trip guarantee; the wide grammar covers every `db.ident` string except backtick/newline-containing ones, which have the documented placeholder fallback.
- **Renaming head-claim risk retires with the forms.** The invisible reservation was exactly the kind of latent fork that gets expensive after code-in-DB; it is now syntax, visible in the grammar and closed by ADR.
