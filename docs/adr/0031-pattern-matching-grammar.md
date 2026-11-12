# ADR-0031: Pattern-matching grammar — patterns are expressions in unification positions

- **Status**: Accepted
- **Date**: 2026-11-11

## Context

Open question #5 asks how the pattern-matching syntax interacts with the
name↔id indirection — can patterns match on structure? on names? ADR-0015 made
comprehension binding slots clause-head slots and deliberately deferred
"nested patterns, structure vs. names" here.

The prototype engine already answers most of this by construction: clause-head
parameters are lowered as ordinary expressions and unified with the call
arguments (the machine's call path), `catch`/`provide` handler heads unify
with the thrown/sent value (ADR-0011 decision 5), box-literal heads resolve
through the ident table at lowering (ADR-0023), map unification has the
ADR-0022(c) placeholder stance, and the fail/throw split (ADR-0011) makes a
mismatched pattern a failure. What is missing is the decision itself: whether
a separate pattern grammar exists at all, and the pinning of the
by-construction semantics as the language contract.

## Decision

**(1) No separate pattern grammar.** A **pattern** is an ordinary expression
in a position where it is unified against a value — a *pattern position*. The
pattern positions are: the parameter slots of clause heads (named, anonymous,
and comprehension heads alike — ADR-0015), the handler head of
`catch`/`provide` (ADR-0011 decision 5), and the `=` predicate itself. There
is no pattern-specific syntax — no match operator, no destructure form, no
type annotations. Computing forms (operator expressions, calls) in a pattern
position lower per ADR-0013: they compute a value, they do not match
structure; a pattern position that needs computed structure binds the computed
value to a variable and matches that.

**(2) Structure matching is decided: nesting is term nesting.** Box, list, and
map literals nest arbitrarily in pattern positions, and a nested literal
matches the corresponding structure of the matched value — a box pattern's
head id must equal the value's head id and its items unify pairwise; lists
unify element-wise; an arity/length mismatch fails. Nested patterns are not
new machinery; they are nested terms.

**(3) Name matching goes through the id indirection: identity, never
strings.** A written ident in a pattern position resolves to its entity id at
lowering (the ident table, ADR-0023); matching compares ids, never name
strings. Two names resolving to one id match identically — aliases are one
entity — and a name pattern never matches a string value that happens to
spell the name. The name is the written surface of the id, not a matchable
value.

**(4) Variables in patterns follow the position's scope regime.** A free name
in a pattern is a variable, bound by unification. Repeated free names within
one pattern co-refer: `same.pair(x, x)` is an equality constraint — the
repeated variable must unify with both positions, so unequal arguments fail
the match. The scope the bindings land in is each position's decided regime:
clause-head patterns are clause-local (the plan pin; question #57 owns any
capture change), handler-head patterns are in the enclosing scope (the pinned
v1 handler-scope stance). `_` is the anonymous wildcard, fresh per occurrence.

**(5) Map patterns: exact key sets, ground keys.** A map literal in a pattern
position matches when both sides are maps with equal key sets and the values
unify pairwise — the ADR-0022(c) placeholder stance, since ratified as the
map-unification rule by [ADR-0032](0032-map-unification.md). There is no
partial/subset map-matching syntax. Keys must be ground (ADR-0004): a pattern
key containing a bindable variable (`{k => x}` with `k` fresh) parses but the
match fails dynamically; `_` in key position is allowed and fresh per
occurrence.

**(6) Literal patterns are exact.** Strings match byte-exact (no
normalization). Numerics match strictly — int never matches float (`1` does
not match `1.0`, the strict-numerics pin); float patterns follow `=` (the
value ordering, ADR-0026): `nan = nan` succeeds, so a `nan` pattern matches
any NaN (the NaN test). `inf` and bytes literals match exactly.

**(7) Box-pattern heads are idents; no head wildcards, no id literals.** A box
pattern's head is a written ident resolving to an entity id. A variable head
(`X(v)`) is *not* a wildcard — `X` resolves as an ordinary ident (minting a
fresh entity if unrecorded, per ADR-0023), so it matches the box whose head is
that entity; capturing "whatever head" has no syntax. Head entities as values
travel through the 0-item box form (`ok()`) and stdlib accessors. There is no
id-literal syntax: names are the only source surface for ids (ADR-0023).

**(8) No type annotations or schema-membership patterns.** Types are data,
checked by `type.check` (ADR-0003); matching is case-exact on head ids.
Schema-membership matching — a pattern naming a schema and matching any member
case — is out of scope here: it is question #50's subject (enum-wide catch)
and stays open there.

**(9) Pattern failure is failure.** A pattern that does not match yields zero
solutions — consumed by control flow (the ADR-0011 split). It never throws: a
mismatched pattern is absence, not an error. (`db.error.type_mismatch` throws
from builtins that check types are a separate mechanism.)

**(10) Head patterns bind; they do not yet dispatch.** In the prototype there
is one clause per (name, arity) (ADR-0022(e)), so head unification binds but
never selects between clauses. When multi-clause (name, arity) lands with
code-in-DB (ADR-0025 stage 2), head unification becomes clause selection; the
ordering questions are owned by that work. Nothing in this grammar forecloses
it — selection is the same unification run against more candidates, and until
then the ambiguity error (ADR-0025) keeps a multi-match a throw rather than a
silent choice.

## Consequences

- **The engine's existing behavior is the contract.** Nearly all of this pins
  what the prototype already does; enforcement is tests, not new code.
- **Comprehension bindings inherit the full pattern grammar** (ADR-0015's
  inheritance), including nested patterns and repeated-name constraints —
  `[pair(x, x) for pair.of(l)]` needs no new rules.
- **Question #50 remains the only pattern-extension discussion open**; this
  ADR does not decide enum-wide catch matching.
- **Dispatch ordering is deliberately deferred** to the code-in-DB work
  (ADR-0025 stage 2); this grammar constrains it not at all.
