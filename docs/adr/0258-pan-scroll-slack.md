# ADR-0258: Pan scroll slack — half a viewport of reachable board past the content

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0055 derives a board's extent as the pure bounding box over its morphs' `ui.morph.position + ui.morph.size` and clamps pan to `[0, max(0, extent − viewport)]`; ADR-0104 gives an embed the same law over its frame interior. That makes the furthest morph's right/bottom edge the pan ceiling, so the region past the content is unreachable and edge-hugging content can never be brought toward the viewport center — the far corner only ever sits at the viewport's far edge.

The forces: `presented_extent` must stay the pure content bounding box (ADR-0055 decision 3 — boards carry no stored geometry, and the assembly must read the true extent); the clamp law must remain one arithmetic shared by the machine and the browser's pre-clamp; the select-mode resize-ring pad (ADR-0074/0250) must remain additive; and the screenshot board carriers must not acquire blank slack canvas.

## Decision

1. **The interactive consumers add half a viewport per axis.** At the board plane paint and in `pan_screen`, the painted plane is `(extent.w + viewport.w / 2, extent.h + viewport.h / 2)` before the additive select-mode ring stroke, and the pan clamp's ceiling is `max(0, (extent + viewport / 2) − viewport)` per axis — equivalently `max(0, extent − viewport / 2)`. At max pan a dimension whose extent exceeds the viewport puts its furthest content edge at viewport center: the reachable board past the content is always half a screen, proportional to the viewport by construction. The `max(0, …)` floor stands, so an empty board — and any dimension whose padded plane still fits the viewport — clamps to 0.

2. **Embeds get the same slack from their interior.** The embed plane paint and `pan_embed` use the same formula with the frame's interior replacing the screen viewport: the nested plane is `(extent.w + interior.w / 2, extent.h + interior.h / 2)` plus the additive select-mode ring stroke, and the clamp ceiling is `max(0, (extent + interior / 2) − interior)` per axis, where the interior is `ui.morph.size` inset by `EMBED_BORDER` on every side (floored at 1, the existing `pan_embed` arithmetic).

3. **`presented_extent` stays pure, and the client pre-clamp follows for free.** `presented_extent` remains the bounding box; the golden path keeps transacting the true extent as `ui.screen.size` in `render_board`. The browser's `clampTarget` reads the plane section's scene size and the embed's frame interior, so it agrees with the machine without a second constant or client change.

4. **The golden path gates the slack off.** The board carrier paints at the plane section's size rather than the root's, so an ungated pad would change every board golden's canvas dimensions (not a byte-identical no-op). The driver therefore carries `scroll_slack` (on by default; `set_scroll_slack(false)` on the board-carrier path in `render_board`), and the assembly threads it through `AssemblyCtx` so both base and nested planes omit the slack on that path. Screen carriers keep the slack: the root clips the extended plane to the stored viewport, so the two screen goldens stay byte-identical. The interactive path keeps the slack on all four consumers.

5. **Tests and e2e assertions.** The far-marker pan test re-pins to the padded ceiling — fixture extent `(410, 410)` over the `480×354` viewport clamps to `(170, 233)` (extent plus half viewport minus viewport), and select mode adds the ring stroke to both (`(174, 237)`). The select-mode pad test asserts the plane size and clamp agree. The embed scroll test re-pins to its interior slack — extent `(550, 400)` over the `158×118` interior clamps to `(471, 341)`, and after the content shrinks to `(410, 310)` clamps to `(331, 251)`. The browser scroll probes' pan-amount assertions are updated for the wider reachable range (the windowed-select probe no longer wheels to the ceiling, which would park the colors link above the viewport under the new slack).

6. **Amendment.** ADR-0055 is amended by this record: decision 5's clamp ceiling gains the half-viewport slack for the interactive pan path, and decision 4's plane size gains the same slack (the derivation stays the pure bounding box). `docs/browser.md`'s pan, embed, and board-extent paragraphs are synced.

## Consequences

**Easier**: edge-hugging content can be centered; the slack is proportional to the viewport and interior with no stored state; there is one clamp formula at two levels, and the browser pre-clamp continues to mirror it by reading the scene.

**Harder**: the plane section's size is no longer the content extent — consumers reading it for layout or pre-clamp must know it includes the slack (the golden board path is the one place that needs the true extent, now gated explicitly); panning a board whose extent is just over the viewport allows a half-viewport overscroll, which is the intended feel but changes the far-edge travel in e2e probes.

**Follow-up work**: inner-scrolling regions remain [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md); pan physics beyond the clamp (momentum, elastic overscroll) stays out of scope and unqueued. No new backlog item is minted.
