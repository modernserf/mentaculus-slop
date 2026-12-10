# ADR-0123: Datom pull — `db.pull(entity, patterns)`, the row read

- **Status**: Accepted — mechanism amended by [ADR-0125](0125-db-pull-clauses.md)
- **Date**: 2026-12-10

> **Amendment (ADR-0125).** The decision bullets below describe `db.pull` as a lowering with load-error member validation, a literal-only pattern list, and the no-storage discipline. ADR-0125 supersedes exactly that mechanism layer: `db.pull` ships as a DB-resident predicate (one recursive clause, member-shape dispatch inside it), computed pattern lists are admitted, member heads ride `db.datom/3`'s fail-never reading (unknown and non-attr heads yield zero solutions silently, loud validation deferred), and the call box is the stored shape. The semantics this ADR pins — strictness, written order, generator members, the variable-entity reading, one position only, writes stay explicit, the read-family division of labor — stand as written.

## Context

[ADR-0120](0120-attr-headed-datom-patterns.md) landed the attr-headed single-fact read — `db.datom(ui.morph.size(morph, size(w, h)))` — and the migration migrated 727 call sites. What it deliberately did not touch is the **row read**: the densest remaining shape, where one entity's attrs are read as a group. The editor's state triple, a render clause reading a morph's size, value, and view in a row — today each is its own `db.datom/1` call, and the entity name repeats in every one:

```
db.datom(ui.morph.value(state, s))
db.datom(demo.editor.caret(state, c))
db.datom(demo.editor.anchor(state, a))
```

The repetition is not just length; it is structure the reader reconstructs by eye: these three lines are one read of one entity's fields — the struct the entry notation writes attr-by-attr. Measured on the post-migration tree: 50 clusters of ≥2 consecutive same-entity attr-headed reads across `glossary.mnt` and `demo.mnt`, 119 lines total (the largest: a 4-attr render cluster). Real but secondary to the single-fact form — the honest comparison is that ADR-0120 covered ~760 sites, this covers ~120.

The user-facing fork is the spelling. Candidates examined:

- **A brace set** — `db.get({ui.morph.value(s), demo.editor.caret(c)}, state)`, the anonymous-entry resonance (ADR-0109). Rejected on the ground-keys rule: brace collections are sets whose keys are ground at insertion (ADR-0004/0005), and every member here carries an unbound pattern variable. Admitting it would mean declaring braces-in-this-position as pattern syntax rather than data — a new concrete-syntax exception of exactly the kind ADR-0120's "patterns are ordinary boxes" stance exists to prevent.
- **A list of attr-headed boxes** — the `db.query` pattern-list precedent: an ordinary list value whose elements are pattern boxes, variables and all. No new syntax, no ground-keys conflict, and the shape composes with the machinery ADR-0121 just built. Chosen.
- **The name** — `db.get` rejected: `map.get`'s option reading (the ok/fail value triple) is the most prominent `get` in the vocabulary, and a `db.get` that _fails_ on absence beside it invites exactly the wrong expectation; `get` also says nothing about the row shape. `db.row` rejected: in this codebase "row" is the TEAV transaction row (a transaction's datoms are contiguous — database.md); the entity's attr set is not that. `db.pull` chosen: Datomic's pull API is the established database term for reading several attributes of one entity as a struct, and the name is honest about the operation being a struct read, not a scalar get.

One scope fork narrowed the design: is the row read a query unit or a goal?

- **A `db.query` unit** would hand the members to the planner — but a same-entity member set is not a join to optimize: with the entity bound, every member is an EAVT `(e, a)` prefix probe; there is nothing to permute, and admitting the shape into `db.query` would drag the pattern-list validation and the permutation contract in for no gain.
- **A pure goal** — the conjunction spelled in the body, lowering to successive `db.datom/3` calls. Programmer-ordered like every goal, one desugaring rule, the runtime untouched. Chosen.

## Decision

**`db.pull(entity, patterns)` — one new builtin whose second argument is a list of ADR-0120 attr-headed patterns with the entity slot elided; the first argument supplies that slot for every member. It lowers to successive `db.datom/3` calls in written order, in both compilers.**

- **The core equivalence**: `db.pull(state, [ui.morph.value(s), demo.editor.caret(c), demo.editor.anchor(a)])` ≡ `db.datom(ui.morph.value(state, s))` ≡-conjoined with the caret and anchor calls — precisely, it lowers to the three `db.datom/3` forms in list order. One pattern per member; no nesting (the attr reading applies to each member's outermost head only, as in ADR-0120).
- **Member shapes**: the 1-slot form (value pattern) is the core; the 0-slot form is admitted — `db.pull(morph, [ui.morph.size(m, s), ui.morph.view()])` reads the second as the `(e, a)` presence probe, which falls out of the lowering for free. A 2-slot member (an explicit entity inside the member) is a **load error** — the shared entity is the binding; a mixed-entity group is exactly what `db.datom/1` and `db.query` remain for.
- **The entity slot is an ordinary pattern.** A variable entity is admitted by the lowering — `db.pull(e, [ui.morph.value(s), demo.editor.caret(c)])` unifies `e` across all members, the constrained-enumeration reading ("entities carrying all of these attrs") — documented as secondary, never special-cased: it is what successive `db.datom/3` calls with a shared variable already do.
- **Strict and ordinary.** Absence of any member fails the whole predicate (the ordinary read discipline — absence is failure, consumed by control flow, never a throw); optional reads stay on `try` + `db.datom/1`, and per-member optionality is rejected for now (the measured clusters are predominantly required reads; the `try`-outside form is legible and the migration data does not demand more). A multi-valued member is a generator: one solution per datom, in index order, the ordinary `db.datom` reading with no new reorder rules.
- **One position only: the `db.pull` argument list.** Not a `db.query` member shape — a shared-entity conjunction inside a query unit stays spelled with `db.datom/3` members, where the planner's permutation contract already governs it. No out slot, and **no map-returning form** (Datomic pull's map result): a map keyed by attr is a second spelling of the same data plus a new value shape in the value model, and pattern binding composes with unification — the caller shapes its own result with the existing vocabulary. Rejected, not deferred.
- **Argument order is entity-first, patterns-second** — ADR-0120's stated inheritance verbatim ("future pattern syntaxes over datoms inherit this order"); there is no single out slot, so ADR-0006 does not force anything else, and subject-first matches the entry notation the form exists to mirror.
- **The sugar never reaches storage** — the ADR-0013/0014 discipline, extended: stored clause values, `db.tx.command` stamps, and batch lists carry only canonical `db.datom/3` calls. Head validation rides ADR-0121's recorded-attr table at the same compiled seams — unknown, non-attr, or variable member heads are the same load errors `db.datom/1` raises, plus the new shape error for a 2-slot member.
- **Writes stay explicit** — unchanged from ADR-0120; `db.pull` is a read, and the read/write asymmetry is untouched.

### Left to the reserved range (mechanism, not semantics)

- **Lowering shape and literal-only enforcement.** The second argument must be a _literal_ list at lowering — a variable or computed list cannot be desugared or validated statically, and the ADR-0121 discipline (purity includes resolution; patterns are compile-time shapes, the `db.query` literal-list stance) says the form is rejected loudly rather than interpreted at runtime. The mechanism ADR in the reserved range pins how both compilers splice the N goals (interpreter lowering and loader value-compile must stay shape-for-shape identical, ADR-0121's two-compilers rule), where member-position errors surface, and confirms the lean that no dedicated runtime builtin arm is needed — the runtime should see only `db.datom/3`, as with ADR-0120's sugar.

## Consequences

**Easier**: the 50 measured clusters collapse — the editor's three-line triple becomes one `db.pull(state, […])` call that reads as the struct it is; the entity is named once per read, not once per attr; the vocabulary gains its natural next step after the single-fact sugar without touching the runtime, the planner, storage, or the reorder rules.

**Harder**: a third spelling in the datom-read family, needing a documented division of labor — `db.datom/3` for the head-wildcard shapes, `db.datom/1` for the single fact with a bound attr, `db.pull` for the same-entity group; the docs convention grows one bullet (attr-headed when the attr is bound; pull when the entity's attrs cluster). The usual two-spellings tax applies during migration: both forms are permanently legal, migration is judgment-based and unforced.

**Follow-up work**: the `db.pull` glossary entry (with an executable `test()` pin — the runner is the gate); the judgment migration over the measured clusters in `glossary.mnt` and `demo.mnt` (mechanical at the dense sites; mixed-entity, `try`-guarded, and head-wildcard neighbors stay put); cross-references in the `db.datom`, `db.query`, and `db.pull` entries, database.md § Queries, and the syntax cheat-sheet's pattern section; the mechanism ADR in the reserved range.
