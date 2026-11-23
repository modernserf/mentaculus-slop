# The Mentaculus Browser

## Purpose

The browser is Mentaculus's user interface layer: the part where values become visible and interactive. Its design is influenced by early GUI programming environments — Smalltalk, Oberon, Lisp machines — and carries a retrofantastical aesthetic. The interface is web-based; view code executes in the worker hosting the machine (decided by [ADR-0051](adr/0051-deployment-browser-hosted-core.md), which closed [ADR-0001](adr/0001-architecture-deferred.md)'s deferred deployment question). The display side is defined as a protocol — Mentaculus emits scene messages, the browser composites them — independent of that transport decision; see [ADR-0010](adr/0010-ui-protocol.md).

## Core Concepts

### Views

- A **view** is code that produces a user interface for values of a particular type.
- The instance form ([ADR-0054](adr/0054-view-runtime-morph-presentation.md)): a view entity implements `view.render` — the clause `[tree, morph]::`, pure (reads the checkout, performs nothing), invoked first-solution — and optionally `view.handle` (`[morph, event]::`, single-solution by construction), the clause the runtime delivers routed events to.
- The relationship between types and views is **many-to-many**.
- There are views for **primitive values** and for **schemas**.
- A standard **doc view** renders structured-text documents (values of the `text.*` block/inline vocabulary, [stdlib.md](stdlib.md) "Structured text", ADR-0035) into sections of styled `ui.text` spans — one section per block, the wrap rule breaking lines. The doc view ships (wave 4): `ui.doc.view(out, doc, width)` lays documents out as element trees — run-aware wrapping, the role-to-style table as glossary data (`ui.doc.style.*`), drawn link underlines and item bullets; its golden (`docs/screenshots/doc.bmp`) is the first metric-conformance probe.
- Views **handle events** sent from the UI.
- Views can **render UI primitives** (e.g., text, rectangle, line, image) or **compose other views**.

### Morphs

- A **morph** is a visible representation of a value.
- The instance model ([ADR-0054](adr/0054-view-runtime-morph-presentation.md)): a morph entity carries `morph.value`, `morph.view`, `morph.position`, `morph.size`, and `morph.parent` (cardinality one; stored geometry is stdlib `point()`/`size()`, converted by `ui.position.of`/`ui.size.of` at the frame) plus arbitrary extra-data attrs. The view runtime renders each presented morph into a machinery-made **frame section**; the view's tree is frame-local — content coordinates relative to the frame's top-left, clipped to `morph.size`. The frame carries the **union of its subtree's capture sets** (a decision-3 correction found by the browser shell): focus targets frames (decision 6), and keys route through the focused section's capture set — without the union every key dropped. Topmost-first routing is unaffected: the view's own sections win where they capture; the frame catches what leaks (the morph's empty areas).
- A morph has: a **value**, a **view** (compatible with the value's type), a **position**, and a **parent** — which may be a board, the screen, or another morph.
- A morph may contain **additional data**, which its view may access.

### Boards and Screen

- A **board** is a document entity: a large 2D space on which morphs are positioned — the workspace the viewport pans over, page-and-viewport style. Exactly one board is presented at a time (`screen.board`), and usually only part of it is visible. A board carries no stored geometry: its extent is derived as the bounding box over its morphs' `morph.position` + `morph.size` ([ADR-0055](adr/0055-board-plane-viewport-pan.md)), so it grows as its content does.
- The **screen** is the viewport: a boot-seeded singleton (`screen.root`) whose attrs are the viewport size (`screen.size`), the pan position (`screen.origin` — the board coordinate at the viewport's top-left), and the presented board (`screen.board`); the display driver renders it as the scene root ([ADR-0054](adr/0054-view-runtime-morph-presentation.md)).
- Morphs can be **repositioned, created, deleted**, and **moved from board to screen and back**. Screen-parented morphs are **viewport-fixed chrome** — they render at screen coordinates and survive pan and board switches (tool palettes, status bars).
- Cross-board presence in the UI is **representation through morphs**, never presentation of boards: a **board link** is a morph whose value is a board ref — clicking it navigates (re-points `screen.board`, resets `screen.origin`); an **embed** — a live sub-board rendering inside a morph — is the deferred morph-parented-morph machinery ([ADR-0055](adr/0055-board-plane-viewport-pan.md)). Authoring rule the demo pinned: a view that wants clicks must also capture `ui.event.pointer.down` — a click-only section loses its press to the board plane's pan capture (the plane grabs, the client pans), and the release-inside click commit addresses the grabber, so the click would never fire.
- Framing: the relationship is **page-and-viewport** — one big scrolling workspace, the viewport panning over it, like a web browser's page and viewport. Boards are never windows: presentation is single-board, permanently.

### UI Primitives

- A view renders **UI primitives** or composes other views; primitives are the only way pixels appear. The primitives are `ui.text`, `ui.line`, `ui.rect`, and `ui.image` (see the [glossary](glossary.mnt)).
- **Coordinate plane**: the origin is at the top-left; positions are given in logical pixels as float pairs (`ui.position`), so subpixel positioning within the logical grid is possible. One logical pixel — the smallest common border width of UI elements — is several device pixels across, giving the chunky resolution characteristic of the retro aesthetic; exact scaling factors are not yet fixed. Anchoring is top-left for text and images.
- **Stroke asymmetry**: line strokes are drawn _outset_ — a line from (0,0) to (10,0) with a 3px stroke fills (0,0) to (12,2) — while rect strokes are drawn _inset_ (border-box semantics, unlike SVG's centered strokes).
- **Styles are entities**: `ui.text.style`, `ui.line.style`, and `ui.rect.style` are referenced by id from the primitives and can be shared across elements, consistent with the database invariant that stored references use ids. Corner rounding on `ui.rect` is a style attribute, not a separate primitive.
- **Color and patterns**: a `color` is an RGBA value (`color.rgba(r, g, b, a)`), `color.transparent()`, or a symbolic theme slot (`color.background()`, `color.tint()`, `color.tone()`, `color.foreground()`) resolved against the current theme at draw time — so switching the global `color.theme` recolors every UI without rewriting style entities. A `pattern` is a 1-bit mask over a variable-size square grid of logical pixels (bytes-backed; classic Mac patterns are the 8×8 special case), usable as both stroke and fill pattern. Decided in [ADR-0002](adr/0002-color-and-patterns.md); see the [glossary](glossary.mnt) for the authoritative entries.
- **Composition**: primitives are drawn at absolute positions; `ui.section` nodes group and clip them (see below).

### Display protocol

Mentaculus is the **display server** and the browser is the **compositor** ([ADR-0010](adr/0010-ui-protocol.md)). Mentaculus emits messages; the browser executes them. Message categories:

- **Resource upload** — shared resources referenced by id: styles, images, theme, font metrics.
- **Structure** — section create/update/delete/reorder.
- **Render** — primitive draw operations within a section.
- **Events** — messages back to Mentaculus, addressed to a section id: a semantic commit or a coalesced raw stream.

The browser's state is a **reproducible cache of the message log**: replaying the messages produces exactly the display state. Anything the browser draws on its own account (gesture feedback) is **provisional** and overwritten by the next authoritative render message — Mentaculus's scene description is truth.

### `ui.section`

A **`ui.section`** is a protocol-level scene node: a **position** (`ui.position`), a **size** (`ui.size`), an ordered list of **children** (primitives and nested sections), a **capture set** (event kinds the section will receive), and an **id**. Children render relative to the section position and clip to the section size.

- **Z-order** is the painter's algorithm: children paint in list order; hit-testing walks topmost-first. No z-index attribute.
- **Ids and deltas**: the view runtime assigns stable section ids by tree position (a React-reconciler analogue); authors never hand-manage ids. A changed view re-emits its section subtree, so sections are the unit of independent re-render and damage tracking. The reconciler (`src/reconcile.rs`, 7.3) implements this: ids come from a monotonic never-reused counter (the root keeps its id; children match pairwise by index among their kind — sections among sections, primitives among primitives — and a pure permutation of a section's own props matches by props instead, emitting a reorder), and the delta messages are exactly what the tree-position correspondence licenses.
- **Sections vs. morphs**: sections are strictly lower-level. A view renders a morph into a section subtree; sections may exist without morphs; the protocol does not know what a morph is.

### Reference compositor (harness)

The browser side of the protocol exists as a reference implementation (wave 4 item 7.2): `src/render/` is a deterministic software compositor. It consumes the protocol messages (resource upload, structure, render — see `scene.rs`), keeps the reproducible message-log cache, and paints the section tree with the painter's algorithm into an RGBA framebuffer; `cargo run -- render-demo` renders a demo scene to a BMP. The event half (7.4) landed with it (ADR-0052): the compositor routes pointer events over the cached tree (hit-test, grab), tracks focus as the log's last `SetFocus`, and queues the delivered `Event`s — `pointer_down`/`pointer_up`/`key`/`take_events` — for the environment runtime to deliver in-language; the wire format is pinned (ADR-0051 decision 4). The view runtime's diff half — the reconciler (7.3) — landed as `src/reconcile.rs`: a `Reconciler` holds the previous emission's resolved tree, resolves each fresh element tree into a _shadow_, and appends only the delta messages to its log (wholesale node upserts, `ReorderChildren`/`DeleteSection`, op-list replacement, in-place resource re-uploads, `SetTheme`); a fresh reconciler's first emission is exactly the static emitter's full log (`src/emit.rs`, whose walk it shares), and the delta tests pin the equivalence criterion — first emission plus deltas paints bit-identically to a fresh full emission, with zero compositor warnings.

The harness pins, provisionally, the rasterization details the protocol leaves open — the real browser conforms to these and the golden tests (7.6, landed) enforce them:

- **Pixel-center sampling**: a device pixel is painted iff its logical-pixel center lies inside the shape; half-open intervals throughout, no antialiasing. The scale (device pixels per logical pixel) is a parameter of paint.
- **Line stroke = swept pen (outset)**: the stroke of width `w` is the union of `w`×`w` squares whose top-left corners travel from `from` to `to`. This makes the `ui.line` worked example exact — (0,0)→(10,0) at 3px fills (0,0)–(12,2) reading those corners as the _inclusive_ last-pixel indices (device rect [0,13)×[0,3) at 1:1).
- **Rect stroke = inset border-box**; corner rounding shrinks the inner radius by the stroke width. **Patterns** sample the 1-bit mask at the drawing operation's section-local logical pixel grid (packing: row-major, rows padded to whole bytes, MSB-first — the classic Mac convention for 8×8). **Text and images** snap their origins to the nearest device pixel. **Colors** resolve theme slots at draw time (ADR-0002) and composite source-over with rounded 8-bit arithmetic.
- **One module for layout and painting**: the published metrics and the greedy wrap rule live beside the rasterizer (`font.rs`), so view-side measurement and painting cannot drift within the harness. The bundled typeface is a public-domain 8×8 bitmap font; `ui.style.font_size` selects an integer zoom of its cell.
- **The demo scene is a glossary view**: the `demo.scene` clause's solution is the element tree — `ui.section(props, children)` values (ADR-0036 per-arity shapes) whose props maps are keyed by the property attrs (`ui.section.position() => ui.position(...)`), with shared resources (styles, pattern, theme, image) staying entities referenced by ref. The display-server seam (`src/emit.rs`) walks the tree to protocol messages: element values are anonymous, so the emitter assigns opaque sequential protocol ids in walk order — the reconciler's tree-position rule, of which this is the static half (7.3 adds diffing). One authoring constraint: within a section, primitives precede child sections (the harness paints a section's draws before its child sections). The `test.screenshot(scene, file_path)` manifest clauses name the goldens; a drift test byte-compares the tracked `docs/screenshots/demo.bmp` (scale 2), failures write the actual bytes to `target/screenshots/`, and `render-demo --bless` re-blesses. The manifest solves through the ordinary dispatch path — the first consumer of ADR-0048's ordered multi-clause search outside the interpreter suite.
- **The metric-conformance goldens (7.6)**: `src/render/golden.rs` is the fixture mechanism — harness-side scenes whose every position is computed by the published functions (`metrics_for`/`measure`/`wrap`: the view-code stance, so a golden tests exactly the claim view code relies on; the in-language re-expression of measurement remains 8.7's). Four fixtures, one contract facet each: the wrap rule (greedy boundaries, lines stacked at `cell_height`, measured-width boxes and underlines hugging — a blank-but-measured `é` grapheme riding the text), the metrics resource (one string at font sizes 8/12/16/24/3, boxes exactly `measure × cell_height`, baseline lines at `y + ascent` — `cell_scale`'s rounding and minimum carrying bytes), the measured exact-fit boundary (the same word in boxes one cell wider, exactly measured, and one cell short), and origin snapping (text and image at fractional positions; a half-pixel pair lands a device pixel apart at 1:1 and collapses at 2:1). Byte goldens pin **1:1** (the human-review form) and **2:1** (the manifest suite's scale) under `docs/screenshots/metrics-*.bmp`, same churn discipline (`render-demo --bless` blesses both suites); every other scale is pinned programmatically — painted text must equal the published cell rendering exactly (glyph bits × `cell_scale` × the snap, restated independently of the rasterizer's text path), ink never escapes the measured rect, and the integer-aligned fixtures paint at scale k as the exact k× expansion of scale 1 (k = 2..4; the snap fixture is the marked exception — snapping is per-scale by contract).

### Text measurement and layout

Text measurement is a **protocol-published shared resource**: Mentaculus uploads font metrics for the small fixed font set, and view code measures text against them locally. The wrap rule — greedy, break on spaces — is part of the protocol contract, so view-computed layout matches browser painting deterministically.

Layout is **absolute, computed in view code**; conveniences (stack/row/pack helpers) are view-side library functions, not protocol features. Re-layout on resize happens only on gesture commit — repaint on release, classic-Mac style. No mid-gesture re-layout.

### Gestures and events

Gestures come in two tiers ([ADR-0010](adr/0010-ui-protocol.md)):

- **Pure-local** — move, resize, scroll, select, drag outline: executed entirely in the browser; one semantic event commits on release. The first is landed: the pan gesture (7.15, [ADR-0055](adr/0055-board-plane-viewport-pan.md)) — wheel or drag-on-empty-board pans provisionally (a paint-time-only offset the hit-test ignores), and one `ui.event.scrolled(origin)` commit lands on settle/release, routed grabber-first else capture-gated, driver-handled through `pan_screen`.
- **View-mediated** — text editing, drag-into-snap-preview: the browser streams coalesced raw events to the owning view mid-gesture.

Rule of thumb: geometric-only response ⇒ pure-local; the view must react mid-gesture ⇒ view-mediated. Local feedback in either tier is provisional (see the Display protocol invariant above).

### Events (ADR-0052)

The event vocabulary, encoding, routing, and focus model are decided ([ADR-0052](adr/0052-capture-set-event-vocabulary.md), closing the last sub-question of the event protocol above):

- **Event kinds** — the `ui.event` enum family: `pointer.down`/`pointer.up`, `click`, `key`, `focus.gained`/`focus.lost`, and the pure-local gesture commits `moved`/`resized`/`scrolled`/`selected` (vocabulary pinned; gesture machinery follow-up). A kind's ident is overloaded by arity: the 0-item case box is the capture-set member, the delivered value carries the payload slots (points in the target section's local coordinates).
- **Capture sets** — `ui.capture(kinds)`, a set of kind boxes riding the `ui.section.capture` prop; the set _is_ the section's routing predicate. Absent = captures nothing; `ui.event.any()` is the wildcard (never delivered).
- **Routing** — strict capture-or-nothing: the browser scans topmost-first (reverse paint order, honoring the paint clip); the first section containing the point whose capture set names the kind is addressed; no propagation — a non-capturing section is event-transparent, and overlay-style blocking is spelled by capturing `ui.event.any()`. Undelivered is a normal outcome. A delivered `pointer.down` grants the winner the pointer stream through the matching release (the grab); a click commits iff the release lands inside the grabbing section.
- **Keyboard focus** — focus is display state: a `SetFocus(section | nil)` message (the `SetTheme` mechanic), so the last SetFocus in the log _is_ the focus and the reproducible-cache invariant holds. Click-to-focus is an in-language policy (the `pointer.down` delivery prompts the handler's own `SetFocus`), never a browser rule. Keys address the focused section iff it captures `ui.event.key`; otherwise they drop. Focus changes deliver `focus.lost`/`focus.gained` to the affected sections, capture-gated like every event.
- **Delivery** — routed events enter the machine as ordinary `use` sends at the environment boundary: handled by the standing receiver rules (case heads unify payload slots; the enum head catches any event whole), no reserved heads, no transaction implied — an event carries no authority of its own; any state change is the handler's own choice of command (ADR-0049's flow).

### Text editing (ADR-0053)

The first view-mediated gesture, landed on ADR-0052's machinery. The reference field is glossary code (`demo.editor.*`): a morph (the buffer as `morph.value`; caret, anchor, and cell width as extra data — the ADR-0054 fold-in), a `view.render` clause emitting the selection rect, the buffer text, and the caret prop, and a `view.handle` clause dispatching key/move/press events through the standing command flow — the press sending `ui.focus(morph)`, the click-to-focus policy (ADR-0054 decision 6) — proven end to end by the drift test that drives the compositor and the machine together and by the driver tests that route through `src/runtime.rs`.

- **No provisional edits** — the browser performs no edit of its own and echoes no text: raw key → routed `use` send → handler → command → re-render → deltas. The machine is in-worker (ADR-0051), so echo buys nothing, and a browser-side buffer would violate the reproducible-cache invariant. The open question's "how do provisional edits reconcile" dissolves: there are none; the authoritative render is the only text. Typed-but-undelivered keys are invisible until the machine drains (classic-Mac latency). The only browser-local states are the queued event backlog (gesture state, like the grab) and the caret's blink phase (time, never in the log).
- **The stream** — `ui.event.key` is the whole editing stream: printable keys insert their key text (the W3C spelling, so shift arrives as `"A"`), `"backspace"`/`"delete"`/arrows are editing keys, auto-repeat is real repeated events, chords are handler policy (real undo is T5.3's). `ui.event.pointer.move` joins for the drag-extends-selection: addressed to the grabber without re-hit-testing, capture-gated on the grabber (a plain button never asked for moves), dropped without a grab — hover stays deferred (7.7). `ui.event.text(string)` is pinned as vocabulary for IME composition commits and paste — text that arrives as text — with machinery deferred until a real browser binding needs it.
- **Coalescing** — a newly routed move replaces the queue's last event iff that is itself an undelivered move to the same section (moves are absolute; older ones in a run are redundant); once a key intervenes the older move is order-locked and the new move appends. Keys never coalesce or reorder. Drain cadence and transaction granularity are runtime/handler policy.
- **The caret** — `ui.caret(position, height)` on the `ui.section.caret` prop: the compositor paints the focused section's bar (1 logical pixel, theme foreground) and blinks it; position is scene state the view computes over the published metrics, visibility gated on focus, blink phase browser-local. The caret is annotation, not a section: it captures nothing and hit-testing never sees it.
- **The reference field's capture set** is `{pointer.down, pointer.move, key}` — the press places the caret and starts the drag anchor (and prompts the runtime's click-to-focus), the moves extend the selection, the keys edit. The field does not capture `click`: the press already placed the caret, so a post-drag release commit must not collapse the selection; the release inside the grab and the focus pairs arrive to the catch-all clause and change nothing.

## Invariants

- A morph's view is always type-compatible with its value.
- Views and morphs describe UI; any resulting state change flows back through commands and the database — the browser layer itself holds no independent mutable state.
- A morph has exactly one parent (board, screen, or morph) at a time.
- Boards carry no stored geometry: a board's extent is derived from its morphs, and the viewport's pan (`screen.origin`, database state, clamped at commit) is the only stored navigation state (ADR-0055).
- The browser holds only display state — a reproducible cache of the messages Mentaculus has sent.
- Local feedback is provisional and always overwritten by the next authoritative render; Mentaculus's scene description is truth.
- Browser rasterization and hit-testing conform to the published text metrics and wrap contract ([ADR-0010](adr/0010-ui-protocol.md)).
- Every section is owned by a view invocation or by the display driver's machinery (the screen root and the morph frames, [ADR-0054](adr/0054-view-runtime-morph-presentation.md)); every displayed morph is presented through at least one section.

## Open Questions

- **View runtime / morph presentation**: resolved ([ADR-0054](adr/0054-view-runtime-morph-presentation.md)) — the interactive-morphs follow-up (ADR-0052 decision 5): the screen/board/morph schemas, view entities with the `view.render`/`view.handle` clause attrs, machinery-made frames, render once per quiescent batch with reconciler diffing, the section-id→morph delivery mapping (one provide extent per event over the stored handle clause), `ui.focus`/`ui.unfocus` display sends, per-morph failure containment. Implemented in WORKPLAN T7 7.12; the browser shell that renders it is T7 7.13.
- **View execution model**: resolved ([ADR-0051](adr/0051-deployment-browser-hosted-core.md)): view code executes in the SharedWorker hosting the machine — the round-trip budget is zero; the wire is the MessagePort (structured clone). (DESIGN.md row #11.)
- **Event protocol**: resolved — routing and gesture policy in [ADR-0010](adr/0010-ui-protocol.md); the remaining sub-question (capture-set vocabulary, keyboard focus) closed by [ADR-0052](adr/0052-capture-set-event-vocabulary.md). (DESIGN.md row #12.)
- **Coordinate systems**: largely resolved by [ADR-0010](adr/0010-ui-protocol.md): each message is in the target section's local coordinates; the browser resolves the nested transform chain; screen/board motion is browser-local until commit. Residual: exact representation of section size/clip when nested sections exceed their parents (clip-composition detail). (DESIGN.md row #13.)
- **Aesthetic**: how the retrofantastical theme manifests in the rendering primitives — see **UI Primitives** above and the corresponding glossary entries (`ui.text`, `ui.line`, `ui.rect`, `ui.image`).
- **Text style flags**: is the "style" part of `ui.text.style` (bold, italic, ...) a set of cardinality-many flag attrs, an enum attr, or a bitmask?
- **Dash-style**: `ui.style.stroke_pattern` is now a decided bitmask `pattern()` (see ADR-0002) — a halftone/pen concept, not dash lengths. The remaining question is whether a separate dash-length mechanism is needed at all.
- **Current theme selection**: how the active `color.theme` is chosen globally (root setting? per-board? a command?) so symbolic slot selectors resolve at draw time. See ADR-0002. The harness carries the current theme as a `SetTheme` message that replaces it wholesale.
- **Image representation**: what encoding does `image` use (PNG? raw bytes plus separate metadata?), and how do views supply image data? The harness carries a provisional raw RGBA8-plus-dimensions resource (DESIGN.md row #26).
- **Style identity and lifecycle**: how style entities are created and edited — presumably via commands/transactions like all state — and whether views share a style registry.
- **Golden test for metric conformance**: resolved (7.6) — the fixture mechanism is `src/render/golden.rs`: scenes laid out harness-side by the published functions (`metrics_for`/`measure`/`wrap`, the view-code stance), four fixtures pinning wrap / rounding / exact-fit / snapping; byte goldens at 1:1 and 2:1 (`docs/screenshots/metrics-*.bmp`, `render-demo --bless` churn discipline, failures writing actuals to `target/screenshots/`), every other scale by programmatic exact-rendering and k×-expansion assertions. (DESIGN.md row #36; see the reference compositor subsection above.)
- **Z escape hatch**: whether a float-above-siblings z escape hatch is ever needed. Expected answer: no — the drag ghost is browser-side local feedback, outside the scene.
- **Text-editing event detail**: resolved ([ADR-0053](adr/0053-text-editing-gesture.md)) — see the Text editing section above. (DESIGN.md row #38.)
- **Capture-set event vocabulary**: resolved ([ADR-0052](adr/0052-capture-set-event-vocabulary.md)) — see the Events section above. (DESIGN.md row #39.)
