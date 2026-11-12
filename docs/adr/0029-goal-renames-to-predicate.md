# ADR-0029: Naming the callable: "goal" renames to "predicate"; "box" stays

- **Status**: Accepted
- **Date**: 2026-11-11

## Context

Two long-standing naming open questions (#1 and #18 in DESIGN.md's table):

- **"box"** — the dual-role compound (database id + list of values; data structure _and_ call form) needs a name abstract enough for both roles. The docs have flagged the term as contested ("Naming note: 'box' is not settled") since the first design pass.
- **"goal"** — the Prolog loanword names a clause-body element here, but the term is used differently than in Prolog: inline clause bodies act as lambdas, which Prolog has no inline form for. Worse, the vocabulary is _split_ the way Prolog's is: Prolog says "predicate" for the definition and "goal" for the callsite instance, and this project inherited the split — "predicate" appears informally throughout the prose wherever the _callable thing_ is meant ("stdlib predicate", "string-comparison predicates", "loaded predicates recurse and compose"), while "goal" is reserved for the thing being solved.

The criterion for the callable's name (recorded from the design discussion): one word should cover the whole family the way "function" does in JavaScript — a function definition, a function callsite, and a closure can all be called "function". Code-as-data collapses Prolog's reason for the split: a stored clause value _is_ the callable, so definition, callsite, and closure need not be distinguished by vocabulary.

A rename has a hard cost deadline: reserved-vocabulary idents derive their UUIDv5 ids from the name string (ADR-0023(c)), so renaming after code-in-DB (T3) and user data exist becomes a data migration instead of a sweep.

## Decision

**(a) "goal" renames to "predicate" everywhere — language surface, glossary, docs, and engine internals.**

- The clause-body element is a **predicate**: a named-clause call, a builtin call, or an inline clause body. A body is a list of predicates to solve.
- The inline-clause/closure reading becomes natural: an inline clause body is an **anonymous predicate** — the JS "a closure is a function" move. The original #18 complaint (Prolog has no inline clauses, so "goal" is a misnomer) dissolves: here the stored clause value is the predicate, and calling one is solving it.
- The value form is a **predicate value** (what `apply` takes; what the `goal()` attr carried).
- Surface renames: the attr ident `goal` → `predicate` (ADR-0025's DB-resident clause carrier); the schema `goal.builtin` → `predicate.builtin`; the `apply` type-mismatch strings `goal`/`goal value` → `predicate`/`predicate value`.
- Prose renames: "goals" → "predicates" where the element is meant ("goals with multiple solutions" → "predicates with multiple solutions"); "goal list" → "predicate list"; "the goal decomposes/constructs" (overloaded readings) → "the predicate decomposes/constructs".
- Query-vocabulary wording (#53) sharpens for free: what were "predicate goals" (boolean tests over bindings) are **filter predicates** — no longer self-contradictory.
- Engine internals rename with the surface (the IR `Goal` type, machine/builtin machinery, doc comments) so the implementation vocabulary matches the language contract.

**(b) "box" stays.** The designer has settled into the term; the data/call duality it must carry is documented and stable; the Rust engine is internal to the project's author, so the collision with cargo/container "boxes" costs little; and every alternative examined (`term`, `form`, `tuple`, `cell`, `node`, `object`) either collides with an existing use, misses one of the two roles, or drags unwanted connotations. Question #1 closes as _keep_ — the contested-name flag is retired, and glossary/doc "contested name" notes are removed.

**Terminology sweep note:** this ADR's landing applied the rename mechanically across the five design docs, the glossary data file, and the earlier ADRs, so the corpus reads consistently in the new vocabulary. Where an earlier ADR's prose says "goal", it now says "predicate"; no earlier decision changes meaning — only the word does. (The distinction ADR-0011 draws — fail vs. throw as outcomes of _solving a predicate_ — is unaffected.)

## Consequences

- One family word: "a predicate definition", "a predicate call", "an anonymous predicate", "a predicate value" — matching the "function" analogy directly.
- Reserved-vocabulary ident ids change (`goal`, `goal.builtin` re-derive from the new strings). Engine-side only today; the sweep lands before code-in-DB, which was the deadline's purpose.
- The glossary entry ids, validator known-head list, drift tests, printer, and REPL error strings move together (enforced by `cargo test`).
- The name "goal" survives only as history (this ADR, and DESIGN.md's resolved row #18).
