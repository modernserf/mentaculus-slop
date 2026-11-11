# ADR-0018: Random source — randomness as a `use` effect, no generator value

- **Status**: Accepted
- **Date**: 2026-09-30

## Context

The standard library sketch (stdlib.md "Foundational types") once proposed "a seeded, splittable, immutable generator value (randomness is an effect per ADR-0011; the value side is undesigned)" — recorded as open question #47: representation, seeding, splitting under immutability.

A generator value would force the language to answer three questions before any program could draw a random number: how a generator is seeded (a seed parameter on every signature that touches randomness), how it splits for independent consumers (a splittable-handle protocol), and how sharing a generator across concurrent tasks behaves under immutability. Each is a real question — but it is a question about *implementing* a random source, not about *using* one.

ADR-0011 already classifies randomness as an effect: it belongs to the `provide`/`use` boundary, like the current time. The environment supplies an entropy-backed base handler; a program reaches it with `use` and never sees a value representing the source itself. Under that reading, the three questions above dissolve rather than need answers — seeding and splitting are decisions made inside the handler implementation, invisible to programs.

## Decision

**1. Randomness is a `use` effect, like current time (ADR-0011 decision 1).** There is no generator value, no in-language seed, and no splittable handle. The base handler is provided by the program's top level; tests provide deterministic handlers via `provide`. This explicitly supersedes the stdlib.md generator-value sketch.

**2. Interface (output-first per ADR-0006).** Two predicates:

- `random(out)` — binds `out` to a uniform float in [0, 1). Spelled with one argument in the head: `random(float())`.
- `random.in_range(out, r)` — binds `out` to a uniform int drawn over range value `r`'s members. `r` is an ordinary range value per ADR-0017 (`range.to`/`range.through`).

**3. Uniformity is over the range's members; boundaries belong to the range value.** `random.in_range` carries no boundary rule of its own. Since stored range values are half-open (ADR-0017 decision 4 — `through` is predicate-level sugar), `random.in_range(d, range.to(0, 6))` is a die roll 0–5; an inclusive 0–6 draw is the same predicate handed the half-open value `range.to(0, 7)`.

**4. Reproducibility is a property of which handler is provided, not an in-language knob.** A deterministic handler (fixed seed or scripted sequence) supplied via `provide` makes tests reproducible; production provides the entropy-backed base handler. Under concurrency, the sequence of handler calls is scheduling-dependent and accepted: per-task reproducible streams are declined for now. A seeded handler covers reproducible randomness for single-threaded uses; per-task deterministic streams remain a possible future runtime feature, which would be invisible to this interface.

**5. Deferred.** Seeded-RNG value variants (a first-class handle for programs that need to thread a source explicitly) and further distributions (float-in-range, weighted picks, etc.) — add when concrete need appears, not now.

### Usage sketch

```
use(random(x))                            // x ∈ [0, 1)
use(random.in_range(d, range.to(0, 6)))   // die roll: d ∈ 0..5 (half-open)
use(random.in_range(d, range.to(0, 7)))   // inclusive 0..6: hand the predicate the widened half-open value
```

## Consequences

- No new value type, and no new case in the total value ordering. Randomness costs nothing in the value model.
- Mockability comes free with ADR-0011's `provide`/`use`: a test scopes a deterministic handler over its body, exactly as it would scope a fake clock.
- Seeding and splitting become handler-implementation concerns. The base handler may seed from the entropy pool and split per task internally; programs cannot observe or depend on this.
- The concurrency consequence stands: random sequences under concurrent tasks are not reproducible even under a seeded handler. Accepted per decision 4.
- Supersedes the stdlib.md "Foundational types" generator-value sketch; open question #47 is resolved by this ADR and stdlib.md "Random".
- Rejected alternatives:
  - A seeded, splittable, immutable generator value — forces seeding, splitting, and sharing-under-concurrency into every signature that touches randomness; the effect reading dissolves all three (decision 1).
  - A global mutable RNG with an in-language seed-setting predicate — mutable global state contradicts the effects model and makes reproducibility a program-order hazard instead of a handler choice.
