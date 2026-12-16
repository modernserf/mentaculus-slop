# #bd45163454d5 — In-view undo conflict resolution and dangling-reference hints

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0205, ADR-0207; the `undo` workstream closeout
- **Depends on**: `db.tx.undo.resolve` and `db.tx.conflicts` (landed)
- **Blocks**: —

## Task

The `undo` workstream shipped the surgical compensation command, the pure conflict-enumeration clause (`db.tx.conflicts`), the language-level explicit-resolution sibling (`db.tx.undo.resolve(target, resolution)`), and the history view with one-gesture undo. ADR-0207 chose the loud-at-the-boundary v1 posture for conflicts: a conflicted history row click commits nothing and throws `db.error.constraint`; resolution is explicit in-language. What remains is the UI surface:

- **In-view resolution controls** — render `db.tx.conflicts` over the compensation's target state in the history view or a resolution morph, let the operator pick/retract the conflicting values, and execute `db.tx.undo.resolve(target, resolution)` in one gesture.
- **Conflict rendering** — show the complete conflict list rather than only the engine's first `db.error.constraint` throw.
- **Optional dangling-reference hints** — after an undo leaves a reference to an absent entity, surface a non-blocking warning view (references are not conflicts; undo stays datom-level and views degrade).

Reopen when the history view's conflicted-row path is exercised in real use or the first merge-surface consumer wants the shared conflict rendering.
