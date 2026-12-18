# #ac4fdc251475 — DB-resident source formatting and editor format commands

- **Kind**: undecided
- **Status**: open
- **Origin**: [ADR-0235](../adr/0235-source-formatter.md) decision 9 and Consequences (the seam left open); the formatter workstream's non-goals
- **Depends on**: DB-resident source editing (code-in-DB work) and an editor command surface
- **Blocks**: —

## Question

The formatter currently formats `.mnt` files over the file-format source. When source lives in the database, what is the format command's surface and semantics: a native/glossary command that rewrites a stored source entity's text, an editor "format this clause" gesture, or both?

Forces: DB-resident source edits are transactions with undo and commands (ADR-0004/0050), so a format command must be a pure function producing a new source datum, not a side-effecting file rewrite; a clause-level format over a stored clause value may need a different entry point than whole-file formatting because it must not reorder attrs or lose comments absent from the stored value; the file formatter's value-equality and idempotence contracts should carry over; and any new vocabulary (a command head or editor action) needs its own ADR per ADR-0235's vocabulary ledger. The lean is to wait for DB-resident source editing, then expose the same formatter walk behind one command-shaped adapter with an explicit scope argument (entity/source file).
