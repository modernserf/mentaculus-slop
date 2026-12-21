# #cc11059e7ad9 — State and history retention: the liveness policy

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0008
- **Depends on**: #2c60792efa1b (a ref surface to make branches/tags live)
- **Blocks**: storage compaction; long-lived data

## Question

Retention's shape is decided (ADR-0008): per-branch reachability — a datom is retained if its transaction is reachable from any live ref (branch, tag, open checkout basis); GC collects the rest. What is undecided is what makes a ref **live** (branches? tags? open checkout bases? named refs only?), and when or whether checkouts and branches are collected.

Compaction is deferred to this policy; the frame format must not preclude segment rewrite (ADR-0050).

**Fence (ADR-0313, selection):** selection-entity liveness is not this policy's subject. A portable `ui.selection()` snapshot is minted by the tear-off gesture and retracted by command discipline (`ui.morph.close_batch` retracts a presenting morph's snapshot schema and `ui.selection.morph` membership datoms); retention decides which _transactions_ survive (ADR-0008), not which entities are meaningful. Do not widen this item's liveness question to selection entities.
