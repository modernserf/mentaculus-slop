# #2c60792efa1b — Branch and commit language surface

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0008, ADR-0049
- **Depends on**: —
- **Blocks**: #cc11059e7ad9, #ea277d449b20, user-visible branching

## Task

Add the branch/commit language surface: predicates over refs and bases. The command surface (ADR-0049) is landed, so mutations are commands. This is the surface that makes refs exist for #cc11059e7ad9's liveness policy and owns the _travel_ verb — as-of checkout and branch reset, ADR-0008's "undo can become reset branch to parent" — that #ea277d449b20 delegates here; the surgical compensating-transaction undo is a separate verb built by the `undo` workstream. Decide whether a ref move is itself a stamped transaction and its command shape.
