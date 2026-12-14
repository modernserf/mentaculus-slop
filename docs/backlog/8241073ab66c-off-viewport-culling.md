# #8241073ab66c — Off-viewport culling

- **Kind**: decided, dormant
- **Status**: reopen on a measured render-cost problem
- **Origin**: ADR-0055; ADR-0040
- **Depends on**: measured need
- **Blocks**: render performance

## Task

Unrendered morphs currently cost invocation and deltas while painting nothing. Cull off-viewport morphs. On the ADR-0040 measured-need stance: build only when the cost is measured.
