# The Mentaculus Language

## Purpose

The Mentaculus language is the medium in which all code in the environment is written. It is inspired by Prolog (unification, goals, backtracking), with strong Clojure and Erlang influences (immutable collections, concurrency model). It is mostly functional with dynamic type checking, pervasive pattern matching, and unification. Syntax and notation are open questions (see Open Questions); this doc describes semantics.

## Core Concepts

### Values

- All values are **immutable**. State and mutability are handled via the database, never in-language.
- Primitive types: **int**, **float**, **string**, **bytes**.
- **Total ordering**: all values are comparable and follow a standard (consistent) ordering across types.

### Box

- The basic compound data structure is called a **box**.
- A box has an **id** and a **list of values**.
- A box serves both as a data structure and as a call form — much like compound terms in Prolog, or lists in Lisp.
- The id of a box corresponds to an id in the database (see [database.md](database.md)).
- Id indirection: when writing a box in a code editor, you write the `db.ident` (human-readable name), but it is stored as the database id.

### Clause

- A clause has a **head** (a list of parameters) and a **body** (a list of goals).
- A clause is represented as a "clause" box containing two "list" boxes.
- Evaluation: unify the parameters with the arguments, then evaluate the clause's goals.

### Vec & Map

- Immutable **vec** and ordered **map**/**set** data structures exist alongside boxes.

### Control Flow

- Control flow is Prolog-like: goals may have multiple solutions, with **backtracking**.
- There is no direct equivalent to Prolog's "cut". **Soft-cut** is used for if-then-else-style constructs.
- When a goal has multiple solutions, those solutions are **computed concurrently**.
- Goals with multiple solutions can be **collected into vecs or maps**; collecting solutions also serves to **join** the tasks spawned for them.
- You can take only the **first n solutions** from a goal and **cancel** the rest — or **race** a goal against a timeout.
- Precise cancellation semantics (what "cancel" guarantees, observable effects of abandoned branches) are an open question.

### Dynamic Scope & Nonlocal Flow

- **`provide` / `use`**: syntax for context, i.e. "dynamic scope".
- **`catch` / `throw`**: syntax for nonlocal control flow.

## Invariants

- Values never mutate; all observable state change goes through the database.
- Boxes always carry database ids; source text references names, storage holds ids.
- A clause is itself data (a box), so clauses can be built, inspected, and stored like any value.
- All values admit a total ordering.
- Collection of a goal's solutions is a join point for the concurrency it spawned.

## Open Questions

- **Name for "box"**: the term needs to be abstract enough to cover both data and call roles, and unclaimed; alternatives are under consideration (tracked in [DESIGN.md](DESIGN.md) as question 1).
- **Concrete syntax/notation**: no surface syntax is fixed yet.
- **Module/namespace story**: how code is organized and namespaced.
- **Error taxonomy**: what errors exist beyond catch/throw, and how they're represented.
- **Pattern-matching grammar vs. db.idents**: how the pattern-matching syntax interacts with the name↔id indirection (can patterns match on structure? on names?).
- **Cancellation semantics**: precise guarantees for take-first-n cancellation and goal-vs-timeout races.
