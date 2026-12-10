# ADR-0119: `bitmap.position` — the bitmap plane's cell value

- **Status**: Accepted
- **Date**: 2026-12-09

## Context

[ADR-0116](0116-grouped-argument-shapes.md) grouped the bitmap editor's cell plumbing into single `[x, y]` slots under the charter's no-new-types constraint, and recorded the decline conditionally: "the pair list is the stored shape, and a wrapper would put a conversion at every command boundary. If either earns its keep later, it is a new ADR."

The grouping is what made the type askable. Cells are now single-slot arguments threaded across `demo.bitmap.editor.stroke`, `demo.bitmap.editor.line`, `demo.bitmap.editor.line.walk`, and `demo.bitmap.paint`; named in three shapes (`[ui.morph(), list.of(int())]`, `[bitmap(), list.of(list.of(int())), int()]`, and the `demo.bitmap.editor.last` attr's `[int(), int()]`); compared as whole values in the stroke's no-op guard and the walk's terminal case (`try c = t`); and accumulated into lists fed to a builtin — `bitmap.put` validates them pair-by-pair in the engine. No consumer reads "any two ints": every one treats the pair atomically as a cell address. The vocabulary lacked the name for the unit the code was already carrying.

The family already speaks integer geometry. `bitmap.size`'s attr type is `[int(), int()]` — "pixel counts are ints, the `pattern.size` precedent, not the float `size()` geometry type" (ADR-0075) — and `ui.position` sets the entry shape for a plane's position value (`db.doc` + `db.shape([float(), float()])`). The bitmap plane's position half was missing. The name also settles itself: `bitmap.size` is taken by the attr, so a size _type_ under the family name is impossible — `bitmap.position` is the symmetric slot the family's geometry vocabulary actually has open.

## Decision

**`bitmap.position` is a value type — the cell address on the bitmap's integer plane — and the cell pipeline migrates wholesale to it.**

1. **The entry.** `bitmap.position` mirrors `ui.position`'s entry shape: `db.doc` plus `db.shape([int(), int()])`. Origin top-left, y-down, units are bitmap pixels (integers — the `pattern.size`/`bitmap.size` int convention, not the float logical-pixel geometry). The type says the plane; the name says the role. Considered and rejected: `cell` (more literal — a grid address — but it breaks the geometry-vocabulary uniformity: every plane's position value is position-typed, and the components stay x, y) and `pixel` (wrong: the pixel is the _value_ at an address — the ink — not the address).

2. **The pipeline migrates wholesale.** `demo.bitmap.editor.last`'s attr type and stored values; `stroke`'s box `(morph, cell)` with `db.shape([ui.morph(), bitmap.position()])` — the batch head takes the whole cell and needs no destructuring at all (the same-pixel guard unifies the stored box against the command's cell); `line(out, from, to)` and `line.walk`'s cursor/target as boxes (the bind-then-destructure spelling — `bitmap.position(x0, y0) = from`); `demo.bitmap.paint`'s shape `[bitmap(), list.of(bitmap.position()), int()]`; both editors' `paint.at` constructing once at the divide-and-floor boundary (`cell = bitmap.position(fx, fy)` — the plane conversion is where the value is _born_, then threading it is why it exists) and threading it; and `bitmap.put`'s pixels as `list.of(bitmap.position())` — the engine's pixel validation accepts exactly the box, with the type's name in the mismatch reports. No half-migration: a conversion seam between the demo's boxes and the builtin's pairs would be precisely the boundary cost ADR-0116 declined the type to avoid.

3. **What does not migrate, recorded.** `bitmap.size`'s attr value stays the bare `[w, h]` pair — the counts pair, destructured at every read, no consumer treating it as a unit; `ui.font.character.offset` stays the `[left bearing, baseline offset]` metrics pair (not a position); `bitmap.get`/`bitmap.set` stay flat `x, y` (single-pixel operations name both coordinates at the call site — no value exists as a unit there); the editors' canvas points stay `ui.position` (float logical pixels).

4. **Stored shape rides the seed-once posture.** Sessions predating this carry bare pairs in `demo.bitmap.editor.last`; the editor degrades on them (the same-pixel suppression misses, the Bresenham connect re-segments) until a hard reset re-seeds. Precedent: ADR-0074's `resized` payload amendment from a bare size to typed position + size pairs. [ADR-0116](0116-grouped-argument-shapes.md)'s declined-inventions list is amended accordingly — the decline's premise (a type invented before its customers exist) expired when the grouping created them.

## Consequences

- The shapes name the concept: `db.shape([ui.morph(), bitmap.position()])` reads as "the editor, the cell to advance to" — the ADR-0074 lesson (typed payloads over bare pairs) applied where it earns its keep, not everywhere.
- The engine's pixel validation collapses to one box shape; malformed input (arity, non-int components, a bare pair) throws `db.error.type_mismatch` naming `bitmap.position(x, y)` in the report instead of `[x, y]`.
- Test expectations spell the box (`test.eq(hline, [bitmap.position(0, 0), bitmap.position(1, 0), …])`) — more verbose than bare pairs, but the list reads as the pixel run it is.
- Costs: one glossary entry, one builtin seam, the seed-once reset for stale sessions. Goldens are untouched (the values are internal; rendering is identical).
- If a second integer-geometry value earns its keep (the character editor's font-pixel grid is the candidate to watch), it rides this precedent; `bitmap.size`'s attr value stays bare until a consumer treats it as a unit.
