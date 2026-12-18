# #697d0e12f381 — The time model

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/stdlib.md`
- **Depends on**: —
- **Blocks**: #17407c76748d stage 1 (language timers), timestamps, scheduling

## Question

What does the time model expose — instant, duration, civil time? One clock, one zone? How do instants interoperate with UUIDv7 transaction ids? #17407c76748d's stage 1 (`now`, `wait`, and the parked-then-resumed task) is the first consumer.

**Landing note (2026-12-17, ADR-0231):** `env.unix(out)` is a stopgap, not this item's resolution — it binds raw integer Unix seconds, UTC, from the render pass's single seeded second. It adds no `instant` value, civil formatting, or zones; those remain this item's question, together with stamped timestamps and the language timer surface. The demo clock (`demo.clock`, ADR-0232) is the first consumer of this stopgap, doing integer UTC wall-clock arithmetic over the seeded second.
