# #54a86e9ad06d — Per-board theme override

- **Kind**: decided, dormant
- **Status**: reopen on demonstrated need
- **Origin**: ADR-0100
- **Depends on**: a surface that wants it
- **Blocks**: board-scoped presentation

## Question

The active theme is the screen singleton's `ui.screen.theme`, and `ui.screen.navigate` never touches it. Per-board or per-window theme presentation — a board deliberately overriding the user's palette — was reserved for a future ADR on demonstrated need, not as a remainder of the current theme-selection question.
