# #c67190eecdcd — Navigation history view and general undo

- **Kind**: decided, unbuilt (remainders only; the history view and general undo landed)
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0068, ADR-0150, ADR-0205, ADR-0206, ADR-0207
- **Depends on**: `#ea277d449b20` (undo under branching residue), #1919725c98bb (derive the history from the command log — the maintained `ui.screen.history` datom question)
- **Blocks**: nothing; the history view and per-row undo gesture are built

## Remaining scope

The history view (a stored query over the stamped-command walk) and general per-row undo landed in ADR-0207/ADR-0205 with the contractual log-order, tx-datom, as-of, and timestamp read surfaces of ADR-0206. The original `#c67190eecdcd` task is built. What remains is navigation-specific:

- **Pre-move pan fidelity** — ADR-0068 decision 6's deferral: back/forward currently reset the origin; the pre-move origin lives in the transaction's retract datoms, now readable through the as-of/tx-scoped surfaces (ADR-0206). Decide whether the navigation commands read it and restore it.
- **Promotion of the demo-level derivation clauses** (`demo.nav.*`) to stdlib vocabulary once a second consumer needs them as stdlib; the history view reads `db.tx.log` directly and does not promote them, and ADR-0150's menu shares the model but does not promote it either.

Undo's branching residue stays in `#ea277d449b20`; in-view conflict resolution is `#bd45163454d5`.
