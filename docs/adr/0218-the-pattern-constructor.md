# ADR-0218: The pattern constructor — the two-field form, the bounded square, and the in-place transform

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

The constructor registry (ADR-0135) has three flows: the two simple minters and the bitmap form flow (ADR-0138). The pattern family had no creator at all. The triage decision fixed the shape: a form flow — `demo.morph.new.pattern.open` registered and listed, `demo.form.pattern` declaring width and height over `ui.view.param` with suggested 8 × 8, and an unlisted `demo.morph.new.pattern.commit` that validates, mints the blank pattern, and transforms the form morph into the tile editor. No encoding field: patterns are 1bpp and the packing is pinned (ADR-0216).

One dependency was open: slice 3 consumes the create-and-mount skeleton `color-create` phase 1 was to promote (the fourth constructor copy trigger from `#a690af7f3e20`). That workstream has not landed; per the charter's merge-order note, this slice takes over the promotion rather than copying a fourth (fifth) cycle of the cascade and writer application.

The remaining forks were the field interface and defaults, the size bound and its error line, the two-command wiring and params-to-items mapping, the blank product's bit, the transform details, and the undo story.

## Decision

**A two-field form over the shared create-mount skeleton; valid input mints a blank square pattern and transforms in place to the tile editor.**

1. **The create-and-mount skeleton is promoted to `demo.create.mount(batch, new, value, view, screen, params, family)`.** It owns the cascade arithmetic — `origin + 12 + 20·n` per morph parented to the screen whose view is a member of the `family` list — and applies `ui.morph.create` to the computed position with the caller's params. Each constructor supplies only its value, view, params, and family roster; the three existing constructors (`demo.morph.new.value`, `demo.morph.new.entity`, `demo.morph.new.bitmap.open`) rewire onto it in the same pass, so the fourth form flow adds no copy. `#a690af7f3e20`'s skeleton half is closed; its `ui.view.create` clause half stays dormant.

2. **`demo.morph.new.pattern.open(screen, form)` is the registered constructor.** Shape `[ui.screen(), ui.morph()]`, `db.schema(db.create())`, `db.create.type(pattern())` (the user-conceived product, the pattern document, not the form scene). Its batch calls the skeleton with value `[]`, view `demo.form.pattern()`, params `[[ui.morph.size(), size(240, 80)]]`, and family `[demo.form.pattern()]`. The menu lists it as the fourth row in id order; the width/height of 240 × 80 and the 8+14·n picker row fit need no frame change for four rows.

3. **The form view `demo.form.pattern` ignores its value and declares two text fields.** `demo.form.pattern.width` and `.height` are `[buffer, caret, anchor]` triples with constant defaults `["8", 1, 0]` — the suggested 8 × 8 spelled as the select-all reading; `demo.form.pattern.focus` defaults 0; `demo.form.pattern.error` has no default. No `ui.view.of` datom (the form stays unlisted in view-as). `demo.form.pattern.frame(h, err)` is the shared frame-height clause: base 80 (two 20-pixel fields, the 24-pixel bar, 4-pixel pad), 100 with the standing error band. Presses route by band (`demo.form.pattern.press`/`.drag`), keys through `demo.form.pattern.key` (the editors' measured walk over `ui.input.body.text()`), each gesture committing one `demo.form.pattern.edit(form, width, height, focus)` command; the create button executes the commit with a fresh id minted at the gesture; cancel executes `demo.morph.close(form)`.

4. **The field contract is bounded positive square counts: 1..32 inclusive per field, width equal to height.** `demo.form.pattern.valid(n, buf)` parses through `string.parse.value` and requires an int in 1..32 (the bound is pinned at 32 here); the commit additionally requires `w = h` because the pattern grid is square by the family contract. Error messages are the `db.error.parse.invalid` value with a field-naming line: `"width must be between 1 and 32"`, `"height must be between 1 and 32"`, or `"pattern size must be square, got W×H"`. Width is checked first, matching the bitmap form's first-offender order. A failure records `demo.form.pattern.error` and grows the frame one band; nothing else writes (the no-veto rule). A valid submit clears a standing error.

5. **`demo.morph.new.pattern.commit(form, pat)` mints and transforms in place.** The form passes itself and the gesture-minted product id (the params-to-items mapping dissolves exactly as in ADR-0138: the batch reads the declared params off the form; no mapping vocabulary). Valid: one stamped transaction asserts the pattern entity's `db.schema(pattern())` membership (the view's subject check requires it), `pattern.size(bitmap.size(w, h))`, and `pattern.data` from `pattern.fill(data, size, 0)` — all-clear blank, draw ink, matching the bitmap form's blank — and re-points the form morph: view `demo.form.pattern()` → `demo.editor.pattern()`, value `[]` → `pat`, size to the tile-editor convention `(w·8 + 8, h·8 + 28)`, `pattern.scale(8)` asserted, selected (retract-carried), `ui.screen.mode` retracted when standing. The form's params stay as dormant extra data, so undo of the submit restores the form with typed state. Invalid: no pattern writes, the form stands. The commit is unlisted; only the form's create button builds it.

6. **Review surface and tests.** The graphics board gains `demo.morph.graphics.pattern.form` (view `demo.form.pattern`, value `[]`, 240 × 80) with its own golden `docs/screenshots/demo.morph.graphics.pattern.form.png`, beside the pattern specimen and editor. `demo.create.constructors`'s enumeration test grows to four members in id order. Form tests cover defaults rendering, typing and submit, invalid and non-square branches, cancel, mode handoff, and direct commit expansion; every pre-existing golden stays byte-identical.

## Consequences

- Patterns now have all three surfaces: a punned view, a demo editor, and a registered creator. The constructor roster grows by one and the shared skeleton now carries the cascade/selection/handoff for every constructor.
- Requiring width equal to height is honest about the square mask but makes a non-square entry a user-facing error rather than a stretched product; if rectangular patterns ever land, the form can stop coupling the two fields in the same place the family doc changes.
- The blank product is all-clear rather than a starter dither; the user draws ink (the bitmap form's blank posture). A future "starter pattern" could join the constructor params without changing the wiring.
- The skeleton promotion touches the three existing constructors' batches; their tests pin that the expansion is byte-for-byte the same writer application, so the promotion is behavior-neutral. The workstream's merge with `color-create` will rebase on this promotion rather than duplicating it.

## Doc sync landed with this record

`docs/demo.mnt`: `demo.create.mount` and the three rewires, `demo.morph.new.pattern.open`/`.commit`, `demo.form.pattern` and its params/commands/tests, the form specimen; `docs/browser.md`: the create-tier paragraph; `docs/DESIGN.md`: the ADR index row; `docs/backlog/a690af7f3e20-create-mount-skeleton.md`: the skeleton-half closure; `docs/backlog/bedd1266cb7c-media-predicates-clauses.md`: the pattern builtin coordination note.
