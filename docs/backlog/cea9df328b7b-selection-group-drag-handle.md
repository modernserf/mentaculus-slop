# #cea9df328b7b — Selection group drag handle and union outline

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0313, ADR-0314, ADR-0315, ADR-0316 (selection closeout deferral)
- **Depends on**: —
- **Blocks**: —

## Task

Multi-selection v1 paints each member's machinery ring and adds commands plus an inspector tier; it deliberately adds no group chrome. The deferred group affordance:

- a union outline around the selection's derived bounds (`ui.selection.bounds`) painted as a capture-nothing machinery section;
- a group drag handle (one machinery bar over the union bounds) whose drag applies one delta to every selected morph — today a multi-member drag must grab one member's own bar (the `ui.selection.move` expansion is already in place);
- selection-aware group resize is explicitly out of v1 too and should be scoped with the handle (the per-member resize rings remain).

Reopen when a user-facing group outline/handle is wanted; the bounds walk and one-stamp `ui.selection.move` are its foundation.
