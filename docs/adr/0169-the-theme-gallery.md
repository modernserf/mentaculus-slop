# ADR-0169: The theme gallery — five authored palettes on one board

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

The theme view ([ADR-0167](0167-the-theme-view-render.md), [ADR-0168](0168-the-theme-view-interaction.md)) is unreviewable as a single morph: its point is four palettes side by side, with a `use` button and cross-theme swatch drops. The demo has only `demo.theme.classic` and `demo.theme.dark`, and the dark golden's colors are stored as `ui.screen.root.dark`'s own data rather than a chosen palette. A gallery needs contrasting palettes, and a gallery board is the review surface the other views already use ([ADR-0065](0065-gallery-boards.md)).

## Decision

1. **The board is authored, not derived.** `demo.board.gallery.theme` carries a caption doc and exactly five morphs: `demo.theme.classic`, `demo.theme.dark`, solarized light, solarized dark, and hot dog stand. Each morph's `ui.morph.value` is the theme entity and its `ui.morph.view` is `color.theme` — the review surface is the real view, not a drawing of it. A query-driven generator would add a mechanism for five fixed rows; none is warranted.

2. **Layout.** One caption band across the top, then the five 260×58 frames in two columns: classic/dark, solarized light/solarized dark, hot dog stand, with the board's graphics button beside the last. The frame is wide enough for the longest `db.ident` on the identity line beside the 28-pixel `use` button. The board's extent is derived from its contents (ADR-0065), so it is not a screen golden.

3. **The three new themes are demo data with pinned ids.** Solarized light: `#FDF6E3`/`#B58900`/`#586E75`/`#073642`; solarized dark: `#002B36`/`#B58900`/`#93A1A1`/`#EEE8D5`; hot dog stand: `#FFF4D6`/`#FFC72C`/`#C8102E`/`#3B2412` (bun cream, mustard, ketchup, dark brown). Each declares `db.schema(color.theme())` and four real `color.rgba` slots. Exact channels are demo data, tunable in `docs/demo.mnt` without touching the view's contract.

4. **Reach and goldens.** Home's next free grid cell hosts a themes link at (528, 376); the graphics board gets a themes button at (760, 68). Both are off-screen at boot — the home link past the last visible row and the graphics board not presented at boot — so the two screen goldens stay byte-identical, recording [ADR-0157](0157-the-two-views-and-the-remote.md)'s off-screen finding explicitly. The graphics board is not a golden either. `docs/screenshots/demo.board.gallery.theme.png` is the one new golden, blessed once; `src/emit.rs`'s manifest path and carrier lists gain its row. The board's `use` buttons change the live screen — it is the same view, and the screen preference persists across navigation (ADR-0100), so applying a palette here is the intended gesture, not an exhibit-only fake.

## Consequences

- The composite is reviewable at a glance: five palettes, four slots each, `use` on every card, and cross-theme swatch drops that visibly rewrite a palette for every screen presenting it.
- Three more pinned ids live in the demo's seed; a hard reset re-seeds them, and an existing session already seeded keeps its old inventory (ADR-0058's seed-once rule).
- The only golden drift is the new board's; a drift run that moves any other golden is a defect in this change, not an accepted re-bless.
- The gallery's morphs are regular, not palette-exempt, so their buttons are browse-mode only; the drag gestures need select mode. This is the ADR-0070 mask, not a gallery exception.
