# #7e2c3f7c8e7c — The unlogged session overlay

- **Kind**: decided, dormant
- **Status**: reopen on measured cost of logging transient draft state
- **Origin**: `docs/browser.md`; ADR-0139, ADR-0064, ADR-0264
- **Depends on**: —
- **Blocks**: —

## Question

Transient state is a three-tier taxonomy (ADR-0139): logged state (commands, correct as-is), session/draft state (buffers, carets, selection, focus — currently logged via per-keystroke commands, defensible), and gesture feedback (pressed chrome, drag outline, hover — machinery, never stored). If logging transient draft state itself ever hurts (row/log volume, audit weight of per-keystroke edits), the expected shape is an unlogged session overlay — an EAV layer with the same predicates that dies with the session — so "state in the DB model" and "not every edit in the log" both stay true (the per-run rollback of ADR-0064 shows the machinery can scope visibility). ADR-0264 treats undo grouping as logged transaction groups and keeps per-keystroke transactions in the log; grouping landed in ADR-0265/0266/0267, so cheap per-keystroke undo no longer depends on this overlay and the dormant status stands.
