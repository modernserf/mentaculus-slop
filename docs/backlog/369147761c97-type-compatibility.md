# #369147761c97 — Type-compatibility relation for static analysis

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0003
- **Depends on**: —
- **Blocks**: a best-effort static pass over predicate bodies

## Question

Is the compatibility relation subtype-directional (`<:`) or intersection/unification-based? ADR-0003 decided types are data; this fixes how the best-effort pass compares them. Value conformity (`type.check`) does not depend on it.
