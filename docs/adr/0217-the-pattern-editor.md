# ADR-0217: The pattern editor — the bit vocabulary, the single-ink gesture, and the tile editor

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

The pattern view ([ADR-0216](0216-the-pattern-view.md)) made a pattern presentable, but the mask bits were still reachable only by rewriting a source definition. `bitmap` has the per-pixel vocabulary (`bitmap.get`/`bitmap.set`/`bitmap.fill`, `bitmap.put`, `bitmap.line`) and a demo-level pixel editor (`demo.editor.bitmap`); `pattern` had two attrs and nothing else. The two questions for this slice were the bit vocabulary (which must be native, because the packing arithmetic is the same out-of-language ruling ADR-0075 gave the bitmap family) and the editing surface (the demo editor the bitmap precedent justifies).

The editor copies the bitmap editor's mechanics — a card over the morph frame, a zoomed canvas section capturing `{pointer.down, pointer.move, pointer.up}`, a stamped command per gesture, points un-translated by a published canvas inset — while keeping the tool model at one ink tool. That is the explicit lean from triage: the bitmap's ink/eraser toggle is a second consumer of complexity this editor does not need yet, and a click on a cell with one ink tool naturally toggles the bit instead.

## Decision

**Three pattern builtins, one demo tile editor, and one gesture per stroke.**

1. **The bit vocabulary is three Rust builtins** (`src/interp/builtins.rs`, registered in `HEAD_NAMES`, dispatched from `src/interp/machine.rs`, documented as `predicate.builtin()` glossary entries):
   - `pattern.get(bit, p, x, y)` — the int 0 or 1 at 0-based tile pixel `(x, y)`, x right / y down from the top-left; bounds violations fail, a non-pattern operand or malformed entity content (non-square/zero size, non-bytes data, length not stride × side) throws `db.error.type_mismatch` — the `bitmap.get` discipline.
   - `pattern.set(out, p, x, y, bit)` — pure update: out unifies with the re-packed data bytes; the bit slot is the int 0 or 1; same bounds/throw discipline — the `bitmap.set` shape without an encoding slot.
   - `pattern.fill(out, size, bit)` — the uniform-fill constructor: the packed bytes of a square size × size mask with every bit 0 or 1 (pad bits 0); malformed inputs throw — the `bitmap.fill` shape, enforcing the square positive grid the family doc states.
     The packing is the pinned classic-Mac convention from ADR-0216: row-major, top-left, rows padded to whole bytes (`stride = ceil(n/8)`), MSB-first, bit 1 = ink.

2. **`demo.editor.pattern` is the demo-level tile editor.** Like `demo.editor.bitmap` it stays in the demo layer until a second consumer appears. The morph's value is the pattern entity ref; the drawn card carries the mask at the working zoom, the recessive grid (`demo.pattern.editor.grid.style`, tone 1px), and a `W×H` caption in the body face. The working zoom is the declared view param `pattern.scale` with constant default 8 — the same attr the pattern view declares with default 1, overriding per view — read through `ui.view.param.of` by render and dispatch.

3. **The canvas and its geometry are published.** `demo.editor.pattern.canvas.at(out)` binds the 4-pixel inset both the render and the dispatch read (the `demo.editor.bitmap.canvas.at` precedent); `demo.editor.pattern.cell.at(cell, p, point(px, py), s)` divides by the zoom, floors, and declines outside the mask. The frame size convention is the bitmap editor's: `(n·s + 8, n·s + 28)` with the caption line under the field.

4. **One ink tool; click toggles, drag paints a run.** A pointer down computes the cell, reads its current bit through `pattern.get`, and begins a stroke with target bit `1 - bit` through `demo.pattern.editor.stroke(morph, cell, bit)` (records `demo.pattern.editor.last`, a `bitmap.position`, and `demo.pattern.editor.ink`, the int target). A pointer up computes the release cell: a same-cell release executes `demo.pattern.editor.toggle(morph, cell)` (the single-bit flip through `pattern.get`/`pattern.set`, clearing any cursor); a different-cell release executes `demo.pattern.editor.stroke.end(morph, cell)`, which walks `bitmap.line` from the start cell to the release cell, folds the run through the pure helper `demo.pattern.editor.apply` (the byte-level fold using the pinned packing, since the entity-reading `pattern.set` cannot chain a run), writes `pattern.data` retract-carried in that one stamped transaction, and clears the cursor and ink. Pointer moves are ignored; the run is the press-to-release line. Both `stroke.end` and `toggle` are shaped `[ui.morph(), bitmap.position()]`; `stroke` is `[ui.morph(), bitmap.position(), int()]`.

5. **No edit buffer.** Patterns are small and values are immutable: the only per-gesture state is the stroke cursor (`last`/`ink`), not a copy of the data. Each release commits at most one `pattern.data` write, so durability and undo scale with gestures; an already-matching run still clears the cursor as a no-op data write. The press itself is a stamped stroke-begin command (audit-visible); the data commit is the release's.

6. **The review surface is the graphics board.** `demo.morph.graphics.pattern.editor` (view `demo.editor.pattern`, value `demo.pattern.gray50()`, size 72×92 at the default zoom 8) joins the pattern specimen, carrying its own golden `docs/screenshots/demo.morph.graphics.pattern.editor.png`. No wire change: the editor renders with existing primitives and captures existing event kinds. Every pre-existing golden stays byte-identical.

7. **Tests.** The glossary entries pin all three builtins (bounds failure, malformed-content throws, round-trip bits, fill bytes), the editor's render tree (size, capture set, grid/ink child count), the delivery path through `test.deliver` (a click toggles one bit, a drag paints a row run, undo of the release transaction restores the pre-run data), and every helper's no-op/state clearing path.

## Consequences

- Patterns now have a complete authoring surface vocabulary: read, write, blank, and a live editor; the editor is demo-level and can be promoted if another consumer appears.
- `pattern.view.tiles` (the view's tiling) and the editor's cell arithmetic both read the pinned packing; `pattern.get`/`pattern.set` are the public contract, and `demo.pattern.editor.apply` is a demo helper over bytes for multi-cell runs. A future `pattern.put` value-level run predicate could absorb the helper if another consumer needs it.
- The single ink tool means clicking erases as readily as it inks; there is no tool toggle to label, so the canvas caption stays the `W×H` readout.
- The editor's press writes a stamped stroke-begin transaction before the release's data transaction; undo of the release restores the data and (by compensation) the cursor state. A future coalescing rule for gesture transactions can collapse the pair without changing the view or command contracts.
- The bit builtins land against `#bedd1266cb7c`'s pending media-predicate re-homing; they join `bitmap.*` as natives now and are noted on that item for the sweep.

## Doc sync landed with this record

`docs/glossary.mnt`: `pattern.get`, `pattern.set`, `pattern.fill` entries and tests; `docs/demo.mnt`: the editor view, attrs, commands, helpers, tests, and specimen; `docs/browser.md`: the pattern editor and builtin prose; `docs/stdlib.md`: the pattern bit-vocabulary paragraph; `docs/DESIGN.md`: the ADR index row; `docs/backlog/bedd1266cb7c-media-predicates-clauses.md`: the coordination note.
