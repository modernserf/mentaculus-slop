# Workstream: surface-shadows

Charter (seeded from triage in the primary workspace — the "shadow shape from the rendered tree" discussion): let screen-parented chrome shadows take their geometry and shape from a view-declared **surface** rect in the rendered tree, falling back to `ui.morph.size` when the view provides no surface.

## Problem

The chrome drop shadow (ADR-0057) is sized from `ui.morph.size`: the driver emits a sibling section at `ui.morph.position + (3, 3)` with one full-bleed rect in `ui.style.shadow`, so the shadow always fits the morph frame. That was right when every chrome view painted its whole frame, but two limits have surfaced:

- **The painted body can be smaller than the frame.** The inspector is the standing example: its morph is tall (`136×336`, fixed pane plus the ADR-0145 extension band), while its painted background rect stays at the fixed pane height (`136×208`). Today the shadow follows the tall frame, so the unpainted extension band shows the shadow's dither. A shadow derived from the actual painted surface would instead follow the `136×208` pane.
- **The driver cannot see a view's shape.** A background rect may be inset inside its frame, and rounded cards carry `ui.style.corner_radius`, but ADR-0057 decision 3 had to pin square shadow corners because the driver knows only the frame rectangle — its named reopen trigger is exactly this gap.

The rendered tree already contains the answer: chrome views paint their own backgrounds as `ui.rect`s inside the frame. What is missing is a way for the view to say _this rect is my visual surface_, so the assembly can mirror that rect into the machinery shadow section.

## Decisions already made at triage (do not relitigate)

- **The view declares a surface rect; the driver derives the shadow from it.** A rect in the rendered view tree carries a **surface** marker (`ui.rect.surface` / the `surface` property — exact spelling and value form pinned by the ADR). The marked rect is still painted by the view inside the frame as always; the assembly mirrors its geometry into the machinery sibling shadow section, offset by the existing `(3, 3)` constant.
- **Fallback is `ui.morph.size`.** A screen-parented morph with no surface rect gets exactly today's shadow — position and size from the morph frame. This is a fallback, not an opt-out: chrome is still chrome, and the ADR-0057 decision-1 no-per-morph-toggle stance is untouched. Board-parented morphs never get shadows and ignore the marker.
- **The name is `surface`, not `background`.** It names the rect as the morph's visual body, paint-neutral and machinery-read — not a change to how the rect paints and not a protocol shadow primitive. The compositor learns no shadow concept; the shadow remains an ordinary sibling section of capture-nothing `ui.rect` draws (ADR-0057 decision 2's protocol-minimal posture).
- **v1 handles one surface; its shape is the rect plus its corner radius.** The shadow extent comes from the surface rect's size, translated by the accumulated section offsets to frame coordinates (the `caret_walk` precedent). The shadow also inherits the surface style's `corner_radius`, so rounded cards cast rounded shadows (composed with the machinery-owned shadow fill/dither, e.g. via an inline style per ADR-0163). The shadow's colour, dither, and 3-pixel offset stay machinery-owned; only geometry and radius come from the view.
- **The inspector's shadow behavior changes, knowingly.** Once `demo.inspector`'s fixed-height background rect is marked as its surface, the shadow shrinks to the painted pane and the unpainted extension band no longer carries dither. The light and dark screen goldens re-bless accordingly, and the ADR-0057 decision-4 / ADR-0145 band prose is amended rather than preserved.
- **Multiple surfaces and clipped surfaces are deferred** until generalized shape set operations exist. The recorded desired behavior: multiple surfaces cast multiple shadows (or one shadow of their rect union), and the morph clips the rect that casts the shadow (a `10×10` morph clipping a `5×20` surface rect casts a `5×10` shadow). v1 does not attempt either; zero surfaces uses the morph fallback, and more than one marked rect degrades to the morph fallback with a containment diagnostic rather than picking an arbitrary winner.
- **No protocol, compositor, or routing change.** The shadow stays a machinery sibling before the morph frame, interleaved in the root's children, capturing nothing; owner tables, focus, hit-testing, select-mode rings, and gesture semantics are unchanged.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Surface marker encoding and validation.** Is the marker a presence prop (`ui.rect.surface() => ok()`), a boolean, or a named bundle? Where does it live in the element tree so the assembly reads it while the reconciler either ignores or strips it? What happens to a malformed surface prop (view-render failure dropping the frame per ADR-0054 containment, or a contained shadow-fallback diagnostic)? Is the marker allowed on a rect nested in child sections, and how are nested section offsets accumulated?
- **Shadow geometry and corner-radius synthesis.** Confirm the shadow section's position/size derive from the surface rect's frame-local origin and size; how the shadow rect's style combines the machinery shadow fill/pattern with the surface's `corner_radius` without leaking the surface's fill or stroke (inline style vs another mechanism); handling of a surface with no stored style or no radius; and whether the surface's own position may lie outside the frame in v1 (unclipped until the deferred clip work).
- **Multi-surface degradation and diagnostics.** Confirm the v1 behavior for more than one marked rect (morph-dimension fallback plus a `ctx.containment` diagnostic, no arbitrary first/last winner) and whether a marked surface on a board morph is silently ignored. Record the deferred multi-surface and clipping contract precisely enough that the backlog item can carry it.
- **Inspector band and chrome migration.** What the extension band shows once the shadow no longer sits behind it, whether the inspector's "dither ghost reads as room" language is replaced or the band needs another treatment, and which chrome views mark surfaces in this workstream. The inspector is required; full-frame pickers can keep the fallback with identical output, or adopt the convention if the ADR says so.
- **Deferred shape-set-ops handoff.** What the backlog item for multiple/clipped surfaces states as its reopen trigger (generalized shape set operations) and scope, so the remainder is recorded on landing rather than left in the charter.

## Slices

1. **ADR: surface-derived chrome shadows** — amend ADR-0057 (surface rect as shadow geometry/radius source, fallback, deferred multiple/clipped surfaces) and the ADR-0145/ADR-0148 inspector-band prose; update the DESIGN.md ADR index in the same slice.
2. **Glossary + assembly** — add the `ui.rect.surface` glossary entry with an executable test; wire the id into `Ids`; add the view-tree walk that finds the unique surface rect and translates its origin through section offsets; update `shadow_section` to use surface geometry and corner radius when present and fall back to `ui.morph.size` otherwise; add runtime unit tests for fallback, surface position/size, nested-section offset, radius inheritance, multi-surface fallback + diagnostic, and board-morph ignoring, while keeping chrome routing/focus tests green.
3. **Inspector migration + goldens** — mark `demo.inspector`'s fixed-height background rect as its surface; update inspector tests and prose; re-bless the affected screen goldens (light and dark) and verify unaffected goldens stay byte-identical; confirm picker/dialog chrome still falls back identically.
4. **Docs, backlog remainder, and landing** — update `docs/browser.md`'s chrome-shadow and inspector prose, the glossary docs, and any ADR cross-references; mint the backlog item for multiple surfaces / clipped casting rects with the desired behavior and invented-shape-ops reopen trigger; record the landed workstream and shared-file sync.

## Out of scope

- Multiple surfaces, rect-union shadows, or any generalized shape-set algebra.
- Clipping the casting surface rect to the morph frame (the `5×20` in a `10×10` case) — deferred with the shape-set backlog item.
- Non-rect silhouettes, alpha shadows, protocol-level shadow props, or per-morph shadow opt-out/suppression.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Golden drift is expected only for the screen goldens the inspector change touches (and any new surface test golden); verify the rest byte-identical with `cargo run -- render-demo` drift. No wasm rebuild is expected unless runtime/glossary code changes require one.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index row(s), any glossary summary/ident prose updates, and the Backlog Index entry for the deferred multiple/clipped-surface item.
- `docs/browser.md` — the chrome-shadow bullet/invariant and the inspector extension-band prose.
- `docs/adr/0057-screen-chrome-drop-shadow.md` and `docs/adr/0145-the-pane-extension.md` (and `docs/adr/0148-the-pane-reflow-and-the-one-number-migration.md` if referenced) — append-only amendment pointers, not rewrites of decision text.
- `docs/glossary.mnt` — the `ui.rect.surface` entry and its executable test; beware the glossary's own inspector-band prose if it repeats the old shadow behavior (e.g. `demo.inspector`/`ui.style.shadow` entries).
- `docs/demo.mnt` — the inspector surface marker and any chrome-view markers the ADR chooses; inspector prose updates.
- `src/runtime.rs` — `Ids`, the surface walk in `assemble_morph_frame`, `shadow_section`, and unit tests.
- `docs/backlog/<hash>-surface-shadow-shapes.md` — the deferred multiple/clipped-surface task.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/surface-shadows.md` itself is this charter.

Status: merged into main on 2026-12-15.
