# ADR-0155: The slideshow deck's record — one ordered board list and a stored cursor

- **Status**: Accepted
- **Date**: 2026-12-12

## Context

Boards are navigated one at a time: `ui.screen.navigate` re-points `ui.screen.board`, and nothing represents an _ordering_ of boards, a position within one, or a way back to it. A presentation is today a person clicking board links in the right order and hoping not to lose their place. The demo can show what a board is; it cannot show a talk.

The workstream's triage settled the shape before implementation: a show is authored data — a document, not a board — and the surfaces wanted are a list editor, an existing-board picker, and a small presenter's remote. This record fixes the record; the surfaces ride [ADR-0156](0156-running-is-derived.md) and [ADR-0157](0157-the-two-views-and-the-remote.md).

## Decision

**A show is an instance of the `demo.slideshow()` schema carrying one ordered list value of boards and one stored cursor; the whole-list write is the undo unit; a named, reversible migration to per-slide entities waits for the first slide-shaped consumer.**

1. **The sequence is one list value.** `demo.slideshow.slides` is `list.of(ui.board())`, card one. A slideshow is a sequence, so a board may appear more than once. The alternatives are rejected for stated reasons: card-many board refs have no order to store and set semantics would collapse a repeated board; a cons chain makes `prev`/`next` and "slide 7 of 20" pay a walk for random access the list already gives; per-slide entities are the named migration below, not the starting point. The precedent is `ui.screen.history`'s `[list.of(ui.board()), int()]` shape, deliberately **not reused**: history is the user's browsing trail, a show is authored content.
2. **The cursor is stored and authoritative.** `demo.slideshow.cursor` is `int()`, card one, absent reads `0` — the ordinary-signal convention `ui.screen.mode`/`ui.screen.origin` already set. It is **not derived from `ui.screen.board`**: a presenter wanders off-deck (a question, a tangent) and the deck must remember where it was. Every cursor write carries its retract when one is present (`demo.slideshow.set_cursor`, the ADR-0009 discipline), since absent is legal.
3. **The whole-list write is the undo and merge unit.** Insertion, removal, and reorder rewrite the whole list in one transaction; undo restores the prior order, not one index, and two simultaneous reorders conflict at the list rather than at an element. This is exactly as coarse as `ui.screen.history`'s incremental datom, and it is accepted as a known cost, not a bug. The write helpers are `demo.slideshow.set_slides` and `demo.slideshow.set_cursor` (retract-carried, no-op-suppressed), composed by the expansions `put_slide`, `take_slide`, and `shift_slide`.
4. **The migration is named and reversible.** Slide entities — `demo.slide(show, board, pos)`, or an explicit order term — replace the list when the first of thumbnails, per-slide framing (a slide as `(board, origin)`), or notes/timing arrives; reorder then costs 2N datoms instead of 2. The thumbnail version is precisely the "first picker/preview consumer" DESIGN.md #67 waits on; #67 is **not** reopened by the deck. The list of names defers the board-puns/embed question cleanly rather than routing around it.
5. **The cursor remap rules are the editor's coherence.** An insertion at or before the cursor moves it `+1` so the current slide stays current; an insertion after the cursor leaves it; the empty deck's first insert keeps the cursor at `0` (there is no displaced current slide to follow). A removal before the cursor moves it `−1`; a removal at the cursor leaves it on the next slide, clamped to the new last index (and `0` when the deck empties); a removal after it leaves it. A reorder follows the current slide when it is the one moved, and shifts the cursor to keep the same slide current otherwise. Advances may leave the cursor past the end after a trailing removal; reads tolerate it (`list.at` fails, the control goes dead) — the standing constructor-checked, render-tolerant posture.
6. **Dangling board refs are tolerated, never pruned.** Navigation verifies nothing, an absent board paints an empty page, the name walk falls to the uuid, and the remote's readout still says `5 / 12` while the page is blank — the deck briefly lying about itself, the first visible symptom of the deferred garbage question. Reads stay pure; cleanup belongs to the storage/GC workstream.

The record as seeded:

```
demo.slideshow          db.schema(db.schema())
demo.slideshow.slides   db.attr.type(list.of(ui.board()))   db.constraint(db.constraint.one())
demo.slideshow.cursor   db.attr.type(int())                 db.constraint(db.constraint.one())
```

## Consequences

**Easier**: a show is one entity and two attrs — no new machinery, no presenting flag, no view-state; the editor's whole-list writes are ordinary retract/assert batches, stamped and undoable; the ordering semantics live in three small pure expansions (`put_slide`, `take_slide`, `shift_slide`) that the render and the command tests share.

**Harder**: insertion and reorder rewrite the whole list, so undo is coarse and concurrent edits conflict at the list; a long deck's rows overflow a fixed-size editor frame (the view clips, the standard views' posture), and a real scrollable row list is follow-up work; the `demo.slideshow()` schema carries no formal constraint tying `cursor` to the list length, so the reads carry the tolerance.

**Follow-up work**: the slide-entity migration on its named trigger; a standard board-title attribute (ADR-0055 deferred it) once a list must name boards the deck did not label; and the storage/GC pass that makes dangling refs impossible.

**Amendment (2026-12-15, [ADR-0189](0189-db-label-vocabulary.md)):** the deferred standard board-title follow-up is resolved by the universal display attr `db.label`. `demo.slideshow.board.name` now delegates to `db.label_of`, and the former `demo.board.label` attr migrated onto `db.label`; the decision above is unchanged.
