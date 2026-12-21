# #ef65b52d7bf8 — Deeper glossary validation

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/database.md`; `src/validator.rs`
- **Depends on**: a live database at validation time
- **Blocks**: —

## Task

The validator lint already runs over `mnt/stdlib/*.mnt` in `cargo test`: parse validity, `db.doc` presence, known item heads, ident resolution, `db.type` membership closure, and `db.shape` presence. What remains is deeper validation — structural shape conformance and checking entries against a live database's schemas.

One narrowed subset was assigned here from the lint discussion ([ADR-0238](../adr/0238-diagnostics-and-lint.md)): **over-arity checking against known vocabulary** — a call with more arguments than the target's maximum `db.shape` arity can only dispatch-miss, so it is sound without flow analysis. The under-arity direction is unsound (partial application is idiomatic — an under-arity call may be a legitimate predicate value) and is not checked. This needs arity extraction from `db.shape` attrs and the builtin registry, which is this item's machinery.

Cross-reference correction (2026-12-21): this item does not block the namespace migration [#451b93c51f44](451b93c51f44-namespace-migration.md). Over-arity checking and the namespace existence/coherence lints are independent; the old `Blocks` claim was stale. The migration is triaged into the `namespace-migration` workstream.
