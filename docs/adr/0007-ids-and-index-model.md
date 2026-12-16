# ADR-0007: Ids, index model, and the bytecode cache

- **Status**: Accepted
- **Date**: 2026-09-23

## Context

The database sketch left several forks open: how ids are allocated, whether `db.index.unique`/`db.index.single`-style "indexes" are indexes or constraints, which attrs join which indexes, and how compiled code is cached. A Datomic-informed review sharpened the trade-offs. Key forces:

- Uncoordinated writers need collision-free ids; Datomic's packed ~63-bit ids need a transactor to allocate them.
- AVET keys on values, so large values bloat keys and low-cardinality attrs collapse into useless posting lists; every index is write amplification per datom.
- Integrity (one value per attr; no duplicate values) is a property of transaction semantics, not a key order.
- Indexes are deterministic, complete, and lossless relative to the log; caches are evictable and cold-startable. Conflating the two forces eviction semantics into structures whose value is determinism.

## Decision

- **Ids are UUIDv7** (RFC 9562), for transaction ids too, so log order ≈ time order. Accepted caveats: id order is approximate under clock skew and never treated as causal order; ids leak creation time (arguably a feature); 16-byte ids make index keys roughly 2× larger than packed ids (accepted at Mentaculus's scale).
- **Constraints are not indexes.** The former unique-value and single-value "indexes" become constraints — and constraints are **entities**, not attr flags: `db.constraint.one` (enforced by retract-on-write; EAVT already provides attribute⇒value, no dedicated index) and `db.constraint.unique` (enforced by lookup-before-commit via AVET, so `unique` implies AVET membership) are members of the punned `db.constraint` schema+attr and attach to an attr via the attr's `db.constraint(db.constraint.unique())` values. The index-as-constraint schema entity is retired from the glossary; `db.index` is re-typed as a plain index-membership declaration — itself punned schema+attr, with `db.index.eavt/aevt/avet/vaet` as its member index kinds.
- **Index membership policy (Datomic-style split):** EAVT and AEVT on for all attrs (AEVT is the query-planning workhorse); AVET opt-in via `db.index`, auto-enabled by `db.constraint.unique()`; VAET for ref values (reverse lookup).
- **Ground values only in storage.** Binding lives in the query/execution layer; variables materialize before assert, so a transaction never contains an unbound var. This is what makes ground values safe as map/index keys, and it requires a defined total order across all stored values: type-tag-first ordering with a fixed, IEEE `totalOrder`-style NaN placement (implemented explicitly, not derived — Rust's derived `Ord` is unsound for NaN).
- **The bytecode cache is derived data in the database, not an index.** Cache entries are ordinary entities keyed by (source content hash, compiler version); lookup is hash → AVET-style query on `db.bytecode.source` → hit or compile-and-assert; eviction is retraction (indistinguishable from a miss), with GC retracting entries whose source is gone. Provenance comes free from the log. An out-of-DB memo with the same keys is a later pure optimization.

## Consequences

- Index keys are larger and time-ordering is approximate; both are accepted and documented in `docs/database.md` so they are not rediscovered as surprises.
- `db.constraint.one` and `db.constraint.unique` are enforced at transaction boundaries, so the transaction machinery must support lookup-before-commit and retract-on-write.
- AVET stays cheap by default; attrs that need value lookup must declare it, and reviewers should treat undeclared AVET on large/low-cardinality attrs as a smell.
- The text index remains open (inverted index = AVET over tokens), with tokenization, ranking scope, and update cost unresolved — tracked in `DESIGN.md`'s open-questions table.

## Amendment (2026-12-16, ADR-0206)

Log order is now contractual implementation state, not UUIDv7 id order by convention: `Db` keeps a commit-order vector (`db.tx.log`) and replay/checkout/as-of walk it (ADR-0206). UUIDv7 remains the id scheme and approximate-time convenience; it is no longer the causal ordering substrate.
