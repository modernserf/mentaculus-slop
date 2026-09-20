# The Mentaculus Glossary

## Purpose

This glossary is the beginning of the database: every system concept is an **entity**, and each entry is written in the (sketch) [entity notation](language.md#concrete-syntax-sketch) so the glossary is machine-parseable and eventually loadable. Definitions here are **authoritative** — the summary table in [DESIGN.md](DESIGN.md) is a shortened gloss of these entries. When editing a definition, edit this file first.

## Core Concepts

### Entry format

Each entry is an entity in DB notation. The entry's head is the entity's identity (its `db.ident`); each item is an attribute: a human-readable `db.doc` definition and any number of `db.schema` values:

```
entity_name(
    db.doc("human-readable definition")
    db.schema(schema_name())
)
```

When an entity has multiple values for one attr, each value is its own repeated field occurrence — not multiple values packed into one field. See [DB notation](language.md#db-notation).

### Entries

```
value(
    db.doc("An immutable datum: primitives (int, float, string, bytes), boxes, lists, maps, and database entities. All values admit a total ordering.")
    db.schema(db.schema())
)
int(
    db.doc("a signed integer.")
    db.schema(value())
)
float(
    db.doc("a double precision floating point number.")
    db.schema(value())
)
string(
    db.doc("a string.")
    db.schema(value())
)
bytes(
    db.doc("a block of binary data.")
    db.schema(value())
)
map(
    db.doc("Immutable sorted map (and set) data structure existing alongside lists and boxes; goals with multiple solutions can be collected into maps.")
    db.schema(value())
)
box(
    db.doc("Basic compound data structure: an id (database id) plus a list of values. Used for both data and calls. Contested name — see open questions.")
    db.schema(value())
)

shape(
    db.doc("A definition for a box, with a list of types matching a box's items.")
    db.schema(db.schema())
)
list(
    db.doc("Immutable, ordered collection value. The square-bracket syntax [a, b] is sugar for list(a, b). Goals collected from concurrent solutions form lists.")
    db.schema(shape())
)
clause(
    db.doc("Head (parameter list) + body (goal list), represented as a \"clause\" box containing two \"list\" boxes.")
    db.schema(shape())
)

goal(
    db.doc("An element of a clause's body: a call form that may have multiple solutions, evaluated with backtracking and concurrency.")
    db.schema(db.attr())
)

db.ident(
    db.doc("Attribute mapping human-readable names to database ids; code refers to names, storage holds ids.")
    db.schema(db.attr())
)
db.doc(
    db.doc("Attribute holding an entity's human-readable definition.")
    db.schema(db.attr())
)
db.schema(
    db.doc("A set of attrs that must be present in an entity.")
    db.schema(db.schema())
    db.schema(db.attr())
)
db.attr(
    db.doc("Defines the valid value types for an attribute and the indexes its values join.")
    db.schema(db.schema())
)
db.command(
    db.doc("A message that, when approved, produces a database transaction; recorded in the transaction for undo.")
    db.schema(db.schema())
)
db.entity(
    db.doc("The unit of stored state in the EAVT log: the subject of a set of attribute–value–transaction datoms. The unit this glossary's entries describe.")
)
db.transaction(
    db.doc("The unit of database mutation: a set of datoms recording state change, including the command that triggered it (the basis for undo).")
    db.schema(db.attr())
)
db.index(
    db.doc("A constraint attached to an attr's values — e.g. a unique-value index — determining how values join and what integrity is enforced.")
    db.schema(db.attr())
)

view(
    db.doc("Code that produces a UI for values of a type.")
    db.schema(db.schema())
)
morph(
    db.doc("Visible representation of a value: value + view + position + parent + optional extra data.")
    db.schema(db.schema())
)
board(
    db.doc("2D layout plane (dashboard/slide analogy) on which morphs are positioned.")
    db.schema(db.schema())
)

screen(
    db.doc("2D plane morphs can attach to; moves independently of boards.")
    db.schema(db.schema())
)

test(
    db.doc("Defines a unit test associated with the entity.")
    db.schema(db.attr())
)

ok(
    db.doc("A goal that always succeeds with exactly one solution.")
    db.schema(goal())
)

fail(
    db.doc("A goal that always fails (zero solutions).")
    db.schema(goal())
)

test.ok(
    db.doc("Test-only assertion that the wrapped goal succeeds (has at least one solution). See test().")
    db.schema(db.attr())
)

test.fail(
    db.doc("Test-only assertion that the wrapped goal fails (has zero solutions). See test().")
    db.schema(db.attr())
)

apply(
    db.doc("Calls a goal with additional arguments. When the goal is a clause, the arguments are unified with the clause's parameter list; when the goal is another box (call form), the arguments are prepended to the box's existing items — apply([5], int.in_range(1, 10)) ≡ int.in_range(5, 1, 10).")
    db.schema(goal())
)

try_then_else(
    db.doc("Soft-cut-style conditional: try_then_else([try...], [then...], [else...]) evaluates the try block; for every try solution the then block proceeds with that solution's bindings; if the try block has no solutions, the else block runs.")
    db.schema(goal())
)

try_and(
    db.doc("Concurrent conjunction: try_and([try...], [and...]) evaluates both blocks concurrently, allowing multiple solutions; both sides' solution streams are joined at collection.")
    db.schema(goal())
)

list.collect(
    db.doc("Collects all solutions to a goal into a list, in input order (deterministically, not completion order); collection is the join point for the goal's concurrent tasks. The comprehension [x for ...goals...] is this call written in expression position, with the goals wrapped in an inline clause.")
    db.schema(goal())
)

map.collect(
    db.doc("Collects all solutions to a goal into a map. Maps are sorted, not ordered, so input-order preservation does not apply. The comprehension {x for ...goals...} is this call written in expression position, with the goals wrapped in an inline clause.")
    db.schema(goal())
)

collect_while(
    db.doc("Bounded collection: collects solutions in production order, carrying state between solutions, and stops when enough has been collected, cancelling pending solutions. Timeouts and take-first-n limits are implemented in terms of this primitive. Exact signature and semantics are open. (Tracked in DESIGN.md as question #19.)")
    db.schema(goal())
)

provide(
    db.doc("Defines a dynamically-scoped goal for the scope of its body: provide(clause, [body...]). Goals sent with use from within the body are matched against the clause by unification and, when they match, the handler runs with control resuming at the use site.")
    db.schema(goal())
)

use(
    db.doc("Sends a goal to enclosing dynamically-scoped definitions (see provide): use(goal). Goals are matched against receivers by unification and control resumes at the use site after a handler succeeds. Receiver-selection order among nested receivers (e.g. innermost-first) is unsettled. (Tracked in DESIGN.md as question #21.)")
    db.schema(goal())
)

catch(
    db.doc("Defines a dynamically scoped handler for the scope of its body: catch(clause, [body...]). Values thrown with throw from within the body are matched against the clause, the handler runs, and control resumes after the catch block.")
    db.schema(goal())
)

throw(
    db.doc("Sends a goal (typically an error value) up the dynamic scope to a matching catch handler: throw(goal). Goals after the throw in the sending context are unreachable.")
    db.schema(goal())
)

```

## Invariants

- Every glossary entity carries `db.doc`.
- Concepts bolded in the design docs correspond to glossary entities.
- This glossary is authoritative for definitions; DESIGN.md's table is a summary gloss that links here.

## Open Questions

- **Structured rich text for `db.doc`**: definitions are currently plain strings; a structured rich-text type is under consideration. (Tracked in DESIGN.md as question #16.)
- **Validating glossary entries against actual schemas**: once the DB engine exists, entries should be checked against their declared `db.schema`. (Tracked in DESIGN.md as question #17.)
- **Generating DESIGN.md's table from this file**: the summary table in DESIGN.md could be generated from these entries, eliminating duplicate maintenance. Kept here as a doc-local idea; it overlaps questions #16–#17 and has no separate DESIGN.md row.
