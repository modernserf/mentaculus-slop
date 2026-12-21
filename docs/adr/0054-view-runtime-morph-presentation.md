# ADR-0054: The view runtime — morph presentation, the display loop, and the receiver context

- **Status**: Accepted
- **Date**: 2026-11-20

## Context

The browser vertical slice — WORKPLAN T7's stated goal, "one morph on a board driven by view code" — is decided everywhere except at its center. ADR-0010 fixed the display protocol (sections, published metrics, two-tier gestures, views as pure functions that re-run at commit time); ADR-0051 fixed the deployment (the machine in-worker, windows as message appliers, catch-up by log replay); ADR-0052 fixed the event vocabulary, routing, and focus, and explicitly deferred one piece: _the runtime establishes the receiving context (which provide catches which section's events) around the view invocation — the wiring that makes a rendered view's handler live across deliveries is the interactive-morphs follow-up_. ADR-0053 proved the text-editing gesture end to end against explicitly established provides, and its drift test is the shape the real runtime must mechanize.

What no record decides yet: what a **morph**, **board**, and **screen** are as database entities (browser.md defines the concepts; the glossary entries are doc-only); how a **view** is stored and invoked; when the machine re-renders; and how a routed event — addressed to a section id the runtime itself invented — finds its receiver. These are one decision, not four: the section-id ↔ invocation mapping (ADR-0052 decision 5's envelope rule) is owned by whatever assembles the scene, and the re-render policy is owned by whatever invokes the views.

Landed machinery this record builds on, none of which it changes:

- **The reconciler** (7.3) — element tree in, delta messages out; ids stable by tree position; first emission plus deltas paints bit-identically to a fresh full emission.
- **Clause values and `apply`** (ADR-0033) — stored clauses are values; `apply` calls them with bindings through the parameters only; the serialization records capture pairs, so a stored handler round-trips.
- **The interface-method pattern** (ADR-0016) — `db.error.message` is a predicate-typed attr implemented per case by a named clause item; the clause's head names the attr it becomes.
- **Send-through builtins** (ADR-0044 decision 3, ADR-0049) — `log` and `db.transact` dispatch as `use` sends to root-provided base handlers, heads reserved against user-clause split-brain.
- **The delivery shape** (ADR-0053's drift test) — one `provide` extent per event, a fresh pattern scope per delivery, the handler a try-chain over the event shapes.
- **Boot and the log** (ADR-0050) — the log is the storage; boot transactions carry deterministic epoch-zero ids; everything above the frames is replayed state.

The goal statement for this record: after it, the only work between "the machine renders a board of morphs" and "a browser shows it" is the ADR-0051 shell (WASM core, SharedWorker host, window client) — glue with no open design.

## Decision

Seven decisions, taken together. The recurring shape: the machinery owns the frame and the wiring; view code owns everything inside the frame; nothing here needs new engine machinery — the loop is runtime glue over landed pieces.

### 1. The state model: screen, boards, and morphs

Three schema entities join the glossary (the definitions live there once implemented; this record fixes their shape):

- **`screen`** — the root plane, a singleton entity minted in the boot seed under `db.ident` `ui.screen.root` (source-stable via the `db.id` pseudo-attr, ADR-0050). Attrs: `ui.screen.size` (a `size()`, cardinality one — the viewport, see decision 3) and `ui.screen.board` (a ref to the presented board, cardinality one; a command re-points it). Absent `ui.screen.board` renders an empty scene.
- **`board`** — a 2D layout plane; an empty schema marker for v1 (no attrs). Board geometry (size, offset, chrome) joins the gesture follow-up. Morphs point at boards; boards do not point at morphs.
- **`morph`** — the visible representation of a value. A morph entity carries five required attrs (cardinality one; requiredness via `db.schema.attr_required`, ADR-0020):

| Attr                | Type                                         | Meaning                                               |
| ------------------- | -------------------------------------------- | ----------------------------------------------------- |
| `ui.morph.value`    | `value()`                                    | The value the view renders.                           |
| `ui.morph.view`     | `ui.view()`                                  | The view entity that renders it.                      |
| `ui.morph.position` | `point()`                                    | Top-left in the parent's coordinates.                 |
| `ui.morph.size`     | `size()`                                     | The morph's frame size.                               |
| `ui.morph.parent`   | `union(ui.board(), ui.screen(), ui.morph())` | Exactly one parent (board, screen, or another morph). |

Anything else a view needs is **extra data**: additional attrs on the morph entity, named by the view's own vocabulary (`demo.editor.caret()`-style). Extra data is not a sub-model — it is ordinary entity attrs, read by the render clause and written by the handler through the standing command flow. Stored geometry is stdlib `point()`/`size()`, not the `ui.position`/`ui.size` protocol values; `ui.position.of`/`ui.size.of` convert at the frame boundary (the separation the glossary already draws). The param subset of extra data — the attrs a view's contract names, with their defaults — is declared as data on the view entity (`ui.view.param`, read through `ui.view.param.of`); [ADR-0080](0080-declared-morph-params.md) owns that contract.

The view-selection relationship is **explicit, not typed**: a morph names its view. browser.md's many-to-many type↔view relationship stays true — multiple views may target the same type, and a morph picks one — but there is no type-driven default-view registry in v1. Reopen trigger: the first inspector/drill-down UI that wants "the view for this value's type".

### 2. View entities: the render and handle clauses

A **view** is an entity carrying `db.schema(ui.view())` and implementing up to two predicate-typed attrs (the `db.error.message` pattern: the clause item's head names the attr):

- **`ui.view.render`** — required. The clause is `[tree, morph]::` — `ui.view.render(tree, morph)` binds `tree` to the element tree (the `ui.section(props, children)` value form, ADR-0036 per-arity shapes) presenting the morph. Render is **pure**: it reads the current checkout (`db.datom`/`db.query`, pure builtins) and performs nothing — no writes, no `use` sends. This is ADR-0010's "views are pure functions" as an enforced convention, and it makes first-solution invocation deterministic (the pure-program schedule is deterministic, ADR-0045).
- **`ui.view.handle`** — optional. The clause is `[morph, event]::` — `ui.view.handle(morph, event)` reacts to one delivered event box. Handlers are **single-solution by construction**: the dispatch is a single-clause try-chain over the event shapes (the `demo.editor.deliver` discipline, ADR-0053 — a multi-clause search is a generator, and each solution's writes are effects that commit). Writes ride `db.transact`/`db.retract` through the ADR-0049 approval flow; an event carries no authority of its own (ADR-0052).

One handler per view, not per section: the granularity of interactivity is the view invocation (in practice, the morph). Routing _between_ a view's sub-sections is the handler's internal dispatch on the event shape; ADR-0052's capture sets remain the routing predicate that decides whether an event reaches the handler at all. A view whose sections capture events but implements no `ui.view.handle` is an authoring error — documented, not enforced (the driver simply never delivers).

Sketch of a view entity (glossary form; ids elided — `mentaculus mint` assigns):

```
demo.clock(
    db.doc("…")
    db.schema(ui.view())

    ui.view.render(tree, morph)::
        db.datom(morph, ui.morph.value(), now)
        … layout arithmetic over the published metrics …
        tree = ui.section({…}, […])
    end

    ui.view.handle(morph, event)::
        try event = ui.event.click(pt)
        then … a command …
        else ok()
        end
    end
)
```

### 3. Scene assembly: the screen root, morph frames

The scene is assembled by the **display driver** — the machine-side runtime loop (in the harness, a Rust module; deployed, part of the WASM core in the SharedWorker, ADR-0051). Assembly is machinery's, in three layers:

1. **The root section** is the screen's: positioned at (0,0), sized from `ui.screen.size`, capturing nothing.
2. **Morph frames** are machinery-made. For each morph presented on the active plane, the driver creates a frame section: position `ui.position.of(ui.morph.position)`, size `ui.size.of(ui.morph.size)`, capturing nothing. The frame is what clips — a morph's content never paints outside `ui.morph.size`, whatever the view emits — and it is the unit the driver moves on a geometry change.
3. **The view invocation** fills the frame: the driver reads the view entity's `ui.view.render` attr as a clause value and applies it — `apply([tree, morph], clause)` — splicing the resulting tree as the frame's child. View code renders **frame-local**: content coordinates are relative to (0,0) at the frame's top-left, sized for `ui.morph.size`. No per-view frame boilerplate; the geometry props are machinery's by construction.

**Staged scope for v1**: the presented plane is the screen root showing the `ui.screen.board` board's morphs (board origin at screen origin, unframed — board chrome is deferred) plus screen-parented morphs at screen coordinates. Morph-parented morphs are schema-legal but driver support lands with the gesture/plane work (they are compound-morph machinery, not board machinery). Which morphs are "presented" is derived from `ui.morph.parent` each render — re-parenting is a command, and the next render follows it.

This makes ADR-0052's envelope rule structural: the driver built the frames, so the section-id → morph mapping is a table it maintains as it assembles, resolved through the reconciler's tree positions. No tree parsing, no marker props in display data.

### 4. The display loop: render once per quiescent batch

The driver's loop:

1. **Deliver** — drain the event backlog to quiescence, one `provide` extent per event (decision 5). Handler commands commit through the standing flow as they run.
2. **Render** — when the backlog is quiet, re-invoke every view on the presented plane (first solution), resolve the fresh element trees through the **reconciler**, and append the delta messages to the log. Windows replay the log (ADR-0051); nothing about the loop is window-facing.
3. The initial emission happens at boot, before the first delivery.

The re-render granularity is **whole-plane re-invocation with reconciler diffing** — no dependency tracking of which entities a view read. Sections are the damage units (ADR-0010), so the deltas are small even when the re-invocation is not; the stance is ADR-0040's: no refinement until a measured reorder-quality-style problem exists. Reopen trigger: a board scale where whole-plane view invocation shows up in the frame budget.

The browser's own states stay outside this contract exactly as already decided: the event backlog and grab are gesture state (ADR-0052/0053), the caret blink is time. Commits from outside the event path (REPL `:load` in dev mode, future timers) end a batch the same way — quiescence, then render.

### 5. Delivery: the receiver context (closing ADR-0052's follow-up)

A routed event arrives with its section id. The driver resolves the owning frame through its assembly table → (morph, view). If the view implements `ui.view.handle`, the driver delivers **one `provide` extent per event**, over the view's stored handle clause applied to the morph:

```
provide(evt:: apply([morph, evt], handle_clause) end, [use(event_box)])
```

— structurally what ADR-0053's drift test scripts at the source level (`provide(evt:: demo.editor.deliver(e, evt, 8.0) end, [use(…)])`): a fresh pattern scope per delivery, the stored clause's capture pairs re-linked by the loader (ADR-0033), innermost-first receiver rules unchanged, delegation by re-`use` available to the handler. The envelope is consumed by the driver; the in-language delivery is the event box alone (ADR-0052 decision 5, now with the mapping decided rather than promised). A view with no `ui.view.handle` drops the event — undelivered is a normal outcome. An event delivered where the handler's try-chain falls through its catch-all changes nothing — also normal (the editor's release-inside-grab case).

No new engine machinery: the runtime resolves stored clauses and applies them — the pieces are clause values, `apply`, and the provide machinery, all landed.

### 6. Display-state sends: focus

Click-to-focus is in-language policy (ADR-0052 decision 4), so in-language code needs a way to send display-state messages. Two send-through builtins join the vocabulary on the `log` mechanic (ADR-0044 decision 3): `ui.focus(morph)` and `ui.unfocus()`, heads reserved, root-provided base handlers performing the boundary effect — `SetFocus` on the morph's current frame section id, or `SetFocus(nil)`. Display state is not database state: no transaction, no approval flow, exactly one solution per send. Focus for a morph with no rendered frame succeeds as a no-op — the ADR-0052 precedent (deleted sections clear silently). Theme selection stays open (#28); boards carry the `ui.section.theme` prop as the demo scene already does.

### 7. Failure containment

The driver is the error boundary, per morph:

- A render invocation that **fails** (zero solutions) or **throws** drops that morph's frame from the emission — the rest of the plane renders — and reports through the log channel (`log` of the thrown value or a diagnostic). An uncaught view throw would otherwise tear down the machine (ADR-0011's root bubble); the per-morph catch keeps one broken view from blanking the board. An error-placeholder morph is 7.7 polish.
- A handler **throw** is cancellation at the send boundary: the delivery unwinds, the drain aborts, the remaining backlog is cleared, and the error surfaces at the machine boundary. Commands already committed stand committed (transactions never roll back). Then one final render, per the batch rule.
- A handler that merely **fails** (the try-chain's catch-all, or a guard pruning) is a no-op delivery — ordinary failure, consumed by control flow.

## Consequences

**Easier:**

- The vertical slice is fully specified. The remaining work is enumeration, not design: glossary schema/attr entities, the driver module in the harness, boot-seeded demo content, and the ADR-0051 shell (WASM core, SharedWorker host, window client) — all glue over landed pieces.
- No engine changes: view invocation is `apply` over stored clause values; delivery is the provide machinery; focus is the `log` mechanic; geometry conversion is two pure builtins that already exist.
- The demo editor becomes a real morph: its state entity folds into a morph (buffer as `ui.morph.value`, caret/anchor as extra data), its dispatch becomes a `ui.view.handle` clause, its hardcoded cell size becomes extra data — and the drift test's explicitly-established-provide scaffolding becomes the driver's actual delivery path.
- Multi-window stays free: the loop is worker-side and emits the message log; windows replay it (ADR-0051, unchanged).

**Harder:**

- View authors write frame-local code — content coordinates are relative to the frame, not the board. A view that wants absolute-board geometry (an overlay spanning morphs) cannot get it in v1; that is board-view territory, deferred with board chrome.
- One handler per view pushes sub-section routing into handler code. If real views accumulate dispatch boilerplate, the refinement is per-section handler props or a routing-table attr — an additive protocol change, not a redesign (the reopen trigger).
- Whole-plane re-invocation per batch is O(views × work-per-view) per batch regardless of what changed. Fine at demo scale by construction; the ADR-0040-style measured-need gate stands.
- The browser.md invariant "every section is owned by a view invocation" gains a machinery exception (frames, the root). The doc amendment is part of landing this record.

**Rejected alternatives:**

- **Views render their own frames** (root section carries the morph's position/size; the plane splices view roots as children — positions compose). Rejected: clip and size consistency become per-view discipline, and the section-id → morph mapping would need tree parsing; machinery frames make both structural. The cost is one extra section per morph and the frame-local convention.
- **Handler props in the element tree** (`ui.section.receive() => …`): receiver context as display data — clause values serialized into protocol messages, re-uploaded on every emission, duplicating what the morph entity already says. Rejected for v1; the per-section refinement above is the honest version if needed.
- **Dependency-tracked re-render** (re-invoke only views whose inputs changed): strictly better deltas are already delivered by the reconciler; tracking read sets adds machinery whose payoff is unmeasured. Deferred per the ADR-0040 stance.
- **Boards as morphs** (boards framed on the screen through the morph machinery — browser.md's window/desktop inversion): the eventual shape, deferred with board chrome/pan; v1 boards are unframed planes.

**Follow-up work this creates:**

- Glossary: `screen`/`board`/`morph`/`view` gain their schema and attr entities (`ui.screen.size`, `ui.screen.board`, `ui.morph.value`, `ui.morph.view`, `ui.morph.position`, `ui.morph.size`, `ui.morph.parent`, `ui.view.render`, `ui.view.handle`) with docs and executable tests; the four concept entries' `db.doc`s cite this record; the definition paragraphs here are authoritative for shape.
- Harness: the display driver module (assemble → invoke → reconcile → deliver); demo boot content (screen, board, morphs — seeded by an ordinary transaction, not a boot schema frame); `demo.editor.*` folded into a view entity per decision 7's consequence.
- The ADR-0051 shell, now unblocked: WASM core, SharedWorker host, window client (canvas applier + input encoding per ADR-0052).
- Doc sync landed with this record: DESIGN.md's ADR index, browser.md's invariant amendment and open-question resolution, WORKPLAN's T7 row.
- Still deferred, unchanged: gesture machinery for the pure-local commits (`moved`/`resized`/`scrolled`/`selected` — until it lands, morph geometry changes only via commands), board chrome/pan, the type↔view registry, in-language measurement (8.7), hover, `ui.event.text` machinery.

## Amendment (2026-12-17, ADR-0231)

[ADR-0231](0231-the-display-loop-wake-and-the-ambient-read.md) grows the decision-4 trigger set from {quiescent batch} to **{quiescent batch, wake}**: a wake is an explicit driver entry (never a hidden timer) that re-invokes the presented plane and stamps nothing, subscribed by declared data (`ui.view.tick(ms)`, floored at 250 ms). Render invocations now read the checkout **and the seeded environment**, still performing nothing: each render pass carries one seeded Unix second (read once at pass start, or passed by the wake entry) and `env.unix(out)` binds it — a reserved-head read, not a `use` send, so no provide extent is established around renders and cancellation does not interact; handler deliveries cannot read the env in v1. Whole-plane wake granularity stands with reconciler diffing; per-frame granularity is the recorded reopen.

## Amendment (2026-12-20, active screen)

[ADR-0289](0289-the-active-screen.md) makes the assembled screen database state: the driver resolves the `ui.screen.active` marker per assembly (absent = `ui.screen.root`; corrupt multi-carrier state fails loudly), and the delivery/pan/selection/tear/spawn seams resolve the same active screen. `Driver::set_screen` (the golden/test presented override) still wins for the render pass alone; the wasm core is rebuilt for the read seam.

## Amendment (2026-12-21, section-only paths and mixed deltas)

[ADR-0311](0311-section-paths-and-mixed-deltas.md) pins the reconciler/assembly section-path contract as **section-only indices** (sections among sections at each level, primitives skipped), matching `shadow_paths`, the driver's owner/tear/scroll/embed tables, and the compositor; [ADR-0067](0067-routing-publication.md)'s published clauses are aligned to the same contract. The mixed-child delta shape is settled by [ADR-0310](0310-ordered-paint-list.md)/[ADR-0311](0311-section-paths-and-mixed-deltas.md): a well-ordered section emits the legacy primitives-only `Draw`, an interleaved section emits an ordered `Draw` with `DrawOp::Child { index }` slots, a primitive crossing a child section is one replacement `Draw`, and a pure section permutation remains `ReorderChildren` alone. First-emission ids keep this record's tree-position discipline. This ADR's accepted prose is unchanged.
