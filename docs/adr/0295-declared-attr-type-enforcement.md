# ADR-0295: Declared `db.attr.type` enforced on writes

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

`db.attr.type` was declared throughout the glossary but never enforced: any value could be written to any attr, and the declared types were aspirational prose. The deferral was recorded in backlog #9a46bfeacfcd. Enforcement only became coherent after ADR-0294's reconciliation — `db.type()` is the type of a type expression, the three type-holding attrs declare it, the structural shapes carry the marker, and the static usage gate keeps declarations honest. Before that, a runtime pass would have mirrored a grammar the write path could not even name (constructor expressions had no conformance reading, `predicate()` was locked out, and half the type-position heads reached nothing).

The checker the write path must mirror is the glossary's own `type.check` — a DB-resident clause walking the declarative grammar over the live schema graph. The write path cannot call clauses (it runs below the machine), so the grammar needs a native reading that reads the same data.

## Decision

1. **The write path enforces declared types.** A new `ConstraintKind::Type` rides the standard transaction check pipeline: every asserted datom on an attr whose post-tx `db.attr.type` declaration exists must conform to the declared type expression, or the transaction rejects with the standard constraint violation (the kind's ident is `db.attr.type` itself, mirroring how `Required` names `db.schema.attr_required`). Undeclared attrs stay unconstrained; retracts are never checked (retraction loosens state, never violates it).
2. **Declarations get the completeness backstop.** A transaction that asserts or retracts a `db.attr.type` datom re-checks every current value of the affected attrs, so a declaration that strands nonconforming values fails at declaration time — the same backstop requiredness uses.
3. **The native conformance mirrors `type.check` over the same data.** `value_conforms` reads the closed grammar from the store: the primitive refs by value type, `value()` as the top, `predicate()` as the clause-box check (with the named-predicate reading), `db.type()` by membership alone (the instances are the expression values), the fixed-length list, `list.of`, `map.of`, and `union` constructors compositionally, and the schema-ref case by the composed membership walk — entity values by membership, box values by membership plus the head's `db.shape`, arity-exact against any declared shape (the arity-overload reading). Ident names resolve through `db.ident` post-tx, so a whole-glossary load (one transaction, ADR-0047(5)) sees its own grammar heads.
4. **Command-family box values conform by membership alone.** A command value is an invocation specification whose slot elision is the applier's convention — `ui.picker.command` elides the leading subject and the trailing payload, `ui.picker.run` checks the full arity and throws the standard mismatch. The shape contract for commands is enforced where the command is applied, not where it is stored; the command's declared `db.shape` remains the static pass's material.
5. **The bare structural list ref conforms any list** (the fixed-length form is the compound expression), matching `type.check.list`'s parts-less case.

The corpus was brought to compliance in the same pass: the fixture rigs stamp the families their typed slots name (boards, morphs, sounds, songs, themes, slides, attr refs), the doc-browser demo's `example.select` writes `ui.screen.selected` instead of storing an entity ref in `db.doc`'s text union, and the entry-rendering guard fixture holds its clause in `ui.morph.value` rather than the string-typed `db.label`. The work-budget test's clone allowance gains the per-ask term (the ask that runs each test attr materializes the checkout once).

## Consequences

**Easier**: typed attrs actually reject bad writes — the declared types are contracts, not prose. The engine, the glossary checker, and the static gate now read one grammar and one schema graph, so a type expression means the same thing in `db.attr.type`, `type.check`, and the write path. Commit-time `type.check` in the editable entity table remains as a render-time guard; the write path is the floor beneath it.

**Harder**: fixtures must write complete family members — a schema-typed value carries its membership and (through requiredness) the family's required attrs, so test rigs mint real entities rather than bare references. Rejection is transactional: a violating write throws the standard constraint error the command vocabulary already surfaces.

**Follow-up**: none — backlog #9a46bfeacfcd is closed by this ADR; its dependents (the editable entity table's phase-2 item and the datalist/combobox question) now reference the landed enforcement. The static-analysis compatibility relation remains #369147761c97, a separate question.
