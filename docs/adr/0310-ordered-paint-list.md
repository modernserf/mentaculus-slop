# ADR-0310: Ordered paint — a child-slot draw op, legacy-compatible `Draw`, and the single compositor walk

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[ADR-0010](0010-ui-protocol.md) decision 2 pins painter's order: a section's children — primitives and nested sections — paint in list order and route topmost-first. The authoring value already carries that order in `ui.section(props, children)`, but the display seam does not. `Section.children` holds section ids only, `Message::Draw` replaces a section's whole primitive op list, and the compositor paints every primitive in that list before walking `Section.children`. The static emitter and the reconciler therefore rejected any primitive after a child section ([ADR-0054](0054-view-runtime-morph-presentation.md); the 7.9 paint-order refinement [ADR-0051](0051-deployment-browser-hosted-core.md) names as the reconciler diff-half's work).

Lifting the authoring constraint without changing the seam would fork the compositor, the delta log, and the browser replay: an interleaved element tree has no expression in the current message shapes. The protocol's constraints are still live: `Draw`'s replace-whole semantics for independent re-render, `UpsertSection`'s replace-whole structural node, `ReorderChildren`'s cheap pure permutation, the reproducible-cache replay invariant, and the existing golden frames and persisted logs. The compositor has several paint-time overrides that must compose with the ordered walk — scrolled content translation, step-phase child selection, pressed-chrome substitution, caret/playhead hoisting after the subtree, palette-cycle resolution, ghost/gesture forms — and [ADR-0097](0097-incremental-client-paint.md)'s dirty-rect ingresses assume every visual mutation names its section.

The fork: add a second ordered representation beside the existing ops/children split, or extend the one render list with child references while keeping well-ordered emissions exactly as they are.

## Decision

### 1. `DrawOp::Child { index }` is a child-section reference in the ordered paint list

A new protocol draw-op variant, `DrawOp::Child { index: usize }`, names child slot `index` of the target section's `Section.children` vector. `Section.children` keeps its current meaning and shape: the ordered vector of child section ids only, used by structure, deletion subtrees, parent/owner lookups, step frames, bar/ring pairing, and routing. Primitives stay anonymous and never enter `Section.children`.

`Message::Draw { section, ops }` keeps its replace-whole semantics and gains one compatibility rule:

- **Legacy form (no `Child` op)** — `ops` is the section's own primitive list; the section's child sections paint after all of them in `Section.children` order. This is the existing meaning byte for byte, so every persisted log from before this ADR replays unchanged.
- **Ordered form (contains at least one `Child` op)** — `ops` is the section's complete ordered paint list for one render pass: primitives and `Child` slot references appear in exact painter's order, and every child section appears exactly once as a `Child` reference. The compositor does not paint `Section.children` a second time in this form.

`UpsertSection` and `ReorderChildren` keep their shapes and meanings. `ReorderChildren` reorders `Section.children`; because ordered-form `Child` refs name slots, a pure permutation of child sections reorders the paint with no new `Draw` (slot `i` now names the new child at position `i`). A child-section add/remove in ordered form changes the slot pattern and therefore rides a `Draw` alongside the `UpsertSection`; in legacy form it remains an `UpsertSection` only.

### 2. Well-ordered emissions keep the legacy form exactly

The reconciler emits the ordered form only when the element tree actually interleaves: when at least one primitive follows a child section in a section's children list. A well-ordered tree (all primitives before all child sections, the shape every existing view produces) emits a `Draw` with primitives only and no `Child` ops, so its message log, section ids, resource uploads, and screenshot goldens are unchanged. Interleaving is additive: a primitive crossing a child section changes the ordered pattern and is emitted as one replacement `Draw` (legacy-to-ordered or ordered-to-legacy) on the containing section, with the child section's id and subtree untouched.

First-emission ids keep the existing discipline: sections take sequential ids pre-order at parent entry, primitives carry no ids, and `Child` slot refs carry no ids of their own.

### 3. One ordered walk in the compositor

`Compositor::paint_section` walks one list in paint order. In ordered form it iterates `ops`; a primitive op paints through the section's content origin and clip as before, and `Child { index }` recursively paints the referenced child section at the same content origin and clip. In legacy form it paints all primitive ops and then walks `Section.children` as before. Both forms share the same section bounds, clip, visited-cycle set, and dirty-rect restrict.

Every paint-time override reads the same walk:

- **Scroll translation** translates the section's content origin for its primitives, its `Child` refs, and its caret uniformly; its frame and clip stay fixed.
- **Step-phase child selection** filters `Child` references to the active frame child; child sections not naming the active frame do not paint. Section-level primitive ops in a step-stamped section still paint at their ordered positions (the step contract only selects among child sections, and existing step containers have no primitives).
- **Pressed chrome** substitutes styles only on the section's own `Rect` and `Text` primitive ops; `Child` refs are not substituted and the child paints its own resting chrome.
- **Palette cycle / theme2 resolution** applies to the section's own primitive ops as before; each child section carries its own cycle and resources.
- **Caret and playhead hoist** remain after the entire ordered subtree: after all primitives and all painted `Child` refs. They are annotations on the composite, never sections.
- **Gesture-rect ghosting** suppresses the overridden section's scene paint and re-emits its primitive ops mapped to the overriding rect; `Child` slots are skipped there (the ghost is the overridden section's own bounds, and an overridden section's children are not ghosted as part of the ring/thumb form).
- **Flatten/hit-testing** continues to walk `Section.children` in list order (primitives are anonymous and non-capturing), so section routing order is unchanged and topmost-first remains the reverse of the same section order.

### 4. Dirty-rect ingresses are unchanged

`Draw` still dirties the target section's bounds, `UpsertSection` old ∪ new bounds, `DeleteSection` the removed subtree root, and `ReorderChildren` the parent's bounds ([ADR-0097](0097-incremental-client-paint.md)). An interleaved order change crosses the seam only as `Draw` and/or `ReorderChildren`, so no new dirty source is introduced. The incremental backing-store walk is the same ordered `paint_section` walk, so `paint_delta` remains byte-identical to a fresh full `paint` for ordered and legacy forms alike.

### 5. Amendments

Append-only amendment pointers are added to [ADR-0010](0010-ui-protocol.md), [ADR-0051](0051-deployment-browser-hosted-core.md), and [ADR-0097](0097-incremental-client-paint.md). ADR-0010's prose is not rewritten: the protocol's painter's-order rule now has the ordered paint-list encoding above. ADR-0051 records that 7.9's paint-order refinement is settled here. ADR-0097 records that ordered-form `Draw` and child-slot reorder stay inside the pinned ingress list.

## Consequences

**Easier:** a section's `children` list is exact painter's order in the authoring value, the reconciler, the wire, and the compositor; a primitive can paint over a child section's subtree and a later child can paint back over it; well-ordered views and touched paths stay on the legacy form with no log or golden churn.

**Harder:** the compositor has two forms distinguished by `Child` presence rather than a separate message, and a reader must know that an ordered `Draw` must name every child section exactly once. The reconciler owns that invariant; the compositor tolerates malformed logs deterministically (out-of-range slots warn and skip).

**Follow-up work:** none created — this is the seam the downstream slideshow and scroll follow-ups consume. The interleaved acceptance tests, routing path alignment, and docs land with ADR-0311 and ADR-0312.
