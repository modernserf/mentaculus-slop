# ADR-0083: The inspector ladder pane — one palette, three tiers, mode-gated activeness

- **Status**: Accepted
- **Date**: 2026-12-06

## Context

The modal palette (ADR-0070 decision 9, as amended by ADR-0082) renders as two zones: two 20-pixel mode rows over a mode-specific half. The bottom half is whichever mode's content — browse: the board label and home/back/forward; select: the picked morph's read-only presentation and the actions. Three costs have accumulated against that shape:

1. **The silhouette constraint.** The actions row must share the band the browse nav row occupies (y 224–248) "so the palette's silhouette never changes" — a constraint that exists only because the bottom half swaps wholesale. Both halves carry parallel y-bookkeeping (`demo.inspector.browse_half`/`select_half`), and the constraint taxes every future row.
2. **The mode barrier on create.** New value / new entity live in the select half, though ADR-0082's own rationale — "the create gestures start from nothing" — has nothing to do with the mode. Creating anything means entering select mode first, and the mode handoff (create retracts `ui.screen.mode`) fires on every create even when select was entered only to reach the buttons.
3. **The stale selection is hidden, not disarmed.** Selection persists across the handoff (ADR-0082), but browse mode displays nothing about it. The two-zone design leaves a selection armed while hiding it — the destructive-action hazard lives exactly in the mode flip.

The discussion that named the alternative: Smalltalk spent its three mouse buttons on semantic tiers — red activate, yellow the object's menu, blue the world's menu — all simultaneously available on one pointer. We have one button, so ADR-0070 bought the tiering with an explicit mode datum; the two-zone palette then bought mode visibility by _swapping content_. But the inspector is chrome and always on the glass, so the cheaper buy is to print all three tiers permanently — world → board → morph, top to bottom — and let the mode gate which rows are live. A Lisp-machine who-line, not a pop-up menu.

## Decision

Amending ADR-0070 decision 9. Decisions 1–8 stand untouched: the mode datum (`ui.screen.mode`, absent = browse), the machinery-implemented select mode (assembly capture opt-in, delivery masking, press-select, `ui.morph.place`/`ui.morph.resize`), the palette exemption via `ui.view.palette`, the selection ring, the create commands and the mode handoff (ADR-0082).

1. **One ladder pane.** The palette renders every tier at a fixed position, top to bottom in containment order — world (mode toggle, then nav), board (create), morph (presentation, then actions). No half swaps; no content appears, disappears, or moves. The mode changes which rows are _live_, never what is _painted_.
2. **The mode rows become one toggle row.** A single 20-pixel row at y 22–42 carrying both states side by side — browse at x 8, select at x 66, 56 wide each — the active one marked by the `demo.style.mark` tab, both always enabled ("switching away is the click" carries over; the no-op suppression absorbs setting the current mode).
3. **Tier activeness.** Nav (home/back/forward) and create (new value / new entity) are mode-independent — nav always was state-derived (`demo.nav.back`/`forward`), create starts from nothing (ADR-0082). The morph tier is where the mode gated: edit, pick, copy, close rendered captureless-disabled unless the screen was in select mode **and** a morph was selected. Disabled-in-browse was honest _because the pane displays the stale selection_ — the presentation lines (data/view/params/geometry, or "nothing selected") render in every mode; the palette is the browse-mode selection indicator. (**Amended by ADR-0085**: the mode gate retired — the actions are selection-gated, mode-free, so the pane acts on exactly the selection it displays and the ADR-0084 spring's select-then-release flow lands.)
4. **No ring in browse.** The machinery's selection ring advertises "presses here mean select-things", which is false in browse mode; it stays select-mode-only (ADR-0070/ADR-0074 stand). The palette's presentation lines are the only browse-mode selection display.
5. **The dispatch collapses.** `demo.inspector.browse.click` and `demo.inspector.select.click` retire into one region walk over the fixed ladder; per-tier activeness needs no mode test in the dispatcher because a captureless-disabled button's click never arrives from the machine (the synthetic-delivery guards keep failing honestly).
6. **Geometry.** Frame 136×262 at position (336, 8) — the viewport is 480×280, so the ladder fits with 10 logical pixels of margin. Bands: grip 0–18; toggle 22–42; rule 46; board label 50; nav row 66–90 (home 40 / back 36 / fwd 32 on one row, the 7.21 per-label widths); create row 94–118 (value 38 / entity 42); presentation lines 122–200 (body bands at 16-pixel pitch, five lines when selected, "nothing selected" alone otherwise); edit row 204–228 (40); actions row 232–256 (pick 32 / copy 36 / close 40). Four-pixel inter-row gaps throughout.
7. **Retired:** `demo.inspector.mode_rows`, `demo.inspector.mode_row`, `demo.inspector.browse_half`, `demo.inspector.select_half`, `demo.inspector.browse.click`, `demo.inspector.select.click`. New: `demo.inspector.toggle` (one mode state), `demo.inspector.nav_half` (board label + the three nav buttons), `demo.inspector.create_row` (value/entity), `demo.inspector.morph_half` (presentation + actions, taking the mode-derived activeness flag).

## Consequences

- The silhouette constraint and the two halves' parallel y-bookkeeping die; adding a row is one band and one dispatcher region.
- Create works from browse; the mode handoff now fires only when a create happens in select mode (where it is load-bearing — select masks view-bound events, so the fresh editor is untypeable until browse returns).
- Activeness is per-row mode policy, plainly visible: the ADR-0070 decision 9 claim "views never read the mode" still holds — the palette is a view, and it reads the mode for _its own_ chrome, as it always did.
- The pane is ready for the row-#62 in-palette editable fields: a field is a row whose activeness is mode-gated like the actions'.
- The eventual one-button escape — a chord- or right-click-select (the browser `contextmenu`, the ADR-0076 shell-chord precedent) — would delete the masking modes entirely and leave this pane as the whole design; recorded as the open question it is, not decided here. (The additive lighter escape since landed: ADR-0084's spring rents the modes for the chord's duration without deleting them — the deletion stays open.)
- Tests: the `demo.inspector` structural test rewrites for the fixed child list (16 kids unselected, 20 selected); the driver tests' chrome-click coordinates remap (the helpers are centralized); `demo.png` is the only golden touched (the chrome paints in no gallery golden); the browser e2e gains the palette-interaction rows the probes never had.
