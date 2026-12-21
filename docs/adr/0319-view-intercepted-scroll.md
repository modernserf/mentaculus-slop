# ADR-0319: View-intercepted scroll — the explicit capture, proposed-offset delivery, and standard write helpers

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[ADR-0279](0279-the-morph-scroll-offset.md) decision 3 made every `ui.event.scrolled` commit on an armed section machinery's, with views never seeing the event. A view that wants infinite-load-style behavior (append rows and update the offset together) has no seam to capture the wheel and no command for writing a view-chosen offset. The questions are the capture payload/delivery, driver-vs-view decision, the command vocabulary and its home, clamping semantics, nested/fitted behavior, and tests pinning both paths.

## Decision

1. **Interception is an explicit view capture.** A view opts in by putting `ui.event.scrolled` in the rendered armed section's own capture set (directly or via `ui.event.any`). The assembly detects view-authored capture before adding its own overflowing-section capture and records the armed target as intercepted; it never strips the view capture. Un-intercepted overflowing sections still get the machinery-added capture exactly as before; un-intercepted fitted sections still capture nothing and the wheel falls through to the plane/embed. An explicit view capture on a fitted armed section still intercepts (the view asked for the event), and nested regions route innermost-armed-first with each section deciding independently.
2. **Driver decision: claim vs deliver.** For a `Scrolled` commit addressed to an armed target, if the target is not intercepted the driver claims it: clamps, snap-quantizes, and writes the region's scroll attr retract-carried. If the target is intercepted the driver claims nothing and falls through to the ordinary owner view delivery with `ui.event.scrolled(point)` carrying the event's proposed absolute content-space offset verbatim (no driver clamp or snap on this path). Views that want no clamping beyond their own policy choose what to commit; the browser's wheel/drag client pre-clamp is only a provisional-feedback clamp, never a driver guarantee.
3. **Standard write and clamp vocabulary.** The standard library adds the pure no-slack clamp `ui.morph.scroll.clamp(out, point, extent, viewport)` and the pure retract-carried batch helper `ui.morph.scroll.moves(batch, morph, point)` (plus the named-region counterparts in ADR-0320), and the committing writer command `ui.morph.scroll.set(morph, point)` (region counterpart `ui.morph.scroll.region.set`). These live in `ui.morph.scroll.*` beside the existing reveal helper. A view handler that just applies a proposed offset calls clamp then execute `set`; `db.command.execute` stamps one transaction.
4. **Infinite-load vocabulary is demo-specific.** The standard seam supplies no loading feature: the demo exhibit `demo.scroll.intercept` captures `scrolled`, and its demo command `demo.scroll.load(morph, point)` appends rows to `demo.scroll.rows` (capped), clamps the requested offset against the new extent through the standard clamp, and writes both the row count and the offset through the standard moves helper in one stamped transaction. Other offsets commit `ui.morph.scroll.set` after clamping. The interception seam and helpers are standard; the loading data/command stay demo content.
5. **Pins.** Unit tests pin the driver's intercepted/fall-through split, raw payload delivery, fitted/un-intercepted fall-through, nested routing, and the standard clamp/moves/set helpers; the fixture and demo `.mnt` tests pin the exhibit handler/command; the browser e2e exercises the intercepted section (wheel scrolls without panning) alongside the existing fitted-input fall-through row.

## Consequences

**Easier**: views get a deliberate interception seam without making every view implement clamping by default; the standard clamp/moves/set helpers keep one clamp law and one retract-carried write discipline, and infinite-load behavior is an ordinary demo command.

**Harder**: interception is capture-set presence, so a view capturing `scrolled` on an armed section must supply a handler that writes the offset it wants (otherwise the event is delivered and nothing changes); the driver's no-clamp delivery contract means handlers own their clamp and snap policy.

> Amendments by pointer: [ADR-0279](0279-the-morph-scroll-offset.md) decision 3's "views never receive a per-move event and write nothing" is narrowed to un-intercepted sections; [ADR-0281](0281-wheel-plumbing-and-extent.md) decision 5's universal driver claim gains the intercepted fall-through; [ADR-0300](0300-standard-scroll-consumer-contract.md)'s no-new-vocabulary line now includes the standard clamp/moves/set helpers; [ADR-0052](0052-capture-set-event-vocabulary.md) notes the view-site capture of `scrolled`.
