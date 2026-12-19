# ADR-0082: The basic editors — `value.editor`, `db.entity.editor`, `string.parse.value`, and the inspector's create actions

- **Status**: Accepted
- **Date**: 2026-12-05

## Context

DESIGN.md row #62's first slice: creating and editing values and entities from the UI. The modal palette's select half (ADR-0070) names a morph and presents it read-only — value, view, params, geometry — and `demo.view.set`/`demo.view.toggle` special-case view re-pointing with one named target per command. What nothing provides yet is the gesture that starts from nothing: mint a morph, type a value into it, re-point its view, label it — the loop that makes the environment self-hosting. The lineage for the shape is ResEdit as much as the inspector: the Smalltalk inspector covers the read half — browse and present — while ResEdit, the classic Mac resource editor, is the write half's ancestor — a running system's small typed chunks of data, each edited through a small purpose-built editor specialized to the type (BITMAP, ICON, MENU, STR#), every edit committed and live on the running application. The editors this record fixes are that stance's first turns: the type decides the presentation, and the resource-fork reading — shared typed chunks referenced by id, edited in place — is already the house shape for styles, patterns, bitmaps, and faces (ADR-0002, ADR-0075, ADR-0078). The workflow this record decides against:

1. Select mode, inspector, **new value** — a morph appears carrying `value.editor` with the default value `[]`, selected.
2. Type `ui.screen.navigate(demo.board(), {})`, press enter — the text validates and the value saves.
3. **edit morph** — a second morph appears carrying `db.entity.editor` on the first morph's entity.
4. Change `ui.morph.view` to `db.command.view`, add `db.command.view.label` `"Home"`, press enter — the first morph turns into a Home button.

Both editors are minimum viable: single-line buffers, no wrapping, no pretty-printing (ADR-0077's layout is a later consumer). Better editors will come; this record fixes the shape everything later grows inside.

What exists to build on, none of it changed:

- **The single-line text field** (ADR-0053): `demo.editor.*` — buffer as state, caret/anchor selection model, the splice/insert/backspace/move arithmetic over a monospace cell, the `{pointer.down, pointer.move, key}` capture set, the caret prop, no provisional edits (every visible character arrives through the machine).
- **The in-language read half** (ADR-0063): `string.parse` — pure, `ok`/`fail` with the incomplete/invalid classification. But its results are **goal and definition clauses**; there is no value form.
- **Typed commands** (ADR-0059): pure `db.command.batch` expansions committing one stamped transaction; the no-op suppression; failure vetoes, throws decline.
- **The no-veto submit** (ADR-0063 decision 6, landed): `repl.session.submit`'s batch branches on the parse classification and records both readings of the intent — a parse failure is transcribed, never gated on.
- **Mint at the gesture** (ADR-0070's `demo.morph.copy`): `uuid.now` is an effect and the batch clause is pure, so the handler generates the id and passes it in.
- **Declared morph params** (ADR-0080): a view declares its param interface as data (`ui.view.param` datoms), `ui.view.param.of` the uniform read; computed fallbacks are render code.

The gaps this record fills: the value-read parse does not exist (the workflow's buffer `ui.screen.navigate(demo.board(), {})` must denote the command **box** — a goal parse lowers it to `Predicate::Call`, and executing a command box as a predicate throws `db.error.does_not_exist`; the harness-side value round trip in `printer.rs` — `parse_top` → lower → materialize — has no in-language surface); no view edits a value; no view edits an entity's datoms; and select mode masks view-bound events for every morph but the palette (ADR-0070), so a freshly created editor is untypeable until browse returns.

## Decision

Six decisions, taken together. The recurring shape: the field is the promoted `demo.editor` mechanics; the editors are thin views over it; every act is a typed command; validation failures are recorded state, never silent.

### 1. `string.parse.value(value, source)` — the value-read half of the round trip

A static builtin beside `string.parse` (ADR-0006 output-first; the checked-decode convention): parses `source` as **one expression in data position** — the buffer denotes data, nothing executes, code is data end to end (`ui.screen.navigate(demo.board(), {})` denotes the command box). Exactly one solution for string input; the outcome is a value — `ok(v)` / `fail(db.error.parse.incomplete(message, span))` / `fail(db.error.parse.invalid(message, span))`, the classification shared with `string.parse`. Lowering runs against an ident-table snapshot (resolution is the pure read of committed state; parse records nothing); the buffer must be **ground** — a free name or `_` fails invalid (stored values are always ground, so an unground buffer has no denotation to save); clause literals stand (a clause value is a value, its internal variables the clause's own). One refinement the lowering itself dictated: **a buffer that computes is not a value** — infix arithmetic, comprehensions, and splats hoist predicates (ADR-0013's sugar) and evaluate, so they fail invalid (`ComputingTerm`); the operator box's data spelling is the prefix box-head form `+(1, 2)` — the printer's canonical rendering, which is exactly what re-parses as data. Implementation is the printer round-trip path generalized: `parse_top` → one item → value-position lowering (hoists rejected) → materialize → the groundness walk (stopping at `clause` heads).

This closes the round-trip contract's value direction in-language: `string.render(v)` → `string.parse.value` → `v`, flat or pretty (ADR-0077's canonical-form-equivalence claim gains its in-language proof, and the editors get their validation for free).

### 2. The editors are standard views over a promoted field

Two view entities, `value.editor` (a view of any value) and `db.entity.editor` (a view of any entity — the morph's `ui.morph.value` names the subject per `db.entity.view`'s rule: a 0-item box is the entity itself, a fresh UUID an unnamed one). Both render **one line** — `ui.style.card` background, `ui.doc.style.body` text (the `value.view` resources; no new styles), the selection rect and `ui.section.caret` prop, the capture set `{pointer.down, pointer.move, key}` — and grow **one error band** under the field when a validation error stands (the message through `string.display`'s `db.error.message` walk; the band is the frame's second line, the size write riding decision 3's commands).

The field mechanics cannot stay demo vocabulary — standard views must not depend on demo content — so the `demo.editor.*` single-line helpers (`splice`, `index.at`, `insert`, `backspace`, `delete`, `move`, `key`, `down`, `mods.plain`, `insertable`, the render and deliver walks) promote to a shared **`ui.field.*`** namespace, cell width an explicit argument throughout (the editors pass a fixed constant; in-language measurement remains 8.7's). The promoted edit walk is pure — it computes, never commits:

```
ui.field.edit([buffer, caret, anchor], old_buffer, old_caret, old_anchor, event, cell)
```

Each editor's `ui.view.handle` reads its state, runs the walk, and executes **its own** edit command with the triple; the REPL's migration onto `ui.field` is deferred, not decided against. (Name open to the glossary landing; `ui.field.*` is the working choice — position: the standard single-line field, usable by any view.)

The editors declare their param interfaces (ADR-0080's contract, now with its second consumers):

| Param                            | Declaration         | Meaning                                                                                                                 |
| -------------------------------- | ------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `value.editor.buffer`            | 1-item (no default) | The edit buffer. **Absence derives at render**: `string.render` of the value — the never-typed field shows its subject. |
| `value.editor.caret` / `.anchor` | 2-item, default 0   | The ADR-0053 selection model, morph-scoped.                                                                             |
| `value.editor.error`             | 1-item (no default) | The last submit's failure value. Absence = the last submit committed clean (or none ran).                               |

`db.entity.editor` carries the same four under its own namespace; its absent-buffer derivation renders the subject's datoms as the attr-box list (decision 4). The derivation is one shared clause per editor (`value.editor.text(text, morph)` and `db.entity.editor.text(text, morph)`), called by render, handle, and submit alike — the never-typed editor submits a no-op canonicalization, which is the correct reading.

Handlers follow the standing shape: `pointer.down` places the caret and sends `ui.focus` (ADR-0054's click-to-focus policy); keys and moves compute through `ui.field.edit` and execute the edit command; `"enter"` executes the submit command.

### 3. The submit commands: one shape, the no-veto rule, asymmetric rejection

- **`value.editor.edit(morph, buffer, caret, anchor)`** / **`db.entity.editor.edit(...)`** — one keystroke, one command, one transaction: the `repl.session.edit` shape verbatim (retract-carried state writes, the no-op suppression free).
- **`value.editor.submit(morph)`** — the pure batch branches on `string.parse.value` (the `repl.session.submit` no-veto shape): `ok(v)` retracts any error, retract-carried asserts `ui.morph.value := v`, and canonicalizes the buffer to `string.render(v)` (the buffer always agrees with the value at rest, and each submit proves the round trip); `fail(e)` asserts `value.editor.error := e` and writes nothing else — the transaction commits either way, recording what was typed. Same-value writes are unspelled (the `demo.view.set` discipline). Incomplete buffers record the error like anything else — one uniform enter rule for v1 (the REPL's insert-a-newline-instead is a per-consumer refinement, deferred). The submit cannot be database-rejected: its batch writes only the morph's own value attr, which carries no constraint — so no catch, and the shape stays minimal.
- **`db.entity.editor.submit(morph)`** — the same branching; the ok branch parses the buffer into the attr-box list and expands it against the subject (decision 4). This submit **can** be rejected: the batch writes arbitrary attrs on an arbitrary entity, and constraint enforcement is integrity at commit — the base handler throws `db.error.constraint(entity, attr, constraint)` with requiredness mapped to `db.schema.attr_required()` (the landed mapping). The handle clause catches it and executes **`db.entity.editor.reject(morph, error)`** — a second command in a second transaction recording the error param and the error band's size write; the rejected transaction committed nothing, so the buffer stands uncommitted and all-or-nothing holds. (Attr _types_ are not commit-enforced — ADR-0003's conformity-not-integrity stance — so v1 rejections are exactly one/unique/required.)

The submit sketch (glossary form; the no-op elisions summarized in comments):

```
db.command.batch(batch, morph)::
    value.editor.text(buffer, morph)
    string.parse.value(r, buffer)
    try ok(v) = r
    then
        string.render(canonical, v)
        // the value write, the canonical buffer, the error's retraction,
        // and the size's shrink back to one band -- retract-carried
        // (ADR-0009), same-value writes unspelled (the demo.view.set
        // discipline); reading the old buffer/value first decides each
        // move, the repl.session.edit shape
        batch = [...]
    else
        fail(e) = r
        batch = [
            [db.op.assert(), morph, value.editor.error(), e]
            [db.op.assert(), morph, ui.morph.size(), grown]
        ]
    end
end
```

### 4. The entity buffer: the attr-box list, per-attr set-replace

The `db.entity.editor` buffer is **one expression: a list of attr boxes** — the glossary entry-body notation, `string.parse.value`-parseable because it is ordinary data:

```
[ui.morph.value(ui.screen.navigate(demo.board(), {})), ui.morph.view(db.command.view()), db.command.view.label("Home")]
```

Submit semantics are **per-attr set-replace**: each attr named in the buffer is replaced wholesale — its current values not spelled are retracted, its spelled values asserted (card-many attrs spell every survivor); `attr()` — the 0-item box — retracts the attr's whole set; **attrs absent from the buffer are untouched**. The untouched rule is what makes the tool safe: omission can never silently destroy, and a datom whose value renders as the `<box:id>` placeholder (unparseable — ADR-0030's standing round-trip exemption) can be deleted from the buffer to edit around it. The derived buffer spells every datom, so an untouched resubmit expands to the empty batch. No-op suppression and same-EAV netting (the commit path's assert-first sort) carry the rest.

(Entity refs inside the buffer spell the 0-item box form — `db.command.view()`, the printer's canonical rendering; a bare `db.command.view` is a variable, and the value read rejects it unground.)

Shape alternatives examined and rejected: a **map** `{attr => value}` (keys are ground attr idents, so it works, but the retract spelling is awkward — a bare key would overload the set reading — and the list form _is_ the stored entry notation, `string.render`-native both directions); **transact-triple lines** (the subject slot repeats on every line — noise; the triples are the storage form, not the presentation); the **pretty-printed entry form** (head-name identity is not what the editor edits — it edits datoms, and the entity has no head).

### 5. The inspector's create actions: demo-level commands, one mode handoff

Select mode's action area gains a second row — **new value**, **new entity**, **edit morph** — three `demo.inspector.button` instances dispatching through the standing click walk. The commands follow the `demo.morph.*` precedent (demo-level; promotion waits for the second-consumer rule; ids minted at the gesture — `uuid.now` in the handle clause, the batch clause pure):

- **`demo.morph.new.value(screen, new)`** — asserts the five required morph attrs on the fresh entity: value `[]`, view `value.editor`, parent the screen (chrome), a cascade position (the presenting screen's origin offset by 20·n over the screen morphs already presenting an editor), a one-band size; selects it.
- **`demo.morph.new.entity(screen, new)`** — the same skeleton with view `db.entity.editor` and value the minted UUID itself — a fresh unnamed entity, the editor its first presentation.
- **`demo.morph.edit(target, editor)`** — the editor morph's value is the selected entity, view `db.entity.editor`, mounted on the screen, the **editor** selected. Enabled whenever a selection exists — it edits whatever is selected, morph or not (the disable rule is the captureless convention; the read-only select half already presents non-morph selections).

**The mode handoff**: each create command also retracts `ui.screen.mode` in the same transaction. Select mode masks view-bound events for every morph but the palette (ADR-0070) — a newly created editor is untypeable until browse returns, so the create gesture **is** the enter-editing gesture, HyperCard's tool-choice reading: choosing new value hands you the field. Selection persists across the handoff, so returning to select still targets the morph for **edit morph**, and the editor for close. The create handler cannot focus the new field — `ui.focus` on an unrendered morph is a defined no-op (the frame exists only after the post-batch render) — so click-to-focus after create stands: accepted MVP friction, the first thing the focused-morph exemption would fix.

The workflow, walked against the decisions: new value creates E (selected, mode → browse); the field click focuses; each keystroke is one `value.editor.edit`; enter parses the command box into `ui.morph.value` and canonicalizes the buffer; returning to select, edit morph creates F editing E; F's derived buffer spells E's datoms as attr boxes; the view line changes and the label line joins; enter's batch replaces `ui.morph.view` and asserts `db.command.view.label` in one stamped transaction; E re-renders as a **Home** button whose click completes and executes the navigate command (ADR-0059's flow); close retires F. E keeps its dormant `value.editor.*` params after the flip — undeclared extra data stays legal (ADR-0080), the state harmless and re-usable if the view flips back.

### 6. What this slice deliberately is not

No in-palette editable fields (the select half stays read-only; row #62's remaining slices); no multi-line editing, wrapping, or pretty buffers (ADR-0077's consumers grow into them); no completion, highlighting, or error-position marking beyond the message band; no REPL migration onto `ui.field`; no type-compatibility check on view re-pointing beyond what the database itself rejects (the ADR-0054 invariant stays documentation until the in-palette editor makes it checkable at edit time).

## Rejected alternatives

- **Parse the buffer as a goal and evaluate it** — the goal form executes, and `ui.screen.navigate(demo.board(), {})` dispatches as a predicate: does-not-exist. Values-as-data need the data-position parse; the goal form stays the REPL's.
- **Buffer-with-assignment** (`v = <expr>`, parse as goal, read the binding through `apply`): no new builtin, but the notation leaks the machinery — the user types a binding to store a value — and the free-name rule would need inventing anyway. The value parse is the honest surface.
- **The editors carry the demo helpers under `demo.*`**: standard vocabulary cannot depend on demo content; the promotion is the `demo.nav.*` convention's second-consumer rule firing (`ui.field`'s second consumer is `db.entity.editor` arriving with `value.editor`).
- **Editor state as a separate session entity** (the `repl.session` shape): the morph _is_ the state — `ui.morph.value` the subject, the edit state extra data (ADR-0054's fold-in precedent, the demo editor's own landing shape). A session entity would add an id indirection for nothing.
- **Silent veto on parse failure** (the batch just fails): a zero-solution expansion is a silent decline (ADR-0059) — the user's enter would do nothing, visibly. The no-veto rule (ADR-0063 decision 6) records both readings of the intent; the editors inherit it unchanged.
- **In-batch requiredness pre-checks** (replicate ADR-0020's scan in-language to avoid the throw): duplicates machinery whose home is the commit path, and the catch-and-record flow is two lines of handler. The rejection display is a feature — the error value names the entity, attr, and constraint.
- **Exempt focused morphs from select-mode masking now** (the ADR-0070 amendment): the principled fix, but the mode handoff covers this slice with one retract in an existing transaction; the exemption changes delivery machinery and deserves its own record when the friction is real.

## Consequences

**Easier:**

- The environment creates and edits its own content from the UI: values, entities, morph views, labels — the self-hosting loop's first turn, every act a stamped command riding the approval flow (undo and audit read the log, nothing new owed to T5.3).
- The round-trip contract's value half closes in-language; `string.render`/`string.parse.value` become the editors', the REPL's future, and any tooling's value↔source pair.
- ADR-0080's param declarations gain their second consumers — the editors declare and read through the table, and the inspector's params display already reads the same source of truth.
- `ui.field.*` gives every future single-line field one implementation (the REPL migration is now a refactor, not a reimplementation).

**Harder:**

- One engine surface joins: `string.parse.value` — the record's only machinery change, and it is the printer round-trip path exposed.
- The entity editor is a power tool: per-attr set-replace means a named card-many attr must spell every survivor (the derived buffer does, so the hazard is only hand-edited buffers), and a typo'd `attr()` retracts an attr's whole set — caught and displayed where requiredness objects, silent where nothing does (the log records the retract either way).
- Select-mode handoff means creating a second editor mid-edit re-enters browse each time — two overlapping editors flip the mode twice. Accepted at this scale; the focused-morph exemption dissolves it.
- Editors keep their edit state after their subject's view flips away — dormant extra data, harmless but present (the flip-back reading makes it a feature).

**Follow-up work this creates:**

- **Engine**: the `string.parse.value` builtin with the classification/groundness tests and the `string.render` round-trip property test.
- **Glossary**: the `ui.field.*` promotions (mechanically moved from `demo.editor.*`, tests riding along); `value.editor` and `db.entity.editor` — views, params, the `edit`/`submit`/`reject` commands with executable batch tests in the `demo.view.set` shape (expansion, no-op, no-veto fail branch, the requiredness reject through a live commit); the render/handle tests over `test.deliver`.
- **Demo**: the three commands and the second action row; the driver test walking the workflow end to end (create → type → enter → edit morph → flip → button); the e2e probe row; goldens re-blessed where the select half paints.
- **Docs**: glossary entries for the new vocabulary (the DESIGN.md summary table grows when they land); browser.md's Views section and the DESIGN.md row #62 amended with this record (done with it).

## Amendment (2026-12-05, first live use): the entity editor is a table

The review's first pass on the landed editors reshaped the entity editor and the field's face - recorded here so the record stays the owner:

- **`db.entity.editor` is a table, not one line** - the buffer-as-one-expression gives way to one **one-line text input per datom** (the row's text still the `attr(value)` source form, `string.parse.value` the per-row validation), laid out like `db.entity.view`: a read-only identity row first - **the entity's id displayed as if it were the `db.id` attr**, the uuid in source form through `uuid.format` (the builtin this drove native; `uuid.parse` its decided pair) - and the button bar. The edit state is `db.entity.editor.rows` (per-row [buffer, caret, anchor] triples, deriving from the subject when absent) plus `db.entity.editor.focus`; save parses each non-blank row into the same per-attr set-replace (blank rows are deleted), commits, and disposes of the edit state; **reset disposes without committing**. Save-on-enter is gone - **the bar's add/save/reset buttons are the editor's controls**.
- **The fields ride the body font** - `ui.style.field` (the harness-cell stopgap) retires; the field text is `ui.doc.style.body` and the caret/index geometry is `font.measure` arithmetic over the caller's face (the monospace-cell stopgap retired; the line height the caller's, the face's native band). The shared walks live in `ui.field.*` (`ui.field.view`/`edit`/`index.at`/`splice`/...).
- **`value.editor` is unchanged** in gesture (one line, save on enter, the canonical buffer) - just the body font and the measured caret.
- **The editors gallery** (`demo.board.gallery.editors`) depicts the same example entity (`demo.editors.specimen`) in all four presentations - the read-only views beside the editors that edit the same state.

## Doc sync landed with this record

DESIGN.md's ADR index and row #62 (the first slice decided; the in-palette fields and multi-selection remain); browser.md's Views section (the two standard editors) and Interaction modes (the mode handoff); WORKPLAN's T7 row (7.27) and the unsequenced checklist.

## Amendment (2026-12-08, the deferral closed): the editors and the REPL ride the `ui.input` presets

Decision 2's standing deferral — "the REPL's migration onto `ui.field`" — is closed by [ADR-0103](0103-input-presets.md), which splits the visual text input out of the editors the way ADR-0102 split the button out of `db.command`: a standard `ui.input.preset` schema whose members own the chrome, band, and face of a one-line editable field. `value.editor` renders the headline variant (`ui.input.headline`, band 22 — the one-band size and the error-band arithmetic move with it), `db.entity.editor`'s rows the body variant (`ui.input.body`, band 20, the field band unchanged), and the REPL's input line the body variant with its `> ` prompt moved to a text section beside the field — the prompt leaving the input, the caret and selection riding the measured walk instead of the `ui.section.caret`-at-cell arithmetic, the press arithmetic unchanged. The editors stop calling `ui.field.view` directly; the walk itself is untouched, the presets wrapping it with the variant's chrome, and the handlers' measurement faces follow the render face (`ui.input.headline.text` / `ui.input.body.text`).

## Amendment (2026-12-08, [ADR-0107](0107-harness-face-retirement.md)): the reference editor migrates

The first amendment's wording — "the field text is `ui.doc.style.body` and the caret/index geometry is `font.measure` arithmetic over the caller's face" — now covers the reference field itself: [ADR-0107](0107-harness-face-retirement.md) retired the harness face the demo editor's stopgap rode, so `demo.style.field` retires for `ui.doc.style.body`, `demo.editor.cell` retires, and the editor's caret/selection/press geometry runs through the shared measured walks (`ui.field.view`/`edit`/`index.at` over the caller's face) at the standard body-field band (20px over the 14px line height). The reference field remains the one direct `ui.field.view` caller — the bare, chromeless walk this record promoted — now over the same face the standard editors and the REPL measure with.

## Amendment (2026-12-08, the entity button's subject): the entity button mints two entities

Decision 5's "**`demo.morph.new.entity(screen, new)`** — the same skeleton with view `db.entity.editor` and value the minted UUID itself — a fresh unnamed entity, the editor its first presentation" is amended by [ADR-0112](0112-the-entity-button-mints-two-entities.md): the self-reference made the fresh editor edit its own machinery (its rows were its own `ui.morph.*` attrs, a save could resize or re-parent it, and the stored 44-height contradicted the five-row derivation). The command is `demo.morph.new.entity(screen, subject, new)` — two ids minted at the gesture, the editor morph carrying the skeleton's five attrs with `ui.morph.value := subject`, the subject a bare uuid with no datoms, existing through the editor's reference until the first save. `demo.morph.new.value`'s self-reference is untouched — the value being edited is the morph's own value attr; there the self-reference is the point.

## Amendment (2026-12-19, no mode handoff)

[ADR-0251](0251-layered-posture.md)/[ADR-0252](0252-interactive-delivery.md) make screen chrome always windowed and interactive in every mode (view-bound delivery is no longer masked). A fresh screen-mounted editor is typeable in select mode, so the **selection handoff survives but the `ui.screen.mode` retraction is deleted** from `ui.morph.create`'s screen branch and from every demo constructor/opener; the create gesture no longer enters browse.
