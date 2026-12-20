# ADR-0265: Transaction groups and span undo — `db.tx.group`, grouped execute/commit, and `db.tx.undo.group`

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

ADR-0264 decides undo grouping as optional transaction metadata over unchanged per-event transactions. This record pins the engine plumbing and the compensating command contracts: the `db.tx.group` attribute and its exclusion from the data-state projection, the grouped execute/commit spelling and token propagation through send/commit extents, and the span-compensating `db.tx.undo.group` / `db.tx.undo.group.resolve` commands with shared span helpers.

## Decision

1. **`db.tx.group` is a core-seeded transaction-metadata attr.** `idents::DB_TX_GROUP` (`db.tx.group`) is seeded in the core ident table. On a grouped commit the transaction entity records `(tx, db.tx.group, token)` where token is a ground 0-item box (a uuid value, normally minted by `uuid.now`). `Db::is_tx_metadata` excludes it alongside `db.tx.command` and `db.tx.at` from effect-datom reads and every state projection; it never enters a command batch, command stamp, or `db.tx.datoms` result. Replay preserves existing frames as-is (legacy logs carry no group datom), and boot/ungrouped transactions carry none. Ordinary `db.datom` reads are the read surface — no dedicated native read head is added. Invalid group tokens (non-ground or not a 0-item box) throw `db.error.type_mismatch`.

2. **Grouping rides the existing command box as a trailing argument.** The executor gains a 3-argument grouped spelling `db.command.execute(tx, cmd, token)` and the reserved commit gains a 4-argument grouped spelling `db.command.commit(tx, cmd, batch, token)`; the existing 2-argument execute and 3-argument commit spellings and every command box/batch/stamp are unchanged. `db.command.execute/3` expands exactly like `db.command.execute/2` and hands off to `db.command.commit/4`. A 3-item policy `provide` head on `db.command.commit` still interposes on a grouped 4-item send: head matching unifies the send's first three items and leaves the token in context.

3. **The token travels with the send/commit extent and nested writes inherit it.** While a grouped send is being serviced, the machine carries the active token as execution context; a nested command write (a policy interposition's companion write, a handler send) records that token unless it explicitly supplies its own via the grouped spelling. Its command stamp remains its own. The context is snapshot with choicepoints/tasks and restored when the committed handler or native base handler extent ends, so it never leaks past the gesture. A grouped compensation transaction is itself ungrouped; it records no `db.tx.group`.

4. **A group is a maximal contiguous logged run of one token.** Pure helpers `db.tx.group.run.first`, `db.tx.group.run.last`, and `db.tx.group.span` resolve the run containing an anchor over contractual log order. Same-token transactions separated by any ungrouped (or different-token) transaction form separate runs. `db.tx.group.span` throws `db.error.not_found(anchor)` for absent, unstamped, or ungrouped anchors.

5. **Span compensation shares the three-way algebra with single-transaction undo.** `db.tx.span.compensation(batch, first, last)` reads only the span transactions' recorded effect datoms (`db.tx.datoms`), collects the union of their effect triples, and probes each triple at the pre-span boundary (`A`), the post-last boundary (`B`), and the current state (`C`), computing `U = (B ∩ A ∩ C) ∪ ((A ∪ C) − B)` and the op-tagged diff `C → U` (retracts for `C \ U`, asserts for `U \ C`). Transaction metadata is never probed or emitted. `db.tx.compensation(batch, target)` is the single-transaction wrapper `span.compensation(batch, target, target)`.

6. **`db.tx.undo.group(anchor)` and its resolution sibling are typed commands.** `db.tx.undo.group` is a `db.command()` member shaped `[value()]`: its pure batch clause resolves the anchor's maximal contiguous run, calls `db.tx.span.compensation`, and vetoes silently on an empty batch (`list.cons` guard) exactly like `db.tx.undo`. Clean spans commit one ungrouped compensation transaction stamped with the command box; a constraint-violating compensation reaches commit and rejects with `db.error.constraint` until resolved. `db.tx.undo.group.resolve(anchor, resolution)` is the shape-`[value(), list()]` sibling appending the explicit op-tagged resolution batch in the same transaction; an empty combined batch is a silent veto. `db.tx.undo(tx)` remains per-transaction even for group members. Undo of a group undo is a redo as an ordinary ungrouped transaction.

## Consequences

**Easier:** spans are just wider targets for the same algebra, so clean/no-op/conflict/resolution and self-inverting redo carry over unchanged; handlers thread one optional token from `uuid.now` and nested policy/companion writes inherit it without changing command shapes; existing logs replay untouched.

**Harder:** the machine carries one extra execution-context snapshot through choicepoints and tasks; grouped writes need every path that reaches the commit head to preserve the optional trailing token; the history projection must derive runs purely from the log order and metadata exclusions.

**Follow-up work:** text-burst wiring and gesture tokens are recorded in ADR-0266; history undo-unit rows and labels in ADR-0267.
