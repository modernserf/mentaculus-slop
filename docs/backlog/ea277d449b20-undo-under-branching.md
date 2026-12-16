# #ea277d449b20 — Undo under branching

- **Kind**: undecided (branching-specific residue only; the linear undo semantics landed)
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0008, ADR-0009, ADR-0043; triage for the `undo` workstream; ADR-0205, ADR-0206
- **Depends on**: `#2c60792efa1b` (branch/commit surface) and `#2f6c78a9f45e` (two-parent merge arm)
- **Blocks**: branch-relative undo and travel

## Question

The undo mechanism is settled and built (ADR-0205, ADR-0206): `db.tx.undo(target)` is a typed command producing a surgically compensating transaction from the target's recorded effect datoms, computed by the three-way union with the post-tx state as merge base (correcting ADR-0043's pre-tx-base sentence via its amendment), metadata excluded from the state projection, no-op undos vetoing silently, conflicted undos taking an explicit resolution batch through the sibling `db.tx.undo.resolve` (and enumerable via `db.tx.conflicts`), redo as undo of undo, strict explicit retraction confirmed. Under the linear prototype every logged transaction is an ancestor of the current basis, so reachability has never been tested. What remains here is the branching-specific residue:

- **Target reachability.** Under the commit DAG, an undo target must be an ancestor of the current basis; what happens for a target on another branch or outside the basis history (likely a loud rejection), and whether a branch-relative undo can name a basis or commit in its command.
- **Ref-move travel versus compensation.** ADR-0008's "undo can become reset branch to parent" is a separate _travel_ verb (as-of checkout, branch reset) delegated to `#2c60792efa1b`; whether a ref move is itself a stamped transaction and its command shape are settled with the branch/commit language surface.
- **Branch-relative reads and retention.** As-of reads over the DAG point (generalizing the linear tx-boundary read ADR-0206 builds: `db.tx.datom`/`db.tx.log` walk the commit-order vector) and the retention/GC reachability interaction of undo transactions and traveled-away commits (`#cc11059e7ad9`).
- **Duplicate/multi-branch effects of compensation** once a target's effect can come from more than one parent side; the three-way conflict enumeration shared clause (`db.tx.conflicts`) is intended to be reused by merge (ADR-0043 decision 8), but the DAG generalization is decided with `#2f6c78a9f45e` and `#2c60792efa1b`.
