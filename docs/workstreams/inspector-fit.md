# Workstream: inspector-fit

Charter (seeded from triage in the primary workspace): make the inspector's frame height true-fit — derived from the selected view's `ui.view.inspector` clause solution and stamped by machinery after every committed batch — retiring the seed-time EXT budget (ADR-0145) and the unpainted band the pane holds below itself.

## Problem

The chrome morph is seeded once at 136×318 (fixed pane 190 + EXT 128, ADR-0145/0148), and by decision nothing writes its height at runtime. Three consequences: a section taller than EXT clips silently at the extension mount (the budget's stated failure mode); almost every selection leaves the unpainted band below the pane's background — dead glass the pane holds over whatever board content sits beneath it, the exact obstruction a right-sized pane would not cause; and the only way to change the budget is a seed edit. ADR-0145 named the height-mechanism question, recorded the triage's disqualifier of stamped resize at every write point (select-gesture staleness), and left the question to the redesign slice. The seam it needs has since landed: ADR-0231's display loop already reacts to committed batches (wakes and quiescent batches), and the machinery-executes-vocabulary precedent (`ment_layer_toggle`, ADR-0076) shows how a driver-initiated write stays a stamped, undoable, in-language transaction.

## Decisions already made at triage (do not relitigate)

- **True fit is the contract, and the product owner named the motivation.** The frame matches its content: frame height = the fixed pane plus the selected view's section extent, floored at the fixed pane alone when there is no selection or no clause (the unpainted band retires by design — a clause-less selection frames exactly the ladder), and capped at the viewport budget above the pane (an overrun still clips — the EXT contract's failure mode lives on as the cap's). The aesthetic requirement is the owner's: the pane must not obstruct the content below it more than its content requires.
- **The mechanism is the post-commit fit pass — not write-point scatter, not a declared attr.** After every committed batch, machinery invokes a fit walk in-language: read the presenting screen's inspector morph and selection; read the selection's view's `ui.view.inspector` clause; invoke it (pure, first-solution, deterministic — the ambient-read posture); measure the section tree's bottom-most extent; and stamp the `ui.morph.size` write only when it differs (no-op suppression, the resize precedent). One seam covers every write point, so ADR-0145's disqualifier dissolves rather than being argued around — there are no per-write-point resizes to go stale. The selection-funnel alternative (a standard selection writer that also fits) is not built; the funnel-only lean discussed at triage is superseded by this decision.
- **The fit is derived, never declared.** No `ui.view.inspector_height` attr: the needed height is a function of the clause's solution over the checkout, not a per-view constant — the bitmap editor's encoding-conditional section (mono1 has no color row, ADR-0227) is the shipped counterexample — and a declared height would store what the clause derives, against the sections-vs-morphs line. The measure runs at command time from the same clause solution the paint will use: one source of truth, invoked twice.
- **Undo-grouping debt is accepted and tracked.** A fit that changes something stamps its own transaction after the gesture's — one gesture, two undo steps — until #0f6ca5b1ed9e (undo effect grouping) lands. The ADR states the interaction; no grouping work happens in this range.
- **EXT and the seed band retire; the viewport stands.** The seed sizes of both chrome morphs become mere initial values; EXT stops being a contract, and the ADR-0145 amendment states what replaces it (the cap). `ui.screen.size` stays 480×408; the cap derives from the pane's position and the viewport with the ten-pixel margin invariant re-stated.
- **The dark twin fits the same walk.** `demo.morph.chrome.dark` is non-interactive presentation for the golden, but its height is the same derived fact about the same clause; the pass fits every screen's inspector morph, not the root's alone.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The trigger seam.** Ride ADR-0231's post-batch display-loop pass (the fit invoked in-language where the loop already re-renders), or a dedicated wasm export the worker calls after each commit? The lean is the display loop — no new ABI surface — with the ordering constraint stated: the fit must land before the frame's next paint so no clip flash shows a stale height. Termination must be argued: the fit's own commit re-enters the pass and must no-op-suppress to closure.
- **The measure.** The walk's definition over `ui.section` values: bottom-most extent as max over the tree of (y + height), extension-local; what a child exceeding its parent's declared size contributes; whether the clause's one section bounds the walk (loose siblings fault) and what a failing clause yields (the floor); the bottom padding constant, if any, between the measured extent and the frame edge. And the home: the lean is stdlib `ui.*` vocabulary over `ui.section` values (the type the emitter already decodes), the pane and the fit command staying demo.
- **The fit command's shape.** Name, subject (the screen? the inspector morph?), the retract-carried size write, and where the guard lives (no selection / no clause / failing clause → the floor). The lean: a demo-level typed command, `demo.inspector.*`, one stamped transaction, no-op-suppressed.
- **Liveness corners.** Batches committed while chrome is hidden (the Cmd/Ctrl+I posture — state is truth, the pass still runs, the hidden pane's height is right when chrome returns); screens other than the presented one; the select-mode posture (bar and ring paint the fitted frame like any resize, machinery-owned, no new posture); the pan clamps (chrome does not feed them — the ADR confirms).
- **The churn inventory.** Both screen goldens re-bless (chrome height varies with the selection); board-carrier goldens stand (chrome suppressed); the pinned seed sizes and fixed child lists in the demo tests re-point; the ADR-0190/0260 shadow arithmetic (the outset L follows machinery's frame, so a fitted height should come free — the ADR confirms).

## Slices

1. **ADR: the fit pass** — the trigger seam, the measure's definition and home, the fit command's shape, ordering/termination/liveness, the ADR-0145 amendment (the deferred question resolved), the ADR-0231 relationship, the undo-grouping debt.
2. **ADR: the fit geometry** — floor/cap/clamp as numbers, the seed retirement for both chrome morphs, the viewport stance, the shadow/ring consequences, the golden and pinned-test inventory.
3. **Vocabulary + landing** — the measure helper and the fit command with executable tests (no-op suppression included: a batch that does not change the fit commits nothing from the pass); the machinery/driver hook; the seed re-point; every pinned test re-pointed.
4. **Driver + docs** — driver tests through the real delivery path (fit after a selection change, after an extension param write, after an out-of-band batch — the encoding-flip scenario: a REPL transaction flipping the selected bitmap editor's subject to mono1 shrinks its section); goldens re-blessed; browser.md's pane paragraphs; DESIGN.md's ADR index; backlog closeout (#cfa020ef6d80 closes or carries remainders; ADR-0145's follow-up fully out of prose).

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Slice 3 touches `src/runtime.rs` (the machinery hook), so the wasm rebuild applies from slice 3 on: `bin/build-dist` + `node web/smoke-node.cjs`. Golden drift is intentional and scoped: slices 1–2 expect none, slice 3 expects none (the no-op suppression test _is_ the check), slice 4 re-blesses the two screen goldens; reconcile at closeout.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for the reserved range; backlog drain recorded.
- `docs/browser.md` — the layered-interaction inspector paragraph (the extension band's EXT-128 posture replaced by the fit contract) and the ADR-0145 cross-references the mechanism supersedes.
- `docs/stdlib.md` — the `ui.section`-family summary grows the measure helper, if it lands as stdlib `ui.*` vocabulary.
- `docs/adr/0145`, `docs/adr/0148`, `docs/adr/0231` — amendment notes as the reserved-range records direct.
- `src/runtime.rs` — the machinery hook and tests. `mnt/stdlib/ui.mnt` — the measure helper (lean). `mnt/demo.mnt` — the fit command, the seed re-point, the pinned-test re-points. `docs/screenshots/` — the two screen goldens re-blessed.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/inspector-fit.md` is this charter (status recorded at merge).

Status: merged into main on 2026-12-20.
