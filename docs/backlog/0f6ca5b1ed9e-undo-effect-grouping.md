# #0f6ca5b1ed9e — Undo grouping: coalescing related transactions

- **Kind**: undecided
- **Status**: open
- **Origin**: Triage for the `undo` workstream; ADR-0049 (one command, one transaction), ADR-0146, ADR-0205, ADR-0207; #7e2c3f7c8e7c
- **Depends on**: —
- **Blocks**: usable undo of per-keystroke editing gestures

## Question

Every gesture is one stamped transaction — the editor commands commit per keystroke (ADR-0146 and the editor lineage), bitmap paints per delivered move (ADR-0075). The history view over the stamped-command walk therefore lists each keystroke as a row, and undoing a typed word means clicking each row (each undo compensates one transaction). Is that acceptable as the v1 posture, or should related transactions be groupable into one undo unit?

Options include: leave rows as-is and offer multi-row/range undo; a UI-level grouping (consecutive commands by the same gesture, an explicit edit-session marker the history view collapses, or a range undo command); the unlogged session overlay (#7e2c3f7c8e7c), which removes per-keystroke transactions from the log entirely and so puts them outside undo; or a command that commits one transaction per gesture with an in-buffer session. The compensating-undo algebra extends to a range by composing the three-way over the range's transactions (or treating the range as one compound effect); the ADR-0043 base reasoning must be stated for that composition.

Reopen when per-keystroke undo pain is felt (the same trigger as #7e2c3f7c8e7c), or when the history view's first real use shows the row-volume problem.
