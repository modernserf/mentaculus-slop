# #096560bef2f4 — Per-frame wake granularity

- **Kind**: decided, dormant
- **Status**: reopen when <the whole-plane render budget is measured to hurt clock-bearing screens, or a second subscribed view needs a rate different from the coalesced one>
- **Origin**: `docs/browser.md`; ADR-0231, ADR-0232
- **Depends on**: —
- **Blocks**: —

## Question

V1 wakes re-invoke the whole presented plane at the single coalesced rate: the fastest `ui.view.tick(ms)` among presented views, clamped to 250 ms. The reconciler diffs, so non-clock morphs emit nothing, but every wake still re-invokes every presented view. Should a later pass wake only the subscribed morphs (or subscribed frames/regions), and should each subscription keep its own rate rather than coalescing to the minimum?

The decision is deliberately deferred on ADR-0054's no-refinement-until-measured stance. Reopen when a clock-bearing screen's whole-plane wake cost is measured to hurt, or when a second subscribed view genuinely needs a different rate than the coalesced one; the per-morph/per-frame wake path then becomes its own recorded mechanism rather than an inferred filter on the v1 trigger. A single timer, the ARMED/DISARMED idle norm, and the wake's stamp-nothing contract stay unchanged either way.
