# #66e633813164 — Ellipsis in clipped cells

- **Kind**: decided, dormant
- **Status**: reopen when a consumer needs truncation feedback
- **Origin**: ADR-0147
- **Depends on**: #f33dfa488972 (text measurement)
- **Blocks**: legible overflow in fixed cells

## Task

The cell preset clips at its own bounds: no wrap, no measurement, no ellipsis. Ellipsis reopens when a consumer needs it — it needs text measurement, which is the layout work's (#f33dfa488972) — not before.
