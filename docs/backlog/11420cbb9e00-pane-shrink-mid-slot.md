# #11420cbb9e00 — The inspector's fixed-pane shrink and the mid-slot question

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0145 follow-up ("the redesign slice owns the fixed-pane shrink, the resize machinery, and the mid-slot question"); ADR-0148; ADR-0083
- **Depends on**: —
- **Blocks**: —

## Question

ADR-0145 named three follow-ups for the pane's redesign. The resize machinery half is now decided and owned elsewhere (#cfa020ef6d80, the inspector-fit workstream); this item is the other two, deliberately left closed by that workstream's charter:

- **The fixed-pane shrink** — is 190 still the right fixed height now that the params/geometry filler lines have shed (ADR-0148) and the extension fits its content? Shrinking re-moves every pinned y and the one-number constants again (the mount origin, the translation, the focus band).
- **The mid-slot question** — ADR-0145 rejected a mid-ladder slot for the extension because it would re-plumb every pinned coordinate on migration; with fit machinery landing, the append-below migration-freedom argument weakens. Does the extension stay appended below the fixed tier?

Reopen once the fit machinery has been lived with — the shrink decision wants the measure's real numbers in hand, not estimates.
