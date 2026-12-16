# #9f6fa1549e6c — Glossary relocation to stdlib/ with family-per-file split

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0047; triage 2026-12-15 (inherited from the dropped stdlib-derived-vocab item)
- **Depends on**: #451b93c51f44 (family organization axis); derived-vocab workstream (the migration that makes the glossary code)
- **Blocks**: —

## Task

ADR-0047 sanctioned moving the glossary out of `docs/glossary.mnt` once the stdlib migration made it code: a top-level `stdlib/`, split family-per-file, so paths sweep once. The dropped derived-vocab backlog item carried this scope; this item keeps it alive.

Move the glossary to `stdlib/` and split it by family, then sweep every path consumer. The layout and loader contract are not yet decided: ADR-0047(5) allows the loader to accept N files and keeps one-transaction diff semantics when files load together (parents-before-children only when loaded file-by-file), and `docs/glossary.mnt` is currently baked in as a single path across the loader (`src/glossary.rs`), doc/drift tests (`src/doc_tests.rs`), the language server (`src/bin/mentaculus-ls.rs`), the serving/dist layout (`src/index.rs`, `src/web.rs`, `bin/build-dist`), the web boot, and docs/gates. Decide the file layout and load manifest/order, record an ADR if that loader contract changes, and update every consumer and test in the same pass. Verify the loader idempotence/drift tests and goldens stay green.
