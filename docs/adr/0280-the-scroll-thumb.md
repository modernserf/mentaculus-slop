# ADR-0280: The scroll thumb — bar-style reuse and the shadow L's right band

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

ADR-0279 decision 7 requires a machinery-painted capture-nothing proportional thumb in the outset band whenever an armed `ui.section.scrolling` section overflows vertically. It leaves two vocabulary questions open: whether the thumb styles reuse the window bar's tint/tone split or take new `ui.style.thumb.*` entities, and the exact band geometry in outset coordinates. The band must coexist with ADR-0260's outset shadow L and the ADR-0250 ring.

## Decision

1. **Reuse `ui.style.bar.tint` / `ui.style.bar.tone`.** The thumb rect carries the bar's fill split: `ui.style.bar.tint` when the morph is unselected, `ui.style.bar.tone` when selected. No `ui.style.thumb.*` entities are minted; a scrollbar thumb is chrome in the same selection key as the window bar, and theme slots resolve at draw time.

2. **Geometry: the shadow L's right strip.** With frame `(x, y, w, h)`, ring stroke `s = RESIZE_RING_STROKE` (4), and shadow outset `d = CHROME_SHADOW_OUTSET` (4), the thumb section is one machinery sibling after the frame (and its select-mode ring): position `x + w + s, y + viewport_y`, size `d × viewport_h`, where `(viewport_y, viewport_h)` is the armed section's frame-relative position and viewport height. The band therefore occupies the same right-edge strip as ADR-0260's shadow right band (`[x + w + 4, x + w + 8]`), painting above it in chrome and standing in the same strip for board morphs without a shadow.

3. **Proportional vertical thumb.** Of the `viewport_h` track, the thumb rect has height `viewport_h² / extent_h` (the visible extent over the derived extent) and top `clamp((offset_y / extent_h) · viewport_h, 0, viewport_h − thumb_h)`, where `offset_y` is the stored `ui.morph.scroll` y (absent 0). At max offset the thumb bottom aligns with the track bottom. The thumb is emitted only for a vertically overflowing armed section; horizontal-only overflow emits none in v1 (horizontal thumbs are a [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md) remainder).

4. **Capture-nothing and static.** The thumb section carries no capture set, no tag, and no owner entry beyond its sibling slot; it never routes, focuses, or hit-tests. It paints in both browse and select modes — scrolling is a reading gesture. It is not draggable in v1; dragging, fade-at-rest, and animation stay deferred.

## Consequences

**Easier:** no new style vocabulary and one selection-key rule shared with the window bar; the thumb sits over the already-reserved outset strip, so no frame width or clip changes; its paint is one ordinary rect op inside an ordinary capture-nothing section, visible to the reconciler and goldens like any other machinery chrome.

**Harder:** the outset band now has two tenants (shadow L and thumb); the thumb overlaps the shadow's visible dither where both exist, and any future tuning of either band must respect the other. The computed rect height is fractional for long content (no minimum clamp in v1).

## Amendment (2026-12-21, scroll-consumers workstream): horizontal thumbs

The vertical-only v1 in decision 3 is superseded: the assembly now emits a capture-nothing proportional thumb for each overflowing axis, in that axis's outset strip over the ADR-0260 shadow L band. This amends [ADR-0279](0279-the-morph-scroll-offset.md) decision 7's horizontal-thumb deferral and is consumed by [ADR-0301](0301-the-scrollable-bitmap.md).

- **Horizontal geometry: the bottom-edge strip.** With frame `(x, y, w, h)`, ring stroke `s = RESIZE_RING_STROKE` (4), shadow outset `d = CHROME_SHADOW_OUTSET` (4), and the armed section's frame-relative `(viewport_x, viewport_w)`, the horizontal thumb section is one machinery sibling after the frame/ring at `x + viewport_x, y + h + s`, size `viewport_w × d` — over ADR-0260's bottom band (`[y + h + 4, y + h + 8]`). Its rect is `thumb_w = viewport_w² / extent_w` wide, height `d`, and left `clamp((offset_x / extent_w) · viewport_w, 0, viewport_w − thumb_w)`, where `offset_x` is the stored `ui.morph.scroll` x (absent 0). At max offset the thumb's right edge aligns with the track's right edge.
- **Emission and order.** A vertically overflowing armed section emits the vertical thumb; a horizontally overflowing one emits the horizontal thumb; both overflowing emit two sibling sections (vertical then horizontal). A fitted axis emits none. Styles, capture-nothing posture, both-mode painting, and non-draggability are unchanged from decisions 1, 2, and 4; horizontal thumbs join the same `ui.style.bar.tint`/`.tone` selection key, and dragging, fade-at-rest, and animation stay in [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md).

> **Amendment (2026-12-21, scroll-experience):** decision 4's capture-nothing/static v1 is narrowed by ADR-0317: each thumb captures `{pointer.down}`, carries `ui.section.scroll.thumb`/`ui.scroll.thumb(axis, region)`, press-selects its morph, and scrubs the target offset along its track (minimum 8-logical-pixel grab band) committing one `ui.event.scrolled` on release; ADR-0320 emits one thumb per overflowing armed region axis.
