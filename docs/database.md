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

Data integrity is preserved with **schema**, **shape**, **attr**, and **index**:

- A "type" can be a **primitive**, a **schema**, or a more complex expression.
- A **shape** is a list of types matching a box's items.
- A **schema** defines a set of attrs that must be present in an entity.
- An **attr** defines the valid types of its value, and the indexes that the value will be included in.
- **Indexes** apply further constraint — e.g., a unique-value index.
- An entity can satisfy **multiple schemas, or none**.

A comprehensive typechecking system is a future goal, but is not necessary now: primitives and schemas get us quite far. A full typechecker is deferred.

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
