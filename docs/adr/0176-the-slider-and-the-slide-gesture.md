# ADR-0176: The slider and the slide gesture — a `range()` domain, a prop-armed pure-local drag, and `ui.event.slid`

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

The component vocabulary covers buttons ([ADR-0102](0102-button-presets.md), [ADR-0147](0147-the-cell-preset.md)) and one-line text inputs ([ADR-0103](0103-input-presets.md)); there is no control that points at a number in a bounded domain. The color editor needs one per channel, and the obvious implementation — a `pointer.move` capture committing per move — is exactly the shape [ADR-0061](0061-pure-local-move-gesture.md) retired for the morph drag: two log frames per mousemove, a re-render and delta broadcast per event, a handler reading scene-lagged coordinates, and a thumb trailing the cursor by one round trip. A no-commit middle tier is worse: with no commit there is no re-render, so the thumb would freeze until release.

The domain question is older: [ADR-0017](0017-range-values-and-goals.md)'s `range` is an **integer** enumeration (`range.to(min, max)`, half-open, no step), while the alpha channel is a float in 0.0–1.0. Does the slider use the range value, and does the float case force a stepped float range type?

## Decision

**The domain is a `range()` value; the value is an int member; the gesture is pure-local and prop-armed.**

1. **The domain rides the component as a range value.** `ui.slider`'s params carry `ui.slider.range() => range.to(min, max)`; the emitted value is an int in `[min, max)`. The track's arithmetic reads the two bounds only — `min` the first member, `max - 1` the last. No new value type is introduced, and `range`'s predicate reading (`range(v, domain)`) is the membership/clamp test.

2. **No stepped float range type.** A float domain would be a second `range` member with a step slot, and nothing needs one. The only float channel in sight (alpha) is exactly representable as an int position over 0..100 with a divide at the write — and it yields _exact_ decimals: 37/100 is the same double as the literal `0.37`, while an accumulated float step is not. Promotion is deferred with the trigger named in the consequences: the first consumer whose domain is not integer-quantizable (a continuous zoom, a time scrubber) and which must carry the domain as a value rather than as params.

3. **The component contract.** `ui.slider` is one component, not a preset family: it takes the signature `[sec, params, value]`, keyed by `ui.slider.position()` (point, required), `ui.slider.width()` (float, required), `ui.slider.range()` (range, optional), and `ui.slider.tag()` (string, optional). The band is 20 logical pixels, the height `ui.input.body()` sits at. The chrome is its own style entities (`ui.slider.style`, `.style.disabled`, `ui.slider.track.style`, `ui.slider.thumb.style`), restyled by editing the entity. Disabled is **absent `ui.slider.range()`**: no `ui.section.slider` prop, no gesture, and the view paints `ui.slider.style.disabled` — a captureless band, event-transparent exactly as a captureless button is. The family is minted when a second variant appears.

4. **The mapping is one walk, named.** `ui.slider.thumb_x(range, value, width, x)` binds the thumb's left edge in the slider's local coordinates: the value's linear place over the travel (the band's width minus the 8-pixel thumb, `SLIDER_THUMB_W`). The last member sits at the track's end; a single-member domain (`max - 1 = min`) pins the thumb at the start; an out-of-domain value clamps to the nearest member. The compositor runs the inverse (`slider_value`), reading the thumb's scene rect at the press. The thumb is the section's **first child section** — the carrier's structural rule, forced by primitives-before-sections — and the component emits a track rect plus a thumb section whose sole rect op the existing gesture-rect override re-emits at the ghost rect.

5. **The prop, the arming, and the browse-mode gate.** The enabled band stamps `ui.section.slider` carrying the range; the assembly arms a slider-stamped section for `pointer.down` in **browse mode only** (the prop-armed spelling, not a capture set authored by the view). In select mode the tree is untouched: the frame's press selects and moves as always, and the slider stays event-transparent. A section carrying both a drag stamp and a slider stamp is possible in neither mode by construction — the drag stamp is armed in select mode, the slider stamp in browse — and the props are otherwise independent, the assembly's mode the gate.

6. **The gesture.** At the press the compositor reads the domain from the wire (`Section.slider`, the decoded bounds), finds the thumb, reads its current value from its scene rect, jumps it to the pointer (the pointer is the thumb's centre), and sets the gesture rect. Every move recomputes the thumb's left edge and sets the rect again — no event is delivered, so nothing per move can reach the log, and the client only repaints the compositor's ghost (it owns no arithmetic, a deliberate simplification of the mirrored posture that the in-language walk and its Rust inverse already pin). At the release one `ui.event.slid(value, tag)` commits iff the released value differs from the value the thumb showed at the press — the zero-delta rule of ADR-0061/0074 — addressed to the grabber with the section's tag. No move commit, no click commit.

7. **The event and the amendments.** `ui.event.slid` is per-arity: `ui.event.slid(value)` and the tagged `ui.event.slid(value, tag)`, the click's shape ([ADR-0126](0126-section-tags.md)). `ui.section.slider` is the prop; `ui.section.tag` gains its second machinery reader (the slide commit), nothing else changing. The pure-local tier's roster gains its fourth consumer ([ADR-0052](0052-capture-set-event-vocabulary.md), [ADR-0061](0061-pure-local-move-gesture.md), [ADR-0074](0074-pure-local-resize-gesture.md)), and the drag map's props are now three independent stamps.

## Consequences

- Floats still work through the alpha position; the temptation to mint a float range returns whenever a continuous domain appears. The reopen trigger is explicit: a consumer whose domain is not integer-quantizable and which must carry the domain as a value rather than as params.
- The thumb's arithmetic lives in two places by design — the in-language walk and the compositor's inverse — and the 8-pixel thumb width is a machinery constant the language mirrors. A test pins both ends (the component's thumb positions, the compositor's press-jump and release values).
- The client carries no third copy of the arithmetic; it marks the drag active so the ghost survives until the commit's batch, then clears the gesture rect. The ADR-0061/0074 mirroring posture is reduced to a repaint.
- A disabled slider paints its tag on a captureless band; nothing slides it. Whether the roster grows a second variant (a stepped or inverted band) is a future decision, not a placeholder.
