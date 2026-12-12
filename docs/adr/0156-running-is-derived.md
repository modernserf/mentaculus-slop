# ADR-0156: Running is derived, and the resume control is the only surface that notices

- **Status**: Accepted
- **Date**: 2026-12-12

## Context

[ADR-0155](0155-the-slideshow-record.md) gave a show a board list and a stored cursor. What remains is the relationship between the deck and the presented board: how the deck knows it is being presented, and what a presenter sees when they wander off it. The obvious answer — a running flag on the show — is the wrong one: it would be a second source of truth beside the screen's board, and a manual navigation would leave it lying.

## Decision

**There is no running flag. A show is running exactly when the screen presents the board the cursor names; that fact is derived per render, and the navigation commands are the only vocabulary that maintains it.**

1. **The thesis.** Running-ness is a relationship between two pieces of stored data — `demo.slideshow.cursor`'s slide and `ui.screen.board` — never a third piece. Nothing stores it. The navigation commands (`goto`, `next`, `prev`, `resume`) maintain the relationship because they write both sides in one transaction; a manual navigation may break it (that is what wandering is), and the remote's resume control is the one surface that notices. This is `demo.slideshow.on_deck(screen, show)`: it holds iff the cursor's board and the presented board unify.
2. **The on-deck test is board identity, not slide identity.** `on_deck` is `ui.screen.board(screen, b)` unified against `list.at(b, slides, cursor)` — 0-item-box equality. Under duplicates, the control under-reports "you are here" when the cursor sits on the other copy of the same board. That is **correct**: the audience sees a board, not a slide. The test must not be "fixed" into a slide-identity comparison.
3. **The empty-deck guard.** The resume control is live exactly when `n > 0 and not on_deck` and disabled otherwise. An empty deck's `list.at` cannot hold, so the guard is explicit; a per-render derivation, no stored enabledness anywhere — the inspector's `demo.nav.back`/`demo.nav.forward` precedent.
4. **One expansion, four heads.** The shared predicate `demo.slideshow.go(batch, screen, show, i)` composes `ui.screen.move`'s navigation batch (the board re-point and the pan reset to `(0, 0)` — **each slide is a page**) with the cursor's retract-carried write, in one transaction. `demo.slideshow.goto` is the command over it; `next`, `prev`, and `resume` are thin command heads applying it at `i + 1`, `i - 1`, and `i`. This is the `ui.screen.navigate`/`back`/`forward` shape (three heads, one move) and the `demo.character.editor.drag.move` composition idiom. Out-of-range is `list.at`'s failure — the veto: **end-of-deck commits nothing**.
5. **`prev` is not history-back.** It is a forward navigate to slide `i − 1` with the cursor write; `ui.screen.back` stays the user's browsing stack. The accepted consequence: presenting fills `ui.screen.history` with one entry per slide, so the inspector's back button walks the deck. That is what clicking thirty links does, and the log stays truthful.
6. **The readout is 1-based over the 0-based index.** The remote's middle band paints `string.concat(string.render(i + 1), " / ", string.render(n))` in every state; it is a readout first and a control second. Its enabledness is the derived test of decision 3, so an enabled middle button **is** the "you have wandered" alert, and clicking it executes `resume`. `prev` is disabled at `i = 0`, `next` at the end; both are derived per render. `demo.slideshow.status(i, n, show)` publishes the pair (absent cursor `0`, absent slides `0`) so the remote's label and the editor's cursor-row mark cannot drift.
7. **`select` points; `resume` goes.** `demo.slideshow.select(show, i)` is a cursor write with no screen slot and no navigation: the editor's row click must not yank the screen away from the deck being built. The remote's position band navigates (`resume`). The asymmetry is intentional and is written into both entries' docs.

## Consequences

**Easier**: no flag to keep in sync, no migration for a presentation state, and a remote whose every appearance is a pure function of the stored record and the presented board; the commands compose a single shared expansion, so the walk, the veto, and the pan reset cannot drift between the four heads.

**Harder**: the derived test makes a manual navigation a real event, not a no-op — the presenter must press resume, and nothing else tells them; and every `next`/`prev` pollutes `ui.screen.history`, so back/forward walk the deck alongside the user's browsing (accepted; the model is truthful).

**Follow-up work**: the history view (DESIGN.md #66) will show the deck-walk entries for what they are; and if presenting should ever _suppress_ the history write, the expansion is the one place to add the kind.
