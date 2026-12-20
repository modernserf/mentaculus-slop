# #894f017b51f9 — Screen creation and management: authoring new screens and chrome

- **Kind**: undecided
- **Status**: open
- **Origin**: `inspector-nav` (ADR-0289, ADR-0293) — the screen tier landed as a stored active marker over existing screens; creating, duplicating, naming, and deleting screens stays out of scope.
- **Depends on**: —
- **Blocks**: —

## Question

The screen tier treats screens as existing entities: `ui.screen.root`, `ui.screen.root.dark`, fixtures, and future stamped screens. How should a user author a new screen — minting its viewport size/origin/theme/board/history, stamping `db.schema(ui.screen())`, creating a chrome morph (or opting out), naming it (`db.label`/`db.ident`), and duplicating/removing one without stranding its `ui.screen.active` marker or chrome? Is a constructor registry entry the right seam, or a screen command family (`ui.screen.create`/`duplicate`/`delete`)? What owns new-screen chrome defaults, and should the screen picker grow a creation row or stay a pure roster? Lean: a standard writer/command family mirroring `ui.morph.create`'s screen branch, with the picker roster unchanged; decide when a creation consumer exists.
