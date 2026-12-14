# #db8d120f0a4d — Engine-visible stored queries

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0060, ADR-0021
- **Depends on**: live-query need
- **Blocks**: filter pushdown, incremental maintenance, #c820602c9404

## Question

An optional pattern-expansion method beside `db.query.rows` — a member's clause computing a planned pattern list the engine can see — as the door to filter pushdown, incremental (live-query) maintenance, and the self-hosted planner consuming stored queries. v1 is clause-body rows re-evaluated per render (ADR-0060); the method is addable without changing the query value's shape. Rides live-query need, ADR-0021's consequence.
