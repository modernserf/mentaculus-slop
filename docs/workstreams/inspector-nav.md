# Workstream: inspector-nav

Charter (seeded from triage in the primary workspace — supersedes the abandoned `cell-gestures` workstream and backlog #d384d594a0c4): the inspector becomes the one navigator for the presentation hierarchy — **screen → board → morph → view** — with each level a picker bound to one state atom, mutation on explicit routes (`edit`, `+`, drops), and a stored active-screen marker.

## Problem

The inspector's fixed tier is still ADR-0148's cells: the board cell opens the history menu, the value cell's click branches into the value's editor (`demo.value.edit`), the view cell re-points the view, `+` adds a presentation, and `edit morph` opens the entity editor over the selection. The hierarchy stops at the board — the screen is the fixed `ui.screen.root` singleton the driver presents — and the cells are click-only glass. The abandoned `cell-gestures` pass implemented a value picker whose pick re-pointed `ui.morph.value`; that model was rejected. The triage insight: **pickers navigate, edit routes mutate** — value is a morph selector, `edit` and `view +` are the two routes to modifying the selected morph's contents, and the screen joins the hierarchy as a stored active screen.

The fixed tier becomes: mode toggle; screen picker; board picker (history, for now); back/home/forward; new/find/undo; rule; value picker + `edit`; put/copy/close; view picker + `+`; the selected view's inspector extension below.

## Decisions already made at triage (do not relitigate)

- **The row order is the contract.** Top to bottom: mode toggle; screen picker; board picker; back / home / forward; new / find / undo; a rule; value picker + `edit`; put / copy / close; view picker + `+`; the extension band. Exact coordinates, widths, bands, and rules are the layout ADR's.
- **Screen is a real tier, stored in the database.** `ui.screen.active`-style presence marker attr with `db.constraint.one()` + `db.constraint.unique()` and the attr's own 0-item box as value: at most one entity can carry it (a swap transaction carries the retract and assert together; `check_constraint_unique` folds same-batch retracts, so old→new succeeds as one stamped transaction). Absent marker means `ui.screen.root`. The driver resolves the active screen per assembly; `set_presented` stays the golden/test override. Per-screen state (board, selection, mode, history, origin, theme, hidden layers) rides along because it is already stored on the screen entity. Each screen owns its chrome morph (root has `demo.morph.chrome`, dark has `demo.morph.chrome.dark`); screen creation is out of scope.
- **Board row stays the history menu.** ADR-0150's menu is unchanged; back/home/forward unchanged. The all-boards roster is deferred to [#85ca66ec3ac0](../backlog/85ca66ec3ac0-board-picker-all-boards.md).
- **Value cell = morph picker, not an editor.** Its click opens a picker over **the selectable morphs** — the presented screen's selectable closure: screen-parented morphs, the presented board's morphs, and recursively morphs of boards actually embedded under `ui.board`; `ui.view.palette`-skipped views are excluded, and a cycle-degraded embed contributes nothing. Picking runs `ui.screen.select` (the selection moves); it never changes the selected morph's `ui.morph.value`. The field still displays the selected morph's value (`string.render`).
- **`edit` and `view +` are explicit content routes.** `edit` edits the selected morph entity (its attrs, `ui.morph.value` included — `demo.morph.edit`'s `db.entity.editor` target). `view +` stays ADR-0187's add-presentation: a new morph with the same value under the chosen view; picking an editor view is one workflow among many, not a special case. No editor detection, no value-entity editor branch: `demo.value.edit` and its dispatch clause retire.
- **View cell unchanged.** The view cell still re-points the selected morph's view (ADR-0172, `demo.morph.view.as`) and `+` keeps ADR-0187's add intent (`demo.morph.view.add`); `+` is not re-routed through `edit`.
- **Drag/drop stays in scope as the cells' second gesture.** ADR-0273's zero-delta tear click is landed and lets a clickable cell also be a drag source; drops onto the pane remain view-side (`ui.view.drop` on `demo.inspector`). Per-cell drag payloads and per-region accept commands are decided in an ADR; the rejected value-re-point pick is not assumed to return through drops.
- **Mode-free activeness holds.** Controls act on the selection/state they display, never mode (ADR-0085); a damaged selection keeps controls enabled and no-ops one read deep, while no selection renders the captureless-disabled empty state (ADR-0148's convention). The find seat stays reserved/captureless-disabled (#0bc4de95e55b).
- **Scope boundaries.** All-boards picker deferred (#85ca66ec3ac0); screen creation/new-screen management out of scope; find/search stays #0bc4de95e55b; in-palette view-editing fields stay #1014f622dab4; `ui.view.create` stays deferred (ADR-0181); the editable entity table (#789314146e4e) is not touched (its select/input grammars are a visual reference only).

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the leans)

- **ADR: the active screen** — attr and command names/types; screen roster membership (stamp `db.schema(ui.screen())` on real screens — root, dark root, fixtures, future screens — or another marker); absent-marker fallback and malformed multi-marker posture; driver read seam and browser/wasm consequences; what the screen row displays (label/ident fallback); chrome-per-screen behavior when an active screen has no inspector morph; whether `activate` normalizes the marker.
- **ADR: the inspector hierarchy** — the fixed-tier row geometry and visual grammar (selector chevron vs rounded action buttons; bundled-face glyph availability for the chevron; `edit` vs `edit morph` label and tag keying); the value+edit split widths and row order; whether the eight-row layout holds the 190 fixed pane and the extension origin/fit; empty and damaged states; dispatch roster/keying and retired `demo.value.edit` clause; the full pinned-test and screen-golden churn.
- **ADR: the morph picker roster** — the exact selectable-closure walk and ordering (screen chrome vs base board vs embedded sub-boards; cycle guard; palette skip); row labels (window-bar label walk ADR-0257 versus `string.render` of the value), duplicate disambiguation, current-row mark, the inspector's own row; picker config/mount/pick (the `ui.picker` / `ui.picker.run` shape, close, selection command, any handoff); overflow density at home scale (home carries ~30+ morphs) — coordinate with `morph-scroll`'s picker roster scrolling (ADR-0279) or record the approved alternative; no second scroll mechanism.
- **ADR: cell drag/drop** — which cells stamp `ui.section.drag` and what each carries (screen/morph/value/view refs); each region's `ui.view.drop` accept command (screen activate, history/navigate, morph select, view re-point — no value mutation unless ruled); the shared geometry walk for hit-testing; decline over dead space and composition with the screen landing policy; zero-delta click coexistence; one stamped transaction per accepted drop and its audit shape.

## Slices

1. **ADRs + docs skeleton** — land the reserved records (active screen, inspector hierarchy, morph picker roster, cell drag/drop; any fifth record the triage names); update DESIGN.md's ADR index rows and backlog pointers.
2. **Screen tier vocabulary + driver** — the active-screen marker attr and constraints, the activate command with swap/no-op-suppression, screen roster/schema stamping, the driver's active-screen read with root fallback (`src/runtime.rs`), golden `set_presented` untouched; executable tests for swap, no-op, absent fallback, undo/audit; wasm rebuild included.
3. **Inspector fixed tier re-flow** — the new rows and geometry, selector/screen row painting and picker, value+edit row split, action row move, view/+ row; dispatch clause roster and tag keys; `demo.value.edit` retirement; demo docs/tests/glossary; pinned tests and goldens reconciled.
4. **Morph picker** — the selectable-closure roster walk/config, labels and order, pick executing `ui.screen.select`, the no-selection/damaged states, overflow handling per the ADR (sequenced with `morph-scroll`'s picker slice if needed); executable tests and driver-level delivery test.
5. **Cell drag/drop** — the pane's `ui.view.drop` clause and per-region accepted commands, cell drag stamps, zero-delta click path through the real routing, tests for accept/decline and screen-landing composition; goldens re-blessed only where paint drifts.
6. **Closeout** — driver/e2e tests through the real delivery path for screen switch, morph pick, view pick/+, edit, and drops; goldens reconciled; `docs/browser.md`, `docs/stdlib.md`, DESIGN.md sync; backlog #d384d594a0c4 closed and any newly discovered remainders minted; charter status recorded at merge.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Because `src/runtime.rs` changes (active-screen read) and the wasm/web shell is affected: rebuild the wasm core and run the browser/smoke probes; re-bless the screen goldens and every golden whose drift is real.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for the reserved range, glossary summary rows, backlog index sync.
- `docs/browser.md` — the screen/active-screen paragraphs, the inspector pane paragraph (fixed-tier rows, pickers, edit/+, drag/drop), the picker vocabulary if config changes, the delivery/selection paragraphs if handoff changes.
- `docs/stdlib.md` — `ui.screen.active`/activate and any new picker/roster vocabulary rows.
- `mnt/stdlib/ui.mnt` — marker attr, command, roster helpers/picker configs; sorted entries and executable tests.
- `mnt/demo.mnt` — inspector fixed-tier helpers/render, dispatch, picker configs, focused demo rows; `src/test_fixtures.mnt` if fixture screens/boards change.
- `src/runtime.rs` — active-screen resolution and driver tests; `web/` only if the shell needs the resolved screen; `docs/screenshots/` re-blessed only for actual drift.
- ADR amendments as the records direct (at least ADR-0147/0148/0149/0150/0186/0187; ADR-0054 for the active-screen read).
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/inspector-nav.md` is this charter (status recorded at merge).

Status: merged into main on 2026-12-20.
