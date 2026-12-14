# Mentaculus Design Overview

Mentaculus is a retrofantastical virtual computing environment. Its user interface is influenced by early GUI programming environments — Smalltalk, Oberon, Lisp machines. The core language is based on Prolog, with Clojure and Erlang influences. Persistent data is accessed through a Datalog-like database.

## Vision

A self-contained computing world: a live, explorable environment where code and data live together in a database, and where the UI is built out of the same values users manipulate. Prior iterations of this project exist; some ideas from them may be referenced or revived as work proceeds.

## Concept Map

The three subsystems relate as follows:

- **Language** — the medium of code. A **box** is simultaneously a data structure and a call form. Code is data.
- **Database** — the single source of mutable state. All mutable state lives in the database, including source code. Boxes carry database ids, binding code to data.
- **Browser** — where values become visible. A **view** is code (stored in the database) that maps values to UI; a **morph** is a visible representation of a value.

```
 language (boxes, clauses)          browser (views, morphs)
        │  code is data                    │  views are code
        ▼                                  ▼
     database (EAVT log) ──── values feed ───► morphs on boards/screen
        ▲
        └── commands gate all mutations
```

## Cross-Cutting Principles

- **All values are immutable.** Mutability is handled exclusively via the database.
- **State lives only in the database.** The language has no mutable variables; the database is the single source of mutable state.
- **Code lives in the database.** Source is stored as data (`code` attrs on entities), loaded/interpreted; compiled bytecode is cached as DB-resident derived data keyed by (source content hash, compiler version) (ADR-0007).
- **Commands gate transactions.** Every database update goes through a command, and the triggering command is recorded in the transaction — this is the basis for undo.

## Glossary

Schema entities with a standard presentation are punned: a schema entity is also its own default view ([ADR-0093](adr/0093-view-punning.md)) — `db.entity`, `db.command`, `db.query`, `repl.session`, `bitmap`, `value`, `ui.font`, `ui.font.instance`, `color`, `color.theme`, and the three style families `ui.text.style`/`ui.line.style`/`ui.rect.style` each cover the value story and the view story in one entry; `test.view` stays a separate entity (`test` is an attr, not a schema). The three style idents are the pun's deepest case: family schema, primitive style slot, and presentation ([ADR-0164](adr/0164-the-style-specimen-views.md)).

- **box** — Basic compound data structure: an id (database id) plus a list of values. Used for both data and calls. Name settled — kept (ADR-0029).
- **clause** — Head (parameter list) + body (predicate list), represented as a "clause" box containing two "list" boxes (the serialization value adds a third list of capture pairs). Anonymous literals capture lexically (ADR-0033); definitions and clause values are environment-free.
- **ident (`db.ident`)** — Attribute mapping human-readable names to database ids; code refers to names, storage holds ids.
- **anonymous entry** — A source entry with attrs but no name (ADR-0109): the top-level bare map/set literal, key-only items, `db.id` required and reader-consumed; no `db.ident` datom — the entity is pinned by its id and referenced by lookup (query over its attrs, VAET), never by name. File/`--mint`/`--load` notation; the REPL keeps `db.transact`.
- **schema** — A set of attrs that must be present in an entity.
- **attr** — Defines an attribute's valid value types (`db.attr.type`), which indexes its values join (`db.index` — a membership declaration, not a constraint), and its constraints (`db.constraint`).
- **constraint** — Integrity enforced at transaction boundaries, as distinct from indexes: `db.constraint.one()` (explicit retraction, ADR-0009) and `db.constraint.unique()` (lookup-before-commit via AVET, so unique implies AVET) (ADR-0007). The "at least one" dual is **requiredness**, declared per schema via `db.schema.attr_required` and enforced through schema membership, not the constraint set (ADR-0020).
- **view** — Code that produces a UI for values of a type.
- **morph** — Visible representation of a value: value + view + position + parent + optional extra data.
- **board** — A document entity: a large 2D space whose morphs the viewport pans over; one presented at a time, extent derived from content (ADR-0055).
- **screen** — The viewport that pans over the presented board (ui.screen.size, ui.screen.origin); screen-parented morphs are viewport-fixed chrome. Layer visibility: `ui.screen.hidden` — one datom per hidden layer, absent = all visible (ADR-0076). Spring select: `ui.screen.spring` — the held-Control chord's ownership marker over `ui.screen.mode` (ADR-0084).
- **`ui.primitive`** — Parent schema for rendering predicates — the only way pixels appear on screen; `ui.section` nodes group and clip them.
- **`ui.section`** — Scene node of the display protocol (ADR-0010): position, size, ordered children, capture set, id; children relative + clipped; painter's-algorithm z-order.
- **`ui.event`** — Enum-type schema over the event kinds a `ui.section` capture set names (ADR-0052): the 0-item case box is the capture key, the delivered value is the same head with payload slots. Cases: `any` (the wildcard filter), `pointer.down/move/up`, `click`, `key` (+ `mod.*`), `text` (IME/paste — vocabulary pinned, machinery deferred), `focus.gained/lost`, `moved` (ADR-0061: the pure-local move commit — grabber-exact opt-in, the frame's union never carries it), `resized` (ADR-0074: the pure-local resize commit — the drag frame's new rect as position + size pairs, select mode's ring the grabber), `scrolled` (ADR-0055's pan commit), `selected`, `torn` (ADR-0141's tear-off commit — the release point in root coordinates; never a capture member, the machinery reads the drag prop). `pointer.move` is ADR-0053's (delivered to the grabber, capture-gated).
- **`ui.capture`** — Set of event kinds a `ui.section` receives — a one-slot box over a set of `ui.event` kind boxes (ADR-0052); the section's routing predicate, absent = captures nothing.
- **`ui.view.drop`** — The drop clause of a view (ADR-0142): a predicate-typed attr — `[cmd, morph, pt, value]::` — the clause the machinery runs when a tear-off release lands inside the presenting morph's frame; pure like a render, single-solution, the solution the action command whose batch the drop executes. Zero solutions declines silently (a non-fitting drop commits nothing, no fall-through to spawn); more than one declines with a diagnostic. The release resolution: the deepest containing morph frame (chrome above the plane trees, deeper over shallower, the ADR-0134 fold's shape), an embed window without a clause receiving the structural spawn one level down, a release over no frame spawning on the presented board through the standard `ui.morph.spawn(new, value, view, board, pt, sz)` — the fresh id minted at the gesture, the machinery the call site, one stamped transaction.
- **`ui.button.preset`** — The button component contract (ADR-0102): the schema whose members are the presets — `ui.button.large` (30px), `ui.button.mini` (18px), `ui.button.toggle` (18px; the active mark the `ui.button.toggled()` parameter — `ok()` the tone-filled card with the inverted label, `fail()` the stroked togglable card — always capturing since both states switch). The clause is `[sec, params, label]` — a params map over `ui.button.position()`/`width()`/`events()` (`ui.capture`), the preset owning its height band and chrome; absent events the one disabled spelling: captureless, the `*.style.disabled` chrome. `db.command.button_style` is typed by the schema. Pressed chrome (ADR-0139): the enabled branch stamps the card's `ui.section.press` prop — `ui.press(card, label)` over the variant's `*.style.pressed()` entity and the family's `ui.button.label.style.pressed` — and the compositor paints the live grab's click-retarget winner through it, paint-time only; pressed wins outright over toggled, and the toggle stamps in both states.
- **`ui.view.inspector` / `ui.view.inspector_handle`** — The view's own editor section of the inspector pane (ADR-0144): the trait's fourth and fifth optional clause attrs — paint `[sec, morph]::` (one section, the view's own card, extension-local coordinates, the pane translating it into the mount band on append; pure, failure degrading to the generic lines, presence the guard) and write `[cmd, morph, event]::` (the whole delivered event, its point payloads translated; the solution a command box the pane commits, one stamped transaction per gesture). The dispatch's fallback clause hands unclaimed tags to the walk; untagged clicks, keys, and pointer moves ride the pane handle's catch-all into the same walk — see [ADR-0144](adr/0144-the-view-inspector-clause.md), [ADR-0145](adr/0145-the-pane-extension.md).
- **`ui.view.param.set`** — The declaration-guarded param write (ADR-0146, ADR-0080's write half): a typed command asserting a param attr retract-carried, the guard the morph's view's `ui.view.param` declaration (either arity) — a morph whose view does not declare the attr vetoes, the clean no-op.
- **`ui.morph.create`** — The standard create writer (ADR-0180): `ui.morph.create(new, value, view, parent, pt, params)` asserts the four required morph attrs it takes as items (value, view, parent, position) plus the params — a list of `attr(value)` boxes appended in caller order, any attr legal, `ui.morph.size` riding there — and, when the parent is a screen, selects the new morph retract-carried and retracts a standing `ui.screen.mode` in the same transaction (the create gesture is the enter-editing gesture). A board parent writes neither. One stamped transaction, pure and `apply`-composable: `ui.morph.spawn`'s shape widened (the parent `ui.morph.parent`'s union, params where spawn has a size slot), and the three constructor batches apply it rather than copying it. Size travels in `params`; position and the family cascade stay the caller's. The view's own constructor clause (`ui.view.create`) is deferred (ADR-0181).
- **`db.command.edit_buffer` / `db.command.edit` / `db.command.submit`** — The command editor's staged session (ADR-0146): the `[buffer, caret, anchor]` triple extra data on the morph being edited, the whole-state keystroke write (the `demo.form.bitmap.edit` shape), and the enter submit (the headline guard the staged-buffer read; the label lands retract-carried, the session ends). `db.command.label_of` the one display walk (stored label, else the command head's ident) under render, clause, and handle.
- **`ui.section.drag`** — The tear-off prop of a section (ADR-0141): a `ui.drag(value, view)` bundle naming the content the section tears off as — machinery-read, non-paint, the `ui.section.caret` precedent. In select mode the assembly opts every drag-stamped section into `pointer.down`, the select-mode press gains its tear-off branch (a stamped grabber tears, an unstamped press selects and moves the whole morph as always), the release commits `ui.event.torn`, and the release resolution runs the target view's `ui.view.drop` clause or spawns (`ui.morph.spawn`) — see [ADR-0142](adr/0142-the-drop-clause-and-the-release-rule.md). The drop's other half: a plain stored-morph drag released over an accepting cell feeds the attr — the moved commit's drop pre-pass ([ADR-0143](adr/0143-the-morph-tear.md)), acceptance consuming the gesture, every decline falling through to placement. Browse mode is unchanged: cells capture nothing there, the view event-transparent.
- **`ui.input.preset`** — The input component contract (ADR-0103): the schema whose members are the field presets — `ui.input.body` (the body face at 1×, line height 14, band 20 — the editors' row face and the REPL's input line) and `ui.input.headline` (the headline face at 1×, line height 16, band 22 — the value line's). The clause is `[sec, params, state]` — a params map over `ui.input.position()`/`width()`/`events()` (`ui.capture`) and the state triple `[buffer, caret, anchor]`; the preset is render-only — chrome + field over the bare `ui.field.view` walk, the owning view keeping its handle and edit commands. Absent events the one disabled spelling: captureless (the walk's capture stripped), the `*.style.disabled` chrome. Each variant's chrome and text style are its own entities; `ui.style.field.select` the one selection highlight.
- **`ui.screen.layer`** — Enum-type schema over the screen's content layers (ADR-0076): `board` (the plane's children) and `chrome` (the shadow/frame pairs) — the assembly's root-child decomposition. The 0-item case boxes are the `ui.screen.hidden` members; written by the typed commands `ui.screen.layer.hide`/`show`/`toggle` (the `ui.screen.mode.set` shape); the external trigger (browser shell chords via `ment_layer_toggle`) machinery-executes the toggle, so the inspector is always reachable.
- **`ui.screen.spring`** — The screen's spring-open marker (ADR-0084): the current select-mode instance was opened by the shell's held-Control chord, so releasing the modifier closes it. The value is the attr's own 0-item box; present is the signal — absent = the mode was set another way and the spring owns nothing (a hand-set select survives the chord). Ownership is the vocabulary's rule, the machinery never reads the attr: written only by `ui.screen.spring.hold`/`release` (one command one transaction each; the external trigger `ment_spring_select` machinery-executes them, the `ment_layer_toggle` shape), while the assembly, the delivery mask, and the rings follow `ui.screen.mode` as always.
- **`ui.screen.theme`** — The screen's `color.theme` — the user's current preference, consistent across navigation (ADR-0100): the driver splices it into the scene root's `ui.section.theme` prop and `ui.screen.navigate` never touches it; absence reads as the compositor's default (the ordinary-signal convention). Written by `ui.screen.set_theme`.
- **`ui.screen.volume` / `ui.screen.muted`** — The screen's playback state (ADR-0174), resolved at play time: the volume is a float preference (absent = 1.0) and mute is a presence marker (the `ui.screen.hidden` convention), written by `ui.screen.set_volume` and the `ui.screen.mute`/`unmute` pair. Muting silences every future play without rewriting any sound; the stored preference converges while the device volume stays per-window, as the device sample rate does.
- **`ui.screen.set_theme`** — Set the screen's color theme (ADR-0100): `ui.screen.set_theme(screen, theme)` writes the theme ref to `ui.screen.theme` — the `ui.screen.mode.set` command shape: set-replace, unchanged values writing nothing (no-op suppression), one command, one transaction. The `color.theme` view's `use` button is the first live consumer ([ADR-0168](adr/0168-the-theme-view-interaction.md)), completing the screen-open command against the presenting morph; the screenshot suite's setup clauses are the golden fixtures (the demo's dark golden remains stored data — `ui.screen.root.dark` — not a setup-applied theme).
- **`ui.style.background`** — The backdrop style (ADR-0100): a fill-only `ui.rect.style` — the theme's `color.background()` slot, no stroke, square corners — the driver's full-viewport background rect, the first draw under the scene root (unconditional across board presence/hiddenness; theme-resolved at draw time, so `ui.screen.set_theme` recolors the backdrop on re-render).
- **`ui.route`** — The published routing clauses (ADR-0067): `ui.route.hit(path, tree, point, kind)` — the topmost-first strict capture-or-nothing hit-test over the element tree, the compositor's normative contract; the pointer-stream rules (grab, click/moved gates, scroll fallback, key gate) are the wave-2 follow-up.
- **`ui.text`** — Renders one line of text, top-left anchored; no wrapping/multi-style/alignment.
- **`ui.line`** — Stroked line between two positions; stroke is drawn outset.
- **`ui.rect`** — Rectangle with stroke drawn inset; corner rounding via style attribute.
- **`ui.image`** — Renders an image, top-left anchored.
- **`ui.text.style`** — Text styling (font, size, flags); referenced by id and shared across elements, or inline as a props map ([ADR-0163](adr/0163-inline-styles.md)). The ident is schema, style slot, and view ([ADR-0164](adr/0164-the-style-specimen-views.md)): the specimen sets the shared pangram ([ADR-0165](adr/0165-the-shared-specimen-text.md)) in the subject under a label line carrying its rendered form and its measured extent.
- **`ui.line.style`** — Line styling (stroke width, color, bitmask pattern); referenced by id and shared, or inline. Schema, slot, and view: the specimen is one stroke stating the outset geometry.
- **`ui.rect.style`** — Rect styling (stroke + fill + fill pattern + corner radius); referenced by id and shared, or inline. Schema, slot, and view: the specimen is the subject worn by one rect over the frame.
- **`point`** — Geometry value: (x, y) floats, top-left origin, y-down; the one coordinate value — stored geometry, element-tree props, and event payloads all carry it (ADR-0131's merge; logical pixels where the display protocol meets them).
- **`size`** — Geometry value: (width, height) floats, non-negative by convention; the one extent value — frame sizes, section extents, event payloads (ADR-0131's merge).
- **color** — A color value referenced by style entities: RGBA value, `color.transparent()`, or a symbolic theme slot (ADR-0002). Also its own default view ([ADR-0166](adr/0166-the-color-view.md)): a swatch, the value as an inline-styled fill under a 1-logical-pixel foreground border — the capability's forcing case, since a render may not mint the style entity a color would otherwise need ([ADR-0163](adr/0163-inline-styles.md)). The channel-level editor is `color.editor` ([ADR-0177](adr/0177-the-color-editors-render.md), [ADR-0178](adr/0178-the-color-editors-interaction.md)).
- **`color.theme`** — Named 4-color palette (background, tint, tone, foreground); its slots are symbolic color values resolved at draw time (ADR-0002). Also its own default view ([ADR-0167](adr/0167-the-theme-view-render.md)): a card carrying the theme's `db.ident` in `headline.small`, four 32-pixel swatches (`bg`, `ti`, `to`, `fg`) over the shared `color.theme.slots` geometry, and a `use` button; swatches tear off as real RGBA under `color` and drops write the palette through `color.theme.set` ([ADR-0168](adr/0168-the-theme-view-interaction.md)).
- **`color.editor`** — The standard channel editor of a `color.rgba` value ([ADR-0177](adr/0177-the-color-editors-render.md), [ADR-0178](adr/0178-the-color-editors-interaction.md)): a 32-pixel swatch over four channel rows (`r`, `g`, `b`, `a`), each a `ui.slider` beside a `ui.input.body` field, and one fixed error line; enter commits the focused channel, a slide commits on release, and the swatch is both a tear-off source under `color` and a drop target for a real RGBA.
- **`ui.slider`** — The component vocabulary's numeric member ([ADR-0176](adr/0176-the-slider-and-the-slide-gesture.md)): a 20-pixel band carrying a track and an 8×16 thumb over a `range()` domain (`ui.slider.position()`/`.width()`/`.range()`/`.tag()`, `[sec, params, value]`, absent range the disabled spelling). Its drag is pure-local — the prop-armed band is armed for `pointer.down` in browse mode, the thumb ghosts through the gesture-rect channel, and one `ui.event.slid(value, tag)` commits on release.
- **`ui.event.slid`** — The slide gesture's commit ([ADR-0176](adr/0176-the-slider-and-the-slide-gesture.md)): an int value, plus the slider's tag on the tagged arity; machinery's event, zero-delta suppressed.
- **`pattern`** — 1-bit mask over a variable-size square grid of logical pixels, bytes-backed; stroke and fill patterns (ADR-0002).
- **bitmap** — A pixel-grid value (ADR-0075, resolving #26; landed — vocabulary, paint path, `bitmap`, and the demo pixel editor): an attrs-only entity — `bitmap.size` (`bitmap.size(w, h)`, the attr punned with its value type, ADR-0131), `bitmap.encoding` (an enum-type schema over pixel formats; mono1 and rgba8 debut, indexed modes follow), `bitmap.data` (headerless bytes in the `pattern` packing); pixel semantics are a render decision (palettes ride the view); rendered by `ui.image` at an integer zoom.
- **sound** — A sampled-audio value (ADR-0173/0174/0175, resolving #71; landed — vocabulary, the play seam, and the playable view): an attrs-only entity — `sound.frames`/`sound.channels`/`sound.sample_rate` as separate int attrs (no punned size pair), `sound.encoding` (an enum-type schema; pcm8u and pcm16le debut, codecs are a future family over bytes), `sound.data` (headerless frame-interleaved samples, length exactly frames × channels × bytes-per-sample); the waveform is derived per render and playing is a `use` effect at the host boundary (`sound.play`, never scene state, so replay stays silent); the standard view is playable and the demo's `demo.board.gallery.sound` is its review surface.
- **`db.command`** — A message that, when approved, produces a database transaction; recorded in the transaction for undo. As a typed value (ADR-0059): a box headed by a `db.command()` member whose `db.command.batch` expansion clause — pure, like a view render — computes the op-tagged batch the command commits; `db.command.execute` expands (single-solution asserted) and `db.command.commit` commits one transaction stamped with the command box. The entity is also its own default view (ADR-0093): the standard button — the morph's value is the command a click executes; the handler completes a subject-open command by prepending `ui.screen.of`'s screen and executes it. Label as extra data (`db.command.label`, the command head's ident as fallback); chrome as the `ui.style.button` glossary instance.
- **`db.create`** — The constructor registry (ADR-0135): the schema whose members are the create flows the inspector's **new** gesture offers — curation, not mechanism. A constructor is an ordinary `db.command()` member; registration is `db.schema(_, db.create())` (the constructor IS the command's head entity — no separate entity, no indirection attrs), and `db.create.type(expr)` the cardinality-one metadata naming the user-conceived product (the picker's label/grouping key — descriptive, never checked; absence = unlisted). Executing rides the command machinery wholesale: the screen completed contextually, fresh ids minted at the gesture for the shape slots, one stamped transaction. A form-ful flow is two commands (ADR-0138): the **open** registered (the flow the menu lists — its click mounts the form morph, the flow's first scene), the **commit** the form's own wiring (reachable only through the form's submit; the gathered params never travel as items — the form passes itself as the subject and the batch reads the declared params off it).
- **list** — Immutable ordered collection; `[a, b]` is sugar for `list(a, b)`.
- **map** — Immutable sorted map/set, a box sibling (list is a box with `list` head ident, `[a, b]` sugar); keys ground at insertion (no bindable vars); `=>` pairs, bare items are set members (ADR-0004).
- **string** — A language primitive with a stdlib operation vocabulary: graphemes are the user-facing unit (`string.length` counts grapheme clusters, `string.graphemes` enumerates them), segmentation pinned to UAX #29 / Unicode 17.0.0; UTF-8 is the canonical bytes↔text encoding (`string.utf8.encode`/`string.utf8.decode`); equality is byte-exact (no normalization); concatenation is `string.concat` (no `+` string overload, ADR-0012).
- **bytes** — A language primitive (`$`-hex literals, ADR-0027) with a stdlib operation vocabulary: byte-indexed addressing (`bytes.length`/`concat`/`at`/`slice`; `at` yields int 0–255, `slice` half-open with exact bounds) and the hex/base64 interchange encoding pairs with checked decodes (ok/fail), canonical forms only; opaque, byte-exact, ordered byte-lexicographically (ADR-0028).
- **predicate** — An element of a clause's body; may have multiple solutions, evaluated with backtracking and concurrency.
- **`predicate.builtin`** — Schema marker for builtin predicates: engine-dispatched, not DB-resident clauses (ADR-0025). Documentation only — the engine's builtin table is the source of truth, kept in exact-set sync by a drift test; extends `predicate()`, so members are predicates transitively.
- **entity** — The unit of stored state in the EAVT log.
- **transaction** — The unit of database mutation; records its triggering command (the basis for undo).
- **commit** — A node in the branching transaction log: a set of transactions plus metadata and parent references; commits form the DAG (ADR-0008).
- **branch** — A named reference to a commit (ADR-0008).
- **basis** — The small set of commits whose union defines a working state (ADR-0008).
- **checkout** — A materialized index view over a basis; recomputable from the lossless log (ADR-0008).
- **index** — One of EAVT / AEVT / AVET / VAET — the same datoms keyed in different orders. Membership per attr is declared via `db.index`; AVET is opt-in (auto-enabled by `db.constraint.unique()`). Constraints are not indexes (ADR-0007).
- **`db.datom`** — Planned pattern predicate over the checkout's basis view: `db.datom(e, a, v)`; the engine picks the index per call from the binding shape (EAVT probe / AVET / AEVT range / scan); solutions stream in index order. The low-level index API stays engine-internal; this is its language surface (ADR-0021).
- **`db.query`** — Planned query unit: `db.query(out, [pattern, ...])` — conjunction of patterns solved against one checkout; the unit is pure, so the planner may permute patterns within it (the only reordering allowed); solution order is planner-deterministic (ADR-0021). The ident is punned (ADR-0060) as the stored-query schema: a query value is a box headed by a member whose pure `db.query.rows` clause yields one solution per result row (the leading row slot is the subject-open slot); `db.query.run(rows, q)` collects them — `db.command.execute`'s read-side twin, no single-solution assertion. The entity is also its own default view (ADR-0093): the morph's value is the stored query a render runs (complete, run via `db.query.run`, filter, limit, label). Morph-side extra data narrows and shapes the results: `db.query.filter` (conjunctive clause filters, post-query), `db.query.limit`, `db.query.label` (clause; fallback the row's bare-string `db.doc`), and `db.query.select` — the command head a row click executes as `head(screen, row)` (no default; `ui.screen.select` is ADR-0059's follow-up). One capturing card; row bands at the 14px body line height.
- **`db.pull`** — The row read (ADR-0123, as DB-resident clauses per ADR-0125): `db.pull(entity, patterns)` — several attrs of one entity read as a struct, the second argument an ordinary list of attr-headed patterns (ADR-0120's shape, entity slot elided and supplied by the first argument), whose members are read as successive `db.datom/3` calls in written order. Strict — absence of any member fails the whole predicate; multi-valued members are generators in index order; a variable entity is the constrained-enumeration reading; member heads ride `db.datom/3`'s fail-never reading (unknown or non-attr heads yield zero solutions — loud validation deferred). The read family's division: `db.datom/3` the head-wildcard shapes, `db.datom/1` the bound-attr single fact, `db.pull` the same-entity group.
- **`db.transact`** — The command vocabulary's generic write: `db.transact(tx, triples)` sends the command through the effect channel — the native base handler (the default approver, ADR-0049) commits and the tx slot binds the committed transaction's id; the submitted triples list stamps the transaction's `db.tx.command` attr; a policy provide interposes (veto by failure, decline by throw, delegation by re-send). Ground discipline (assert never binds), standard error throws, effect semantics — never rolled back by backtracking (ADR-0021, ADR-0049, ADR-0022(g)).
- **`db.retract`** — The retraction half of the generic write: the mirror of `db.transact` — exact-value triple retraction, same send-through approval flow, notation, command stamp, and error surface (ADR-0021, ADR-0049).
- **`db.command.execute`** — The typed command's executor (ADR-0059): `db.command.execute(tx, cmd)` destructures the command box, applies its head's `db.command.batch` expansion clause through a collect with a single-solution assertion (zero solutions vetoes; more than one throws), and hands box and batch to the reserved `db.command.commit` — one command, one transaction, stamped with the box. Not reserved itself: a definition replaces it as policy; the write stays gated.
- **`repl.session`** — Schema of a web REPL session (ADR-0062): the state entity — `repl.session.input` (the buffer), `repl.session.caret`/`anchor` (ADR-0053's selection model, session-scoped), `repl.session.env` (the SWI-style binding environment — seeded goals, accepted solutions update the env, ground values only), `repl.session.seq` (the transcript counter). The transcript is `repl.entry` entities — `repl.entry.session`/`seq`/`kind`/`value`, the kind attr punned with its enum (`repl.entry.input()`/`.output()`/`.error()`, the ADR-0060 pun) — structured values, never stored rendered. The interaction vocabulary is the typed commands `repl.session.edit`/`submit`/`next` (the first entity-creating vocabulary: ids minted at the gesture) plus the registered empty-batch `repl.session.eval` stamp the boundary commits link results to their input entry. The entity is also its own default view (ADR-0093): the transcript as one `ui.text` band per display line at the 14px body band (newest at the bottom, last page, clipped), the input line at the bottom edge the `ui.input.body` preset (ADR-0103) carrying the `[buffer, caret, anchor]` triple — the caret and selection riding the walk's measured arithmetic, the `> ` prompt a text section beside the field — with the capture set the preset's `events` key. Keys commit `repl.session.edit`; enter decides by `string.parse` (ADR-0063 decision 6) — a goal commits `repl.session.submit`, a definition commits `repl.session.define`, incomplete keeps editing, invalid submits so the transcript records — and an empty buffer commits `repl.session.next`. Nothing here evaluates — the driver answers the stamped commands at the boundary. Presses place the caret through the measured walk (`ui.field.index.at` over the input's text style, ADR-0107) — the cell extra data retired with the harness face.
- **`db.op`** — Enum-type schema over the datom ops (ADR-0059): `db.op.assert()` / `db.op.retract()` — the op slot of a typed command's batch items, the stored datom's first field made data so one command, one transaction can carry the retracts its cardinality-one asserts require. The generic write needs no op value — its op rides the head.
- **value** — An immutable datum: primitives, boxes, lists, maps, and database entities. Stored values are always ground and admit a total ordering (type-tag-first, fixed NaN placement). The top type expression (`value()` = "any").
- **type expression** — Declarative type grammar (data, not programs): primitive refs, schema refs, fixed-length lists, `list.of`/`map.of`, `union(...)`, type variables (ADR-0003).
- **`db.shape`** — Attr holding a box-valued entity's positional type shape — one datom, a list of type expressions; carrying it makes the entity's instances box values (ADR-0003).
- **`db.type`** — Schema marker for entities whose instances may appear in type-expression position (ADR-0003).
- **`type.check`** — Predicate checking value conformity: walks the declarative type-expression grammar (ADR-0003). Landed as glossary clauses over the unary primitive predicates — `value()` the top type, the structural refs (`box()`, `list()`, `map()`), fixed-length list expressions, `list.of`/`map.of`/`union`, and schema refs by the cycle-guarded transitive membership walk plus the head's per-arity `db.shape`; expressions are read as data, an unresolved slot matching anything (the wildcard reading of a type variable). Helpers: `type.check.expr` (the head dispatch), `.list`/`.list_of`/`.map_of`/`.union`/`.schema`, `.items`, `.reaches`/`.reaches.walk`.
- **`db.error`** — Enum-type schema for standard error values (ADR-0016): a thrown error is a box headed by a case entity conforming to its `db.shape`; the `db.error.message` attr is predicate-typed, implemented per case (computed, never stored); cases `not_found`, `type_mismatch`, `unhandled`, the cause-chaining wrapper `wrapped`, and `parse` (failure span + expected description), with `does_not_exist`, `constraint`, `ambiguous_clause`, and `multiple_solutions` (the lift converters' determinism assertion) joining when concrete need appeared. Throw accepts any value — convention, never engine-enforced; enum-wide catch is decided (ADR-0034's type-member receiver heads — `catch(db.error(err):: ...)`); diagnostics are the `diagnostic` value — a report value, not an error (stdlib.md "Parsing", #43); parse failure carries `db.error.parse`.
- **`boolean` / `option` / `result`** — Lift converters (stdlib.md "Booleans, options, and results", #45): DB-resident glossary clauses turning a predicate's outcome into the `ok`/`fail` value triple — `boolean(out, predicate)` lifts success/failure, `option(out, predicate)` the value slot (apply's prepend convention: `option(o, map.get(m, k))` → `ok(v)`), `result(out, predicate)` reifies throws via the catch-all (`fail(error)`, determinism assertion included). Exactly one solution each; multi-solution predicates throw `db.error.multiple_solutions(count)`.
- **`span`** — A position in a string: `db.shape([int(), int(), int()])` — byte offset (0-based), line and column 1-based in bytes; LF separator, no normalization, tabs one byte; a point, not a range (ranges deferred). The interchange value — the engine's front end converts at the edge (`span.of` computes line/column from a byte offset). (stdlib.md "Parsing", #43)
- **`parser`** — A first-class parser value: a box wrapping a clause (`[rest, out]::`) binding `ok([value, rest'])` or `fail(db.error.parse(span, expected))` — deterministic, at most one solution per input (ambiguity/multiple-parse enumeration deferred). Combinators `parser.succeed`/`fail`/`literal`/`map`/`seq`/`alt`/`many` and `parse.run`; failure is a value, never a throw; `many` carries a progress guard. (stdlib.md "Parsing", #43)
- **`diagnostic`** — A user-facing report value, not an error: `db.shape([string(), span()])` — message plus position; produced by tooling (parser front ends, `expect.*`/`test.*`), rendered by UIs; severity levels deferred. (stdlib.md "Parsing", #43)
- **structured text** — A document is a list of blocks — `text.para`/`text.heading` (one level)/`text.items` — whose inline content is a list of runs: plain strings (no markup in strings, ever) or markup boxes `text.em`/`text.strong`/`text.code`/`text.link(target, inlines)` — plus `text.link(target)`, the label-less form that is the entity mention (target a 0-item box, label synthesized from the `db.ident`; ADR-0036). Markup is semantic, never visual; `db.doc` carries `union(string(), list.of(text.block()))`, the bare string a one-paragraph doc (`text.of` normalizes) (ADR-0035).

Naming note: both core names are settled (ADR-0029) — "box" stays (the dual data/call role is documented and the alternatives examined collided or missed a role), and the callable — definition, call site, or closure — is a "predicate" (renamed from "goal"; see the [legacy question numbers](backlog/LEGACY.md)).

This list is a one-line summary. The full, authoritative glossary — written as DB entity notation, one entry per box — lives in the data file [glossary.mnt](glossary.mnt); this list is only a summary gloss. When editing a definition, edit glossary.mnt first. Every glossary entity carries a `db.doc` definition, and concepts bolded in the design docs correspond to glossary entities; the glossary is authoritative for definitions. `cargo test` validates the data file.

## Subsystem Docs

- [Language](language.md) — values, boxes, clauses, collections, control flow, dynamic scope.
- [Database](database.md) — EAVT log, commits and branches, idents, types, code-as-data, commands.
- [Browser](browser.md) — views, morphs, boards, screen, rendering and events.

Cross-cutting docs:

- [Standard Library](stdlib.md) — the standard value types (time, structured text, errors, parsing, spans, bytes, ids, geometry, randomness, streams).
- [Testing](testing.md) — the test-tier policy: `.mnt` unit tests, the screenshot suites, browser e2e, and the conventions binding them (determinism, conformance by construction, equivalence criteria).

Work not yet done — undecided questions and decided-but-unbuilt work — lives in the [Backlog Index](#backlog-index) below, with one file per item under [`backlog/`](backlog/).

## ADR Index

- [0000 — ADR Template](adr/0000-adr-template.md)
- [0001 — Core is architecture-agnostic; deployment deferred](adr/0001-architecture-deferred.md)
- [0002 — Color Values, Theme Slots, and Bitmask Patterns](adr/0002-color-and-patterns.md)
- [0003 — Type Expressions](adr/0003-type-expressions.md)
- [0004 — Map/Set Key Semantics](adr/0004-map-keys.md)
- [0005 — Map Pair Syntax](adr/0005-map-pair-syntax.md)
- [0006 — Argument Order](adr/0006-argument-order.md)
- [0007 — Ids, index model, and the bytecode cache](adr/0007-ids-and-index-model.md)
- [0008 — Branching transaction log](adr/0008-branching-transaction-log.md)
- [0009 — Explicit retraction for `db.constraint.one`](adr/0009-explicit-retraction.md)
- [0010 — UI display protocol — Mentaculus as display server, the browser as compositor](adr/0010-ui-protocol.md)
- [0011 — Effects, cancellation, and the fail/throw taxonomy](adr/0011-effects-and-cancellation.md)
- [0012 — Fixed operator set](adr/0012-fixed-operator-set.md)
- [0013 — Splat desugaring](adr/0013-splat-desugaring.md)
- [0014 — Comprehension desugaring](adr/0014-comprehension-desugaring.md)
- [0015 — Comprehension binding slots are clause-head slots](adr/0015-comprehension-binding-slots.md)
- [0016 — Error value model](adr/0016-error-value-model.md)
- [0017 — Range values and predicates — one entity, two readings](adr/0017-range-values-and-goals.md)
- [0018 — Random source — randomness as a `use` effect, no generator value](adr/0018-random-source.md)
- [0019 — Uuid values — a uuid is a 0-item box, no `uuid` primitive type](adr/0019-uuid-values.md)
- [0020 — Schema requiredness — `db.schema.attr_required`](adr/0020-schema-attr-required.md)
- [0021 — Query interface ownership — the database owns the planned datom-pattern interface](adr/0021-query-interface-ownership.md)
- [0022 — Prototype interpreter scope — tree-walking REPL over a desugared IR, DFS kernel, day-one pins](adr/0022-prototype-interpreter-scope.md)
- [0023 — Ident resolution — the session ident table resolves written names; the database's `db.ident` record drives resolution, the reserved vocabulary keeps its UUIDv5 ids](adr/0023-ident-resolution.md)
- [0024 — Operator entities](adr/0024-operator-entities.md)
- [0025 — DB-resident clauses — dispatch fallback, idempotent load, and the builtin migration tiers](adr/0025-db-resident-clauses.md)
- [0026 — Float semantics — IEEE arithmetic, `==` numeric equality, and the total-order reading of `=`](adr/0026-float-semantics.md)
- [0027 — Bytes literal — `$`-prefixed hex](adr/0027-bytes-literal.md)
- [0028 — Bytes operations — the byte-indexed family and hex/base64 encodings](adr/0028-bytes-operations.md)
- [0029 — Naming the callable: "goal" renames to "predicate"; "box" stays](adr/0029-goal-renames-to-predicate.md)
- [0030 — Notation remainder — closed surfaces, printer contracts, and control-construct blocks](adr/0030-notation-remainder.md)
- [0031 — Pattern-matching grammar — patterns are expressions in unification positions](adr/0031-pattern-matching-grammar.md)
- [0032 — Map unification — exact key sets, keys never bind](adr/0032-map-unification.md)
- [0033 — Inline-clause lexical capture — free names resolve through the enclosing scope](adr/0033-inline-clause-capture.md)
- [0034 — Receiver heads — commitment, selection, and type-member matching](adr/0034-receiver-heads.md)
- [0035 — Structured text — block/inline values for `db.doc` and beyond](adr/0035-structured-text.md)
- [0036 — `db.shape` is per-arity](adr/0036-per-arity-shapes.md)
- [0037 — Ordering vocabulary — the `ord.*` family](adr/0037-ordering-vocabulary.md)
- [0038 — Ordering family as glossary clauses — `ord.cmp` the one native builtin](adr/0038-ordering-family-as-glossary-clauses.md)
- [0039 — AVET retro-indexing on declaration — the (·,a,v) shape is complete](adr/0039-avet-retro-indexing.md)
- [0040 — Planner statistics — per-checkout maintained exact counts](adr/0040-planner-statistics.md)
- [0041 — Pattern vocabulary scope — filters join the planned unit, negation and aggregation stay user-space](adr/0041-pattern-vocabulary-scope.md)
- [0042 — VSCode token-level syntax highlighting — TextMate grammar over `.mnt`, the head-position heuristic, both-sides drift discipline](adr/0042-vscode-syntax-highlighting.md)
- [0043 — Datom merge semantics — the union view is the object; the engine never chooses](adr/0043-datom-merge-semantics.md)
- [0044 — Effect handler machinery — searched handlers, receiver extent, base handlers, and the unmatched-use error](adr/0044-effect-handler-machinery.md)
- [0045 — Prototype execution architecture — tasks, the cooperative effect-boundary scheduler, and the concurrency stance](adr/0045-prototype-task-scheduler.md)
- [0046 — Streams — the producer convention (no first-class stream value)](adr/0046-streams-producer-convention.md)
- [0047 — Namespaces — flat dotted names with parent-existence, structured by `db.namespace`](adr/0047-namespaces.md)
- [0048 — The code-in-DB landing — ordered multi-clause dispatch, defines-transact, the message-table migration, and the source of record](adr/0048-code-in-db-landing.md)
- [0049 — The command approval flow — commands are effects, approval is handler performance, the command is a value recorded in the transaction](adr/0049-command-approval-flow.md)
- [0050 — The storage engine — the log is the storage: durable append-only frames, source-stable boot identities via `db.id`, and a substrate-agnostic engine-internal seam](adr/0050-storage-engine.md)
- [0051 — Deployment — the browser hosts the machine: a SharedWorker core, an OPFS-bound log, and multi-window display clients](adr/0051-deployment-browser-hosted-core.md)
- [0052 — The capture-set event vocabulary — kinds, encoding, routing, and keyboard focus](adr/0052-capture-set-event-vocabulary.md)
- [0053 — The text-editing gesture — the stream, the coalescing rule, and no provisional edits](adr/0053-text-editing-gesture.md)
- [0054 — The view runtime — morph presentation, the display loop, and the receiver context](adr/0054-view-runtime-morph-presentation.md)
- [0055 — The board plane — viewport/pan navigation and board links](adr/0055-board-plane-viewport-pan.md)
- [0056 — Proportional bitmap faces — the compiled face set and the published metrics](adr/0056-proportional-bitmap-faces.md)
- [0057 — Screen chrome's drop shadow — the driver-drawn elevation cue](adr/0057-screen-chrome-drop-shadow.md)
- [0058 — The demo as source — `docs/demo.mnt`, seed-once, and the attr manifest](adr/0058-demo-data-as-source.md)
- [0059 — Typed commands — the `db.command` vocabulary, `db.command.view`, and command context](adr/0059-typed-commands.md)
- [0060 — Stored queries — the punned `db.query` vocabulary and `db.query.view`](adr/0060-stored-queries.md)
- [0061 — The pure-local move gesture — client-side drag ghosts, one `moved` commit](adr/0061-pure-local-move-gesture.md)
- [0062 — The web REPL — `repl.session` state, typed session commands, boundary-performed evaluation, and `repl.session.view`](adr/0062-repl-session.md)
- [0063 — `string.parse` — the in-language read half of the round-trip contract, the goal-as-clause form, incomplete-vs-invalid classification, and the define migration onto the command flow](adr/0063-string-parse.md)
- [0064 — Per-test rollback in the glossary test runner](adr/0064-test-runner-rollback.md)
- [0065 — Gallery boards and the board-level screenshot manifest](adr/0065-gallery-boards.md)
- [0066 — Effect binding derefs — store-side reads resolve trail chains](adr/0066-effect-binding-derefs.md)
- [0067 — Published routing — the capture-or-nothing hit-test as glossary clauses](adr/0067-routing-publication.md)
- [0068 — Screen history navigation — `ui.screen.back`/`ui.screen.forward` as distinct typed commands over the stamped log](adr/0068-screen-history-navigation.md)
- [0069 — The body/headline face pairing — a prose face joins the compiled set](adr/0069-body-headline-face-pairing.md)
- [0070 — Interaction modes — the modal palette, machinery-implemented select mode, press-select](adr/0070-interaction-modes.md)
- [0071 — The UI test runner — `test.run` under rollback, `test.view` as the standard view](adr/0071-ui-test-runner.md)
- [0072 — The test description — the `test` attr's one-string-parameter shape as rendering metadata](adr/0072-test-description.md)
- [0073 — Namespace placement — role vocabulary under `ui`, standard views beside their subjects](adr/0073-namespace-placement.md)
- [0074 — The pure-local resize gesture — select mode's tint rings, the ring is the ghost, one `resized(rect)` commit](adr/0074-pure-local-resize-gesture.md)
- [0075 — Bitmap values — the `bitmap` entity, headerless packed bytes with an encoding enum, and the paint-through-the-log pixel editor](adr/0075-bitmap-values.md)
- [0076 — Screen layer visibility](adr/0076-screen-layer-visibility.md)
- [0077 — Multi-line pretty-printing — `string.render.pretty`, pixel widths measured in a text style, and `value.view`'s stacked-line presentation](adr/0077-pretty-printing.md)
- [0078 — Faces as database content — the `ui.font` schemas, style referencing the instance, and the derived face table](adr/0078-faces-as-database-content.md)
- [0079 — View-local layout — `ui.layout(out, params, children)` and the role-named size attrs](adr/0079-view-local-layout.md)
- [0080 — Declared morph params — the view as the presenting morph's interface](adr/0080-declared-morph-params.md)
- [0081 — The source view's measured columns and pretty data](adr/0081-source-view-measured-columns.md)
- [0082 — The basic editors — `value.editor`, `db.entity.editor`, `string.parse.value`, and the inspector's create actions](adr/0082-basic-editors.md)
- [0083 — The inspector ladder pane — one palette, three tiers, mode-gated activeness](adr/0083-inspector-ladder-pane.md)
- [0084 — The spring-loaded select](adr/0084-spring-select.md)
- [0085 — The mode-free palette](adr/0085-mode-free-palette.md)
- [0086 — The view registry and view-as](adr/0086-view-registry-view-as.md)
- [0087 — One template machine per test run — the shared fixture seam](adr/0087-shared-template-test-machine.md)
- [0088 — The web session boots from the served repo's live source files](adr/0088-web-boot-source-fetch.md)
- [0090 — Quantized corner rounding — the logical-grid staircase, hand-tuned profiles reserved](adr/0090-quantized-corner-rounding.md)
- [0091 — The doc view's body-style parameter](adr/0091-doc-view-body-style.md)
- [0093 — Default view punning — a schema entity is its own default view](adr/0093-view-punning.md)
- [0094 — Within-emission resource memo in the view runtime's resolve](adr/0094-resolve-memo.md)
- [0095 — The engine-side character table for glyph-entity lookup](adr/0095-character-table-cache.md)
- [0096 — The IndexedDB binding stores the log per frame — the whole-blob echo is retired](adr/0096-idb-per-frame-records.md)
- [0097 — The client paints dirty rects — the compositor keeps a backing store and rasterizes only what changed](adr/0097-incremental-client-paint.md)
- [0099 — Go to definition for file-resident Mentaculus — the native LSP over the engine's front end](adr/0099-goto-definition.md)
- [0100 — Theme is a screen-level preference, and the board background is machinery](adr/0100-screen-theme.md)
- [0101 — Screenshot setup — presentation-context clauses keyed by golden path](adr/0101-screenshot-setup.md)
- [0102 — Button presets and the component contract](adr/0102-button-presets.md)
- [0103 — The input component — `ui.input.preset` and the field presets](adr/0103-input-presets.md)
- [0104 — The embed — `ui.board` as the punned window view, recursive presentation](adr/0104-the-embed.md)
- [0107 — The harness face retires — the last monospace cell, the metrics byte-goldens with it, and the stopgaps onto the measured walks](adr/0107-harness-face-retirement.md)
- [0109 — Anonymous entries — the top-level bare map/set as a DB-notation entry form](adr/0109-anonymous-entries.md)
- [0111 — The delivered event's coordinate space — frame-local payloads, and the focused-row caret](adr/0111-delivered-event-coordinate-space.md)
- [0112 — The entity button mints two entities — the editor and its subject](adr/0112-the-entity-button-mints-two-entities.md)
- [0114 — `list.cons` — the list structural view and the structural-view family boundary](adr/0114-list-cons.md)
- [0116 — Grouped argument shapes for the geometric/editor families](adr/0116-grouped-argument-shapes.md)
- [0117 — Splat and pattern-matching-output adoption — the idiom classes and the bar](adr/0117-splat-and-pattern-output-idioms.md)
- [0118 — Test factoring — one behavior per test, described; fixtures factored when splitting makes the repetition](adr/0118-test-factoring.md)
- [0119 — `bitmap.position` — the bitmap plane's cell value](adr/0119-bitmap-position.md)
- [0120 — Attr-headed datom patterns — `db.datom/1` and the attr-first reading](adr/0120-attr-headed-datom-patterns.md)
- [0121 — Attr-pattern head validation — the compiled seam's attr table](adr/0121-attr-pattern-head-validation.md)
- [0123 — Datom pull — `db.pull(entity, patterns)`, the row read](adr/0123-datom-pull.md)
- [0124 — `db.pull` lowering — the goal-position splice, the literal-list gate, no runtime arm](adr/0124-db-pull-lowering.md)
- [0125 — `db.pull` ships as a DB-resident predicate — the clause implementation](adr/0125-db-pull-clauses.md)
- [0126 - The section tag and the tagged click event](adr/0126-section-tags.md)
- [0127 - The click commit retargets to the deepest click-capturing section](adr/0127-click-commit-retargeting.md)
- [0128 — Bitmap primitives — `bitmap.fill`, `bitmap.line`, and the `bitmap.blit` family, the drawing vocabulary over the `(size, encoding, data)` triple](adr/0128-bitmap-primitives.md)
- [0131 - The geometry shape cleanup — one coordinate vocabulary](adr/0131-geometry-shape-cleanup.md)
- [0133 — Inspector actions across embeds — pick and copy resolve the presenting screen outward through presentation](adr/0133-inspector-actions-across-embeds.md)
- [0134 — Put as the drop gesture's twin — the palette verb executes the decision-4 target rule](adr/0134-put-as-the-drop-twin.md)
- [0135 — The constructor registry and the new flow — `db.create` the curation schema, `db.create.type` the metadata, and the inspector's new-button picker](adr/0135-the-constructor-registry-and-the-new-flow.md)
- [0136 — The create menu mounts as a morph — regular-morph menus, spawn-and-close recorded for view as](adr/0136-the-create-menu-mounts-as-a-morph.md)
- [0137 — View as matches the menu morphs — the pick spawns and closes](adr/0137-view-as-matches-the-menu-morphs.md)
- [0138 — The creation form — the bitmap constructor's two-command wiring: the open registered, the form view's declared params, the commit transforming in place](adr/0138-the-creation-form.md)
- [0139 — Pressed chrome — the grab-keyed declarative styling rule: `ui.section.press` names the pressed chrome, the click retarget's own winner paints it for the grab's duration, paint-time only](adr/0139-pressed-chrome.md)
- [0141 — The tear-off drag prop — `ui.section.drag` carries the `ui.drag(value, view)` bundle, select mode's press branch tears derived content out of views, the release commits `ui.event.torn`](adr/0141-the-tear-off-drag-prop.md)
- [0142 — The drop clause and the release rule — `ui.view.drop` the pure single-solution acceptance clause, the deepest containing frame resolves the release, `ui.morph.spawn` the standard writer, `demo.db.entity.table` the reference consumer](adr/0142-the-drop-clause-and-the-release-rule.md)
- [0143 — The morph drop — a select-mode morph drag's release runs the deepest frame's drop clause with the dragged morph's value, acceptance consuming the gesture, every decline falling through to placement](adr/0143-the-morph-tear.md)
- [0144 — The view inspector clause — `ui.view.inspector`/`ui.view.inspector_handle` the trait's fourth and fifth clauses, extension-local coordinates, the dispatch fallback, the select-mode liveness argument, the ADR-0080 boundary restated](adr/0144-the-view-inspector-clause.md)
- [0145 — The pane extension — the tall morph and the short background, EXT 128, the seed-time growth and the viewport amendment to ADR-0083, the ADR-0057 dither acceptance, the no-resize-machinery stance](adr/0145-the-pane-extension.md)
- [0146 — The db.command editor — the label field and the style picker, the buffer on the edited morph, `db.command.edit`/`submit` and the declaration-guarded `ui.view.param.set`](adr/0146-the-db-command-editor.md)
- [0147 — The cell — `ui.button.cell` the roster's who-line component: the square-cornered bordered card, the dynamic content beside the fixed tag, the section-clip clipping policy, the gallery exhibits](adr/0147-the-cell-preset.md)
- [0148 — The pane re-flow and the one-number migration — the sketch's rows pinned as numbers (fixed height 208, the toolbar-order nav row, find's seat), the params/geometry lines shed knowingly, the empty state the cells themselves, the mount origin the one number, the viewport re-derived 480×354](adr/0148-the-pane-reflow-and-the-one-number-migration.md)
- [0149 — The cell actions — the value cell's branching `demo.value.edit` (entity → `db.entity.editor` of the value, else `value.editor` over the selection via the subject rule), the view cell absorbing view as, edit morph's re-key, find's captureless seat, the dispatch roster](adr/0149-the-cell-actions.md)
- [0150 — The history menu — `demo.history.picker`/`open`/`pick`: the board cell's menu over the maintained `ui.screen.history` datom, the whole stack with the current row marked, the one-batch pick (move + close), the #c67190eecdcd relationship stated](adr/0150-the-history-menu.md)
- [0154 — The grouping paren — `( expr )` in operand position, and the box-head carve-out decided by line and paren shape: a newline before the operator is the item signal, on the same line an argument list is the item and a single closing expression continues infix; operand-start and item-start heads unchanged](adr/0154-the-grouping-paren.md)
- [0155 — The slideshow deck's record — one ordered `list.of(ui.board())` value and a stored authoritative cursor (absent reads 0), the whole-list write as the undo/merge unit, the cursor-remap rules, and the named slide-entity migration](adr/0155-the-slideshow-record.md)
- [0156 — Running is derived — the no-flag thesis, board identity as the on-deck test (the duplicate under-report deliberate), the empty-deck guard, `status`/`on_deck`, one expansion (`go`) with four heads, `prev` ≠ back and the accepted history pollution, the per-slide pan reset](adr/0156-running-is-derived.md)
- [0157 — The deck's two views — the list editor (bordered card, hit-tested rows, mark, up/dn/rm, controls/add/new), the existing-board picker and the new-board command, the presenter's remote (`ui.button.cell` middle band, seeded on the deck board, a screen-mounting controls command; not a palette, inert in select mode), the seeding and the golden bless](adr/0157-the-two-views-and-the-remote.md)
- [0159 — The tag locator vocabulary — `ui.tree.tagged` the read side of the section tag (topmost-first over the route walk's order, absence fails, duplicates resolve topmost), `ui.tree.tags` the roster collector, the shape-pin default with the preset-internal and order-semantic residues, the migration classes](adr/0159-the-tag-locator-vocabulary.md)
- [0160 — The sections hook and the click helpers — `ment_sections` the tagged-only table riding every batch beside the rects hook, `clickTag` fail-on-ambiguous with the ident scope, `clickMorphCenter` for the frame-is-the-button morphs, no fractional anchors until consumed, Invariant 11 retired for locate-by-identity](adr/0160-the-sections-hook-and-the-click-helpers.md)
- [0163 — Inline styles — the style slot's props-map form, and content-keyed resource identity](adr/0163-inline-styles.md)
- [0164 — The style specimen views — `ui.rect.style`, `ui.line.style`, and `ui.text.style` as their own default views](adr/0164-the-style-specimen-views.md)
- [0165 — The shared specimen text — `ui.font.sample`](adr/0165-the-shared-specimen-text.md)
- [0166 — The color view — `color` as a swatch, and the render that needed no stored style](adr/0166-the-color-view.md)
- [0167 — The theme view's render — a card, an identity line in `headline.small`, four 32-pixel swatches over `color.theme.slots`, and the `use` button](adr/0167-the-theme-view-render.md)
- [0168 — The theme view's interaction — `use` completing `ui.screen.set_theme`, `color.theme.set` as the retract-carried slot command, and the drop clause's accept/decline matrix](adr/0168-the-theme-view-interaction.md)
- [0169 — The theme gallery — five authored palettes on `demo.board.gallery.theme`, the reach buttons, and the one new golden](adr/0169-the-theme-gallery.md)
- [0170 — The test-layer split and the demo boundary — `runtime.rs` tests are fixture-driven machinery, feature semantics live in `.mnt` test attrs, demo content is application content, the allowlisted boot suite, the thin e2e-row posture](adr/0170-the-test-layer-split-and-the-demo-boundary.md)
- [0171 — The fixture machine seam — `src/test_fixtures.mnt` beside the glossary, `fixture_machine()`/`fixture_entities()`, the minimal `fixture.*` vocabulary, the `driver_tests`/`demo_boot_tests` split, the source-scanning guardrail](adr/0171-the-fixture-machine-seam.md)
- [0172 — View as re-points the target — the pick changes the selected morph's view, closes the menu, and returns the selection (amending ADR-0137/ADR-0086)](adr/0172-view-as-repoints-the-target.md)
- [0173 — Sound values — the `sound` entity (headerless frame-interleaved samples), the two encoding cases and their packing contracts, the gate/silence/read vocabulary and its tiers](adr/0173-sound-values.md)
- [0174 — The play seam — `sound.play` as a reserved base-handler effect, the worker's out-of-band exactly-once audio fan-out, the owner and autoplay policy, volume/mute as screen state](adr/0174-the-play-seam.md)
- [0175 — The playable sound view — the pun, the waveform geometry, the transport strip, and the demo gallery](adr/0175-the-playable-view-and-the-demo.md)
- [0176 — The slider and the slide gesture — the `range()` domain, the `ui.slider` component, the prop-armed pure-local slide, `ui.event.slid`, and the browse-mode gate](adr/0176-the-slider-and-the-slide-gesture.md)
- [0177 — The color editor's render — the swatch, four slider rows, the fixed error line, and the shared geometry](adr/0177-the-color-editors-render.md)
- [0178 — The color editor's interaction — the row state, the three writing commands, the drop and tear-off matrix](adr/0178-the-color-editors-interaction.md)
- [0179 — The color gallery — the specimens, the swatch row, the palette partner, the reach cells, and the one new golden](adr/0179-the-color-gallery.md)
- [0180 — The standard create writer — `ui.morph.create(new, value, view, parent, pt, params)`, the selection and the mode handoff on a screen parent, the cascade left demo-level](adr/0180-the-standard-create-writer.md)
- [0181 — The view's constructor clause deferred — `ui.view.create`'s pinned postures and reopen conditions, the zero-consumer inventory, `ui.morph.size` as a declared param, prototypes rejected](adr/0181-the-view-constructor-clause-deferred.md)
- [0183 — The playback spine — the song's integer frame clock and the owner-clock epoch, `song.plan` as a pure DB-resident clause the boundary invokes, machine-minted never-reused voices, the out-of-band refill request and the transport basis, the owner's lookahead and the machine's clamp, the node registry's cancel-the-future rule, the attach-restarts-the-phrase rule, and the playhead as a declared ephemeral phase](adr/0183-the-playback-spine.md)
- [0184 — The `song` value — the three-attribute cue form and the `song.event` box, `song.of`'s reject-not-sort gate, the pure `song.plan` over the raw timeline with the wrap needing no report, the four order-keeping list helpers, and the frozen noun](adr/0184-the-song-value.md)
- [0185 — The transport and the seam — the six screen-tier attrs and commands with the restart nonce, the tracked `sound.schedule`/`sound.stop` heads and the one voice mint, `voice`/`at` on the wire with the basis and stops, the out-of-band refill export and owner-election state, the owner's epoch/refill/registry loop, and the playhead's section prop with its paint-parameter phase](adr/0185-the-transport-and-the-seam.md)

## Backlog Index

The backlog is the single home for work not yet done — both undecided questions and decided-but-unbuilt work. Items live in [`backlog/`](backlog/); each file states its kind, origin, dependencies, and detail. Each item has a permanent short hash; the legacy question numbers (and their closed-number crosswalk) are in [`backlog/LEGACY.md`](backlog/LEGACY.md).

### Open decisions

- [#cc11059e7ad9 — State and history retention: the liveness policy](backlog/cc11059e7ad9-retention-liveness.md)
- [#f995e73fcea1 — The retrofantastical aesthetic in the rendering primitives](backlog/f995e73fcea1-primitive-aesthetic.md)
- [#a7146c2b48a2 — Text style flags](backlog/a7146c2b48a2-text-style-flags.md)
- [#472ce67e7cc6 — Dash-length mechanism](backlog/472ce67e7cc6-dash-style.md)
- [#9ddc95b595c5 — Style identity and lifecycle](backlog/9ddc95b595c5-style-lifecycle.md)
- [#369147761c97 — Type-compatibility relation for static analysis](backlog/369147761c97-type-compatibility.md)
- [#2bd12e421088 — Text index](backlog/2bd12e421088-text-index.md)
- [#ea277d449b20 — Undo under branching](backlog/ea277d449b20-undo-under-branching.md)
- [#995be649093f — Morph layering and z-order](backlog/995be649093f-morph-z-order.md)
- [#697d0e12f381 — The time model](backlog/697d0e12f381-time-model.md)
- [#c820602c9404 — Self-hosted planner](backlog/c820602c9404-self-hosted-planner.md)
- [#cb0caa3ed136 — Query row views](backlog/cb0caa3ed136-query-row-views.md)
- [#db8d120f0a4d — Engine-visible stored queries](backlog/db8d120f0a4d-engine-visible-stored-queries.md)
- [#f36b34a6b9c6 — The chord-select mode escape](backlog/f36b34a6b9c6-chord-select-escape.md)

### Decided, not built

- [#ef65b52d7bf8 — Deeper glossary validation](backlog/ef65b52d7bf8-validator-depth.md)
- [#1014f622dab4 — Morph view editing: in-palette fields and multi-select](backlog/1014f622dab4-morph-view-editing.md)
- [#9fa660eba64e — Display-state galleries: focus, hover, and the caret](backlog/9fa660eba64e-display-state-galleries.md)
- [#c67190eecdcd — Navigation history view and general undo](backlog/c67190eecdcd-history-view-and-undo.md)
- [#17407c76748d — Sequenced sound playback: mixing, multitrack, tuned samples, arrangement](backlog/17407c76748d-sequenced-sound.md)
- [#6baaa294f0e3 — Filter-pattern `db_query` extension](backlog/6baaa294f0e3-filter-pattern-query.md)
- [#85dab90987ce — AVET backfill and purge seam in `Checkout::apply`](backlog/85dab90987ce-avet-backfill-purge.md)
- [#fa727d658503 — Stdlib derived-vocabulary migration into glossary clauses](backlog/fa727d658503-stdlib-derived-vocab.md)
- [#451b93c51f44 — Namespace migration: glossary backfill, `db.namespace` attrs, enforcement](backlog/451b93c51f44-namespace-migration.md)
- [#8b169fa73ac7 — Vocabulary placement sweep](backlog/8b169fa73ac7-vocabulary-placement-sweep.md)
- [#2c60792efa1b — Branch and commit language surface](backlog/2c60792efa1b-branch-commit-surface.md)
- [#2f6c78a9f45e — Two-parent merge arm in `Checkout`](backlog/2f6c78a9f45e-two-parent-merge.md)
- [#9b28019e3007 — Interleaved section children](backlog/9b28019e3007-interleaved-sections.md)
- [#9f6564b08c43 — Confirm the ADR-0051 gate on real Safari](backlog/9f6564b08c43-safari-gate.md)
- [#f33dfa488972 — Measurement and wrap primitives; doc-view self-host](backlog/f33dfa488972-measure-wrap-doc-view.md)
- [#9ea9e3f075cb — Slideshow deck polish](backlog/9ea9e3f075cb-slideshow-polish.md)
- [#4a923d80217f — Component feedback and tag hygiene](backlog/4a923d80217f-component-feedback-tags.md)
- [#f5db5951f7b7 — Sound composition vocabulary](backlog/f5db5951f7b7-sound-composition-ops.md)
- [#611137e47346 — Runtime fixtures: the table view and the route corpus](backlog/611137e47346-runtime-fixture-remainders.md)
- [#57f61046668f — Go-to-definition tier 2: session-backed resolution, references, rename](backlog/57f61046668f-goto-definition-tier2.md)
- [#9a46bfeacfcd — Enforce declared `db.attr.type` on writes](backlog/9a46bfeacfcd-db-attr-type-enforcement.md)
- [#9b0f26e54fbf — `demo.morph.close` selection decline for sub-board parents](backlog/9b0f26e54fbf-sub-board-close-selection.md)

### Dormant — reopen on trigger

- [#36c5be926f5f — Whether the `ui.board` pun's default flips](backlog/36c5be926f5f-board-pun-default.md)
- [#5d4e7ff43190 — Top-level `{…}` REPL input as entry notation](backlog/5d4e7ff43190-repl-entry-notation.md)
- [#a690af7f3e20 — Create-and-mount skeleton and the view constructor clause](backlog/a690af7f3e20-create-mount-skeleton.md)
- [#7e2c3f7c8e7c — The unlogged session overlay](backlog/7e2c3f7c8e7c-unlogged-session-overlay.md)
- [#ff85b09bc78a — Bytecode compiler and DB-resident cache](backlog/ff85b09bc78a-bytecode-compiler.md)
- [#8241073ab66c — Off-viewport culling](backlog/8241073ab66c-off-viewport-culling.md)
- [#148c2cdb64d3 — Playback transport deferrals: per-player, reload continuation, completion](backlog/148c2cdb64d3-playback-transport-deferrals.md)
- [#bf8f9c7472b1 — Indexed bitmap encodings and PNG codecs](backlog/bf8f9c7472b1-bitmap-indexed-codecs.md)
- [#dfb8e01863dc — IME and paste text events](backlog/dfb8e01863dc-text-ime-paste.md)
- [#54a86e9ad06d — Per-board theme override](backlog/54a86e9ad06d-per-board-theme.md)
- [#b60f49d89bcd — Bytes operation remainder](backlog/b60f49d89bcd-bytes-remainder.md)
- [#bb78b8dcf17b — Markdown injection grammar for the VSCode extension](backlog/bb78b8dcf17b-vscode-markdown-injection.md)
- [#644fbc003444 — Browser-local provisional text echo](backlog/644fbc003444-provisional-text-echo.md)
- [#5cf125b7e61d — Per-section routing and handler props](backlog/5cf125b7e61d-routing-handler-props.md)
- [#66e633813164 — Ellipsis in clipped cells](backlog/66e633813164-cell-ellipsis.md)
- [#b07adca05ae0 — Per-event `song` entities](backlog/b07adca05ae0-per-event-song-entities.md)

## Architecture Decision Summary

The core (language + DB engine + view logic) is planned as a platform-neutral Rust crate. Deployment — a Rust server with a JS client, versus the Rust core compiled to WASM running in the browser — is deliberately deferred. See [ADR-0001](adr/0001-architecture-deferred.md) for the comparison, recommendation, and decision criteria.
