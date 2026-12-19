# #c401e12398b0 — The try/or guard-chain syntax

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: [ADR-0245](../adr/0245-try-or-chain.md); notation triage for deeply nested try/then/else sections
- **Depends on**: —
- **Blocks**: —

## Task

Implement [ADR-0245](../adr/0245-try-or-chain.md): add `or` as the seventh hard keyword and the flat `try B1 then B2 (or B3 then B4)* [else B5] end` guard chain. The parser desugars a chain into right-nested `TryThenElse` nodes (no runtime/lowering/stored-shape change); the lexer reserves `or`; the formatter canonicalizes single-`TryThenElse` else branches into `or` arms and the corpus re-churns once; `docs/language.md`, the syntax cheat sheet, and the TextMate keyword list sync. Closes at the workstream's merge; the reservation covers amendments only.
