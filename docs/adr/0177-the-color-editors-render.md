# ADR-0177: The color editor's render — a swatch, four rows, one error line, and shared geometry

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

A `color.rgba` value needs a channel-level editor, and the slider ([ADR-0176](0176-the-slider-and-the-slide-gesture.md)) is its control. The frame must show the value as a whole (so the eye judges it), one row per channel (so the hand can change one), and a place for a rejected submit — without resizing as errors come and go. The card recipe, the body input, and the focused-row caret rule already exist; the question is the layout and the degrade.

## Decision

**A 32-pixel swatch over four rows over a fixed error line, one geometry predicate, the empty card for anything but an RGBA.**

1. **The frame.** A card background — the theme view's inline recipe (background fill, tone stroke, 6-pixel radius) — with 4-pixel gutters. The swatch spans the inner width at 32 high and is the drop target. Four rows at 20 high on a 24-pixel stride: a bare channel label (`r`, `g`, `b`, `a`) in the body face at 1×, a slider filling the rest, and a fixed 44-pixel `ui.input.body` field at the right. One 14-pixel error line under the rows, painted whether or not an error stands, so the frame never resizes and no command writes geometry. The exact numbers are pinned by the shared predicate below; the morph's stored height is 154.

2. **One geometry predicate, two readers.** `color.editor.layout(rows, w)` yields four rows `[index, label, y, label_x, slider_x, slider_w, field_x, field_w, range]` — the swatch's constants and the error line's y stay literal in the one render clause and the drop clause. Render builds both controls from these rows; the drop clause hit-tests the swatch. One walk, so a resize cannot disconnect paint from acceptance.

3. **The channel roster.** `color.editor.channels(chs)` is the one definition of the four channels: `r`/`g`/`b` over `range.to(0, 256)` and `a` over `range.to(0, 101)`. The layout, the submit's channel lookup, and the tests read it.

4. **The swatch and the degrade.** The swatch is a section at (4, 4) sized `(w - 8, 32)` with one inline-styled rect: the value as the fill, a 1-pixel foreground border (exactly `color`'s posture, so transparency still reads as a swatch). The swatch section stamps `ui.section.drag(ui.drag(value, color()))` — the tear-off source, select mode only. No checkerboard stands behind it in v1: alpha reads from the `a` row and the composited fill; a pattern-backed swatch is deferred with the trigger "a consumer that must judge alpha against mixed content". A subject that is not `color.rgba` degrades to the empty card.

5. **The labels, the caret, and the registry.** Labels are primitives in `ui.input.body.text()`, positioned before every child section (the primitives-before-sections rule). The focused-row key `ui.input.focused()` passes `ok()` for exactly one row — the focused index — and `fail()` for the rest, so the frame caret hoist lifts one bar and the compositor paints it. The view stamps `db.schema(ui.view())` and `ui.view.of(color.rgba())` (the value shape, since `color()` already names the swatch view); its params are `color.editor.rows` (no default — absence derives), `color.editor.focus` (default 0), and `color.editor.error` (no default).

6. **The derived rows.** `color.editor.rows.of(rows, morph)` reads the stored rows when present, else derives four `[buffer, caret, anchor]` triples from the value through `string.render` — the alpha float unquantized, so the field never loses precision to the slider. `color.editor.values(vals, val)` separately yields the four slider ints (`r`, `g`, `b`, and the alpha position `floor(a * 100 + 0.5)`).

## Consequences

- The fixed error line trades a little vertical space for geometry stability; an error can never move a control under the hand.
- The swatch's border is `color`'s, deliberately duplicated rather than shared — the two views agree by convention and by the same one-line recipe, and the theme view already made that choice.
- A checkerboard needs a pattern with a consumer; the trigger is named so the decision is not lost.
- The geometry predicate is load-bearing in two clauses; its test and the view's test pin it together, as `color.theme.slots` does.
