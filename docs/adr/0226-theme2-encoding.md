# ADR-0226: The theme2 encoding — a 2-bit slot-index bitmap resolved at draw time

- **Status**: Accepted
- **Date**: 2026-12-17

## Context

The bitmap editor paints mono1 only: the editor's deliver clause hardcodes the paint value from the tool (ink → 1, eraser → 0), so color selection has no meaning for its subjects. `rgba8` stores literal pixels but a theme switch recolors nothing; `mono1` recolors free but has two cells. There is no encoding between them. Indexed modes stay parked in [#bf8f9c7472b1](../backlog/bf8f9c7472b1-bitmap-indexed-codecs.md), waiting for an arbitrary-palette consumer, but the theme's four slots are a palette the repository already owns — the order pinned twice by the theme view's swatch row (ADR-0167 decision 3) and by the symbolic selector family (`color.background()`, `.tint()`, `.tone()`, `.foreground()`).

## Decision

**`bitmap.encoding.theme2()` is the third encoding case: 2 bits per pixel indexing the current theme's four slots, resolved at paint time, with no stored colors and no palette attr.**

1. **The pixel unit is the int 0–3 indexing the current theme's four slots in `color.theme.slots` order**: 0 = background, 1 = tint, 2 = tone, 3 = foreground. The mapping rides the encoding case's `db.doc`, the per-case packing-contract pattern. `bitmap.get` returns the int; `bitmap.set`, `bitmap.put`, and `bitmap.fill` accept the int 0–3 and throw `db.error.type_mismatch("0-3", "int")` for an out-of-range value — the constructor-has-no-absence rule. The `bitmap.of` authoring gate needs no new branch: the shared stride arithmetic (`ceil(width × bpp / 8)`) computes `ceil(width / 4) × height` once the case declares 2 bits per pixel.

2. **Packing generalizes the pinned contract**: row-major from the top-left, stride = ceil(width × 2 / 8) = ceil(width / 4), MSB-first — pixel 0 of a row is bits 7–6 of byte 0, pixel 1 bits 5–4, and so on — pad bits 0, length exactly stride × height. Fill writes one uniform row and copies it `height` times, so every in-bounds pixel reads the fill value and every pad bit reads 0.

3. **Resolution is mono1's posture, generalized**: no colors are stored — the renderer resolves all four slots against the current theme at paint, so a theme switch recolors every theme2 bitmap free. Unresolved slots take the slot-color rule (warn and skip the bitmap, the same `resolve` walk mono1 uses). Theme2 is fully opaque — its floor is the background slot; `color.transparent()` is not a theme slot. Tolerance falls out of the shape: a 2-bit cell cannot be out of range, and a missing-byte read maps to cell 0 → the background slot, mono1's out-of-range-reads-draw-paper posture. The rasterizer paints theme2 by overwriting the destination pixel like mono1 (not source-over).

4. **The blit family**: plain `bitmap.blit` byte-copies theme2 slots (with the same source/destination clipping as mono1), background writes included. The `.or`/`.xor`/`.bic` siblings stay mono1-only — boolean ops on slot indices are meaningless — and throw `db.error.type_mismatch("bitmap.encoding.mono1", "bitmap.encoding.theme2")`. `bitmap.blit`'s single encoding slot continues to name both triples, so theme2 blits only onto theme2 (cross-encoding blits remain deferred).

5. **The wire case** is the plain enum variant `BitmapEncoding::Theme2` in `src/render/scene.rs`; the reconciler decodes `bitmap.encoding.theme2` to it and checks the `ceil(width / 4) × height` byte length. The wire round-trip test pins JSON naming `"Theme2"`.

6. **Theme2 does not reopen the indexed-codecs item.** The palette here is the theme: fixed at four entries, owned by the screen, never stored on the bitmap. No `bitmap.palette` attr joins. [#bf8f9c7472b1](../backlog/bf8f9c7472b1-bitmap-indexed-codecs.md) stays dormant for a genuinely arbitrary-palette consumer; its trigger is unchanged. The palette workstream slice's `demo.palette` grid is an rgba8 picker of stored literal colors, not a bitmap encoding.

7. **Raster coverage**: a Rust raster test pins the four-slot resolve against `Theme::classic()`, the recoloring of the same bytes under a second theme, the missing-byte → background tolerance, and the no-theme warn-and-skip posture — the `theme_slots_resolve_at_draw_time` pattern extended to the multi-slot encoding. `.mnt` tests on the case pin fill/get/set/put/blit packing and the out-of-range throws; `docs/stdlib.md`'s encoding list and deferred-encodings paragraph state the third case and the not-an-indexed-reopen boundary.

## Consequences

**Easier:** a bitmap can carry four-way symbolic color that recolors on theme switches without a re-render or stored palette; the editor gets a color control that is pure symbolic fills; the existing stride arithmetic absorbs the new case; `bitmap.palette` stays out of the value model.

**Harder:** the renderer resolves and skips on any unresolved slot (four slot lookups before the pixel walk); theme2 blits have no boolean transfer modes and no cross-encoding path; the 2-bit packing shares MSB-first cell arithmetic duplicated in the get/set/put/blit/fill paths, pinned by tests rather than a shared helper.

**Follow-ups:** indexed encodings and PNG codecs remain in [#bf8f9c7472b1](../backlog/bf8f9c7472b1-bitmap-indexed-codecs.md); cross-encoding blits, per-pixel vocabulary for indexed/gray8, and tiles/chunking for large bitmaps remain where ADR-0075/ADR-0128 left them.
