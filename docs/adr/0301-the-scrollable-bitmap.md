# ADR-0301: The scrollable bitmap — scaled content wrapper and the zoom clamp writer

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

The standard `bitmap()` view renders one `ui.image` primitive at the frame origin with the `bitmap.scale` integer zoom. The assembly's extent walk skips primitives, so the image clips at the frame with no scrollable extent. The charter asks how the bitmap earns extent without new vocabulary, how zoom changes interact with a retained `ui.morph.scroll`, and confirms fitted images keep the wheel for board panning.

## Decision

1. **The root section is armed; a sized content child section carries the primitive and the extent.** `bitmap()` renders a root section at `(0, 0)` sized `(fw, fh)` and stamped `ui.section.scrolling()`, with one child content section at `(0, 0)` sized `(bw · zoom, bh · zoom)` (float logical pixels from the bitmap's `bitmap.size` and its `bitmap.scale` param) containing the single `ui.image` at `(0, 0)` with `ui.image.scale = zoom`. The content child supplies the extent; the compositor translates both the child and its primitive by the stored offset and clips at the root frame. At scroll 0 the wrapper is paint-neutral and all geometry/bytes match the old view exactly.
2. **Fitted images capture nothing.** When the scaled extent fits the root frame on both axes, the assembly arms no `ui.event.scrolled` capture and emits no thumb; the wheel over the image falls through to the embed/board pan unchanged. An overflowing bitmap captures the wheel on the armed root section, scrolls in both axes under the standard no-slack clamp, and emits one proportional thumb per overflowing axis — right-edge vertical and/or bottom-edge horizontal ([ADR-0280](0280-the-scroll-thumb.md) as amended). No view handler is needed: the bitmap captures no click/key/pointer streams.
3. **Zoom writes clamp a retained offset.** The view inspector's `-`/`+` steppers now produce the consumer command `bitmap.scale.set(morph, value)` instead of raw `ui.view.param.set`. The command reuses the declaration guard, writes `bitmap.scale` retract-carried, and in the same stamped transaction clamps any stored `ui.morph.scroll` per axis to `[0, max(0, scaled_extent − morph_frame)]` through `bitmap.scroll.clamped`; a zero clamped offset retracts the attr (absence reads `(0, 0)`), an unchanged offset does not rewrite it, and a same-value write with a valid offset expands to the empty batch. Zooming out therefore clamps/retracts rather than stranding a void; zooming in keeps the retained offset when it remains in range and does not recenter or force a reveal. The command skips the scroll clamp when the morph has no stored scroll or geometry/bitmap facts, still writing the zoom.
4. **Docs and tests.** The standard view doc states the armed root, sized content wrapper, both-axis overflow, per-axis thumbs, fitted fall-through, and the `bitmap.scale.set` lifecycle; the inspector handler and its tests assert the new command; tests pin scroll-0 tree geometry, absent-param defaults, fitted vs overflowing extent derivation, horizontal-only and both-axis thumb geometry, and zoom-out retraction / unchanged-offset no-op. All screenshot goldens remain byte-identical: the demo bitmap gallery's three zoom specimens all fit their frames and their scroll-0 render is unchanged.

## Consequences

**Easier:** the bitmap gains two-axis scrolling and clean zoom lifecycle with zero new `ui.*` vocabulary; the extent wrapper pattern is explicit and reusable for any single-primitive view. Fitted images remain transparent to the board pan.

**Harder:** the content wrapper's size must stay exactly in step with the compositor's `ui.image` scale arithmetic (both integer `zoom × pixel` extents); zoom writes are a consumer-specific command rather than the generic param setter. Both axes overflowing emit two capture-nothing thumb siblings (vertical then horizontal), and a horizontal-only overflow gets its bottom-edge thumb.

**Follow-ups:** no new backlog item; the rest of the scroll remainders stay in [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md), and promoting the demo bitmap editor remains [#f82f7013b200](../backlog/f82f7013b200-bitmap-editor-promotion.md).

> **Amendment (2026-12-21, scroll-experience):** the bitmap stays on the default `ui.morph.scroll` region (ADR-0320) and keeps pixel wheel feel (both axes; no `ui.section.scroll.snap` prop, ADR-0321); its per-axis thumbs use the draggable scrub gesture (ADR-0317).
