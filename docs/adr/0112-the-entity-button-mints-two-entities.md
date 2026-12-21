# ADR-0112: The entity button mints two entities — the editor and its subject

- **Status**: Accepted
- **Date**: 2026-12-08

## Context

ADR-0082 decision 5 spelled the inspector's create tier: **`demo.morph.new.entity(screen, new)`** — "the same skeleton with view `db.entity.editor` and value **the minted UUID itself** — a fresh unnamed entity, the editor its first presentation." One mint; the editor morph's `ui.morph.value` named the morph itself.

The self-reference is a defect the moment the editor opens. `db.entity.editor` renders its subject's datoms — and the subject is the editor: the freshly opened rows are `ui.morph.value`, `ui.morph.view`, `ui.morph.position`, **`ui.morph.size` (its own width and height)**, `ui.morph.parent` — editor machinery, not user data. A careless save rewrites the editor's geometry or re-points its view; the row count (five) disagrees with the stored size the batch asserts (44, the _zero-row_ height), so the editor opens clipped and resizes itself on the first save; and the entity the user meant to create — a fresh unnamed thing to put data on — does not exist at all. The user expectation, and the shape `demo.morph.edit` already implements for editing an existing selection, is two entities: a fresh subject and a _separate_ editor morph whose `ui.morph.value` names it.

`demo.morph.new.value` carries the mirrored question — the fresh value editor's `ui.morph.value` names itself, so its buffer edits the morph's own value attr — and that one is _arguably correct_: the value being edited is the morph's value attr; the self-reference is the point (the ADR-0082 workflow's step 2, type-a-value-into-it, depends on it). This record leaves it alone.

## Decision

### 1. `demo.morph.new.entity(screen, subject, new)` mints two entities — the `demo.morph.edit` shape

The create gesture mints **two** ids at the gesture — `uuid.now(subject)`, `uuid.now(new)` in the inspector's click walk, the batch clause staying pure (the mint-at-the-gesture rule; `demo.morph.copy`'s precedent, now with two mints) — and the batch asserts the same five morph attrs on the **editor** as before, with one change: `ui.morph.value := subject`. The shape grows a slot: `db.shape([ui.screen(), ui.morph(), ui.morph()])`, `demo.morph.edit`'s `[ui.morph(), ui.morph()]` reading with the screen first.

**The subject carries no datoms.** A fresh unnamed entity is minted as a bare uuid: the batch asserts nothing on it, and it exists — legitimately — through the editor's `ui.morph.value` reference, the reference itself a logged datom. `db.entity`'s own rule names this thing ("a fresh UUID an unnamed one"); the editor over it derives zero rows (the id row, the add/save/reset bar), and the subject enters the store proper at the first save, when the user's typed rows assert its datoms. Reset, add, and save all behave defined over the empty derivation — save on all-blank rows commits nothing, so an abandoned create leaves exactly the empty subject and the editor presenting it.

**The stored size is now honest.** The fixed `size(320.0, 44.0)` was the zero-row height asserted under a five-row derivation — the self-reference's own arithmetic bug. With zero derived rows, 44 (identity band 20 + bar 24) is exactly `db.entity.editor.height`'s answer; the editor opens fully sized.

### 2. `demo.morph.new.value` keeps its self-reference — amended in ADR-0082's wording only

The value editor's self-reference is load-bearing (the workflow's step 2). ADR-0082's decision-5 wording is amended to say what the code now does: the entity button mints a subject and an editor; the value button mints one morph whose self-reference is the point.

## Consequences

**Easier:** the entity button creates what it says — a fresh unnamed entity, presented by an editor that edits _it_, not itself. The opened editor shows an empty table with a working add/save/reset loop; no save can resize or re-parent the editor out from under itself; the size arithmetic is right at open. The create flow joins `demo.morph.edit` as the second consumer of the same two-entity shape (subject + editor over it), so the inspector's create tier and its edit tier now agree on what "an entity editor" is.

**Harder:** the subject's existence is deferred — a create abandoned without a save leaves an editor whose value names a datom-less uuid, which reads as an empty entity everywhere and costs nothing in the store, but a reader of the log sees the entity's birth at the first save, not the create. And the command's arity grew, so the inspector's click walk mints twice — two `uuid.now` calls at the gesture, both ids stamped in the one transaction.

**Follow-up work this creates:** the e2e create-entity probe rows and the browser pass ride the workstream's verification slice; browser.md's interaction-modes paragraph ("creates mint the fresh id at the gesture") is re-worded with the doc sync.

## Amendment (2026-12-09): the fix reaches stale sessions — the demo definitions' freshness probe

The first browser verification after the merge reported the create still broken: the entity button "mounted an editor whose add button does nothing." The shape was this record's _old_ one — the self-referential editor, stored 320×44 over a five-row derivation, its bar painted at y 120 and clipped away, its row inputs capturing the press over the bar band so the click commit died (the grabber is a row section; only click capturers commit). **The session was running the seed-once demo data from before this record**: `load_demo_text` skipped whenever `demo.theme.classic` resolved, so a log seeded before the fix minted the old editor forever, and no amount of wasm rebuilding could reach it. Text input had improved because the delivery fixes are wasm-side; the entity button lives in the demo file, which never re-landed.

The fix extends the seed-once posture with the glossary probe's own pattern: **the demo definitions carry a freshness probe, and a stale vocabulary re-lands once.** `demo_definitions_fresh` reads the stored `demo.morph.new.entity`'s `db.shape`: three members is the current definition shape (the two-mint contract); any older shape — or any read failure — counts stale, and the next boot re-lands the demo definitions through the ordinary replace-the-arity re-land (the inspector's click walk and the create command both ride it). The glossary's freshness probe gains `ui.input.focused` in the same stroke (ADR-0111's vocabulary), so sessions seeded before the focused-row caret re-land the editor clauses too.

The cost, stated plainly: a vocabulary-triggered re-land re-asserts the seed's definition datoms, so seed content the user retracted (a closed demo morph, a re-labeled board) returns with it — the same property the glossary's own re-land has always had, paid once per vocabulary change rather than on every boot. A hard reset remains the clean re-seed.

## Amendment (2026-12-16, the standard picker)

[ADR-0210](0210-the-standard-picker-view.md) and [ADR-0211](0211-picker-mount-and-one-stamp-picks.md) replace the four demo pickers with the standard `ui.picker()` view (config: `ui.picker.rows`, `.select`, `.label`, `.mark`; shared `ui.picker.query`/`row_command`/`command`/`row_sections`/`mount`/`run` and `ui.morph.close_batch`) and one-stamp picks stamped with the semantic command. The local ids named in this record retire or reshape accordingly: `demo.create.picker`/`demo.create.rows`/`demo.create.items`/`.of` become `ui.picker` config plus `ui.picker.row_command`/`mints`; `demo.history.picker`/`demo.history.rows` become `ui.picker` with `demo.history.query`/`.mark` and the reshaped `demo.history.pick(menu, board)`; `demo.view.picker`/`intent`/`replace`/`add`/`row_sections` and `demo.morph.view.mount` dissolve into `ui.picker` configs, `demo.view.query`/`.mark`/`.label`, and `ui.picker.mount`; `demo.slideshow.picker`/`demo.slideshow.picker.rows`/`demo.slideshow.row_index` become `ui.picker` with `demo.slideshow.available()` and `demo.slideshow.add(picker, board)`. The semantic conventions this record established carry forward: the registry (`db.create`/`db.create.type`), the identifier-label and `db.label` fallback conventions, the mint-at-the-gesture rule, the create writer, and the view-as apply/add products.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
