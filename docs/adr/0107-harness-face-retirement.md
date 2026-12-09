# ADR-0107: The harness face retires — the last monospace cell, the metrics byte-goldens with it, and the stopgaps onto the measured walks

- **Status**: Accepted
- **Date**: 2026-12-08

## Context

The harness shipped exactly one typeface: the public-domain 8×8 monospace cell (`font_harness.rs`), metric-trivial by design so ADR-0010's published-metrics contract had a deterministic probe target. Since then every dependency has outgrown it:

- **The faces are real.** ADR-0056 added the proportional Headline face; ADR-0078 made faces database content; ADR-0069 paired body/headline. The uniform cell is no longer the app's typeface — it survives as boot-seeded data (`faces.rs`) plus glossary entries (`font.harness`/`font.harness.regular`) whose only consumers are fixtures.
- **The reference editor is the last monospace cell.** `demo.style.field` rides `font.harness.regular()`, and the demo editor's caret/selection/press arithmetic runs at `demo.editor.cell(8.0)` — exactly the stopgap ADR-0082 planned to retire ("the field text is `ui.doc.style.body`, the caret/index geometry `font.measure` arithmetic over the caller's face"). The shared `ui.field.*` walks that migration waited on now exist (ADR-0103 landed them onto the editors and the REPL).
- **The metrics screenshot suite tests a dead contract.** `golden.rs`'s four of five byte-golden fixtures (`metrics-wrap`/`-scales`/`-fit`/`-snap`) pin the harness cell's rendering under `docs/screenshots/metrics-*.png`; the glossary even promises "its metrics stay pinned — the goldens keep meaning what they meant". With faces as database content and the real browser shipping, the suite's probe-target rationale is spent; the manifest goldens exercise the same rasterizer through real views.
- **The REPL keeps a phantom cell.** `repl.session.cell` — ADR-0103's deliberate press-arithmetic deferral — is monospace index math (8.0) over a proportional face, the only such arithmetic left once the demo editor migrates.

The debt is now confusion, not safety: nothing the harness face uniquely provides is still wanted, and its retention keeps monospace arithmetic alive as an apparently-supported alternative to the measured walks.

## Decision

**The harness face retires outright, the metrics byte-golden suite retires with it, the programmatic conformance assertions are re-based onto the app's faces, and the two remaining monospace stopgaps migrate onto the measured walks. No deprecation shim: nothing outside fixtures reads the face, so a clean cut is cheaper than a staged one.**

- **The face is removed** — `font_harness.rs`, the `face("harness")` dispatch arm, the `faces.rs` boot seed, and the `font.harness`/`font.harness.regular` glossary entries. The compiled face set is headline + body (the ADR-0069 pairing); unknown face names still resolve to the app face. The `font.*` builtins' glossary test attrs re-point at `font.body.regular()`; the `faces.rs` packing/pinned-ids/bridge tests and `font.rs`'s face-table tests re-anchor on body/headline — the glyph-shape pins go data-driven (expected ink derived from the compiled glyph rows), so they survive face re-exports instead of pinning one face's bits.
- **The metrics byte-golden suite retires with it** — the five fixtures, the `docs/screenshots/metrics-*.png` files, and the `render-demo --bless` half that blessed them (`main.rs` goes back to blessing the manifest goldens alone). The rationale is per-fixture: `metrics-proportional` already generalizes past the cell (ADR-0056), and the cell-specific four pin geometry that ADR-0078's face-resource goldens and the manifest suite now exercise end-to-end.
- **The programmatic conformance assertions survive, re-based.** `golden.rs`'s face-agnostic claims stay, re-pointed at body/headline: painted text equals the published rendering exactly (glyph bits × `cell_scale` × the nearest-device-pixel snap — across both faces, each face's rounding and minimum zoom, fractional origins, and scales 1–4); ink never escapes the measured rect (carried on the body face, the corrected cut — Headline's first export draws some glyphs past its own declared metrics, so its ink stays pinned to the glyph boxes by the exact-rendering equality); and integer-aligned painting is the exact k× expansion of scale 1 (k = 2..4). The half-pixel snap probe survives as a direct body-face pin; the per-scale snapping it asserts rides the published target inside the equality, which snaps with the rasterizer.
- **The demo editor migrates, closing ADR-0082's deferral for real.** `demo.style.field` retires for `ui.doc.style.body` (the ADR-0082 amendment wording verbatim); `demo.editor.cell` retires and the editor's caret/selection/press geometry runs through the shared measured walks (`ui.field.view`/`edit`/`index.at` over the caller's face) at the standard body-field band — 20px over the 14px line height, the geometry the body input preset gives its field. The editor morph grows to the band (232×20). No gallery golden depicts the demo editor, so none drifts — verified, not assumed.
- **`repl.session.cell` retires; the press goes measured.** The press arithmetic moves onto `ui.field.index.at` over `ui.input.body.text()` — the handlers' measurement faces follow the render face (ADR-0103's rule) — closing ADR-0103's "until a measured-press migration is worth its churn" follow-up. `repl.session.index.at` (the monospace caret math) retires with it. The REPL's `repl.session.edit`/`submit` semantics and buffer attr are untouched — render/geometry only, the ADR-0103 boundary — and a driver test pins the measured press placement end to end. `gallery/repl.png` is byte-identical (the press is input-side) — verified.
- **Docs sweep, history intact.** Comment/doc traces (`doc_tests.rs`'s ledger, the `raster.rs` header, `browser.md`'s REPL paragraph and reference-compositor bullets, `testing.md`'s fixture paragraph, `demo.mnt` descriptions) updated to the post-retirement truth; ADR-0053/0056/0069 and WORKPLAN's landed rows are historical records — amended only where an ADR carries a _standing_ deferral this work closes (ADR-0082's editor migration and ADR-0103's press note get amendment lines). `glossary_html.rs`'s `ui-monospace` CSS is browser code styling, not the bitmap face — untouched.

## Consequences

**Easier:**

- One measurement story: every caret, selection, and press in the system runs the measured walks over a proportional face; monospace-cell arithmetic has no surviving caller and no apparently-supported status to confuse it with.
- The compiled face set is exactly the app's faces — boot seeds two instances, the glossary documents two families, and the fixture bridge covers both.
- The conformance suite is face-proportional and export-stable: its glyph-shape pins derive from the compiled faces rather than transcribing one face's bits, so Headline/body re-exports do not churn fixture bytes (the byte-golden churn discipline retires with the suite).
- `golden.rs` shrinks to the assertions that pin claims at every scale; the golden-blessing surface is the manifest suite alone.

**Harder:**

- The wrap/zoom/exact-fit/snap contract loses its byte form: the rounding and minimum zooms are pinned programmatically (the equality renders the boundary sizes) rather than by bytes a human can eyeball; the manifest goldens are the only pixel-exact review surface.
- The exact-rendering equality and the measured-rect claim lean on the compiled faces staying honest about their own metrics — Headline's known overflow (`$` above the ascent, `g`/`y` below the descent) means the measured-rect claim is body's to carry until a Headline re-export tightens it.

**Follow-up work this creates:**

- The in-language re-expression of measurement (`ui.text.measure`/`ui.text.wrap`, WORKPLAN 8.7) stays its own item — untouched here.
- The browser client's CSS font stacks (`glossary_html.rs`, `web/`) are unrelated to the bitmap faces and untouched.
- The character editor and font gallery continue on the proportional faces (the font-gallery workstream's territory).
