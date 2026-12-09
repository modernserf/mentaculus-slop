# ADR-0117: Splat and pattern-matching-output adoption — the idiom classes and the bar

- **Status**: Accepted
- **Date**: 2026-12-09

## Context

The splat `@` ([ADR-0013](0013-splat-desugaring.md)) and the pattern-in-output-slot form ([ADR-0031](0031-pattern-matching-grammar.md): patterns are ordinary expressions in unification positions) were both landed language with near-zero adoption in the corpus. A mechanical census — output variables bound in one call and read exactly once more — found roughly 72 candidates in `docs/demo.mnt` and 170 in `docs/glossary.mnt`; the pass this ADR records converted about 230 sites across both files.

```
float.floor(snap, px / s + 0.5)
apply([batch, ch, snap], wclause)
// → apply([batch, ch, @float.floor(px / s + 0.5)], wclause)
```

The pattern-matching output form clusters in the `ui.view` render family; elsewhere assertions bind then compare in two steps — `bitmap.get(a, bmp, 1, 0)` then `test.eq(a, 1)` — where `test.ok(bitmap.get(1, bmp, 1, 0))` reads tighter. The census is a shortlist, not a mandate: some single-use variables are deliberately named for the doc's readability, and a splat over a multi-solution predicate, while semantics-identical (the rewrite is freely backtracking, hoist before the innermost enclosing call), is not always the clearer spelling.

Two hazards needed settling alongside the adoption bar, because the census cannot see them:

- **The splat hoists output-first.** The desugaring is exactly `head(out, …args)` hoisted before the enclosing call with `out` substituted at the splat site — so the lifted predicate's _binding slot must be its head slot_. `db.datom` is a pattern predicate `(e, a, v)` whose binding slot is the value, _last_: `test.eq(@db.datom(m, a), x)` desugars to `db.datom(out, m, a)` with the fresh variable in the _entity_ slot. The engine's argument validation throws (expected `[entity, attr, value]`), the test silently loses its read, and the text looks plausible. The same holds for every pattern-ordered or multi-mode predicate (`box(v, head, items)` in its reading mode, and the like).
- **The assertion wrappers take predicate values.** `test.ok(pred)`/`test.fail(pred)` receive the wrapped call _form_ (a clause value) and apply it internally. A splat inside the wrapped slot is not a pattern — `test.ok(@foo(x))` desugars to `foo(out, x)` running as a real predicate before `test.ok(out)`, which then receives a non-clause value: the producer's failure becomes a silent clause failure instead of the wrapper's assertion report, and the wrapper misreads its argument.

## Decision

**Adopt both idioms by class, with the census as the shortlist and readability as the bar; the splat lifts output-first predicates only, and never inside the assertion wrappers.**

The converted classes (this commit's pass across `glossary.mnt` and `demo.mnt`):

1. **Single-use intermediates feeding one call** — the census's signature case: `list.length(nv1, n1)` / `list.length(nv2, n2)` / `n = nv1 + nv2` becomes `n = @list.length(n1) + @list.length(n2)`; string-display/render chains collapse into their consumer's arguments (`string.concat(msg, "not found: ", @string.display(v))`); the `drag.move` snap rides its apply (`apply([batch, ch, @float.floor(px / s + 0.5)], wclause)`). The test is the name: a name that only renames the value (`snap`, `nv1`, `vstr`, `w_text`) is plumbing; the splat reads as the dataflow it is. Multi-solution producers convert identically — the desugaring is semantics-preserving by construction.
2. **Assertion-adjacent pairs over output-first producers** — `list.length(dn, derived)` + `test.eq(3, dn)` becomes `test.eq(3, @list.length(derived))`. `test.eq`'s slots are value slots, so the hoist is exact: producer failure fails the clause as before, mismatch still throws the report.
3. **Pattern in the output slot over possibly-failing producers** — reads asserted for their answer keep the pattern form inside the wrapper: `test.ok(bitmap.get(1, bmp, 2, 1))`. The pattern unifies the read against the expected value _inside_ the wrapped predicate, so the producer's absence surfaces as the wrapper's assertion report, not a silent clause failure. This is the form for `db.datom`-shaped (value-last) producers too: `test.ok(db.datom(m, attr, lit))` and `test.fail(db.datom(m, attr, _))` stay as written.

The deliberately-kept classes (the census shortlist minus its quota):

- Variables named for the doc's readability even when read once — the caret cases in the hit-test's four-probe story (`c1`…`c4`), the accumulator tiers in the inspector's render (`texts1`, `secs1`), an effect draw naming which id is which (`subject` vs `n`).
- Bind and read at different conditionality (a bind inside a `try` branch read outside it) — the splat would hoist the producer out of the branch that guards it.
- Equality between two counts (`nh = nv`), comparisons of two named measures (`test.eq(w1, w2)`), and append-chains — the named pair or chain is the intent.
- Option-unwrap two-steps (`map.get(ok(size), props, key)` then destructuring) — the splat lifts the whole option value; the unwrap is a second step no syntax removes.
- Clause-head parameter slots and bare box-literal tree items — a splat in a definition head or a render tree anchors worse than the name.

## Consequences

- The corpus now exercises the splat in every documented position — argument, arithmetic operand, list element, comparison side, comprehension range, and nested (split feeding join) — so the desugaring's contracts are load-bearing in real code, not just fixture tests.
- The boundary is the rule for future code and tooling: **a splat's producer must bind through its head slot** (output-first per ADR-0006) and **must not sit inside `test.ok`/`test.fail`**. A lint or a deeper validator can check both syntactically; the census script's guards encode them today.
- The db.error message clauses the pass shortened are mirrored into the boot seed (`MESSAGE_CLAUSES_SOURCE`) per the both-sides drift discipline; `message_clauses_match_the_boot_seeds` stays green and the boundary renderer's parity holds.
- The remaining census hits are recorded, not owed: a future pass re-running the census with these guards finds only the keep-classes, and new corpus code should simply arrive in the converted shapes.
