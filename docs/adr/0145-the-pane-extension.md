# ADR-0145: The pane extension — the tall morph, the short background, and the budget

- **Status**: Accepted
- **Date**: 2026-12-11

## Context

[ADR-0144](0144-the-view-inspector-clause.md) gave a view's inspector clause extension-local coordinates and left this record the geometry: where the section mounts, how much room it gets, and what the pane's fixed geometry becomes. The fixed pane is [ADR-0083](0083-inspector-ladder-pane.md)'s ladder — frame 136×262 at (336, 8), every tier at a pinned y — amended by [ADR-0085](0085-mode-free-palette.md)'s mode-free activeness. [ADR-0054](0054-view-runtime-morph-presentation.md) decision 3 clips a view to `ui.morph.size`, so an appended section is only paintable if the chrome morph is taller than the fixed pane — and the demo's viewport is 480×280 with the pane's bottom edge at y 270, leaving ten logical pixels of margin below it, so "taller" alone paints into nothing: the viewport is scene state (`ui.screen.size`) and clips at its own edge.

The triage fixed the shape — appended below, not a slot in the middle — because of the migration: when the base inspector eventually sheds its filler lines (the redesign slice), a mid-slot design would re-plumb every y-coordinate in the pane and in every pinned test, while an appended section already sits at whatever the fixed bottom edge is; the redesign changes one number. The triage also fixed the extension's proportion — the morph is tall, the painted background is not — and left this record the numbers and the amendments.

## Decision

**The fixed pane keeps every coordinate; the chrome morph grows once at seed time by a fixed-and-generous extension EXT = 128; the pane's background stays at the fixed height so the unpainted band shows [ADR-0057](0057-screen-chrome-drop-shadow.md)'s dither; and the viewport grows by the same EXT so the band is on the glass.**

1. **Append below, one mount section.** The pane's render wraps the view's section list in one section at (0, 262) sized (`w`, `h` − 262) — the mount's height is whatever the seed granted below the fixed pane, read off the morph's own size rather than restated — and appends it after the fixed tier's sections. The mount clips: a clause that overruns its budget paints only what fits. The fixed pane height is the constant 262.0 the pane's render and handle already carry in every band; the mount origin is that constant, stated in one place (the render's mount) and mirrored in one place (the handle's extension-band focus test and the walk's point translation).

2. **EXT = 128, the budget.** Tall enough for the largest section any view ships in this workstream — the `db.command` editor's 112 logical pixels of captions, field band, and three picker rows ([ADR-0146](0146-the-db-command-editor.md)) — plus 16 of slack. The contract states the budget; the failure mode to design against is a future section under-fitting it, and the cost of being wrong is the clip (the dither band shows where the section gave up), not a crash. Raising EXT later is one seed write and the migration-freedom argument's whole point.

3. **The tall morph, the short background, the dither band.** The seed grows both chrome morphs — `demo.morph.chrome` and its dark-golden twin `demo.morph.chrome.dark` — to `size(136, 390)`; the pane's background rect stays at the fixed height (262), so the band below it is unpainted and [ADR-0057](0057-screen-chrome-drop-shadow.md)'s 50% dither shows through — decision 4's explicit allowance ("a view that genuinely wants transparent chrome regions lives with the shadow behind them") finding its first customer, accepted knowingly until the redesign. No selection, or a selection whose view carries no clause, leaves the band as the dither ghost: it reads as room, not a hole. No resize machinery exists in this record — nothing writes the height at runtime; the height-mechanism question (stamped resize at every write point, whose select-gesture staleness the triage found disqualifying) is the redesign slice's, and this record neither decides it nor forecloses it.

4. **The viewport grows with the pane.** `ui.screen.size` on both root screens moves 480×280 → 480×408, keeping [ADR-0083](0083-inspector-ladder-pane.md)'s stated ten-logical-pixel bottom margin below the grown chrome. This is the ADR-0083 amendment the triage named: the fixed geometry grows once — the frame by EXT, the viewport by the same EXT, the margin unchanged — and every pinned pane coordinate (the toggle row, the nav tier, the presentation bands, the action rows) keeps its y. The board-carrier goldens do not churn (their canvas is the board plane's derived extent with the chrome suppressed); the two screen goldens (`ui.screen.root.png`, `ui.screen.root.dark.png`) re-bless — the chrome paints in both, the light one gaining the dither band, the dark one the same in the dark theme.

5. **Extension-local events close the loop.** The pane's walk ([ADR-0144](0144-the-view-inspector-clause.md) decision 3) translates every point payload it hands the view's handle from frame-local to extension-local — the mount's origin, the one number, subtracted — so the clause author who never hard-coded the pane's height in paint never reads it in code either. Frame-local delivery ([ADR-0111](0111-delivered-event-coordinate-space.md)) is unchanged; clicks in the extension are frame-local within the grown frame, the capture union covers them, and routing, grab, and the click retarget work untouched.

## Consequences

**Easier**: the migration freedom is banked — the redesign that shrinks the fixed pane changes the mount origin, the focus test, and the seed writes, and touches no view clause; the budget is one number with a stated value; the dither band costs nothing and is already themed.

**Harder**: the demo's canvas grows for the first time since the viewport was pinned (480×280 appeared in driver-test arithmetic — the pan clamp's `extent − size` pins move), and the two screen goldens re-bless; the ungrown chrome morphs in old stored logs clip their extension at the old frame (the mount's `h` − 262 reads zero — defined, invisible, harmless).

**Follow-up work**: the redesign slice owns the fixed-pane shrink, the resize machinery, and the mid-slot question it reopens; a section that outgrows EXT reopens the value, not the mechanism.

## Amendment (2026-12-15, the surface-derived shadow)

[ADR-0190](0190-surface-derived-chrome-shadows.md) amends decision 3's visible consequence: the inspector's fixed-height background rect carries the `ui.rect.surface() => ok()` marker, so the chrome shadow follows the painted `136×208` pane rather than the tall `136×336` morph frame. The unpainted extension band below the fixed pane therefore no longer shows ADR-0057's 50% dither ghost — it shows the screen's themed backdrop, and the band still reads as room for a selection whose view carries no `ui.view.inspector` clause. The fixed pane height (208), the extension origin (0, 208), EXT (128), the seed size, the viewport, and the extension-local coordinate contract are unchanged; only the shadow's geometry source and the two screen goldens' band pixels change.

## Amendment (2026-12-19, the outset shadow)

[ADR-0260](0260-outset-chrome-shadows.md) supersedes the surface-derived shadow amendment above: the `ui.rect.surface` marker retires from `demo.inspector` and the standard library, and the chrome shadow is a 4 px outset L outside the ring's bottom and right edges that never paints behind the frame interior. The unpainted extension band still shows the screen's themed backdrop (with no 3 px surface-shadow stripe), and the fixed pane height, extension origin, EXT, seed size, viewport, and extension-local coordinate contract are unchanged; only the shadow geometry and the two screen goldens' chrome pixels change.
