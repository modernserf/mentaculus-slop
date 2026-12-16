# ADR-0009: Explicit retraction for `db.constraint.one`

- **Status**: Accepted
- **Date**: 2026-09-23

## Context

ADR-0007 decided cardinality-one enforcement as **retract-on-write**: the engine infers that a write to a `db.constraint.one` attr supersedes the old value and applies the retraction itself. Under ADR-0008's branching transaction log, that inference is path-relative — it depends on which basis a transaction commits to — and fragile: the same transaction means different things on different branches, and the engine's silent rewrite papered over exactly the places where writers should be explicit.

The interaction with undo made the fork sharp. Undo under branching needs exact, stateless inversion: a compensating transaction must be computable without replaying inference. With auto-retraction, a transaction's effect depends on basis state, so its inverse is not a property of the transaction itself — and merge conflict resolution (#34) gets papered over by silent auto-retraction instead of being resolved explicitly.

Forces:

- **Self-inversion.** Undo needs each transaction to carry the full record of what it changed, so flipping datom ops is a correct inverse.
- **One enforcement shape.** `db.constraint.unique` is enforced by lookup-before-commit; both cardinality constraints should share that machinery rather than one being inferred and one being checked.
- **Writer intent.** Writers should state their intent — retract the old value — rather than have the engine guess it.

## Decision

A transaction writing a new value to an attr carrying `db.constraint.one` must itself contain the retract datom for the superseded value. The engine **verifies at commit** — against the basis state the transaction commits to (path-relative, per ADR-0008) — that the retract matches the current basis value; a missing or mismatched retract is a commit rejection.

This puts `db.constraint.one` in the same lookup-before-commit machinery family as `db.constraint.unique`. No dedicated index is needed: EAVT already provides attribute⇒value for an entity.

## Consequences

- **Every transaction is self-inverting**: flip each datom's op and you have an exact, stateless compensating transaction. Undo becomes mechanical; redo is flip-the-flip.
- **Merge (#34) must make conflict resolution explicit** — there is no silent auto-retraction to absorb cardinality-one collisions at a merge commit.
- **Costs**: writers follow read-before-write discipline; a one-attr update is two datoms (retract + assert); language-level sugar for the read-then-retract+assert pattern is likely follow-up work.
- This **revises the enforcement phrasing in ADR-0007 and ADR-0008** for `db.constraint.one` (neither ADR is edited — this record supersedes the phrasing). The undo mechanism itself (compensating transaction vs. branch reset; undo as command/transaction vs. ref operation) remains open under open question #35.

## Amendment (2026-12-16, ADR-0205)

Undo realizes the self-inversion consequence as a **surgical compensating transaction** computed from the target transaction's recorded effect datoms over the three-way union with the post-tx state as merge base (ADR-0205), not by naive op flipping across later descendants. Strict retraction is confirmed: missing or mismatched `db.constraint.one` retracts always reject; the engine never infers one. Read-then-retract-or-assert batch sugar remains `#3a4195f91b4b`.
