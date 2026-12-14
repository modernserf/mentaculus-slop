# #57f61046668f — Go-to-definition tier 2: session-backed resolution, references, rename

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/goto-definition.md`; ADR-0099, ADR-0048
- **Depends on**: —
- **Blocks**: a fuller language server

## Task

Tier 1 — file-resident entry heads, `textDocument/definition`, hover, and diagnostics — is landed. The named follow-ups: tier 2 session-backed resolution against DB-resident clauses, `textDocument/references`, rename (with ADR-0048's rename-orphaning semantics), and virtual entity documents that present a DB-resident clause's source.
