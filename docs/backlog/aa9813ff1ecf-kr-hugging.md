# #aa9813ff1ecf — K&R hugging for all-composite call arguments

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: [ADR-0241](../adr/0241-kr-hugging.md), amending [ADR-0235](../adr/0235-source-formatter.md) decision 7 and [ADR-0236](../adr/0236-source-formatter-implementation-clarifications.md) decision 4
- **Depends on**: the landed formatter (trivia, the walk, the gates)
- **Blocks**: —

## Task

Implement ADR-0241 in the formatter: the hug extends to breaking calls whose arguments are all delimited composites (openers attach to the preceding delimiter, closers share the line with what follows, children indent one level, each child still flat-first by its own rules); the comma regime restated as line-sharing (flat all-commas, broken comma-free, hugged boundaries comma'd, hard-separator safety unchanged); fallbacks stand (an atom, a clause/try literal, or an attached comment sends the call to the one-per-line form). Re-churn the corpus once under the amended walk; the value-equality and idempotence gates re-prove it; screenshot goldens byte-identical.
