# ADR-0038: Ordering family as glossary clauses — `ord.cmp` the one native builtin

- **Status**: Accepted
- **Date**: 2026-11-12

## Context

ADR-0037 landed the `ord.*` family all-native — decision 3's "the `bytes.*` landing path: static table, `db.schema(predicate.builtin())` glossary entries, no `predicate()` clause". But only `ord.cmp` is primitive: it reads the value ordering and constructs the case values. Every other member is a one-line derivation over the cmp result — the bijection the glossary already states in prose (`ord.lt(a, b)` iff `ord.cmp(o, a, b)` succeeds with `o = ord.lt()`, and so on). Implementing those derivations as native Rust duplicated them a second time, in a third language layer, far from the documentation that defines them.

The codebase already has a home for vocabulary defined in language: ADR-0025's DB-resident clauses, carried as `predicate()` attrs on glossary entries — the path `boolean`/`option`/`result` took ("DB-resident glossary clauses, never builtins"). An interim engine-side seeding of the definitions as boot clauses was rejected: it created a parallel definition surface the glossary does not carry, invisible to the documentation's executable tests and to the re-load development loop.

The drift-test discipline forces the landing split: `HEAD_NAMES` is the exact-set source of truth for the `predicate.builtin()` marker, and a marked entity may not carry a `predicate()` clause alongside it — so a head with a glossary clause cannot stay in `HEAD_NAMES`.

## Decision

`ord.cmp` is the family's one native builtin. The wrappers `ord.lt`/`ord.le`/`ord.gt`/`ord.ge` and the selectors `ord.min`/`ord.max` become DB-resident glossary clauses over it — `predicate()` attrs in `docs/glossary.mnt`, the `boolean`/`option`/`result` shape:

- `ord.lt(a, b):: ord.cmp(o, a, b), o = ord.lt() end` — and symmetrically for `ord.gt`.
- `ord.le(a, b):: ord.cmp(o, a, b), o != ord.gt() end` — and symmetrically for `ord.ge`; the bijection's complement reading.
- `ord.min(out, a, b):: ord.cmp(o, a, b), (o != ord.gt() -> out = a ; out = b) end` — and symmetrically for `ord.max`; the tie rule falls out of the guard (`ord.eq()` satisfies both `!=` guards, so a tie takes the first argument, ADR-0037 decision 3 unchanged).

The six heads leave `HEAD_NAMES` and their entries drop `predicate.builtin()` for `predicate()` — the drift test's exact-set equality is what makes the split auditable. `ord.lt`/`ord.eq`/`ord.gt` stay in `VALUE_HEAD_NAMES`: the ordering _values_ are engine-constructed and stay core-seeded (ADR-0037 decision 1 untouched), and because the heads are then still reserved, the loader's reserved-head pass pins the `ord.lt`/`ord.gt` entries to those same derivations — the stored clauses land on the core-seeded case entities and dispatch through the `db_clause` fallback the moment the static table has no arm at that (name, arity). `ord.eq` remains value-only (no `ord.eq/2`, `=` already is value-ordering equality).

Semantics are pinned unchanged by ADR-0037 and the entry tests: no strict input slots, unresolved inputs fail, out slots unify, every member deterministic, never throws.

## Consequences

- One definition surface per vocabulary family: the glossary carries the wrappers' code, doc, and tests together, and the executable-test run exercises the shipped definitions (not a parallel engine copy).
- Bare-session behavior changes, accepted: `ord.lt(1, 2)` before any `:load` throws `db.error.does_not_exist` — the standing rule for DB-resident vocabulary (`boolean`/`option`/`result` behave identically). Constructing and comparing ordering values still works bare (`ord.cmp`, the case boxes, the schema edges are core-seeded).
- The wrappers become session-redefinable like any DB-resident clause (a session `define` shadows the glossary clause for that session; a re-load restores it). They were engine-owned before.
- The engine drops the wrapper Rust (~90 lines); `ord_input`/`ordering_value`/`ord_cmp` remain the family's whole native surface. The `db_clause` fallback's reserved-head note changes meaning: a reserved head now _does_ reach stored clauses when the static table lacks an arm at its arity.
- `HEAD_NAMES` and the marked-glossary set shrink by six names together; the lowering collision check no longer rejects user definitions of the six (the DB-resident standing rule, same as `boolean`).
- Follow-ups unchanged: comparator-driven generic algorithms and collated comparison stay deferred under ADR-0037 decisions 6–7.
