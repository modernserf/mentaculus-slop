# ADR-0178: The color editor's interaction — row state, three writing commands, and the drop matrix

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

The render ([ADR-0177](0177-the-color-editors-render.md)) lays out a swatch, four sliders, four fields, and an error line. The interaction must let a user type a channel, slide a track, and drop a value in — with the edit state derived until touched, a bad buffer recorded rather than throwing, and the drop accepting exactly what a channel editor can hold.

## Decision

**Four intents, three writing commands, one shared compose, and a drop that accepts a real RGBA.**

1. **The row state.** `color.editor.rows` holds four `[buffer, caret, anchor]` triples (`db.entity.editor`'s shape), `color.editor.focus` the focused index (default 0), `color.editor.error` the last rejection. Absent rows derive from the value, so a never-typed editor shows its subject; a write of the value disposes the rows (and the error), so the next render re-derives canonical buffers.

2. **The intents and commands.** `color.editor.edit(morph, rows, focus)` stores the row state per keystroke, press, and drag (retract-carried, no-op suppressed). `color.editor.submit(morph, channel)` is the no-veto enter branch: `color.editor.parse(channel, buffer, v)` parses through `string.parse.value` and checks the domain (int 0–255, or float 0.0–1.0 for `a`); success composes and writes the value and disposes rows/focus/error, while failure records `db.error.type_mismatch(expected, received)` — the expected string the channel's domain, the received the raw buffer — and writes nothing else, so the edit state stands and the error line paints. No new error case. `color.editor.channel.set(morph, channel, value)` is the slide: the current RGBA with one channel replaced, the alpha position divided by 100 at the write, retract-carried and no-op suppressed, rows and error disposed but focus kept. `color.editor.set(morph, rgba)` is the drop: a whole-value replace, `type.check(color.rgba(), value)`, rows/focus/error disposed.

3. **Composition is one predicate.** `color.editor.compose(out, value, channel, v)` is the four-clause channel replacement both writing paths call; a non-RGBA value or an unknown channel fails. No channel arithmetic is written twice.

4. **The press and drag walks.** `color.editor.press([rows, focus], rows0, w, pt)` accepts a point only in a field's band (the slider's area declines — the slide gesture is the compositor's), places the caret through `ui.field.index.at`, collapses the anchor, and focuses the row; the handler follows a successful press with `ui.focus(morph)` and one edit command. `color.editor.drag([rows, focus], rows0, w, focus0, pt)` extends the focused row's selection the same way. Enter is checked before ordinary keys, so `"enter"` never inserts.

5. **The drop clause and the tear-off.** `ui.view.drop(cmd, morph, pt, value)` requires `type.check(color.rgba(), value)` and the point inside the swatch's rect (4..w−4, 4..36), and yields `color.editor.set(morph, value)`. A symbolic slot, `color.transparent()`, a non-color, and a release elsewhere all decline silently (no fall-through). The swatch tears off under the `color` view carrying the value, so the editor is both a source and a target; acceptance cues stay deferred ([ADR-0142](0142-the-drop-clause-and-the-release-rule.md)'s posture).

6. **The mode table.** In browse mode: a field press places the caret and focuses; keys edit; enter submits; a slider press/drag/release is the compositor's slide (the view sees only the resulting `slid`, plus a transparent `pointer.down`/`pointer.up` it ignores); the palette partner's swatch accepts a tear only in select mode. In select mode: the whole editor frame is selectable and movable, fields and sliders take no caret or slide, and the swatch tears out. The view never reads the mode; the assembly and the compositor gate the gestures.

7. **The tests.** The entry's `test()` drives the handle through `test.deliver`: a slide commits once with the right value and disposes the state; a bad buffer records the error and preserves the value; a valid submit clears it; the drop accepts a fitting RGBA and declines transparent, a symbolic slot, and a point outside the swatch; a non-RGBA subject renders the empty card.

## Consequences

- Per-keystroke edit commands keep the whole session in the log (the existing editor posture); the unlogged overlay question (DESIGN.md #70) is unchanged.
- A channel submit writes only its own channel; committing several requires pressing each row and entering. That is the same one-field focus discipline the entity editor uses, and it keeps every write a single channel command.
- The alpha text path stores unquantized floats while the slider path quantizes to 0..100; the render shows the difference honestly (a typed 0.372 shows `0.372`, a later slide snaps it to a hundredth).
- The shared compose and parse predicates are the natural seams for a future hex field or channel copy/paste; neither is planned now.

## Amendment (2026-12-20)

[ADR-0277](0277-the-tear-off-landing-policy.md)'s amendment supersedes the no-fall-through sentence: a tear-off release over a declining swatch or any other non-accepting frame now falls through to the screen-parented spawn at the ghost's released top-left. The clause's accept/decline matrix is otherwise unchanged.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
