# ADR-0165: The shared specimen text — `ui.font.sample`

- **Status**: Accepted
- **Date**: 2026-12-12

## Context

The specimen pangram lived as a string literal in two places that had to agree: `ui.font.place`'s clause, and the `ui.font` entry's own `test()` clause (which re-derives the expected label). The style gallery's text specimen (ADR-0164) makes it three. A specimen string that drifts is not a correctness bug — the tests would fail loudly — but it is exactly the kind of duplication that makes a small edit touch three files and one test.

The string itself is **content, not vocabulary**: it is not a style, an attr, or a schema. Nothing else in the system wants to name it. What the two (now three) views want is one thing: _the text a specimen sets_.

## Decision

`ui.font.sample(s)` — a DB-resident predicate in the font namespace, beside `ui.font.spec`/`ui.font.specs` (`db.schema(predicate())`), with the family's declaring id.

- **Shape**: one slot, output-first, one ground string. A free slot binds the pangram; a ground slot **tests** it (unification), so `ui.font.sample("not the pangram")` fails rather than rebinding. Exactly one solution.
- **Name and namespace**: `ui.font.sample` — `ui.font.*` already holds the specimen helpers, and the name says what it is rather than which view consumes it. Not `ui.specimen.text`: the sample belongs to the specimen family it serves, and a second consumer is a second consumer of the same string, not a promotion to general vocabulary.
- **Consumers**: `ui.font.place` (the family specimen's rows) and the `ui.text.style` specimen's render clause both read it, and both entries' `test()` clauses assert against it instead of restating it. The demo's font-gallery caption quotes the pangram in prose — a quotation, not a second definition.
- **Not an attr, and not a constant in the view**: an attr would need an entity to hang on, and the two consumers share no entity. A Rust constant would put content in the engine and out of the drift-tested data file.

## Consequences

- One place to change the specimen text; three consumers follow.
- The predicate is a call in a hot-ish render path (once per specimen row and once per text specimen). It is a one-clause DB-resident lookup — the same cost class as the surrounding `db.datom` reads, and the entries' tests keep it honest.
- A future specimen with a different need (a second script, a longer wrap probe) gets its own predicate rather than a parameter on this one: the argument for arity one is that there is exactly one sample.
