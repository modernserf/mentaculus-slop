# ADR-0010: UI display protocol — Mentaculus as display server, the browser as compositor

- **Status**: Accepted
- **Date**: 2026-09-23

## Context

The browser doc names four paint primitives (`ui.text`, `ui.line`, `ui.rect`, `ui.image`) but no scene structure, no event routing, and no layout story. Meanwhile the deployment question — same-process WASM versus a Rust server talking to a JS client — is deliberately deferred ([ADR-0001](0001-architecture-deferred.md)). Prior iterations of this project favored a declarative flexbox-style layout because text measurement seemed to require round-trips between view code and the rendering engine, which made the runtime choice look like it had to come first.

We want the UI defined independently of that deployment decision: the same view code should produce the same interface regardless of where Mentaculus runs relative to the web client. That requires a display protocol — a message/event interface between Mentaculus and the browser — rather than an API binding tied to one transport.

Prior art: Smalltalk morphs (composable display objects), classic Mac drag-outline resize (repaint on release), and immediate-mode toolkits (ImGui, egui) which ship font metrics with the toolkit so layout math runs without renderer round-trips.

## Decision

Four decisions, taken together.

### 1. Mentaculus is the display server; the browser is the compositor

Mentaculus emits messages; the browser executes them. Message categories:

- **Resource upload** — shared resources referenced by id from render messages: style entities, images, theme, and font metrics (see below).
- **Structure** — section create, update, delete, and reorder (see `ui.section` below).
- **Render** — primitive draw operations within a section.
- **Events** — messages back from the browser to Mentaculus, each addressed to a section id; either a semantic commit (one event per gesture) or a coalesced raw stream (see gestures below).

The browser's state is a **reproducible cache of the message log**: replaying the messages Mentaculus has sent produces exactly the browser's display state. This generalizes the existing invariant that the browser layer holds no independent mutable state.

The protocol is defined as an interface independent of transport. Whether the messages travel over a network or across a WASM boundary is exactly the deferred ADR-0001 question; serialization/wire format is **out of scope** until transport is chosen. The categories above are a sketch of the surface, not a message schema.

### 2. `ui.section` — the scene node

A `ui.section` is a protocol-level scene node with: a **position** (`ui.position`), a **size** (`ui.size`), an ordered list of **children** (primitives and nested sections), a **capture set** (the kinds of events the section will receive), and an **id**. Children render relative to the section's position and are **clipped to the section's size**.

Z-order is the **painter's algorithm**: children paint in list order; hit-testing walks topmost-first (reverse list order). There is no z-index attribute.

Sections are the unit of **independent re-render and damage tracking**: Mentaculus re-renders a changed view by re-emitting that view's section subtree, not the whole scene.

Sections are strictly lower-level than morphs: a view renders a morph into a section subtree; sections may exist without morphs; the protocol does not know what a morph is.

### 3. Layout: absolute positions, protocol-published text metrics

Positions are **computed in view code** — the protocol carries absolute geometry only. Text measurement is a **protocol-published shared resource**: Mentaculus uploads font metrics (for the small fixed font set) as a resource, and view code measures text against those metrics locally. The **wrap rule** — greedy, break on spaces — is part of the protocol contract, so view-computed layout matches browser painting deterministically.

Layout conveniences (stack/row/pack helpers) are **view-side library functions**, not protocol features.

Re-layout on resize happens **only on gesture commit** — repaint on release, classic-Mac style. No mid-gesture re-layout. This is what makes view-computed layout viable: the view re-runs at commit time and re-emits geometry, so layout never races live feedback.

### 4. Gestures: two tiers

| Tier              | Examples                                   | Behavior                                                                            |
| ----------------- | ------------------------------------------ | ----------------------------------------------------------------------------------- |
| **Pure-local**    | move, resize, scroll, select, drag outline | Executed entirely in the browser; on release, **one semantic event** is committed.  |
| **View-mediated** | text editing, drag-into-snap-preview       | The browser **streams coalesced raw events** to the owning view during the gesture. |

Rule of thumb: if the response is geometric-only, the gesture is pure-local; if the view must react mid-gesture, it is view-mediated.

Worked example (resize): while the user drags a resize handle, the browser draws a local outline — no messages to Mentaculus. On release, one semantic resize event commits; the affected views re-run and Mentaculus emits delta render messages.

**Local feedback is always provisional**: anything the browser draws itself is overwritten by the next authoritative render message. Mentaculus's scene description is truth.

## Consequences

**Easier:**

- The UI is defined independently of transport, so the ADR-0001 decision no longer blocks interface design.
- Damage-tracked rendering: sections bound what must be repainted.
- Views are pure functions — value + extra data → section tree — which makes them easy to write, test, and re-run at commit time.

**Harder:**

- View authors write geometry arithmetic; mitigated by view-side layout library functions.
- Metrics drift risk: browser rasterization must agree with the published metrics and wrap contract; enforcement is contract-by-convention until a test exists (below).
- No mid-gesture re-layout: live layout feedback during resize requires the repaint-on-release idiom.

**Follow-up work:**

- Transport decision ([ADR-0001](0001-architecture-deferred.md) dependency), then wire format.
- Text-editing gesture detail (view-mediated tier).
- Capture-set event vocabulary (which event kinds exist; keyboard focus model).
- A golden probe test comparing browser rasterization against published text metrics (blocked until a rendering engine exists to probe).

## Amendment (2026-12-21, ordered paint): mixed draw/section order crosses the seam as a child-slot draw op

[ADR-0310](0310-ordered-paint-list.md) extends decision 2's painter's order to primitives interleaved with child sections in one section. The wire representation is additive: `DrawOp::Child { index }` references a slot in `Section.children`; a `Draw` list containing `Child` ops is the section's complete ordered paint list, while a `Draw` without them keeps the legacy meaning (all primitives, then `Section.children` in order), so well-ordered emissions and persisted logs stay equivalent. `UpsertSection` and `ReorderChildren` keep their shapes; the compositor walks one ordered list and routes sections in the same section-list order (primitives remain anonymous and invisible to routing). [ADR-0311](0311-section-paths-and-mixed-deltas.md) pins section-only paths and mixed-child delta shapes, and [ADR-0312](0312-interleaving-tests-docs-closeout.md) records acceptance, docs, and closeout. This ADR's accepted prose is unchanged.
