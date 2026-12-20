# ADR-0267: History undo-unit rows — collapsed group rows and aggregate labels

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

ADR-0207 landed one history row per stamped transaction and a one-gesture row undo. With grouping in place (ADR-0265/0266), consecutive transactions sharing one group token are one undo unit and must present as one row whose click compensates the whole span. This record pins the stored-query row contract, the label recipe, the click path, and the test/golden inventory.

## Decision

1. **The stored query emits one row per undo unit in contractual log order.** `db.tx.history`'s rows clause walks `db.tx.log` in log order and keeps stamped transactions, excluding boot/unstamped rows as before; a transaction carrying the same `db.tx.group` token as its immediate predecessor in the log is a continuation of the previous row and is not emitted. The emitted row value remains the transaction id — the unit's anchor, always its first (earliest log-order) transaction. Ungrouped stamped transactions each emit their own single-transaction row exactly as before; boundary-internal stamped writes and boot exclusion are unchanged. Runs split by any intervening transaction of a different or absent group token (including the same token appearing later) form separate rows.

2. **`db.tx.history.label(s, anchor)` renders the unit summary.** For an ungrouped anchor the unit is its single transaction, preserving the prior label byte-for-byte. For a grouped anchor the clause resolves the run with `db.tx.group.span`, aggregates the effect-datom count across every member transaction via `db.tx.datoms`, and renders the newest member's stamped command as the representative intent, formatted exactly as before: `<intent> -- <total count> datoms` (no timestamp). The representative intent is deterministic and reflects the unit's final intent; multi-command groups with different stamps render the last member's stamp.

3. **The history view collapses rows and clicks execute the unit undo.** The render re-runs `db.tx.history`, reverses to newest-first, caps rows to `floor(h / 14.0)`, and labels each row with `db.tx.history.label(s, anchor)` as before; because the query has already collapsed runs, one row paints per undo unit. The click handler re-runs the query and hit-tests with `db.query.row_at(anchor, rows, y)`. For a grouped anchor it executes `db.tx.undo.group(anchor)` in one gesture through `db.command.execute`; for an ungrouped anchor it executes `db.tx.undo(anchor)` as before (group undo intentionally throws `db.error.not_found` on ungrouped anchors). The no-op veto remains silent and a conflict throws `db.error.constraint` at the boundary unchanged. No new demo board lands; the existing history view tests gain group-row coverage, existing ungrouped tests stay green, and the `demo.board.log` golden is re-blessed only for the updated history doc prose.

## Consequences

**Easier:** the history view shows one row per typed burst/stroke/pair and one click compensates the span; ungrouped rows, labels, and conflict/no-op behavior are unchanged; the query stays pure over the log and metadata exclusions without any group entity.

**Harder:** `db.tx.history.label` now performs a log-order lookup and span scan for grouped anchors; per-member expansion is deferred. Row identity is the anchor's first transaction id, so any consumer wanting a member row after collapse must reopen with a member-expansion design.

**Follow-up work:** per-member row expansion is deferred; keyboard undo/redo targeting (`#b49094bc4d8e`) now has unit rows to consume.

## Amendment (2026-12-19, row-click targeting and pressed feedback)

A screen-parented history view is windowed, so the body's release-inside selection arm executes `ui.screen.select` on `pointer.up` before the `click` event is delivered. Because `ui.screen.select`'s empty batch still commits a stamp-only transaction, every click on an already-selected history morph inserted a new newest row and shifted the query between the render and the click's `db.query.row_at` hit test. Two fixes: the machinery's same-morph selection skips the `ui.screen.select` command outright (no stamp-only transaction), and each history row captures `{pointer.down, click}`, tags itself with its anchor's uuid string, and carries the cell preset's pressed chrome. A tagged click parses the rendered anchor directly (falling back to query hit-testing for untagged clicks), so the click compensates the row actually painted even if a crossing selection transaction lands first; the pressed chrome inverts the grabbed row for the press's duration as gesture feedback, never logged.
