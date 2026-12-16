# ADR-0008: Branching transaction log

- **Status**: Accepted
- **Date**: 2026-09-23

## Context

The EAVT log is linear today: transactions form a sequence, and "the index" is a single thing rebuilt from that sequence. The operator wants transaction history to serve as the version-control substrate for all database state — including source code — so that database state is versioned like source in jj/git: named branches, checkouts of divergent states, and cheap divergence.

Forces bearing on the fork:

- **The datom shape already supports it.** The transaction field is an opaque id; nothing in `(assert|retract, transaction, entity, attribute, value)` requires a total order over transactions. Branching is a metadata decision, not a storage redesign.
- **UUIDv7 ordering is approximate, and causal structure must come from somewhere else.** ADR-0007 already forbids treating id order as causal order. A DAG makes the causal structure explicit instead of approximated, and branching strengthens the case for never relying on log position.
- **The existing invariant breaks.** ADR-0007 sharpened retention into "index membership and log retention are the same decision" — a database-wide claim. Under branching there are many concurrently materialized states, so that invariant as stated becomes false and must be reformulated per-view.
- **Prior art.** Dolt (content-addressed Merkle snapshot trees and a commit DAG over a SQL store), TerminusDB (git-like layer graph over triples), Datomic (a linear log whose transactions are queryable — but it stops short of branching), XTDB (bitemporal validity axes, not branches), Pijul/Darcs (patches in a partial order with principled merge), jj/git (basis checkouts and worktrees as the working model).

## Decision

- **The transaction log is a DAG.** A **commit** is an entity holding a set of transaction ids, commit metadata (message, tags, timestamps), and parent commit references. Transactions are grouped by commits; commits form the DAG through their parent references.
- **A branch is a named reference to a commit.** A **basis** is the small set of commits whose union defines a working state. A **checkout** is a materialized index view over a basis. The log itself remains the complete, lossless source of truth: any basis's view is recomputable from the log, and the cost of an additional checkout is proportional to the divergence between bases, not to shared history (structural sharing comes from the log — no separate Merkle tree is required for v1; the log's transaction ids play the content-addressing role).
- **Retention becomes per-branch reachability.** ADR-0007's invariant is rewritten: a datom is retained if its transaction is reachable from any _live ref_ (branch, tag, open checkout basis); garbage collection collects transactions unreachable from all refs. "The index" is no longer a single thing — every materialized basis has its own index view. The invariant becomes: **index membership of a materialized view and the view's basis are the same decision.**
- **Transaction validity is path-relative.** Constraint enforcement (`db.constraint.unique` lookup-before-commit, `db.constraint.one` retract-on-write) is evaluated against the basis state the transaction commits to — not against any global state, since there is no single global state.
- **Every query takes an implicit branch/basis argument.** This generalizes the `as-of` question from a point on a line to a point in the DAG.
- **Merge semantics are deferred.** How two divergent bases combine at the datom level is a real design fork (syntactic union is wrong for cardinality-one attrs) and is recorded as an open question, not decided here.

## Consequences

- **Undo can become "reset branch to parent"** — cheaper and more natural than compensating transactions — but its interaction with the command/approval model is deferred to the open question.
- **Branching is cheap**: costs are proportional to divergence between bases, and per-branch retention turns GC into a reachability problem over the commit DAG.
- **The single-index mental model is gone.** Tooling and docs must speak of index views over bases; `docs/database.md` and the doc-drift tests are updated in the same change so the retired database-wide phrasing does not survive in living docs.
- **New open questions** (tracked in `docs/database.md` and `DESIGN.md`): ref liveness policy (what makes a ref live; when branches/checkouts are collected), merge semantics for datoms, and undo under branching (compensating transaction vs. branch reset).

## Amendment (2026-12-16, ADR-0205/0206)

Undo splits into two distinct verbs: the surgical compensating transaction `db.tx.undo` (ADR-0205) works on the linear log now, while ref-move travel ("reset branch to parent", as-of checkout) is delegated to the branch/commit surface `#2c60792efa1b`. The linear prototype's log carries an explicit commit-order vector and tx-boundary as-of read surface (ADR-0206); generalizing them over the DAG remains branch-surface work.
