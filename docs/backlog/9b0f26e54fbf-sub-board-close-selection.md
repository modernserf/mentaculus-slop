# #9b0f26e54fbf — `demo.morph.close` selection decline for sub-board parents

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0133
- **Depends on**: —
- **Blocks**: consistent close behavior

## Task

ADR-0133 repaired pick and copy for sub-board-parented morphs, but `demo.morph.close` still resolves through `ui.screen.of` and declines to retract the selection for a sub-board-parented close. Apply the same outward-walk shape to close, or promote the outward walk per ADR-0073 when its first non-palette consumer arrives.
