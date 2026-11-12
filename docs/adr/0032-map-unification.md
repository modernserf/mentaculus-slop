# ADR-0032: Map unification — exact key sets, keys never bind

- **Status**: Accepted
- **Date**: 2026-11-11

## Context

Question #31 — how (and whether) maps unify (`{X => 1} = {a => Y}`) — was
explicitly deferred by [ADR-0004](0004-map-keys.md), which decided key
semantics at insertion. The prototype engine has carried a placeholder stance
since ADR-0022(c): maps unify when both sides are maps with equal key sets,
values unify pairwise, a non-ground key fails, and a map against a non-map
fails — recorded as *a* behavior so the engine had one, not the answer.

Since then the ground has shifted: [ADR-0031](0031-pattern-matching-grammar.md)
made `=` itself a pattern position and ratified exact-key-set map *patterns* —
which is map unification in every pattern position (clause heads, handler
heads, `=`). Leaving the placeholder standing would leave a load-bearing part
of the language contract labeled as a stand-in.

## Decision

**(1) Maps unify; the placeholder is ratified as the rule.** A map value is an
ordinary value: `=` (and every pattern position — ADR-0031) unifies maps
structurally. There is no separate map-matching mechanism.

**(2) Exact key sets — no subset matching.** Unification succeeds only when
the two sides have equal key sets, values unifying pairwise. Partial/subset
map matching is deliberately absent from `=`: it would make unification
asymmetric (one side's shape reads, the other's doesn't) and break the
relational reading — either side may hold the bindings. Subset-style
vocabulary, if ever wanted, belongs to stdlib predicates, not to unification.

**(3) Keys never bind.** A key position containing a bindable variable — on
*either* side — fails the match, even when the other side has a ground key it
could bind to: `{X => 1} = {a => Y}` fails (X is bindable; Y in value position
would have bound freely). This extends ADR-0004's insertion rule to
unification, for the same two reasons ADR-0004 gives: an unbound key has no
stable position in the sorted structure, and binding a key would retroactively
mutate an immutable value's key set (`{foo(a), foo(b)}` collapsing to one item
under `a = b` is exactly the mutation ADR-0004 forbids). Ground-at-key is a
property of *map values*, not of insertion syntax — materializing a map term
with a bindable key fails cleanly (predicate failure), and unification
requires both operands ground in key position.

**(4) Set members unify only with set members.** A key-only item carries an
absent value, and absent is not a value: `{a} = {a}` succeeds; `{a} = {a => 1}`
fails. Present values unify pairwise through ordinary unification (variables
bind in value position from either side).

**(5) A map against a non-map fails** — except a bare variable, which binds as
usual. Lists are boxes; boxes are not maps; strict across types, like all
unification.

**(6) Key equality is the standard value ordering** — what the sorted
structure itself uses: box keys by entity-id identity (ADR-0004), numerics
with the fixed NaN placement (ADR-0026), strings byte-exact. This agrees with
`=` everywhere, including the NaN case (canonical NaN, one payload — `nan = nan`
succeeds and a `nan` key matches a `nan` key).

## Consequences

- **Engine behavior is unchanged** — this ADR promotes the tested prototype
  stance to the language contract; enforcement is pinning tests.
- **Question #31 closes.** The last undecided corner of ADR-0004's map
  semantics is settled; map patterns (ADR-0031 decision 5) cite this as their
  underlying rule.
- **`{X => 1} = {a => Y}` fails** — the question's own example — and that is
  the intended reading: keys are identities, not slots. Programmers extract
  keys as values through the stdlib vocabulary (map.item and friends), not
  through unification.
