# Workstream: drop-targets

Charter (seeded from triage in the primary workspace — the drag & drop discussions already in @, including the gesture-feedback triage's derived-vs-stored prose): give the environment drag & drop in both directions — tear-off (derived content leaves views as fresh morphs) and drop-accept (views accept values onto themselves) — with `demo.db.entity.table` as the first consumer exercising both.

## Problem

The environment has no drag & drop of content. Stored morphs move by drag (ADR-0061/0074) but nothing pulls _derived_ content out of a view — a query row, a table cell — and nothing accepts a dropped value onto itself. The two half-steps exist as precedents waiting to be unified: the select-mode press is machinery-implemented from data (ADR-0070) but only ever selects or moves whole morphs; the pure-local move gesture gives views a machinery-painted drag ghost for free (ADR-0061, capture-keyed, works in browse); the drop-target rule for embed windows exists machinery-side (ADR-0104 decision 4, mirrored in-language by ADR-0134's put); and the type machinery for acceptance is landed (`type.check`, WORKPLAN 8.8; `ui.view.fits`, 7.31).

The first consumer is a new demo view that needs both directions in one surface: `demo.db.entity.table` — an entity's ID as the top row, then a two-column attr/value table rendered as code — whose cells tear off into morphs of their values and whose cells accept dropped values matching the attr's type.

## Decisions already made at triage (do not relitigate)

- **The tear-off is a declarative drag prop, not a handler.** Select mode masks all view-bound events (ADR-0070 — no view handler runs, period), so per-cell draggability must be data the machinery reads: the render stamps each draggable cell section with a non-paint prop (the `ui.section.caret` precedent — machinery-read, non-paint; the emitter/wire carry the `ui.section.tag` path) carrying the cell's value and the resolved tear-off view, fully computed in the render's pure code. The "entity → another `demo.db.entity.table`, else `value()`" policy lives in the render and is recomputed every render like everything else.
- **The select-mode press gains one branch.** Hit-test inside the frame (existing routing): the grabbed section carries the drag prop → tear-off drag (machinery ghost, the ADR-0061 1-logical-pixel outline to start); absent → select/move the whole morph exactly as today. Pressing the border/padding/ID row arranges the table; pressing a cell pulls content out of it. (The ID row is draggable too — value the entity, view `demo.db.entity.table`.)
- **Release over the empty presented board spawns a morph.** A standard spawn command — mint the morph id at the gesture (ADR-0112/0133's call-site rule; machinery as call site, the `pan_screen` precedent for machinery-executed commands), `ui.morph.value` the stamped value, `ui.morph.view` the stamped view, position the snapped release point. One transaction, stamped, undoable.
- **Acceptance is a view clause, not static per-frame declarations.** The first consumer's acceptance is per-cell ("the type the cell accepts comes from the attr's type"), known only at render/query time — so the drop contract is a third view clause beside `ui.view.render`/`ui.view.handle`, taking the target morph, the target-local point, and the dropped value. The clause recomputes the target's geometry in-language and hit-tests (the `db.query.row_at` pattern — pure reads, deterministic), reads the attr's `db.attr.type`, checks `type.check` (landed), and yields the action: a command head whose batch the drop executes (the ADR-0134 ride-another-command's-batch-clause pattern). A static whole-frame declaration (`ui.view.drop(expr)` sugar) waits for its consumer.
- **Failure declines silently.** A non-fitting drop commits nothing — the fits-guard posture — and does NOT fall through to spawn. Predictability: a drop tells the user where things land.
- **Zero-delta release on a cell is nothing.** The ADR-0070 zero-delta suppression; a cell click does nothing in v1 (the table is read-only in browse — cells capture nothing there, the view event-transparent like `db.entity`).
- **Card-many attrs: a drop replaces the whole set.** The per-attr set-replace wholesale shape (ADR-0082); per-datom splicing waits for a consumer.
- **Copy semantics v1.** The source is untouched; move semantics (option-drag, composing a source retraction) waits for a second look.
- **No accept cues in v1.** Per-cell acceptance evaluation during a drag is interpreted code per paint; whole-morph cues and per-cell highlight join the gesture-feedback line's paint-time gesture chrome later. Decline is the absence of a cue, so v1's silence is honest.
- **The table view spec** (the consumer, fixed at triage): `demo.db.entity.table`, a view of any entity; the entity ID the top row (through `uuid.format`, the editor's identity-row shape); below it a two-column table — attr (canonical source form) and value (`string.render.pretty` — the readable code form) — one 14-logical-pixel body band per datom in `db.datom` EAVT order (the source view's determinism rule); the left column's width a declared view param, default 100 logical pixels; the right column the remaining width; solid borders around the table and the cells, 4-logical-pixel gaps between cells and padding inside the container; the chrome demo-owned style entities (the restyle-the-entity precedent). Rendered via the shared layout predicates where they fit, section sections otherwise.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Drag prop shape.** The prop's name and arity, where it lives in the section vocabulary, whether the machinery validates it, and how the value+view pair rides (embedded in the prop vs. stamped separately). Note the value is derived per-render — it must ride the prop, not a datom read. Precedents: `ui.section.caret` (machinery-read, non-paint), the emitter/wire path section-tags is building for `ui.section.tag` (coordinate the carry; whichever workstream lands second reuses the first's wire extension).
- **The release rule's composition and precedence.** How spawn and drop share the frame resolution (the deepest morph frame containing the release point — the ADR-0134 walk's shape, machinery-side); what happens over an embed window (the structural mount is landed and load-bearing — does an embed frame also run its view's drop clause? the lean: embed mount wins, drop clauses apply to non-board views, recorded not assumed); and the coordinate story (the drop clause's target-local point — machinery converts down the target chain, the ADR-0134 arithmetic).
- **The drop clause's contract details.** Solution discipline under the single-solution executor; failure semantics inside the clause (absence vs. `fail()`); whether the clause runs under the render contract (pure) or the handle contract (the lean: pure — acceptance is a read, the action is data the machinery executes); and the spawn command's vocabulary placement (standard `ui.` vs. demo — the second-consumer rule: the first consumer is demo-level, but the machinery executes it, which argues standard).

## Slices

1. **ADR: the drag prop and the tear-off gesture** — the prop, the select-mode press branch, the ghost, the standard spawn on empty-board release; amendments recorded for ADR-0070 (the press branch) and ADR-0061 (the machinery drag reused for value-carrying gestures).
2. **ADR: the drop clause and the release rule** — the third view clause, the frame resolution and precedence, `type.check` acceptance, the action-command execution, the silent decline; the table view's spec pinned as the reference consumer.
3. **Machinery** — the prop end to end (emitter/wire/driver), the select-mode press interception, the tear-off ghost, the spawn and drop execution paths, driver tests through the real delivery path (the 7.31 pattern).
4. **The view** — `demo.db.entity.table` (render, param, style entities, drop clause), the demo specimen entity + gallery board placement, goldens, driver tests for both gestures (tear-off to empty board; drop of a fitting and a non-fitting value).
5. **Docs** — `browser.md`'s two-regime drag map (stored-morph drags in select mode; view-carried drags the prop enables; the tear-off/drop vocabulary — "tear-off" not "promotion", ADR-0073 owns that word), the derived-vs-stored prose's tear-off section linked, DESIGN.md open-question sync, WORKPLAN row.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines for the ADRs landed from the reserved range; open-question sync.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/browser.md` — the two-regime drag map, the `demo.db.entity.table` standard-view paragraph (the demo views' section), the derived-vs-stored policy prose.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.

Status: merged into main on 2026-12-11.
