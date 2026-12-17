# Workstream: bitmap-editor

Charter (seeded from triage in the primary workspace): give the bitmap editor a theme-mapped color encoding (`bitmap.encoding.theme2`), then move its controls into its own `ui.view.inspector` section — the color control the workstream exists for, with zoom and tool beside it — and launch a grid-of-swatches palette from the pane for rgba8 subjects.

## Problem

The bitmap editor (`demo.editor.bitmap`) paints mono1 only: `demo.editor.bitmap.deliver` hardcodes the paint value from the tool (ink → 1, eraser → 0), so color selection has no meaning for its subjects. rgba8 stores literal pixels but a theme switch recolors nothing; mono1 recolors free but has two cells. There is no encoding between them — indexed modes are parked (`bf8f9c7472b1` waits for an arbitrary-palette consumer), but the theme's four slots are a palette the repo already owns.

The controls, meanwhile, live outside the pane: zoom (`demo.bitmap.editor.scale`) is extra data reachable only through the REPL, the tool flips through a floating `db.command` button parked on the graphics board next to the editor morph, and the stroke cursor (`demo.bitmap.editor.last`) sits beside them as bare extra data. The inspector-clause machinery (ADR-0144, ADR-0145) has two customers — the `db.command` editor and the match3 tileset picker — and the editor whose whole job is manipulation never opted in.

## Decisions already made at triage (do not relitigate)

- **`bitmap.encoding.theme2()` is the third encoding case.** A 0-item case box of the `bitmap.encoding()` enum, sibling of `mono1`/`rgba8`; the name follows the family's scheme-plus-bits convention (2 bits per pixel). The pixel unit is the **int 0–3 indexing the current theme's four slots in `color.theme.slots` order: 0 = bg, 1 = ti, 2 = to, 3 = fg** — the order already pinned twice (the theme view's swatch row, ADR-0167 decision 3, and the symbolic selector family `color.background()`/`.tint()`/`.tone()`/`.foreground()`). The mapping rides the encoding case's `db.doc`, the per-case packing-contract pattern.
- **Packing generalizes the pinned contract**: row-major, top-left, stride = ceil(w × 2 / 8) = ceil(w/4), MSB-first (pixel 0 of a row is bits 7–6 of byte 0), pad bits 0, length exactly stride × height.
- **Resolution is mono1's posture, generalized**: no colors stored — the renderer resolves all four slots against the current theme at paint, so a theme switch recolors every theme2 bitmap free. Unresolved slots take the slot-color rule (warn once, skip the bitmap). Tolerance falls out of the shape: a 2-bit cell cannot be out of range, and a missing-byte read maps to cell 0 → the bg slot, mono1's out-of-range-reads-draw-paper. Theme2 is fully opaque — the floor is the bg slot; `color.transparent()` is not a theme slot.
- **Theme2 does not reopen the indexed-codecs item** (`bf8f9c7472b1`): the palette here is the theme — fixed at four entries, owned by the screen, never stored on the bitmap. No `bitmap.palette` attr. The theme2 ADR states this so the item stays dormant for a genuinely arbitrary-palette consumer.
- **The encoding picks the color control.** A theme2 subject gets a four-swatch strip painted in the pane (four slots fit the 112-logical-pixel inner grid; no launch, no machinery; fills stay symbolic so theme switches recolor the strip without a re-render, the ADR-0163 inline-style trick). An rgba8 subject gets the current-color swatch plus a launch into the grid palette. A mono1 subject gets no color control at all.
- **The palette is a grid of swatches, not picker rows.** The picker's 14-pixel text bands cannot show colors; the one case where the row model genuinely does not fit. The palette is a launched morph (the create/view-as/history menu posture — ADR-0144 decision 4's carve-out for choices that cannot fit the pane), presenting a grid of swatches. The pick commits `ui.view.param.set` — the generic param write the match3 tileset and command style picks already ride — in the one-batch close-then-execute shape ADR-0211 built. The stored pick command carries the editor morph.
- **Palette content is a stored, authorable entity**: a set of `color.rgba` values plus a stored query, so palettes are swappable and extensible — the picker's config model. Demo-level naming (`demo.palette.*`) until a second consumer appears, the stdlib promotion rule.
- **Editor state is declared, and stays on the morph.** The editor's extra-data attrs promote to ADR-0080 declared params (`ui.view.param` datoms on `demo.editor.bitmap`, `ui.view.param.of` fallbacks in the render, writes through `ui.view.param.set` — the `db.command.button_style` precedent). The CQRS line stays where it is: the palette and the controls edit the morph; painting edits the bitmap through `demo.bitmap.paint`.
- **Ink state splits per encoding**: `demo.bitmap.editor.slot` (int, default 3 = fg — mono1's ink = 1 is the same idea) for theme2, `demo.bitmap.editor.color` (`color.rgba`) for rgba8, mono1 keeps its hardcoded ink = 1. Eraser semantics per encoding: 0 / 0 (bg slot) / `[0,0,0,0]`. The deliver branches on the subject's `bitmap.encoding` — it already does transitively through `bitmap.put`.
- **Controls live in the view's inspector clause** (`ui.view.inspector` + `ui.view.inspector_handle`), extension-local coordinates, one stamped transaction per gesture. The graphics board's floating tool button retires when the pane's tool control lands.
- **Sequencing is fixed**: theme2 first (stdlib/glossary + builtins + renderer + wire, no UI), then the editor controls built against all three encodings at once, then the palette.
- **Out of scope, named as follow-ups**: brush size, brush pattern (footprint-vs-ink semantics undecided), the resize-bitmap form (the ADR-0138/0218 form-transforms-in-place precedent plus `bitmap.blit` for content), an eyedropper, and the `bitmap.editor()` standard-view promotion (still no second consumer). The workstream mints the backlog items for these.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **ADR 0226 — theme2.** Value validation in `bitmap.put`/`bitmap.fill` (out-of-range slot values throw `db.error.type_mismatch`, the constructor-has-no-absence rule); the blit family (plain `bitmap.blit` byte-copies theme2↔theme2 like mono1; the `.or`/`.xor`/`.bic` siblings stay mono1-only — boolean ops on slot indices are meaningless); the renderer's four-slot resolve and its no-current-theme posture; the wire case; stride arithmetic shared with mono1's; what `bitmap.of`'s authoring gate needs (if anything); raster golden coverage (the theme-switch-recolor property, the `theme_slots_resolve_at_draw_time` pattern).
- **ADR 0227 — the editor's params and controls.** Exact param names and defaults (`slot` int default 3; `color` a `color.rgba` default — opaque black, the color constructor's mint?; `scale` int default; `tool` the existing enum, unchanged this workstream); whether the section fits EXT = 128 (the lean: yes — caption + color row + zoom row + tool row lands near the `db.command` editor's 112; the palette launch keeps bulk out of the pane — a bump is one seed write if the ADR disagrees); the mono1 posture (color control absent vs captureless-disabled — the lean: absent, the encoding derives the section); the zoom control shape (stepper buttons vs picker rows over the zoom set); the tool control shape (row-table over the enum, the style-picker precedent); the theme2 strip's geometry (a pane-local predicate welded to the handle's hit-test, the `color.theme.slots` shared-walk pattern, vs scaling the theme-view rows); section tags sharing the pane's namespace (the ADR-0144 authoring rule); the board button's retirement and the goldens/driver-test churn.
- **ADRs 0228–0229 — the palette.** The entity schema (a set attr of `color.rgba` vs multi-datom members) and the seed palette's content; the grid geometry (columns, swatch size, morph width/height, the cascade rule per same-view menus); the mount (the shared `ui.picker.mount` expansion vs a bespoke command — the lean: whichever lets the grid reuse the close walk and mode handoff without adopting text rows); hit-testing welded to paint through one shared geometry predicate; the pick command's exact subject-open spelling; whether swatches tear off as real `color.rgba` morphs in v1 (the theme-view precedent; the lean: yes, it is nearly free there); palette authoring (v1: seed content only — editing a palette is a follow-up); the render/interaction split across the two ADRs.

## Slices

1. **ADR: theme2** — the encoding case, pixel unit and slot order, packing, draw-time resolution, the not-indexed boundary.
2. **Theme2 landing** — glossary case entry + packing doc; `bitmap_encoding_of`, `bitmap.get`/`put`/`fill`, `bitmap.blit`; renderer decode + four-slot resolve; wire case; `.mnt` round-trip tests; raster golden (recolor on theme switch); stdlib.md's encoding list and deferred-encodings paragraph.
3. **ADR: the editor's params and controls** — declared params, encoding-split ink, the section's layout and control shapes, EXT, the board button's retirement.
4. **Editor controls landing** — the `ui.view.param` declarations; the inspector clause + handle (theme2 strip, rgba8 swatch + palette launch, zoom, tool); the deliver's encoding branch and per-encoding eraser; seed/geometry updates; driver test through the real delivery path; goldens re-blessed.
5. **ADRs: the palette** — the stored palette entity, the grid view's render, the interaction (mount, pick, tear-off).
6. **Palette landing** — the entity schema + seed content; the grid view + mount command; the pick writing `ui.view.param.set` in the one-batch shape; tests (render, dispatch round trips, undo story); placement on the demo (a launchable from the editor's rgba8 posture).
7. **Docs + drain** — DESIGN.md's ADR index; browser.md's inspector and bitmap-editor paragraphs; the backlog items for brush size/pattern, the resize form, the eyedropper, and the promotion watcher; charters' remainders drained.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines for 0226–0229.
- `docs/stdlib.md` — the encoding list (theme2's case and packing), the deferred-encodings paragraph (theme2 is not the indexed reopen), the bitmap-view paragraph's editor sentence.
- `docs/browser.md` — the inspector-extension paragraph (the bitmap editor's section), the graphics-board paragraph (the retired tool button).
- `docs/backlog/` — the follow-up items minted; any item this workstream's decisions touch.
- `web/README.md` — only if an e2e row is added (the row list is pinned by a drift test).
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.

Status: triage seeded, awaiting execution.
