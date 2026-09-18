# The Mentaculus Browser

## Purpose

The browser is Mentaculus's user interface layer: the part where values become visible and interactive. Its design is influenced by early GUI programming environments — Smalltalk, Oberon, Lisp machines — and carries a retrofantastical aesthetic. The interface is web-based; how view code executes relative to the web client is an open architectural question (see [ADR-0001](adr/0001-architecture-deferred.md) and open questions).

## Core Concepts

### Views

- A **view** is code that produces a user interface for values of a particular type.
- The relationship between types and views is **many-to-many**.
- There are views for **primitive values** and for **schemas**.
- Views **handle events** sent from the UI.
- Views can **render UI primitives** (e.g., text, rectangle, line, image) or **compose other views**.

### Morphs

- A **morph** is a visible representation of a value.
- A morph has: a **value**, a **view** (compatible with the value's type), a **position**, and a **parent** — which may be a board, the screen, or another morph.
- A morph may contain **additional data**, which its view may access.

### Boards and Screen

- A **board** is a 2D visual layout plane — like a dashboard or a presentation slide — upon which morphs can be positioned.
- The **screen** is also a 2D plane that morphs can attach to.
- Morphs can be **repositioned, created, deleted**, and **moved from board to screen and back**.
- The **screen moves independently of the board**.
- Framing: the screen/board relationship is in some sense an **inversion of window and desktop** — instead of windows floating over a static desktop, boards are the movable objects carried on the screen plane.

## Invariants

- A morph's view is always type-compatible with its value.
- Views and morphs describe UI; any resulting state change flows back through commands and the database — the browser layer itself holds no independent mutable state.
- A morph has exactly one parent (board, screen, or morph) at a time.

## Open Questions

- **View execution model**: how view code runs — interpreted on a server, or compiled to WASM and run client-side. (ADR; depends on [ADR-0001](adr/0001-architecture-deferred.md).)
- **Event protocol**: how events travel between the web client and view code.
- **Coordinate systems**: how positions are expressed across boards, screen, and nested morphs.
- **Aesthetic**: how the retrofantastical theme manifests in the rendering primitives (text, rectangle, line, image).
