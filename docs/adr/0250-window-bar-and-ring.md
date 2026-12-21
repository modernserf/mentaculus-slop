# ADR-0250: The machinery window bar and the gapped resize ring

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

The select-mode editing affordances were body-shaped and per-view. Dragging anywhere on a morph's content moved it; resizing rode a 4px ring band with no labeled, discoverable grip; and window chrome was hand-rolled per view — the inspector and the palette each carried an 18px `demo.style.grip` band reimplementing what the machinery should own. The charter asked for a window-like posture: a move handle outside the content, an explicit window label, and a ring whose hit semantics and paint agree with the handle replacing the top border.

The forces: the frame must keep every frame invariant of ADR-0054; the existing `ring_for_frame` structural pairing (`resized` capture on the next sibling) is the precedent; the move commit's payload, snap arithmetic, drop pre-pass, and parent-relative contract must stay untouched; and the browser ghost must preview the same geometry the commit will write.

## Decision

1. **A machinery window bar sits outside the frame as its immediately-preceding sibling.** It is `WINDOW_BAR_HEIGHT` (16 logical pixels) tall, frame-width wide, spanning `y−16..y` in the morph's parent coordinates, and captures `{ui.event.pointer.down, ui.event.moved}` directly. It carries one full-bleed rect in the fill style pair `ui.style.bar.tint` / `ui.style.bar.tone` (tint when unselected, tone when the morph is selected — the ring's keying) and, when it fits, one machinery text op in `ui.style.bar.label.tint` / `ui.style.bar.label.tone`. The label reads the morph's `db.doc` (structured docs flattened to their text), falling back to the view's `db.ident`; it is read-only and omitted outright when the measured label plus its 4px lead pad does not fit the bar — no ellipsis, no truncation. **Because the bar is frame-external it introduces no minimum frame height and occludes no content.**

2. **Move grabs pair bar→frame.** `bar_for_frame` mirrors `ring_for_frame`: the frame's previous sibling when it captures `ui.event.moved` directly. `drag_frame`/`move_drag_frame` resolve a grabbed bar to its paired frame, so the compositor's move commit stays frame-anchored and the runtime's `ui.morph.place`/mount writers, snap arithmetic, drop pre-pass, and parent-relative payload contract are unchanged. A zero-delta bar press selects and commits no move. Chrome boxes select at press (bar and ring presses); frame `moved` is dropped — a body drag commits nothing (the dead-window gesture).

3. **The ring keeps corners and sides; the top border retires.** The ring section remains the frame's next sibling, inflated by `RESIZE_RING_STROKE` (4px) on every side, still capturing `{pointer.down, resized}`. Its paint is five band rects — left, right, bottom, and the two top corner nubs — leaving the top-mid gap where the bar sits, so paint and hit-test agree. For a **bar-paired ring** (its preceding sibling frame has a preceding bar), `routes_press` rejects the top-middle span: a press there falls through to the plane (pan). Top corners remain resize zones, and `grab_edges.top` joins the moving edges only for those corner presses (the existing band classification already makes every reachable top-band press a corner press). A view's grabber-exact `resized` opt-in without a paired bar retains the original four-band semantics. The commit's stroke inset, the 9×9 ring-space floor, and `ui.morph.resize` are untouched.

4. **Ghosts carry multiple ops and both bar and ring.** The compositor's gesture-rect override becomes a multi-entry channel (`gesture_rects`, keyed by section id). A ghosted section's draw ops are re-emitted at the overriding rect with edge-anchored geometry mapping (a full-bounds op stretches full; fixed bands keep their edge offsets; the bar label translates with the bar). A move drag ghosts the bar and ring together (the bar moves by the same rounded delta); a resize ghost stretches the ring and places the bar above the new frame top, shrinking its width to the new frame width.

5. **Extent pad.** A windowed morph's painted bounds extend 4px on the sides and bottom for the ring and 16px above for the bar. The plane still sits at `−ui.screen.origin` and the origin side is not padded (the standing position contract), so the origin-side overhang clips — the recorded residual. The non-origin overhang (`RESIZE_RING_STROKE` on right and bottom when the board layer is windowed) pads the plane and the `pan_screen` / `pan_embed` clamps; the client's pre-clamp continues to read the plane section's scene size and therefore agrees with the machine.

6. **Styles and vocabulary.** Four new glossary entities join the ring styles: `ui.style.bar.tint`, `ui.style.bar.tone`, `ui.style.bar.label.tint`, `ui.style.bar.label.tone`. `ui.route.bar_for_frame` and `ui.route.ring_for_frame` publish the structural pairings; `ui.route.hit` learns the bar-paired ring's top-mid fall-through; the differential corpus gains a bar/ring row. The compositor exposes `bar_frame` and `bar_for_ring` beside `ring_frame`; the browser ghost uses them.

## Consequences

**Easier**: window-like moving is a uniform machinery affordance on every windowed morph; the label gives every morph a readable title with zero view code; grip implementations retire; the gapped ring's hit and paint cannot drift.

**Harder**: one more machinery section per windowed morph (and a second ghost for moves/resizes); the ring's 5-op paint makes the ghost transform geometric rather than a single-op substitution; a morph at board origin clips its bar (16px clips harder than the old 4px ring), and a chrome bar clips at the viewport's top edge — accepted residuals.

**Follow-up work**: close box, z-order controls, and hover cursor affordances stay in [#1ae114b06ae4](../backlog/1ae114b06ae4-window-chrome-remainder.md); label editing stays in [#0121594caf87](../backlog/0121594caf87-label-disambiguation-and-editing.md).

**Amended 2026-12-21 (ADR-0257)**: decision 1's label source is replaced by the layered name walk — morph `db.label` → value-entity `db.label`/registered `db.ident` via `db.entity`'s subject rule → view `db.ident` → view uuid. `db.doc` leaves the walk entirely; the fit rule (measure plus 4px lead pad, omit outright when it does not fit) and the read-only posture stand unchanged.

**Amended 2026-12-21 (ADR-0314)**: see [ADR-0314](0314-marquee-mode-and-shift.md) — the marquee board tool shares select's windowed posture (bars, rings, move/resize), so the bar/ring arms also serve it; chrome bars/rings gain the gesture-time shift toggle on their press (toggle vs replace selection), and every selected morph ref carries the tone ring rather than one.
