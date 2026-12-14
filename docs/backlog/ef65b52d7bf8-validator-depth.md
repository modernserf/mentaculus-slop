# #ef65b52d7bf8 — Deeper glossary validation

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/database.md`; `src/validator.rs`
- **Depends on**: a live database at validation time
- **Blocks**: #451b93c51f44

## Task

The validator lint already runs over `docs/glossary.mnt` in `cargo test`: parse validity, `db.doc` presence, known item heads, ident resolution, `db.type` membership closure, and `db.shape` presence. What remains is deeper validation — structural shape conformance and checking entries against a live database's schemas.
