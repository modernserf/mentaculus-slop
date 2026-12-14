# Mentaculus

Mentaculus is a retrofantastical virtual computing environment: a Prolog-inspired language, an EAVT-transaction-log database holding all mutable state (including source code), and a web-based UI influenced by Smalltalk, Oberon, and Lisp machines.

## Architecture

Three subsystems, one world:

- **Language** — the medium of code. A _box_ is simultaneously a data structure and a call form. Code is data.
- **Database** — the single source of mutable state, an EAVT transaction log. All mutable state lives here, including source code.
- **Browser** — where values become visible. _Views_ are code that maps values to UI; _morphs_ are visible representations of values.

Cross-cutting principles:

- All values are immutable; mutability is handled exclusively via the database.
- State lives only in the database; the language has no mutable variables.
- Code lives in the database, stored as data.
- Commands gate transactions — every update goes through a command recorded in the transaction, which is the basis for undo.

## Status

Early stage. The project is in a **documentation and design phase**: substantive subsystem work begins with the corresponding doc deep-dived and its backlog questions resolved or recorded as an ADR. A concrete-syntax front end (lexer and recursive-descent parser) exists and is exercised by tests, along with unit tests for the value model and in-memory database slice.

Start at [docs/DESIGN.md](docs/DESIGN.md) for the design overview, concept map, glossary, ADR index, and backlog index.

## Documentation

- [Design overview](docs/DESIGN.md) — hub: overview, concept map, glossary summary, ADR index, backlog index
- [Backlog](docs/backlog/) — open decisions and decided-but-unbuilt work, one file per item
- [Language](docs/language.md) — values, boxes, clauses, collections, control flow
- [Database](docs/database.md) — EAVT log, commits and branches, idents, types, code-as-data
- [Browser](docs/browser.md) — views, morphs, boards, screen, rendering and events
- [Standard library](docs/stdlib.md) — standard value types
- [ADRs](docs/adr/) — architecture decision records

## Build & Test

```sh
cargo fmt
cargo build
cargo test
```

`cargo test` runs the concrete-syntax front end (lexer, parser, glossary validator) plus unit tests for the value model and database slice.

## Working Conventions

- Rust edition 2024.
- This repository uses **`jj` (jujutsu)**, **not git**.
