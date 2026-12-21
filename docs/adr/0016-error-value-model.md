# ADR-0016: Error value model

- **Status**: Accepted
- **Date**: 2026-09-27

## Context

ADR-0011 (decision 6) fixed the fail/throw taxonomy — `throw` carries an arbitrary value — and explicitly deferred the enumeration of standard error schemas to the prototype. The first pass over that deferral modeled errors with stored attrs: a `db.error` base schema carrying a string `db.error.message` and an any-value `db.error.cause`, with classes extending it. That is an entity-shaped reading, and it fits what a thrown error is poorly. A thrown error is a transient box value — consumed by `catch`, inspected by unification, never persisted as an entity carrying datoms. Storing a message per value also duplicates data fully determined by the case and its slots.

The existing machinery already provides the right shape:

- `db.schema` membership is the metaclass "instance of" relation — the enum-case / interface-implementation reading.
- `db.shape` gives a case's constructor signature, so a case plus a slot list _is_ a value.
- The glossary already carries predicate-typed attrs (`test()`), so a schema can declare a requirement that its cases implement — a method, computed rather than stored.

## Decision

1. **Standard error values are box values.** `db.error.type_mismatch("int", "string")` is a box whose head entity is the case schema and whose items conform to the case's `db.shape`. No error datoms are stored anywhere.
2. **`db.error` is the enum-type schema** — like an interface: `db.schema(db.schema())`, extending `db.type()` via `db.schema.extends` (so the enum is a type expression: `type.check(db.error(), err)` accepts any standard error), declaring exactly one requirement via `db.schema.attr(db.error.message())`.
3. **The message is computed, not stored.** `db.error.message` is typed `predicate()`. Each case implements it as a predicate `[msg, err]::` — the error box in, the human-facing message out. This is the interface-method pattern: the base schema declares the attr, each case entity implements it. First predicate-typed attr used this way; the pattern is general, and other schema families may adopt it.
4. **Cause chaining is a wrapper case, not an attr.** `db.error.wrapped`, `db.shape([value(), value()])`: slot 0 the context — the error being handled, or any non-error context (the offending value, later a span) — slot 1 the wrapped error. The convention: when an error is raised while handling another error, it is raised as `db.error.wrapped(context, error)`. Chains are inspected by unification on slots; the wrapper's message predicate renders the inner error's message, so display-level chain-walking falls out with no walk-the-chain API.
5. **Initial cases** (the whole initial set; more join when concrete need appears):

- `db.error.not_found` — `[value()]`, slot 0 the sought value: a lookup expected to find something found nothing and the zero-solution result was treated as exceptional (`fail()` covers the normal zero-solutions case).
- `db.error.type_mismatch` — `[string(), string()]`, expected and received type names: a value failed a type expectation (`type.check`, checked conversions, engine-side shape expectations).
- `db.error.unhandled` — `[value()]`, slot 0 the original thrown value: what a top-level error boundary raises when an unhandled throw reaches the root (ADR-0011's error-boundary motivation). _(Since extended by [ADR-0044](0044-effect-handler-machinery.md): an unmatched `use` reaching the root renders the same case, slot 0 carrying the sent predicate.)_
- `db.error.wrapped` — `[value(), value()]`: the cause-chaining case (decision 4).

6. **Cases join the enum twice**: `db.schema(db.error())` (case-of, the metaclass reading) and `db.schema.extends(db.error())` (values of the case are thereby values of the enum). _(Since superseded by [ADR-0294](0294-schema-edge-discipline.md): a case joins its enum once, by `db.schema` — the extends edge duplicated a direct membership edge and added no reachability.)_
7. **Throw carries any value — unchanged** (ADR-0011 decision 6). The enum is convention and convenience, never engine-enforced; an error thrown by user code may be any value at all. Catching a case is plain unification on the box; a bare-variable head (`catch(err:: ...)`) is the catch-all. Catching the enum as a whole (`catch(db.error(err):: ...)`) cannot be plain unification — the thrown box's head entity is the case, not `db.error`. _(Since resolved by [ADR-0034](0034-receiver-heads.md): receiver heads naming a schema match by family membership — the thrown box's head entity must reach the schema through `db.schema`/`db.schema.extends` edges — binding the whole error box through the head's single slot.)_

## Consequences

- Error values carry no per-value datoms; message rendering is dispatch on the case entity. Cheap to throw, free to extend.
- The predicate-typed-attr-as-method pattern is now precedent for other schema families.
- The attr-form `db.error.cause` is retired before it ships; cause-chaining has a single home (`db.error.wrapped`).
- Enum-wide `catch` is type-member matching in receiver heads (ADR-0034 — the #50 resolution); exact-case and catch-all filtering are unchanged.
- Diagnostics (message + position for user-facing reporting) remain deferred to #43 (`span`).
- `predicate()` is not currently a type expression (it does not extend `db.type()`), so `db.attr.type(predicate())` stretches the attr-type notation; the glossary entry encodes it and the validator accepts it. If the validator later strictens type-expression checking, the attr-type grammar may need to grow a predicate-typed-attr form.
