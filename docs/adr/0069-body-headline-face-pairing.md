# ADR-0069: The body/headline face pairing — a prose face joins the compiled set

- **Status**: Accepted
- **Date**: 2026-12-03

## Context

ADR-0056 compiled the app's first drawn typeface: Headline, a proportional bitmap face authored in Bits'n'Picas and checked in as `.kbitx`, with `build.rs` compiling the editing format into static tables every build. Its follow-up row anticipated the growth axis exactly: "a second display size or a UI/mono pairing joins as another compiled face — the set, not the model, is what grows." One face now does every job, and the jobs have drifted apart: running prose wants a compact, even-textured text face; headings and button labels want the larger, display-cut face. Headline's native line height is 16 (12 ascent + 3 descent + 1 gap); prose at that size reads loose, and the doc view's body roles — the wrap-rule workhorse — set the rhythm every view borrows (query/source row bands, REPL transcript bands, doc block gaps all derive from `ui.doc.style.body`'s line height).

A second face now exists: **Body**, authored in the same Bits'n'Picas workflow and checked in as `src/render/Body bitmap font.kbitx` (native line height 14: 12 ascent + 2 descent + 0 gap). The fork is not the model — ADR-0056's face/metrics/zoom machinery is unchanged — but the assignments:

- Which roles set which face, given that roles are glossary data (`ui.doc.style.*`, `demo.style.*`) and several views derive band arithmetic from the body role's line height.
- What "the app face" means once there are two: ADR-0056 pinned unknown `font_face` names and omitted style attrs to headline, and the reconciler's shadow default (and the wire's determinism stance) lean on that fallback.
- Buttons: `db.command.view`'s label rides `ui.doc.style.body` — the ADR-0059 render shares the doc view's body style — so a body-role face change silently re-faces every button.

## Decision

**The compiled face set grows to three; the roles split display from prose.** `build.rs` compiles each checked-in `.kbitx` to its own static tables (`body_face.rs`, `headline_face.rs` — per-face generated files, the kbitx still the source of truth); `font.rs`'s face set gains `body`. Assignments:

- **Body text sets the body face.** The doc view's body roles (`ui.doc.style.body`, `.code`, `.link`) move to `font_face("body")` at its native 1× — `font_size(14.0)`, the integer-zoom rule unchanged. `demo.style.body` (the demo scene's text style) follows. The views that ride the body role inherit it: query rows, source rows, REPL transcript and prompt bands.
- **Headings and buttons keep the headline face.** `ui.doc.style.heading` stays headline at 2× (32.0). `db.command.view`'s label gets its own style entity — `ui.style.button.label` (headline at 1×, 16.0, foreground) — so the button stops sharing the doc view's body style and body-role restyling can never re-face a button. The demo inspector's hand-rolled chrome buttons point at the same entity (their widths follow headline label widths).
- **Headline remains the app face.** Unknown `font_face` names and style entities that omit the attr resolve to headline, exactly as ADR-0056 pinned; layout stays deterministic on any style string. The body face is selected by name, never by fallback.
- **The body band arithmetic follows the metrics.** The hardcoded band heights that cite `ui.doc.style.body`'s line height — `db.query.view.row_sections`/`row_at`, `db.entity.view.row_sections`, `repl.session.view`'s transcript bands, caret height, and input field — move 16 → 14 with the style entity (the "keep the two in sync" rule: the entities are the restyling surface, the engine's `DOC_BODY_SIZE`/band constants the measuring surface).
- **The doc view's engine constants split by face**: `DOC_BODY_SIZE` measures the body face at 14, `DOC_HEADING_SIZE` the headline face at 32; block gaps and indents stay in body-line multiples of the published metrics.

## Consequences

**Easier:**

- Real text/display typography pairing with the determinism contract intact — measurement is still published sums, wrap still greedy, painting still integer zooms; the metrics goldens' headline fixtures are byte-stable (the headline compile is unchanged), so contract bytes and app bytes churn independently.
- Role restyling stays data: body roles, headings, and the button label are three independently editable style entities, and no view code names a face.
- The growth loop is proven cheap: a new face is one `.kbitx`, one build-rs table row, one `font.rs` arm.

**Harder:**

- Band arithmetic is duplicated in view code (the query/source/REPL walks hardcode 14.0), so a future body-face iteration re-touches those constants — the measurement primitives' in-language surface (8.7) is the standing fix.
- Two proportional faces ship in the binary; the demo's gallery boards and the app goldens churn with either face's export.

**Follow-up work:**

- Body's first export drew caps to `lineAscent` with a 0 line gap; proportion corrections ride the ordinary edit → save → build → re-bless loop, no code on the numbers.
- The REPL's caret column (`caret × repl.session.view.cell`) is still monospace arithmetic over a proportional face — approximate until measurement is in-language (8.7).
- `font_style` flags (DESIGN.md #23) remain open; neither face ships a bold/italic.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
