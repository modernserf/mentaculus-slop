# #ea277d449b20 — Undo under branching

- **Kind**: undecided (partly decided)
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0009, ADR-0043
- **Depends on**: #2c60792efa1b (branch/commit surface), #c67190eecdcd (as-of read)
- **Blocks**: general undo

## Question

Explicit retraction is decided (ADR-0009): transactions are self-inverting. Buried-transaction revert's mechanism is decided (ADR-0043: revert is a union view plus explicit resolution). Residual questions: is undo itself a transaction/command or a ref operation (jj-style oplog; auditability, undo-of-undo)? How strict is the missing-retraction rejection — always reject, or offer an assisted mode? What sugar is wanted for the read-then-retract+assert pattern? The tx-scoped/as-of read surface is #c67190eecdcd's.
