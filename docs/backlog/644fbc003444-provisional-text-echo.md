# #644fbc003444 — Browser-local provisional text echo

- **Kind**: decided, dormant
- **Status**: reopen when handler-run latency measurably harms text interaction
- **Origin**: ADR-0053
- **Depends on**: measured need
- **Blocks**: low-latency typing on a busy machine

## Question

ADR-0053 deliberately has no provisional edits: the browser performs and echoes no text, and the authoritative render is the only text. Echo latency therefore equals handler-run latency. If a real deployment finds this harms the interaction, the fix is browser-local provisional text under decision 1's reopen trigger — not a quiet re-read. The same decision is scoped to text; a future gesture whose mid-gesture feedback cannot wait one handler run (the drag-into-snap preview is the named case) may need its own view-mediated decision.
