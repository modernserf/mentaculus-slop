# #451b93c51f44 — Namespace migration: glossary backfill, `db.namespace` attrs, enforcement

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0047
- **Depends on**: #fa727d658503 (the organization axis)
- **Blocks**: family structure queryable via VAET; coherent entity mentions

## Task

ADR-0047 made namespaces a naming convention with one existence constraint (a dotted `db.ident` requires every proper prefix recorded, decided as `db.constraint.namespace()` and loader/validator-enforced until the constraint machinery lands). Implement the migration: backfill the glossary's missing namespace nodes, add the `db.namespace(parent)` ref attrs, and enforce the prefix constraint plus the string-coherence lint in the loader/validator. This makes the family structure queryable through VAET and gives #fa727d658503 its organization axis.
