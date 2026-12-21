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

## Subsystem Docs

- [Language](language.md) — values, boxes, clauses, collections, control flow, dynamic scope.
- [Database](database.md) — EAVT log, commits and branches, idents, types, code-as-data, commands.
- [Browser](browser.md) — views, morphs, boards, screen, rendering and events.

### Cross-cutting docs

- [Standard Library](stdlib.md) — the standard value types (time, structured text, errors, parsing, spans, bytes, ids, geometry, randomness, streams).
- [Testing](testing.md) — the test-tier policy: `.mnt` unit tests, the screenshot suites, browser e2e, and the conventions binding them (determinism, conformance by construction, equivalence criteria).

## Glossary

Quick reference only; canonical names and full definitions live in the authoritative standard library under [`mnt/stdlib/`](../mnt/stdlib/) (`core.mnt`, `db.mnt`, `ui.mnt`, `media.mnt`, `repl.mnt`); the demo data lives in [`mnt/demo.mnt`](../mnt/demo.mnt).

### Language

- **value** — An immutable datum: primitive, box, list, map, or database entity; ground and totally ordered.
- **box** — A compound value: an id plus an ordered list of items; used for both data and calls.
- **list** — An immutable ordered collection.
- **map** — An immutable sorted map/set; keys are ground at insertion.
- **clause** — A predicate definition: parameter list head plus a body of predicates; anonymous literals capture lexically.
- **predicate** — A call form with zero or more solutions, evaluated with backtracking and concurrency.

### Database

- **entity** — The unit of stored state: the subject of a set of datoms.
- **attr** — Defines an attribute's value types, index membership, and constraints.
- **datom** — One stored fact: entity, attribute, value, transaction, and assert/retract op.
- **index** — The same datoms keyed in different orders (EAVT, AEVT, AVET, VAET); a membership declaration, not a constraint.
- **schema** — A set of related attrs that may belong to an entity.
- **constraint** — An integrity rule enforced at transaction boundaries, distinct from an index.
- **type** — A declarative type expression (data, not a program) or a schema marker for same.
- **shape** — The positional type expression list of a box-valued entity, one per arity.
- **ident** — A code-facing symbol mapping a human-readable name to a database id; code uses names, storage holds ids.
- **label** — An optional display name for an entity, distinct from the code-facing ident and the prose doc; labels may collide and are never resolved by name.
- **command** — A message that, when approved, produces a transaction and is recorded in it for undo.
- **transaction** — The unit of database mutation: a set of datoms plus its triggering command.

### Browser

- **screen** — The viewport panning over the presented board; screen-parented morphs are fixed chrome, always windowed (bar, gapped ring, label, machinery move/resize) and always interactive. Screens are real entities with viewport/pan/theme/board/mode/selection/history/hidden state; the active one is marked by the at-most-one `ui.screen.active` attr (absent = `ui.screen.root`) and swapped through `ui.screen.activate`; roster membership is `db.schema(ui.screen())`.
- **board** — A document entity: a 2D space whose morphs the viewport pans over; extent derived from content.
- **morph** — The visible representation of a value: value, view, position, parent, and optional extra data.
- **view** — Code that produces a UI for values of a type.
- **section** — A scene node of the display protocol: position, size, ordered children, capture set, id; lower-level than a morph. The machinery adds window bars and gapped resize rings as sibling sections around windowed morph frames.
- **event** — A routed input value: capture sets name event kinds, delivery adds payload.
- **picker** — The standard row-menu view (`ui.picker()`), configured per morph by its rows query, optional pick command, label clause, mark query, and optional column count; mounts through `ui.picker.mount` and picks through `ui.picker.run` in one stamped transaction. Menus are palette-marked (never self-select and never appear in the morph roster).
- **inspector** — The pane showing the presented screen, board, selection, view, and the selected view's own editor section; its fixed tier is the mode toggle, screen picker, board/history picker, back/home/forward, new/find/undo, a rule, the value picker + `edit`, put/copy/close, the view picker + `+`, and the extension below. Pickers navigate (screen activate, history navigate, morph select, view re-point); `edit` opens the selected morph's entity editor and `+` adds a presentation. A screen window with the machinery bar replacing its retired hand-rolled grip band.
- **mode** — The screen's board-layer interaction tool: browse (board morphs are plain view-interactive), select (board morphs join the windowed posture — bar, gapped ring, machinery select/move/resize — while views stay interactive), or marquee (the same windowed posture, with an empty-plane band selecting members); screen chrome is windowed in every mode and views never read the mode.
- **selection** — The screen's card-many `ui.screen.selected` set (one datom per picked value, absent = empty), written by the `ui.screen.select` command family (replace/set/toggle/clear); the marquee tool's band commits through it, the machinery rings every selected morph ref, and the inspector fans selection-level commands out under one stamp. A portable `ui.selection` snapshot (card-many `ui.selection.morph` membership, no geometry) is minted only by the tear-off gesture and rendered by its punned view.
- **Commit** — The editor gesture that promotes a draft buffer into its subject (the draft→subject write: `string.editor.submit`, `db.entity.commit`); distinct from a transaction **commit**, the stamped database write every gesture rides.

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
- [0082 — The basic editors — `value.editor`, the editable `db.entity` table, `string.parse.value`, and the inspector's create actions](adr/0082-basic-editors.md)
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
- [0142 — The drop clause and the release rule — `ui.view.drop` the pure single-solution acceptance clause, the deepest containing frame resolves the release, `ui.morph.spawn` the standard writer, the standard `db.entity` table the reference consumer](adr/0142-the-drop-clause-and-the-release-rule.md)
- [0143 — The morph drop — a select-mode morph drag's release runs the deepest frame's drop clause with the dragged morph's value, acceptance consuming the gesture, every decline falling through to placement](adr/0143-the-morph-tear.md)
- [0144 — The view inspector clause — `ui.view.inspector`/`ui.view.inspector_handle` the trait's fourth and fifth clauses, extension-local coordinates, the dispatch fallback, the select-mode liveness argument, the ADR-0080 boundary restated](adr/0144-the-view-inspector-clause.md)
- [0145 — The pane extension — the tall morph and the short background, EXT 128, the seed-time growth and the viewport amendment to ADR-0083, the ADR-0057 dither acceptance, the no-resize-machinery stance](adr/0145-the-pane-extension.md)
- [0146 — The db.command editor — the label field and the style picker, the buffer on the edited morph, `db.command.edit`/`submit` and the declaration-guarded `ui.view.param.set`](adr/0146-the-db-command-editor.md)
- [0147 — The cell — `ui.button.cell` the roster's who-line component: the square-cornered bordered card, the dynamic content beside the fixed tag, the section-clip clipping policy, the gallery exhibits](adr/0147-the-cell-preset.md)
- [0148 — The pane re-flow and the one-number migration — the sketch's rows pinned as numbers (fixed height 208, the toolbar-order nav row, find's seat), the params/geometry lines shed knowingly, the empty state the cells themselves, the mount origin the one number, the viewport re-derived 480×354](adr/0148-the-pane-reflow-and-the-one-number-migration.md)
- [0149 — The cell actions — the value cell's branching `demo.value.edit` (retired by ADR-0290; entity values now open the `db.entity` table), the view cell absorbing view as, edit morph's re-key, find's captureless seat, the dispatch roster](adr/0149-the-cell-actions.md)
- [0150 — The history menu — the board cell's menu over the maintained `ui.screen.history` datom, the whole stack with the current row marked, the one-batch pick (move + close), the #c67190eecdcd relationship stated (now a `ui.picker` config; ADR-0210/0211)](adr/0150-the-history-menu.md)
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
- [0169 — The theme gallery — five authored palettes on `demo.board.theme`, the reach buttons, and the one new golden](adr/0169-the-theme-gallery.md)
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
- [0186 — The split view row — the narrowed `view` cell (84 wide) and the `+` mini action in the same 112-pixel band, one dispatch clause per control, the 18/19 child count, both screen goldens re-blessed, and the pane height, extension origin, and viewport unmoved](adr/0186-the-split-view-row.md)
- [0187 — View as to add — one picker with a per-morph intent marker, a shared mount walk, `demo.morph.view.add` beside `demo.morph.view.as`, and `demo.view.as.add` composing the standard create writer for a fresh presentation at the menu's frame, value + view only (the intent marker is now `ui.picker.select` config; ADR-0210/0211)](adr/0187-view-as-to-add.md)
- [0188 — Browser boot feedback — shell-local phase status, a CSS-only indeterminate mark, a boot placeholder over the empty frame, failure text in the chrome, and unchanged first-paint readiness/build-stamp semantics](adr/0188-browser-boot-feedback.md)
- [0189 — The `db.label` display label — universal optional attr, total display/ident helpers, opt-in qualified form, command-label migration, and ADR-0155's board-title closure](adr/0189-db-label-vocabulary.md)
- [0190 — Surface-derived chrome shadows — the `ui.rect.surface` marker, the unique-surface walk, radius inheritance via inline shadow style, the morph-frame fallback, and the deferred multiple/clipped surfaces (superseded by ADR-0260)](adr/0190-surface-derived-chrome-shadows.md)
- [0192 — Shared immutable task read views — `Arc<Checkout>` with copy-on-write on the task's own write, rollback isolation, and the deferred scheduler clone costs](adr/0192-shared-task-read-view.md)
- [0193 — The loader's one basis-ident scan, the single-load golden seam, and the test-performance measurement record](adr/0193-loader-basis-scan-and-golden-seam.md)
- [0194 — Test-performance work meters and ignored timing probes — deterministic budget assertions on work counts, timing only through `#[ignore]` probes](adr/0194-test-perf-work-meters.md)
- [0195 — Entry rendering and the reference policy — `db.entity.entry`, the deterministic entry text, and loud refusal of unrenderable references](adr/0195-entry-rendering-and-reference-policy.md)
- [0196 — The board export walk — `ui.board.export`, board-first entity-id order, and the morph descendant closure](adr/0196-board-export-walk.md)
- [0197 — Derived-vocabulary enablers — ground/type introspection, predicate arity, byte-exact string find/slice, and bytes construction with bitwise ops](adr/0197-derived-vocab-enablers.md)
- [0198 — The quick derived-vocabulary roster and the updated builtin tier boundary — twenty predicates to glossary clauses, parity, and the must-native boundary](adr/0198-quick-roster-tier-boundary.md)
- [0200 — Doc views and doc browsing — `db.doc.view`, the passive value view, and the entity subject rule](adr/0200-doc-views-and-doc-browsing.md)
- [0201 — Doc link regions, live link wrapping, and the in-place browse re-point](adr/0201-doc-links-and-browse-interaction.md)
- [0202 — Doc link clicks open a screen-level morph; drags tear off under `value()`](adr/0202-doc-link-opening-and-value-drag.md)
- [0205 — Undo as a surgical compensating transaction — `db.tx.undo`, the three-way algebra, and the post-tx merge base](adr/0205-undo-semantics.md)
- [0206 — The engine read surfaces — contractual log order, tx-scoped datoms, as-of reads, and the stamped timestamp](adr/0206-db-tx-read-surfaces.md)
- [0207 — The history view and the one-gesture undo](adr/0207-history-view-and-undo-gesture.md)
- [0210 — The standard picker view — `ui.picker()` configured per morph by four declared params: rows query, optional select command, label clause, mark query; the completion walks, row walk, hit test, registry placement, and empty-card degradation](adr/0210-the-standard-picker-view.md)
- [0211 — Picker mount, close, and one-stamp picks — `ui.picker.mount`, `ui.morph.close_batch`, and `ui.picker.run`; the pick-command reshape ledger and one-stamp undo/audit](adr/0211-picker-mount-and-one-stamp-picks.md)
- [0213 — The color constructor and the create-and-mount skeleton — `demo.morph.new.color`'s opaque-black `color.rgba` default, the shared `demo.create.mount` cascade/writer skeleton, and the merged six-row menu geometry](adr/0213-the-color-constructor-and-the-create-and-mount-skeleton.md)
- [0214 — The theme constructor — `demo.morph.new.color.theme`'s slots-only duplicate of the active theme, the `color.theme.default` fallback, the view's `db.label_of` identity read, the six-row menu geometry, and the drop/undo loop](adr/0214-the-theme-constructor.md)
- [0216 — The pattern view — the punned tile-specimen card, the `pattern.scale` zoom param, the shared `pattern.view.tiles` geometry, the empty-card degrade, and the pinned classic-Mac packing](adr/0216-the-pattern-view.md)
- [0217 — The pattern editor — the `pattern.get`/`pattern.set`/`pattern.fill` bit builtins, the single-ink click/drag gesture, the demo tile editor and its golden](adr/0217-the-pattern-editor.md)
- [0218 — The pattern constructor — the two-field form, the shared `demo.create.mount` skeleton, the bounded square size, the blank product, and the in-place transform to the editor](adr/0218-the-pattern-constructor.md)
- [0221 — The REPL session constructor — `demo.morph.new.repl.session`'s `demo.repl.session` blank pin, the punned-view mount, the seven-row menu geometry, and the multi-session review surface](adr/0221-the-repl-session-constructor.md)
- [0223 — The match-3 model — the board value, the pure derive roster, the seed discipline, and the two commands](adr/0223-the-match3-model.md)
- [0224 — The match-3 view — the punned board, the shared geometry, gap-click swaps, the overlay, the tileset picker, the games board, and the constructor](adr/0224-the-match3-view.md)
- [0225 — The ephemeral step phase — `ui.step`/`ui.section.step`, frame-child content selection, the per-section nonce-latched browser clock, dirty bands, reduced motion, and the match-3 playback](adr/0225-the-ephemeral-step-phase.md)
- [0226 — The theme2 encoding — a 2-bit theme-slot-index bitmap resolved at draw time](adr/0226-theme2-encoding.md)
- [0227 — The bitmap editor's declared params and inspector controls — the four params, encoding-split ink, the section's color/zoom/tool controls, EXT, and the board button retirement](adr/0227-bitmap-editor-params-and-controls.md)
- [0228 — The palette entity and the swatch-grid view — an ordered rgba8 list plus stored query, declared rows/target params, and the shared cell geometry](adr/0228-the-palette-entity-and-grid.md)
- [0229 — The palette mount and one-stamp pick — demo.palette.open, the mode handoff, and the ui.view.param.set pick through ui.picker.run](adr/0229-the-palette-mount-and-pick.md)
- [0230 — The standard library under `mnt/` — the split layout, the multi-source batch loader, and the web ABI v2 bundle](adr/0230-stdlib-relocation-and-multi-source-load.md)
- [0231 — The display-loop wake and the ambient read — non-transaction render triggers and the seeded render environment](adr/0231-the-display-loop-wake-and-the-ambient-read.md)
- [0232 — The clock view and the constructor — the seeded `demo.clock` morph, `demo.board.clock`, the seed-stamped goldens, and the ninth registry row](adr/0232-the-clock-view-and-the-constructor.md)
- [0233 — The looping step phase — wrap mode on `ui.step`, the resting frame, and the bitmap-frames helper](adr/0233-the-looping-step-phase.md)
- [0234 — The palette cycle phase — `ui.section.cycle`, paint-time slot rotation, and the theme2 specimens](adr/0234-the-palette-cycle-phase.md)
- [0235 — The source formatter — structured trivia, forward comment attachment, and column-mode layout of `.mnt` sources](adr/0235-source-formatter.md)
- [0236 — Source formatter implementation clarifications — hard-separator safety, delimiter hugs, and paragraph-broken clause attrs](adr/0236-source-formatter-implementation-clarifications.md)
- [0238 — The diagnostics model and the static lint — spanned diagnostics, named rules, and comment-directive suppression](adr/0238-diagnostics-and-lint.md)
- [0241 — K&R hugging for all-composite call arguments — the shared-line comma regime](adr/0241-kr-hugging.md)
- [0243 — The splat lint rules — `splat-slot` and `splat-idiom`](adr/0243-splat-lint-rules.md)
- [0245 — The `try`/`or` guard chain — `or` as the seventh hard keyword](adr/0245-try-or-chain.md)
- [0247 — The soft-wrapped multiline field — the wrap/line observation seam and `ui.field.multiline`](adr/0247-the-multiline-field.md)
- [0248 — `ui.input.multiline` and `string.editor` — Commit/Reset in the inspector and field-local scroll](adr/0248-the-string-editor.md)
- [0249 — Text paste ingress — `ui.event.text` and `EventKind::Text`](adr/0249-text-paste-ingress.md)
- [0250 — The machinery window bar and the gapped resize ring](adr/0250-window-bar-and-ring.md)
- [0251 — The layered posture — select mode as the board tool, screen chrome always windowed](adr/0251-layered-posture.md)
- [0252 — The interactive delivery — mask inversion, frame press posture, and split selection timing](adr/0252-interactive-delivery.md)
- [0253 — Type boards and doc captions — the demo re-boarded around its vocabulary, `demo.doc` retired for `db.doc.view` with card/heading/body style params](adr/0253-type-boards-and-doc-captions.md)
- [0254 — The `db.doc.view` parameter contract — card/heading/body style params, derived header band, and ADR-0200/0091 amendments](adr/0254-doc-view-param-contract.md)
- [0255 — Caption conventions — subject prose, mechanical `demo.caption.*` renderers, labels, and geometry](adr/0255-caption-conventions.md)
- [0256 — The type-board rename and merge map — board/morph renames, dissolutions, new boards, and golden re-pathing](adr/0256-type-board-rename-and-merge-map.md)
- [0257 — The window bar label — a layered name walk](adr/0257-window-bar-label-name-walk.md)
- [0258 — Pan scroll slack — half a viewport of reachable board past the content](adr/0258-pan-scroll-slack.md)
- [0259 — The caption header style](adr/0259-caption-header-style.md)
- [0260 — Outset chrome shadows — the ring-bounds L, 4 px visible outset, the chrome-only capture-nothing sibling, and the `ui.rect.surface` retirement](adr/0260-outset-chrome-shadows.md)
- [0261 — The post-commit fit pass — the trigger seam, the `ui.section.extent` measure, the `demo.inspector.fit` writer, and ADR-0145's deferred height question resolved](adr/0261-the-post-commit-fit-pass.md)
- [0262 — The fit geometry — floor 190, the viewport-budget cap, the seed retirement for both chrome morphs, the viewport stance, and the golden/test churn inventory](adr/0262-the-depth-fit-geometry.md)
- [0264 — Undo grouping — logged transaction groups, deterministic text bursts, and span compensation](adr/0264-undo-grouping.md)
- [0265 — Transaction groups and span undo — `db.tx.group`, grouped execute/commit, and `db.tx.undo.group`](adr/0265-transaction-groups-and-span-undo.md)
- [0266 — Text bursts and gesture tokens — the shared deterministic burst helper](adr/0266-text-bursts-and-gesture-tokens.md)
- [0267 — History undo-unit rows — collapsed group rows and aggregate labels](adr/0267-history-undo-unit-rows-and-labels.md)
- [0270 — The view-param inspector pass — the adjustable contract, the inventory, and the excluded families](adr/0270-the-view-param-inspector-contract.md)
- [0271 — The standard-view param inspector sections — geometry, the style pickers, and the test and golden record](adr/0271-standard-view-param-inspector-sections.md)
- [0273 — The zero-delta tear click — click-capturing drag-stamped sections keep their click](adr/0273-the-zero-delta-tear-click.md)
- [0277 — The tear-off landing policy — screen-parented default, decline falls through to the screen spawn, `ui.morph.spawn`'s parent union](adr/0277-the-tear-off-landing-policy.md)
- [0278 — The tear-off sizing policy — `ui.view.tear.size`, per-stamp override, bounds fallback, and the ghost-grow anchor](adr/0278-the-tear-off-sizing-policy.md)
- [0279 — The morph scroll offset — the scrolling section, machinery's wheel commit, and the virtualizing read](adr/0279-the-morph-scroll-offset.md)
- [0280 — The scroll thumb — bar-style reuse and the shadow L's right and bottom outset strips, per overflowing axis](adr/0280-the-scroll-thumb.md)
- [0281 — Wheel plumbing and extent measurement — assembly-time bounding walk, wire scroll state, and the settle commit](adr/0281-wheel-plumbing-and-extent.md)
- [0282 — The picker roster under the standard scroll — no header, viewport-capped mount, and marked-row reveal](adr/0282-the-picker-roster.md)
- [0283 — The editable entity table — whole-table draft, cell chrome, focus, and preserved tear sources](adr/0283-the-editable-entity-table.md)
- [0284 — Draft vocabulary and Commit — rows/focus/error params, state moves, and the set-replace diff](adr/0284-draft-vocabulary-and-commit.md)
- [0285 — The attr picker and inspector actions — roster, mount/pick, and the 136×92 extension card](adr/0285-attr-picker-and-inspector-actions.md)
- [0286 — Drops write the draft — drop acceptance checks the draft attr and writes a draft cell](adr/0286-drops-write-the-draft.md)
- [0287 — Commit errors and verification — live parse/type marks, caught constraint rejection attribution, and undo](adr/0287-commit-errors-and-verification.md)
- [0288 — Verification, goldens, and deferred boundaries for the editable table](adr/0288-verification-goldens-and-deferrals.md)
- [0289 — The active screen — a stored marker, a swap command, and the driver read seam](adr/0289-the-active-screen.md)
- [0290 — The inspector hierarchy — pickers navigate, edit routes mutate, and the fixed tier re-flows](adr/0290-the-inspector-hierarchy.md)
- [0291 — The morph picker roster — the selectable closure, grid density, and the pick that only selects](adr/0291-the-morph-picker-roster.md)
- [0292 — Cell drag/drop — re-draggable references and per-region pane drops](adr/0292-the-cell-drag-drop.md)
- [0293 — The screen picker — the roster row, the mark, and the activation pick](adr/0293-the-screen-picker.md)
- [0294 — Schema edge discipline — cases join once, the metaschema bridges `db.type`, `predicate()` joins the grammar](adr/0294-schema-edge-discipline.md)
- [0295 — Declared `db.attr.type` enforced on writes](adr/0295-declared-attr-type-enforcement.md)
- [0296 — `.mnt` test fixtures — generic `test.*` helpers, domain fixtures beside their subjects, demo worlds, and the constructor boundary](adr/0296-mnt-test-fixture-taxonomy.md)
- [0298 — Named type aliases — `db.type.alias` target data, transparent dereference, cycle guards, and `text.runs`](adr/0298-named-type-aliases.md)
- [0300 — The standard-scroll consumer contract and the scrollable entity table — fixed-chrome siblings, content coordinates, extent carriers, hit-test mapping, lifecycle writes, and the armed table body](adr/0300-standard-scroll-consumer-contract.md)
- [0301 — The scrollable bitmap — scaled content wrapper, fitted-image fall-through, per-axis thumbs, and the `bitmap.scale.set` clamp writer](adr/0301-the-scrollable-bitmap.md)
- [0302 — The fixed-input scrolling REPL transcript — extent spacer, boundary tail-follow, and fixed-sibling fall-through](adr/0302-the-fixed-input-scrolling-repl.md)
- [0303 — Blessing the editable entity table as the standard `db.entity` view](adr/0303-the-blessed-entity-table.md)
- [0304 — Retirement inventory, re-point sites, and test/golden migration for the entity table](adr/0304-retirement-and-repoint-inventory.md)
- [0305 — Rewriting ADR-0082, affected-record amendments, docs, and backlog close](adr/0305-adr-0082-rewrite-and-doc-coherence.md)
- [0306 — Namespace schema marker, immediate-parent enforcement, and the `db.namespace` predicate](adr/0306-namespace-enforcement-surface.md)
- [0307 — Namespace node backfill, corpus schema markers, and dynamic promotion](adr/0307-namespace-corpus-and-dynamic-coverage.md)
- [0308 — Namespace rule name, diagnostic ownership, docs, and enforcement tests](adr/0308-namespace-lint-docs-and-enforcement-tests.md)
- [0309 — The route-corpus fixture roster — fixture real trees, the closed demo-tree exception, and the amendment record](adr/0309-the-route-corpus-fixture-roster.md)
- [0310 — Ordered paint — a child-slot draw op, legacy-compatible `Draw`, and the single compositor walk](adr/0310-ordered-paint-list.md)
- [0311 — Section-only paths and mixed-child deltas](adr/0311-section-paths-and-mixed-deltas.md)
- [0312 — Interleaving acceptance, docs, verification level, and closeout](adr/0312-interleaving-tests-docs-closeout.md)
- [0313 — Selection sets, the select command family, and the portable `ui.selection`](adr/0313-selection-sets-and-commands.md)
- [0314 — The marquee tool, gesture-time shift, and the drawn mode glyphs](adr/0314-marquee-mode-and-shift.md)
- [0315 — Selection fan-out commands and the inspector's selection tier](adr/0315-fan-out-and-inspector-tier.md)
- [0316 — Selection demo exhibits, docs, and the declared golden drift](adr/0316-selection-demo-docs-and-goldens.md)
- [0317 — Thumb dragging — the captured scrub thumb, track arithmetic, and release commit](adr/0317-thumb-dragging.md)
- [0318 — Drag-to-scroll — the modifier/middle-button content drag](adr/0318-drag-to-scroll.md)
- [0319 — View-intercepted scroll — the explicit capture, proposed-offset delivery, and standard write helpers](adr/0319-view-intercepted-scroll.md)
- [0320 — Per-region offsets — keyed region membership, stable keys, and multi-region routing](adr/0320-per-region-offsets.md)
- [0321 — Line-quantized field feel — the field-local snap opt-in and shared line boundary](adr/0321-line-quantized-wheel.md)

## Backlog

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
- [#c88d6bfabee2 — Source-level id references for pinned entries](backlog/c88d6bfabee2-source-id-references.md)
- [#b01d8d281334 — Bytes hex and base64 codecs as glossary clauses](backlog/b01d8d281334-bytes-codecs-clauses.md)
- [#109207044a13 — Parser combinators as glossary clauses](backlog/109207044a13-parser-combinators-clauses.md)
- [#bedd1266cb7c — Bitmap and sound media predicates as glossary clauses](backlog/bedd1266cb7c-media-predicates-clauses.md)
- [#aece28bbfde4 — List sort and map mutation as glossary clauses](backlog/aece28bbfde4-list-sort-map-mutation-clauses.md)
- [#c9bc270d6192 — String trim family as glossary clauses](backlog/c9bc270d6192-string-trim-clauses.md)
- [#b49094bc4d8e — Undo and redo shortcut targeting over the command log](backlog/b49094bc4d8e-undo-shortcut-targeting.md)
- [#3a4195f91b4b — Read-then-retract-or-assert batch helper](backlog/3a4195f91b4b-read-then-set-batch-sugar.md)
- [#8b865df6910d — The db.query create-and-edit surface (the stored-query editor)](backlog/8b865df6910d-db-query-editor.md)
- [#7ebf5c6409b2 — Command-button entropy: a seeded deal button](backlog/7ebf5c6409b2-command-button-entropy.md)
- [#a6e571bd7d5f — Bitmap editor brush size](backlog/a6e571bd7d5f-bitmap-editor-brush-size.md)
- [#9a259913ecde — Bitmap editor brush pattern](backlog/9a259913ecde-bitmap-editor-brush-pattern.md)
- [#53ca7e9d13d1 — Bitmap editor eyedropper](backlog/53ca7e9d13d1-bitmap-eyedropper.md)
- [#986c9d4ac6ca — The opt-in .mnt spelling normalizer](backlog/986c9d4ac6ca-spelling-normalizer.md)
- [#ac4fdc251475 — DB-resident source formatting and editor format commands](backlog/ac4fdc251475-source-format-command.md)
- [#7fd125ee7bd3 — Doc layout source map: selectable rich docs and value drop targets](backlog/7fd125ee7bd3-doc-layout-source-map.md)
- [#3b636c2883bd — Structured-text editing for db.doc: edit model and operations](backlog/3b636c2883bd-structured-text-editing.md)
- [#2f77a0446d1a — Text clipboard copy/cut and modifier-chord forwarding](backlog/2f77a0446d1a-text-clipboard-chords.md)
- [#11420cbb9e00 — The inspector's fixed-pane shrink and the mid-slot question](backlog/11420cbb9e00-pane-shrink-mid-slot.md)
- [#1919725c98bb — Derive screen navigation history from the command log](backlog/1919725c98bb-browse-history-from-command-log.md)
- [#85ca66ec3ac0 — The inspector board picker: the all-boards roster](backlog/85ca66ec3ac0-board-picker-all-boards.md)
- [#4b847d8f8318 — Entity table attr-column drag gesture](backlog/4b847d8f8318-entity-table-column-drag.md)
- [#2088e9f8ca9d — Datalist/combobox unification for the attr picker](backlog/2088e9f8ca9d-datalist-combobox-unification.md)
- [#894f017b51f9 — Screen creation and management: authoring new screens and chrome](backlog/894f017b51f9-screen-creation.md)
- [#b0296afe9c8d — Selection ordering and z-order operations](backlog/b0296afe9c8d-selection-ordering-z-order.md)

### Decided, not built

- [#ef65b52d7bf8 — Deeper glossary validation](backlog/ef65b52d7bf8-validator-depth.md)
- [#1014f622dab4 — Morph view editing: in-palette re-pointing fields](backlog/1014f622dab4-morph-view-editing.md)
- [#9fa660eba64e — Display-state galleries: focus, hover, and the caret](backlog/9fa660eba64e-display-state-galleries.md)
- [#c67190eecdcd — Navigation history view and general undo](backlog/c67190eecdcd-history-view-and-undo.md) — history view and per-row undo landed (ADR-0205/0206/0207); navigation remainders only
- [#17407c76748d — Sequenced sound playback: mixing, multitrack, tuned samples, arrangement](backlog/17407c76748d-sequenced-sound.md)
- [#6baaa294f0e3 — Filter-pattern `db_query` extension](backlog/6baaa294f0e3-filter-pattern-query.md)
- [#8b169fa73ac7 — Vocabulary placement sweep](backlog/8b169fa73ac7-vocabulary-placement-sweep.md)
- [#2c60792efa1b — Branch and commit language surface](backlog/2c60792efa1b-branch-commit-surface.md)
- [#2f6c78a9f45e — Two-parent merge arm in `Checkout`](backlog/2f6c78a9f45e-two-parent-merge.md)
- [#9f6564b08c43 — Confirm the ADR-0051 gate on real Safari](backlog/9f6564b08c43-safari-gate.md)
- [#f33dfa488972 — Measurement and wrap primitives; doc-view self-host](backlog/f33dfa488972-measure-wrap-doc-view.md)
- [#9ea9e3f075cb — Slideshow deck polish](backlog/9ea9e3f075cb-slideshow-polish.md)
- [#4a923d80217f — Component feedback and tag hygiene](backlog/4a923d80217f-component-feedback-tags.md)
- [#f5db5951f7b7 — Sound composition vocabulary](backlog/f5db5951f7b7-sound-composition-ops.md)
- [#57f61046668f — Go-to-definition tier 2: session-backed resolution, references, rename](backlog/57f61046668f-goto-definition-tier2.md)
- [#15d60e2faf4a — Board export delivery: file write, export command, clipboard, download](backlog/15d60e2faf4a-board-export-delivery.md)
- [#0fa024f55ef2 — Doc link resolver and affordance cues: external targets, hover, cursor, and accept feedback](backlog/0fa024f55ef2-doc-link-affordances.md)
- [#bd45163454d5 — In-view undo conflict resolution and dangling-reference hints](backlog/bd45163454d5-undo-resolution-surface.md)
- [#45a7b437cf9d — Promote the morph close command to standard vocabulary](backlog/45a7b437cf9d-morph-close-command.md)
- [#a9db5b59d14c — The bitmap resize form and bitmap.blit content transforms](backlog/a9db5b59d14c-bitmap-resize-form.md)
- [#3a91096fcdc6 — Palette authoring and swappable rgba8 palettes](backlog/3a91096fcdc6-palette-authoring.md)
- [#1ae114b06ae4 — Window chrome remainder: close box, z-order controls, and cursor affordances](backlog/1ae114b06ae4-window-chrome-remainder.md)
- [#370f88a12d6c — History group rows: per-member expansion](backlog/370f88a12d6c-history-per-member-expansion.md)
- [#0bc4de95e55b — The find seat's omnibox: enumerate and create from existing values](backlog/0bc4de95e55b-find-omnibox.md)
- [#94f57b4d9dd7 — Board templates — instantiate a marked board as a closure copy with an identity map](backlog/94f57b4d9dd7-board-templates.md)
- [#573a7441c849 — Test fixture remainder: remaining inline setups and niche worlds](backlog/573a7441c849-test-fixture-remainder.md)
- [#cea9df328b7b — Selection group drag handle and union outline](backlog/cea9df328b7b-selection-group-drag-handle.md)
- [#af7054013e4d — Query view multi-row selection affordance](backlog/af7054013e4d-query-multi-row-affordance.md)

### Dormant — reopen on trigger

- [#36c5be926f5f — Whether the `ui.board` pun's default flips](backlog/36c5be926f5f-board-pun-default.md)
- [#5d4e7ff43190 — Top-level `{…}` REPL input as entry notation](backlog/5d4e7ff43190-repl-entry-notation.md)
- [#a690af7f3e20 — Create-and-mount skeleton and the view constructor clause](backlog/a690af7f3e20-create-mount-skeleton.md)
- [#7e2c3f7c8e7c — The unlogged session overlay](backlog/7e2c3f7c8e7c-unlogged-session-overlay.md)
- [#ff85b09bc78a — Bytecode compiler and DB-resident cache](backlog/ff85b09bc78a-bytecode-compiler.md)
- [#8241073ab66c — Off-viewport culling](backlog/8241073ab66c-off-viewport-culling.md)
- [#148c2cdb64d3 — Playback transport deferrals: per-player, reload continuation, completion](backlog/148c2cdb64d3-playback-transport-deferrals.md)
- [#bf8f9c7472b1 — Indexed bitmap encodings and PNG codecs](backlog/bf8f9c7472b1-bitmap-indexed-codecs.md)
- [#dfb8e01863dc — IME text events](backlog/dfb8e01863dc-text-ime-paste.md)
- [#54a86e9ad06d — Per-board theme override](backlog/54a86e9ad06d-per-board-theme.md)
- [#b60f49d89bcd — Bytes operation remainder](backlog/b60f49d89bcd-bytes-remainder.md)
- [#bb78b8dcf17b — Markdown injection grammar for the VSCode extension](backlog/bb78b8dcf17b-vscode-markdown-injection.md)
- [#644fbc003444 — Browser-local provisional text echo](backlog/644fbc003444-provisional-text-echo.md)
- [#5cf125b7e61d — Per-section routing and handler props](backlog/5cf125b7e61d-routing-handler-props.md)
- [#66e633813164 — Ellipsis in clipped cells](backlog/66e633813164-cell-ellipsis.md)
- [#b07adca05ae0 — Per-event `song` entities](backlog/b07adca05ae0-per-event-song-entities.md)
- [#0121594caf87 — Collision-aware label display and generic label editing](backlog/0121594caf87-label-disambiguation-and-editing.md)
- [#e6748924f773 — Scheduler clone costs beyond the shared task view](backlog/e6748924f773-scheduler-clone-costs.md)
- [#3ca875db9c8b — Session roster and picker: reopen a session](backlog/3ca875db9c8b-session-roster-picker.md)
- [#f82f7013b200 — Promote demo.editor.bitmap to a standard bitmap.editor view](backlog/f82f7013b200-bitmap-editor-promotion.md)
- [#096560bef2f4 — Per-frame wake granularity](backlog/096560bef2f4-per-frame-wake-granularity.md)
- [#30e845d3b2a4 — A shared parent container schema family via db.schema.extends](backlog/30e845d3b2a4-parent-container-schema.md)
- [#6987dfba1175 — Parameterized type aliases](backlog/6987dfba1175-parameterized-type-aliases.md)
