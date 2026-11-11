# ADR-0026: Float semantics — IEEE arithmetic, `==` numeric equality, and the total-order reading of `=`

- **Status**: Accepted
- **Date**: 2026-11-10

## Context

ADR-0022(c) pinned the float stances on day one — strict types (`1` does not
unify with `1.0`), int op int stays int with any float operand promoting the
result, `/` always yields float, comparisons numeric and mixed — and then the
phase-① amendment deferred floats entirely: lowering rejects `Ast::Float`,
`/` dispatch-misses into `db.error.does_not_exist("/", 3)`, `float/1` does not
exist, and the unifier's, printer's, and comparisons' float arms sit
unexercisable. The amendment's exit clause is the one this ADR exercises:
"the float pins above apply unchanged when floats land."

The deferral left five decisions genuinely unpinned, and the machinery
constrains each:

- **Zero divisor and float overflow.** IEEE yields `±inf` and `NaN`. The
  throw-based alternative — keeping inf/NaN unconstructible so the value
  space stays closed — collides with the ADR-0022(f) round-trip guarantee
  only if such values can ever arise; the lexer has no literals for them, so
  a printer arm that rendered `inf`/`NaN` could never parse them back.
- **Printing.** Rust's `Display` renders `1.0` as `"1"`, which would
  round-trip a float as an *int* — a type drift, not just formatting. Whole
  floats need a forced decimal point regardless of any other decision.
- **NaN unification.** The value ordering (`value.rs`, IEEE
  `totalOrder`-style, pinned by database.md "the database requires a defined
  total order") makes `NaN` compare Equal to itself — `Eq` must be reflexive
  or `Value` is unsound as an `im::OrdMap` key. The unifier's float arm
  (`unify.rs`, `total_cmp == Equal`) coincides with that equality — so `nan
  = nan` *succeeds* in the code as written — but the arm is unreachable so
  far, so unpinned. The structural fact that decides the fork: **unification
  and ordering are already decoupled.** Ordering lives in
  `ValueData::cmp`/`Eq` and serves map keys, indexes, sort, and the database;
  the language-level `=` lives in `unify_values` and never feeds the
  ordering. The lookup vocabulary already votes for the ordering side:
  `list.index`/`list.member`'s resolved scan compare with `==`
  (`ValueData::PartialEq`, total_cmp), `map.get` looks up through the
  `OrdMap`, `db` indexes order by `ValueData::cmp`.
- **Numeric equality is unaskable.** The comparison tier orders but never
  equates: `1 <= 1.0` succeeds numerically while `1 = 1.0` fails exactly, so
  the only numeric-equality idiom is the `1 <= 1.0, 1 >= 1.0` pair.
- **The unary box.** `-(x)` over a non-literal is inert box data; calling it
  dispatch-misses (ADR-0024 decision 4). Not float-caused, but the same
  numeric bucket — with floats landed, `y = -x` is writeable arithmetic and
  the gap becomes glaring.

Forces:

- **Values are keys.** Whatever floats exist must sort and store
  consistently — the total ordering already handles `inf`, `-inf`, `-0.0`,
  and `NaN` correctly (that is what `total_cmp` is for), so *storing* them is
  a solved problem. The only hard constraint is *writing* them: a value the
  source can name, the printer can render, and the parser can take back.
- **The operator set is fixed but amendable.** ADR-0012 fixes the set; a new
  operator requires an ADR and a parser change, both of which this ADR
  carries for `==`. The comparison tier is the natural home: `==` is the
  equality member of the numeric-order family ADR-0024(5) already defined.
- **IEEE arithmetic manufactures hardware NaNs.** The moment `0.0 / 0.0` is
  a value, payloads arrive from the platform: x86 produces a negative NaN,
  ARM a positive one, arithmetic propagates whatever came in. IEEE
  `totalOrder` orders NaNs *by payload*, so total_cmp-based equality is
  payload-sensitive — left alone, `x = nan`, map keys, and index lookups
  become platform-dependent. The existing code never hits this (only tests
  construct `f64::NAN`); IEEE arithmetic makes it day-one.
- **Reserved-word cost is real.** Bare `inf`/`nan` are otherwise legal
  variable spellings (the ident rule), so reserving them removes two
  variable names — cheap, but a front-end change the lexer, parser fold
  (`-inf` must fold like `-2` does), and language.md must all reflect.

## Decision

1. **IEEE-strict arithmetic; `inf` and `nan` are values, not throws.**
   Division by zero yields `±inf` (`0.0` divisor → `nan`), float overflow
   yields `±inf`, NaN propagates per IEEE. No error cases join ADR-0016 —
   the zero-divisor/overflow throw stance is rejected. The value space stays
   closed *because* the literals exist (decision 2): every value arithmetic
   can produce, the source can write and the round-trip can carry.
2. **`inf` and `nan` are reserved numeric literals.** The lexer emits
   `TokType::Float` for them, so unary minus folds (`-inf` is a literal, the
   `-2` precedent) and they are no longer usable as identifiers. Spellings
   match the doc vocabulary (`inf`, `nan`; negation by the fold).
3. **`/` always yields float** (ADR-0022(c), now implemented): both operands
   promoted to f64, IEEE division, result a float. Exact integer division,
   if wanted later, remains future stdlib vocabulary (an `int.divmod`-style
   family) — not an operator.
4. **Arithmetic promotion per the pin**: int op int stays int (checked;
   integer overflow still throws — integers have no inf literal, and the
   value space must stay closed there); any float operand promotes the
   computation to f64 and the result to a float value.
5. **NaN is canonical at construction.** `Value::float` normalizes every NaN
   to one canonical payload (`f64::NAN`): IEEE arithmetic's hardware NaNs —
   whatever their platform-dependent payload or sign — never enter the value
   space as distinct values; `-nan` folds to `nan`. "NaN is one value" is
   then true by construction, and every total_cmp-based relation below is
   payload-blind automatically. Bit-level NaN payloads are unobservable in
   the language (no bit-cast vocabulary exists or is planned); without this,
   `=` (decision 6), `ValueData::Eq`, map keys, and index lookups would all
   be platform-dependent.
6. **`=` on floats is the value ordering, NaN included — no carve-out.**
   Two floats unify iff `total_cmp` says Equal: `nan = nan` succeeds (the
   placement pinned by database.md and `value.rs`'s reflexive `Eq`, applied
   at the language level), `-0.0 = 0.0` fails (the ordering distinguishes
   them), `1 = 1.0` fails (strict types). One rule, no exception list: the
   unify.rs arm stands exactly as written and becomes exercisable-and-
   correct. `!=` follows from its definition (succeeds iff unification
   fails), so `nan != nan` fails. And this closes the NaN-detection trap:
   **`x = nan` is the NaN test** (succeeds iff `x` resolves to a NaN; with
   `x` unbound it binds, with `x` bound it tests) — no `float.is_nan/1`
   builtin is added. Prolog's intuition is not the constraint: Prolog has no
   NaN and no total value ordering; this engine's pinned stance has said
   "NaN ordered consistently" since database.md.
7. **`==` is strict IEEE value equality** — the equality member of the
   comparison tier (amends ADR-0012's fixed set, joins the tier at
   `parser.rs`'s comparison list, mutually non-associative like its
   siblings: `a == b == c` is a parse error). Semantics: both operands must
   resolve to numbers (an unresolved operand *fails* the predicate — the
   materialize discipline, order-sensitive like the type checks; a
   non-numeric operand throws `db.error.type_mismatch` — the tier
   discipline); the numbers compare **IEEE-equal after int→f64 promotion**:
   - `1 == 1.0` succeeds (promotion; the `<=` precedent).
   - `-0.0 == 0.0` succeeds (IEEE value equality — zeros collapse).
   - `nan == nan` **fails** (IEEE: NaN is unequal to everything, itself
     included — the same partiality the ordered comparisons already have).
   - `2^53 + 1 == 2^53` succeeds (mixed comparisons promote to f64 — the
     precision-loss caveat `<` already carries, pinned by the same
     precedent).
   The tier now speaks IEEE uniformly — ordered comparisons fail on NaN and
   so does equality; the "same point in the ordering" reading of equality
   lives entirely in `=` (decision 6). Ordered-vs-equal remains the tier's
   internal split (ADR-0024(5)); `=`-vs-`==` is exact-vs-numeric. Spelling
   note, documented not fixed: `!=` pairs with `=` (not unifiable —
   ADR-0022(d) pin), `==` pairs with the numeric tier; a negated
   numeric-equality predicate is deliberately absent (expressible as
   the try/then/else soft cut; revisit on need).
8. **The equality landscape is stated, not an accident** — three relations,
   each with one rule and no exceptions:
   | | `1` vs `1.0` | `-0.0` vs `0.0` | `nan` vs `nan` |
   |---|---|---|---|
   | `=` (exact unification) | ✗ | ✗ | ✓ |
   | `==` (numeric equality) | ✓ | ✓ | ✗ |
   | ordering / `ValueData::Eq` (keys, indexes, sort) | ✗ (distinct keys) | ✗ (distinct keys) | ✓ (placed) |
   For floats, `=` and the ordering coincide — the language-level exact
   equality *is* the key equality, which is why the lookup and pattern
   vocabularies need no NaN story of their own: a NaN key is findable by
   value (`list.member(nan, [nan])` succeeds, `map.get` finds it), and a
   stored NaN is matchable by value pattern (`db.datom(e, a, nan)` matches).
   The remaining distinctions are the pinned ones: ints and floats are
   distinct values under `=` and as keys, numerically equal under `==` and
   `<=`; zeros are distinct values and keys, numerically equal.
9. **`-/1` numeric negation** — precisely: negation is the output-first
   predicate `-(out, x)` (`-/2` in dispatch terms; one `-` entity overloaded by
   arity, the `ok`/`fail` precedent). Prefix `-x` over a non-literal
   splat-hoists it in expression position (the ADR-0013 discipline extended
   to prefix — `foo(-y)` and `z = -y` compute, they do not hold box data;
   the ADR-0024(4) inert-box stance is retired by amendment). Int stays
   int (checked — `-i64.MIN` throws the overflow string); float negation
   is exact (a canonical NaN negates to itself; `-0.0` from `0.0`). The
   bare one-argument call `-(x)` has no arm — negation needs an output
   slot — and dispatch-misses; `apply([out], -(x))` is the explicit call
   form. Amends ADR-0024 decision 4 and retires the ADR-0022 deferral.
10. **Printing**: floats render with a forced decimal point (`1.0`, `-0.0` —
    Rust `Display` never uses exponent notation, so the decimal string
    round-trips exactly); `nan`, `inf`, `-inf` render as their literals. The
    `<nan>`-placeholder fallback is dead: the round-trip guarantee is now
    satisfiable by construction for every float value.
11. **Ordered comparisons unchanged** — ADR-0024(5) stands, now exercisable:
    numeric comparison, mixed int/float, NaN operand fails the predicate,
    `db.error.type_mismatch` on non-numerics.

## Consequences

- **Landing list** (the engine pass this ADR gates): lower `Ast::Float`
  (flip the `NotYetImplemented` rejection); generalize the arithmetic boxes
  (`int_op` → numeric op with the promotion rule); the `div` builtin
  (`("/", 3)` dispatch arm); `float/1`; `-/1`; NaN canonicalization in
  `Value::float` (decision 5 — the unifier's float arm then needs *no*
  change, only exercisable tests); the printer's forced-decimal renderer;
  the front end's two literal reservations (`inf`/`nan`) **plus** the `==`
  token (lexer two-char-match arm beside `<=`/`>=`/`!=`, parser comparison
  tier) and the `("==", 2)` dispatch arm; `HEAD_NAMES` additions (`/`,
  `==`, `float`) with the doc drift test driving glossary sync. The
  `value.rs` ordering tests change shape: with canonicalization,
  `-f64::NAN` no longer constructs a distinct value — the raw-`total_cmp`
  placement claims move to primitive-level tests.
- **Round-trip suite strengthens**: `nan`, `inf`, `-inf`, `-0.0`, `1.0`,
  and magnitude-extreme values all gain parse↔print round-trip tests — the
  throw-based alternative would have had to exempt them instead.
- **Every equality consumer needs its zero/int-float story stated** — the
  relations are decided here and to be pinned in the glossary's `=`, `==`,
  `<`, `!=`, `list.member`, `map.get`, `db.datom`, and `value` entries. The
  `=` entry's "numeric comparison sees them equal — see `<=`" pointer gains
  its precise target (`==`). Glossary NaN tests: `test.ok(nan = nan)`,
  `test.fail(nan == nan)`, `test.fail(nan != nan)`, `test.fail(nan < nan)`;
  detection: bind-then-test, `test.ok(x = nan)` over a resolved `x`.
- **NaN is user-observable in the ordering**: the `value` entry's "NaN given
  a fixed placement" claim becomes exercisable (`list.sort`, map key order,
  index order — all NaNs one point, canonical), giving question 56's future
  `ord.*` family its natural test oracle — with `==` as the family's
  already-shipped equality member.
- **Database**: float datoms (color alpha, geometry) are storable from
  source at last; NaN datoms are matchable by value pattern (decision 8) —
  no exceptions for the query layer.
- **Superseded pins**: ADR-0022(c)'s phase-① float deferral (the numeric
  pins themselves stand, now implemented); ADR-0024(4)'s unary
  dispatch-miss; ADR-0024(6)'s `/` seeding (the entry gains `predicate.builtin()`
  and executable tests); ADR-0012's fixed set gains one member via this
  ADR's amendment path. Integer overflow remains a throw (integers have no
  inf literal) — ADR-0024's "intentionally unpinned" note stays until an
  ADR-0016 case exists.
- **Not touched**: bytes and `bytes/1` (#29); `random(float())` (ADR-0018,
  waits on `provide`/`use`); float ranges (`range` stays integer — a float
  range is continuous and would be a different mechanism, decided when
  needed); exponent literal syntax (`1e5`) — the `Display` round-trip does
  not need it; revisit on demand; a negated numeric-equality predicate
  (`=\=`-analog) — absent by decision 7, revisit on need; bit-level NaN
  payload exposure — excluded by decision 5, revisit only if a bit-cast
  vocabulary ever lands.
