# #1919725c98bb — Derive screen navigation history from the command log

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0068 (decision 4 and its amendment); `docs/browser.md`; #c67190eecdcd (navigation remainders)
- **Depends on**: #c67190eecdcd
- **Blocks**: —

## Question

ADR-0068's pointer model was derived, not stored: replaying the stamped navigation commands from boot reconstructs the browser stack exactly. The amendment then made `ui.screen.history` **maintained derived data** — a stored `[H, p]` datom written incrementally by the three navigation commands — for a performance reason: the inspector's per-render replay scan grew with every committed stamp (~106 ms per derivation at 319 stamps, twice per render). The proposal under consideration: retire the maintained datom and go back to deriving browse history from the db command log, restoring "the log, not a parallel state, is truth" for navigation — undo of a navigation would then need no datom restore, boot replay needs no model arithmetic, and there is one less screen attr to keep convergent.

The cost that forced the amendment has not gone away, so the question is really about the derivation's shape: a cached derivation keyed on the log tail (recompute only new stamps), riding the contractual log-order surface (ADR-0206) and possibly the engine-visible stored queries item (#db8d120f0a4d), versus accepting the read cost now that the scan vocabulary is faster, versus keeping the datom and declining. A resolution amends or supersedes ADR-0068's amendment, re-points the history menu (ADR-0150) and back/forward reads at the derivation, and lands with #c67190eecdcd's `demo.nav.*` promotion bullet settled in the same stroke.
