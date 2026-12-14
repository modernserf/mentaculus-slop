# #85dab90987ce — AVET backfill and purge seam in `Checkout::apply`

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0039
- **Depends on**: —
- **Blocks**: the ADR-0039 index model in code

## Task

ADR-0039 made AVET retro-index on declaration: the transition into AVET-declared backfills the attr's datoms from the AEVT range on `(a)`, and the transition out purges them, so AVET membership is a pointwise function of the basis. Implement the backfill/purge seam in `Checkout::apply` (`src/db.rs`). The `db.constraint.unique` lookup-backstop union is already removed; the one-time O(datoms-on-attr) declaration cost is accepted.
