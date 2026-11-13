# ADR-0039: AVET retro-indexing on declaration — the (·,a,v) shape is complete

- **Status**: Accepted
- **Date**: 2026-11-13

## Context

AVET is opt-in per attr (`db.index(db.index.avet())`, or automatically via `db.constraint(db.constraint.unique())`), with membership evaluated **per transaction**: a transaction's own `db.index`/`db.constraint` datoms take effect before its data datoms apply. As documented ([database.md](../database.md), "Index membership policy"; [ADR-0007](0007-ids-and-index-model.md)), AVET holds a datom only if the attr was AVET-declared **when that datom's transaction applied** — datoms asserted before the declaration are invisible to AVET, permanently.

That non-retro stance opened a real gap: the `db.datom(·, a, v)` shape (attribute and value bound) answers from AVET when the attr declares it, so it silently misses pre-declaration values. The one place this is load-bearing — `db.constraint.unique`'s lookup-before-commit — already carries a backstop (the lookup unions AVET with a scan) to see those values. But the query shape itself stays incomplete, and the completeness of a _query_ was left hanging on _declaration timing_ — an ordering accident of the transaction log, not a property of the basis.

The fork: accept the gap (Datomic-style, with "declare indexes before data" as a discipline), retro-index on declaration, or serve the (·,a,v) shape from AEVT+filter always.

Forces:

- **The gap is semantic, not a performance tradeoff.** Under non-retro indexing, the (·,a,v) shape's answer _set_ depends on when the declaration transaction sits in the log relative to the data — not just its cost. Two checkouts over the same logical state can disagree. A correctness caveat this sharp wants a better justification than write-cost avoidance.
- **The view model already admits retro-indexing.** Checkouts are materialized index views built by deterministic replay of the transaction log ([database.md](../database.md) invariants). A declaration transaction that backfills the attr's pre-declaration datoms is replay-compatible by construction: every checkout replaying across that transaction performs the same backfill in the same order. Retro-indexing is a _consequence_ of the view model, not a hack against it.
- **The cost is attr-scoped, not full-table.** Backfilling means copying the AEVT range on the `(a)` prefix — O(datoms on the attr), not O(database) — paid once at the declaration transaction, per checkout that replays across it. Declarations are schema-speed events; the spike is bounded by the attr's existing datom count. AEVT holds every datom unconditionally, so the source of the backfill is always available.
- **Symmetry is available.** The mirror transition (declaration retracted, or `db.index.avet` replaced by a plain type edit) can purge the backfilled entries: a retract removes every AVET entry with the datom's key regardless of membership policy (the prototype already retracts ungated), and re-declaration re-backfills. Nothing about the log is lost either way — AEVT and EAVT always hold everything.
- **The AEVT+filter alternative forfeits AVET's purpose.** Serving (·,a,v) from AEVT+filter always would make AVET pointless for the exact shape that motivates it (value lookup, `unique` enforcement). Ruled out.
- **Prior art is non-retro, but non-binding.** Datomic's AVET behaves the same way, and its "install an attribute with historical indexing" story leans on that. Mentaculus's schema-is-data model and replay-built views make the retro choice _cheaper_ than Datomic's — there is no separate index-service machinery to coordinate, just replay.

## Decision

**AVET retro-indexes on declaration.** AVET membership becomes a pointwise function of the basis:

> **AVET at basis B = { (e, a, v, t) ∈ B : a is AVET-declared at B }**

- **Backfill on false→true.** A transaction whose metadata transitions an attr from not-AVET-declared to AVET-declared copies that attr's existing datoms (the AEVT range on `(a)`, filtered to currently-live datoms — retracted datoms are absent from views) into the checkout's AVET, in the same `apply` that lands the declaration's own effects. The pre-declaration history of the attr is thereby served by AVET from the declaration on.
- **Purge on true→false.** Symmetrically, a transition from declared to not-declared drops the attr's entries from AVET. This keeps the membership rule a pure function of the basis — no history-accumulated state — and re-declaration re-backfills. The prototype's ungated retract removal already tolerates entries whose datoms persist under a dropped declaration; the purge is what makes _absence_ also a no-op-free, well-defined transition.
- **The `db.constraint.unique` lookup-backstop union is removed.** With the (·,a,v) shape complete, a plain AVET lookup sees all values of a `unique` attr, whenever they were asserted. Enforcement semantics are unchanged: `unique` is still enforced lookup-before-commit at _write_ time, and declaring `unique` over pre-existing duplicate values still does not fail the declaration transaction itself (the declaration is metadata; it constrains future writes). The distinction the backstop covered — write-time enforcement needing pre-declaration visibility — dissolves rather than changes.
- **The (·,a,v) query shape is complete and unconditional.** database.md's caveat ("reads AVET only from the attr's declaration on") is deleted. Unknown-attr and miss behavior are unchanged (zero solutions, never an error).
- **Replay determinism gives branching the rule for free.** A checkout whose history never applies the declaration transaction never backfills — correct, because at that basis the attr is not declared. No cross-checkout coordination exists or is needed.

## Consequences

- **The (·,a,v) shape's completeness no longer depends on declaration timing** — the semantic gap closes, and the schema-authoring discipline "declare indexes before data" becomes a performance note, not a correctness requirement.
- **Declaration transactions gain a one-time O(datoms-on-attr) cost** (per checkout replaying across the declaration). For hot attrs with millions of datoms this is a real spike, but it is exactly the cost a manual migration would pay, paid at schema speed. Sessions re-planning or replaying across a declaration see the same spike once.
- **The membership invariant is cleaner than the non-retro stance it replaces**: AVET state is a function of the basis alone, not of which transactions happened to straddle a declaration. The old rule was history-dependent; the new one is not.
- **Implementation is a small seam in `Checkout::apply`** ([`src/db.rs`](../../src/db.rs)): detect the pre-tx → post-tx `AttrMeta.avet` transition per touched attr (`meta_snapshot` currently computes only post-tx meta; it needs the pre-tx bool too), then backfill or purge the AEVT range on `(a)`. Tests: backfill makes pre-declaration datoms visible to the (·,a,v) shape; purge removes them on de-declaration; re-declaration re-backfills; a branch not containing the declaration tx is unaffected.
- **The text-index sketch (open question, database.md) inherits this**: "AVET over tokens" postings now behave uniformly regardless of when tokenization was declared on the attr — one fewer edge for that decision to carry.
- **No ADR-0021 change is needed**: per-pattern index selection already consults `AttrMeta`; only the contents of the AVET view changed, not the planning contract.
