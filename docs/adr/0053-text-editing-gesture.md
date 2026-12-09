# ADR-0053: The text-editing gesture — the stream, the coalescing rule, and no provisional edits

- **Status**: Accepted
- **Date**: 2026-11-19

## Context

ADR-0010 named text editing the canonical **view-mediated** gesture — the browser streams coalesced raw events to the owning view mid-gesture, because the view must react while the gesture runs (wrapping re-flows, live structured-text edits) — and deferred its detail: which raw events stream, their coalescing rule, and how the view's provisional edits reconcile with authoritative renders (DESIGN.md row #38; wave 4 item 7.5). ADR-0052 has since landed everything the gesture stands on — the `ui.event` vocabulary (kind idents as capture keys, payload boxes as delivered values), `ui.capture` sets on the `ui.section.capture` prop, strict capture-or-nothing routing with the pointer grab, keyboard focus as the `SetFocus` display-state message, and delivery as ordinary `use` sends at the environment boundary — and pinned two forward pointers: the view-mediated tier's coalescing rule "joins" this record, and `ui.event.pointer.move` joins when the first view-mediated gesture needs it.

The landed constraints shape the decision more than text editing's own needs do:

- **The browser holds only display state** — a reproducible cache of the message log (ADR-0010 decision 1). A browser-side edit buffer — characters the browser has inserted but Mentaculus has not acknowledged — is state the log does not derive. The invariant admits only two kinds of browser-local state, both already precedented: _gesture state_ that lives between events and never enters the log (the grab), and _time state_ that no log could reproduce anyway.
- **The machine is in-worker** (ADR-0051) — the round-trip budget is zero. A keystroke's echo latency is one handler run plus one reconciler delta: microseconds. The classic reason for provisional echo — masking round-trip latency — does not exist on this deployment.
- **Events are one-way `use` sends** (ADR-0052 decision 5) — the browser cannot observe handled-ness, and every visible character the browser fabricated itself is overwritten by the next authoritative render by construction. Echoing text the scene does not yet contain buys nothing: the authoritative render that replaces it is already in flight.
- **All state change is commands** (ADR-0049) — a text edit is a database edit; the handler's own `db.transact` carries it, with the standing approval flow, command stamp, and transaction log. The gesture adds no authority and no write path.

The classic-Mac precedent is worth separating here, because this system's GUI DNA comes from it: the TextEdit manager (TERec) lived in the _application_, not the OS — keystrokes buffered in the event queue while the app was busy, and text appeared when the app got to them. Echo lagged with the app, and no one held it against the Mac. Oberon's caret was likewise viewer state: the caret marked where typing goes, the viewer drew it, and the text was always the viewer's own model. Neither system asked the window layer to hold a shadow copy of the text.

## Decision

### 1. No provisional edits: the browser performs none, and echoes no text

Every visible character arrives through the machine: raw key event → routed `use` send → the view's handler → the handler's command → re-render → reconciler deltas → authoritative paint. The browser never inserts, deletes, or renders a character on its own account. The open question's third clause — how provisional edits reconcile with authoritative renders — therefore **dissolves**: there are no provisional edits to reconcile; the authoritative render is the only text. The backlog of typed-but-undelivered keys is invisible (classic-Mac latency), and under load the text simply appears when the machine drains.

What remains browser-local is exactly the two admitted kinds of state, and nothing more:

- **The queued event backlog** — routed events awaiting delivery — is _gesture state_ (the grab's precedent): it lives between input and delivery, never enters the reproducible cache, and a fresh compositor replays to the same display, not the same backlog.
- **The caret's blink phase** — _time state_: the protocol says the real browser blinks the caret at its own cadence; the phase is the browser's clock, not the log's, and the harness (deterministic, clockless) pins the visible phase. Nothing else about the caret is browser-local — see decision 4.

This decision is scoped to _text_. A future gesture whose mid-gesture feedback cannot wait one handler run (the other named view-mediated case, drag-into-snap-preview) may yet need browser-local provisional feedback — that decision is its own, and this record neither grants nor forecloses it. The reopen trigger is concrete: a gesture where handler-run latency measurably harms the interaction.

### 2. The stream: `key` is the whole editing stream; `pointer.move` joins; `text` joins as vocabulary

- **`ui.event.key(text, mods)`** (ADR-0052, unchanged) carries the entire editing stream. Printable keys insert their key text (the W3C `KeyboardEvent.key` spelling is already the convention, so shift arrives as `"A"`); `"backspace"`, `"delete"`, `"arrow_left"`/`"arrow_right"`/`"arrow_up"`/`"arrow_down"`, `"home"`, `"end"`, `"escape"`, … are the editing keys; OS auto-repeat produces real repeated events (each is a semantic repeat — N repeats are N moves, never one "move by N"); command chords (`"z"` + `ui.event.mod.meta()`, `"c"` + control) are whatever the handler's policy says — real undo is T5.3's, and the gesture grants it nothing.
- **`ui.event.pointer.move(point)` joins the enum family** — ADR-0052's named deferral, claimed. The 0-item case box is the capture-set member; the delivered value carries the point in the _grabber's_ local coordinates (amended by [ADR-0111](0111-delivered-event-coordinate-space.md): the grabber is still addressed, the space it reads is the owning frame's frame-local coordinates). Routing: under a grab, moves are addressed to the grabber without re-hit-testing (the grab owns the stream — ADR-0052 decision 3's stated future) and are **capture-gated on the grabber** — a plain button that never asked for moves is not flooded with them (and their unmatched sends would bubble `db.error.unhandled`); without a grab, moves drop — hover tracking stays deferred with cursor styling (7.7), and the capture member's non-grab reading joins when hover does.
- **`ui.event.text(string)` joins as vocabulary, machinery deferred** — the `moved`/`resized`/`scrolled`/`selected` precedent of pinning the enum closed before the machinery exists. On the web, text can arrive as text rather than as keys: IME composition commits and paste deliver content the key stream cannot spell (a CJK composition commit has no `KeyboardEvent.key`). When the first real browser binding needs them, those deliveries arrive as `ui.event.text(content)` — one kind for text-that-arrives-as-text, distinguishable from insertion-by-key by its head, and joinable per-arity later if a paste-vs-composition distinction ever earns slots. Until then no compositor produces it and no handler receives it.

The reference editing field's capture set falls straight out: `{ui.event.pointer.down(), ui.event.pointer.move(), ui.event.click(), ui.event.key()}` — `pointer.down` for the press that places the selection anchor and prompts the click-to-focus policy, `pointer.move` for the drag extending the selection under the grab, `click` for caret placement on release, `key` for the edits. Focus events (`focus.gained`/`focus.lost`) arrive to a capturing field too — the reference field ignores them (the caret rides the focus gate directly), which is the catch-all clause's job, not the capture set's.

### 3. The coalescing rule: moves collapse in place; keys never coalesce

Coalescing is queue semantics in the compositor, applied between routing and delivery — the stream-level sense ADR-0010's tier table means:

- **`pointer.move` collapses within the trailing run.** A newly routed move replaces the queue's last event iff that event is itself an undelivered move to the same section; once a key intervenes, the older move is order-locked (the key happened after it — dropping or jumping it would reorder the gesture), and the new move appends. Moves are absolute values, so within a run of moves every older one is redundant; this is the classic mouse-move coalescing, made deterministic.
- **`key` never coalesces and never reorders.** Order is content — dropping or merging keystrokes corrupts the buffer, and repeated keys are semantic. The queue is order-preserving; a busy machine replays the backlog in full when it drains.
- **Drain cadence is runtime scheduling, not protocol.** When the environment drains `take_events` into `use` sends — per event, per batch, per idle — is the runtime's performance choice. Per-event delivery is the reference shape; nothing in the protocol batches.
- **Transaction granularity is handler policy.** A write per keystroke is the honest default (the log is append-cheap — ADR-0050), and the reference editor's handlers do exactly that; note a cardinality-one state update rides ADR-0009's explicit retraction — its retract-and-assert pair — so "per keystroke" counts the handler's writes, not the protocol's sends. A handler that prefers burst-coalesced commits implements its own batching over the same per-event stream. Undo grouping — which keystrokes one undo step swallows — is T5.3's, and this record deliberately does not pin it.

### 4. The caret: a protocol prop the compositor paints and blinks

The caret is **display state that rides the element tree**, named by a prop and painted by the compositor:

- **`ui.caret(position, height)`** — a value: the bar's top-left in the section's local coordinates and its height in logical pixels. Width is protocol-pinned at 1 logical pixel; color is the theme's foreground slot, resolved at draw time (ADR-0002's mechanic). The `ui.capture`/`ui.section.capture` shape: a small value entity beside the property attr that carries it.
- **`ui.section.caret() => ui.caret(...)`** — the prop (cardinality one; absent = no caret), decoded by the emitter and reconciler like `ui.section.capture`, so a caret move re-emits the section through the ordinary delta path. Caret _position_ is scene state: the view computes it from its own selection math over the published metrics — which grapheme a click lands on, where an insert leaves the caret — because only the view knows its own layout.
- **The compositor paints the focused section's caret**: focus (the `SetFocus` display state) gates visibility; the prop places the bar. Unfocused sections' carets paint nothing — the gate is the whole "is this field editing" signal, so a view emits the prop unconditionally and stays out of the focus bookkeeping. The bar paints immediately after the section's own draw ops, before its child sections (it is section-local annotation, not scene content; it is not a section, captures nothing, and is invisible to hit-testing). The real browser blinks it; the harness paints the visible phase (deterministic — decision 1's time-state carve-out).

The rejected alternative is recorded because it was close: the view drawing the caret itself as a 1-px `ui.rect`. That shape makes blinking impossible without flooding the log — blink is re-render, and re-render is delta traffic, per section per half-second. Only a protocol-level marker lets the compositor animate locally what the scene names statically. The same reasoning puts caret _shape_ (block vs. bar) out of the view's hands for now: the bar is the protocol pin, and a block-caret aesthetic would arrive as a per-arity extension of `ui.caret` (ADR-0036's additive path), not a view-side rect.

### 5. What the gesture does not decide

- **The value being edited is the handler's business.** The gesture is value-agnostic: a plain-string field is the reference case; a structured-text (`db.doc`) editor is the same gesture with a fancier handler and view. No editing model, no text schema, no edit-script vocabulary.
- **In-text selection is view state and scene content** — anchor and extent in the DB, the highlight a `ui.rect` the view draws under its text. The pure-local `selected` commit stays deferred for geometric/marquee selection; nothing inside a text field commits on release, because the field's state was already updated per move.
- **Shared caret/selection math waits for 8.7.** Round-to-nearest-caret over monospace cells is a few clauses (the reference editor ships them); the general helpers — index-from-point and point-from-index over the wrap rule — are the measurement/wrap primitives' (8.7's) and stay unbuilt here.
- **IME, paste, and clipboard are `ui.event.text`'s machinery** (decision 2), deferred with it.

## Consequences

**Easier:**

- The editing loop is the event loop ADR-0052 already landed: no new delivery machinery, no reserved heads, no new message category — the gesture lands as vocabulary (`pointer.move`, `text`, `ui.caret`, `ui.section.caret`), one compositor ingress (`pointer_move` with the collapse rule), and the caret paint pass.
- The reproducible-cache invariant survives untouched: text enters the log only through authoritative renders; the two browser-local states (backlog, blink phase) ride the precedents the invariant already admits.
- The reference editor is provable end-to-end on the prototype — in-language handlers commanding a state entity through the standing flow, compositor events translated to `use` sends exactly as ADR-0052's test surface prescribed — which is also the first consumer of `pointer.move` and the caret prop.
- Authoring a text field is ordinary view code: a capture set, key/move/click handlers, a caret prop. No protocol knowledge beyond props and events.

**Harder:**

- Echo latency equals handler-run latency, by design: on a busy machine typed text appears late (classic-Mac latency), and the protocol offers no provisional echo to paper over it. If a real deployment ever finds this harms the interaction, the fix is browser-local provisional text — the shape ADR-0010's "provisional" wording anticipated — under decision 1's reopen trigger, not a quiet re-read.
- No browser-side editing means no free `contenteditable`-style behaviors: word-wise navigation, dead keys, and IME inter-reaction are all handler policy or deferred vocabulary. The retro scope wears this fine; a general-purpose text editor on this protocol will accumulate handler-library weight where a DOM host would lean on the browser.
- The caret's visibility gate couples two display states (focus ∧ prop) — a view that emits a caret prop on a field it never focuses shows nothing, which is correct but can read as a bug from the author's side. The reference editor's docs should model the idiom.

**Follow-up work this creates:**

- The interactive-morphs loop (still 7.4's named follow-up) — the runtime receiver context around view invocations — is the last seam between this record and a live field; the prototype proves the gesture against explicitly established provides, as before.
- `ui.event.text`'s machinery rides the first real browser binding (composition/paste ingress), per decision 2.
- Word/line navigation and caret math over the wrap rule wait for 8.7's measurement primitives; the reference editor's monospace clauses are the stopgap specimen.
- Undo grouping for text (which keystrokes one undo swallows) is T5.3's, now with a concrete workload to decide against.

## Amendment (2026-12-08, the frame caret hoist): the assembly lifts a frame's unique caret annotation

The Harder bullet's "can read as a bug" was one: focus targets **frames** (ADR-0054 decision 6 — the frame carries the subtree's capture union so keys route), and the compositor paints the focused section's own caret prop — so a view's caret, placed section-local deep in its tree, could never paint. Every editor shipped caret-less: the prop was in the log, the gate held on a focus no view-side section held. The input-presets workstream's first browser test of the `ui.input` presets ([ADR-0103](0103-input-presets.md)) surfaced it.

The fix has two halves. The assembly's, beside the capture union it already computes (`invoke_view`): when a view's tree carries **exactly one** `ui.section.caret` prop, the frame lifts it — the bar's position translated by that section's accumulated origin, frame-local — so focus-on-the-frame paints the field's bar at the walk's measured spot, the view staying out of the focus bookkeeping exactly as the entry documents. The compositor's: the bar now paints **after the focused section's subtree**, not between the section's draws and its children — the first hoist kept the old paint position and the view's chrome buried the bar (the input presets' background fill covers the band; a driver test whose black rows were coincidentally a buffer glyph's stem hid the regression for one commit). A caret over chrome is what a caret is: annotation on the composite. Leaf-section carets (the compositor unit tests, any future focus that names a section directly) are unaffected — a leaf has no subtree to paint after. Zero caret sections (read-only views) and several (the multi-input frames — `db.entity.editor`'s rows, whose focused-row caret needs display state the assembly does not have, [ADR-0101](0101-screenshot-setup.md)'s open display-state half) hoist nothing, the posture the editors shipped with. Driver tests pin the rule and the paint: the hoist (the entity editor's frame carries no caret; the value editor's carries the walk's), and the pixels over the chrome — the REPL's empty input, no glyph ink near the bar, every device row of the bar's columns black over the background fill (a test that fails under the old paint order, the honest check the glyph-coincidence probe replaced). Goldens unaffected: harness renders focus nothing, so the hoisted prop is inert in every blessed scene.

The multi-input frames this amendment deferred — "the entity editor's rows, whose focused-row caret needs display state the assembly does not have, [ADR-0101](0101-screenshot-setup.md)'s open display-state half" — are resolved by [ADR-0111](0111-delivered-event-coordinate-space.md) view-side: the focused row is the view's own declared param (database state), the render emits exactly one caret — the focused row's, via the `ui.input.focused()` params key — and this amendment's unique-caret hoist lifts it. No machinery display state joins; ADR-0101's open half narrows to focus/hover depiction proper, still on its own need. The hoist rule stands unchanged: unique lifts, zero-or-several do not — several is now an authoring failure the params key exists to prevent.
