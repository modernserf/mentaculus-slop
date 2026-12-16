# ADR-0206: The engine read surfaces — contractual log order, tx-scoped datoms, as-of reads, and the stamped timestamp

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

Undo (ADR-0205) and the history view (ADR-0207) need reads the prototype does not expose. `db.datom` matches live datoms of the current checkout only: there is no transaction-scoped read of a transaction's recorded op-tagged datoms (including retracts and excluding metadata), no as-of read at a transaction boundary, no contractual log-order enumeration (the checkout/dawn order was UUIDv7 order by convention), and no in-language timestamp (tx ids embed a millisecond clock nothing decodes). The engine gains read surfaces, not an undo special case; the existing `db.datom`/`db.query` family stays unchanged.

## Decision

1. **Contractual log order is implementation state, not id order.** `Db` keeps `order: Vec<Uuid>` alongside the TEAV `BTreeSet` log: the transaction ids in commit sequence (boot sequence first, then commit order; frame-file order on replay). Checkout materialization (`Db::checkout`), as-of replay, undo's _previous transaction_ lookup, and the log-order read all walk `order`; UUIDv7 ordering is never causal order. `Db::checkout_at(tx)` replays `order` up to and including `tx` through the ordinary `Checkout::apply` path; `Db::live_at(e, a, v, tx)` answers a bound membership probe by scanning the matching log datoms in `order` position up to `tx` (last op wins), so undo's per-triple probes never rebuild a checkout. `Db::clone` clones `order`; replay frames push their tx in file order; failed transactions push nothing.

2. **`db.tx.log(txs)`** (arity 1, output-first) binds `txs` to the transaction ids in contractual log order as a list of uuid values. Deterministic single solution; includes boot and unstamped transactions. Filtering to stamped rows is ordinary `db.datom(db.tx.command(tx, _))`.

3. **`db.tx.datoms(batch, tx)`** (arity 2, output-first) binds `batch` to the transaction's recorded **effect** datoms as 4-item op-tagged lists `[op, entity, attr, value]` in TEAV order (the stored log order within the tx), retracts included. Transaction metadata is excluded: `Db::is_tx_metadata` names the transaction entity's `db.tx.command` and `db.tx.at` datoms (the two metadata attrs now; future `db.tx.*` metadata joins the helper). An unknown transaction fails; a transaction with no effect datoms binds `[]`. Op values are the glossary `db.op.assert()`/`db.op.retract()` boxes resolved through the session ident table.

4. **`db.tx.datom(e, a, v, tx)`** (arity 4) is the as-of datom read at a transaction boundary: it matches the live assertion set of the state **after** `tx` (inclusive), with `db.datom/3`'s slot classification, index planning, fail-never-error convention, and snapshot-at-call generator semantics, plus the boundary tx as the last argument. Retracted facts are absent — as-of state is the live assertion set, not the op log; the tx-scoped op log is `db.tx.datoms`. An all-ground bound probe answers from `Db::live_at`; enumeration materializes `Db::checkout_at(tx)` once per call and scans it. An unknown transaction, a non-ref tx slot, or an unresolvable slot fails.

5. **`db.tx.at` is a punned attr and read predicate.** At commit, every non-replay transaction stamps `(tx, db.tx.at, at)` where `at` is unix milliseconds from `ids::now_ms()` (native system clock; wasm host clock import); boot transactions record the deterministic epoch zero `0` matching their epoch-zero ids; replay preserves the frame's stamped datom and adds none. The read `db.tx.at(at, tx)` (arity 2, output-first) binds the stamped int; it is deterministic and fails on an unknown tx or a legacy frame without the datom (no v7-id decoding fallback). `db.tx.at` is a core ident in `idents::ALL` and the stamped datom is excluded by the metadata projection.

6. **Placement and surfaces.** The four reads are reserved native builtins (glossary entries marked `predicate.builtin()`, no `db.id`), registered in `HEAD_NAMES` and the machine dispatch table; `db.tx.at` is also a core ident and a `db.attr` entry with `db.attr.type(int())`. The existing `db.datom`/`db.query`/`db.transact`/`db.retract` surfaces are unchanged. Because the builtin table changes, the WebAssembly core is rebuilt and the browser smoke probe run.

## Consequences

- **Log order is contractual**, fixing the UUIDv7-order-by-convention gap noted in ADR-0007/0008; the `Db` replay order and the durable frame file order agree by construction.
- **Timestamps are read as data**, not decoded from ids; the time model (`#697d0e12f381`) remains open for richer time types, and old frames predating the stamp fail the timestamp read rather than guessing.
- **Undo and history share one read family**: `db.tx.datoms` feeds the compensation diff and effect summary, `db.tx.datom` feeds the as-of probes, `db.tx.log` feeds row order and previous-tx lookup, `db.tx.at` feeds row labels.
- **Engine tests pin** contractual order under non-monotonic tx ids, tx effect reads with mixed ops and metadata exclusion, as-of boundary states with retracts absent, deterministic boot timestamps and replay preservation, and existing `db.datom` behavior unchanged.

## Amendment (2026-12-16)

`db.tx.at` no longer feeds history row labels (ADR-0207 amendment): `db.tx.history.label` renders intent and effect-datom count only. The timestamp attr, stamping, and read surface are unchanged.
