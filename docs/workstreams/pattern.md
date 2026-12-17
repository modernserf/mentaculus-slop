# Workstream: pattern

Charter (seeded from triage in the primary workspace): make the `pattern` family a first-class surface in three review-gated steps — the punned **pattern view** (a tile-specimen card), the **pattern editor** (tile-grid editing on the bitmap pixel-editor's mechanics), and the **pattern constructor** (the form flow: width × height, then edit) — with a human review gate between each step.

## Problem

Patterns render today only as style _resources_: `ui.style.fill_pattern`/`ui.style.stroke_pattern` reference a `pattern()` by id and the raster tiles the mask (row-major 1bpp, the classic-Mac packing pinned in `src/render/scene.rs`), while two examples exist (`ui.pattern.dither50`, `demo.pattern.gray50`) and every fill in the demo spells one by id. Beyond that the family is inert, and all three gaps sit in one schema:

- **No view.** The `pattern` entity carries no `db.schema(ui.view())` membership — a pattern cannot be presented; the only way to see one is inside another view's fill. Every sibling family (bitmap, color, sound) puns its schema entity as its own default view (ADR-0093).
- **No editor.** The bits are reachable only by rewriting a source definition. The bitmap's pixel editor (`demo.editor.bitmap`) is the mechanical precedent, but it paints `bitmap` encodings — patterns have no bit-level vocabulary at all: `bitmap` has `bitmap.get`/`bitmap.set`/`bitmap.of`/`bitmap.fill`, and `pattern` has two attrs and nothing else.
- **No creator.** The registry (ADR-0135) has no `pattern()` member; every pattern is a pinned definition.

The precedents for all three steps have landed: the `color` view is the punned swatch-card shape, `demo.editor.bitmap` is the pixel-editing shape, and `demo.form.bitmap` + `demo.morph.new.bitmap.open`/`.commit` are the form-constructor shape (ADR-0138). This workstream applies them to the last attrs-only family that lacks the surface.

## Decisions already made at triage (do not relitigate)

- **Slice 1's view is the pun, not a new entity.** The `pattern` schema entity gains `db.schema(ui.view())`, a `ui.view.render` clause, and the registry stamp `ui.view.of(pattern())` (ADR-0093's default-view punning; the `color` view is the shape). The render is a tile-specimen card: the mask tiled at a declared zoom over a card, with a `W×H` caption line — read-only and event-transparent, the standard-view posture. The param interface is one declared zoom, `pattern.scale`, constant default 1 (the `bitmap.scale` precedent — declared live, read through `ui.view.param.of`). Square grids only (`pattern.size` is a square grid per the family doc); a non-square size renders the empty card (the `color` degrade posture) rather than stretching.
- **Slice 1 also pins the packing-doc drift.** The glossary `pattern` entry still says "the bit packing order within pattern.data remains deferred", but `src/render/scene.rs` has pinned row-major, top-left origin, MSB-first — byte-for-byte the classic Mac convention — since the raster landed. The view ADR amends the entry's doc to cite the pinned packing (and names it in the spec prose), so the editor and constructor slices build on a stated contract instead of a deferred one.
- **Slice 2's editor is demo-level.** `demo.editor.pattern` — the `demo.editor.bitmap` precedent exactly (that editor stayed demo-level, "promoting to a standard editor view when a second consumer appears", and no second consumer exists here either). It presents a `pattern()` by editing the presenting morph's value; the tile paints at a working zoom, ink toggles a bit per click and drags paint runs.
- **Slice 2 adds the bit vocabulary first.** The editor needs per-bit reads and writes, and the family has none. New predicates `pattern.get(p, x, y)` and `pattern.set(p, x, y, bit)` (the `bitmap.get`/`bitmap.set` precedent, coordinates in tile pixels) plus `pattern.fill(p, bit)` for the blank product — **these are Rust builtins** (`src/interp/builtins.rs`, `predicate.builtin()` glossary entries, validator wiring): unlike the color workstream, this workstream has machinery work, and the wasm/smoke/e2e gates apply where the wire changes (the render path itself is unchanged — the raster already tiles patterns).
- **Coordinate the predicate roster with #bedd1266cb7c** (bitmap and sound media predicates as glossary clauses — the pending re-homing of media builtins). The lean: land the three predicates as builtins now, in the style of the existing media builtins, and let #bedd1266cb7c's sweep re-home them with their siblings; note the addition on the item rather than blocking on it.
- **Slice 3's constructor is the form flow.** Two commands per ADR-0138's wiring: `demo.morph.new.pattern.open` (`db.create.type(pattern())`, mounts the form) and `demo.morph.new.pattern.commit` (unlisted, the form's own wiring). `demo.form.pattern` ignores its value and declares two fields over `ui.view.param`: width and height, suggested 8 × 8 (the classic Mac special case the family doc names) — **no encoding toggle**: a pattern is 1bpp, the packing is pinned. The commit validates to bounded square positives (bound pinned in the ADR; lean 32), mints the blank product (`pattern.fill`, all-clear — draw ink, matching the bitmap form's blank), and transforms the form morph in place into `demo.editor.pattern` (view and value re-pointed, size to the editor's convention, selected, the mode handoff riding — the ADR-0138 transform precedent). Cancel is the ordinary morph close; undo of a submit restores the form with typed state (the params survive as dormant extra data).
- **Slice 3 depends on the create-and-mount skeleton.** It consumes the skeleton predicate the `color-create` workstream promotes (phase 1, from #a690af7f3e20's recorded trigger). Merge order: after `color-create` lands. If that workstream is dropped instead, this slice takes over the promotion — the fifth constructor copy is the same trigger.
- **The review surface grows the graphics gallery.** Slice 1 adds a pattern-specimen morph to `demo.board.graphics` (the board already carries shape and bitmap specimens); slice 2 puts the editor beside it; slice 3's review surface is the create menu itself (row count grows — verify the `ui.picker` frame the way `color-create` phase 1 does). New goldens per slice; every pre-existing golden byte-identical (the gallery boards are off-screen at boot).

## ADR questions (decide in the ADRs of each slice's range, don't relitigate the lean)

- **Slice 1 — the view.** The card recipe against the `color` view's (padding, gutters, the caption's face and size); the zoom param's name, type, and default; the tiling arithmetic's shared predicate (the `color.theme.slots`/`color.editor.layout` precedent — one in-language geometry clause the render and tests pin); the degrade test; the registry stamps; the specimen's pattern and position; the golden.
- **Slice 2 — the editor.** The three predicates' exact contracts (argument order per ADR-0006, bounds behavior — lean `db.error.not_found`/`db.error.constraint` following `bitmap.get`/`bitmap.set`); the tool model (lean: a single ink tool with drag-run painting — the bitmap editor's tool family is a second consumer of complexity this editor does not need yet); the command roster (stroke begin/end/toggle, the `demo.bitmap.editor.*` shape) and their `db.shape`s; the working zoom (fixed vs the `demo.bitmap.editor.scale` attr precedent); the buffer story (patterns are small — lean: no edit buffer, each commit is one `pattern.set`-run transaction, undo per gesture); the gallery placement; driver tests through the delivery path (click toggles one bit, a drag paints a run and commits once, undo steps one gesture).
- **Slice 3 — the constructor.** The field interface and defaults; the size bound and its error line (the `demo.form.bitmap.error` param precedent); the two-command wiring and the params-to-items mapping (ADR-0138's positional rule); the blank product's bit; the transform-in-place details; the undo story of a committed create; the registry enumeration test's new member count.

## Phases

### Slice 1 — the pattern view (this review gate's scope)

1. **ADR: the pattern view and the pinned packing** — the card, the zoom param, the shared tiling predicate, the degrade, the doc amendment; DESIGN.md ADR index row.
2. **Vocabulary + view** — the `pattern` entry's amendments (membership, render clause, param, doc pin); `pattern.scale`; the specimen morph and reach entry; the entry's `test()` attrs (tree shape, geometry pinned, degrade branch); golden.
3. **Browser verification + doc sync** — wasm rebuild; `browser.md`'s pattern family prose; WORKPLAN row.

**STOP. Human review of slice 1 before slice 2 begins.**

### Slice 2 — the pattern editor (post-approval)

4. **ADR: the bit vocabulary and the editor** — the predicates, the command roster, the interaction matrix, the gallery placement.
5. **Vocabulary + builtins + editor** — the glossary entries and `src/interp/builtins.rs` wiring with tests; the `demo.editor.pattern` view, params, and commands; the editor specimen; driver tests; golden; web smoke/e2e rows if the surface changes (the lean: no wire change — no new props or events).
6. **Browser verification + doc sync.**

**STOP. Human review of slice 2 before slice 3 begins.**

### Slice 3 — the pattern constructor (post-approval)

7. **ADR: the pattern form** — fields, defaults, bound, the two-command wiring, the blank product, the transform, undo.
8. **Vocabulary + constructor** — the form view, the open/commit commands, the registry registration, tests; the create-menu geometry check (with the `color-create` count, if landed).
9. **Browser verification + doc sync** — driver tests (form typing, invalid sizes, submit → editor transform, cancel, undo), wasm rebuild, `browser.md` + WORKPLAN rows, the #bedd1266cb7c coordination note.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus `cargo run -- render-demo` drift: the only changed goldens are the new specimens' — every other golden byte-identical. `node web/smoke-node.cjs` wherever builtins land (the interpreter surface changes in slice 2 even though the wire does not).

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index rows; the `pattern` family's summary sentence grows the view/editor/constructor mentions.
- `docs/browser.md` — the pattern family prose, the standard-views list, the create-tier member count.
- `docs/glossary.mnt` / `docs/demo.mnt` — the amendments and new entries above; goldens under `docs/screenshots/`.
- `src/interp/builtins.rs` (slice 2's predicates), possibly `src/validator.rs` wiring; `web/` smoke rows as the gates demand.
- `docs/backlog/bedd1266cb7c-media-predicates-clauses.md` — the coordination note.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- **Merge-order note**: slice 3 consumes the skeleton from `color-create` phase 1 — land that first if both are open; if dropped, slice 3 takes over the promotion.

Status: triaged; awaiting sandbox handoff.
