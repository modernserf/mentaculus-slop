# ADR-0260: Outset chrome shadows — the ring-bounds L, 4 px visible outset, and the surface-marker retirement

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

[ADR-0057](0057-screen-chrome-drop-shadow.md)'s chrome shadow is a sibling section at `ui.morph.position + (3, 3)`, sized `ui.morph.size`, painted before the bar and frame. The windowed posture ([ADR-0250](0250-window-bar-and-ring.md)/[ADR-0251](0251-layered-posture.md)) made the resize ring the visible outer border of windowed chrome and paints opaque band rects after the frame, so the shadow's only protruding region — the 3 px strip right and bottom of the frame — lies entirely inside the ring's 4 px band. Every shadow-bearing morph is screen-parented chrome, which the layered posture made windowed in every mode, so the intended visible strip is gone for every shadow.

The only pixels the shadow can still reach are through unpainted holes inside the frame: wherever a view leaves its frame transparent, the shadow sibling behind it bleeds through. That is the artifact [ADR-0190](0190-surface-derived-chrome-shadows.md) was built to contain by marking a painted surface rect, and even its inspector version still bled a 3 px stripe below the fixed pane because the shadow was offset +3 while sized to the pane. Both original ADR-0190 motivations are moot:

- **A painted body smaller than the frame** is irrelevant once the shadow paints only outside the frame interior, never behind it.
- **Radius inheritance** is moot: the visible window boundary is the machinery frame plus the square-cornered ring, not the view's painted rect, so a square shadow matches a square ring.

## Decision

**Chrome's drop shadow is a 4 px outset L outside the ring's bottom and right edges, derived from the ring bounds alone, emitted as one capture-nothing sibling section before the bar and frame. Surface-derived shadow geometry and the `ui.rect.surface` marker are retired.**

1. **Chrome-only scope stays.** Shadows are emitted for screen-parented morphs only (the existing `ctx.ancestors.is_empty()` gate), regardless of the windowed posture. Board morphs in select mode get the bar and ring but never a shadow; screen chrome gets the shadow in every mode.

2. **Outset geometry: ring-only silhouette, 4 px visible outset.** Let the morph frame be `(x, y, w, h)`, the ring stroke `s = RESIZE_RING_STROKE` (4 logical pixels), and the shadow outset `d = CHROME_SHADOW_OUTSET` (4 logical pixels). The window's visible outer boundary is the ring rect `(x − s, y − s, w + 2s, h + 2s)`. The shadow region is the ring rect translated by `(d, d)` minus the ring rect: a right band `d` wide extending `d` beyond the ring's right edge from the frame's top to `d` below the ring's bottom, and a bottom band `d` tall extending `d` below the ring's bottom from the frame's left to `d` past the ring's right, overlapping in a `d × d` bottom-right corner square. The bar is not part of the silhouette.

   The shadow section's bounds are the translated ring rect, `(x − s + d, y − s + d, w + 2s, h + 2s)`. In section-local coordinates the two `ui.rect` bands are:

   - right band: `(w + 2s − d, 0, d, h + 2s)`;
   - bottom band: `(0, h + 2s − d, w + 2s, d)`.

   Paint the right band then the bottom band (both carry the same style, so their `d × d` overlap is order-independent). At the defaults `s = d = 4`, the section sits at `(x, y)` sized `(w + 8, h + 8)`, the right band occupies `[x + w + 4, x + w + 8] × [y, y + h + 8]`, and the bottom band occupies `[x, x + w + 8] × [y + h + 4, y + h + 8]` in frame coordinates — the charter's arithmetic. The shadow never paints behind the frame interior, so an unpainted view region (the inspector's extension band included) cannot show dither.

   `CHROME_SHADOW_OUTSET` is a named constant in `src/render/mod.rs` beside `RESIZE_RING_STROKE`, mirrored by the runtime and pinned by tests on both ends (the ADR-0057/ADR-0250 constant precedent). It is independent of `s`: tuning the ring stroke changes the silhouette's extent, never the visible shadow width.

3. **One capture-nothing sibling section before the bar and frame.** As in ADR-0057, the shadow is a machinery section interleaved immediately before the bar/frame pair in the root's children (the owner table records it as machinery, not a frame). It holds two `ui.rect` band children, both carrying the existing `ui.style.shadow` style (the 50% dither in the theme foreground slot, resolved at draw time); its sole posture is capture-nothing — it routes nothing, leaves focus, hit-testing, selection rings, gesture semantics, owner tables, and the compositor/protocol untouched, and is not folded into the ring (the ring is the resize hit zone capturing `pointer.down`/`resized`). The geometry moves; the look does not. The browser gesture code already ghosts the bar and ring, not the shadow, so no client change lands.

4. **The surface-derived mechanism retires whole.** `ui.rect.surface` is removed from the standard library (entry, executable test, and every cross-link from `ui.rect`, `ui.rect.style`, `ui.screen`, `ui.style.shadow`, and `ui.style.panel`), along with `demo.inspector`'s marker, comments, and view-test assertion, `fixture.surface`/`fixture.style.round` in `src/test_fixtures.mnt`, the runtime surface walk (`surface_of`, `surface_walk`, `Surface`, `surface_radius`, the `rect_surface` `Ids` field, the inline radius-composed shadow style, and the malformed/multiple containment diagnostics), and the surface-specific runtime tests. The marker was a view-tree prop, never stored on morphs, so existing sessions need no migration. View-declared shadow shapes have no consumer and no vocabulary: backlog `#a2695c2ecee2` closes with the file and its DESIGN Backlog Index row removed, and no replacement item is minted.

5. **Records and docs.** [ADR-0190](0190-surface-derived-chrome-shadows.md) is superseded by this record. [ADR-0057](0057-screen-chrome-drop-shadow.md)'s decisions 2–4 are amended by an append-only pointer (outset L, 4 px visible outset, ring-only silhouette, no surface geometry, chrome-only gate intact, capture-nothing sibling intact). Append-only amendment pointers supersede the surface-shadow prose in [ADR-0145](0145-the-pane-extension.md) and [ADR-0148](0148-the-pane-reflow-and-the-one-number-migration.md). `docs/browser.md`, `docs/testing.md`, and the `ui.*` glossary doc prose describe the outset geometry; mentions of the retired marker in earlier ADRs stand as historical record.

## Consequences

**Easier:**

- Chrome finally shows its elevation cue beyond the ring's 4 px band in every mode, with the classic 50% dither look unchanged.
- The shadow never paints behind the frame interior, so unpainted view regions — the inspector's extension band included — show the themed backdrop instead of a bleed stripe.
- Assembly loses the entire surface walk, radius composition, and their containment diagnostics; no view code or vocabulary carries shadow geometry.

**Harder:**

- The shadow's silhouette is fixed to the machinery ring (square, bar excluded); a custom or rounded shadow is no longer expressible by a view marking its painted rect. A future window needing a rounded or custom silhouette shadow uses a machinery shape (or generalized shape set operations), not a view surface marker — the reopen condition.
- The shadow geometry is coupled to `RESIZE_RING_STROKE`'s bounds even though its visible width is not: tuning the ring stroke changes the L's span.

**Follow-up work:** none remain — `#a2695c2ecee2` closes with no replacement backlog item, and the custom-silhouette reopen condition lives here. The screen goldens (`ui.screen.root.png`, `ui.screen.root.dark.png`) re-bless; board goldens (chrome suppressed) stay byte-identical. Tests pin the exact outset geometry for a screen chrome morph, two band ops inside one capture-nothing section, the sibling ordering (shadow, bar, frame, ring), no shadow section on board morphs even in select mode, routing click-through on the exposed strips, no interior bleed through an unpainted frame region, and a clean paint.
