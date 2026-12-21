# ADR-0318: Drag-to-scroll — the modifier/middle-button content drag

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[ADR-0279](0279-the-morph-scroll-offset.md) decision 3 left wheel as the only standard morph-scroll gesture; a primary drag beginning on armed content is a view event (text selection, cell drag, picker click, marquee), so grabbing and pulling a long list needs a routing story that does not steal those interactions. The questions are who receives the press on armed content, whether the arm is a capture member, a mode-gated machinery arm, or a modifier/secondary-button gesture, the provisional/settle mirror of the wheel, nested fall-through, and a probe corpus proving view-bound drags still reach handlers.

## Decision

1. **It is a modifier/secondary-button gesture, not a capture member.** A middle-button drag (`button === 1`), or Alt/Option + primary-button drag, over an armed overflowing section begins a pure-local content drag. The browser intercepts this press before ordinary pointer routing: no `pointer.down` event is delivered to the view, no new capture member is added to any section, and the armed section's capture set stays `scrolled` (or the view's interception capture). Ordinary primary drags are completely unchanged, so text selection, cell drag, picker click, marquee, and selection's release-inside arm continue to receive their presses.
2. **Who receives the press.** The browser asks the compositor's `scrollTarget` at the press point. If it resolves to a section carrying standard scroll state (`scrollSection`), the content drag owns the gesture; if it resolves to a plane/embed or a non-armed target, the ordinary pointer path runs (wheel routing and fitted fall-through are unchanged, and an armed fitted section still captures nothing so the press cannot start a content scroll). Nested armed sections resolve innermost-first exactly as wheel routing does; embeds and the board plane are never converted into armed scrolling views.
3. **Mirror the wheel accumulator.** The client reuses the `morphScroll` accumulator: the authoritative offset at the press is the base, each move computes the absolute target `base − (pointer − press)` per axis, clamps with the no-slack law mirrored client-side, applies the section's line snap when opted in (ADR-0321), and paints through `paintScroll` (paint-time only, hit-testing ignores it). On release it commits one `ui.event.scrolled(target)` addressed to the armed section when the target changed, marks the gesture commit-pending, and clears the provisional translation when the authoritative batch lands. The driver path is the ordinary armed-section commit; there is no second gesture machine and no new event.
4. **Interactions.** Because the modifier press never enters view routing, selection's body-release-inside, marquee, and picker click are untouched; a thumb press still beats it through the thumb's own capture. A view that intercepts `scrolled` (ADR-0319) receives the content drag's release event through the same delivery seam as wheel commits. Fitted/non-armed presses are not intercepted.
5. **Pins.** The browser e2e probe exercises Alt-drag content scroll on the two-region exhibit (canvas changes, board rects do not pan), plain-drag fall-through on the drag exhibit (view handler records the pointer and the canvas changes), and the existing string-editor drag-selection probe remains the text-selection witness. No capture/wire changes and no golden drift.

## Consequences

**Easier**: content dragging reuses the existing wheel accumulation and driver clamp, with zero capture-set churn and zero risk to view handlers; the same code path works for nested regions and interception.

**Harder**: the trigger is a browser-level modifier/button convention rather than a discoverable capture; trackpad users need Alt/primary or a middle button, and the client carries one more early-intercept branch in `pointerdown`/`pointermove`/`pointerup`.

> Amendments by pointer: [ADR-0279](0279-the-morph-scroll-offset.md) decision 3's "drag-to-scroll stays deferred" is resolved by this modifier/middle-button gesture; [ADR-0070](0070-interaction-modes.md) and [ADR-0252](0252-interactive-delivery.md) note that modified presses are intercepted before press routing.
