# #ea277d449b20 — Undo under branching

- **Kind**: undecided (residual: branching-specific undo/travel; the linear-log questions were decided at triage for the `undo` workstream)
- **Status**: open
- **Origin**: `docs/database.md`; ADR-0008, ADR-0009, ADR-0043; triage for the `undo` workstream
- **Depends on**: #2c60792efa1b (branch/commit surface)
- **Blocks**: branch-relative undo and travel

## Question

The general undo mechanism is settled and built by the `undo` workstream (charter `docs/workstreams/undo.md`): undo is a typed command (`db.tx.undo`) producing a compensating transaction computed by the three-way union with the post-tx state as merge base (correcting ADR-0043's "pre-tx state as base" phrasing — amending that record in the workstream's ADR), redo is undo of an undo, no-op undos veto (no row), conflicted undos take an explicit resolution batch, and strict explicit retraction is confirmed (always reject a missing/mismatched retract; no engine assisted mode). The read-then-retract+assert sugar question moved to #3a4195f91b4b. What remains here is the branching-specific residue:

- **Target reachability.** Under the commit DAG, an undo target must be an ancestor of the current basis; what happens for a target on another branch or outside the basis history (likely a loud rejection), and whether a branch-relative undo can name a basis or commit in its command.
- **Ref-move travel versus compensation.** ADR-0008's "undo can become reset branch to parent" is a separate _travel_ verb (as-of checkout, branch reset) delegated to #2c60792efa1b; whether a ref move is itself a stamped transaction and its command shape are settled with the branch/commit language surface.
- **Branch-relative reads and retention.** As-of reads over the DAG point (generalizing the linear tx-boundary read the `undo` workstream builds) and the retention/GC reachability interaction of undo transactions and traveled-away commits (#cc11059e7ad9).
