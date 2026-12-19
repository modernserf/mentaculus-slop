# ADR-0057: Screen chrome's drop shadow — the driver-drawn elevation cue

- **Status**: Accepted
- **Date**: 2026-11-24

## Context

Screen-parented morphs are viewport-fixed chrome ([ADR-0055](0055-board-plane-viewport-pan.md)) — tool palettes, status bars, the inspector (T7 7.17, the first real one). Chrome floats over panning board content and should read as _above_ it, and windowing systems have always marked that with a drop shadow; the period reference does it with a hard offset shadow filled with a 50% dither (System 1–6 windows). Today chrome paints exactly like board content: flat, no elevation cue, indistinguishable from the plane it hovers over until it moves.

The constraint that shapes the design is ADR-0054 decision 3: **the machinery frame clips**. A view cannot paint outside `ui.morph.size` — a view-drawn _outset_ shadow is impossible by construction. The inset alternative (each chrome view reserves margin inside its bounds and draws the shadow behind its content) works mechanically, but it repeats the trick in every chrome view, it changes what `ui.morph.position`/`ui.morph.size` mean (content vs. bounds), and — through the frame's capture union, which catches what leaks into the morph's empty areas — it silently makes the shadow margin part of the morph's hit region.

Expressiveness is not the gap. `ui.rect` plus a 1-bit pattern fill (ADR-0002) draws a shadow today, and the glossary already carries the 50% dither (`demo.pattern.gray50`). The structural hook exists too: the driver's assembly already buckets morphs by parent — board morphs go into the plane section, screen-parented morphs become root children (`src/runtime.rs`) — so chrome-ness is database state the machinery already reads, and ADR-0054's stance is that machinery owns the frame while view code owns everything inside it. What is undecided is only **who applies the treatment uniformly**.

Forces bearing on it:

- **The machine is truth**: the shadow must be authoritative scene state — a reproducible part of the message log — not browser-local feedback (whose role is provisional gesture state, overwritten on the next render).
- **The protocol stays minimal**: no shadow primitive, no `ui.section.shadow` prop, no shadow style attribute — decoration composes from the existing primitives or it is not decoration worth having.
- **Painter's algorithm only** (question #37's expected no) and **strict capture-or-nothing routing** (ADR-0052) — whatever the mechanism is, it must stack and route correctly under those, not around them.

## Decision

1. **Screen-parented morphs get a machinery-drawn drop shadow; board morphs never do.** The shadow is chrome treatment — a property of where the morph lives (`ui.morph.parent` = the screen), applied uniformly by the driver at assembly. No per-morph opt-out in v1, no options: chrome is chrome. (When some chrome genuinely needs to differ — a full-bleed modal, a HUD — the vocabulary is a real `morph` schema attr the driver reads, not extra data, which is view-owned. That is the named reopen trigger, not a v1 feature.)

2. **The shadow is a machinery sibling section painted immediately before the morph's frame.** For each screen-parented morph the driver emits — interleaved into the root's children, ahead of the frame — a section at `ui.morph.position + (3, 3)` (the offset pinned: 3 logical pixels down and right, the classic offset; a driver constant, look-tunable without reopening this), sized `ui.morph.size`, so the shadow peeks only on the right and bottom edges. The section's sole child is one `ui.rect` filling it with the shadow style; it captures nothing. In element-tree notation, for one chrome morph at `(x, y)` sized `(w, h)`:

```
// the root's children for one chrome morph at (x, y) sized (w, h):
[
    plane
    ui.section(
        {
            ui.section.position() => ui.position(x + 3.0, y + 3.0)
            ui.section.size() => ui.size(w, h)
        },
        [
            ui.rect({
                ui.rect.position() => ui.position(0.0, 0.0)
                ui.rect.size() => ui.size(w, h)
                ui.rect.style() => ui.style.shadow()
            })
        ]
    )
    ui.section(
        {
            ui.section.position() => ui.position(x, y)
            ui.section.size() => ui.size(w, h)
        },
        [view_tree]
    )
]
```

(`ui.style.shadow()` names the shadow style entity the implementation lands; the sketch's ident is provisional.) The root's children become `[plane, shadow₁, frame₁, shadow₂, frame₂, …]`:

- **The sibling form, not an inflated frame**: inflating the frame by a shadow margin and injecting the rect draw before the view tree (draws paint before child sections, so the order would work) is mechanically cheaper but breaks three documented invariants — the frame would no longer be exactly `ui.morph.position`/`ui.morph.size`; the frame's capture-union leak would cover the shadow margin, routing clicks on it to the morph; and views could paint into the shadow area, weakening ADR-0054's containment contract. The sibling keeps every frame invariant: focus targets the unchanged frame, the envelope table's frame ids are unchanged, geometry commands move one unit, and the shadow margin stays outside the morph's hit region — clicks on the exposed shadow fall through to the plane (pan), which is correct: the shadow is not the morph.
- **Interleaving, not shadows-then-frames**: painter's order must stack overlapping chrome correctly — an upper palette's shadow paints over a lower palette's frame, each shadow directly under its own frame. Interleaved emission gives that for free; any other fixed order gets it wrong for some stacking.
- **It is an ordinary protocol scene** — sections, one rect draw, painter's order — so the compositor changes not at all, windows replay it like any other log content, and the root's clip handles overflow (a shadow past the viewport's right/bottom edge clips at the screen edge).

3. **The look is the period one: the 50% dither in a theme-resolved color.** The shadow rect fills with the 8×8 50% checkerboard `pattern` (the `demo.pattern.gray50` shape) in the theme's `color.foreground()` slot — a hard offset shadow, no alpha compositing, chunky by construction; the theme resolves at draw time, so a theme switch recolors every shadow for free (ADR-0002). The pattern and the shadow `ui.rect.style` are machinery resources the driver uploads alongside the theme (glossary entities landing with the implementation, not `demo.*` vocabulary). The dither's holes let the panning board shimmer through — authentic, not a defect. Corners are square in v1: the driver does not know a view's corner radii; a chrome-radius convention is the reopen trigger.

4. **Authoring convention: chrome views paint their frame's background.** The shadow rect extends under the frame's top-left overlap region, so wherever the view leaves unpainted, the dither shows through inside the morph bounds. A floating panel that does not paint its full frame is broken-looking anyway — palettes have backgrounds — so the convention costs chrome views nothing they were not doing (the demo chrome adjusts when this lands). A view that genuinely wants transparent chrome regions lives with the shadow behind them; the reopen triggers in decision 1 cover the honest versions.

5. **Event, focus, pan, and gesture semantics fall out unchanged.** The shadow captures nothing, so strict capture-or-nothing makes it event-transparent; routing, the grab, click-to-focus, and `SetFocus` translation are untouched. It is screen-coordinate scene state outside the plane, so it stays viewport-fixed through provisional and committed pan alike. One consequence, accepted: during a pure-local drag of chrome, the browser's provisional ghost moves but the authoritative shadow does not, and the pair snaps together at the commit re-render — which _reinforces_ the classic-Mac drag-outline gesture (window stays put, outline moves, everything lands together on release). When the `moved`/`resized` gesture machinery lands it should follow the outline form.

6. **Assembly bookkeeping: the owner mapping becomes a lookup, not arithmetic.** Interleaving breaks the envelope table's path rule (`[j, …] → screen_morphs[j−1]`). The driver built the order, so it keeps a parallel owner table — root child index → owning morph (`none` for the plane and the shadows) — built as it assembles, instead of index arithmetic. Shadow and frame rise and fall together: a failed view invocation ([ADR-0054](0054-view-runtime-morph-presentation.md) decision 7) drops both (the shadow of nothing renders nothing); re-parenting to the board drops both at the next render. Emission order is deterministic (shadows sort with the same `screen_morphs` order), so the reconciler's tree-position ids stay stable and the deltas stay small.

7. **Rejected alternatives, recorded:**

   - **View-drawn inset shadow** (each chrome view reserves margin and draws its own): works today with zero changes, but per-view boilerplate with no uniformity guarantee, `ui.morph.size` stops meaning the content, and the frame's capture union makes the margin part of the morph's hit region.
   - **Inflated frame + injected draw** (decision 2's analysis): cheaper bookkeeping, weaker contract — the frame-size invariant, the capture leak, and the paint-into-the-margin hole are each a documented invariant broken to save a lookup table.
   - **A protocol feature** (`ui.section.shadow` prop or a shadow attribute on rect styles): primitives stay minimal; every conforming renderer would implement a special case for what one offset rect composes. If anything were protocol-level it would be a style attribute — which is the view-drawn alternative with extra steps.
   - **An alpha translucent shadow** (`color.rgba(0, 0, 0, 0.25)`): smoother than the aesthetic wants, and it drags source-over alpha blending into pure decoration the dither needs nothing for.

## Consequences

**Easier:**

- Chrome reads as chrome everywhere, for free: every screen-parented morph gains the elevation cue with zero view code, and board content stays flat by construction — the screen/board distinction becomes visible, not just structural.
- The look is one resource: retuning the dither, the color slot, or the offset touches two entities and a driver constant; theme switches recolor every shadow at draw time.
- No engine, protocol, or compositor changes: the delta is driver assembly plus two uploaded resources, and the reconciler already diffs interleaved stable-order children.

**Harder:**

- One extra section per screen morph in every emission — trivial deltas, the ADR-0040 measured-need stance applies as ever.
- The owner mapping is a table the assembly maintains rather than an arithmetic rule; every future consumer of scene structure must know shadows exist between the plane and the frames.
- Shadow variation (bigger panels, modal overlays, transparent chrome) has no vocabulary — deliberate; the reopen trigger is named in decision 1.

**Follow-up work this creates:**

- Driver (`src/runtime.rs`): the interleaved emission, the owner lookup table, the two uploaded resources (the standard 50% dither pattern — promoting `demo.pattern.gray50`'s shape to `ui.*` vocabulary — and the shadow style entity).
- Driver tests: shadow presence, geometry, and ordering for screen morphs only; failure containment dropping shadow and frame together; a press on the exposed shadow margin routing to the plane.
- Demo sync: the chrome views paint their frames full-bleed; the demo BMP goldens churn — re-bless per the standing discipline.
- Doc sync (done with this ADR): browser.md's chrome bullet and the machinery-sections invariant; DESIGN.md's ADR index; the glossary's `screen` entry; WORKPLAN's row (T7 7.18).

## Amendment (2026-12-15, surface-derived geometry)

[ADR-0190](0190-surface-derived-chrome-shadows.md) amends decisions 2, 3, and 4 without rewriting them: the shadow's geometry and corner radius derive from a screen-parented view's unique `ui.rect.surface() => ok()` rect when present (translated through accumulated section offsets, mirroring the `caret_walk` precedent), and fall back to the morph frame (`ui.morph.position + (3, 3)`, `ui.morph.size`) when no surface is marked. A surface's `ui.style.corner_radius` is inherited by composing an inline shadow style from the machinery-owned `ui.style.shadow` fill/dither plus the radius; a malformed or multiple-surface marker degrades to the morph fallback with a containment diagnostic, and board-parented morphs ignore the marker silently. The 50% dither, foreground slot, 3-pixel offset, sibling-section form, capture-nothing posture, and no protocol/compositor change stand. Multiple surfaces (multiple shadows or a rect-union shadow) and clipping the casting rect to the morph frame are deferred to the shape-set-operations backlog item. The inspector's painted background now carries the marker, so its shadow follows the fixed pane and the unpainted extension band shows the screen backdrop instead of the dither ghost.

## Amendment (2026-12-19, outset ring-bounds shadow)

[ADR-0260](0260-outset-chrome-shadows.md) supersedes the 2026-12-15 ADR-0190 amendment and re-amends decisions 2–4: the shadow is a 4 px outset L outside the ring's bottom and right edges, derived from the ring bounds alone (`CHROME_SHADOW_OUTSET` independent of `RESIZE_RING_STROKE`), with the bar excluded from the silhouette and two band rects inside one capture-nothing sibling section immediately before the bar and frame. The 50% dither in the foreground slot, the sibling-section form, the capture-nothing posture, the chrome-only gate (board morphs never receive a shadow, in any mode), and no protocol/compositor/routing/focus change stand. View-declared surface geometry, `ui.rect.surface`, radius inheritance, and their containment diagnostics retire whole; the shadow never paints behind the frame interior, so unpainted view regions show the theme backdrop.
