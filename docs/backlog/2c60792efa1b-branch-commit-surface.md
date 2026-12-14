# #2c60792efa1b — Branch and commit language surface

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0008, ADR-0049
- **Depends on**: —
- **Blocks**: #cc11059e7ad9, #ea277d449b20, user-visible branching

## Task

Add the branch/commit language surface: predicates over refs and bases. The command surface (ADR-0049) is landed, so mutations are commands. This is the surface that makes refs exist for #cc11059e7ad9's liveness policy and gives #ea277d449b20's undo its ref-operation option.
