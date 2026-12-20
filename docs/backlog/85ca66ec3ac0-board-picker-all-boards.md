# #85ca66ec3ac0 — The inspector board picker: the all-boards roster

- **Kind**: undecided
- **Status**: open
- **Origin**: the `inspector-nav` triage discussion; the board row keeps ADR-0150's history menu for now (#d384d594a0c4)
- **Depends on**: #18125cab0e0a (picker roster scrolling) and/or #0bc4de95e55b (search) for the density answer; no hard dependency for the design
- **Blocks**: —

## Question

The inspector's board row opens the navigation history menu (ADR-0150). The alternative deferred from the `inspector-nav` triage is an **all-boards picker** instead of, or in addition to, history: a picker over the board roster (`db.schema(ui.board())` is the obvious source — the demo has 32 boards), with history rows first and the all-boards roster after, the current board marked, a pick navigating through `ui.screen.navigate` and closing the menu in one stamped transaction.

The density question is real: at the picker's 14-logical-pixel row band, 32 boards is ~448 pixels, taller than the 354-pixel viewport, and the home board's roster of morphs hits the same wall. Inner scrolling rides the `morph-scroll` workstream's ADR-0279 picker-roster slice (#18125cab0e0a); search is the find seat's omnibox (#0bc4de95e55b); multi-column or a capped roster are the alternatives. Decide the roster source and ordering, whether history survives as a section or only as back/forward, the current-row mark, and the density shape once a consumer forces it.

Deferred at triage: `inspector-nav` keeps the board row on history; revisit when the all-boards navigation is wanted or the picker-density work lands.
