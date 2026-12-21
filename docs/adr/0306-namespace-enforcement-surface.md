# ADR-0306: Namespace schema marker, immediate-parent enforcement, and the `db.namespace` predicate

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[ADR-0047](0047-namespaces.md) decided namespaces as a flat naming convention with one existence constraint, structured by a per-entity `db.namespace(parent)` ref attr. Before the migration landed, the workstream replaced that shape: carrying a second copy of the parent on every dotted entity minted thousands of coherence-checked datoms and raised an attr-type declaration question under [ADR-0295](0295-declared-attr-type-enforcement.md), while the structure is already derivable from the dotted `db.ident` string and the namespace nodes themselves. Triage's three question groups — enforcement surface/declarations, corpus/dynamic coverage, lint/docs/tests — were settled against the revised shape.

## Decision

1. **`db.namespace` is a schema, not an attr; namespace nodes carry `db.schema(db.namespace())`.** Every recorded namespace prefix — single-segment roots and intermediate prefixes alike — is an ordinary entry carrying `db.schema(db.namespace())`. Members carry no parent pointer; their membership is their dotted ident string.
2. **`db.namespace` is also the predicate `db.namespace(ns, ident)`.** Given a 0-item ident box such as `foo.bar.baz()`, it yields the proper prefix namespace entities root first (`foo()`, `foo.bar()`); a single-segment ident fails; missing or non-namespace prefix entities yield no solution. The walk resolves each prefix through its recorded `db.ident` name and requires the namespace schema marker.
3. **Existence checks only the immediate parent namespace.** A dotted `db.ident` record asserted or re-pointed must name an entity that is a namespace node (`db.schema(db.namespace())`) for its immediate prefix by the end of the transaction. Because every dotted namespace node is itself subject to the same rule, the presence of the immediate parent is evidence for the whole ancestor chain; no full-path scan is needed. Reserved/core derivations and their dotted prefixes (`builtins::is_reserved_prefix`) remain namespace evidence alongside explicit nodes so bootstrap and isolated fixtures stay loadable; the backfilled corpus still records the nodes explicitly.
4. **Enforcement lives at commit and the bootstrap boundaries.** `db.constraint(db.constraint.namespace())` on `db.ident` is live: a `ConstraintKind::Namespace` check in `Checkout::check_constraints` rejects an asserted or re-pointed dotted `db.ident` without a post-transaction namespace parent, batch-local and order-independent (retraction is not gated). The check is keyed on `db.ident`'s declared constraint metadata, so bare-session boot seeds before the declaration are not gated. The loader still emits the hard `LoadError::MissingNamespacePrefix` with source position/span, and the validator/lint report `namespace-exists` ([ADR-0308](0308-namespace-lint-docs-and-enforcement-tests.md)). `db.ident` keeps its `db.index(db.index.avet())` declaration as the high-cardinality-string AVET use.
5. **The namespace schema is ordinary vocabulary.** `db.namespace` carries `db.schema(db.schema())` and `db.schema(predicate())` plus its clause; no new attr or type-expression marker was added under ADR-0295. To keep the type checker bounded under the marking schema graph (every namespace node is now a member of `db.namespace`), `type.check.reaches` is a deterministic breadth-first frontier search with a visited set yielding one solution rather than path-multiplying clauses.

## Consequences

Easier: no per-entity parent attribute or coherence lint, no attr-type special case, fewer metadata datoms (391 schema markers instead of roughly 1,667 parent attrs), and the commit pipeline itself enforces the existence rule for direct writes. `db.namespace` hands callers the ancestor chain directly.

Harder: namespace nodes must carry the marker in source (and dynamic definitions must promote missing prefixes to namespace nodes, [ADR-0307](0307-namespace-corpus-and-dynamic-coverage.md)); the reachability walk must stay bounded as schema membership grows. Reserved/core derivation prefixes remain implicitly accepted for bootstrap — a deliberate compatibility allowance narrower than the corpus's explicit marking.
