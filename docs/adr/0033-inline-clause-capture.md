# ADR-0033: Inline-clause lexical capture — free names resolve through the enclosing scope

- **Status**: Accepted
- **Date**: 2026-11-11

## Context

Question #57: inline clause literals (anonymous `[params]:: body end` and the
comprehension desugaring) were pinned by plan to be wholly clause-local —
free names mint fresh variables that never co-refer with the enclosing scope —
because the collect's whole-tree alpha-rename would detach any shared alias.
The consequences were severe: comprehensions could not consume enclosing
collections at all (`[x for list.member(x, ys)]` with outer `ys` failed —
their most basic use), the stdlib's derived list/map vocabulary
(`list.map`/`list.filter`/`map.values` family) had to stay engine-side because
a stored clause cannot carry these definitions over its own arguments, and
`apply` threw on clause values.

The pin also contradicted [ADR-0014](0014-comprehension-desugaring.md)'s own
prose ("the body predicates see exactly the enclosing scope at the point of
use — no capture rules"), a divergence flagged in the lowerer for the next doc
pass. The options were: stay clause-local; value-capture at construct time
(mechanically wrong — a clause literal is lowered once, before the machine
runs); explicit capture lists (notation burden on a set ADR-0030 just
closed); or lexical variable sharing.

## Decision

**(1) Anonymous clause literals capture lexically.** A free name in an
anonymous clause literal's body (or computed head slots) that resolves in the
enclosing scope at lowering captures it. The rule is lexical at LOWER time: a
name that first occurs inside the clause is clause-local (the Prolog rule) —
source order decides. Binding slots are parameters and shadow the enclosing
scope (ADR-0015, ADR-0031 decision 4 unchanged); `_` is never captured.

**(2) The mechanism is capture-as-extra-arguments.** The lowerer records each
capture as a `(slot, caller term)` pair: the slot is a clause-owned variable
minted under the captured name (later occurrences of the name resolve to it,
so co-references share one slot); the caller term is the enclosing scope's
variable. Call time appends the caller terms as extra arguments and unifies
them with the slots — ordinary call mechanics, so the clause stays
self-contained and the collect/call alpha-renames need no skip set: slots
rename with the tree, caller terms never rename. Reads see the enclosing
binding; because unification aliases, a body binding of a captured variable
writes through to the enclosing scope on direct calls.

**(3) Enumeration-local writes.** The collect family restores the subst after
each solution (collection is a side-effect-free fold into a value — the
ADR-0014 re-collection contract), so a write to a captured variable inside a
comprehension/collect body does not survive the collect. Reads always alias.
Direct calls (`apply`, clause calls — spliced into the live deque) write
through.

**(4) Definitions and values are environment-free.** Named definitions are
global: their bodies' free names stay fresh locals, and the capture walk
inside a definition stops at the definition's boundary (an inline literal
inside a definition captures the definition's locals, never the lowering
context outside it). A clause VALUE (materialized data) carries no live
environment: materialization freezes capture slots (bound → values, unbound →
detached trails). `apply` now CALLS clause values (replacing the
`type_mismatch("predicate", "clause")` rejection): `stored_clause_body`
reconstructs the runnable IR and bindings flow through the params only.

**(5) The serialization records the linkage.** The clause value box gains a
third item — the capture pairs, each a 2-item list `[slot, caller_term]`
(materialized: frozen values or trails). This is what makes the DB round trip
work: `value_to_term` converts var ids verbatim, and `stored_clause_body`'s
one-map rename includes a caller term when its id is one of the value's own
param ids (re-linking the capture to the consuming call's fresh instance);
external ids stay verbatim (already the enclosing running clause's live
variables). The catch handler's serialization slot keeps its own 2-item
reading — `clause(pattern, [handler_body])` — handlers lower in the enclosing
scope and never capture.

**(6) Parser combinators reject capturing function clauses.** A parser value
is frozen data whose embedded body runs in a later parse-run's subst, where
construct-time capture aliasing would be detached; the parser serialization
carries no capture pairs. `parser.map` (and friends) throw
`type_mismatch("parser", "clause")` for a capturing literal — stored-clause
functions (no captures) work. Lifting this limit means carrying capture pairs
through the parser serialization; deferred, not decided against.

## Consequences

- **Comprehensions consume enclosing collections** — `[x for
  list.member(x, ys)]` with outer `ys` works; this restores ADR-0014's
  original prose, which the interim plan pin had contradicted.
- **The stdlib's derived list/map vocabulary can migrate into glossary
  clauses** — a stored definition like `values.of(mm, out):: out = [v for
  map.item(k, v, mm)] end` works, capture and all. The migration itself is
  follow-on work; the blocker is lifted.
- **Capture is lexical at lowering time**: source order decides whether a
  name captures. The idiom is to mention the variable before the clause that
  captures it.
- **Write-through is uniform for direct calls, enumeration-local for
  collections** — documented behavior, pinned by tests.
- The clause value serialization is now 3-item everywhere a general clause
  value appears (loader output, materialization, `stored_clause_body`, the
  arity peek); the glossary `clause` entry documents the shape.
