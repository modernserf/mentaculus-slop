# The Mentaculus Database

## Purpose

The database is the single source of mutable state in Mentaculus. Persistent data is accessed through it, Datalog-style. All mutable state — application data, and source code itself — lives here. The language never mutates values; it issues commands that produce transactions against this store.

## Core Concepts

### EAVT Log

- The database is an **entity–attribute–value–transaction (EAVT) log** with a set of indexes over it.
- A **datom** — the unit of stored fact — has the shape `(assert|retract, transaction, entity, attribute, value)`. The op records whether the fact was asserted or retracted; the transaction field names the transaction that produced it.
- **Transaction ids are UUIDv7** (see [Ids](#ids)), so log order ≈ time order. This is a convenience, not a guarantee: id order is approximate under clock skew and is never treated as causal order.
- It is common for attributes to have **multiple values** (cardinality-many).
- **Lots but not all** historical data is kept — partial history retention, with the retention policy as an open question. Index membership and log retention are **the same decision**: a datom cannot remain in the log but be evicted from an index without making historical queries wrong. (This sharpens, but does not resolve, the retention question — see Open Questions.)

### Ids

Ids are **UUIDv7** (RFC 9562): time-ordered UUIDs whose collision-freedom needs no coordination between nodes or processes. Transaction ids use the same scheme, which is what makes log order approximate time order.

Accepted trade-offs, stated so they are not rediscovered as surprises:

- **Ordering is approximate.** UUIDv7 orders by embedding a timestamp, so clock skew across writers makes id order drift from true creation order. Id order is never treated as causal order; causality comes from transaction structure.
- **Ids leak creation time.** The timestamp is in the id. This is accepted — arguably a feature, since it makes debugging and rough dating free.
- **Ids are 16 bytes**, versus Datomic's packed ~63-bit ids, making index keys roughly 2× larger. Accepted at Mentaculus's scale.

### Values and groundness

Stored values use the language's value taxonomy — primitives (`int`, `float`, `string`, `bytes`), plus `box`, `list`, `map`, and database entities (see [language.md](language.md)).

**Storage admits only ground values: no variable ever appears stored.** Binding happens in the query/execution layer, and every variable must materialize before assert — a transaction never contains an unbound var. This ground-before-assert invariant is what makes ground values safe as map keys and index keys: a stored value is always a fully concrete datum that can be ordered, hashed, and compared.

Because values are index keys, the database requires a **defined total order across all stored values** — type-tag-first ordering (compare type tags before payloads, so values of different types have a fixed relative order), with a specified placement for `NaN` (IEEE `totalOrder`-style: NaN ordered consistently rather than incomparably). Note this is a known Rust trap: the derived `Ord` on a `Float`-containing enum is partial and inconsistent for NaN, so the ordering must be implemented explicitly, not derived. See the `value` glossary entry's total-ordering claim.

### Index membership policy

The indexes are **EAVT / AEVT / AVET / VAET** — the same datoms keyed in different orders:

- **EAVT** (entity→attribute→value): enumerate everything known about an entity. On for **all attrs**.
- **AEVT** (attribute→entity→value): the query-planning workhorse — enumerate entities by attribute. On for **all attrs**.
- **AVET** (attribute→value→entity): value lookup. **Opt-in** per attr via `db.index(db.index.avet())`, and **automatically enabled** by `db.constraint(db.constraint.unique())` (see [Types](#types)).
- **VAET** (value→entity): reverse lookup, exists only for ref values.

AVET is opt-in for concrete reasons, not cargo-culted from Datomic:

- AVET keys on the value, so large values bloat keys and hurt B-tree fanout.
- Low-cardinality attributes collapse into huge posting lists, where AVET is useless.
- Every index is write amplification per datom; unused indexes are pure cost.

**Constraints are not indexes.** `db.constraint.one()` (enforced by retract-on-write — EAVT already provides attribute⇒value for an entity, so no dedicated index is needed) and `db.constraint.unique` (enforced by lookup-before-commit via AVET) are integrity constraints enforced at transaction boundaries. See [Types](#types).

### Ident

- `db.ident` is an attribute that maps **human-readable names to database ids**.
- When writing a box in a code editor, you write the `db.ident`; it is stored as the id.
- Implication for refactoring: renames are metadata edits (repoint the ident), not code rewrites.

### Types

Data integrity is preserved with **schema**, **attr**, **index membership**, and **constraints**. Indexes and constraints are distinct things:

- **Indexes** are EAVT / AEVT / AVET / VAET — the same datoms keyed in different orders (see [Index membership policy](#index-membership-policy)).
- **Constraints** are integrity rules enforced at transaction boundaries: `db.constraint.one()` — at most one value per attr, enforced by retract-on-write (a new value retracts the old; EAVT already provides attribute⇒value for an entity, so no dedicated index is needed) — and `db.constraint.unique()` — no two entities may carry the same value, enforced by lookup-before-commit via AVET (so `unique` implies AVET membership). Constraints are **entities** — members of the `db.constraint` schema, attached to an attr by the attr's `db.constraint` values: `db.constraint(db.constraint.unique())`.
- An **attr** defines the valid types of its value (`db.attr.type`), which indexes its values join (`db.index` — a plain membership declaration per index kind, not a constraint), and its constraints (`db.constraint`).
- A **schema** defines a set of attrs that must be present in an entity.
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
- Code can be loaded from the database and **interpreted**. Compiled code is **cached as derived data in the database** — not as an index. Cache entries are ordinary entities:

```
my_function.bytecode(
    db.doc("Compiled bytecode for my_function's source.")
    db.bytecode.source("sha-256-of-source")
    db.bytecode.compiler("mentaculum-compiler-0.1")
    db.bytecode.code("byte-bytes")
)
```

  The cache key is **(source content hash, compiler version)**. Content-addressing means identical source shares one bytecode entry across entity lifecycles; putting the compiler version in the key ensures stale bytecode can never match. Lookup is: hash the source → AVET-style query on `db.bytecode.source` (declare `db.index` there — a legitimate high-cardinality AVET use) → hit, or compile-and-assert. **Eviction is retraction**, indistinguishable from a cache miss — fine under partial history; GC retracts entries whose source is gone. Provenance ("when did this function's bytecode change") comes free from the log.
  The lifecycle rationale for keeping this out of the index layer: **indexes are deterministic, complete, and lossless relative to the log; caches are evictable and cold-startable.** Conflating the two forces eviction semantics into structures whose value is determinism. An out-of-DB memo with the same keys is a later pure optimization.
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
- **Every stored value is ground.** Binding lives in the query/execution layer and materializes before assert; a transaction never contains an unbound var. (See [Values and groundness](#values-and-groundness).)
- **A datom's index membership and log retention are the same decision.** A datom cannot stay in the log while being absent from an index historical queries read.
- **Uniqueness and cardinality are constraints, not indexes** — enforced at transaction boundaries (lookup-before-commit via AVET for `db.constraint.unique()`; retract-on-write for `db.constraint.one()`).

## Open Questions

- **State/history retention policy**: how much history is kept, how old data is retired, and how historical data is queried. Sharpened by the invariant that **index membership and log retention are the same decision**: retention cannot be per-index — a datom kept in the log must stay in every index it belongs to, and retiring it retires it everywhere. (Suggests an ADR.)
- **Storage engine**: use an embedded existing engine vs. build a custom one. (Defer to prototype.)
- **Transaction approval flow**: who approves commands and how approval is expressed. (Discuss.)
- **Text index**: full-text search over string values. The standard shape is an inverted index — in this model, AVET over tokens: tokenize the value and index `(entity, token)` postings. Open sub-questions: tokenization rules; whether relevance ranking (BM25/tf-idf) is in scope or it is plain term→entity lookup; and update cost (re-indexing on every write of a text attr). Datomic itself never shipped native full-text, so there is no canonical design to copy. (Discuss; suggests an ADR.)
- **Type compatibility relation semantics**: is passing subtype-directional (`<:`), or intersection/unification-based? Needed before static analysis of goal bodies is specified in detail; not needed for value conformity, which is decided (see Types). (Discuss; suggests an ADR.)

Resolved: **Identity/id allocation** — ids are UUIDv7 (RFC 9562); see [Ids](#ids) and [ADR-0007](adr/0007-ids-and-index-model.md).
