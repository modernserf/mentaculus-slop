# Workstream: font-gallery

Charter (seeded from triage in the primary workspace): rebuild the font
gallery board as a real type-specimen page — a longer pangram specimen
wrapped through `ui.doc.view` at each face's native size, laid out in three
columns (specimens / character table / character editor).

## Problem

The font gallery's specimen view (`ui.font.view`) presents its sample
"sphinx of black quartz" as one unwrapped `ui.text` line, and its style is
"the first `ui.style.font_face` entity that references the instance". For
`font.headline.regular` that first referencer is `ui.doc.style.heading`
(32px — the ADR-0056 zoom rule's 2×), so the headline specimen renders at
double size and clips at the morph's right edge (visible in
`docs/screenshots/gallery/font.png`). The board also presents only the
headline family, in a cramped two-column arrangement, and the sample string
exercises neither uppercase nor digits nor punctuation.

## Decisions already made at triage (do not relitigate)

- **Sample text** (exact, both specimen rows): `"sphinx of black quartz,
judge my vow. PACK MY BOX WITH FIVE DOZEN LIQUOR JUGS?! 1234567890"`.
  Measured at the container width settled below it wraps to two lines in
  both faces (450.0px at headline 1×, 360.0px at body 1× — measured via
  `font.measure` against `ui.style.button.label()` / `ui.doc.style.body()`).
- **Wrap through the doc view**: the specimen's sample is laid out by
  `ui.doc.view` wrapping to the container (the morph's width, 320px). The
  doc view's role table is fixed glossary data, so this needs a
  **body-style parameter**: `ui.doc.view(out, doc, width, body_style)` —
  the arity-4 overload (the `ord.lt` / `ui.event` arity-overload
  precedent). The 4-arg form replaces the body role's style _and_ layout
  metrics with the parameter's (strict `style_metrics` resolution — the
  `font.measure` posture: missing face/size attrs throw); code/link keep
  their table styles and the underline/marker styles are unchanged;
  em/strong stay identity; the layout constants (gap, indent, bullet)
  derive from the parameter's line height by the same formulas as today.
  The 3-arg form delegates to the 4-arg with `ui.doc.style.body()`, so
  every existing caller (`demo.doc`, the reconciler tests) is untouched.
- **Normal size = the native-zoom cut**: `ui.font.view.spec` stops taking
  the first referencing style blindly and prefers a referencing style whose
  ADR-0056 zoom is 1× — `round(ui.style.font_size ÷ (ascent + descent +
line_gap)) = 1` — first match in `db.datom` entity order; if none, fall
  back to the first referencing style (today's rule, data-driven); if the
  instance has no style at all, the label-only arm stands. Effect today:
  headline's sample moves from `ui.doc.style.heading` (2×) to
  `ui.style.button.label` (16px, 1×); body's candidates are all 1× so its
  pick is unchanged in appearance. No new style entities; the rule is
  lookup, not convention.
- **Row shape**: the label line stays (`name -- native N blank B -- P`,
  where P is still the _unwrapped_ `font.measure` readout of the whole
  sample in the chosen style); below it the sample rides one
  `ui.doc.view/4` call on `[text.para([sample])]`, wrapped in a positioned
  section at `(4.0, 18.0)`; the row's height comes from
  `ui.element.size` (ADR-0079) on the doc view's returned section — no
  fixed 34.0 guess. The no-style arm is unchanged (label only, 18.0).
- **Board layout** (three columns; 24px gutters; coordinates tunable ±16px
  against the golden, the structure is fixed):

  | column | x   | morph                                      | position  | size      |
  | ------ | --- | ------------------------------------------ | --------- | --------- |
  | 1      | 24  | caption (`demo.doc`)                       | (24, 24)  | 320 × 140 |
  | 1      | 24  | specimen `font.headline`                   | (24, 180) | 320 × 64  |
  | 1      | 24  | specimen `font.body` (new morph)           | (24, 260) | 320 × 56  |
  | 2      | 368 | character table (`font.headline.regular`)  | (368, 24) | 264 × 416 |
  | 3      | 656 | character editor (`font.headline.regular`) | (656, 24) | 216 × 232 |

  Generous heights per the `demo.doc` posture (the frame clips; slack
  rides the derived extent harmlessly). Content heights: headline row
  18 + 2×16 = 50, body row 18 + 2×12 (the body band pitch is 12, the
  measured line height — the "14px" in the docs is the nominal style
  size, not the pitch).

- **The second specimen**: new morph `demo.morph.gallery.font.specimen.body`
  (view `ui.font.view()`, value `font.body()`); the existing specimen
  renames to `demo.morph.gallery.font.specimen.headline` (no code
  references the specimen ident today — only the board and its own
  `db.doc`). Both specimens' `db.doc` copy updates to the wrapped,
  native-zoom story.
- **Caption copy**: still headed "the font views", now explaining the
  pangram + wrap + native size and pointing at the table/editor columns.
  Draft (executor tunes line fit against the golden, trim don't pad):

  ```mnt
  ui.morph.value([
      text.heading(["the font views"])
      text.para([
          "Faces are database content (",
          text.link("adr/0078-faces-as-database-content.md", ["ADR-0078"]),
          "). Each specimen below lays its family's pangram -- sphinx of black quartz, judge my vow. PACK MY BOX WITH FIVE DOZEN LIQUOR JUGS?! 1234567890 -- wrapped through ",
          text.link(ui.doc.view()),
          " at the face's native 1x, measured through ",
          text.code("font.measure"),
          "."
      ])
      text.para([
          "The middle column is ",
          text.link(font.headline.regular()),
          "'s character table; the right column edits its ",
          text.code("A"),
          " -- drag the carets, paint the pixels."
      ])
  ])
  ```

- **The doc gallery depicts the variant** (keeps `docs/browser.md`'s
  "parameter variants are depicted on the demo's doc gallery board" true):
  a small demo view `demo.doc.styled` (the `demo.doc` render clause with
  the 4-arg call in `ui.style.button.label()`) and one morph
  `demo.morph.gallery.doc.styled` at (272, 472), 232 × 160, copy noting it
  is the specimen's wrap mechanic. `gallery/doc.png` re-blesses.
- **Two fresh entity ids** (specimen.body, doc.styled morph + the
  `demo.doc.styled` view): follow the files' minting convention (fresh
  unused ids, new minter block after the current highest `01a24c2a-…`).
  Never reuse retired ids.
- **ADR-0078 stays historical** — its decision-5 sentence ("the sample
  set in whatever style names the instance") is amended by the
  native-zoom preference on paper; the living spec is the glossary
  `db.doc`s, `docs/browser.md`, and the workstream's ADR (see below).
- **Out of scope**: the character table's and editor's contents (column 2/3
  move only); `ui.font.instance.view`; the metrics line's format; any
  face-coverage work the pangram exposes (missing glyphs render blank per
  the blank rule — that is the specimen _showing_ truth, not a defect to
  fix here); the 8.7 in-language wrap surface.

## The specimen row, clause shape

Sketch of `ui.font.view.place`'s styled arm (shape, not final text —
follow the `mentaculus-code` skill; the string literal binds once, the
readout measures it unwrapped, the doc view wraps it):

```mnt
try ok(st) = sample_opt
then
    sample = "sphinx of black quartz, judge my vow. PACK MY BOX WITH FIVE DOZEN LIQUOR JUGS?! 1234567890"
    font.measure(px, sample, st)
    string.render(px_text, px)
    string.concat(j1, label, "  --  ")
    string.concat(line, j1, px_text)
    ui.doc.view(doc_el, [text.para([sample])], w, st)
    ui.element.size(sz, doc_el)
    ui.size(_, doc_h) = sz
    row_kids = [
        ui.text(
            {
                ui.text.position() => ui.position(4.0, 1.0)
                ui.text.style() => ui.doc.style.body()
            },
            line
        )
        ui.section(
            {
                ui.section.position() => ui.position(4.0, 18.0)
                ui.section.size() => sz
            },
            [doc_el]
        )
    ]
    height = 18.0 + doc_h
    y_next = y + height
else
    // unchanged: the label-only arm
```

The zoom-1 preference lives in `ui.font.view.spec` (reshape in place if it
fits the house style; if it wants a helper entry beside
spec/metrics/place/specs, that is fine — add the new entry to the
`src/doc_tests.rs` count comment per convention). Style collection stays
`list.collect` over `db.datom(s, ui.style.font_face(), inst)`; the zoom
test compares `ui.style.font_size` (float) against the instance's
`ascent + descent + line_gap` (int promoted by `* 1.0`), rounding per
`scale_of_native` — `round(size / native) = 1`.

## Chunk plan

One chunk per pi session; each chunk ends with the gates green.

1. **`ui.doc.view/4`.** `src/interp/builtins.rs`: thread (body metrics,
   body style entity) through `doc_layout`/`doc_layout_block`/`doc_wrap`
   (today they close over `bundled_metrics("body", DOC_BODY_SIZE)` and
   `vocab.style_body`); `src/interp/machine.rs` dispatches
   `("ui.doc.view", 4)`; the 3-arg arm delegates with
   `ui.doc.style.body()`. Glossary `ui.doc.view` entry: `db.doc` gains the
   4-arg reading (arity-overload wording per `ord.lt`), its `test()` gains
   4-arg coverage (a para in a headline-face style: fragments carry the
   parameter style, line pitch = that face's). `demo.mnt`: `demo.doc.styled`
   view + `demo.morph.gallery.doc.styled` morph (positions per the table
   above). `docs/browser.md`: the doc-view entry mentions the body-style
   variant. Re-bless (`gallery/doc.png` only — other goldens untouched,
   verify); rebuild wasm (`web/build.sh`), `node web/smoke-node.cjs`,
   `npm run test:e2e` (src changed; the reconciler's 3-arg tests must stay
   green untouched — that is the delegation proof).
2. **The specimen view.** Glossary only: `ui.font.view` family — new
   sample string, the zoom-1 preference in `spec`, the doc-view row in
   `place`, `db.doc` rewrites (view + spec + place describe the new
   presentation), `ui.font.view`'s `test()` updated (the row's sample is
   now a section whose fragments carry the picked style; assert the wrap:
   two fragment lines at a width that forces two lines). If a helper entry
   joins the walk family, add the `doc_tests.rs` count line. Goldens
   unaffected in this chunk (the board still shows the old one-row
   specimen until chunk 3 — no, the view changed under it: `font.png`
   re-blesses here too; accept the interim layout in the golden, chunk 3
   re-blesses again).
3. **The board.** `demo.mnt`: re-geometry per the table; rename the
   specimen to `…specimen.headline`; mint `…specimen.body` (value
   `font.body()`); caption + board `db.doc` copy per the drafts; the
   table and editor morphs move, contents untouched. Re-bless
   `gallery/font.png`. The runtime editor tests deliver section-local
   coordinates, so the move is transparent to them; run the font-board
   driver test to confirm. Update the board's own `db.doc` (three
   columns, both families).
4. **Sweep + record.** Grep stragglers: the old sample string outside
   ADRs (glossary `db.doc`s, demo copy, any test fixtures); "whatever
   style names the instance" wording; the doc gallery's extent claims.
   `WORKPLAN.md` landed row per repo convention. `npx prettier --check
"**/*.md"`. Full gates. The web shell fetches `glossary.mnt` /
   `demo.mnt` from the serving origin per session (ADR-0088), so chunks
   2–3 are web-visible without a wasm rebuild — smoke is enough if a
   browser check is wanted; a stored session needs a hard reset to see
   the new board (expected, not a bug).

## Constraints

- Gates per chunk: `cargo +nightly fmt && cargo build && cargo test &&
npx prettier --check "**/*.md"`. Chunk 1 additionally rebuilds and
  probes the shell (`web/build.sh`, `node web/smoke-node.cjs`,
  `npm run test:e2e`; `npm run pw:install` first on a fresh sandbox if
  missing).
- Fresh sandbox: run `bin/setup-env` once, first thing, before any gates
  (installs rustup nightly + prettier that the stock kit image lacks).
- This repo uses **jj**, not git — no git-specific workflows.
- Editing `.mnt` files: load and follow the `mentaculus-code` skill
  (`.agents/skills/mentaculus-code/SKILL.md`); `cargo test` polices the
  glossary (parses, test attrs, doc-example drift).
- Markdown is soft-wrapped (paragraphs are single logical lines);
  prettier checks it.
- Goldens are re-blessed only via `render-demo --bless` (both suites);
  confirm untouched goldens stay byte-identical in the same run.
- Structural decisions discovered mid-stream get an ADR from the reserved
  range (see `docs/adr/RESERVED.md`): the expected one is the
  `ui.doc.view` body-style parameter (chunk 1 — a vocabulary surface
  decision; `docs/browser.md` and the ADR index in `DESIGN.md` update with
  it). The triage decisions above are content-level and documented in
  `db.doc` entries — expected ADR usage: one, maybe two.

## Triage reference points

- `docs/glossary.mnt`: `ui.font.view` ~11999 (view, render clause, test),
  `ui.font.view.spec` ~12100 (the style lookup being changed),
  `ui.font.view.metrics` ~12127, `ui.font.view.place` ~12150 (the sample
  row), `ui.font.view.specs` ~12207; `ui.doc.view` ~11019 (builtin entry +
  test); `ui.element.size` ~11064; `ui.doc.style.*` ~10937–11005;
  `ui.style.button.label` ~15308; the font families/instances
  ~5188–5265.
- `docs/demo.mnt`: the font gallery board + morphs ~5394–5490; the doc
  gallery board + variants ~3566–3700; `demo.doc` ~1706 (the 3-arg caller
  to keep working); `demo.style.body` ~150 (body's first style
  referencer in entity order).
- `src/interp/builtins.rs`: the doc view ~6780–7380 (`doc_layout`,
  `DocVocab`/`doc_vocab`, `doc_blocks`, `doc_wrap`, `doc_layout_block`,
  `ui_doc_view`), `style_metrics` ~2746, `font_measure` ~2889;
  `src/interp/machine.rs` builtin dispatch ~2026.
- `src/faces.rs`: the zoom rule's constants (`native_size` =
  ascent + descent + line_gap; `scale_of_native` in
  `src/render/font.rs` ~293).
- `src/runtime.rs`: the character-editor driver test ~3727–3850
  (section-local deliveries — geometry-proof); `demo_entities` resolves
  the font board + editor idents ~1785.
- Measured facts (via the REPL against the current tree): sample width
  450.0 at `ui.style.button.label()`, 360.0 at `ui.doc.style.body()`;
  doc-view body line pitch 12 (4 lines × 12 = 48 at width 100);
  headline referencing styles in entity order
  `[ui.doc.style.heading(), ui.style.button.label()]`; body's
  `[demo.style.body(), ui.doc.style.body(), ui.doc.style.code(),
ui.doc.style.link()]`.
