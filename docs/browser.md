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

### UI Primitives

- A view renders **UI primitives** or composes other views; primitives are the only way pixels appear. The primitives are `ui.text`, `ui.line`, `ui.rect`, and `ui.image` (see the [glossary](glossary.md)).
- **Coordinate plane**: the origin is at the top-left; positions are given in logical pixels as float pairs (`ui.position`), so subpixel positioning within the logical grid is possible. One logical pixel — the smallest common border width of UI elements — is several device pixels across, giving the chunky resolution characteristic of the retro aesthetic; exact scaling factors are not yet fixed. Anchoring is top-left for text and images.
- **Stroke asymmetry**: line strokes are drawn *outset* — a line from (0,0) to (10,0) with a 3px stroke fills (0,0) to (12,2) — while rect strokes are drawn *inset* (border-box semantics, unlike SVG's centered strokes).
- **Styles are entities**: `ui.text.style`, `ui.line.style`, and `ui.rect.style` are referenced by id from the primitives and can be shared across elements, consistent with the database invariant that stored references use ids. Corner rounding on `ui.rect` is a style attribute, not a separate primitive.
- **Color and patterns**: a `color` is an RGBA value (`color.rgba(r, g, b, a)`), `color.transparent()`, or a symbolic theme slot (`color.background()`, `color.tint()`, `color.tone()`, `color.foreground()`) resolved against the current theme at draw time — so switching the global `color.theme` recolors every UI without rewriting style entities. A `pattern` is a 1-bit mask over a variable-size square grid of logical pixels (bytes-backed; classic Mac patterns are the 8×8 special case), usable as both stroke and fill pattern. Decided in [ADR-0002](adr/0002-color-and-patterns.md); see the [glossary](glossary.md) for the authoritative entries.
- **Composition**: primitives are drawn at absolute positions; how they compose inside morphs and boards is part of the existing coordinate-systems question below.

## Invariants

- A morph's view is always type-compatible with its value.
- Views and morphs describe UI; any resulting state change flows back through commands and the database — the browser layer itself holds no independent mutable state.
- A morph has exactly one parent (board, screen, or morph) at a time.

## Open Questions

- **View execution model**: how view code runs — interpreted on a server, or compiled to WASM and run client-side. (ADR; depends on [ADR-0001](adr/0001-architecture-deferred.md).)
- **Event protocol**: how events travel between the web client and view code.
- **Coordinate systems**: how positions are expressed across boards, screen, and nested morphs.
- **Aesthetic**: how the retrofantastical theme manifests in the rendering primitives — see **UI Primitives** above and the corresponding glossary entries (`ui.text`, `ui.line`, `ui.rect`, `ui.image`).
- **Text style flags**: is the "style" part of `ui.text.style` (bold, italic, ...) a set of cardinality-many flag attrs, an enum attr, or a bitmask?
- **Dash-style**: `ui.style.stroke_pattern` is now a decided bitmask `pattern()` (see ADR-0002) — a halftone/pen concept, not dash lengths. The remaining question is whether a separate dash-length mechanism is needed at all.
- **Current theme selection**: how the active `color.theme` is chosen globally (root setting? per-board? a command?) so symbolic slot selectors resolve at draw time. See ADR-0002.
- **Image representation**: what encoding does `image` use (PNG? raw bytes plus separate metadata?), and how do views supply image data?
- **Style identity and lifecycle**: how style entities are created and edited — presumably via commands/transactions like all state — and whether views share a style registry.
