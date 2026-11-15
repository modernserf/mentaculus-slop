# ADR-0017: Range values and predicates — one entity, two readings

- **Status**: Accepted
- **Date**: 2026-09-29

## Context

The arithmetic clause `int.in_range(val, min, max)` tests membership but cannot enumerate an unbound first argument: as an ordinary predicate it is not the enumeration primitive the language needs for generation (`list = [x for ...]` over a bounded integer domain), for infinite ranges cut short by `collect_while` (ADR-0011), or for ranges carried around as first-class values (passed to predicates, stored, compared under the total ordering).

Separately, the comprehension examples documented `int.between(min, max, out)` as the generation primitive (ADR-0015 prose, historical). Keeping `int.in_range` (test) and `int.between` (generate) as two spellings of one relation invites the exact argument-order confusion ADR-0006 was written to end.

The conformance question — what makes `range.to(1, 10)` a well-formed range value, while `[1, 2]` is not one and `range.to(1, 2, 3)` is ill-formed — turns out to need no new rules: it is exactly the two-rule composition database.md already defines (schema membership + the declared `db.shape` of the head ident). A list does not conform because its head is `list`, not `range`; the three-argument call fails the declared two-item shape.

## Decision

**1. `range` replaces `int.in_range` (and retires `int.between`).** Ranges are standard-library definitions following the existing schema+shape pattern:

```
range(
    db.doc("The range type. A range value is a two-item box [min, max].")
    db.schema(db.schema())
)

range.to(
    db.doc("Half-open range member. Value form: range.to(min, max) is the range [min, max). Predicate form: range.to(out, min, max) — out ∈ [min, max).")
    db.schema(range())
    db.shape([int(), int()])
)

range.through(
    db.doc("Inclusive range member. Predicate form: range.through(out, min, max) — out ∈ [min, max], predicate-level convenience (≈ range.to(out, min, max+1)). The value form does not remember which spelling created it and is avoided.")
    db.schema(range())
    db.shape([int(), int()])
)
```

**2. Conformance needs no new rules.** `range.to(1, 10)` conforms because `range.to` is a member of `range` and the box carries exactly the two items its `db.shape` declares. `[1, 2]` is rejected (a list, no membership evidence for `range`); `range.to(1, 2, 3)` is rejected (arity fails the declared shape). This is database.md's existing two-rule composition, cited here rather than changed.

**3. One entity, two readings.** A range entity is read as a **predicate** in call position (`range.to(n, 0, 10)` — three arguments) and as a **value** in box position (`range.to(0, 10)` — a two-item box). Disambiguation is by arity of items/arguments. This mirrors the documented arity-overloading of `ok`/`fail` and the `apply` prepend rule (language.md "Application"):

```
apply([n], range.to(0, 10))  ≡  range.to(n, 0, 10)
```

Explicit spelling `range(n, my_range)` is the readable membership/iteration form; `apply` keeps working by construction.

**4. `through` is predicate-level convenience only.** The value form does not remember which spelling created it; `range.through(min, max)` as a _value_ is avoided. (`through` reads as predicate-level sugar for `to(min, max+1)`.)

**5. Infinite ranges.** `range.to(n, 0, _)` is valid in predicate position. In value position, `_` bounds are permitted as a partially-ground value, but iteration over such a value must be bounded by `collect_while` or cancellation (ADR-0011); interpreter-phase confirmation is flagged below. Termination of the ground case (`range.to(5, 0, _)`) is by construction of the enumeration primitive, not an optimization — no steadfastness violation.

**6. Generation semantics.** `range.to`/`range.through` subsume and replace `int.between(min, max, out)`: the range forms _are_ the enumeration primitive, defined output-first per ADR-0006, so the old argument-order mismatch dissolves rather than needing reconciliation. Enumeration with an unbound `out` enumerates; with a ground `out` it tests — both by construction of the primitive's definition, no steadfastness issue. ADR-0015's prose references to `int.between` remain as historical record; this ADR notes the supersession.

**7. No notation change.** The idea of a nominal shape form (`db.shape(range.to(int(), int()))`) is dropped: the discrimination it sought already falls out of membership + shape composition. `db.shape` keeps holding "a list of type expressions, positionally"; the subject (slot types vs. list value type) is fixed by which attr the expression appears under.

### Usage sketch

```
// generation (enumeration; unbound out):
list = [n * n for range.to(n, 1, 3)]

// membership (ground out):
range.to(5, 0, 10)
range(n, my_range)

// inclusive predicate form:
range.through(10, 1, 10)

// value form + apply prepend:
apply([n], range.to(0, 10))  ≡  range.to(n, 0, 10)

// infinite range, bounded collection (ADR-0044's refined signature and
// pinned producer shape — the state slots are wildcards here):
collect_while(result, final, 0, [_, n, _]:: range.to(n, 0, _) end)  // caller stops it
```

> **Since amended (T1.3):** the example above carries ADR-0044's four-argument
> signature; the original three-argument spelling
> (`collect_while(result, 0, range.to(n, 0, _))`) predates the signature
> refinement and never shipped.

## Consequences

- `int.in_range` is retired; `int.between` is retired. ADR-0006's argument-order prose now cites the range forms; ADR-0015's `int.between` references stand as historical record, superseded here.
- No change to ADR-0003's conformance rules or the type grammar: ranges conform by the existing schema-membership + shape composition.
- Range values inherit box ordering for database storage (total value ordering, type-tag-first) — no new ordering case.
- `through`-as-value being avoided means a stored range value is always half-open; inclusive semantics live at the predicate level only.
- `_` bounds in value position are permitted as partially-ground values, pending interpreter-phase confirmation of the bounded-iteration contract (low risk; revisit when the interpreter lands).
- Rejected alternatives:
- `db.shape(range.to(int(), int()))` nominal sugar — unnecessary; semantics are already discriminating (decision 7).
- A separate first-class interval value type distinct from the box form — a new database-ordering case for no gain; ranges-as-values _are_ the box form.
- Keeping `int.in_range` alongside `range` — two spellings of one relation, with the argument-order confusion ADR-0006 exists to prevent.
