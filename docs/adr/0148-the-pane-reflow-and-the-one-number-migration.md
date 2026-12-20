# ADR-0148: The pane re-flow and the one-number migration

- **Status**: Accepted
- **Date**: 2026-12-12

## Context

[ADR-0144](0144-the-view-inspector-clause.md) gave the selected view its own editor section below the fixed pane, and [ADR-0145](0145-the-pane-extension.md) banked the migration argument for exactly this moment: the fixed pane could shed its filler lines and re-flow its rows, and the extension — mounted below the fixed pane's bottom edge in extension-local coordinates — would pay for it with **one number**. The redesign slice owns that re-flow. The sketch (fixed at triage, not relitigated here) is the fixed tier's contract, top to bottom: the grip; the browse/select toggles; the board cell; back / home / fwd on one row (back first — the toolbar order, home between them); rule; new + find; pick + copy + close; the value cell; the view cell; edit morph; rule; the extension band below.

What the sketch leaves this record is the numbers: the fixed pane height, the cell bands and x-widths, the rules' y, the nav row's per-label widths, the new extension origin, the seed size, whether the viewport amendment ([ADR-0145](0145-the-pane-extension.md)'s 480×408) stays or re-derives, the empty states, and the fate of the filler lines — the generic params line and the two geometry lines the sketch simply does not carry.

## Decision

**The sketch's rows are pinned as the numbers below; the params and geometry lines retire knowingly; the empty state is the cells themselves; and the migration is the one number — the mount origin — with the seed size and the viewport re-derived from it under the invariants [ADR-0145](0145-the-pane-extension.md) already stated.**

1. **The geometry.** Frame 136×208 at (336, 8); four-pixel inter-row gaps throughout; the inner grid x 12–124 (112 wide) as always. Bands, top to bottom:

   - grip 0–18 (unchanged);
   - toggle row 22–42 (unchanged — browse x 8–64, select x 66–122);
   - board cell 46–64, x 12–124 — the history cell, always enabled;
   - nav row 68–86: **back x 12–48 (36), home x 50–90 (40), fwd x 92–124 (32)** — the toolbar order, home between back and forward; the same three widths the old row carried, re-ordered;
   - rule at y 90 (x 8 to w−12), separating the world/board tier from the action tier;
   - new + find row 94–112: new x 12–44 (32), **find x 46–124 (78)** — the reserved seat takes the row's remainder ([ADR-0149](0149-the-cell-actions.md) states the seat);
   - pick / copy / close row 116–134: pick x 12–44 (32), copy x 46–82 (36), close x 84–124 (40) — the old actions row's widths, re-homed above the cells;
   - value cell 138–156, x 12–124;
   - view cell 160–178, x 12–124;
   - edit morph row 182–200: one 112-wide button, x 12–124 — view as has retired (absorbed by the view cell, [ADR-0149](0149-the-cell-actions.md)), and the label grows to **edit morph**, the tag with it;
   - rule at y 204, closing the fixed tier;
   - the fixed pane height is **208** — the constant the render's mount, the walk's translation, and the handle's focus band share, as [ADR-0145](0145-the-pane-extension.md) required of 262.

2. **The filler lines shed, knowingly.** The generic params line (the extra-data attrs' names) and the two geometry lines (x/y, w/h) retire with the re-flow; nothing re-renders them anywhere. What is lost: the extra-data display — it lives in the view's own section ([ADR-0144](0144-the-view-inspector-clause.md)) for views with a clause, and in the editors (the entity editor's rows are the attr list) for everything; the geometry display — it lives in the select-mode resize rings and the editors' size fields. A clause-less selection's generic tier is the cells + actions, no prose lines; the who-line posture is unchanged — every tier renders in every mode, the stale selection displayed ([ADR-0085](0085-mode-free-palette.md)), `demo.inspector.extra` retires with its line.

3. **The empty state is the cells themselves.** No prose survives the re-flow — the "nothing selected" line retires beside the filler it annotated. With no selection, the value and view cells render captureless-disabled carrying **"?"** — the per-line fallback convention the presentation already used for a damaged attribute — and the morph actions render captureless-disabled as before. A damaged selection (a missing attr under a live one) reads the same "?" in **enabled** cells and keeps the actions live: the stale-control posture, the click no-opping one read deep. A consequence worth stating: the pane's child count stops depending on the selection — 18 kids unselected and selected alike, 19 with an extension mounted — a stronger invariance than the ladder ever had, and the pinned kid-count tests simplify accordingly.

4. **The migration is the one number.** The mount origin moves (0, 262) → **(0, 208)**: stated once in the render's mount section, mirrored once in `demo.inspector.extension.local` (the point subtraction) and once in `demo.inspector.extension.focus.at` (the band test) — the three sites [ADR-0145](0145-the-pane-extension.md) named, and no others. EXT stays **128**: the `db.command` card's 112 content fits with the same slack, no view's `ui.view.inspector` clause churns, and every extension-local pin rides unchanged. The seed size of both chrome morphs re-derives: 136×**336** (208 + 128). The demo tests that deliver frame-local points re-point their arithmetic with the new origin — the literal the one number, as designed. This is the migration argument's first live exercise, and it holds: the re-flow rewrote the fixed tier wholesale and the extension paid three literals.

5. **The viewport re-derives.** 480×408 → **480×354**, under [ADR-0083](0083-inspector-ladder-pane.md)'s ten-logical-pixel invariant [ADR-0145](0145-the-pane-extension.md) restored: the chrome morph at (336, 8) sized 136×336 reaches y 344, and 344 + 10 is 354. Keeping 408 would have embedded a magic number from a pane height that no longer exists; the invariant is the design, the value its derivation. The ADR-0145 amendment is amended in turn — the grown chrome shrinks — and the pan clamp's `extent − size` pins re-derive with the viewport (the driver tests' arithmetic, again).

6. **The pinned-geometry churn is accepted and recorded.** The re-flow re-points every pinned y-coordinate in the fixed tier: the demo tests' fixed child lists, the driver tests' click coordinates, the e2e probe's clicks, the two extension constants, both chrome morphs' seed sizes, the `demo.test.inspector.world` fixture, the pan-clamp pins. Goldens: the screen goldens re-bless — the chrome paints in both (`ui.screen.root.png`, `ui.screen.root.dark.png`; the board carriers' canvases are the board's derived extent, chrome suppressed, untouched), and `gallery/button.png` re-blesses with the cell exhibits ([ADR-0147](0147-the-cell-preset.md)). All churn expected — the 7.28 precedent — with the fixed tier's coordinates restated once, here.

## Consequences

**Easier**: the fixed tier is affordance for the first time — the who-lines open the surfaces they name, the actions sit above the cells they act on, and the pane is 54 logical pixels shorter with nothing lost that anything reads; the migration bank is drawn down exactly as [ADR-0145](0145-the-pane-extension.md) priced it, which is the argument for ever mounting the extension below instead of mid-slot; the selection-independent child count simplifies every structural pin.

**Harder**: the value's canonical rendering now truncates at the cell's edge where the old pane let it run — the border's cost, stated in [ADR-0147](0147-the-cell-preset.md)'s clipping policy; the params/geometry display is gone until a consumer rebuilds it in the editors or a view section (the loss is recorded here so the reopen is a sentence, not an archaeology); every pinned coordinate in the tier moved, and the tests that pin them are re-pointed in the same change — the churn is the price of the re-flow and it is paid once, here.

**Follow-up work**: find's seat is disabled until the omnibox work arrives; the resize machinery (stamped resize at every write point) remains the redesign's unnamed question — this record still writes no height at runtime; a future tier row re-derives the pane height and repeats this migration, one number and the tests that pin it.

## Amendment (2026-12-12, the restyle pass)

The pane review's three looks, decided in place:

- **The bottom rule retires.** The rule at y 204 ("closing the fixed tier" in decision 1) was redundant with the pane background's own border — the 2px tone stroke every pane edge already carries — and the review struck it. The fixed height stays **208** (the four-pixel pad below the edit morph row, then the border), so the migration arithmetic — the mount origin, the seed size, the viewport — is untouched; the fixed tier renders 17 kids (18 with an extension), the pinned lists re-pointed. One rule remains, at y 90, separating the world/board tier from the action tier.
- **The panel border is one glossary entity.** The pane background's chrome moves from the demo-owned `demo.style.panel` to **`ui.style.panel()`** — background fill, a 2px tone stroke, square-cornered — and the `db.command` inspector card's chrome changes from `ui.style.card()` (the stroke-less query card) to the same entity (amending [ADR-0146](0146-the-db-command-editor.md) decision 1's "the view's own chrome"): the editor card reads as a pane of the same surface, and restyling the border is editing one entity. The demo's style entity retires onto the drift list. The pane's pixels are unchanged by the unification (the recipe is identical); the card's gain their stroke.
- **The cells' content face** moves to the body face — [ADR-0147](0147-the-cell-preset.md)'s amendment owns it; noted here because the chrome repaints (both screen goldens re-blessed, `gallery/button.png` with the exhibits).

## Amendment (2026-12-14, the split view row)

[ADR-0186](0186-the-split-view-row.md) narrows just the view cell (x 12–96, 84 wide) and puts a 24-pixel `+` mini action at x 100–124 on the same y 160 band. Decision 1's view-cell width and the restyle amendment's child count change: the fixed tier renders **18** kids (19 with an extension) in section order pick, copy, close, value, view, plus, edit morph. The fixed pane stays 208, the extension origin (0, 208), the chrome seed 136×336, and the viewport 480×354 — this re-flow changes only one row's x-parts, so the one-number migration is **not** invoked. Both screen goldens re-bless; every board golden stays byte-identical.

## Amendment (2026-12-15, surface-derived shadow)

[ADR-0190](0190-surface-derived-chrome-shadows.md) marks the pane's fixed-height background rect (`ui.style.panel`) with `ui.rect.surface() => ok()`, so the chrome shadow follows the painted 208-pixel pane rather than the tall 336-pixel morph frame; the fixed pane height 208, extension origin (0, 208), EXT 128, seed size, viewport 480×354, and every tier row coordinate stay exactly as this record pinned them. Both screen goldens re-bless for the shadow/band pixels (the unpainted band now shows the screen backdrop rather than the shadow dither).

## Amendment (2026-12-19, the outset shadow)

[ADR-0260](0260-outset-chrome-shadows.md) supersedes the surface-derived shadow amendment above: the pane's background rect no longer carries `ui.rect.surface`, and the chrome shadow is a 4 px outset L outside the ring's bottom and right edges that never paints behind the frame interior. The fixed pane height, extension origin, EXT, seed size, viewport, and every tier row coordinate stay exactly as this record pinned them; the unpainted band remains the screen backdrop, and both screen goldens re-bless for the outset shadow's chrome pixels.

## Amendment (2026-12-16, undo button)

The new + find row gains a third column: new stays x 12–44 (32), find collapses to the middle column x 46–82 (36), and the new undo button takes the right column x 84–124 (40), matching the pick/copy/close column grid below (`demo.inspector.create_row`; the undo button opens the history view, ADR-0207). Band y 94–112, the fixed height 208, and every other row are unchanged; the two screen goldens re-bless.

## Amendment (2026-12-19, the fit pass and seed retirement)

[ADR-0261](0261-the-post-commit-fit-pass.md)/[ADR-0262](0262-the-depth-fit-geometry.md) make the seed size a mere initial value: both chrome morphs seed 136×190 (the fixed pane alone; EXT retires as a contract), the post-commit fit pass derives the rest from the selected view's `ui.view.inspector` clause, and the fixed pane height 190, mount origin (0, 190), extension-local coordinate contract, and viewport 480×354 stand. Both screen goldens re-bless for the fitted chrome; board-carrier goldens stay byte-identical.

## Amendment (2026-12-20, the inspector navigator)

[ADR-0290](0290-the-inspector-hierarchy.md) re-flows the fixed tier to the eight-row order: toggle y 4; screen picker y 26; board picker y 48; nav y 70; new/find/undo y 92; rule y 114; value + `edit` y 118; put/copy/close y 140; view + `+` y 162; extension still at (0, 190). The fixed pane stays **190** and the extension origin/fit arithmetic, cap, seed size, and viewport are unchanged — this is a row re-flow inside the existing pane, not a height migration. The empty/damaged cell posture and mode-free activeness stand.
