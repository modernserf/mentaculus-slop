# ADR-0307: Namespace node backfill, corpus schema markers, and dynamic promotion

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0047(6) planned the backfill against a single glossary; the relocated corpus has five sorted stdlib files, `mnt/demo.mnt` (ADR-0230), and the runtime fixture source `src/test_fixtures.mnt` loaded beside the stdlib through the same loader. Under [ADR-0306](0306-namespace-enforcement-surface.md) every namespace prefix must be an entity carrying `db.schema(db.namespace())`, existing family-root entities already have identities, and core-seeded dotted idents plus REPL definitions synthesize `db.ident` records dynamically.

## Decision

1. **Backfill scope: every namespace prefix in `mnt/stdlib/*.mnt`, `mnt/demo.mnt`, and `src/test_fixtures.mnt`.** Every missing proper prefix in those files gets one ordinary namespace node entry, in the file where its members live, sorted by ident; every existing entry whose head is a namespace prefix (including single-segment roots and existing family roots such as `db.schema`, `db.error`, `color`, `ui.board`) also becomes a namespace node. Each node carries `db.doc` (one-paragraph structured block) and `db.schema(db.namespace())`; new nodes take ordinary v7 ids minted through `mentaculus mint`, existing entries' ids are untouched. No member carries a `db.namespace` attr.
2. **Reserved/core names attach by identity.** A namespace node whose name is reserved/core resolves through the loader's existing `id_existing` chain to its pinned entity; the backfilled source nodes and core derivations share one id.
3. **Core-seeded dotted idents carry no namespace markers in `Db::new()`.** The core seed is engine bootstrap vocabulary, not file-resident entries; its idents are pinned derivations, and reserved-prefix evidence covers the bootstrap window. The backfilled source nodes resolve to the same entities where names match (`db`, `db.constraint`, `db.schema`, …), and completeness validation is scoped to file-resident entries.
4. **Dynamic definitions promote prefixes to namespace nodes.** The engine's `define_transact` and the REPL's `repl.session.define.prefix.moves` batch now mint missing prefix ident records and assert `db.schema(db.namespace())` on every proper prefix lacking the marker. A later definition under a previously defined dotted parent therefore works, and dynamically defined families are queryable as namespaces. Direct generic `db.transact` writes of dotted `db.ident` records still require the caller to supply the namespace node explicitly (enforced at commit per ADR-0306).
5. **Namespace structure stays inert at paint time.** The entity table's derived rows (`db.entity.rows.of`) omit the `db.schema(db.namespace())` membership datom so adding markers leaves depictions and screenshot goldens byte-identical; entity editing/namespace structure is not a viewer surface. The old attr-based row/roster exclusions are gone.

## Consequences

Easier: the existence rule sees a complete namespace chain in every loaded corpus source, namespace nodes are queryable by one `db.schema(db.namespace())` VAET probe, `db.namespace(ns, ident)` walks the chain in-language, and no existing entity id changes. The fixture machine and doc-fence validation keep working.

Harder: the corpus grows by roughly 219 small entries plus 391 schema-marker datoms and entry-count/id pins in `src/doc_tests.rs` move deliberately; every new dotted family must mark its parent node explicitly.
