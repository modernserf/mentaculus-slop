# #ff85b09bc78a — Bytecode compiler and DB-resident cache

- **Kind**: decided, dormant
- **Status**: reopen on a measured dispatch-reconstruction problem
- **Origin**: ADR-0007, ADR-0022, ADR-0040, ADR-0048
- **Depends on**: measured need
- **Blocks**: performance only

## Task

Add a bytecode compiler with a DB-resident cache, on measured need (ADR-0040's stance: no compiler until a measured dispatch-reconstruction problem). The seam is pinned and waiting: the cache hangs off `stored_clause_body`, keyed by the clause value's canonical serialization (ADR-0048's source-of-record). The design default stands — serialized lowered IR, not a new VM (ADR-0022(i)). Acceptance is cold start: retract every bytecode entity, and the loaded program still runs.
