# ADR-0207: The history view and the one-gesture undo

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

ADR-0068 made the stamped-command walk queryable and ADR-0150 opened the demo's maintained-datom history menu, but the stored-query history view over the log (backlog `#c67190eecdcd`) had no query, no view, and no undo gesture. ADR-0205 landed `db.tx.undo` and ADR-0206 landed the log-order, tx-datom, as-of, and timestamp reads it and the view need. This record decides the view's ident and placement, row shape and ordering, filtering, the click execution path, and the v1 conflict/no-op rendering.

## Decision

1. **Two entities under `db.tx.*`.** `db.tx.history` is the stored query: a `db.query()` member with `db.shape([])` whose `db.query.rows(row)` clause enumerates the rows in contractual log order via `db.tx.log(txs)`, `list.member(row, txs)`, and `db.datom(db.tx.command(row, _))`. Boot/genesis transactions carry no stamp and are not rows; boundary-internal stamped writes (`:load`, definitions, glossary loads) are rows and undoable like any data. `db.tx.history.view` is the standard `ui.view()` entity (`ui.view.of(db.tx.history())`); `db.tx.history.label(s, tx)` is the pure row-label clause (stamped time in unix milliseconds, command display rendering via `string.display` as intent, effect-datom count from `db.tx.datoms`). Placement follows ADR-0073: the history view rides `db.tx.*`, not `view.*`.

2. **Row shape and order.** A row is the transaction id (the handle undo takes). The stored query emits rows in contractual log order (ascending, via `db.tx.log`); the view reverses them and renders newest-first, one 14-logical-pixel body-band row per transaction under a full-bleed card. Re-render is the standing render-loop liveness (ADR-0054) — no subscription machinery.

3. **One-gesture undo click.** The view's capture set is `{pointer.down, click}` (the authoring rule). On a click, the handler re-runs the query, reverses rows, hit-tests `db.query.row_at(tx, rows, y)`, and executes `db.tx.undo(tx)` through `db.command.execute` — one gesture, one stamped transaction. The no-op veto is silent: `db.command.execute` has zero solutions, the handler still succeeds and nothing commits. No confirmation or expansion step; the row click is the action.

4. **v1 conflict surface is loud at the boundary; explicit resolution stays language-level.** A conflicted undo commits nothing and throws the engine's `db.error.constraint` at the boundary; the history view does not auto-pick or open an in-view resolution wizard in v1. The explicit path is `db.tx.undo.resolve(target, resolution)` (ADR-0205 decision 3). In-view resolution controls and conflict rendering are deferred to a new backlog item; dangling-reference hints remain out of scope and deferred likewise if wanted.

5. **No demo/gallery wiring or goldens in this record.** The history view is standard vocabulary: any morph whose value is `db.tx.history()` and view is `db.tx.history.view` presents it. No board, gallery exhibit, or screenshot golden is added, so existing goldens stay byte-identical. The demo-level `demo.nav.*` clauses are not promoted here: ADR-0150's menu reads the maintained `ui.screen.history` datom, not the stored query, so the view is not a second consumer of those clauses; promotion and pre-move pan fidelity remain in the trimmed `#c67190eecdcd`.

## Amendment (2026-12-16)

1. **Rows are bounded by the morph height.** Rendering every stamped transaction slowed the browser badly once the log was long, so the render and the handler take only the newest `floor(h / 14.0)` rows from the stored query (the 14-logical-pixel body band the morph actually shows); the query itself and its contractual log-order rows are unchanged.
2. **Row labels drop the timestamp.** `db.tx.history.label(s, tx)` renders the command intent and effect-datom count only, with no stamped time; `db.tx.at` remains an engine read surface (ADR-0206) but the history view no longer consumes it.

## Amendment (2026-12-16, inspector undo button)

The history view gets its demo wiring after all: the inspector's create row gains an **undo** button (`demo.inspector.create_row`, right column x 84–124, always enabled) whose dispatch mounts `db.tx.history.view` showing `db.tx.history()` screen-parented at the top-left, `size(240.0, 140.0)` — ten 14-pixel row bands — selected with the `ui.screen.mode` handoff riding (`demo.history.view.open`). Decision 5's "no demo wiring or goldens" is amended accordingly: the chrome change re-blesses the two screen goldens only. Find collapses to the middle column (x 46–82, 36 wide) beside new, per the ADR-0148 amendment below.

## Amendment (2026-12-20, standard morph scroll virtualization)

[ADR-0279](0279-the-morph-scroll-offset.md) (with [ADR-0281](0281-wheel-plumbing-and-extent.md) and [ADR-0282](0282-the-picker-roster.md)) supersedes the 2026-12-16 newest-rows-only amendment. `db.tx.history.view` reads `ui.morph.scroll` and renders only the rows whose 14-pixel bands intersect the offset window, under a fixed card with one armed roster section and an empty extent child spanning `14 · rows` so any row is scrollable; the stored query and full newest-first ordering are unchanged. Untagged clicks map `y + scroll_y` into `db.query.row_at`; tagged row clicks still use the rendered anchor tag. Render cost is bounded by the visible window regardless of log length.
