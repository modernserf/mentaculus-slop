# Workstream: param-inspector

Charter (seeded from triage in the primary workspace): pass through the views that declare `ui.view.param` params, decide which are user-adjustable presentation, and mount each adjustable one in its view's `ui.view.inspector` section — first examples `bitmap.scale()` (zoom) and `pattern.scale()` (backlog #c8649c827837).

## Problem

Views own state through declared params (ADR-0080) and can mount their own editor section in the inspector pane (ADR-0144/0145); the pane's true-fit pass (ADR-0261/0262) sizes the mount automatically. Coverage is uneven: `db.command` has a label field and a style picker (ADR-0146), the demo pixel editor a tool/zoom/color panel (ADR-0227), `demo.match3` a tileset picker — but several views declare user-facing presentation params with no surface anywhere: the plain `bitmap` view declares `bitmap.scale()` (default 1), so zooming a bitmap morph means the REPL or a datom edit; `pattern` declares `pattern.scale()` the same way; `db.doc.view` declares three style params (card/heading/body) that every topic doc and caption wears; `db.query` declares filter/limit/select. The params are the interface (ADR-0080), the inspector clause is the mount, the fit pass absorbs the height — the work is deciding, per view, which params a user may adjust, and landing the sections.

## Decisions already made at triage (do not relitigate)

- **The pass is per-view decision plus landing, recorded in one ADR.** For each view declaring params: adjustable presentation params get an inspector surface; view-internal state and machinery-owned geometry stay out by contract, not by oversight.
- **Excluded by contract**: edit-state params — the `*.buffer`/`.caret`/`.anchor`/`.error`/`.focus`/`.rows` families and `string.editor.scroll`/`.column` (view-internal, the ADR-0082/0248 edit model); machinery-owned geometry (`ui.board.viewport`); picker configuration (`ui.picker.rows`/`.select`/`.label`/`.mark` — mounted by opening commands, not user-tuned).
- **In scope for certain**: `bitmap.scale()` and `pattern.scale()` — zoom steppers on the ADR-0227 recipe (`ui.button.mini` `-`/`+`; the editor's doubling/halving walk is the precedent for a bounded step walk), one stamped declaration-guarded `ui.view.param.set` per click.
- **Decided in the ADR**: `db.doc.view`'s three style params (the lean: yes — a style picker per slot over style entities, the ADR-0146 style-picker precedent; captions and topic docs are the everyday consumers); `db.query`'s `limit` (the lean: a numeric stepper) and `filter`/`select` (the lean: stay out — query authoring belongs to the stored-query editor, #8b865df6910d, and the record states that boundary); the demo views' remaining params (`demo.slideshow.*`, `demo.palette.*`, and friends) audited under the same contract.
- **No new component vocabulary is the lean.** The sections compose existing presets — `ui.button.mini` steppers, the row-table picker — exactly as ADR-0227 did; a shared stepper abstraction is built only if the ADR finds the duplication intolerable. The slider (ADR-0176) exists for continuous values; zoom steps are discrete, so steppers win the lean.
- **Defaults render byte-identically.** Every param declares a default and a generated create writer writes none, so a section's presence changes no rendering — only goldens whose depiction gains chrome change, verified by drift.
- **The morph tier's field work is not this.** In-palette value/view/geometry re-pointing fields are #1014f622dab4; this pass is per-view param sections under the ladder's fixed tier.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The adjustable contract's wording.** What qualifies: presentation-affecting (render output changes), typed (the declaration carries the type), defaultable (absence renders the default), gesture-shaped (one `ui.view.param.set` per gesture, no streaming). The ADR-0146 editor and the ADR-0227 panel are the worked examples the contract generalizes.
- **The inventory decisions.** Per view: the params ruled adjustable, the surface shape (stepper or picker), the bounds (zoom's range; limit's floor), and the excluded list with reasons. The `db.doc.view` style pickers need a rows query per slot — which style entities are enumerable (`ui.doc.style.*`, the rect/line/text families) and the picker config per slot — an ADR detail.
- **Section layout and the fit pass.** Each section's card geometry follows the ADR-0227 panel precedent (136-wide cards); the fit pass (ADR-0261/0262) sizes the pane — confirm no fixed-height assumptions remain under the mounted sections.
- **Test shape.** Executable clause tests per section (the glossary's clause-test convention): each surface's command expansion, the declaration guard rejecting undeclared params, and the guard that a view without a selection mounts nothing (the ADR-0144 presence contract, no new machinery).

## Slices

1. **ADR: the pass contract and inventory** — the adjustable contract; the per-view decisions (`bitmap`, `pattern`, `db.doc.view`, `db.query`, the demo audit); the boundary statements (#8b865df6910d, #1014f622dab4); the component stance.
2. **Landing: standard views** — the `bitmap` and `pattern` zoom sections, the `db.doc.view` style pickers, and `db.query`'s limit per the record; executable clause tests; goldens per drift.
3. **Landing: demo views + docs** — the demo-view outcomes per the record; `docs/browser.md`'s per-view paragraphs gain their inspector sentences; `docs/stdlib.md`'s gloss rows if entry prose changes; DESIGN.md's index; backlog closeout (#c8649c827837 closes or carries; the #8b865df6910d boundary noted there if the filter/limit decision lands); full gates; golden reconciliation.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. No `src/` changes expected — the sections are `.mnt` clauses and the machinery already routes `ui.view.inspector_handle` — so no wasm rebuild unless the record says otherwise; golden drift is intentional and scoped to depictions that gain chrome, verified per slice.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index row for the reserved range; backlog drain recorded (#c8649c827837).
- `docs/browser.md` — the standard-view paragraphs the landed sections belong to; the demo content section for demo-view outcomes.
- `docs/stdlib.md` — gloss rows for entries whose doc prose changed.
- `mnt/stdlib/*.mnt` — the `ui.view.inspector`/`ui.view.inspector_handle` clauses and params per the record; `mnt/demo.mnt` — demo-view sections per the record; `docs/screenshots/` — re-blessed goldens per drift.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/param-inspector.md` is this charter (status recorded at merge).

Status: merged into main on 2026-12-20.
