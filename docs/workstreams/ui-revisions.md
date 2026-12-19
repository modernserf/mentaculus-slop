# Workstream: ui-revisions

Charter (seeded from triage in the primary workspace): three UI revisions draining from the type-boards redesign ([ADR-0253](../adr/0253-type-boards-and-doc-captions.md)–[ADR-0256](../adr/0256-type-board-rename-and-merge-map.md)) — the select-mode window bar titles the presented entity by name instead of flooding with flattened `db.doc`; scrolling boards keep a half-viewport of reachable board past their furthest morph; captions render under a dedicated smaller header style instead of the doc heading. Three records, three code slices, one re-bless pass.

## Problem

- **The bar title names the wrong thing.** [ADR-0250](../adr/0250-window-bar-and-ring.md) decision 1 reads the label from the morph's `db.doc`, flattened. [ADR-0255](../adr/0255-caption-conventions.md) changed what `db.doc` on a morph _means_ — caption prose now lives on the subject morph itself — so select-mode bars carry paragraph prose or, through the fit rule (`window_label`/`bar_section` in `src/runtime.rs`), nothing at all: every animation-board specimen's bar is omitted outright because its caption cannot fit a 32-pixel bar. The title no longer names the window it moves.
- **Boards dead-end at their content.** `presented_extent` — the pure bounding box over the board's morphs ([ADR-0055](../adr/0055-board-plane-viewport-pan.md)) — is the pan clamp's ceiling, so the region past the furthest morph's right/bottom edge is unreachable and edge-hugging content cannot be brought toward center.
- **Captions are typeset as page headings.** Caption headers ride `db.doc.view.heading.style()`'s default `ui.doc.style.heading()` — the headline family's large cut, 32px, a 40-pixel band. The animation board's 88-pixel-tall morph captions retain ~32 pixels of body for ~80 characters of prose (clipped today), and captions render the identical anatomy as topic docs, so nothing distinguishes an annotation from a page heading.

## Decisions already made at triage (do not relitigate)

- **The bar label is a layered name walk.** The morph's `db.label` → the value entity's `db.label_of` (its `db.label`, else its registered `db.ident`) → the view's ident → the uuid. `db.label_of`'s rendered-value fallback is excluded — a bar never carries a rendered value. `db.doc` leaves the walk entirely (ADR-0250 decision 1 amended). The value entity is read through `db.entity`'s subject rule (a ref or 0-item box is the entity; a completed box its head; a non-entity value skips to the view ident). The fit rule stands: measure, then omit outright when the label plus its 4px lead pad does not fit — no ellipsis, no truncation. Expected outcomes, pinned as the slice's acceptance cases: the screen golden's chrome bar stays `demo.inspector` (no `db.label`, no value → view ident); caption morphs title `text` (the board's `db.label`); specimen morphs title their own `db.label` (`looping sprite`, `live`); home's link buttons title their labels instead of `db.command`.
- **The scroll slack pads the interactive consumers only.** The presented extent is padded by half the viewport per axis at the plane paint and `pan_screen`, and by half the embed frame's interior at the embed plane and `pan_embed`; `presented_extent` itself stays the pure bounding box and the golden path keeps transacting the true extent. At max pan the furthest edge sits at viewport center — always half a screen of reachable board past the content, proportional to the viewport by construction. Empty and sub-viewport boards still clamp to 0. The select-mode resize-ring pad stays additive. The client pre-clamp follows for free (it reads the plane's section size); the golden path must be verified a byte-identical no-op via the root-section clip, with the pad gated to the interactive path if that verification fails.
- **Captions get their own header style.** `ui.doc.style.caption()` — a new stdlib role style beside the `ui.doc.style.*` roster: `font.headline.regular()` at 1× (16px), foreground, the same voice as the bar-label and button-label styles. Every `demo.caption.*` morph overrides `db.doc.view.heading.style()` with it — a plain morph datom, the `demo.db.entity.table.column()` override precedent — and the caption morphs' stored sizes stand (the body gains a line; nothing is resized). Defaults are unchanged, so topic docs, the doc browser, and every non-caption `db.doc.view` morph render byte-identically; only the caption-bearing board goldens move.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The bar-label record.** The walk's precise order, degradation, and the subject-rule reading of `ui.morph.value`; what a copied morph's bar shows (copy keeps `db.label`, so the title rides along — confirm against `ui.morph.copy`'s semantics); which tests re-pin (`window_bar_label_fits_or_is_omitted` and the bar rows of the differential corpus); the amendment text for ADR-0250 decision 1 and `docs/browser.md`'s chrome paragraphs.
- **The pan-slack record.** Amend [ADR-0055](../adr/0055-board-plane-viewport-pan.md) in place vs. a new record referencing it; where the pad is computed (the driver render's extent reads vs. an explicit pad parameter threaded to the four consumers); the golden-clip verification's result and the gating mechanism if it is not a no-op; embed inclusion (in, half-interior) recorded as decided; the far-marker pan test's new expectation and the e2e scroll assertions' updates.
- **The caption-style record.** Amend [ADR-0255](../adr/0255-caption-conventions.md) vs. a new record; the new entity's `db.id` and doc text; the scope decision recorded (all `demo.caption.*`, uniform; topic docs keep the heading default); the re-bless roster (every caption-bearing board golden, wholesale intentional churn per [ADR-0065](../adr/0065-gallery-boards.md)'s posture).

## Slices

1. **ADRs** — land the three reserved-range records (bar label, pan slack, caption style); update `docs/DESIGN.md`'s ADR index; note any backlog rows the records touch.
2. **Bar label** — the layered walk in `window_label` plus the `Ids` field for `db.label`; the bar tests re-pinned; confirm the screen golden is byte-identical; ADR-0250 amendment note and `docs/browser.md`'s chrome/gesture paragraphs.
3. **Pan slack** — the four padded consumers (plane paint, `pan_screen`, embed plane, `pan_embed`); the far-marker pan test; the client pre-clamp verified in agreement and e2e scroll assertions updated; the golden no-op verification (gate the pad if it fails); ADR-0055 amendment and `docs/browser.md`'s pan paragraph.
4. **Caption style** — `ui.doc.style.caption()` in `mnt/stdlib/ui.mnt` (sorted, documented, tested); the `db.doc.view.heading.style()` override on every `demo.caption.*` morph in `mnt/demo.mnt`; re-bless the caption-bearing board goldens; ADR-0255 amendment, `docs/browser.md`'s caption sentence, and `docs/stdlib.md`'s style-roster row if it enumerates the roles.
5. **Closeout** — full-gate pass and golden reconciliation; `docs/browser.md` cross-reference sweep (any paragraph still describing the doc-flattened bar label or the tight pan clamp); drain remainders on merge — named reopen conditions into backlog items or a recorded "none remain"; record the charter status at merge.

## Out of scope

- Label editing on the glass ([#0121594caf87](../backlog/0121594caf87-label-disambiguation-and-editing.md)) and the rest of the window-chrome remainder ([#1ae114b06ae4](../backlog/1ae114b06ae4-window-chrome-remainder.md)) — close box, z-order, hover cursors.
- `db.doc.view` contract changes beyond the caption morphs' heading-style override — no new caption view or wrapper view; links, browse click, and the empty-card degrade stand as [ADR-0200](../adr/0200-doc-views-and-doc-browsing.md)/[ADR-0201](../adr/0201-doc-links-and-browse-interaction.md) decided.
- Pan physics beyond the clamp: momentum, elastic overscroll, and the inner-scrolling experience ([#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md)).
- Any demo content or board-layout changes beyond the caption attr line and what the re-bless exposes.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Slices 2–3 touch `src/runtime.rs`, so the wasm rebuild applies from slice 2 on: `bin/build-dist` + `node web/smoke-node.cjs`. Golden drift is intentional and scoped per slice: slice 2 expects none (the screen golden's confirmation _is_ the check), slice 3 expects none (the clip verification _is_ the check), slice 4 re-blesses the caption-bearing boards; reconcile at closeout.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for the reserved range; backlog drain recorded.
- `docs/browser.md` — the chrome paragraphs (bar label source), the pan paragraph (slack), the caption sentence (header style), and the `db.doc.view` param paragraph if it enumerates override usage.
- `docs/stdlib.md` — the `ui.doc.style.*` roster row for the new caption role, if it enumerates the roles.
- `docs/adr/0250`, `docs/adr/0055`, `docs/adr/0255` — amendment notes as the reserved-range records direct.
- `src/runtime.rs` — `window_label`, the `Ids` field, the four padded extent consumers, tests. `mnt/stdlib/ui.mnt` — `ui.doc.style.caption()`. `mnt/demo.mnt` — the caption overrides. `docs/screenshots/` — re-blessed goldens. `web/e2e/` — scroll assertions, if the verification requires.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/ui-revisions.md` is this charter (status recorded at merge).

Status: triaged 2026-12-20; in progress.
