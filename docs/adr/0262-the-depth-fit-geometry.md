# ADR-0262: The fit geometry — floor, cap, seed retirement, and the churn inventory

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

[ADR-0261](0261-the-post-commit-fit-pass.md) decided the mechanism — a post-commit in-language fit pass measuring `ui.section.extent` through `demo.inspector.fit` — and left this record the numbers: the floor, the cap, the clamp order, the seed values, the viewport stance, the shadow/ring consequences, and the golden and pinned-test churn. The live branch carries the fixed pane at 190 (the ADR-0251 grip-band shrink of ADR-0148's 208), both chrome morphs seeded 136×318 (190 + EXT 128), and both screens at 480×354.

## Decision

1. **The floor is the fixed pane alone: 190.** With no selection, no inspector clause, or a failing clause, the frame height is the fixed pane alone (the background rect's height, `size(136.0, 190.0)`); the unpainted band below the fixed pane retires by design. The clause-less selection frames exactly the ladder.

2. **The desired height is the floor plus the measured content extent, with zero bottom padding.** `raw = 190 + ui.section.extent(clause section)`. The measure is extension-local, matching the mount origin at (0, 190), so the frame's bottom edge lands on the measured content bottom.

3. **The cap is the viewport budget above the pane, with the ten-pixel margin.** `cap = ui.screen.size.height − ui.morph.position.y − 10.0`. On the demo's 480×354 viewport with the pane at y = 8, `cap = 336`, so the largest shipped section (`db.command`'s 128 extent → 318) fits and an overrun clips at the extension mount. Clamp order: `max(190, min(raw, cap))` — the floor wins in a pathological viewport whose cap lies below it.

4. **The seed sizes retire to the floor.** Both chrome morphs — `demo.morph.chrome` and `demo.morph.chrome.dark` — seed at `size(136.0, 190.0)`, the floor with no selection; the seed is a mere initial value and the post-commit pass derives the rest. EXT = 128 retires as a contract; the drop-in replacement is the cap. The demo's test fixture world (`demo.test.inspector.world`) also seeds at 136×190 and stages a 480×354 viewport so the cap arithmetic matches the demo viewport.

5. **The viewport stands; the fixed pane stands.** `ui.screen.size` stays 480×354 on both root screens; no viewport change lands in this workstream. The cap derives from the viewport and the pane position with the ten-pixel bottom margin invariant re-stated. The fixed-pane shrink remains out of scope ([`#11420cbb9e00`](../backlog/11420cbb9e00-pane-shrink-mid-slot.md)).

6. **Shadow and ring consequences are free.** [ADR-0260](0260-outset-chrome-shadows.md)'s outset L shadow is derived from the ring bounds alone (the morph's frame plus the ring stroke), and the ring is drawn from the frame geometry, so both follow a fitted height automatically in every pass; no shadow or ring arithmetic changes. The fixed-height background rect stays at 190; the extension's own card carries its panel background. The pane's resize ring and window bar remain machinery-owned, and the pan clamps remain fed by the board's extent — chrome height never feeds them.

7. **The churn inventory.** Both screen goldens (`ui.screen.root.png`, `ui.screen.root.dark.png`) re-bless for the shorter, true-fit chrome frame and its shadow/ring (the seed is the fitted height on the unselected screen, so the re-bless lands with the seed retirement). All board-carrier goldens stay byte-identical (chrome suppressed; the plane canvas is the board's extent, unaffected by chrome height). Pinned `.mnt` tests re-point: `demo.test.inspector.world`'s inspector size and screen viewport, the extension-mount test's fit execution before the mount-size assertion, and the inspector doc prose's 136×318/EXT references. Driver tests pin the real delivery path: selection change fits; an extension param write runs the pass and no-ops when the fit holds; an out-of-band transaction flipping the selected bitmap editor's subject from theme2 to mono1 shrinks the chrome from 316 (190 + 126) to 278 (190 + 88); hidden chrome still fits; the dark twin fits alongside root; a batch that does not change the fit stamps no transaction from the pass.

## Consequences

**Easier:** the frame matches its content to the logical pixel, no unpainted glass sits below the pane, and the old EXT tuning knob is replaced by a derived cap that needs no seed edit; shadow/ring geometry follows for free; the pane's fixed tier is untouched.

**Harder:** a clause's content past the cap clips (the inherited failure mode, now at the derived budget); the outer card's declared size is ignored by the measure, so a clause's decorative primitive can clip at the fitted edge; two screen goldens re-bless and the pinned extension-height arithmetic moves with the fit pass.

**Follow-up work:** the fixed-pane shrink and mid-slot question stay [`#11420cbb9e00`](../backlog/11420cbb9e00-pane-shrink-mid-slot.md); a section outgrowing the cap reopens the cap derivation, not the mechanism; undo grouping is [`#0f6ca5b1ed9e`](../backlog/0f6ca5b1ed9e-undo-effect-grouping.md).

## Doc sync landed with this record

`mnt/demo.mnt`: both chrome seeds 136×190, fixture world 136×190 with 480×354 viewport, doc prose; `src/runtime.rs`: driver tests pin the geometry; `docs/screenshots/ui.screen.root.png` and `ui.screen.root.dark.png`: re-blessed; `docs/browser.md`, `docs/stdlib.md`, `docs/DESIGN.md`, [ADR-0145](0145-the-pane-extension.md), [ADR-0148](0148-the-pane-reflow-and-the-one-number-migration.md), [ADR-0231](0231-the-display-loop-wake-and-the-ambient-read.md): sync notes; `#cfa020ef6d80` closes with no remainder beyond the named tracked items.
