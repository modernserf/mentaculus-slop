# Workstream: harness-retirement

Charter (seeded from triage in the primary workspace): the 8×8 monospace **harness face** retires — along with the metrics byte-golden screenshot suite that pins its cell — and every stopgap built on monospace-cell arithmetic migrates onto the measured walks and proportional faces.

## Problem

The harness shipped exactly one typeface: the public-domain 8×8 monospace cell (`src/render/font_harness.rs`), metric-trivial by design so ADR-0010's published-metrics contract had a deterministic probe target. Since then every dependency has outgrown it:

- **The faces are real.** ADR-0056 added the proportional Headline face; ADR-0078 made faces database content; ADR-0069 paired body/headline. The uniform cell is no longer the app's typeface — it survives as boot-seeded data (`faces.rs`) plus glossary entries (`font.harness`/`font.harness.regular`) whose only consumers are fixtures.
- **The reference editor is the last monospace cell.** `demo.style.field` rides `font.harness.regular()` and `demo.editor`'s caret/selection/press arithmetic runs at `demo.editor.cell(8.0)` — exactly the stopgap ADR-0082 planned to retire ("the field text is `ui.doc.style.body`, the caret/index geometry `font.measure` arithmetic over the caller's face"). The shared `ui.field.*` walks the migration waits on now exist (ADR-0103 landed them onto the editors and the REPL).
- **The metrics screenshot suite tests a dead contract.** `src/render/golden.rs`'s four of five byte-golden fixtures (`metrics-wrap`/`-scales`/`-fit`/`-snap`) pin the harness cell's rendering under `docs/screenshots/metrics-*.png`; the glossary even promises "its metrics stay pinned — the goldens keep meaning what they meant". With faces as database content and the real browser shipping, the suite's probe-target rationale (raster.rs: "so 7.6's golden metric tests have a probe target") is spent; the manifest goldens exercise the same rasterizer through real views.
- **The REPL keeps a phantom cell.** `repl.session.cell` — ADR-0103's deliberate press-arithmetic deferral — is monospace index math (8.0) over a proportional face, now the only such arithmetic left once the demo editor migrates.

The debt is now confusion, not safety: nothing the harness face uniquely provides is still wanted, and its retention keeps monospace arithmetic alive as an apparently-supported alternative to the measured walks.

## Decisions already made at triage (do not relitigate)

- **The harness face retires outright.** `src/render/font_harness.rs`, the `face("harness")` dispatch arm, the `faces.rs` boot seed, and the `font.harness`/`font.harness.regular` glossary entries are removed. No deprecation shim: nothing outside fixtures reads the face, so a clean cut is cheaper than a staged one. The `font.*` builtin's glossary test attr re-points at `font.body.regular()`; the `faces.rs` `pack_mono1` pinning test and `font.rs`'s face-table tests re-anchor on body/headline.
- **The metrics byte-golden suite retires with it.** The five fixtures, the `docs/screenshots/metrics-*.png` files, and the `render-demo --bless` half that blesses them (`src/main.rs` blesses both suites "as one decision" — it goes back to blessing the manifest goldens alone). The rationale is per-fixture: `metrics-proportional` already generalizes past the cell (ADR-0056), and the cell-specific four pin geometry that ADR-0078's face-resource goldens and the manifest suite now exercise end-to-end.
- **The programmatic conformance assertions survive, re-based.** `golden.rs`'s tests module also carries face-agnostic claims — painted text equals the published rendering exactly, ink never escapes the measured rect, integer-aligned painting is k×-scale-covariant. These stay, re-pointed at body/headline; the harness-only measured-rect exemptions (`text_ink_never_escapes_the_measured_rect` is harness-face-only) take the same body/headline basis or lose the harness-specific caveat. The module doc and `mod.rs`'s `fixture_log()` (harness uploads) migrate accordingly; `mod.rs` keeps a scene fixture only if a test still needs one.
- **The demo editor migrates, closing ADR-0082's deferral for real.** `demo.style.field` retires for `ui.doc.style.body` (the ADR-0082 wording verbatim); `demo.editor.cell` retires and the editor's caret/selection/press geometry runs through the shared measured walks (`ui.field.view`/`edit`/`index.at` over the caller's face) — the migration ADR-0103 executed for the editors gallery and the REPL, now applied to the reference editor. `demo.png` re-blesses; no gallery golden should drift (none depict the demo editor — verify, don't assume).
- **`repl.session.cell` retires; the press goes measured.** The press arithmetic moves onto `ui.field.index.at` over `ui.input.body.text()` — closing ADR-0103's "until a measured-press migration is worth its churn" follow-up. The REPL's `repl.session.edit`/`submit` semantics and buffer attr are untouched (render/geometry only, the ADR-0103 boundary). `gallery/repl.png` should stay byte-identical (the press is input-side) — verify.
- **Docs sweep, history intact.** Comment/doc traces (`doc_tests.rs`, `raster.rs` header, `browser.md`'s REPL paragraph, `demo.mnt` descriptions) updated to the post-retirement truth; ADRs 0053/0056/0069/0082/0103 and WORKPLAN's landed rows are historical records — amended only where an ADR carries a *standing* deferral this work closes (0082's editor migration, 0103's press note get amendment lines). `glossary_html.rs`'s `ui-monospace` CSS is browser code styling, not the bitmap face — untouched.

## Slices

1. **ADR-0107: the harness face retires** — the decision record: face + seed + glossary entries removed, the metrics byte-golden suite retired with it (per-fixture rationale), the conformance assertions' re-basing, the demo editor and REPL press migrations, and the doc-sweep boundary. DESIGN.md summary rows + open-questions table updated in the same slice.
2. **The face and the suite** — delete `font_harness.rs`/dispatch arm/boot seed/glossary entries; re-point the `font.*` test attr and the re-anchored `faces.rs`/`font.rs` tests; delete the fixtures, PNGs, and the `--bless` half; re-base the conformance assertions onto body/headline.
3. **The demo editor** — `demo.style.field`→`ui.doc.style.body`, `demo.editor.cell` retired, the editor's walks onto the shared measured helpers, `demo.png` re-blessed, ADR-0082 amendment line.
4. **The REPL press** — `repl.session.cell` retired, press via `ui.field.index.at` over the input's text style, driver tests for press placement, ADR-0103 amendment line.
5. **The sweep** — comment/doc traces updated (`doc_tests.rs`, `raster.rs`, `browser.md`, `demo.mnt`, glossary doc text referencing the cell), prettier over the touched markdown.

## Out of scope

- New measurement primitives — the walks used already exist (8.7's in-language `ui.text.measure`/`ui.text.wrap` dogfood stays its own item).
- The font gallery, specimen views, and character editor — proportional-face territory, untouched here.
- The browser client's CSS font stacks (`glossary_html.rs`, `web/`) — unrelated to the bitmap faces.
- Rewriting historical ADRs beyond standing-deferral amendments.

## Merge gate notes

- `cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.
- Golden churn expected exactly: `demo.png` (editor migration). `gallery/repl.png` and every other golden must stay byte-identical — verify, don't assume.
- The metrics PNGs are deletions, not re-blesses — `render-demo --bless` must not regenerate them.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.
