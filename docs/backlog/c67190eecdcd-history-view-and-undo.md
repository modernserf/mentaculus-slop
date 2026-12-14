# #c67190eecdcd — Navigation history view and general undo

- **Kind**: decided, unbuilt (plus open engine surfaces)
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0068, ADR-0150
- **Depends on**: #ea277d449b20 (undo's residual decisions)
- **Blocks**: user-visible history; general undo

## Task

ADR-0068 landed the navigation vocabulary (`ui.screen.back`/`ui.screen.forward`, the expansion factored into `ui.screen.move`), the derived pointer model, and the maintained `ui.screen.history` datom. The inspector's board cell opens a demo-level history menu (ADR-0150), but that is not the stored-query history view. What remains:

- **The history view** — a stored query over the stamped-command walk riding `db.query` (ADR-0060), with human-readable entries (the v7 tx ids embed a millisecond timestamp nothing decodes in-language yet).
- **A contractual log-order enumeration surface** — today the AEVT scan yields tx-uuid order; UUIDv7 makes that ≈ log order by convention (ADR-0007), not by contract.
- **A tx-scoped datom read / as-of checkout** — needed by pre-move pan fidelity (back/forward currently reset the origin; the pre-move pan lives only in the transaction's retract datoms) and by general undo.
- **Promotion of the demo-level derivation clauses** (`demo.nav.*`) to stdlib vocabulary once the history view is the walk's second consumer.

Undo's own residual decisions stay in #ea277d449b20.
