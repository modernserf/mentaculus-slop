# ADR-0308: Namespace rule name, diagnostic ownership, docs, and enforcement tests

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0047 left the namespace rules' spelling and surface split to the migration: which pass emits existence findings, what they are called under ADR-0238's frozen kebab-case rule naming, how suppression behaves, and what documentation and tests prove the migration. The lint registry is permanent API because directives embed rule names, so the names are recorded before the code lands.

## Decision

1. **Frozen rule name: `namespace-exists`.** It reports a dotted entry whose immediate parent is not a namespace node (`db.schema(db.namespace())`) in the validated entry set (or reserved-prefix evidence). `namespace-coherence` is retired: the schema-marker shape has no per-entity parent attr to cohere against the ident string.
2. **Ownership split.** The loader emits hard `LoadError::MissingNamespacePrefix` for a newly asserted/re-pointed dotted `db.ident` whose immediate parent is not a namespace node (not suppressible). The commit pipeline emits `ConstraintViolation { constraint: ConstraintKind::Namespace }` for direct writes. The validator (`src/validator.rs`) enforces `namespace-exists` over the union of entries it validates — stdlib, demo, and doc fences — as load/validation-blocking errors, matching ADR-0238. The single-file lint pass (`src/lint.rs`) registers the same name in `RULES` and emits it as a suppressible warning for `mentaculus lint`. Retraction is not gated by the loader or engine; after a parent ident retraction `namespace-exists` flags the broken chain.
3. **Diagnostic shapes.** Loader/validator/lint wording: `dotted ident {head} is missing namespace prefix {prefix}` or `entry {name} references missing namespace prefix {prefix}` for the immediate parent; rule names are stable, wording descriptive.
4. **Documentation.** `docs/database.md`'s Namespaces/Constraints material, `docs/language.md`'s dotted-identifier bullet, and `docs/stdlib.md`'s Namespace vocabulary gloss cover the `db.schema(db.namespace())` marker, the `db.namespace(ns, ident)` predicate, the immediate-parent rule, commit/loader/validator/lint surfaces, and dynamic promotion. ADR-0047 receives an append-only amendment pointer to 0306–0308; its accepted decision prose is not rewritten.
5. **Tests.** Loader tests cover parent-first/child-first batch-local multi-source loads, missing-prefix rejection, a plain parent ident rejected, immediate-parent-only checking, re-point refusal (`DbIdMismatch`), retraction not gated, and reloading the backfilled corpus idempotently. Engine tests cover `ConstraintKind::Namespace` batch-locally and retraction. Validator/lint tests cover the rule name, missing-node diagnostics, and directive suppression. The `db.namespace` test attr pins the predicate's root-first prefix enumeration and single-segment failure; goldens stay byte-identical.

## Consequences

Easier: one stable name covers CLI lint, validator diagnostics, and LSP output; the loader, commit pipeline, and validator reject missing namespace nodes before they can drive queries.

Harder: the validator's rule must be respected by doc-fence examples and any new vocabulary source; a corpus entry adding a dotted head must add its namespace node in the same edit.
