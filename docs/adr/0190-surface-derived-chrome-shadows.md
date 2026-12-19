# ADR-0190: Surface-derived chrome shadows — the view-declared surface rect, radius inheritance, and the morph fallback

- **Status**: Superseded by [ADR-0260](0260-outset-chrome-shadows.md)
- **Date**: 2026-12-15

## Context

[ADR-0057](0057-screen-chrome-drop-shadow.md) gave every screen-parented morph a machinery-drawn drop shadow sized from `ui.morph.size`: a sibling section at `ui.morph.position + (3, 3)` carrying one full-bleed rect in `ui.style.shadow`. That was uniform and zero-view-code, but two limits surfaced as chrome grew:

- **The painted body can be smaller than the frame.** [ADR-0145](0145-the-pane-extension.md) grew the inspector morph to include the extension band while its painted background stayed at the fixed pane height, and ADR-0057 decision 4's allowance let the shadow's dither show through the unpainted band. The shadow followed the tall frame (`136×336`) instead of the painted pane (`136×208`), so the band carried dither rather than the screen backdrop.
- **The driver cannot see a view's shape.** A background rect may be inset inside its frame, and rounded cards carry `ui.style.corner_radius`, but ADR-0057 decision 3 had to pin square shadow corners because the driver knows only the frame rectangle. Its named reopen trigger is exactly this gap.

The rendered view tree already contains the answer: chrome views paint their own backgrounds as `ui.rect` values inside the frame. What was missing is a way for the view to say _this rect is my visual surface_, so the assembly can mirror that rect into the machinery shadow section without teaching the compositor a shadow concept.

## Decision

**A chrome view declares its painted body with a `ui.rect.surface` marker; the driver derives the shadow's geometry and corner radius from that unique surface rect, falling back to `ui.morph.size` when no surface is present. Board-parented morphs never get shadows and ignore the marker. v1 casts one unclipped surface; multiple surfaces and clipping are deferred.**

1. **Marker encoding: a presence prop with the boolean `ok()`.** The marker is `ui.rect.surface()` on a `ui.rect`'s props map, written `ui.rect.surface() => ok()`. It lives in the view's element tree where the view already paints the rect; the marker is paint-neutral and machinery-read only. The reconciler/emitter ignores it (rect decode reads known props and no protocol prop carries it), so it is never stripped and never reaches the wire. The glossary entry declares the attr as an ordinary schema attr with type `value()` and cardinality one. The marker is read by the assembly's view-tree walk, not by the view's render clause. It is allowed on a `ui.rect` nested in child sections; the walk accumulates every enclosing section's `ui.section.position` exactly like the `caret_walk` hoist precedent, then adds the rect's own position. The marker is only meaningful on `ui.rect`; an unknown prop on another element is ignored by the existing prop-decode posture.

2. **Malformed markers degrade the shadow, not the frame.** A surface prop whose value is not the boolean `ok()` (including `fail()` or any non-boolean), a marked rect missing its required position/size geometry, or malformed surface geometry is a **contained shadow-fallback diagnostic**: the view's frame still renders normally, the shadow falls back to the morph frame geometry, and the assembly records a `ctx.containment` line naming the morph and the malformation. This is not a view-render failure dropping the frame ([ADR-0054](0054-view-runtime-morph-presentation.md) decision 7) because the view rendered; only the shadow's optional geometry source was unusable.

3. **Shadow geometry is the surface's frame-local origin and size, offset by the existing `(3, 3)`.** For a screen-parented morph with exactly one marked surface rect, the machinery sibling shadow section sits at `ui.morph.position + surface.frame_local_origin + (3, 3)`, sized to the surface rect's `ui.rect.size`. The surface origin is the rect's position plus all accumulated enclosing section offsets, so nested-section surfaces translate correctly. The fallback — zero marked rects — is exactly ADR-0057 today (`ui.morph.position + (3, 3)`, sized `ui.morph.size`) and is silent. The surface rect still paints in the view tree as always. In v1 the surface's frame-local origin may lie outside the morph frame and is **not clipped**: the shadow mirrors the rect as declared (clipping to the morph frame is deferred; see decision 7).

4. **Corner radius comes from the surface's style; fill and dither stay machinery-owned.** If the surface rect's style carries `ui.style.corner_radius` — read from either a stored `ui.rect.style` entity ref or an inline props-map style ([ADR-0163](0163-inline-styles.md)) — the shadow inherits the `(rx, ry)` pair. The assembly composes the shadow rect's style as an **inline style map** carrying the machinery shadow style's own fill (`ui.style.fill_color`) and dither pattern (`ui.style.fill_pattern`) plus the surface's `ui.style.corner_radius`; the surface's own fill and stroke are never copied, so no surface paint leaks into the shadow. A surface with no stored style, an inline style without a radius, or a stored style entity without a radius has square shadow corners and uses the ordinary `ui.style.shadow` entity ref unchanged. The shadow's colour, dither, and 3-pixel offset remain machinery-owned; only geometry and radius come from the view.

5. **Zero surfaces is the silent fallback; more than one is a diagnosed fallback.** A screen-parented morph with no marked rect uses the morph-frame fallback (not an opt-out; chrome remains chrome per ADR-0057 decision 1). A morph with more than one marked rect casts no arbitrary winner: the shadow falls back to `ui.morph.size`, and the assembly records a `ctx.containment` diagnostic naming the morph and the count. Board-parented morphs never receive a shadow section and ignore the marker silently, even when their view tree contains multiple marked rects; no diagnostic is recorded for them.

6. **No protocol, compositor, routing, or focus change.** The shadow remains a machinery sibling section painted immediately before the morph's frame, interleaved in the root's children, capturing nothing. The shadow rect is an ordinary `ui.rect` draw with either the stored shadow style or a composed inline style; owner tables, focus, hit-testing, select-mode rings, and gesture semantics are unchanged. The reconciler/emitter require no new prop or primitive.

7. **Deferred contract: multiple surfaces and clipped casting rects.** v1 handles exactly one unclipped surface. The recorded desired behavior — carried by a backlog item, not built here — is: **multiple surfaces** cast multiple shadows or one shadow of their rect union (the mechanism chosen when generalized shape set operations exist), and **the morph clips the rect that casts the shadow** (a `10×10` morph clipping a `5×20` surface rect casts a `5×10` shadow). The reopen trigger is **generalized shape set operations**; the backlog item names the scope and trigger so the remainder lives there rather than in this ADR or the charter.

8. **Inspector migration is deliberate and knowingly changes its shadow and band.** `demo.inspector`'s fixed-height (`208`) background rect is marked `ui.rect.surface() => ok()`. The inspector's shadow shrinks from the tall frame (`136×336`) to the painted pane (`136×208`) at the same `(3, 3)` offset; the unpainted extension band below the fixed pane no longer carries the shadow's dither and instead shows the screen's themed backdrop. The ADR-0057 decision-4 / ADR-0145 decision-3 "dither ghost reads as room" prose is amended (append-only amendment pointers) rather than preserved. The two screen goldens (`ui.screen.root.png`, `ui.screen.root.dark.png`) re-bless accordingly; full-frame picker/dialog chrome keeps the morph-frame fallback with identical output and need not mark a surface until a view's painted body differs or rounds.

## Consequences

**Easier:**

- A chrome view whose painted body is smaller than its frame or rounded gets a matching shadow by marking its own background rect; no per-view shadow drawing and no new protocol vocabulary.
- The driver reads geometry and radius from the rendered tree, so the shadow follows layout changes without duplicating numbers in the assembly.
- Inspector's unpainted extension band reads as the screen backdrop rather than a dither ghost, while the fixed pane's shadow stays exactly at its painted edges.

**Harder:**

- Assembly carries a second view-tree walk (surface discovery) beside the caret hoist, and malformed or multiple markers now produce containment diagnostics.
- A surface style's radius is read from either a stored entity or an inline map, and rounded shadows compose an inline style resource — content-keyed, so a radius change re-uploads and redraws that shadow section like any inline style edit.
- The inspector's pixels change in both screen goldens; any future view whose background is not the frame must remember to mark it or accept the fallback shadow behind the frame's dimensions.

**Follow-up work this creates:**

- Backlog item for multiple surfaces and clipping to the morph frame (scope and reopen trigger per decision 7): generalized shape set operations.
- Subsequent chrome views may adopt the marker when their painted body is inset or rounded; full-frame chrome keeps the fallback.
- Doc sync: ADR-0057 and ADR-0145 append-only amendments; `docs/browser.md` chrome-shadow and inspector-band prose; glossary `ui.rect.surface`, `ui.style.shadow`, `ui.style.panel`, `ui.screen`, and inspector prose; DESIGN.md ADR and backlog indexes.
