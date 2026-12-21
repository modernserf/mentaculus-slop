# Workstream: editable-entity-table

Charter (seeded from triage in the primary workspace): phase 1 of backlog #789314146e4e — make `demo.db.entity.table` the editable entity table with a whole-table draft, typed value inputs, attr selects, draft-writing drops, and Commit/Reset in the inspector extension section. Phase 2 (bless the reviewed table as `db.entity`, retire the old read-only view and `db.entity.editor`, rewrite ADR-0082) stays in #789314146e4e and waits for review.

## Problem

Three entity presentations exist: `db.entity` (read-only source view), `db.entity.editor` (editable table over an all-rows-buffered attr-box list with an in-frame action bar), and the demo drop-target view `demo.db.entity.table` (cells tear off and accept drops through ADR-0141/0142). None is the right editable entity table yet: the editor's per-cell model fights complex edits, its actions live in the frame, and the demo table has no edit path. The triage pass settled the interaction model in #789314146e4e: per-datom rows where attr cells are selects and value cells are inputs, edits accumulate in one whole-table draft, drops write the draft, and Commit/Reset live in the inspector extension. This workstream updates `demo.db.entity.table` first so the result can be reviewed before it is promoted.

## Decisions already made at triage (do not relitigate)

- **Whole-table draft, not per-cell submit.** The edit state is a morph-level draft via declared params (the `db.entity.editor` `rows`/`focus`/`error` posture, deriving from the subject when absent). Rows stay per-datom in `db.datom` EAVT order, each row keeping its original attr, current attr, value buffer, and caret/anchor/focus state. Value typing and attr picks both write the draft; Enter never submits; Commit and Reset are the only flush/discard gestures, living in the view's inspector extension section ([ADR-0248](../adr/0248-the-string-editor.md)'s Commit/Reset precedent; absorbing #6df006a61586). A commit flushes multi-cell and multi-attr edits in one stamped transaction. Per-cell marks (edited/error) are render state over the draft.
- **Value cells are typed inputs.** A value cell edits its attr's value expression (the `string.parse.value` round-trip half); Commit type-checks against `db.attr.type` through `type.check` and applies the per-attr set-replace (`demo.db.entity.table.set`'s wholesale shape; card-many replaced whole). Parse/type failures mark the cell and block the commit; all-or-nothing holds. Commit-time `type.check` is a render-time guard; the write path enforces declared `db.attr.type` natively ([ADR-0295](../adr/0295-declared-attr-type-enforcement.md), landed).
- **Attr cells are selects.** `ui.picker` over an attr roster; a pick writes the draft only. Commit re-keys one datom: retract `[e, old_attr, v]` and assert `[e, new_attr, v]` with the same value; card-many and collision constraints decide at commit. **Add attr / Remove attr** are inspector actions and draft mutations (append a blank row / mark rows for retraction), not transactions.
- **Drops edit the draft.** The existing `ui.view.drop` clause keeps the shared cell geometry walk, hit-tests, checks the dropped value through `type.check`, and declines silently on a non-fit; its accepted command writes the value into the draft cell (one stamped transaction on the view's params) instead of replacing the attr's DB set. Commit is the sole writer of the subject's datoms.
- **Drag sources stay.** Cells keep the tear-off stamp (ADR-0141). The zero-delta tear-release click synthesis is landed ([ADR-0273](../adr/0273-the-zero-delta-tear-click.md)), so click-to-edit and select-mode tear coexist on the same cells.
- **No new keyboard shortcuts.** Enter does not commit and no Commit chord is added; Commit's reachability when the inspector chrome is hidden is an accepted gap until keyboard shortcuts are systematized.
- **Phase 2 is out of scope.** No blessing as `db.entity`, no removal of the old `db.entity` view or `db.entity.editor`, no ADR-0082 rewrite, and no registry/board/create-flow re-points until phase 1 is reviewed.
- **Boundaries.** No datalist/combobox unification (deferred); no picker scrolling (#18125cab0e0a); no inspector cell gestures (#d384d594a0c4). (Engine attr-type enforcement landed as [ADR-0295](../adr/0295-declared-attr-type-enforcement.md) after this charter was authored.)

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Cell chrome distinction** — the static affordance separating attr select cells from value input cells (lean: a drawn select marker on attr cells; field chrome on focused value cells, flat text otherwise), the edited and error marks, and how the existing table border style adapts; whether unfocused value cells carry field chrome; affected goldens.
- **Draft params and command vocabulary** — the exact declared params (original attr, current attr, value buffer, caret, anchor, focus, error, etc.), derivation when absent, and the pure batch clauses/commands that mutate the draft; how much of `db.entity.editor`'s row representation is reused.
- **Attr picker config and roster** — the attr roster query (which attrs are listed; how already-present attrs and collisions are treated), the `ui.picker` config and select command writing the table's draft param, and the mount/close path reusing `ui.picker.mount`/`ui.picker.run`.
- **Error attribution** — parse/type failures per cell before commit; how a DB constraint rejection maps to a cell (or a table-level mark) while preserving all-or-nothing and keeping the draft.
- **Inspector actions** — the Commit / Reset / Add attr / Remove attr layout and dispatch in the table's `ui.view.inspector` section (the 136px band), tags and command names, and what Remove attr does for card-many rows.
- **Drop-to-draft command** — how the existing drop clause yields a draft-write command from the shared geometry walk; dropped values are already typed (no parse), and how the cell's buffer text is set and canonicalized.
- **Column-gap drag** — whether the attr-column width drag (the declared param made pure-local draggable, the ADR-0176 slider shape) lands in this workstream or is deferred; the inspector's ±10 steppers already exist.
- **Verification** — driver tests through the real hit-test for click-to-edit, typing, attr pick, drops, Commit/Reset, and error marks; goldens re-blessed for `demo.board.drops` (the table's rest chrome changes) and only where drift is real.

## Slices

1. **ADRs + draft vocabulary** — land the reserved-range ADRs; add the table's declared params and draft/commit/reset/attr-pick/add/remove/drop-write vocabulary with pure batch clauses and executable tests in `mnt/demo.mnt` (stdlib helpers only if promotion-worthy); no UI wiring yet.
2. **Editable render + value editing** — value cells render as the decided input affordance wired to the draft: click focuses and places the caret, typing and key events update the draft, Enter declines, per-cell edited/error marks render, caret hoist picks the focused cell; attr cells render the decided select affordance.
3. **Attr picker + inspector actions** — the attr picker config/mount/pick writing the draft; inspector extension section with Commit / Reset / Add attr (and Remove attr per ADR); targeted tests.
4. **Drops write the draft** — rework the existing drop clause's accepted command to update the draft (same geometry walk, `type.check` acceptance, silent decline); driver tests for fitting and non-fitting drops and for drops with pending draft edits; Commit remains the sole DB writer.
5. **Commit semantics + error handling** — Commit parses edited rows, type-checks, computes retracts/asserts (set-replace and attr re-key), and executes one stamped transaction; Reset discards the draft; rejection/parse errors attribute per ADR; tests for card-many, collision, type failure, all-or-nothing, and undo.
6. **Goldens, docs, backlog sync** — re-bless `demo.board.drops` and any other affected carriers; update `docs/browser.md`'s entity-table and demo-view paragraphs; update `docs/stdlib.md` if vocabulary changed; record phase-1 results and phase-2 remainders in #789314146e4e; mint backlog items for any new deferrals; record charter status at merge.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for the reserved range; backlog index/status sync.
- `docs/browser.md` — the entity-table and demo-view paragraphs.
- `docs/stdlib.md` — if vocabulary is added.
- `docs/backlog/789314146e4e-editable-entity-table.md` — phase-1 landing notes and phase-2 remainders (item stays open until promotion).
- `mnt/demo.mnt` — the editable `demo.db.entity.table`; `mnt/stdlib/*.mnt` only for decided standard vocabulary.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/editable-entity-table.md` is this charter (status recorded at merge).

Status: merged into main on 2026-12-20.
