# Mentaculus Standard Library Types

## Purpose
Define the standard value types every Mentaculus program can rely on: time, structured text, errors, parsing, and the smaller types everything else leans on (spans, geometry, optionality) — plus the operation vocabulary over the language's primitive values (int, float, string, bytes, ids). This doc enumerates the families and tracks their design; authoritative definitions land in the glossary ([glossary.mnt](glossary.mnt)) as each type is decided.

## Core Concepts
Skeleton — one subsection per family, each to be filled in with its types, schemas, and operations.

### Time
- `instant` — a point on the timeline; must interoperate with UUIDv7   transaction ids (ADR-0007), which already give log-order ≈ time-order.
- `duration` — exists the moment timeouts do (ADR-0011).
- Civil/calendar date-time for human-facing display; likely a single   environment clock and zone (open question #40).

### Structured text
- Rich-text block/value type for `db.doc` (currently a plain string — open   question #16). Stores as boxes, renders via views; usable outside `db.doc`.
- `string.concat(out, a, b)` — string-concatenation predicate: succeeds with   `out` bound to the concatenation of `a` and `b` (output first, ADR-0006).   The language has no string operator: `+` is int/float only (ADR-0012), so   concatenation is a stdlib predicate, not operator sugar.

### Errors
- ADR-0011 deferred error classes and standard error-value schemas to the   prototype. Plan: a small set of standard error-box schemas   (`db.error.not_found`, `db.error.type_mismatch`, …), a cause-chaining   convention, and a diagnostic type. No class hierarchy — throw carries an   arbitrary value.

### Parsing
- First-class parser values (combinator style, not DCG style).
- Parse result: success (value + remainder) / failure (position + expected).
- `span` — offset/line/column; shared with errors and structured text.

### Primitives (language values, stdlib operations)
The scalar primitives — **int**, **float**, **string**, **bytes** — are language values (language.md "Values"), not stdlib types: they arrive with the language core, like the total value ordering. The stdlib's role for primitives is the predicate/operation vocabulary over them:

- `bytes` — operations and a canonical bytes↔text encoding; needed by   `pattern` (ADR-0002) and images (#26). Literal syntax is a concrete-syntax   concern (#29).
- `uuid` / `db.id` — ids are UUIDv7 everywhere (ADR-0007) but no value type   exists in the glossary yet; whether `uuid` joins the primitive list (and   where its operations live) is open (#44).
- Text API — string length semantics (codepoints vs. graphemes) feed the   metrics rule (ADR-0010) and the text format (#49).

### Foundational types (shared dependencies)
- `option` / `result` values — **decided**: they exist as the `ok`/`fail`   value triple (see [Booleans, options, and results](#booleans-options-and-results)   below); the multi-solution question is resolved in place there too.
- Geometry values — plain `point`, `size`, `rect` with arithmetic; distinct   from the `ui.position`/`ui.size`/`ui.rect` UI entities. **Decided** — see   [Geometry](#geometry) below (transforms deferred; `point`/`size` convert   via pure value copies, `rect`→`ui.rect` is browser-side).
- Random source — a seeded, splittable, immutable generator value (randomness   is an effect per ADR-0011; the value side is undesigned).
- Lazy streams/producers — is `collect_while` (ADR-0011) just a goal   convention or is there a first-class `stream` value?

### Booleans, options, and results

`ok` and `fail` are the standard library's value-and-control pair. They follow the fail/throw taxonomy of [ADR-0011](adr/0011-effects-and-cancellation.md): `fail`/`throw` are the two control signals, and `ok`/`fail` reify them as ordinary values so combinators and data structures can carry them.

**The `ok`/`fail` value triple.** `ok`/`fail` are overloaded by arity into three readings:

| Reading | Success | Failure | Analogue |
|---|---|---|---|
| boolean | `ok()` | `fail()` | `true` / `false` |
| option | `ok(value)` | `fail()` | `Some(value)` / `None` |
| result | `ok(value)` | `fail(error)` | `Ok(value)` / `Err(error)` |

The same names also exist as **goals**: `ok()` is a goal that always succeeds with exactly one solution, `fail()` a goal that always fails (language.md "Success and failure"); the goal reading shares the arity-zero spelling `ok()`/`fail()` with the boolean value reading.

**Value → control.** A value becomes control by unification: unifying `fail()` against a computed value fails the enclosing goal — this is the ordinary failure signal, consumed by control flow. Thrown errors are reified through `expect.eq(expected, received, thrown)`: it checks `expected` against `received` by unification and throws `thrown` on mismatch. Directionality follows the `catch`-matching rule of ADR-0011 decision 5 ("matches by unification"): `expected` may contain variables unifying with ground terms in `received`, but not vice versa.

**Runtime vs. test assertions.** `expect.eq` is the runtime assertion. Its test-predicate analogues — `test.ok`, `test.fail`, `test.eq` — wrap the same checks but produce unit-test-suitable errors (see the `test()` attr examples in language.md's glossary-entry format section).

**Control → value (lifting).** Three higher-order predicates lift the control outcome of a goal into a value (constructed result first, clause-valued goal in tail position, per ADR-0006):

- `boolean(out, goal)` — `out` is `ok()` if `goal` succeeds, `fail()` otherwise.
- `option(out, goal)` — `out` is `ok(value)` if `goal` succeeds binding `value`, `fail()` if it has zero solutions.
- `result(out, goal)` — `out` is `ok(value)` if `goal` succeeds, `fail(error)` if `goal` throws `error`.

Sketches, built on the control-flow primitives:

```
// boolean:
[out]::
    try_then_else([goal], [out = ok()], [out = fail()])
end

// result:
[out]::
    catch(error(err):: out = fail(err) end, [try_then_else([goal], [out = ok()], [out = fail()])])
end
```

(`option(out, goal)` is `boolean` with the success branch `out = ok(value)`; `result` differs from it only in intercepting throws via `catch`.)

**Exactly-one-solution semantics.** The converters produce exactly one solution. If the wrapped goal yields **multiple** solutions, that is an **error** — not silently ignored: lifting asserts the goal is deterministic. A goal with **zero** solutions succeeds via the else/fail branch. This resolves the previously-open multi-solution question in place.

**Terminology.** Converting control outcomes into values is called **lift/lifting** (functional-programming provenance); the converter predicates are the lift predicates.

### Geometry

The geometry family is three plain box values — `point`, `size`, `rect` — with component-wise arithmetic. They are ordinary stdlib values, distinct from the `ui.position`/`ui.size`/`ui.rect` display-protocol entities; conversion to the UI side happens at the browser edge. Transforms (matrices, rotation) are explicitly out of scope (open question #46 resolved in place; see below).

**Value types.** All three are box values, mirroring the `ui.*` component layout so conversion is structural:

- `point` — `db.shape([float(), float()])`: (x, y) in the abstract coordinate system. The orientation is top-left origin, y-down — the same as `ui.position` — so no conversion ever flips axes.
- `size` — `db.shape([float(), float()])`: (width, height). Width/height may be any floats at the value level; non-negative is a convention of use, not an invariant. `size` is distinct from the `ui.size` display-protocol value by name and role only.
- `rect` — `db.shape([point(), size()])`: a rectangle stored as **origin + size** (corner + corner was rejected: origin+size composes with translate/scale and matches the `ui.*` layout). No empty/normalized-rect convention is introduced: operations do not normalize.

**Structural typing, stated plainly.** `point` and `size` share the same `[float(), float()]` shape, so the engine cannot distinguish them — the point/size separation is **by convention**, not engine-checked. The operation set is designed around that fact rather than pretending otherwise.

**Arithmetic.** Component-wise, output-first argument order per ADR-0006 / language.md "Argument order":

- `point.add(out, a, b)` — point + point → point (translation composition).
- `point.sub(out, a, b)` — point − point → point (displacement).
- `point.translate(out, p, s)` — move a point by a size. This is the dedicated point+size operation: `point.add` stays point+point, so intent is legible at call sites even though the engine cannot enforce it.
- `size.add(out, a, b)`, `size.sub(out, a, b)` — component-wise.
- `size.scale(out, s, size)` — component-wise scalar multiply.

**Rect operations** (minimal set for this pass):

- `rect.contains.point(r, p)` — boolean goal, **no** `out` parameter; succeeds iff `p` is within `r`.
- `rect.contains.rect(r, other)` — boolean goal, same convention; succeeds iff `r` fully contains `other`.
- `rect.intersect(out, a, b)` — `out` is `ok(rect)` for the intersection, `fail()` for disjoint rects (the ok/fail value triple, above).
- `rect.union(out, a, b)` — the bounding box; always succeeds.

Deferred (not decided against, just not this pass): inset/outset, center, normalization. **Transforms are out of scope** per the #46 decision.

**Conversion to UI entities.** `point`→`ui.position` and `size`→`ui.size` are **structural value copies** — identical `[float(), float()]` shapes, same orientation — so `ui.position.of(out, p)` and `ui.size.of(out, s)` are pure value conversions. **`rect`→`ui.rect` is deferred.** `ui.rect` is a display-protocol primitive **entity** (`db.schema(ui.primitive())`, no `db.shape`; it carries a style reference and participates in the ADR-0010 scene protocol), so converting to it means creating a new protocol entity, not copying a value — that is a rendering-side operation, not a stdlib value conversion. The rule for rect→scene-node placement belongs to the browser side (ADR-0010). Geometry values are ordinary values usable anywhere; `ui.*` entities belong to the display protocol.

### Explicitly out of scope 
JSON/interchange formats (values are already data), regex (combinators cover it), units/quantities, filesystem paths (the database is the world).

## Invariants

- All stdlib values are immutable and admit the total value ordering   (type-tag-first, fixed NaN placement) — see glossary `value`.
- Stdlib types are ordinary schemas/entities: no special engine privileges   beyond what other schemas get, except where an ADR says otherwise.
- Spans are defined once here and reused, never redefined per subsystem;   primitives live in the language core, and their operation vocabulary is   defined once here for the same reason.
- Geometry values (`point`, `size`, `rect`) are immutable, admit the total   value ordering (as boxes), and share the coordinate orientation with   `ui.position` (top-left origin, y-down) — no conversion flips axes.

## Open Questions

| # | Question | Owning doc | Suggested decision path |
|---|---|---|---|
| 40 | What does the time model expose — instant/duration/civil? One clock, one zone? How do instants interoperate with UUIDv7 tx ids? | stdlib.md | discuss |
| 41 | Structured text shape: block tree schema, inline markup, relation to views; resolves #16 | stdlib.md | discuss, then ADR |
| 42 | Which built-in error schemas exist, and what is the cause-chaining convention? Resolves the ADR-0011 deferral | stdlib.md | discuss, then ADR |
| 43 | Parser value representation; does `span` live here or in the language core? | stdlib.md | discuss |
| 44 | `bytes` is a language primitive (language.md "Values") — does `uuid` join the primitive list, where does each primitive's operation vocabulary live, and what is the `bytes` literal syntax (subsumes #29)? | stdlib.md | discuss |
| 45 | **Resolved** (in place, stdlib.md "Booleans, options, and results"): yes — `option`/`result` values exist as the `ok`/`fail` value triple, overloaded by arity (boolean / option / result readings), with lift converters `boolean`/`option`/`result` and exactly-one-solution semantics (multiple solutions of a lifted goal are an error). Current working names | stdlib.md | resolved |
| 46 | **Resolved** (in place, stdlib.md "Geometry"): `point`/`size`/`rect` as plain box values, `rect` stored origin + size; component-wise arithmetic (`point.add`/`sub`/`translate`, `size.add`/`sub`/`scale`), boolean `rect.contains.*`, `rect.intersect` (ok/fail) and `rect.union` (bounding box); `point`→`ui.position` and `size`→`ui.size` are structural value copies (`ui.position.of`, `ui.size.of`); `rect`→`ui.rect` deferred (ui.rect is a protocol entity, not a value); transforms out of scope | stdlib.md | resolved |
| 47 | Random source: representation, seeding, splitting under immutability | stdlib.md | discuss |
| 48 | First-class stream value vs. goal convention for producers | stdlib.md | discuss |
| 49 | Text API basics: string length semantics (codepoints vs. graphemes), needed for metrics rule (ADR-0010) and the text format | stdlib.md | discuss |
