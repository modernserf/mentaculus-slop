# ADR-0047: Namespaces — flat dotted names with parent-existence, structured by `db.namespace`

- **Status**: Accepted
- **Date**: 2026-11-16

## Context

Open question #3 — the module/namespace story — has been deferred since the notation was pinned ("dotted identifiers are a namespace convention for now", language.md). Nothing in waves 1–2 needed more: resolution is flat ([ADR-0023](0023-ident-resolution.md) resolves a written name as one string through `db.ident`), dispatch is global (builtins → session defines → DB clauses, [ADR-0025](0025-db-resident-clauses.md)), and [ADR-0042](0042-vscode-syntax-highlighting.md) deliberately hardcodes no namespaces in the VSCode grammar. Wave 3 makes the question load-bearing: the clause store migrates to DB-resident code (T3.2) and dispatch gains its permanent shape, the stdlib organizes as glossary clauses (T3.5), and the loader's file format becomes the bootstrap story for code-in-DB.

Forces:

- The decided machinery must not grow a second resolution mechanism. Code-in-DB dispatch runs through flat name→entity resolution; a module system with scoping or imports would fork dispatch and drag a second dynamic scope into a language whose only one is effects ([ADR-0011](0011-effects-and-cancellation.md)).
- The organization axis already exists — dotted idents — but is unstructured: nothing queryable answers "what lives under `ord.`", and the glossary's 231 entries contain ~35 dotted families whose intermediate nodes (`db`, `ui`, `text`, `ord`, …) are not entities at all. Family roots that do exist (`db.error`, `db.schema`, `color`) are the exception.
- The house membership pattern is attr-on-member, reverse-enumerable through VAET refs: schema membership datoms live on members, enum cases carry the family schema, [ADR-0034](0034-receiver-heads.md)'s receiver heads walk `db.schema.extends`. Namespaces should ride the same shape rather than invent a parallel one.
- Files must stay uninterpreted transport ([ADR-0030](0030-notation-remainder.md): stored source is DB notation; the loader is bootstrap). Renames are metadata edits ([ADR-0023(d)](0023-ident-resolution.md)); a namespace story that turns a family rename into a structural rewrite is wrong.

## Decision

**(1) Namespaces are a naming convention — no module system.** A dotted name is one ident string, resolved exactly as ADR-0023 resolves every name: flat, last-writer-wins, v5 fallback for unrecorded names, reserved vocabulary pinned. There is no module entity, no package/visibility/import machinery, and dispatch is **not** module-aware — the precedence chain never consults namespaces, so nothing can shadow anything beyond what already shadows. Rejected: a full module system (imports, visibility) — it forks dispatch and buys nothing until multi-tenant code exists; module-qualified resolution — a second resolution mechanism beside ADR-0023's.

**(2) One existence constraint: parent prefixes must be recorded.** Any transaction asserting or re-pointing a `db.ident` record whose name is dotted — `foo.bar.baz` — requires each proper dotted prefix (`foo.bar`, `foo`) to be a recorded ident at the end of the same transaction (batch-local, order-independent — the [ADR-0020](0020-schema-attr-required.md) verification shape: checked against the post-transaction view, so a transaction may declare the whole chain parent-first). Single-segment names are unconstrained. Decided as a database constraint in the [ADR-0007](0007-ids-and-index-model.md) shape: `db.constraint.namespace()`, attached to the attr (`db.ident` carries `db.constraint(db.constraint.namespace())`), enforced lookup-before-commit via AVET on `db.ident` — which therefore declares `db.index(db.index.avet())`, high-cardinality strings being the legitimate AVET use alongside `db.bytecode.source`. Until the constraint machinery is real (writes are stand-ins until T4.2), enforcement lives in the loader and the validator lint. Retraction keeps ADR-0023(d)'s semantics — dropping a parent's record leaves the family structurally intact (the `db.namespace` refs survive; only the string chain breaks) and the lint flags it; retraction is not gated.

**(3) `db.namespace(parent)` carries the structure.** An entity whose ident is dotted carries `db.namespace(ns)` — one datom naming the entity whose ident is the name's immediate prefix (`ord.cmp` names `ord`, not `db`):

```
ord(
    db.doc("Namespace root of the ordering family.")
)

ord.cmp(
    db.doc("The comparator over the standard value ordering.")
    db.namespace(ord())
)
```

The value is a ref (the 0-item box, [ADR-0019](0019-uuid-values.md)), so reverse enumeration — the members of a namespace — is a VAET probe, and family walking mirrors `db.schema.extends`. The redundancy with the ident string is deliberate, the same tolerated-elsewhere redundancy as a schema member whose name states its membership, and it is coherence-checked: the lint asserts _parent's ident string + "." + leaf segment == member's ident string_. A namespace node is an ordinary entity — an ident carrier, optionally a `db.doc`; no marker schema, no required attrs beyond what the lint checks.

**(4) The reserved vocabulary coexists.** Backfilled namespace nodes resolve through the loader's existing `id_existing` chain (pending map → core idents → stored records), so a prefix that is itself reserved attaches to its v5 entity — the `db.schema` self-entry precedent — and only non-reserved prefixes mint fresh v7 entities. ADR-0023(c)'s shadow-record rule stands unchanged: a namespace record never drives resolution for reserved names.

**(5) Files stay uninterpreted.** A file is a batch of entries; the loader accepts N files; no namespace↔file binding exists (one family may span files, one file may hold many families). Multi-file loads keep the one-transaction diff semantics when loaded together; file-by-file loading imposes parents-before-children on file organization — accepted, an organizational choice, not a semantic one.

**(6) The bootstrap backfill.** The intermediate nodes enter `docs/glossary.mnt` as ordinary entries — `db`, `db.bytecode`, `ui`, `text`, `ord`, `test`, `expect`, `example`, and whatever else the coherence lint demands once members carry `db.namespace` — parent-first in file order. Each carries a one-paragraph `db.doc`; family roots become browsable documentation for free.

## Consequences

- **What becomes easier**: families become first-class — queryable members (VAET), browsable roots (their `db.doc`s), and a uniform mention shape for the doc browser (T7): `text.link` entity targets stop being special. The stdlib organization question (T3.5) gets its axis: families are already the grouping. Renames stay metadata edits — though a _family_ rename re-points each member's ident string (per-member metadata edits, the coherence lint flagging stragglers); nothing rewrites stored strings implicitly.
- **What becomes harder or newly pinned**: the string/attr redundancy must stay in sync (lint-owned, as schema membership already is); the constraint is loader-enforced until the constraint machinery lands (T4.2-era wiring is follow-up); the glossary grows ~35 backfill entries and ~200 `db.namespace` datoms.
- **Follow-up work this creates**: the **namespace migration** (T3 follow-up row) — backfill entries, `db.namespace` across members, the validator lints (existence, coherence), and the loader's existence check. The **glossary relocation and split at the T3.5 boundary** (sanctioned here, decided there): the file moves out of `docs/` once the stdlib migration makes it code (a top-level `stdlib/`, split family-per-file), so paths sweep once. The **doc-file import** (T7-era): ADR markdown ingested as derived data — an entity per ADR under an `adr` namespace, `db.doc` rendition, source content hash for staleness, re-import diffing, eviction as retraction (the ADR-0007 cache pattern); coarse-first (title/status/date/summary), full-body import waiting on a deliberate `text.table` decision, since ADRs use tables and the structured-text grammar has none ([ADR-0035](0035-structured-text.md)).

## Amendment (2026-12-17, stdlib relocation)

[ADR-0230](0230-stdlib-relocation-and-multi-source-load.md) records the decided relocation: the vocabulary lives under `mnt/stdlib/` (five sorted files: core, db, ui, media, repl), demo data at `mnt/demo.mnt`, and the loader accepts multiple named sources in one combined pass/one transaction, so file organization imposes no parent-before-child order.

## Amendment (2026-12-21, namespace migration landing)

The migration workstream settled the implementation forks in [ADR-0306](0306-namespace-enforcement-surface.md), [ADR-0307](0307-namespace-corpus-and-dynamic-coverage.md), and [ADR-0308](0308-namespace-lint-docs-and-enforcement-tests.md), and revised the structure shape before landing: decisions 1, 4, 5, and 6 stand, while decision 2's full-path recorded-prefix test is implemented as an immediate-parent namespace-node check (the schema marker makes the immediate parent evidence for the ancestor chain) and decision 3's per-entity `db.namespace(parent)` ref attr is replaced by the `db.namespace` schema marker on namespace nodes plus the `db.namespace(ns, ident)` prefix predicate. The `db.constraint.namespace()` declaration is live at commit via `ConstraintKind::Namespace`, alongside the loader and validator/lint surfaces. The accepted decision prose above is not rewritten.
