# Workstream: create-constructors

Charter (seeded from triage in the primary workspace): replace the inspector's **new value** / **new entity** buttons with a single **new** flow — a registry of constructors (`db.create`) presented as a picker; picking one executes its command. Phase 1 targets only the simple cases (the two flows that exist today); a **bitmap constructor with a "new document" form** is phase 2, gated on human review of phase 1.

## Problem

The inspector's create tier has two hardwired buttons — `demo.morph.new.value` and `demo.morph.new.entity` (ADR-0082, ADR-0112) — each a bespoke command hardwiring one creation flow. There is no way to add a third: creating a new bitmap wants a "new document" form (width, height, encoding) before the item exists, and nothing in the vocabulary accommodates that. The button pair is also a dead end for the deferred `ui.view.init` question (ADR-0086): initializing view params at creation was deferred partly because no standard create gesture existed to hang it on. This workstream is that gesture.

The insight from triage: **`db.create` is curation, not mechanism.** A constructor is an ordinary `db.command` member (an entity carrying `db.schema(db.command())` and a `db.command.batch` clause — the command value's head, so it has an id and a `db.ident`); registering it with `db.schema(x, db.create())` is all the schema adds. All behavior — create-and-mount, or open-a-form — lives in the command the constructor names. The picker enumerates the registry (the ADR-0086 view-registry query shape) and executes the picked constructor's command with the screen completed contextually (the `db.command` button's context binding) and fresh ids minted at the gesture (the ADR-0112 rule).

Phase 2's form is the editors' pattern applied before existence: a form view that ignores `ui.morph.value`, declares its field interface with `ui.view.param` datoms (ADR-0080), holds buffer/caret/error edit state in its declared morph params (ADR-0082's editors), and submits by executing the constructor command with the gathered parameters as items.

## Decisions already made at triage (do not relitigate)

- **Constructor = command head entity + `db.create` registration.** No separate constructor entity, no `db.create.command` indirection attr — the constructor IS the command's head entity, and `db.schema(c, db.create())` is the registry membership. Executing a constructor rides the existing command machinery wholesale: context binding, `db.command.execute`, the `db.tx.command` stamp (so creates are undoable and auditable like every other gesture).
- **`db.create.type` is metadata, not a checked contract.** A type expression from the same set `db.attr.type` / `ui.view.of` draw from, saying what the constructor builds (the picker's label/grouping key). The batch writes arbitrary datoms, so nothing can statically verify the product conforms — the attr is descriptive. Whether the picker labels rows by `db.create.type`'s ident or by a `db.doc` is an ADR question below.
- **Phase 1 has no forms.** The two registered constructors are today's flows re-badged: `demo.morph.new.value` and `demo.morph.new.entity` (the ADR-0112 mint-two shape) execute directly on pick — the degenerate "no parameters" case of the general design. Their batches are untouched or moved only if the ADR argues for it.
- **The picker replaces the button pair on the create tier.** One **new** button opens the constructor list (the tier swaps content); a row click executes that constructor's command; the tier returns to the button. Whether the list is in-tier chrome (the dispatch's tag-table pattern) or a mounted picker morph (the `demo.view.picker` precedent, ADR-0086) is an ADR question — lean in-tier: the create tier is mode-independent chrome, palette-exempt in select mode, so no masking or mode handoff complications arise from the picker itself.
- **The mode handoff survives.** Whatever a row click executes, the create command still retracts `ui.screen.mode` in the same transaction (the ADR-0082 invariant: the create gesture is the enter-editing gesture). The constructors' existing batches already do this.
- **Phase 2's form shape (decided, not yet built):** the form is a view of a form morph mounted by the constructor's **open** command — opening the form is itself a stamped command (otherwise the form's appearance is the one unlogged create). The form view ignores `ui.morph.value`, declares fields via `ui.view.param` datoms with defaults, keeps edit state in declared morph params (per-keystroke edit commands, the editors' discipline). Submit executes the constructor's **commit** command with the gathered params as items — one stamped command, undo retracts the whole create — and transforms the form morph in place (the ADR-0086 transform precedent — now `demo.view.as.spawn` per ADR-0137: re-point view to the product's editor, value to the minted item, select, retract mode). Cancel retracts the form morph and disposes params; the typed keystrokes stay in the log (audit-honest; pin this in the ADR). So a form-ful constructor is **two commands** (open + commit), both registered or the open registered and pointing at the commit — the ADR fixes the exact wiring.
- **`db.create.view` / `db.create.command` attrs are dropped.** Behavior lives in commands; any attr pointing at them would duplicate the wiring. If phase 2 needs metadata (e.g. which params map to which command items), it is declared then, minimally.
- **No Rust machinery work is expected.** The whole design lands in the glossary vocabulary and the demo's inspector — commands, views, tests. The wasm rebuild at the end is hygiene, not a deliverable.

## ADR questions (decide in the ADR, don't relitigate the lean)

- **Picker presentation**: in-tier list (the tag-table dispatch grows "new" and per-constructor tags, content swapped by a tier state param or derived from a `ui.screen`/pane attr) vs. a mounted picker morph (the `demo.view.picker` shape, transform-on-apply). Lean in-tier; the ADR must answer what state machine the tier carries and whether the open-picker state is stamped (lean no — chrome-local, like the ladder's own render state) and how Esc/click-away closes it.
- **Row labeling**: `db.create.type`'s head ident (`value()`, `bitmap()` — terse, matches the view picker) vs. a `db.doc`-style label (prose, matches `db.query` rows). Lean the ident; the ADR picks one and notes whether a constructor may carry both.
- **Where the two simple constructors live**: stay `demo.morph.new.*` (demo-level, registered as `db.create` members) vs. promoting a shared "create-and-mount-an-editor-morph" skeleton into stdlib vocabulary the constructors' batches call (the cascade/select/handoff logic is currently duplicated across both batches). Lean: register the demo commands as-is for phase 1; note the skeleton promotion as the follow-up this workstream does NOT do (scope control), filed in `browser.md`'s open questions.
- **`db.create.type` values for the two simple cases**: `value()` constructs a value editor; the entity flow constructs a _pair_ (subject + editor morph, ADR-0112) — does `db.create.type` say `db.entity()` (the subject, what the user conceives) or name the morph? Lean the user-conceived product; the ADR pins the reading.
- **Registry enumeration order**: `db.datom` EAVT scan over `db.schema(_, db.create())` is deterministic but id-ordered, not semantic. Whether the picker sorts by label or accepts id order is a one-line ADR note (lean: accept id order, matching every other registry walk; revisit if the list grows past a screen).
- **Phase 2's params-to-items mapping**: how the form's gathered params become the commit command's items (positional order fixed by the clause's `db.shape`, vs. a declared `db.create`-side map). Lean positional with the clause arity as the contract; decide when the bitmap constructor is triaged in detail.

## Phases

### Phase 1 — the registry and the picker (this review gate's scope)

1. **ADR: the constructor registry and the new flow** — `db.create` as curation (membership = `db.schema(_, db.create())`), constructors as command head entities, `db.create.type` metadata, the picker presentation decision, the labeling and order notes, the mode-handoff carry-through; ADR-0086's deferred-`ui.view.init` reopen note (this workstream supplies the create gesture, forms still deferred to phase 2); DESIGN.md ADR index + the concept-map/inspector rows.
2. **Vocabulary + registration** — the `db.create` glossary entry (doc, schema, tests); the two demo constructors registered; glossary/`demo.mnt` tests pinning the registry enumeration and each constructor's execution.
3. **The picker** — the create tier's new flow per the ADR (button → list → execute → tier returns), replacing the value/entity buttons in the dispatch and render; driver tests through the delivery path (row click executes the command, selection + cascade + mode handoff observed); goldens re-blessed if the tier's paint changes.
4. **Browser verification + doc sync** — wasm rebuild, manual pass over the new flow (browse and select modes, the select-mode handoff), `browser.md`'s create-tier paragraphs, WORKPLAN row.

**STOP. Human review of phase 1 before phase 2 begins.**

### Phase 2 — the bitmap constructor and the form (post-approval)

5. **ADR: the creation form** — the two-command wiring (open + commit), the form view's param interface and edit-state discipline, submit-as-execute and transform-in-place, cancel semantics, the params-to-items mapping; amends or extends the phase-1 ADR only if the wiring forces it.
6. **The bitmap constructor** — the `open` command (mounts the form morph), the form view (width/height/encoding fields over `ui.view.param` declarations, the editors' input mechanics), the `commit` command (mints the bitmap with the gathered params, mounts its view, transform-in-place, select, mode handoff); driver tests through the delivery path; goldens.
7. **Browser verification + doc sync** — wasm rebuild, manual pass (form typing, submit, cancel, undo of a submitted create), `browser.md` + WORKPLAN rows.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines; the inspector/create-tier concept rows; the ADR-0086 open-questions row amended (the create gesture now exists; forms per phase 2's ADR).
- `docs/WORKPLAN.md` — unsequenced rows for the landed slices.
- `docs/browser.md` — the create-tier prose (the registry, the picker, the flow), the constructors' entries in the standard-view/vocabulary rundown as the ADR places them.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.

Status: merged into main on 2026-12-11.
