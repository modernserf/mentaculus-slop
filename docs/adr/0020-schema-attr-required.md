# ADR-0020: Schema requiredness — `db.schema.attr_required`

- **Status**: Accepted; adopted as the prototype's behavior (enforced in the engine)
- **Date**: 2026-10-24

## Context

`db.constraint.one` bounds cardinality from above (at most one value per entity/attr); nothing bounds it from below. A schema says what its members _are_, but the engine does not verify that a conforming entity actually carries the attrs the schema names — an entity can claim `db.schema(color.theme())` and hold no `color.background` value at all. The glossary already declares requiredness per schema: `db.schema.attr_required(color.background())` on the schema entity means every member carries at least one value of `color.background`.

Forces:

- Requiredness is declared **per schema**, not per attr — unlike `db.index`/`db.constraint`, which attach to the attr entity itself. The existing `AttrMeta` snapshot does not fit; the check must resolve schema memberships.
- Membership is **transitive** through `db.schema.extends` (documented glossary semantics), so required attrs inherit down the extends graph.
- Enforcement must be complete: a declaration that strands existing non-conforming members should fail at declaration time, not only bind future writes.
- Parameterized memberships (`db.schema(list.of(int()))` applications) have no plain schema entity to resolve requirements from.

## Decision

The engine enforces `db.schema.attr_required` at commit: every entity that is a post-tx member of a schema carries **at least one** post-tx value of every attr the schema marks required — the "at least one" dual of `db.constraint.one`'s "at most one". Violations surface as `TxError::ConstraintViolation { constraint: ConstraintKind::Required }`, reporting the non-conforming entity and the missing attr.

Details:

- **Post-tx evaluation.** All schema reads (memberships, required-attr declarations, extends edges, and the checked values themselves) fold the transaction's own datoms on top of the pre-tx basis, matching the post-tx philosophy of `meta_snapshot`. A transaction that declares the requirement and backfills conforming values in the same tx commits; a transaction that retracts a declaration and the last value in the same tx commits.
- **Transitivity.** Required attrs of a schema are its own `db.schema.attr_required` refs plus, transitively, those of every schema reachable through `db.schema.extends`. The traversal carries a visited set, so cyclic extends graphs are traversed correctly: a fully-conforming cycle commits.
- **Two-pass enforcement.** By default the check is batch-local (each entity the transaction touches). When the transaction itself adds, retracts, or reshapes a `db.schema.attr_required` declaration or a `db.schema.extends` edge, an additional scan runs over **every** current schema member — the same declaration-time completeness scan philosophy as `check_constraint_unique`'s lookup-before-commit (post-ADR-0039, a plain AVET lookup with no backstop union). A declaration or extends edge that strands existing members fails at declaration time.
- **Ref values only.** `db.schema.attr_required` values that are not 0-item boxes are ignored, consistent with the parameterized-membership skip and the ADR-0019 uuid-value convention. A required-attr ref that names no existing attr entity stays **required-but-unsatisfiable**: a typo'd declaration strands its members rather than silently weakening the check.
- **Stored values only.** The check means "at least one stored value present," with no special-casing for computed or interface-only attrs (e.g. the `db.error.message` convention from ADR-0016 stays documented convention, not engine-enforced).

`db.schema.attr_required` is deliberately _not_ modeled as a `db.constraint` value on the attr: it is declared on the schema entity, so it rides the schema machinery (`db.schema`, `db.schema.extends`) rather than the per-attr `AttrMeta` flag set, which does not grow a `required` field.

## Consequences

- Conforming entities are now engine-verified, not convention: a member missing a required value cannot commit, in any transaction that touches it.
- The declaration-time global scan is O(entities × memberships) per declaration-changing transaction — acceptable for the prototype; a maintained membership index would amortize it if needed later.
- Seed and glossary-loading transactions must land required values in the same tx as (or before) the memberships that trigger the check — `cargo test` validates the shipped data conforms.
- Parameterized schema applications remain out of scope for requiredness, pending the schema-validation work tracked in `docs/database.md` Open Questions.
- Extends-graph edits now carry requiredness consequences: adding an edge can strand the extending schema's members; the engine rejects exactly those edges.
