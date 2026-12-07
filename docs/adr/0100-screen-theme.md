# ADR-0100: Theme is a screen-level preference, and the board background is machinery

- **Status**: Accepted
- **Date**: 2026-12-07

## Context

Two rendering facts trace to one ownership mistake: theme rides the board.

Since ADR-0054 the presented board carries `ui.board.theme` and the driver splices it into the scene root's `ui.section.theme` at every render. The global-selection policy has been open since ADR-0002 (DESIGN.md question #28); the board-carried attr was only ever "the v1 mechanic". The cost is visible: navigation re-points the presented board, so every board switch re-resolves the root theme — a user's theme would have to be re-stated per board, and a board without one silently changes the whole UI's palette. Theme is not a board design decision; it is the user's current preference, consistent across navigation.

And nothing paints the plane behind the morphs: the compositor clears to transparent, the metric-conformance goldens flatten onto white (`src/render/golden.rs`), the manifest goldens flatten onto black, and the browser canvas sits on a white page. A dark theme today renders dark morphs on a white viewport — the theme slots resolve at draw time (ADR-0002), so every ink color flips correctly, but the plane itself has no fill to flip.

The dark-mode work (this ADR's motivating case) needs both fixed before a dark golden can mean anything.

## Decision

**Theme belongs to the screen.**

- **`ui.screen.theme`** — a new attr on the screen singleton (`color.theme`, cardinality one), the user's current preference. The driver reads the theme off the screen singleton and splices it into the scene root's `ui.section.theme` prop, exactly where ADR-0054 already reads it — only the source moves. `ui.screen.navigate` never touches the attr, so cross-navigation consistency falls out of the presentation model rather than being enforced anywhere. Absent theme → the compositor's default (the existing fallback posture, ADR-0002's example palette; the ordinary-signal convention, `ui.screen.mode`'s precedent).
- **`ui.screen.set_theme`** — the typed command that writes it, the `ui.screen.mode.set` shape: pure `db.command.batch` expansion, set-replace with the no-op suppression (unchanged values write nothing), one command, one transaction, the box stamped. Nothing executes it yet — the palette row and the screenshot setup (ADR-0101) are the first consumers — the vocabulary landing beside the state it owns, as ADR-0070's did.
- **`ui.board.theme` retires outright**: the glossary entry, the demo boards' attrs, and every prose reference. Per-board themes (a board deliberately overriding the user's palette — a gallery exhibit, a branded page) stay available for a future ADR on demonstrated need; no demo board demonstrates it.
- **Carrier discrimination becomes structural.** The screenshot manifest's carrier kinds were discriminated by schema presence — screens carry `ui.screen.size`, boards carried `ui.board.theme`, morphs neither. With the board attr retired the discriminator is the remaining structural fact: screens carry `ui.screen.size`, morphs carry `ui.morph.parent`, boards neither. No carrier changes kind.
- **Resolves DESIGN.md #28**: the active `color.theme` is chosen globally by the screen singleton — a screen-level user preference written by `ui.screen.set_theme` — and symbolic slot selectors resolve against it at draw time through the root prop, ADR-0002's mechanism unchanged. The compositor's `SetTheme` message and its default palette are untouched: the driver merely reads the root prop from a different datom.

**The board background is machinery.**

- **`ui.style.background()`** — a fill-only style: the fill is the `color.background()` slot (no stroke, square corners), sibling of `ui.style.shadow` and the `ui.style.ring.*` pair. Symbolic-slot fill means the theme resolves at draw time, so a theme switch recolors the backdrop without any stored geometry changing.
- **The driver splices a full-viewport background rect as the first draw under the scene root**: positioned at the origin, sized to the root's stored viewport, styled with `ui.style.background()`. The authoring constraint's primitives-first slot is exactly where it goes — within one section, primitives precede child sections — and because primitives carry no protocol ids, the envelope table's section paths (the plane at root child 0 among sections, chrome after it) are unchanged; the reconciler's children-match-by-index-among-their-kind correspondence never sees the rect move.
- The rect is **unconditional**: present with no presented board, with the board layer hidden, and with chrome suppressed — the backdrop is the screen's, not the board plane's, and board-hidden keeps the themed backdrop (the plane section stays, ADR-0076's posture; the rect rides above that walk entirely). Theme-resolved at draw time, `ui.screen.set_theme` recolors it on the next render — the same re-render any command already triggers.

## Consequences

**Easier**: dark themes render correctly end to end — the viewport has a themed fill, ink flips with it, and navigation neither loses nor recolors the user's choice. Theme becomes ordinary database state: `ui.screen.set_theme` rides the command flow (undo, stamps, delta fan-out) like every typed command; no new display state.

**Harder**: the manifest goldens re-bless with a real byte change — the board pages' exposed margins were flatten-to-transparent black and are now the classic theme's white. (The charter's "verify, don't assume" expectation of byte-identical light goldens was written against the metric fixtures' white flatten; the manifest suite flattens onto black, so the re-bless is visible and intended — the rendered pages now match what the browser shows.) The isolated-morph golden is byte-identical: `render_isolated` is the frameless frame content, not a driver render, so it takes the re-pointed theme read but no background rect. The board carrier path's viewport-fit transaction (ADR-0065) keeps working unchanged — the rect sizes to whatever the root's viewport is.

**Follow-up work**: the dark screen golden itself lands with the screenshot-setup mechanism (ADR-0101) — this ADR's machinery makes it renderable, that one makes it settable. The palette row that would execute `ui.screen.set_theme` from chrome is demo-level work, not vocabulary. Per-board theme overrides reopen carrier discrimination only if a real need appears.
