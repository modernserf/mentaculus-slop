# ADR-0019: Uuid values — a uuid is a 0-item box, no `uuid` primitive type

- **Status**: Accepted; adopted as the prototype's convention (0-item boxes are ref values in `src/db.rs`)
- **Date**: 2026-09-30

## Context

Open question #44 asked whether `uuid` joins the primitive list (`int`, `float`, `string`, `bytes`), and where its operations live. ADR-0007 already made ids UUIDv7 (RFC 9562) everywhere — entity, attribute, and transaction ids — and `db.rs` mints transaction ids with `uuid::Uuid::now_v7()`. But there is no `uuid` value type in the value model.

Adding a seventh primitive variant would grow the value model and its total-ordering code for what is, representationally, already present: a box value is `ValueData::Box { id, items }` (src/value.rs), box ordering compares the id first, and `ground()` already treats boxes as ground. A box with zero items and a uuid tag *is* a uuid value — the representation exists; only the vocabulary and the convention are missing.

Core idents make this especially natural: `crate::idents::id(name)` is a UUIDv5 of the name, so every `db.ident`-named entity's id is already an ordinary uuid value, including every database id.

## Decision

**1. There is no `uuid` primitive value type.** A **uuid value** is a **0-item box whose tag (the box's id) is the uuid itself**. Equality is tag identity — exactly uuid equality; ordering is inherited from the box ordering (id-first); groundness is inherited from boxes. The value kinds are unchanged.

**2. Generation vocabulary (stdlib predicates, output-first per ADR-0006).** The checked conversions use the **ok/fail value reading** — they bind `out` to `fail(...)` rather than yielding zero solutions, so callers branch on the value; lift via `result` when control-flow semantics are wanted (the same ruling as `string.utf8.decode`):

- `uuid.of(out, bytes)` — binds `out` to `ok(uuid)` when `bytes` is exactly 16 bytes, `fail()` otherwise.
- `uuid.parse(out, s)` — binds `out` to `ok(uuid)` when `s` is the canonical 8-4-4-4-12 RFC 9562 string form, `fail()` on malformed input.
- `uuid.format(out, u)` — renders `u` as the canonical string form; always succeeds.
- `uuid.now(out)` — binds `out` to a fresh UUIDv7 (`uuid::Uuid::now_v7()`, the same primitive transaction ids use). Nullary: the `id` in `use uuid.now(id)` is the binding destination, not an argument.

**3. `uuid.now` is a `use` effect** (ADR-0011/0018 taxonomy): wall-clock access is environment-provided nondeterminism, like randomness and the current time. The root handler is clock-backed; tests provide deterministic handlers via `provide`.

**4. Box-literal syntax cannot denote a uuid box.** Box syntax in the language names its head via `db.ident` — an existing database entity — so there is no literal spelling for an arbitrary-id 0-item box. A uuid box is constructed only by the generation predicates above, which is precisely how code builds boxes that do not refer to a preexisting database entity.

### Usage sketch

```
use(uuid.now(id))              // id: fresh UUIDv7
uuid.parse(out, "018f6a2e-...") // out = ok(uuid) or fail()
uuid.of(out, bytes)            // out = ok(uuid) for 16 bytes, fail() otherwise
uuid.format(out, id)           // out: canonical string form
```

## Consequences

- Uuids inherit box ordering, equality, and groundness for free — no new case in the total value ordering, no value-model change.
- **No schema membership.** A uuid value's head is an arbitrary id, so no `uuid()` type expression exists, and no type expression can distinguish a uuid box from any other 0-item box (boxes are typed only by their head entity via `db.shape` membership). Runtime verification is by the checked conversions (`uuid.parse`/`uuid.of`) and by equality. Accepted consequence, stated plainly: **by convention, 0-item boxes are uuid values**; a 0-item box is indistinguishable from any other 0-item box by shape alone.
- Deferred (not rejected): `uuid.time(out, u)` extracting a v7 timestamp (belongs with the `instant` work, #40), `uuid.v5(out, ns, name)` namespaced generation if needed, and a `uuid()` type check if a future engine-level type expression needs one.
- The `bytes` literal syntax sub-question of #44 stays open under #29 — this ADR resolves only the uuid portion.
- Rejected alternatives:
  - A `uuid` primitive value variant — grows the value model and its total-ordering code for a representation boxes already provide; the 0-item-box reading dissolves the question.
  - Type-expression membership for uuid values — requires engine-level discrimination between 0-item boxes, which shape-based typing cannot express; the checked conversions carry verification instead.
