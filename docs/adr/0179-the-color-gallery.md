# ADR-0179: The color gallery — specimens, a swatch row, a palette partner, and one new golden

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

The color editor's review surface must show the whole loop: a value edited in place, the same value torn off, and a drop landing somewhere. The demo's gallery boards are the established review surface ([ADR-0065](0065-gallery-boards.md)); each component family has one, reached from the graphics board and home.

## Decision

**One new board, `demo.board.gallery.color`, with two editors, four swatches, a palette partner, and two reach cells.**

1. **The board and its caption.** `demo.board.gallery.color` carries a caption doc at (24, 24) — what the editor is, how the slider's gesture works, how select mode tears the swatch off — plus the content below. It is labelled `colors`.

2. **The specimens.** Two `color.editor` morphs at (24, 192) and (312, 192), each 260×154: one opaque (`color.rgba(64, 128, 192, 1.0)`) so the alpha row reads at rest, one translucent (`color.rgba(220, 80, 40, 0.5)`) so the composited fill and the 0..100 position differ visibly. A swatch row below at (24, 360) carries four 40×28 `color` morphs — two real RGBAs, a gold, and one symbolic `color.tint()` — so a viewer can see a source that tears off and one whose drop would decline.

3. **The palette partner.** A `color.theme` morph presenting `demo.theme.classic()` at (600, 192), 148×58: the review surface shows the whole loop, editor → palette. The board does not write it at render; a drop during a session writes it through the landed `color.theme.set` ([ADR-0168](0168-the-theme-view-interaction.md)).

4. **The reach cells.** A `graphics` button at (600, 360) on the colour board, a `colors` button at (760, 112) on the graphics board (its next free cell), and home's `colors` link at (528, 420) (its next free cell). The board is off-screen at boot, so the screen goldens are untouched.

5. **The golden policy.** One new golden, `docs/screenshots/demo.board.gallery.color.png`, blessed through the ordinary manifest path; every pre-existing golden is verified byte-identical. The board's `test.screenshot` datom is the manifest entry, and the manifest test's ordered list names it.

## Consequences

- The gallery is the first surface where a slider is genuinely interactive at review time, so a regression in the slide gesture is visible without a driver probe.
- The palette partner is a real theme entity; an accidental drop in a live session edits the classic palette (undoable, and exactly the intended loop). The golden is captured from stored data, before any gesture.
- The symbolic swatch is deliberate: it depicts a tear-off source whose only legal landing is another `color` view, not an editor or a palette slot.
- The board is a picture of the editor's rest state; the focused-field and error states are pinned by the entry's test, not by a second golden.
