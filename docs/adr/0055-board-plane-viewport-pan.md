# ADR-0055: The board plane — viewport/pan navigation and board links

- **Status**: Accepted
- **Date**: 2026-11-23

## Context

ADR-0054 landed the screen/board/morph schemas with a deliberately staged v1: the presented board renders with its origin at the screen origin, boards are geometry-free schema markers, and everything spatial beyond that — board chrome, pan, "boards as morphs" — was deferred. With the shell live (WORKPLAN 7.13), the first real user-experience question is navigation: what the screen/board relationship _is_, how a user moves around, and what a board is when it is not the one being displayed.

Three metaphors have accreted in the docs, implying different navigation models: the presented slide (`ui.screen.board` names one board, fullscreen); browser.md's "inversion of window and desktop" (boards as the movable objects carried on the screen plane); and "the screen moves independently of the board" (a viewport over a larger plane). The intent is now fixed: the relationship is **page-and-viewport** — one big scrolling workspace, the viewport panning over it, like a web browser's page and viewport. A board is a large 2D space; the screen is the smaller space that pans over it; only one board — usually only part of one board — is rendered at a time. The inversion language was a miscommunication and is retired.

Forces bearing on the design:

- The web-page model settles the board-size question: **a page's extent is its content's extent**. A board should not carry stored geometry that can go stale against its morphs; deleting a morph while scrolled should leave you looking at void, exactly as deleting page content does.
- Scroll position is genuine user state, but it is _not_ content — the only piece of the pan model that must be stored.
- The machine is truth: the browser already commits viewport geometry as database state (`ui.screen.size` via the resize command, ADR-0051's shell), and the display protocol's invariant makes the browser's own state a reproducible cache of the message log.
- ADR-0010's two-tier gesture design reserves pure-local scroll: the browser executes the gesture entirely, provisional feedback only, one semantic commit on release — and the commit's authoritative render overwrites the provisional state (classic-Mac repaint-on-release, for free).
- Boards must remain referable **as content** — a page can embed another page (an iframe) or list pages (links) — without boards becoming presentation-layer windows. The confusion to avoid is terminological: a board is a database entity (a document), not a UI element; _morphs_ are the UI elements that represent boards.

## Decision

1. **The board is a document entity; presentation is single-board, permanently.** Exactly one board is presented at a time (`ui.screen.board`); the viewport pans over it. Nothing board-shaped ever floats on the screen as a window; the screen carries only viewport-fixed chrome (its own morphs) and the presented board's content. Multiple boards exist as documents; cross-board presence in the UI is always **representation through morphs**, never presentation of boards.

2. **Pan is one stored attr: `ui.screen.origin`.** A `point()` value, cardinality one, required on the screen: the board coordinate at the viewport's top-left. Default (0, 0) — each board starts at its top-left. `ui.screen.size` is unchanged (the viewport). Nothing else about the pan model is stored: boards carry no geometry attrs, and zoom is out of scope.

3. **Board extent is derived, not stored.** The extent is the bounding box over the presented board's morphs' `ui.morph.position + ui.morph.size`, with the origin at (0, 0) — so an empty board is a point, and the page grows as its content does. Extent is computed wherever it is needed (assembly, pan clamping); no board attr can disagree with the morphs that imply it. Behaviors pinned to match the page metaphor: deleting content while scrolled does **not** auto-clamp the origin (you see void until you pan — no driver mutation during render); a board smaller than the viewport hugs the top-left (clamp floor is 0); a board that wants reserved extent draws a big background morph.

4. **Assembly: one machinery-made board plane section.** The scene root's first child is the plane: positioned at `−ui.screen.origin`, sized to the derived extent, capturing nothing, owning to the machinery (like the root — events addressed to it are not a morph's). The presented board's morph frames are the plane's children at their **stored** coordinates — pan moves one section, and frame geometry stays literally `ui.morph.position`. The screen's own morphs follow as the root's remaining children at screen coordinates: viewport-fixed chrome. Clips compose for free (root clips to the viewport; the plane clips to the extent).

5. **Pan commits as a command, clamped.** `ui.screen.origin` is database state: the pan commit retracts/asserts it in one transaction, clamped to `[0, max(0, extent − ui.screen.size)]` per axis (page semantics), with the resize precedent's no-op suppression (unchanged geometry commits nothing — the same-EAV retract/assert pair would net to absence). Pan state survives reload, replays across windows, and rides the same approval flow as every command. Rejected: per-window display-state pan (a `SetPan` on the `SetFocus` mechanic) — it would break machine-is-truth consistency and reload persistence; revisit only if independent per-window viewports become a real need.

6. **The scroll gesture is the first pure-local gesture, and pan is machinery's domain.** The browser pans provisionally during the gesture (wheel, or a drag beginning on the plane — presses on empty board are pan drags; presses on morphs are morph events), and one semantic commit lands on release: `ui.event.scrolled(origin)` — the absolute new origin — delivered to the plane section's capture set and **handled by the driver itself** (viewport geometry is machinery's, exactly as resize is), not by any view's handler. A view capturing scroll for an inner-scrolling region remains an additive later refinement. Until the browser gesture machinery lands, pan is command-only.

7. **Board links: morphs representing boards.** A board-link morph carries a board ref as its `ui.morph.value` plus label extra data; its view renders a labeled card capturing clicks; its handler navigates — re-pointing `ui.screen.board` and resetting `ui.screen.origin` to (0, 0) — through the standing command flow. That is the web's "list of links" case, buildable with zero new machinery. An **embed** — the iframe case, a live interactive rendering of another board inside the current one — is precisely the deferred morph-parented-morph machinery plus recursive presentation; it stays deferred, now under its honest name. Per-board scroll memory is rejected for v1: navigation always resets to the top-left.

8. **Rejected alternatives, recorded:** stored `ui.board.size` (staleness against content; slide-thinking); boards as framed morphs on the screen plane (the retired inversion metaphor — no second navigation model); unbounded planes (clip and clamp math loses its floor); off-viewport culling (deferred on the ADR-0040 measured-need stance — unrendered morphs cost invocation and deltas, paint nothing).

## Consequences

**Easier:**

- The navigation model is one mechanism, not three metaphors: pan within a document, commands between documents, morphs referencing documents.
- The schema delta is one attr (`ui.screen.origin`); boards keep their ADR-0054 shape, so nothing about morph enumeration, requiredness, or the frame machinery changes.
- The classic-Mac gesture posture gets its first real consumer: provisional pan → release commit → authoritative overwrite is exactly ADR-0010's pure-local tier, now proven.
- Screen-parented morphs gain their principled role — viewport-fixed chrome (tool palettes, status bars, later: scroll indicators) — with no new machinery.

**Harder:**

- Whole-plane re-invocation includes off-viewport morphs (no culling); fine at demo scale, tracked as follow-up.
- Two machinery sections now sit between the root and board frames; the envelope table's path rule grows a plane case, and every future consumer of scene structure (hit-testing assumptions, section-index arithmetic in tests) must know it.
- Content-derived extent means the pan clamp moves as morphs move — handlers that pan _and_ edit in one batch commit against the pre-edit extent until the next commit reads the new one. Acceptable: clamping happens at pan-commit time only.

**Follow-up work this creates:**

- Glossary: `ui.screen.origin` attr entity; `board`/`screen` doc rewrites; the `demo.link` view beside the seeded second board and link morph.
- Driver: the plane section in assembly, the two-list envelope, `pan_screen` as the clamped commit (the web shell's scroll-commit seam for 7.15).
- T7 7.15 (todo): the browser gesture machinery — wheel/drag provisional pan in the client, the `scrolled` wire event, the driver-side handler.
- Deferred, named: embeds (morph-parented morphs + recursive presentation), off-viewport culling, inner-scrolling regions, board-title conventions for link labels (v1 labels are link-morph extra data).
- Doc sync: browser.md's Boards-and-Screen section and the retired inversion paragraph; DESIGN.md's ADR index, summary rows, and open-questions table; WORKPLAN's T7 rows.

**Amended 2026-12-21 (ADR-0258)**: decisions 4 and 5 are amended for the interactive pan path — the board plane and `pan_screen` add half the viewport per axis (the embed plane and `pan_embed` half the frame interior), the clamp ceiling becomes `max(0, (extent + half viewport) − viewport)`, the select ring stroke remains additive, and `presented_extent` stays the pure bounding box. The board-carrier golden path gates the slack off via the driver's `scroll_slack` flag; the screen carriers remain byte-identical through the root clip.
