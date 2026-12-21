# ADR-0251: The layered posture — select mode as the board tool, screen chrome always windowed

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

Select mode was total: every non-palette morph was machinery-managed, view-bound delivery was masked, and editing a morph meant leaving interactivity at the layer boundary. The modal create handoff existed because a freshly mounted screen editor was untypeable until browse returned. Meanwhile screen-parented chrome (the inspector/palette) was treated specially through the `ui.view.palette` exemption — the most patched rule in the interaction story.

The charter's structural insight: the screen layer **is** the always-editable surface (pickup/copy mount there, and it is viewport-fixed chrome), while board content needs a tool to become windowed. Splitting the posture by layer lets select mode narrow to a board tool and makes screen chrome always windowed.

## Decision

1. **Two postures, keyed by layer.** `is_screen_layer` is read from `ui.morph.parent` equalling the presenting screen. The **windowed posture** — bar, gapped ring, interactive body with frame `pointer.down` only, machinery select/move/resize, read-only label — applies to screen-parented morphs in **every** mode, and to board morphs in **select** mode only. Board morphs in browse keep their previous behavior: no bar/ring/frame opts, view-bound delivery, no machinery editing. The posture resets at embed splices: a screen window embedding a board presents that board's morphs in board posture (windowed only in select mode), exactly as select mode already recursed sub-frames. The assembly context carries a per-level `windowed` flag (base plane = `select_mode`, chrome = `true`, embed sub-boards = `select_mode`).

2. **Select mode narrows to the board tool.** `ui.screen.mode` keeps its datum and `ui.screen.mode.browse()` / `.select()` values, and the palette's toggle rows keep their painted labels and tags; the meaning of `select` is narrowed to the board layer's editing tool. Chrome is unaffected by mode switches and by the spring chord (ADR-0084 amendment): the spring still writes the mode for the board layer's duration, but screen morphs stay windowed while it is held and are unaffected by it. Tear stamps remain select-mode-gated for both layers (tearing is an editing gesture); slider arming follows interactivity — `stamp_slider_walk` runs in every mode alongside the tear stamps.

3. **The `ui.view.palette` press/dispatch exemption retires.** The palette is a screen window like any other: it gets a bar, ring, label, and machinery move/resize. The marker's only remaining job is **selection skip**: morphs presenting a `ui.view.palette` view skip the machinery select write on both arms (bar/ring press and body release-inside), so the palette never selects itself. The assembly/delivery exemption branches and `repair_palette`'s load-bearing rationale die; boot repair stays as harmless legacy vocabulary.

4. **The views shrink.** The inspector/palette's hand-rolled `demo.style.grip` band retires; its content shifts up by the band's 18px and its fixed pane, extension mount origin, and seed frame height shrink by 18 (208→190, 336→318). `demo.style.grip` remains only as a demo style entity in the style gallery. The machinery bar replaces the grip on every windowed morph.

5. **The create/selection handoff simplifies.** The selection handoff of creates survives (the new morph is selected on the screen). The mode retraction dies everywhere it was carried for un-typeability: `ui.morph.create`'s screen branch and `ui.picker.mount`'s mode retraction, and the demo-level copies in form/editor/history/palette/slideshow constructors. Screen-mounted editors are typeable in every mode, so no create, mount, or open command retracts `ui.screen.mode`.

6. **Layers still no view cooperation.** No view reads the mode or the posture; the machinery assembly/delivery remains the only reader of database state. The spring owns the mode instance it opens, exactly as before; its hold marker now means the board tool instance it opened.

## Consequences

**Easier**: chrome (palette, inspector, screen-mounted remote) is always interactive and always movable/resizable; the palette marker shrinks to one rule ("never selects itself"); select mode is conceptually the board tool, not a global freezing posture; the create handoff and its tests simplify; embedded boards naturally present in board posture.

**Harder**: the posture is layer-keyed, so assembly must thread the layer through planes and reset at embed splices; screen chrome gains bar/ring paint and labels in browse (the screen goldens change); the palette still needs its one selection-skip marker.

**Amendments**: ADR-0070 decisions 2, 3, 8 (mode keying/screen posture, selection timing, palette exemption); ADR-0074 scope (chrome always rings; board rings select-only); ADR-0082/ADR-0180 handoff (selection survives, mode retraction deletes); ADR-0084 (spring arms the board layer only); ADR-0085's "mode survives as the machinery's contract" line; ADR-0083 decision 4's no-ring-in-browse now applies to the board only (screen chrome rings in browse); the `ui.view.palette` glossary entry and `ui.screen.mode` entries.

**Amended 2026-12-21 (ADR-0314)**: see [ADR-0314](0314-marquee-mode-and-shift.md) — `ui.screen.mode.marquee()` is the third board tool and carries the same layered posture as select (board layer windowed, screen chrome always windowed); its only divergence is that empty-plane press begins a selection band instead of panning. The spring chord remains select-only.
