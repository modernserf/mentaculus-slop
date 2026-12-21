# ADR-0082: The basic editors — `value.editor`, the editable `db.entity` table, `string.parse.value`, and the inspector's create actions

- **Status**: Accepted
- **Date**: 2026-12-05
- **Rewritten**: 2026-12-21 ([ADR-0305](0305-adr-0082-rewrite-and-doc-coherence.md))

## Context

The modal palette's select half names a morph and presents it; creating and editing values and entities from the UI is the write half. The environment needs a value/entity editing surface built on typed commands, declarative morph params, and the in-language value round trip. This record fixes the standard editors: `string.parse.value` as the value-read half of the `string.render` round trip, `value.editor` for a single value, the editable `db.entity` table for an entity's datoms, and the inspector's create/edit flows.

The phase-1 workstream landed the editable entity table ([ADR-0283](0283-the-editable-entity-table.md) through [ADR-0288](0288-verification-goldens-and-deferrals.md)), and phase 2 blessed it as the one standard entity presentation and retired the old read-only source view and the attr-box-list `db.entity.editor` ([ADR-0303](0303-the-blessed-entity-table.md), [ADR-0304](0304-retirement-and-repoint-inventory.md)). This rewrite states the current design; the superseded stages are summarized under **History** below.

## Decision

### 1. `string.parse.value(value, source)` — the value-read half of the round trip

A static builtin beside `string.parse` (output-first; the checked-decode convention): parses `source` as one expression in data position — the buffer denotes data, nothing executes, code is data end to end. Exactly one solution for string input; the outcome is `ok(v)` / `fail(db.error.parse.incomplete(message, span))` / `fail(db.error.parse.invalid(message, span))`, the classification shared with `string.parse`. Lowering runs against an ident-table snapshot; the buffer must be ground (a free name or `_` fails invalid); clause literals stand; a buffer that computes fails invalid (prefix box-head spelling is the data form of operators). This closes the value direction of `string.render` → `string.parse.value` → `v`, flat or pretty.

### 2. `value.editor` — the standard value editor

`value.editor` is the punned view of `value()`, rendered as one line over the `ui.input.headline` preset (band 22, headline face at 1×): the `[buffer, caret, anchor]` triple, selection and caret props, the preset's key/pointer events, and one error band under the field when a parse error stands. Its declared params are `value.editor.buffer` (no default; absence derives from the subject by `string.render`), `.caret`/`.anchor` (default 0), and `.error` (no default). Keys and moves commit one `value.editor.edit` per gesture; Enter commits `value.editor.submit`, whose pure batch branches on `string.parse.value`: the ok branch writes the value retract-carried and canonicalizes the buffer to `string.render(v)` and retracts the error; the fail branch records the error value and writes nothing else (the no-veto rule). The subject rule (ADR-0149): when the editor morph's value slot carries a morph with a `ui.morph.value` datom, the editor edits that target's value; any other value is self mode.

### 3. The one standard entity editor: `db.entity` as the editable table

`db.entity` is the punned standard view of any entity (`ui.view.of(box())`) and the sole entity presentation. Its subject rule: a 0-item box is the entity itself, a completed box its head, a non-box degrades to the empty frame. It renders the identity row (the quoted UUID through `uuid.format`, tearing the entity) above an armed scrolling body of one row per draft datum in `db.datom` EAVT order.

The edit state is a whole-table draft in declared params with no hidden storage:

- `db.entity.rows()` — no default; absent derives one `[original-attr, original-value, current-attr, value-buffer, caret, anchor, removed]` row per subject datom through `db.entity.rows.of`, the buffer in canonical `string.render` source form.
- `db.entity.focus()` — default `[0, "value"]`; fields `"value"` and `"attr"`.
- `db.entity.error()` — no default; a caught database rejection recorded through `db.entity.reject`.
- `db.entity.column()` — default `100.0`, clamped 40..200 by the inspector section steppers.

Attr cells are selects opening a `ui.picker` over `db.entity.attrs()` (subject-present and schema-declared attrs, sorted and deduplicated), labeled by `db.ident_of`, with the focused row marked; a pick updates the draft attr only through `db.entity.attr.pick` and `ui.picker.run`. Value cells are typed inputs: the focused cell paints field chrome, selection, and the sole caret through `ui.input.body.style()` / `ui.input.body.text()` measurement; unfocused cells read flat. Typing edits the draft through `ui.field.edit` with text-burst grouping; Enter declines and never commits; drag extends selection. Every cell keeps its tear-off stamp (ADR-0141/0273), and the drop clause (`ui.view.drop`) hit-tests the shared cell geometry, checks the dropped value against the current attr's `db.attr.type` with `type.check`, declines non-fits silently, and yields `db.entity.drop(morph, row, value)` — a draft-cell write, not a subject write.

Per-cell marks are render state over the draft: `db.entity.style.edited` strips for changed attr/buffer, `db.entity.style.error` strips for parse/type failures (`db.entity.row.bad` / `.cell.value`) and matched constraint rejections (`db.entity.error.hits`), with the identity row marked for any stored rejection, and `db.entity.style.removed` strike bars for rows marked for retraction. No mark is stored beyond the draft state and the error value.

Draft mutations are typed `db.command` members: `db.entity.edit` writes rows/focus retract-carried with no-op suppression and clears stored rejection when rows change; `db.entity.add` appends a blank row, focuses its attr cell, and reveals it; `db.entity.remove` marks every row of the focused row's attr for retraction; `db.entity.reset` disposes draft params without touching the subject.

`db.entity.commit(morph)` is the sole subject writer. It parses/type-checks every row (`db.entity.cell.value`, fold `db.entity.desired`), deduplicates `[attr, value]` pairs in row order, diffs them against the subject's current EAVT pairs for per-attr set-replace and attr re-keying, writes the diff plus draft and scroll disposal in one stamped transaction, and vetoes on any parse/type failure. A database constraint rejection (requiredness, cardinality, uniqueness) throws from commit; the inspector extension catches it into `db.entity.reject` so the rejected transaction commits nothing, the draft stands, and the error maps to matched cells and the identity row. Undo of the commit restores the subject and the disposed draft. Commit and Reset live in the inspector's 136×92 extension card (column steppers above Commit/Reset at y 48 and Add attr/Remove attr at y 70; tags `commit`/`reset`/`add attr`/`remove attr`). No new keyboard shortcut or Commit chord is added; Commit reachability with hidden inspector chrome remains an accepted gap.

The table's chrome, marks, geometry, helper walks, picker, fixture (`db.entity.fixture`), and tests are standard `db.entity.*` vocabulary ([ADR-0303](0303-the-blessed-entity-table.md)). The armed scrolling body follows the standard scroll consumer contract ([ADR-0300](0300-standard-scroll-consumer-contract.md)).

### 4. The inspector's create/edit actions

The inspector's create row mounts the constructor registry picker per click: `demo.morph.new.value(screen, new)` mints a fresh `value.editor` morph, `demo.morph.new.entity(screen, subject, new)` mints a fresh subject and a `db.entity` morph over it (the subject riding the value slot, the editor family cascading including `[value.editor(), db.entity()]`), and the other registered constructors mount their own views. `demo.morph.edit(target, editor)` opens a `db.entity` table over whatever morph is selected (its own entity, `ui.morph.view` included). Ids are minted at the gesture (`uuid.now` in the handler; the batch clause stays pure). Selection and cascade ride `demo.create.mount` and the standard `ui.morph.create` writer. The former mode handoff retired when screen chrome became always interactive ([ADR-0251](0251-layered-posture.md)/[ADR-0252](0252-interactive-delivery.md)); creation no longer retracts `ui.screen.mode`.

### 5. Deliberately out of scope

No column-gap drag ([#4b847d8f8318](../backlog/4b847d8f8318-entity-table-column-drag.md)), no datalist/combobox unification ([#2088e9f8ca9d](../backlog/2088e9f8ca9d-datalist-combobox-unification.md)), no picker scrolling ([#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md)), no new inspector cell gestures (those landed with `inspector-nav` in [ADR-0292](0292-the-cell-drag-drop.md)), and no keyboard shortcut systematization ([#b49094bc4d8e](../backlog/b49094bc4d8e-undo-shortcut-targeting.md)).

## History

The original record (2026-12-05) introduced `string.parse.value`, `value.editor`, a one-line `db.entity.editor` whose buffer was an attr-box list with per-attr set-replace submit, the `ui.field.*` promotion, and the inspector create actions. A same-day live-use amendment turned `db.entity.editor` into a table of `ui.input.body` datom rows with an in-frame add/save/reset bar; later amendments moved the rows onto `ui.input` presets, made the entity button mint two entities (ADR-0112), and removed the select→browse handoff (ADR-0251/0252). Phase 1 ([ADR-0283](0283-the-editable-entity-table.md)–[ADR-0288](0288-verification-goldens-and-deferrals.md)) replaced that editor's interaction with the whole-table draft, typed value cells, attr selects, draft-writing drops, inspector Commit/Reset/Add/Remove, and rejection attribution. Phase 2 ([ADR-0303](0303-the-blessed-entity-table.md), [ADR-0304](0304-retirement-and-repoint-inventory.md)) promoted that table as `db.entity` and retired the old source view and `db.entity.editor` vocabulary. The old decision-by-decision prose remains in version history.

## Consequences

**Easier**: values and entities are edited through one declarative param-and-command model; `string.parse.value` closes the render/parse round trip in-language; the table's render, hit-test, picker, drop, and commit share one row vocabulary; Commit is the single subject writer and undoing it restores both subject and draft; standard vocabulary depends on no demo content.

**Harder**: the row record is seven positional fields and every handler preserves order; live render marks recompute parse/type checks per render; value cells are custom-drawn with paired `ui.input.body.text()` arithmetic; a whole-table draft is authoritative (replacing the rows param manually authoritatively retracts omitted subject attrs at Commit); a constraint rejection press records a second transaction (the failed commit itself commits nothing); old stored morphs naming `db.entity.editor` or `demo.db.entity.table` must be reset/reseeded.

**Follow-up work**: the deferred items listed in decision 5, plus the pre-existing open-ending gaps (Commit reachability with hidden chrome, undo conflict resolution [#bd45163454d5](../backlog/bd45163454d5-undo-resolution-surface.md)).
