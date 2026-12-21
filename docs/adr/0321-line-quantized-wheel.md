# ADR-0321: Line-quantized field feel — the field-local snap opt-in and shared line boundary

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[ADR-0279](0279-the-morph-scroll-offset.md) decision 8 re-pinned the multiline field's scroll to pixel offsets under the `floor((scroll − 3) / lh)` rule, so an odd wheel delta shows a partial line at the top; the caret-follow reveal writes a raw pixel band. A text field that wants per-line wheel snapping has no opt-in, while non-text consumers want to keep pixel wheel feel. The questions are opt-in vs standard rule, the exact pixel↔line conversion against the layout walk's `lh` and floor rule, caret-follow/driver agreement, whether `ui.input.scroll()`'s unit or the extent spacer changes, and the re-pinned tests/goldens.

## Decision

1. **Field-local opt-in prop, standard arithmetic.** A new prop `ui.section.scroll.snap` on a `ui.section.scrolling` section carries a positive float line height in logical pixels. Sections without it keep pixel wheel/scrub/drag behavior. The assembly copies the prop into wire `Scroll.snap` and the driver's target; the browser, the driver, and the pure helper use the same arithmetic. `ui.field.multiline.view` stamps `ui.section.scroll.snap() => lh` on its armed field section, so `ui.input.multiline` and every multiline consumer (including `string.editor`) opt in automatically. The outer section/preset contract is unchanged; `ui.input.scroll()` remains the pixel y-offset plumbing key and the extent spacer `(w, 6 + nlines·lh)` is unchanged.
2. **Exact conversion against the field's pads and floor rule.** The multiline content starts at `y = 3` and lines advance by `lh`; `first visible line = floor((scroll − 3) / lh)`. Line 0's boundary is 0 (keeping the 3-pixel top pad at rest) and line `k ≥ 1`'s boundary is `3 + k·lh`. The pure helper `ui.morph.scroll.line(out, offset, lh)` selects `k = floor((offset − 3) / lh + 0.5)` clamped at 0 and returns `0` for `k < 1`, else `3 + k·lh`; nonpositive offsets return 0. The driver and browser apply it to the y axis only (x stays pixel), after/before the no-slack clamp so the final offset stays in `[0, max(0, extent − viewport)]`. At the true bottom `max = (lines − rows)·lh`, the snapped boundary sits 3px past the ceiling and clamps to the exact max, so the last line remains reachable.
3. **Caret-follow agrees.** `ui.field.multiline.follow` computes its raw reveal through `ui.morph.scroll.reveal`, clamps to `[0, max]`, then snaps through `ui.morph.scroll.line` and re-clamps to the ceiling. Because reveal places the caret's line boundary (or bottom minus height whose `6`-pixel pads absorb the rounding), the snapped result still contains the caret band; a visible caret at line 0 stays at 0. Thus the edit command's caret-follow write and the driver's wheel/scrub/drag commits write boundaries of the same lattice ("two writers, one state").
4. **Non-text stays pixel; no auto-clamp changes.** The clamp law, extent walk, thumb geometry and drag arithmetic stand; thumb scrubs and content drags on a snap-opted section quantize through the same line helper because they commit to the same field state. Non-text consumers have no snap prop and keep fractional pixel offsets. Content shrink still does not auto-clamp (the owning command's reveal/retract discipline stands).
5. **Pins and goldens.** `ui.morph.scroll.line` has `.mnt` tests for 0/under-threshold/line boundaries; `ui.field.multiline.follow` re-pins its caret-visible assertions with snapped offsets; driver tests cover quantized commits and pixel non-snap sections; the existing multiline view test pins the snap prop while its offset-17 window remains a line boundary. Scroll-0 renders are identical, so all existing screenshot goldens stay byte-identical.

## Consequences

**Easier**: text fields get a line-stepped feel from one prop and one shared helper, with caret-follow and machinery commits agreeing; non-text consumers need no changes and pixel feel is preserved.

**Harder**: three mirrors of the boundary formula exist (stdlib helper, Rust runtime/compositor, JavaScript client) and must stay in step; snap pins the field to its `lh`, so a future variable line-height layout would need a richer recipe.

> Amendments by pointer: [ADR-0279](0279-the-morph-scroll-offset.md) decision 8's pixel-only wheel rule gains the opt-in line snap; [ADR-0281](0281-wheel-plumbing-and-extent.md) decision 2's wire scroll carries `snap`; [ADR-0300](0300-standard-scroll-consumer-contract.md) consumer conventions gain the snap opt-in note.
