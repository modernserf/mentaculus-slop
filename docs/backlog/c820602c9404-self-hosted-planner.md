# #c820602c9404 — Self-hosted planner

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0021
- **Depends on**: — (the code-in-DB dispatch it awaited landed: ADR-0025, ADR-0048)
- **Blocks**: #db8d120f0a4d (engine-visible stored queries)

## Question

Should the planner eventually become an in-language predicate the engine calls with (patterns, exposed statistics), shipping an engine-default planner — planning as code-as-data without changing the ADR-0021 contract? Not needed for v1.
