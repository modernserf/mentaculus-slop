# ADR-0281: Wheel plumbing and extent measurement — assembly-time bounding walk, wire scroll state, and the settle commit

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

ADR-0279 decisions 3, 4, and 6 fix the gesture's semantics (pure-local provisional paint, one `ui.event.scrolled(offset)` commit on settle, driver clamp with no slack, innermost-armed routing and fitted fall-through) but leave the plumbing open: the extent measurement seam and cache, how section scroll state reaches the compositor and client, the client's accumulation and settle timing, and where the driver resolves a commit's target.

## Decision

1. **Extent measurement: the assembly's child-section bounding walk, cached for the gesture.** The driver derives an armed section's content extent as the maximum of accumulated child-section positions plus declared sizes over its child-section subtree, both axes, skipping primitives — the `ui.section.extent` law generalized to a bounding box. The armed section's own size is its viewport. The measurement runs during assembly, is cached in the assembly record for the render pass (wire state plus the driver's section→morph target table), and a wheel commit clamps against that cached extent/viewport; content changes re-measure on the next assembly. No view is re-invoked per wheel tick or per gesture, and no stored geometry is introduced. Virtualizing views keep an extent-giving child section (the history view emits an empty spacer spanning `14 · rows`; the multiline walk an extent spacer spanning `6 + lines · lh`).

2. **Wire and side table.** `Section` gains an optional `scroll: Scroll { offset: Point, extent: Size }` field (serde default, absent omitted for old logs). The reconciler's `reconcile_with_scroll` receives the assembly's path→scroll table beside the element tree; the armed section's `ui.section.scrolling` prop is still decoded as the arm marker, and the side table supplies the morph offset and derived extent. `Section.scroll` is authoritative scene state; its section size is the viewport.

3. **Compositor translation and provisional feedback.** A scrolling section's own draw ops, child sections, and caret paint translated by `−offset` while the section frame and clip stay fixed; hit-testing (`flatten`) applies the same authoritative offset to descendants, so clicks land on what the eye sees. A provisional translation delta channel (`set_gesture_scroll` / `paint_scroll`) adds browser wheel feedback during a live gesture only — paint-time, cleared on the new scene, ignored by hit-testing. New ABI hooks expose `scroll_section`, the offset components, the extent components, and the provisional paint call. Assembly adds `ui.event.scrolled` to an armed section's capture set only when its extent overflows; a fitted armed section captures nothing and the standing hit-test falls through to the embed/board plane.

4. **Client wheel plumbing.** The client's wheel handler asks the compositor `scrollTarget`; when the hit is a scroll section, a dedicated `morphScroll` gesture state mirrors the pan accumulation: delta mode 1 multiplies by 16, the base is the authoritative `ui.morph.scroll` offset at the first tick, ticks accumulate into an absolute target clamped per axis to `[0, max(0, extent − viewport)]`, and the provisional paint passes the difference between authoritative and target so the compositor shows the target while hit-testing stays authoritative. A 150 ms settle timer commits one `ui.event.scrolled(target)` and marks the gesture commit-pending; the next authoritative batch clears the provisional delta. Plane and embed pan handling is untouched; a wheel over a fitted armed section reaches the plane as before.

5. **Driver handling.** The assembly records armed section shadow paths with their owning morph and cached extent/viewport; after reconcile the paths resolve to section ids in a driver-side `scroll_sections` map. A `Scrolled` event addressed to an armed section is claimed by the driver: `scroll_morph` clamps per axis to the no-slack ceiling, suppresses unchanged effective offsets (absence reads `(0, 0)`), and writes `ui.morph.scroll` retract-carried in one transaction. Other events on the armed section (for example a multiline field's pointer/key/text stream) fall through to its owning view handler unchanged.

## Consequences

**Easier:** one measurement seam and one cached transform path serves every consumer; scroll commit routing uses the existing capture-gated hit-test and ownership tables; the browser keeps one additional pure-local gesture state beside the pan.

**Harder:** extent must be represented by child sections in the armed subtree, so virtualizing views need a spacer section; the driver's section→morph table and the reconciler's side-table signature grow with the feature; the cached extent is one assembly-pass stale between a content mutation and the next render.

> **Amendment (2026-12-21, scroll-experience):** the wire `Scroll` gains optional `region` and `snap` fields and the side table targets carry `region`, `intercepted`, and `snap` (ADR-0319/0320/0321); the client wheel and drag accumulation applies the shared line snap when opted in; a view-captured armed target falls through to the view handler instead of the driver write; thumb scrub reuses the same commit path (ADR-0317).
