# Workstream: inspector-sections

Charter (seeded from triage in the primary workspace — the view-inspector discussion already in @): give the selected morph's view a way to render its own section of the inspector, appended below the fixed pane, and make `db.command` the first customer (label + style controls for the button's parameters that don't belong on the view itself).

## Problem

The inspector's morph tier (`demo.inspector.morph_half`, ADR-0083's ladder) presents every selection with the same hardcoded read-only lines: value, view, params, geometry. A view's configuration — `db.command`'s button label and style, `db.query`'s filter/limit, `bitmap`'s scale — is declared data since ADR-0080 (`ui.view.param` datoms), but editing it has no surface: the only writes today are REPL goals or the standalone editor morphs. The plan-of-record said the row-#62 editor would read the declaration table and build generic fields; what's missing is the per-view route — views whose parameters need _bespoke_ controls (a style picker is not a text field) and a home to put them.

## Decisions already made at triage (do not relitigate)

- **A third optional clause attr on view entities.** `ui.view.inspector(morph)::` — in the trait pattern ADR-0054 established (render required, handle optional): the view's paint half for its own editor. Returns `ui.section` values; presence is the guard — `demo.inspector.morph_half` reads it in a `try`/`else`, a view with no clause keeps today's generic lines (the `value`/`db.entity`/`test.view` posture, stated as an empty table rather than absence of prose).
- **Appended below, not a slot in the middle.** The clause's sections mount below the fixed pane's bottom edge (under the action rows + pad). The data/view lines stay palette-owned (identity, not configuration); the clause never paints the who-line or the action rows. Append-below is chosen over a reserved band in the middle for the migration: when the base inspector later sheds its filler lines, a mid-slot design would re-plumb every y-coordinate, while the appended section already sits at whatever the fixed bottom edge is — the redesign changes one number.
- **The morph is tall; the painted background is not.** ADR-0054 decision 3 clips a view to `ui.morph.size`, so the extension is only paintable if the chrome morph is tall. `demo.morph.chrome`'s size grows once at seed time to the fixed pane height + a fixed-and-generous extension (EXT); the view's background rect stays at the fixed height. The unpainted band shows ADR-0057's dither through it — decision 4's explicit allowance ("a view that genuinely wants transparent chrome regions lives with the shadow behind them") finding its first customer, accepted knowingly until the redesign. No section → dither ghost, reads as room, not a hole. No resize machinery: nothing ever writes the height in this workstream (the height-mechanism question is the redesign slice's, not ours — no stamped-resize-at-every-write-point design, whose select-gesture staleness was disqualifying).
- **Fixed-and-generous EXT.** Tall enough for the largest section any view will ship in this workstream plus slack; the exact value is an ADR decision. The contract states the budget (the clause must fit EXT); under-fitting a future section is the failure mode to design against, the dither band is cheap.
- **Extension-local coordinates.** The clause returns sections in coordinates local to the extension origin (0,0 just below the fixed pane's bottom edge); the pane's render translates the subtree on append. Clause authors never hard-code the pane's height, so the redesign's shrink touches no view's inspector clause — the invariant that makes the migration free, stated in the ADR.
- **Dispatch falls through to the view.** One fallback clause at the end of `demo.inspector.dispatch`: a tag no pane clause claims resolves the selected morph's view's second new clause attr — `ui.view.inspector_handle(morph, tag)::` — which expands the stamped batch (the typed-command shape). Paint and write stay separate: the inspector clause paints only; writes go through typed commands the handle expands, one stamped transaction per gesture, undoable. Clicks in the extension are frame-local within the grown frame (the capture union covers it), so routing is unchanged; the stale-control race still no-ops one read deep (a selection changed under the pane fails the headline read). Fallback goes last in clause order, after the pane's own tags.
- **The pane stays live in select mode — this is an argument for the design.** The inspector is palette-exempt (`ui.view.palette`), so its controls act in both modes (ADR-0085: it acts on the selection it displays). Param editing in the extension needs no mode handoff — unlike the picker-menu alternative (mount a menu morph, mask it, hand off). The ADR states this as a reason the in-pane section beats the mounted-menu shape.
- **ADR-0080 stays the contract; this is the presentation.** `ui.view.param` remains the queryable declaration; `ui.view.inspector` is per-view code the way render is. No editor-type axis on the declaration. The generic param editor (one row per declared param — what row #62's re-pointing fields need) is _not_ this workstream; the no-clause fallback keeps the generic lines until the #62 fields work gives it a second consumer.
- **`db.command` is the first customer.** Its section: a label field and a style picker for `db.command.button_style`. That attr is currently undeclared extra data (render's `try`/`else` fallback to `ui.button.large`) — the ADR-0080 table gains it as part of this workstream (completion of decision 7's inventory). Discrete choices (style) commit per pick through a typed command; text entry (label) stages a buffer whose home (the inspector morph's own extra data vs. elsewhere) is an ADR decision — the value.editor buffer-on-the-view split, one level up, is the lean.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The clause contract.** Exact shape of `ui.view.inspector`'s return (a section list vs. a single wrapped section), failure semantics (a failing clause degrades to the generic lines — not an error), whether `inspector_handle` receives the whole event or tag plus payload, and the validation story (does the validator police anything about the clause, or is it the render-clause posture?).
- **The pane extension geometry.** EXT's value, the seed-time size write, the ADR-0083 amendment (fixed geometry grows once; the pinned tests keep their y-coordinates), the ADR-0057 caveat acceptance, and the goldens churn (`demo-dark.png` paints the chrome, one re-bless).
- **The db.command editor.** The style picker's rendering (a picker row-table over `db.schema(ui.button.preset())`? the `demo.view.picker` pattern?), the label input's variant and staging home, the typed set commands' names and guards (a write for a morph that isn't a `db.command` must be a clean no-op or a defined failure), and the `ui.view.param` declaration for `button_style` (constant default `ui.button.large()` — the render fallback's promotion).

## Slices

1. **ADR: the view inspector clause** — `ui.view.inspector` / `ui.view.inspector_handle` on view entities, the guard semantics, extension-local coordinates, the dispatch fallback clause, the select-mode liveness argument, the ADR-0080 boundary restated.
2. **ADR: the pane extension** — tall morph / short background, EXT's value, the ADR-0083 and ADR-0057 amendments, the no-resize-machinery stance and what reopens it (the redesign slice).
3. **Vocabulary + pane landing** — the glossary entries (clause attrs documented on `ui.view`, executable tests for the guard and coordinate rules), `demo.inspector.morph_half`'s append walk, the dispatch fallback clause, the seed-time size growth, the demo tests' geometry pins updated without moving the fixed pane's coordinates.
4. **The db.command editor** — `db.command.button_style` declared in the `ui.view.param` table, `db.command.view`'s inspector clause (label input + style picker), the typed set commands, the tests (render, dispatch round trips through `test.deliver`, the undo story).
5. **Driver + docs** — the driver test walking select → pane controls → commit through the real delivery path; goldens re-blessed; browser.md's inspector paragraph and the ADR-0080/0083/0085 cross-references; DESIGN.md's row #62 pointer (the per-view route landed, the generic editor still the fields work's).

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines for the ADRs landed from the reserved range; row #62's pointer amended.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/browser.md` — the inspector paragraph (the extension, the view sections, the dispatch fallback) and the standard-button paragraph (the label/style controls ride the pane).
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.

Status: merged into main on 2026-12-12.
