# ADR-0090: Quantized corner rounding — the logical-grid staircase, hand-tuned profiles reserved

- **Status**: Accepted
- **Date**: 2026-12-06

## Context

`ui.style.corner_radius` was rendered with an analytic ellipse test (`dx² + dy² ≤ 1` in normalized corner coordinates) evaluated at **device**-pixel centers: correct curve, but the corner refined as the device scale grew — at 2:1 and 4:1 the rounded corners came through smooth, reading anti-aliased-adjacent in an aesthetic whose every other rule (pixel-center sampling, swept-pen lines, patterns, text) is defined on the _logical_ pixel grid and reproduces as exact k× expansions across zoom. A retrofantastical corner should be a chunky glyph, like everything else the raster contract draws — and the golden suite's k×-expansion covariance, which text already satisfies by construction, held for rounded shapes only coincidentally at integer-aligned positions.

The fork:

- **Keep the analytic curve** — smooth corners at high zoom, at odds with the aesthetic; covariance false.
- **Derived quantization** — sample the same ellipse at logical-cell resolution: the staircase is a function of the shape, zoom replays it at k× size. Free, deterministic, but the profile at any given radius is whatever the arithmetic lands on.
- **Hand-tuned per-radius tables** — the QuickDraw `RoundRect` precedent: the Mac ROM carried authored per-row inset tables, tuned by eye at 1-bit because the sampled ellipse read wrong (pinched or clipped) at small radii. Authored quality at every radius, but tables want whole square radii and per-radius curation — an authored-artifact posture like the bitmap fonts, and a bigger commitment than the first landing deserved.

The derived quantization was implemented and landed (the `pixelate roundrects` change): corner quadrants sample the ellipse at the center of the enclosing _logical_ cell, the cell lattice anchored at the shape's own corner apex (a fractional origin translates the whole corner glyph rather than re-sampling the curve); edges and the core box stay continuous; the stroke's inner radius shrinks by the stroke width as before. Integer-aligned 1:1 renderings are byte-identical to the analytic rule (cell-center sampling is the identity there); scale-k renderings of rounded shapes are now exact k× expansions of scale 1.

Then the empirical check: the demo's buttons (r = 6 → per-row insets [4, 2, 1, 1, 0, 0]) read right, but **most derived profiles read wrong** — cell-center arithmetic at other radii lands on awkward staircases (ragged 1-pixel tails, deep first-row cuts that don't ease off). This matches the historical record: the sampled ellipse is not authored quality at every radius, which is exactly why QuickDraw tuned tables by hand.

## Decision

1. **Derived quantization is the default corner rule**, as landed: the ellipse sampled per logical cell, apex-anchored, pinned in the raster contract (`inside_rounded` in `src/render/raster.rs` and its module docs) and by raster tests for the staircase profile (r = 4 and r = 6), the k×-expansion covariance, and the apex-anchored fractional-origin behavior.

2. **The corner look is a rendering decision, not style data.** `ui.style.corner_radius` keeps its `[rx, ry]` float semantics (elliptical intent) — the quantization lives entirely in the paint contract, so tuning the look never touches vocabulary, scenes, or the log.

3. **Hand-tuned per-radius profiles are the named future extension.** The seam is `inside_rounded`'s per-sample predicate: a profile table keyed by whole square radius (`radius → &[u32]` row insets, elliptical corners keeping the derived rule) can replace the derived profile radius-by-radius, chosen by eyeballing goldens, without changing the paint interface or any scene. **Not scheduled** — the trigger is a radius a view or the demo actually uses reading wrong, at which point the offending radius is tuned like a font glyph (the middle path from the design discussion: derived-by-default, override-when-wrong).

## Consequences

- **Easier**: zoom-stable chunky corners — the staircase is a property of the shape, the k×-expansion contract now covers rounded fills and strokes, and the raster unit tests pin the actual profiles the UI shows. One choke point; the hot path loses nothing (cell-center sampling replaces per-sample curve evaluation in corner quadrants only).
- **Harder / deferred**: most derived profiles are unaudited and some read wrong (observed in the demo sweep — buttons sit on a good radius, most others don't). The fix is deliberately deferred: hand-tuned tables want whole square radii and per-radius curation, and until a specific radius hurts, curation is speculative work.
- **Follow-up work created**: the per-radius override table when triggered (decision 3); no glossary change needed now — `ui.style.corner_radius`'s doc describes the _style data_ (elliptical intent), and the quantized rendering is the raster contract's business (its module docs and the `ui.rect` glossary neighborhood carry it). The Aesthetic open question (DESIGN.md row #14) narrows to its remaining un-decided scope — the corner-rounding half is this ADR.
