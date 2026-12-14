# #6baaa294f0e3 — Filter-pattern `db_query` extension

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0041
- **Depends on**: —
- **Blocks**: filter patterns executable in the prototype

## Task

ADR-0041 decided that filter patterns join the planned unit's vocabulary: boxes headed by pointwise builtins (the comparison family, `type.check`) over pattern variables or ground terms, evaluated once their variables are bound, removing failing candidates. The planner must place filters after their binders — a placement rule, not a reorder exception — and filter variables do not extend `out`. Implement the extension in the prototype `db_query`.
