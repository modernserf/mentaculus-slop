# ADR-0056: Proportional bitmap faces — the compiled face set and the published metrics

- **Status**: Accepted
- **Date**: 2026-11-23

## Context

The harness shipped exactly one typeface: the public-domain 8×8 monospace cell (`font_data.rs`), whose metric contract is trivially uniform — every grapheme advances a full cell, `font_size` selects an integer zoom of the 8px cell, and the metrics resource publishes that one number. ADR-0010 always anticipated more: "Mentaculus uploads font metrics for the **small fixed font set**", and `font.rs`'s own doc named the bundled cell "provisional". The first drawn typeface now exists — Headline, authored in Bits'n'Picas and checked in as `src/render/Headline bitmap font.kbitx` — and it is _proportional_ (advances 2–13px at 1×, real ascender/descent zones). The app should set in it.

That forces the fork the cell face postponed:

- **Metric model.** Keep the uniform cell (and squeeze the proportional face into monospace cells, wasting its craftsmanship), or generalize the published contract to per-glyph advances. The wrap rule (ADR-0010 decision 3) is stated entirely in terms of `measure`, so the generalization point is the metrics resource, not the wrap rule.
- **Font source format.** Drawn fonts need a round-trip from an editor into the renderer: Bits'n'Picas's native `.kbitx` (XML; glyphs base64-encoded as LEB128 dimensions plus run-length rows), an interchange format (BDF loses `lineGap`), or outline fonts (TTF) rendered by a shaping stack.
- **Size semantics.** What `font_size` means per face, and how it selects crisp scaling.
- **Face naming.** `ui.style.font_face` values were "whatever the harness publishes — the bundled 8×8 bitmap font is the only one"; the glossary's `ui.style.font_face` entry explicitly left the naming scheme undecided.

Constraints that bear on the fork: the renderer is bit-deterministic (emit.rs churn discipline — "a diff always means a real change"), so outline rendering with platform hinting is disqualified for the harness path; the metric-conformance goldens (`src/render/golden.rs`, 7.6) pin the cell face's bytes and must keep meaning what they mean; and the protocol's invariant — view-computed layout matches browser painting without renderer round-trips — means whatever metrics the face implies must be _published data_, locally available to view code.

## Decision

### 1. A face is a proportional bitmap font; per-glyph advances are the published metric

A face compiles to: glyphs keyed by `char`, each with a **per-glyph advance**, a **left bearing** (x offset from the pen), and a **baseline offset** (the bitmap's top, in pixels above the baseline — Bits'n'Picas's own glyph `y`); plus face-level **ascent**, **descent**, **line gap**, and (as data, for views) x-height and cap-height. The metrics resource ([`FontMetrics`]) publishes the face summary — ascent, descent, line height — together with the face's advance table; `measure` sums advances over grapheme clusters, taking each cluster's **base char's** glyph (the combining-sequence rule, unchanged). Unknown `font_face` names resolve to **headline**, the app face: layout stays deterministic on any style, and app code that omits a face name gets the app face.

The blank-grapheme rule generalizes instead of changing: a grapheme without a glyph paints no ink and advances the face's **blank advance** — the space glyph's advance (8 for the cell face's full cell, 7 for Headline at 1×). The old contract's "blank cell at full advance" is the cell face's instance of it.

The wrap rule is untouched: greedy, break on spaces, `≤` boundary — every clause already phrased over `measure`, which now carries the per-glyph truth. Word width, line fit, and underlines inherit proportional widths with no rule edits.

### 2. `font_size` selects an integer zoom of the face's native line height

One rule for all faces: `k = round(font_size / native).max(1)`, where **native** is the face's line height at 1× — `ascent + descent + line gap` (Bits'n'Picas's own line-height convention; 8 for the cell face, 16 for Headline). Half rounds away from zero, as today. All paint geometry is integer: baseline = snapped origin + `ascent·k`, ink offsets multiply by `k`, advances accumulate in font pixels — so every glyph lands on whole device pixels at every scale, and the per-scale snap contract (7.6) is unchanged.

### 3. Faces are compiled at build time from checked-in sources; the editing format is `.kbitx`

The face set ships in the binary, compiled by `build.rs` from checked-in sources — no runtime font loading, no serialization seam:

- **Headline** (the app face) compiles from `src/render/Headline bitmap font.kbitx` — the Bits'n'Picas editing format itself, checked in as the source of truth. `build.rs` decodes it (XML attributes; glyph data is base64 → LEB128 dimensions → run-length-coded 1-bit rows) and regenerates the face on every rebuild, so a font iteration is: edit in Bits'n'Picas, save, build, review, re-bless. Glyphs wider than 32 pixels are rejected at build (the row-word representation's cap) with a pointed error.
- **Harness** (the metric-trivial reference face) stays the public-domain 8×8 cell, regenerated once into the same face shape as the Headline compile. The metric-conformance fixtures keep riding it: its numbers are unchanged, so the existing goldens keep pinning the _same_ bytes while the contract underneath them generalizes.
- BDF was considered as the interchange (plain-text hex rows; Bits'n'Picas exports `FONT_ASCENT`/`X_HEIGHT`/`CAP_HEIGHT` but not `lineGap`) and rejected: the native `.kbitx` round-trip is already decoded, lossless, and one file. TTF/outline rendering is rejected for the harness path on determinism grounds (decision-context above); a future browser-side outline binding would be a separate face kind, not a change to this contract.

### 4. The app sets in Headline

The demo scene (`demo.style.body`) and the doc view's role styles (`ui.doc.style.body/heading/code/link`) move to `font_face("headline")` — body roles at 16 (1×), headings at 32 (2×); code and links keep the tone-slot distinction (the face has no bold/italic; em/strong stay identity-styled, `ui.doc.view`'s stance). Engine-side layout constants (`ui.doc.view`'s DOC_*) are re-derived from the published metrics instead of hardcoded cell numbers — block gaps and indents in body-line multiples, the link underline at the baseline row, run wrapping measuring advances. Style-entity shadow defaults (reconcile) follow the app face.

### 5. The contract fixtures gain a proportional member

The 7.6 suite keeps its four harness fixtures (byte-stable) and gains **`metrics-proportional`**: Headline text wrapped and boxed through the published functions, so the per-glyph contract carries bytes the same way the cell contract does. The covariance assertions (painted ink = published rendering; ink inside the measured rect; k× expansion) extend to the proportional face.

## Consequences

**Easier:**

- Real typography in the app, with layout determinism intact — measurement is still local sums over published data, wrap still the greedy rule, painting still integer.
- Font iteration has a closed loop: Bits'n'Picas → `.kbitx` → build → review → `render-demo --bless`. No export step, no intermediate format to keep in sync.
- The cell face's role is honest: metric-trivial reference face for contract fixtures, not the app's typeface.

**Harder:**

- The metrics resource is per-face with an advance table — view code measures per glyph rather than per cell; anything that hardcoded `advance = cell` (fixtures' arithmetic, doc-view constants, reconcile defaults) had to be re-derived through the published functions.
- App goldens churn with every font iteration (the manifest screenshots and the proportional fixture re-bless per Headline export); the bless discipline absorbs it, but review is owed each time.
- Glyph width is capped at 32 pixels by the row representation; a wider face needs a deliberate representation bump, not a silent one.

**Follow-up work:**

- Headline's first export drew caps to `lineAscent` with uneven descenders; the corrected proportions (caps at `capHeight`, consistent descenders) are the author's next iteration — the compile pipeline re-derives every metric, so no code rides on the current numbers.
- `font_style` flags (DESIGN.md #23) remain open; no face ships a bold/italic yet.
- A second display size or a UI/mono pairing joins as another compiled face — the set, not the model, is what grows.
