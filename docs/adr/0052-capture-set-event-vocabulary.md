# ADR-0052: The capture-set event vocabulary — kinds, encoding, routing, and keyboard focus

- **Status**: Accepted
- **Date**: 2026-11-19

## Context

ADR-0010 decided the event protocol's frame — events are messages back from the browser to Mentaculus, each _addressed to a section id_; gestures come in two tiers (pure-local commits one semantic event per gesture; view-mediated streams coalesced raw events) — but deliberately left open which event kinds exist and how keyboard focus works (its follow-up list; DESIGN.md rows #12 and #39, the last undecided sub-question of the event protocol). The glossary's `ui.capture` entry says exactly this: vocabulary and encoding open, no schema or shape encoded. The landed harness carries capture sets as opaque flags the compositor never consults, and the message vocabulary has no event direction at all (`src/render/scene.rs`).

Four pieces of landed machinery now bear on the question, and a fifth constrains it:

- **Views are pure functions** that re-run at commit time (ADR-0010) — event handling need not be a machine-resident callback; the loop is event → state change → re-render → delta emission (the reconciler, 7.3).
- **Boundary interactions are `use` effects** (ADR-0011; ADR-0049 landed the write case) — whatever enters the machine from the environment rides the receiver chain with its selection, delegation, cancellation, and deterministic-testing rules already decided.
- **The browser's state is a reproducible cache of the message log** (ADR-0010 decision 1) — anything the compositor holds that the log does not derive violates the invariant. Focus is a candidate violator if it is browser-local.
- **The machine is in-worker** (ADR-0051) — the round-trip budget is zero, so a design that wants "the browser asks Mentaculus who should get this event" pays nothing; conversely, a design that keeps routing browser-local pays nothing for keeping it there.
- **The hard constraint: the browser cannot observe handled-ness.** Events are one-way messages. By the time Mentaculus knows an event arrived, the browser has already routed it. Every routing decision must therefore be precomputable from the two routing predicates the browser holds: geometry and capture sets. True decline-driven bubbling — the DOM/iOS responder chain, where an unhandled event climbs to ancestors — is impossible at this boundary; "the handler chain" can only be a static walk over capture sets.

The Oberon precedent (the system's deepest GUI influence) contributes three mechanisms worth separating, because only some translate: targeted delivery _with a grab_ (the frame under the pointer owns the whole gesture stream until release — the ancestor of ADR-0010's two tiers); _broadcast_ (operation messages enumerated over the display tree, every frame's handler invoked, frames self-selecting — and reacting to events that are not "theirs", a text frame deselecting on another frame's `SelectMsg`); and keyboard delivery to the caret/focus viewer. Oberon has no bubbling at all. Broadcast is not available here — ADR-0010's events are addressed to a section id — and its use cases (select/deselect coordination) are served better by Mentaculus's shared store: selection is database state, every affected view re-runs, the reconciler emits the deltas.

## Decision

### 1. Event kinds: the `ui.event` enum family; kind idents are the capture keys, delivered events are payload boxes over the same idents

Event kinds are glossary entities under a `ui.event` enum-type schema (the `ord.ordering` pattern, extended over `db.type`), so `type.check(ui.event, v)` accepts any event value and receiver heads type-member-match: `ui.event.click(ev)::` catches clicks, `ui.event(ev)::` catches any event. The kind's ident is overloaded by arity (the `ord.lt` precedent): the **0-item case box** (`ui.event.click()`) is the capture-set member — the routing filter — and the **delivered value** is the same head with payload slots (`ui.event.click(point)`), the point in the target section's local coordinates (ADR-0010). The addressing envelope (which section was hit) stays runtime-side: the runtime emitted the section ids and owns the mapping back to view invocations; the in-language delivery is the event box alone. If a future gesture needs per-section disambiguation inside one view's subtree, its value gains a slot — additive, not a redesign.

The vocabulary, minimal per the cases-join-when-a-gesture-needs-them discipline (ADR-0016's rule applied to protocols):

| Kind (0-item form)      | Delivered value                     | Tier / routing source                                                                                                                                                 |
| ----------------------- | ----------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ui.event.pointer.down` | `ui.event.pointer.down(point)`      | raw; hit-tested                                                                                                                                                       |
| `ui.event.pointer.up`   | `ui.event.pointer.up(point)`        | raw; the grabber, else hit-tested                                                                                                                                     |
| `ui.event.click`        | `ui.event.click(point)`             | semantic (pure-local); press+release, one section                                                                                                                     |
| `ui.event.key`          | `ui.event.key(text, mods)`          | raw; the focused section                                                                                                                                              |
| `ui.event.focus.gained` | `ui.event.focus.gained()`           | focus change; the section gaining focus                                                                                                                               |
| `ui.event.focus.lost`   | `ui.event.focus.lost()`             | focus change; the section losing focus                                                                                                                                |
| `ui.event.moved`        | `ui.event.moved(position)`          | semantic; pure-local move gesture commit — vocabulary pinned, gesture machinery deferred                                                                              |
| `ui.event.resized`      | `ui.event.resized(position, size)`  | semantic; resize gesture commit — landed (ADR-0074; the payload amended from the pinned bare `size`: a top- or left-edge resize moves the frame as well as sizing it) |
| `ui.event.scrolled`     | `ui.event.scrolled(delta)`          | semantic; scroll gesture commit — deferred                                                                                                                            |
| `ui.event.selected`     | `ui.event.selected(top_left, size)` | semantic; select gesture commit — deferred                                                                                                                            |

`point`/`position`/`delta`/`top_left` are `ui.position` values, `size` is `ui.size`, `text` is the key-name string under the browser's key-name convention (the W3C `KeyboardEvent.key` spelling — `"a"`, `"escape"`, `"arrow_left"`, …), and `mods` is a set of modifier idents: `ui.event.mod.shift`, `ui.event.mod.control`, `ui.event.mod.alt`, `ui.event.mod.meta`. One wildcard joins the family for encoding purposes only: `ui.event.any()` — a capture set containing it receives _every_ kind; it is a filter, never a delivered value (no event carries its head).

`hover`/`pointer.move` without a pressed button deliberately does not exist yet: no landed gesture consumes cursor tracking, and cursor styling is 7.7 polish. `ui.event.pointer.move` joins when the first view-mediated gesture (7.5's text editing) needs it.

### 2. Encoding: `ui.capture(kinds)` — a one-slot box over a set of kind boxes

The capture set is a `ui.capture` value: one slot holding a set (brace collection, key-only members) of 0-item kind boxes — `{ui.event.click(), ui.event.key()}`. Set keys are box literals compared by entity identity (ADR-0004), so the set _is_ the routing predicate, literally. It rides the element tree as a prop: `ui.section.capture() => ui.capture({...})`, joining `ui.section.position`/`size`/`theme` as a property attr (`db.attr.type(ui.capture())`, cardinality one). A section with no capture prop captures nothing — today's default, unchanged — and the scene root may capture like any section.

### 3. Routing: strict capture-or-nothing, with the grab

The browser routes pointer events by a single topmost-first scan of the section tree in painter's order (reverse paint order): the event is addressed to the first section that **(a)** contains the point — honoring the same clip a paint would, so a point outside an ancestor's bounds never enters its subtree — and **(b)** captures the kind, directly or via `ui.event.any()`. If no section qualifies, the event vanishes: undelivered is a normal outcome, not an error. This is _transparent_ routing — a section that does not capture a kind is invisible to it, and events pass through it to what is beneath; there is no propagation to ancestors, no climb on decline (decline is unobservable anyway — decision constraint above). The consequences are deliberate:

- **Group behaviors are free**: a card that captures `ui.event.click()` receives clicks anywhere on it — including over its non-capturing children — because transparent children pass through to the nearest capturing ancestor-bounded section. Only a leaf that must both react _and_ inform its group forwards explicitly (its handler re-sends), which is the language's existing delegation mechanic spelled by hand.
- **Overlays must capture what they block**: a modal overlay that captures nothing leaks clicks to the content beneath. Blocking is spelled by capturing `ui.event.any()` (or the specific kinds to block) — the wildcard is the overlay's tool, not a separate shielding concept. The alternative (non-capturing sections shield by containment, with climb) needs a stop-the-climb marker wearing a different name, plus a second routing predicate; transparency keeps capture set the _only_ routing predicate, which is what ADR-0010's own wording — "the kinds of events the section will receive" — already implies.

The **grab** (Oberon's frame-owned tracking, and the assumption under ADR-0010's two gesture tiers): a delivered `pointer.down` grants the winning section the pointer stream through the matching release. Mid-gesture `pointer.up` is addressed to the grabber without re-hit-testing; a future view-mediated tier's coalesced moves will be likewise. A **click commits iff the release lands inside the grabbing section** — down and up in one section, no movement threshold (a drag that leaves and returns is still a click; drag semantics belong to the gesture machinery, deferred with the semantic commits). Grab state is gesture state, not display state: it lives between the down and its release, never enters the reproducible cache, and deleting the grabbed section drops the grab silently.

### 4. Keyboard focus: focus is display state — a `SetFocus(section | nil)` message, the `SetTheme` mechanic

The browser never moves focus on its own account. Focus changes are Mentaculus's decision, spelled in-language: **click-to-focus is a policy, not a routing rule** — the `pointer.down` delivery prompts the environment's handler to send `SetFocus` with the hit section, exactly as any other state change is chosen by a handler. `Message::SetFocus(section | nil)` joins the message vocabulary (the id-less `SetTheme` precedent): the last `SetFocus` in the log _is_ the focus, so the reproducible-cache invariant holds — a fresh compositor replays to the same focus. Key events address the focused section iff it captures `ui.event.key()` or `ui.event.any()`; otherwise they are dropped — no climb, no fallback to the root. Applying a `SetFocus` that changes focus delivers `ui.event.focus.lost` to the previous and `ui.event.focus.gained` to the new section, capture-gated like every event: one ingress, the same routing scan's vocabulary, deterministic consequences of the log. Deleting the focused section clears focus — a consequence of applying the log's `DeleteSection`, and it delivers nothing (the target is gone; `focus.lost` to a deleted section has no receiver).

### 5. Delivery: events enter the machine as ordinary `use` sends at the environment boundary

Delivery is the effect channel — `use(ui.event.click(pt))` performed by the environment's runtime when an event message arrives — so everything already decided about receivers applies unchanged: innermost-first consultation, head-match commitment, type-member matching over the enum, delegation by re-`use`, dynamic extent, cancellation at the send boundary, and ADR-0018's deterministic-`provide` testing pattern. Head binding falls out of ADR-0034's rules without new machinery, worth stating since it shapes handler ergonomics: a **case head is an ordinary unifying head** — `ui.event.click(pt)::` binds the payload slots pairwise (the case entity carries no schema witness), so the point binds directly; the **enum head family-matches** — `ui.event(ev)::` catches any event with the whole event value in its single slot — and `ui.event.any` never arrives to be caught. **No event head is engine-reserved and there is no base event handler**: unlike the command vocabulary (ADR-0049), events imply no approval flow and stamp no transaction — an event carries no authority of its own; any state change it causes is the handling view's own choice of command, approved through the standing flow. The runtime establishes the receiving context (which provide catches which section's events) around the view invocation — the wiring that makes a rendered view's handler live across deliveries is the **interactive-morphs follow-up** (7.4's unblock target), not this record; until it lands, the harness delivers against explicitly established provides, which is also exactly the test surface. An event delivered where no receiver matches bubbles to the root marker (`db.error.unhandled`) like any unmatched use — for a boundary that only delivers what a view's runtime context asked for, that loud failure is the correct contract, not a silent drop.

## Consequences

**Easier:**

- Routing is one deterministic scan computable from the message log; the compositor needs no vocabulary knowledge beyond one reserved filter member (`ui.event.any`).
- Focus policy is ordinary in-language code — testable by the deterministic-provide pattern, revisable per view, and already covered by the command flow's accountability when it drives state changes.
- The vocabulary is glossary data: new kinds are additive entries, and receiver heads track them by type-member matching with no engine change.
- The harness can land the whole surface — capture props through the emitter/reconciler, the routing scan, the grab, focus — without any interpreter change; delivery rides the landed `use` machinery untouched.

**Harder:**

- Leaf-reacts-and-informs-group patterns forward explicitly; transparency makes the author spell what a bubbling model would infer. If real views accumulate this boilerplate, the refinement is precomputed static climb (address the first capturing ancestor of the deepest containing section) — a routing-rule change, not a vocabulary change; the reopen trigger.
- Overlay authors must remember to capture; a silent overlay leaks. The demo vocabulary should model the idiom once the first overlay exists.
- The gesture machinery for the semantic commits (initiation regions for move/resize/select, scroll axes) is still unbuilt — the vocabulary is pinned so it lands without reshaping events, but interactive move/resize waits for it.

**Follow-up work this creates:**

- The interactive-morphs loop: the runtime's receiver context around view invocations, the event → handler → re-render → delta wiring (7.4's stated unblock target).
- 7.5's text-editing gesture rides this record directly: focus decides where `key` streams, and the view-mediated tier's coalescing rule joins there.
- Gesture machinery for `moved`/`resized`/`scrolled`/`selected` commits (pure-local tier execution).
- Real-browser conformance: the event direction's wire serialization (structured clone over the MessagePort, ADR-0051) binds these Rust shapes as-is.
