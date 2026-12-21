# ADR-0266: Text bursts and gesture tokens — the shared deterministic burst helper

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

ADR-0264 decides deterministic word bursts for text-field handlers and one shared token per multi-command pointer gesture. This record pins the helper's home and contract, the session-state derivation, the editor wiring, and the bitmap/pattern gesture tokens. The inspector-fit pass has not landed in this workstream; its companion-write token remains a recorded integration note on `#cfa020ef6d80`.

## Decision

1. **The shared helper lives in `ui.field.burst.*` beside `ui.field.edit`.** It is pure glossary vocabulary: `ui.field.burst.class(out, old, new)` classifies a buffer change deterministically from the old/new grapheme lists (common prefix/suffix diff; insertion/deletion; word versus boundary from the edited graphemes, with whitespace via the pinned `string.trim` rule and ASCII alphanumerics, underscore, and non-ASCII bytes treated as word characters); `ui.field.burst.next(out, prev_token, prev_phase, kind, fresh)` applies the transition table over phases `none`/`neutral`/`insert`/`delete`/`fresh`; `ui.field.burst.token(token, phase, entity, attr, old, new, extract, fresh)` is the one-call editor wiring helper.

2. **Session state is derived from the log, preserving existing command shapes and batches.** Each edit transaction already records its old/new attr values in `db.tx.datoms`, and its group token in `db.tx.group`. `ui.field.burst.state` reads the last logged transaction: if it carries a group token and touches the editor's state entity, `ui.field.burst.run` scans that contiguous token run backwards to find the latest buffer-changing text edit (skipping companion writes, treating missing buffer attrs as caret writes), yielding the current token and burst phase; otherwise it returns `[fresh, "none"]`. `ui.field.burst.effects` extracts the old/new buffer through a caller-supplied extractor clause (`ui.field.burst.extract.string` / `.triple` or an inline rows-and-focus clause). Old sessions and ungrouped states therefore behave as sessions starting fresh without any schema change or extra write.

3. **The transition rules match ADR-0264.** A caret/navigation write (`class = "caret"`) joins the active token and turns an open burst into `fresh`; consecutive carets with no open burst stay `neutral` (or `fresh`). Same-kind word edits continue the token; a boundary edit joins the current token then closes to `fresh`; switching insert/delete mints a fresh token; a first text edit in `neutral` continues the session token. `ui.field.burst.state` derives `neutral` when a run contains only caret writes, `fresh` when a caret trails a text edit or the last edit was a boundary, and `insert`/`delete` when the last transaction was a same-kind word edit. Handlers mint the candidate token with `uuid.now` at the gesture and pass the chosen token as the trailing argument of `db.command.execute/3`.

4. **Editors wired.** The `db.command` label field (through `demo.inspector.extension`, which now groups `db.command.edit` commands), the `db.entity.editor` rows, `value.editor`, the `repl.session` input (`repl.session.write`), `string.editor`, `color.editor` rows, and the demo bitmap/pattern creation forms all mint/thread the token through the helper. Submit, cancel, reset, row add/remove, style picks, and other discrete commands remain ungrouped and therefore end the text burst outside it. Edit command shapes, batch clauses, and stamps are unchanged.

5. **Gesture tokens.** `ui.gesture.token(token, fresh)` reads the last logged transaction's group token. The bitmap editor mints a fresh token on pointer press and passes it through every stroke/paint command of that press and through subsequent moves/releases (reusing the last token while the stroke cursor stands); the pattern editor likewise groups the press's `stroke.begin` with the release's data toggle/run (`stroke.end`) and uses fresh tokens on direct clicks. The character editor's bitmap strokes use the same press/move/release reuse rule. The inspector-fit companion write integration remains: when the fit pass lands, its post-commit command must be executed with the gesture's token (or inherit it inside the grouped handler extent).

## Consequences

**Easier:** all editor handlers share one deterministic classification/transition helper and require no new persistent schema; log replay already carries everything needed to reconstruct the active burst; pointer gestures group naturally because their cursor state already serializes the press/move/release sequence.

**Harder:** the prior-state scan is log-derived (bounded to the current token run), and the extractor is supplied per editor because draft-state attrs differ; a handler that commits an unrelated grouped write touching a different entity ends the session context. Adding a new text editor requires passing the right buffer attr and extractor.

**Follow-up work:** the fit-pass companion-write token stays noted on `#cfa020ef6d80`; keyboard shortcuts and their targeting remain `#b49094bc4d8e`.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
