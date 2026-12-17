# ADR-0214: The theme constructor

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

[ADR-0213](0213-the-color-constructor-and-the-create-and-mount-skeleton.md) landed the color constructor (`demo.morph.new.color`), applying the shared `demo.create.mount` skeleton ([ADR-0218](0218-the-pattern-constructor.md)), and left phase 2 gated on human review. Phase 2 registers `demo.morph.new.color.theme` — fifth in menu id order, with the pattern form flow sorting sixth — whose product is derived from the environment rather than minted from constants. A new theme duplicates the screen's active `ui.screen.theme` runtime entity — four required `color.rgba` slots — rather than starting from a fixed palette.

Two details forced decisions. First, a screen may carry no `ui.screen.theme` datom; [ADR-0100](0100-screen-theme.md) says the compositor's default palette is then what is painted, and undoing a `ui.screen.set_theme` on an absent-theme screen restores that same effective default. Second, the duplication is **slots only** — no copied `db.ident`, `db.label`, or `db.doc` — and the `color.theme` view ([ADR-0167](0167-the-theme-view-render.md)) assumed the theme carried a `db.ident`, so a bare duplicate would fail its render rather than show live swatches.

No new Rust machinery, board, or golden is required: the writer, skeleton, picker, theme view, drop clause, and `color.theme.set` are all landed.

## Decision

**Phase 2 registers `demo.morph.new.color.theme(screen, theme, new)`, which duplicates the screen's active theme into a fresh slots-only theme entity and mounts the punned `color.theme` view over it.**

1. **The command and its shape.** The constructor is an ordinary `db.command()` member carrying `db.schema(db.create())` and `db.create.type(color.theme())` — the product is the theme entity. Its `db.shape` is `[ui.screen(), color.theme(), ui.morph()]`: the standard picker completes the presenting screen into the subject-first slot and mints two fresh ids in shape order — the product theme first, the presenting morph second. The batch clause stays pure; the minted ids arrive from the picker's gesture walk. The row label is `color.theme` through `demo.create.row_label`; no label or ident attr is minted.

2. **Duplication semantics: the four required slots, and nothing else.** The batch reads the active theme's `color.background`, `color.tint`, `color.tone`, and `color.foreground` datoms verbatim and asserts on the fresh entity `db.schema(color.theme())` plus those four values. No `db.ident`, no `db.label`, no `db.doc`, and no other source attr is copied: the duplicate is an editable starting point, not an archival copy, and the source theme is untouched. The five asserts are the batch's product half, composed with the skeleton's mount. A source missing any required slot fails the expansion (zero solutions, the silent veto): a malformed `ui.screen.theme` ref cannot commit a half-theme.

3. **The absent-theme fallback is `color.theme.default()`.** A new glossary entity pins the compositor's default palette as data — white background `(255, 255, 255, 1.0)`, yellow tint `(255, 255, 0, 1.0)`, indigo tone `(75, 75, 130, 1.0)`, black foreground `(0, 0, 0, 1.0)`, matching `Theme::classic()` and [ADR-0002](0002-color-and-patterns.md)'s example palette. When the screen carries no `ui.screen.theme` datom the batch reads that entity's slots; when the datom is present it reads the referenced theme. The read is pure. `color.theme.default` is also the glossary freshness probe's newest requirement, so a log recorded before this phase re-lands the vocabulary once.

4. **Mount through the shared skeleton and standard writer.** The batch calls `demo.create.mount(mounted, new, theme, color.theme(), screen, [[ui.morph.size(), size(148.0, 58.0)]], [color.theme()])` and prepends the theme's five asserts (schema and four slots) to the result. The view's canonical card size is `size(148.0, 58.0)` (4-pixel pad + four 32-pixel swatches at 36-pixel strides; the swatch row ends at y 54). The family list is `[color.theme()]`, so theme cards count only theme-card siblings for the cascade. Selection and the `ui.screen.mode` retraction ride `ui.morph.create`; one stamped transaction names `demo.morph.new.color.theme(screen, theme, new)`.

5. **The view's identity line reads `db.label_of`.** `color.theme`'s render no longer requires `db.datom(theme, db.ident(), name)`; it reads `db.label_of(name, theme)` (stored `db.label`, else `db.ident`, else the rendered value). Existing named themes render byte-identically; an unnamed slots-only duplicate still renders its identity line and live swatches instead of failing the clause. This amends [ADR-0167](0167-the-theme-view-render.md)'s identity-line rule; the rest of the view contract is unchanged.

6. **The post-create editing loop and undo/audit.** The duplicate mounts selected in browse (the create gesture is the enter-editing gesture). In select mode its swatches are live drop targets through the landed `color.theme.set`: a real `color.rgba` torn off another theme's swatch and dropped on the duplicate's swatch writes that slot in one stamped command, leaving the source theme untouched; undo of that command restores the copied slot exactly. Undo of the create transaction removes the minted theme's schema/slot datoms and the mounted morph's datoms together with the selection/handoff writes and restores the menu on a menu pick. Later slot edits remain independent stamped transactions under surgical undo. The registration test pins `color.theme` as the row label; the constructor test pins the copy, the absent fallback, the cascade, and drop/undo.

7. **The six-row menu geometry re-verifies at 92 logical pixels.** `demo.morph.new.open` remains the standard `ui.picker()` mounted through `ui.picker.mount`; with six constructors its frame height is `8 + 14·6 = 92` at width 200. The enumeration test pins six members in id order (`value`, `db.entity`, `bitmap()`, `color.rgba`, `color.theme`, `pattern()`), the open test asserts `size(200.0, 92.0)`, and the theme row's click band is the fifth (y 60..74, center 67, with the pattern form sixth). This supersedes ADR-0213's original four-row geometry number and accounts for the pattern workstream's constructor.

8. **No board change; no `ui.view.create` reopen.** The theme gallery board (`demo.board.gallery.theme`) stays static demo data; the review surface is the create flow itself plus undo and the drop edit. Deriving the product's four attrs from the screen is command-batch work — pure reads in the batch clause, not a view's constructor default — so [ADR-0181](0181-the-view-constructor-clause-deferred.md)'s clause and backlog [#a690af7f3e20](../../docs/backlog/a690af7f3e20-create-mount-skeleton.md) stay dormant on their unchanged trigger.

**Rejected alternatives:**

- **Copy the source's `db.ident` or mint a display label.** Rejected by the triage lean: the duplicate is a fresh editable palette, not a renamed archival copy; a shared ident would create a second entity resolving the same name, and a label is state with no consumer. Widening the view's identity read to `db.label_of` is the smaller, honest change.
- **Fall back to `demo.theme.classic()` (the demo seeder's root theme).** Rejected: that is demo data with different tint/tone values than the compositor's fallback; the effective theme of an absent-theme screen is the compositor default, so `color.theme.default` pins those exact values.
- **Change the gallery board or add a golden to review the duplicate.** Rejected: the board is authored demo data and the flow's own surface plus undo is the review surface; no golden moves.
- **Add a form that asks for the source theme.** Rejected: the trigger for a source picker — "a consumer who wants a specific source" — has not fired; the active theme is the one the screen wears.

## Consequences

**Easier:** a user can mint an editable palette from the screen's current theme in two clicks, recolor it with the landed swatch-drop loop, and undo either the edit or the whole create. A malformed or absent screen theme no longer blocks duplication — the fallback is a named data entity that matches what the screen is actually painted with. The merged registry lists six constructors without touching the skeleton, writer, picker, or Rust machinery.

**Harder:** the duplication is intentionally lossy — the duplicate's name is its rendered id until the user labels it, and the board's gallery still shows only the authored five palettes. The view's identity read now depends on `db.label_of`; a future surface expecting `db.ident` specifically must go through the display helper. A sixth row is the last that fits the menu's current 92-pixel band without a geometry decision; the open test pins the number.

**Follow-up work:** a specific-source theme picker remains deferred on its recorded trigger; `ui.view.create` and #a690af7f3e20 remain dormant; the pattern form flow and the color/theme constructors all consume `demo.create.mount` (ADR-0218).

## Doc sync landed with this record

`docs/glossary.mnt`: `color.theme.default` entity, `color.theme` render identity via `db.label_of` and unnamed-theme render test; `docs/demo.mnt`: `demo.morph.new.color.theme` (registration, batch, copy/fallback/drop-undo tests), sixth registry enumeration member and row label, six-row menu geometry pin, fifth-row delivery/undo test; `docs/browser.md`: the create-tier paragraph (six constructors, the theme duplicate, the menu geometry, `color.theme.default`, the review surface) and the theme-view identity sentence; `docs/adr/0167-the-theme-view-render.md`: appended amendment pointing here; `docs/adr/0213-the-color-constructor-and-the-create-and-mount-skeleton.md`: appended amendment for the six-row geometry; `docs/DESIGN.md`: the ADR index row; `src/runtime.rs`: glossary and demo freshness probes require `color.theme.default`, `demo.create.mount`, and `demo.morph.new.color.theme`.
