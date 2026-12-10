# Workstream: datom-pull

Charter (seeded from triage in the primary workspace): implement [ADR-0123](../adr/0123-datom-pull.md) in the engine — `db.pull(entity, patterns)`, the row read whose members are ADR-0120 attr-headed patterns with the entity slot elided, lowering to successive `db.datom/3` calls in written order — then pin it with executable tests and migrate the measured same-entity read clusters. ADR-0123 itself is in the seed commit; this workstream makes it true in code. Prerequisite landed: ADR-0120/0121 (the attr-patterns workstream) — the pattern shape and the recorded-attr table this feature rides.

## Problem

ADR-0120's sugar removed the positional-attr noise from single-fact reads, but the densest remaining shape is the group read: one entity's attrs read as a struct, spelled today as N consecutive `db.datom/1` calls with the entity repeated in every one. Measured on the post-migration tree: 50 clusters of ≥2 consecutive same-entity attr-headed reads across `glossary.mnt` and `demo.mnt` (119 lines; the editor's value/caret/anchor triple the canonical case, 4-attr render clusters the largest). The repetition is structural noise — the reader reconstructs the "one read of one entity" grouping by eye.

## Decisions already made at triage (do not relitigate — ADR-0123, in the seed)

- **The form**: `db.pull(entity, patterns)` — second argument a literal list of attr-headed boxes (the `db.query` pattern-list precedent, NOT braces: the ground-keys rule, ADR-0004/0005, rules brace sets out); the first argument supplies every member's entity slot. `db.pull(state, [ui.morph.value(s), demo.editor.caret(c), demo.editor.anchor(a)])` ≡ the three `db.datom/3` calls in list order.
- **Member shapes**: 1-slot core (value pattern); 0-slot admitted (the `(e, a)` presence probe — free); 2-slot member (explicit entity) is a load error — mixed-entity groups stay on `db.datom/1`/`db.query`.
- **The entity slot is an ordinary pattern** — a variable entity is admitted by the lowering (the constrained-enumeration reading), documented as secondary, never special-cased.
- **Strict and ordinary**: absence of any member fails the whole predicate; optional reads stay on `try` + `db.datom/1`; per-member optionality rejected for now (the migration data does not demand it). Multi-valued members are generators — one solution per datom, index order.
- **One position only**: the `db.pull` argument list — never a `db.query` member shape; no out slot; no map-returning form (rejected, not deferred — Datomic pull's map result is a second spelling of the same data plus a new value shape).
- **Argument order** entity-first, patterns-second — ADR-0120's inheritance verbatim ("future pattern syntaxes over datoms inherit this order").
- **Name `db.pull`** — Datomic's pull API the established term for the struct read; `db.get` rejected (collision with `map.get`'s ok/fail option reading), `db.row` rejected ("row" is the TEAV transaction row in this codebase's own vocabulary).
- **Storage discipline**: the sugar never reaches storage — canonical `db.datom/3` in stored clause values, stamps, and batches (the splat/comprehension discipline, extended).
- **Head validation** rides ADR-0121's recorded-attr table at the same compiled seams — member heads raise the same load errors as `db.datom/1`, plus the 2-slot shape error.
- **Writes stay explicit** — `db.pull` is a read; the ADR-0009 asymmetry and the command channel untouched.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Lowering shape and literal-only enforcement**: the second argument must be a literal list at lowering (a variable or computed list cannot be desugared or validated statically — the ADR-0121 discipline, purity includes resolution; reject loudly, never interpret at runtime). Pin how both compilers splice the N goals — interpreter lowering and loader value-compile shape-for-shape identical (ADR-0121's two-compilers rule) — where member-position errors surface, and confirm the lean that no dedicated runtime builtin arm is needed: the runtime sees only `db.datom/3`, as with ADR-0120's sugar. One mechanism ADR should cover it; reserve the second number for the spill.

## Slices

1. **Engine lowering** — both compilers: `src/interp/lower.rs` and the glossary loader's clause compile splice `db.pull(e, [p1, …, pN])` (literal list only) into N `db.datom/3` goal terms in list order, the entity slot of each member bound to `e`; member validation through the ADR-0121 recorded-attr table (unknown/non-attr/variable head, non-list or non-literal second argument, and 2-slot members — all loud per ADR-0120's error posture); `src/interp/builtins.rs` unit tests pinning the equivalences (1- and 0-slot members, absence fails the whole predicate, a multi-valued member generating one solution per datom in index order, a variable entity unifying across members, order preservation) and the error cases (2-slot member, non-literal list, unknown/non-attr head); storage discipline pinned (stored shapes canonical).
2. **Glossary entry + executable pin + migration pass** — the `db.pull` glossary entry (full `db.doc`, the read-family division of labor stated: `db.datom/3` head-wildcards, `db.datom/1` the bound-attr single fact, `db.pull` the same-entity group) with a `test()` attr exercising the core equivalence, strict absence, and the generator case (the glossary test runner is the gate); then the judgment migration over the measured clusters — 50 in `glossary.mnt`/`demo.mnt` (119 lines), dense sites only: consecutive same-entity attr-headed `db.datom` reads become one `db.pull` call — mixed-entity groups, `try`-guarded reads, head-wildcard neighbors, and id-punning reads stay put. Drift tests and glossary `test()` attrs pass unchanged in meaning.
3. **Docs close-out** — the mechanism ADR(s) from the reserved range; cross-reference pass so the `db.datom`, `db.query`, and `db.pull` entries, database.md § Queries, and the syntax cheat-sheet's pattern section agree on which shapes appear where and when each spelling is the house form; DESIGN.md ADR index lines for any new ADRs are merge-time shared-file sync, not workstream edits.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — glossary gloss bullet for `db.pull` is already in the seed; ADR index lines for any ADRs landed from the reserved range.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or other workstreams' charters.

Status: merged into main on 2026-12-10.
