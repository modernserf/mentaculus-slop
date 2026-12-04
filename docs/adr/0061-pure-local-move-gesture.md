# ADR-0061: The pure-local move gesture — client-side drag ghosts, one `moved` commit

- **Status**: Accepted
- **Date**: 2026-12-01

## Context

Morphs had no drag story. ADR-0052 pinned the `ui.event.moved` vocabulary ("one semantic event on release carrying the section's new position") and named the browser-side gesture machinery follow-up work; ADR-0055 landed the tier's shape with the pan gesture (browser-local provisional feedback, one commit on settle), and ADR-0053 landed the other tier — view-mediated streaming, where the grabber receives raw `pointer.move` events mid-gesture and the handler writes per event.

The demo inspector's drag placeholder first rode the streaming tier: the grip band captured `pointer.move`, and every mousemove retransacted `ui.morph.position` — two log frames per event (the explicit retract the cardinality-one assert requires), a full driver re-render and delta broadcast per event, and the handler's arithmetic reading scene-lagged coordinates. The result juddered and trailed the cursor: the visible position only ever caught up one log round trip after the pointer, and the per-move writes churned the reproducible log with gesture noise that ADR-0010's pure-local tier exists to keep out.

Forces bearing on it:

- **The tier split is decided** (ADR-0010): pure-local gestures execute entirely in the browser and commit once; view-mediated gestures stream. A drag that repositions a morph's geometry is gesture feedback, not state change per sample — the pan's tier, not the text field's.
- **The machine is truth**: the committed position is database state (the reproducible log, multi-window convergence); the mid-drag ghost is browser-local paint-time feedback the hit-test ignores (the ADR-0055 precedent).
- **Opt-in must be precise**: pressing a morph's body must not begin a drag just because some section inside it opted in. The frame's subtree-union capture (ADR-0054's focus/keys correction) would otherwise promote the opt-in to every press.

## Decision

1. **The opt-in is capture membership on the grabbing section alone.** A section whose capture set names `ui.event.moved` begins the pure-local move gesture when its press wins the grab. The frame's subtree union never carries it: `subtree_captures` skips the pure-local commit kinds (`moved`, `resized`, `scrolled`, `selected`) — the union exists so keys reach a focused frame and clicks catch what leaks into a morph's empty areas, and those commits never route frame-ward, so unioning them would only misfire (every body press would drag). The events are read by the gesture engine off the grabber's own captures, symmetric with the scroll commit's grabber gating.

2. **The commit is the drag frame's new position in the frame's parent's coordinates, computed compositor-side.** At release, a grabber that opted in (and moved — a zero-delta release commits nothing: a title-bar click) emits one `moved` event addressed to the grabber. The payload is `frame.position + delta`, rounded to the nearest whole logical pixel — drag positioning snaps to the pixel grid, the payload quantized while the floats stay floats (whole-valued `360.0`, never `360.4`); the provisional outline rounds the same sum at paint, so the ghost previews the exact position the commit writes: the drag frame is the grabbed section's ancestor that the gesture translates — structurally the ancestor whose parent is the scene root, except under the board plane (the root's first child, recognized by its scrolled capture), where it is the plane's child on the chain — ADR-0054's "the unit the driver moves on a geometry change" found without a runtime table. The handler reads the payload straight in as `ui.morph.position` (chrome: screen coordinates; board morphs: board coordinates — `ui.morph.position` is parent-relative in both).

3. **The feedback is the outline form, client-side.** The content stays put mid-gesture; a **1-logical-pixel foreground outline of the frame's bounding box** — the classic drag outline, ADR-0010's outline form, the pinned "drag follows the outline" reading taken literally — follows the pointer, painted by the compositor as gesture state (`set_gesture_outline`) after the scene: theme-resolved at paint, floating above everything, never a section, so routing never sees it. Client repaints coalesce to animation frames — pointermove outruns the display, and the compositor coalesces machine moves the same way. The outline survives until the commit's authoritative render lands (the pan's `commitPending` shape), so the morph appears exactly where the outline sat. An earlier cut ghosted the translated subtree (the ADR-0057 shadow paired through an immediately-preceding-sibling query); outline-only won — the shadow parks with the content, and the subtree translation stays the pan gesture's alone.

4. **The handler writes once, no-op-suppressed, cardinality-one-disciplined.** `place` (the demo's writer) skips unchanged values (the same-EAV retract/assert pair nets to absence — the resize precedent), and retracts the previous position explicitly before asserting the new one (the engine verifies `db.constraint.one`, never infers — the editor's clear-then-write precedent).

The demo inspector's grip bar is the first consumer: capture `{pointer.down, moved}`, no `pointer.move` — the streaming tier remains exactly what ADR-0053 scoped it to (text editing).

## Consequences

Dragging costs two log frames per gesture (retract + assert) instead of per mousemove, and the outline tracks the cursor at animation-frame rate — no round trip, no scale arithmetic beyond the client's existing logical-pixel mapping. Multi-window convergence is unchanged: other windows replay the one commit.

The commit payload inherits the pan's race window: another window moving the same morph mid-drag commits against a stale scene position, and the last release wins. Acceptable for v1; a compare-and-swap reading (the commit also carrying the press-time position, rejected on mismatch) is the named escalation if it bites.

`resized` and `selected` keep their pinned vocabularies; their machinery is the same shape with a different payload (size / rect) and inherits the decisions here. A future drag with live machine-side feedback (snap previews, ADR-0010's drag-into-snap) belongs to the view-mediated tier and would stream again — the two tiers now have one consumer each, which is the honest boundary.

The compositor's drag-frame walk reads the scene's assembly shape (root child, plane's child) rather than a protocol marker; if morph presentation ever grows a third container, the walk — and this record — need the new case.
