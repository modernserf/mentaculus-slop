# ADR-0314: The marquee tool, gesture-time shift, and the drawn mode glyphs

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

`ui.event.selected(top_left, size)` has been pinned since [ADR-0052](0052-capture-set-event-vocabulary.md) as the pure-local select gesture's commit, and [ADR-0070](0070-interaction-modes.md)'s residuals reserved a rubber-band tool as the palette's third mode the day multi-selection landed. Multi-selection now exists as card-many screen state ([ADR-0313](0313-selection-sets-and-commands.md)). The open questions were where the band press lives, how the rectangle becomes member refs, how replace-vs-extend gets its modifier without storing modifier state, and how the palette presents and paints a third tool when the bundled faces carry no icon glyphs.

## Decision

### 1. The third mode box and posture

`ui.screen.mode.marquee()` joins `browse()` and `select()` as the third mode value box; `ui.screen.mode.set` accepts it unchanged (no-op suppression on equal value). `ui.screen.mode()`'s doc and the `ui.screen.select`/mode docs name it. A **board tool** predicate covers both select and marquee: marquee arms exactly the select-mode windowed posture for the board layer (bar/ring/move/resize, tear stamps, body delivery, select arms on chrome and body), and screen chrome remains windowed in every mode. The only difference is what a press on empty board plane does.

### 2. The band press is the plane's capture in marquee mode

In marquee mode the assembly adds `ui.event.selected` to the base and nested board plane capture sets. The compositor's press classification recognizes a grabber that directly captures `ui.event.selected` as the **marquee band** before the pan/resize/move/tear classifications: a press on empty plane begins a root-space rectangular band instead of a pan (pan-on-empty is disabled in marquee; wheel panning still works, and panning returns when select/browse stands). Empty-space presses in select mode keep pan-on-empty unchanged.

The compositor paints the band provisionally as a 1-logical-pixel foreground outline via the gesture-band channel (root-space rect, never hit-tested, ignored by routing), coalesced on animation frames like the move/resize ghosts. On release it emits one `EventKind::Selected { rect, extend }` addressed to the plane section, with the band rect snapped to whole logical pixels in root coordinates (the drag-positioning quantization rule) and `extend` read from the held shift modifier at release. A zero-size band is still emitted (a plain empty click is the clear gesture).

### 3. Rect to members: the assembled frame walk, half-open intersection

The driver handles the selected commit machinery-side. It walks the assembly's `frame_rects` table — the same root-space frame table the move/drop release reads — and keeps every assembled morph frame whose board is a presented board (base or nested embed; screen chrome is excluded because its `board` is `None`) and whose rect has a positive-area half-open intersection with the band:

`f.x < bx + bw && f.x + f.w > bx && f.y < by + bh && f.y + f.h > by`

Frames are already in entity-ascending assembly order; hits keep that deterministic order. Frame-intersects (not full-containment) is the rule: dragging a band across a morph's corner selects it, matching the rubber-band affordance, and a zero-size band hits nothing. The commit expands to member morph refs and executes one stamped `ui.screen.select.set` command:

- **without shift**: replace the set with the hits; a zero-hit band clears the selection (`ui.screen.select.clear`, skipped entirely when already empty);
- **with shift**: extend — union the current selected values with the hits (preserving non-morph values already selected); a zero-hit shift band is a no-op.

A no-op set change is skipped before executing so no stamp-only transaction pollutes history. `ui.event.selected`'s in-language doc is updated from "deferred" to landed: its customer is the machinery band commit; no view handler receives it.

### 4. Shift is gesture-time context, never state

Held modifiers travel with the internal routed event envelope (the wire `Event` carries the modifier set the compositor read at the release/press; no database attr, no browser-local stored mode). The delivered view-handler event boxes keep their pinned shapes — `pointer.down(point)`, `pointer.up(point)` — and the machinery arms read the envelope's shift bit:

- **Chrome shift-press** (bar or ring press in a board tool): the ordinary arm replaces the selection with that morph; with shift it executes `ui.screen.select.toggle(screen, morph)` — an already-selected morph toggles off, an unselected one joins the set.
- **Body shift release-inside** (select/marquee body release-inside, non-tear, non-palette): the ordinary arm replaces; with shift it toggles.
- **Band release**: replace vs extend as above.

The ordinary (non-shift) arms still skip the command when the selection set is exactly `{morph}`, preserving the no stamp-only transaction rule. The select-mode prose of [ADR-0252](0252-interactive-delivery.md) is amended by pointer to this record: both arms gain the shift toggle.

### 5. Palette: three stacked mode rows with drawn glyphs

The palette's mode selector grows from one two-card row to **three stacked 18-logical-pixel toggle rows** (`browse`, `select`, `marquee`), each full inner width (x 12–124, y 4, 26, 48 with 4-pixel gaps), the active row marked by the toggle preset's marked chrome. Each row carries a drawn mini-glyph at its left (a hand for browse, an arrow for select, a hollow rectangle for marquee) built from captureless `ui.rect` primitives in the row's foreground/background color — drawn, not typeset, because the bundled bitmap faces carry no icon glyphs ([ADR-0071](0071-ui-test-runner.md)'s drawn pass/fail swatches precedent). The label stays beside the glyph, and the row's tag and dispatch identity remain exactly `browse` / `select` / `marquee` regardless of what paints. `demo.inspector.dispatch` gains the `marquee` clause executing `ui.screen.mode.set(screen, ui.screen.mode.marquee())`.

The layout growth is pinned: all rows below the mode stack shift down by 44 logical pixels (two extra 18-pixel rows plus two gaps): screen cell y 26→70, board/history y 48→92, nav y 70→114, create y 92→136, rule 114→158, value/edit y 118→162, actions y 140→184, view/+ y 162→206; the fixed pane height and extension origin grow 190→234, the fit floor and both chrome seed heights grow to 234, and the live `demo.inspector.extension.*` offset/focus-band constants move from 190 to 234. The viewport 480×354 stays (chrome at y 8 fits its floor and the fit pass caps at the viewport budget). The screenshot re-bless list is exactly the two screen goldens (`ui.screen.root.png`, `ui.screen.root.dark.png`); board-carrier goldens suppress chrome and stay byte-identical.

### 6. The spring stays select-only; marquee is hand-set

The spring chord ([ADR-0084](0084-spring-select.md)) continues to rent **select** mode only — it does not spring marquee. Because the spring owns only the mode instance it opens, its hold is a no-op when either select **or marquee** already stands (a hand-set marquee is not the spring's to clobber); release retracts only its marker and the select datom. The note on [#f36b34a6b9c6](../backlog/f36b34a6b9c6-chord-select-escape.md) records that the third tool widens the mode-retirement question without closing it.

## Consequences

Easier: the band commit reuses the event kind and frame table already in place; replace/extend/toggle are all the command family from ADR-0313; modifiers stay out of the state model; the palette's third tool needs no glyph coverage in the font set.

Harder: the driver has one more machinery arm (the selected commit) and the compositor one more press classification and ghost channel; the wire event gained internal modifier context (view events stay unchanged); the palette's fixed tier reflows and grows 44 pixels, moving pinned test coordinates and both screen goldens in one declared pass.

Amendments recorded by pointer: [ADR-0070](0070-interaction-modes.md) (palette mode rows and select arms), [ADR-0250](0250-window-bar-and-ring.md) and [ADR-0251](0251-layered-posture.md) (marquee shares the windowed posture), [ADR-0252](0252-interactive-delivery.md) (shift toggles on both select arms; selected commit's customer), [ADR-0084](0084-spring-select.md) (spring remains select-only and preserves a hand-set marquee).

**Amended 2026-12-21 (ADR-0315's press-preservation amendment)**: an ordinary non-shift bar press on a morph already in a multi-member selection preserves the set through the drag (so the move commit moves the co-members), and the bar's zero-delta non-shift click collapses the set to that morph; shift bar presses toggle without emitting the collapse click.
