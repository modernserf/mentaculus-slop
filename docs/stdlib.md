# Mentaculus Standard Library Types

## Purpose

Define the standard value types every Mentaculus program can rely on: time,
structured text, errors, parsing, and the smaller types everything else leans
on (spans, geometry, optionality) — plus the operation vocabulary over the
language's primitive values (int, float, string, bytes, ids). This doc
enumerates the families and tracks their design; authoritative definitions
land in the glossary ([glossary.mnt](glossary.mnt)) as each type is decided.

## Core Concepts

Skeleton — one subsection per family, each to be filled in with its types,
schemas, and operations.

### Time
- `instant` — a point on the timeline; must interoperate with UUIDv7
  transaction ids (ADR-0007), which already give log-order ≈ time-order.
- `duration` — exists the moment timeouts do (ADR-0011).
- Civil/calendar date-time for human-facing display; likely a single
  environment clock and zone (open question #40).

### Structured text
- Rich-text block/value type for `db.doc` (currently a plain string — open
  question #16). Stores as boxes, renders via views; usable outside `db.doc`.
- `string.concat(out, a, b)` — string-concatenation predicate: succeeds with
  `out` bound to the concatenation of `a` and `b` (output first, ADR-0006).
  The language has no string operator: `+` is int/float only (ADR-0012), so
  concatenation is a stdlib predicate, not operator sugar.

### Errors
- ADR-0011 deferred error classes and standard error-value schemas to the
  prototype. Plan: a small set of standard error-box schemas
  (`db.error.not_found`, `db.error.type_mismatch`, …), a cause-chaining
  convention, and a diagnostic type. No class hierarchy — throw carries an
  arbitrary value.

### Parsing
- First-class parser values (combinator style, not DCG style).
- Parse result: success (value + remainder) / failure (position + expected).
- `span` — offset/line/column; shared with errors and structured text.

### Primitives (language values, stdlib operations)

The scalar primitives — **int**, **float**, **string**, **bytes** — are
language values (language.md "Values"), not stdlib types: they arrive with
the language core, like the total value ordering. The stdlib's role for
primitives is the predicate/operation vocabulary over them:

- `bytes` — operations and a canonical bytes↔text encoding; needed by
  `pattern` (ADR-0002) and images (#26). Literal syntax is a concrete-syntax
  concern (#29).
- `uuid` / `db.id` — ids are UUIDv7 everywhere (ADR-0007) but no value type
  exists in the glossary yet; whether `uuid` joins the primitive list (and
  where its operations live) is open (#44).
- Text API — string length semantics (codepoints vs. graphemes) feed the
  metrics rule (ADR-0010) and the text format (#49).

### Foundational types (shared dependencies)
- `option` / `result` values — fail-vs-throw is decided (ADR-0011), but
  explicit maybe/either values are needed for combinators and map lookups.
- Geometry values — plain `point`, `size`, `rect` (+ maybe transform) with
  arithmetic; distinct from the `ui.position`/`ui.size`/`ui.rect` UI
  entities, converted at the browser edge.
- Random source — a seeded, splittable, immutable generator value (randomness
  is an effect per ADR-0011; the value side is undesigned).
- Lazy streams/producers — is `collect_while` (ADR-0011) just a goal
  convention or is there a first-class `stream` value?

### Explicitly out of scope
JSON/interchange formats (values are already data), regex (combinators cover
it), units/quantities, filesystem paths (the database is the world).

## Invariants

- All stdlib values are immutable and admit the total value ordering
  (type-tag-first, fixed NaN placement) — see glossary `value`.
- Stdlib types are ordinary schemas/entities: no special engine privileges
  beyond what other schemas get, except where an ADR says otherwise.
- Spans are defined once here and reused, never redefined per subsystem;
  primitives live in the language core, and their operation vocabulary is
  defined once here for the same reason.

## Open Questions

| # | Question | Owning doc | Suggested decision path |
|---|---|---|---|
| 40 | What does the time model expose — instant/duration/civil? One clock, one zone? How do instants interoperate with UUIDv7 tx ids? | stdlib.md | discuss |
| 41 | Structured text shape: block tree schema, inline markup, relation to views; resolves #16 | stdlib.md | discuss, then ADR |
| 42 | Which built-in error schemas exist, and what is the cause-chaining convention? Resolves the ADR-0011 deferral | stdlib.md | discuss, then ADR |
| 43 | Parser value representation; does `span` live here or in the language core? | stdlib.md | discuss |
| 44 | `bytes` is a language primitive (language.md "Values") — does `uuid` join the primitive list, where does each primitive's operation vocabulary live, and what is the `bytes` literal syntax (subsumes #29)? | stdlib.md | discuss |
| 45 | Do `option`/`result` values exist, or is "just fail" sufficient everywhere? | stdlib.md | discuss |
| 46 | Geometry values: minimal set and arithmetic; conversion rule to `ui.*` entities | stdlib.md | discuss |
| 47 | Random source: representation, seeding, splitting under immutability | stdlib.md | discuss |
| 48 | First-class stream value vs. goal convention for producers | stdlib.md | discuss |
| 49 | Text API basics: string length semantics (codepoints vs. graphemes), needed for metrics rule (ADR-0010) and the text format | stdlib.md | discuss |
