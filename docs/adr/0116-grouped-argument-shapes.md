# ADR-0116: Grouped argument shapes for the geometric/editor families

- **Status**: Accepted
- **Date**: 2026-12-09

## Context

The demo's geometric/editor predicates thread their coordinate plumbing flat and positional. `demo.character.editor.drag.move(m, ch, px, py, s, ox, oy, a)` takes eight slots, and the same tuple threads through `demo.character.editor.caret.at` (eight), `demo.editor.character.paint.at` (eight), `demo.editor.bitmap.paint.at` (eight), and `demo.editor.character.press`/`.move` (ten each); `demo.bitmap.editor.line.walk` carries eleven (out plus ten). Every call site repeats the tuple verbatim — `db.shape` pins the arity, so adding a field touches every caller — and at the site the slots are hard to tell apart: `demo.character.editor.drag.move(m, ch, 10.0, 62.0, 8, 0, 7, 7)`.

Meanwhile the vocabulary already has every grouping this plumbing needs:

- **`ui.position`** is the point value, and the glossary's own typed commands already take it as one slot with the components destructured in the clause head — `ui.morph.place`'s batch clause is `db.command.batch(batch, morph, ui.position(nx, ny))::` ([ADR-0074](0074-pure-local-resize-gesture.md)); `ui.morph.resize` carries `ui.position` and `ui.size` the same way. The delivered pointer payloads are `ui.event.pointer.*(ui.position(px, py))` boxes, so the point arrives grouped and every one of these predicates immediately flattens it, only for the next predicate in the thread to flatten it again.
- **Pair lists** are an established single-slot shape: the stroke cursor is stored as the pair `demo.bitmap.editor.last` `= [x, y]`, offsets ride as `[snap, oldy]`, and the Bresenham walk's pixels accumulate as `[[nx, ny]]`.
- **The entities in hand own the numbers being threaded.** The glyph `ch` carries `ui.font.character.width` and `ui.font.character.offset`; the instance carries `ui.font.instance.ascent`; the bitmap carries `bitmap.size`. The bodies already re-read several of these slot by slot — and the threading is not even load-bearing everywhere: `drag.move` never reads its `ox` or `oy` slots (it re-reads the offset off `ch`), `press` never reads `inst`, `move` never reads `inst` or `wd`.

The fork: which groupings pay for themselves, where the line is, and what to do when a grouping that would help does not exist in the vocabulary.

## Decision

**Positions ride as their position values, entity-owned numbers are read not threaded, subjects ride as slots, scalars stay flat — and the committed signature changes land with their callers, `db.shape`, and `db.doc` in one commit.**

1. **A position is one slot.** Frame-local UI points ride `ui.position` end to end — the delivered payload's own shape — with the components destructured in the clause head (`ui.position(px, py)` as a head slot) where the body does component arithmetic. Bitmap cells ride `[x, y]` int pairs — the stroke cursor attr's own shape — so the command writes the cell it is handed instead of reassembling it from two slots. No new types: the point value and the pair list are the two shapes the coordinate plumbing already travels in.

2. **Entity-owned values are read, not threaded.** When a slot's value is an attr of an entity already in hand — width and offset off `ch`, the ascent off the instance, `bitmap.size` off `bmp` — the body `db.datom`-reads it and the parameter disappears. The glyph-metrics tail `(wd, ox, oy, a)` leaves every signature it threaded through; predicates read the metrics of the glyph they were handed, exactly as the render walks already do. The reads are indexed EAVT probes of attrs the callers were reading anyway; no observable behavior moves.

3. **Subjects ride as slots.** The editor morph, the glyph, and the instance are the family's subjects and stay parameters. `font.glyph`'s resolution stays with `deliver` — it is the family's one central lookup — and the resolved entities ride. An entity slot is cheap and self-documenting in a way a metric quartet is not.

4. **Scalars stay flat.** The zoom `s` and the paint value `v` are lone scalars with no partner to group with; wrapping them manufactures noise.

5. **The line.** A grouping pays when the slots name one concept that travels and compares as a unit (a point; the walk's cursor and target unify as cells: `try c = t`), when the value already exists as a unit at some call site (the delivered payload, the stored attr), or when the body reads the pieces anyway (entity attrs). It loses when adoption forces constructing, at every call site, a list nobody reads whole, or wraps components used independently: `line.walk`'s deltas `(dx, dy)` and steps `(sx, sy)` are each read separately per step and stay flat. Two groupings the vocabulary lacks were **declined rather than invented**: a glyph-metrics value `(wd, ox, oy, a)` — a fourth copy of numbers two entities already own, which would then need syncing — and a distinct cell type for bitmap pixels — the pair list is the stored shape, and a wrapper would put a conversion at every command boundary. If either earns its keep later, it is a new ADR. (The cell half of this did: once the grouping made cells single-slot arguments threaded across four predicates and named in three shapes, the type's customers existed, and [ADR-0119](0119-bitmap-position.md) minted `bitmap.position` — the decline's premise expired; the glyph-metrics decline stands.)

The committed signature changes (each landed with its callers, `db.shape`, and `db.doc` in this commit):

<!-- prettier-ignore -->
| Entry | Was | Now |
| --- | --- | --- |
| `demo.character.editor.caret.at` | `(caret, px, py, s, wd, ox, oy, a)` | `(caret, ch, inst, p, s)` |
| `demo.editor.character.press` | `(morph, ch, inst, px, py, s, wd, ox, oy, a)` | `(morph, ch, inst, p, s)` |
| `demo.editor.character.move` | `(morph, ch, inst, px, py, s, wd, ox, oy, a)` | `(morph, ch, inst, p, s)` |
| `demo.editor.character.paint.at` | `(morph, ch, pxf, pyf, s, ox, oy, a)` | `(morph, ch, inst, p, s)` |
| `demo.character.editor.drag.move` | box `(morph, ch, px, py, s, ox, oy, a)` | box `(morph, ch, inst, p, s)`; shape `[ui.morph(), ui.font.character(), ui.font.instance(), ui.position(), int()]` |
| `demo.editor.bitmap.paint.at` | `(morph, bmp, pxf, pyf, s, w, h, v)` | `(morph, bmp, p, s, v)` |
| `demo.bitmap.editor.stroke` | box `(morph, x, y)` | box `(morph, cell)`; shape `[ui.morph(), list.of(int())]` |
| `demo.bitmap.editor.line` | `(out, x0, y0, x1, y1)` | `(out, from, to)` — cells |
| `demo.bitmap.editor.line.walk` | `(out, acc, x, y, x1, y1, dx, dy, sx, sy, err)` | `(out, acc, c, t, dx, dy, sx, sy, err)` — cursor and target as cells, deltas/steps flat |

`demo.editor.bitmap.deliver` and `demo.editor.character.deliver` keep their outward `(morph, ev)` shape; they drop their metrics/size reads (the callees read their own now) and hand down the grouped point — `ui.position(px - cx, py - cy)` for the canvas-local translation the ADR-0111 inset requires. `p` is always a `ui.position` in the character family (the glyph canvas works in logical pixels, cellized by the divide-and-floor in `paint.at`/`drag.move`) and the cell pairs are always int lists in the bitmap family (the stored pixel grid).

## Consequences

- The editor families' plumbing shrinks from eight–ten slots to four–five, and the sites read as intent: `demo.character.editor.drag.move(m, ch, inst, ui.position(10.0, 62.0), 8)` says morph, glyph, instance, point, zoom. Adding a glyph metric now touches the bodies that read it, not every caller and `db.shape`.
- Dead plumbing dies with the threading: `drag.move`'s never-read `ox`/`oy`, `press`'s and `move`'s never-read `inst`/`wd` copies are gone; each predicate reads exactly the attrs its body uses.
- Cost: one to three extra `db.datom` probes per predicate call (the metrics reads moved from the dispatcher into the callees). These are indexed attr reads of datoms the callers were reading anyway; the demo's driver tests and goldens confirm byte-identical behavior, and every test verdict is unchanged.
- The convention governs new editor-family code — positions as values, entity attrs read, scalars flat — and the idiom ADR for splat and pattern-matching-output adoption ([ADR-0117](0117-splat-and-pattern-output-idioms.md)) picks the expression forms these bodies use on the grouped slots.
- The walk's cell grouping makes the terminal case and the recursion read as the pixel algebra they are (`try c = t`, `walk(out, acc2, [nx, ny], t, …)`); the deltas and steps stay flat, per the line above.
