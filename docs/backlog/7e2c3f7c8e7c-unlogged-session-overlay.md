# #7e2c3f7c8e7c — The unlogged session overlay

- **Kind**: decided, dormant
- **Status**: reopen on per-keystroke undo pain
- **Origin**: `docs/browser.md`; ADR-0139, ADR-0064
- **Depends on**: #0f6ca5b1ed9e (undo grouping)
- **Blocks**: cheap per-keystroke undo

## Question

Transient state is a three-tier taxonomy (ADR-0139): logged state (commands, correct as-is), session/draft state (buffers, carets, selection, focus — currently logged via per-keystroke commands, defensible), and gesture feedback (pressed chrome, drag outline, hover — machinery, never stored). If per-keystroke undo ever hurts, the expected shape is an unlogged session overlay — an EAV layer with the same predicates that dies with the session — so "state in the DB model" and "not every edit in the log" both stay true (the per-run rollback of ADR-0064 shows the machinery can scope visibility).
