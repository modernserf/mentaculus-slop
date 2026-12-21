# ADR-0252: The interactive delivery — mask inversion, frame press posture, and split selection timing

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

ADR-0070 decision 2 made select mode's delivery a mask: only three machinery kinds on non-palette morphs survived, and every view-bound event — clicks, pointer streams, keys, focus pairs, scroll routes — dropped. That totalness is what drove the mode handoff and the palette exemption. With the layered posture (ADR-0251), windowed morphs need to keep interactions alive: buttons must fire, fields must take the caret, sliders must arm, keys and focus must deliver. The machinery only needs to own its chrome gestures.

## Decision

1. **The delivery mask inverts.** Machinery consumes only the chrome arms: bar press (select), bar `moved` (drop pre-pass + place/mount), ring press (select) + `resized` commit, and tear press/release. Everything view-bound — clicks, pointer down/move/up streams, keys, text, focus pairs, scroll routes, slider `slid` commits, resized opt-ins on non-windowed views — delivers to the view handler as in browse. The mask's key is the layer: the windowed posture (screen layer always; board layer in select mode only) gives machinery the chrome arms; bar/ring sections themselves do not deliver view events. A bar/ring press consumes its pointerdown; its pointerup drops (the selection already happened at press). A non-windowed board morph in browse has no chrome sections and no machinery delivery arms.

2. **The frame keeps `pointer.down`; `moved` drops.** In the windowed posture the assembly gives the frame `ui.event.pointer.down` (on top of the subtree union) so a press over a click-only button or an inert view still grabs the frame — a press on empty frame area does not fall to the plane and pan. The frame does not get `ui.event.moved`: a body drag commits nothing (the dead gesture of a window whose content is not its title bar). Retiring the frame press instead is rejected because click-only views would lose presses to the plane.

3. **Selection timing splits by surface.** Window chrome selects at press: a bar or ring press executes `ui.screen.select(screen, morph)` machinery-side immediately (consuming; zero delta for the geometry commits, so a bar/ring press-release selects and moves/resizes nothing). The **body selects at release-inside**: a machinery arm on the grabber-addressed `pointer.up` (delivered unconditionally under a grab, so it works even for morphs whose views capture no click) compares the frame-local release point against the morph frame's `ui.morph.size` and, when inside, executes the same select command — except when the grabber is a bar/ring (already handled at press) or a tear-stamped section (the tear gesture owns its press; old no-select-on-tear behavior preserved). Morphs presenting a `ui.view.palette` view skip the select write on **both** arms. A body drag that releases inside the frame selects at release (the accepted wrinkle includes a text-field drag-release inside a focused field selecting its morph); a release outside does not. `ui.event.selected` keeps its pinned rubber-band meaning; the selection machinery writes `ui.screen.selected` through `ui.screen.select` with its usual no-op suppression, and the selection persists across mode switches (the ADR-0070 residual goes live and is accepted).

4. **Select-mode arming follows interactivity.** `stamp_slider_walk` runs in select mode too — sliders arm and slide in both postures (their topmost `ui.section.slider` capture wins over the frame's press). Keys and focus unmask: fields take the caret and typing works in select mode, including through mode switches. Tear stamps remain select-mode-gated for both layers. Pressed chrome works on body presses in select mode because the frame no longer opts into `moved`, so the move-drag silence does not trigger; no redesign was needed.

5. **Pinned by tests and corpus.** The old select-mode masking fixture (`view_bound_delivery_is_masked_in_select_mode`) becomes the interactivity suite: buttons fire via ADR-0127 retargeting, a field takes focus/keys, a slider slides, bar press selects at press, body release-inside selects at release (and a body drag releases dead), palette bars/rings skip select, keys/focus unmask. The `.mnt` handler-contract tests stay at the view-handler tier; the browser e2e probe exercises bar move, corner resize, body clicks, a field caret, a slider, and palette dispatch in select mode. The routing publication and differential corpus gain the bar-paired ring top-mid fall-through and the bar/ring pairing queries.

## Consequences

**Easier**: the mode stops breaking views; the palette exemption and mode handoffs delete; buttons, fields, sliders, and keys work in select mode; the machinery only owns its own chrome sections.

**Harder**: selection is split across two timings (press for chrome, release for body) and the runtime must distinguish bar/ring/tear sections from frame/view sections; a body press now emits view-bound pointer events in select mode and then writes selection on pointerup (two transactions if the view also commits on click); touch-to-drag on a field's inside now selects its morph as an accepted wrinkle.

**Follow-up work**: visual selection timing is not redesigned; `ui.event.selected` rubber-band multi-select remains in [#1014f622dab4](../backlog/1014f622dab4-morph-view-editing.md).

**Amended 2026-12-21 (ADR-0314)**: see [ADR-0314](0314-marquee-mode-and-shift.md) — both select arms (chrome press and body release-inside) gain the gesture-time shift toggle (`ui.screen.select.toggle` vs replace), carried as internal modifier context on the routed event envelope while delivered view event shapes stay unchanged. `ui.event.selected` now has its customer: the marquee band release, expanded by the driver through the assembled frame walk into one replace/shift-extend selection commit.

**Amended 2026-12-21 (ADR-0315)**: a non-shift bar press on a morph already in a multi-member selection preserves the set through the drag (so `ui.selection.move` moves the co-members), and the bar's zero-delta non-shift click collapses the set to that morph.

> **Amendment (2026-12-21, scroll-experience):** the scroll thumb extends the chrome press-select arm to a machinery sibling outside the frame (ADR-0317); modifier/middle-button content drags are intercepted before press routing and never enter view delivery, while ordinary primary drags still deliver to views (ADR-0318); an explicit view capture of `ui.event.scrolled` on an armed section receives the proposed offset verbatim through ordinary view delivery (ADR-0319).
