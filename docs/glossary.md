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
    db.doc("Immutable ordered map (and set) data structure existing alongside lists and boxes; goals with multiple solutions can be collected into maps.")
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

```

## Invariants

- Every glossary entity carries `db.doc`.
- Concepts bolded in the design docs correspond to glossary entities.
- This glossary is authoritative for definitions; DESIGN.md's table is a summary gloss that links here.

## Open Questions

- **Structured rich text for `db.doc`**: definitions are currently plain strings; a structured rich-text type is under consideration. (Tracked in DESIGN.md as question #16.)
- **Validating glossary entries against actual schemas**: once the DB engine exists, entries should be checked against their declared `db.schema`. (Tracked in DESIGN.md as question #17.)
- **Generating DESIGN.md's table from this file**: the summary table in DESIGN.md could be generated from these entries, eliminating duplicate maintenance. Kept here as a doc-local idea; it overlaps questions #16–#17 and has no separate DESIGN.md row.
