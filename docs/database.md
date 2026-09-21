# The Mentaculus Database

## Purpose

The database is the single source of mutable state in Mentaculus. Persistent data is accessed through it, Datalog-style. All mutable state — application data, and source code itself — lives here. The language never mutates values; it issues commands that produce transactions against this store.

## Core Concepts

### EAVT Log

- The database is an **entity–attribute–value–transaction (EAVT) log** with a set of indexes over it.
- It is common for attributes to have **multiple values** (cardinality-many).
- **Lots but not all** historical data is kept — partial history retention, with the retention policy as an open question.

### Ident

- `db.ident` is an attribute that maps **human-readable names to database ids**.
- When writing a box in a code editor, you write the `db.ident`; it is stored as the id.
- Implication for refactoring: renames are metadata edits (repoint the ident), not code rewrites.

### Types

Data integrity is preserved with **schema**, **attr**, and **index**:

- A **schema** defines a set of attrs that must be present in an entity.
- An **attr** defines the valid types of its value, and the indexes that the value will be included in.
- **Indexes** apply further constraint — e.g., a unique-value index.
- An entity can satisfy **multiple schemas, or none**.

#### Type expressions are data

A **type expression** is a declarative value — data, not a program — drawn from a closed grammar:

- **Primitive refs**: `int()`, `float()`, `string()`, `bytes()`.
- **`value()`** — the top type ("any"): every value conforms to it.
- **Schema refs**: `color()`, `pattern()`, `ui.primitive()` — a schema used in type position. A schema whose members carry type variables may be parameterized: `ll(t)` matches an entity whose membership datom names `ll` and whose box items match `t, ll(t)` per its shape.
- **`box()`** — any box, regardless of shape. A *specific* box type is not an anonymous expression: a value conforms to a schema ref (see below) and, when the schema's members carry `db.shape`, item-by-item against that shape. Inline record types would be a future extension if ever needed.
- **Fixed-length list types**: `[int(), int()]` matches a list of exactly two items, matching the given expressions positionally — this is what `db.attr.type([int(), int()])` says. Variadic element matching is `list.of(t)` instead.
- **Parameterized constructors**: `list.of(t)` matches a list whose elements all match `t`; `map.of(k, v)` matches a map whose keys match `k` and values match `v` (maps double as sets, so there is no separate `set.of`).
- **`union(...)`** — `union(int(), string())` matches a value matching either member.
- **Type variables**: a bare variable in type position — e.g. the `t` in `list.of(t)` — is an ordinary variable, unified at the type level. `ll.nil` ignores its type parameter because its shape never mentions it.

Type expressions appear in three places: as `db.attr.type(...)` values, as goal signatures (future), and as arguments to `type.check`. Entities whose instances may appear in type position are members of the `db.type` schema — declared directly (`db.schema(db.type())` on `union`, `list.of`, `map.of`) or through **schema subsumption**: a schema may extend another via `db.schema.extends` (`value` and `db.schema` extend `db.type`), and membership is transitive through extends edges. `db.schema` membership itself is the metaclass relation — "instances of" — not inheritance; `db.schema.extends` is the inheritance edge. See the [glossary](glossary.md).

`db.shape` is **purely positional** and holds **one value**: a type expression written as a list `[T1, ..., Tn]` whose items are the types of the box's items, in order — the same convention as `db.attr.type([int(), int()])`. Carrying `db.shape` is itself the declaration that an entity's instances are box values (there is no separate `shape` schema). The positional grammar has no rest-parameter notation, so variadic shapes (e.g. `list`) are documented in their glossary entries rather than encoded.

#### Matching rules

How a value matches a type expression depends on the kind of value:

1. **Entity values match by schema membership.** `color.transparent()` matches `color()` because it declares `db.schema(color())` — the schema's membership datom is the evidence.
2. **Box values match by the `db.shape` of the head ident, transitively.** `color.rgba(0, 0, 0, 1.0)` matches `color()` because `color.rgba` declares `db.schema(color())` *and* its `db.shape([int(), int(), int(), float()])` accepts the box's items. `color.rgba("hello")` fails `color()`: the membership datom is present, but the items do not match `color.rgba`'s declared shape.

The two rules compose: matching `value` against `T` succeeds when `T = value()`, when `T` is a schema ref and `value` is a member (or a conforming box member), when `T` is a constructor/`union(...)` and the item-wise or membership-wise rules apply, or when `T` is a type variable (unifying it).

#### Schema / `db.shape` / interface vocabulary

The three concepts are distinct and deliberately so:

- **Schema = interface** (the Rust-trait reading): a set of attrs an entity must have, including clause attrs — a schema with clause attrs is exactly a trait with required methods. The entities declaring the schema are its implementations.
- **`db.shape` = the struct**: the positional type list of a box value — data layout, not behavior.
- **Schema membership = implements**: the `db.schema(X())` datom is the witness.
- **Schema-as-enum**: the set of entities declaring a schema is its union type — free, with no separate mechanism. `color()` "is" the union of `color.rgba`, `color.transparent`, and the theme slots.

#### Conformity vs. static analysis

Two distinct activities share the type-expression grammar:

- **Value conformity** is dynamic, implemented as an ordinary goal: `type.check(expr, value)` walks the declarative grammar and succeeds when `value` conforms to `expr`. Checking stays callable in-language, composable with backtracking, and uniform with the rest of the goal vocabulary.
- **Static analysis of goal bodies** is a separate, best-effort pass: it compares *type expressions with type expressions* over bindings that have no values yet — e.g. inferring that a variable bound to `color.rgba(...)` on one side and passed where `color()` is expected on the other are compatible. This is only possible because types are comparable data; goals-as-types would make it impossible or undecidable. The flavor is Hindley-Milner: unconstrained variables are `value()`, and a variable constrained on both sides must have compatible inferred types.

This keeps the existing stance true with sharper terms: a full, mandatory typechecker is still deferred — primitives and schemas get us quite far — but the static pass is now well-defined best-effort analysis over data, not an open question about what types even are.

#### Worked example: parameterized types

A linked list demonstrates the whole grammar — type variables, recursive positional shapes, and a constructor that ignores its type parameter:

```
ll(
    db.doc("Schema for linked-list cons cells and the empty list.")
    db.schema(db.schema())
    db.schema(db.type())
)
ll.cons(
    db.schema(ll())
    db.shape([t, ll(t)])  // one value: a list of types, positionally
                          // (element, rest); matching ll.cons(h, tail)
                          // against ll(T) unifies T, then checks h against T
                          // and tail against ll(T)
)
ll.nil(
    db.schema(ll())
    db.shape([])          // ignores the type param: ll.nil matches ll(T) for any T
)
```

No named shape items are needed: the purely positional grammar suffices — `[t, ll(t)]` puts the type variable and its recursive reference in positions. A `db.shape` datom holds a single value (repeating the attr would mean two independent shapes), so the shape is written as one list argument.

### Code as Data

- **Source code lives in the database.**
- Code can be loaded from the database and **interpreted**; eventually we will likely want to **compile code and cache** the results.
- An entity representing something like a "function" has a **`goal` attr**.
- A schema may define a set of attrs with clause values; this makes the schema function like an **interface**, and the entities that conform to that schema are its **implementations**.

### Commands

- A **command** is a message that, when handled **and approved**, updates the database.
- The command that triggered a transaction is **included in the transaction**.
- Commands are used for keeping track of **undos** and similar meta-operations.

## Invariants

- All mutable state lives in the database; nothing else mutates.
- Every mutation is a transaction, and every transaction records its triggering command.
- Code is data: source is stored in the database like any other value.
- Names and ids are distinct: `db.ident` provides the mapping; stored references use ids.

## Open Questions

- **State/history retention policy**: how much history is kept, how old data is retired, and how historical data is queried. (Suggests an ADR.)
- **Storage engine**: use an embedded existing engine vs. build a custom one. (Defer to prototype.)
- **Transaction approval flow**: who approves commands and how approval is expressed. (Discuss.)
- **Identity/id allocation**: how ids are allocated and what guarantees they carry. (Defer to prototype.)
- **Type compatibility relation semantics**: is passing subtype-directional (`<:`), or intersection/unification-based? Needed before static analysis of goal bodies is specified in detail; not needed for value conformity, which is decided (see Types). (Discuss; suggests an ADR.)
