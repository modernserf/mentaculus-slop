# #a2695c2ecee2 — Multiple and clipped surface shadows

- **Kind**: decided, dormant
- **Status**: reopen when generalized shape set operations exist
- **Origin**: `docs/browser.md`; ADR-0190 (amending ADR-0057)
- **Depends on**: generalized shape set operations
- **Blocks**: —

## Question

ADR-0190's v1 handles exactly one unclipped `ui.rect.surface()` rect per screen-parented morph. The desired behavior once generalized shape set operations exist:

- **Multiple surfaces** cast multiple shadows, or one shadow of the rect union — the shape-set mechanism chooses between the two when it lands; v1's multi-surface fallback to `ui.morph.size` plus a containment diagnostic retires then.
- **The morph clips the rect that casts the shadow** to the morph frame (or the frame's section clip): a `10×10` morph clipping a `5×20` surface rect casts a `5×10` shadow. v1 deliberately leaves a surface's frame-local origin unclipped so it mirrors the declared rect.

The work is dormant because v1's single-surface contract covers the inspector and full-frame chrome without inventing a shape algebra; generalized shape set operations (intersection/union over arbitrary surfaces) are the reopen trigger. Closure rewrites ADR-0190 decision 7 and adds tests for multi-surface shadow geometry and the `10×10`/`5×20` clipping case.
