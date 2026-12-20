# ADR-0168: The theme view's interaction — `use`, `color.theme.set`, and slot drops

- **Status**: Accepted
- **Date**: 2026-12-13

## Context

[ADR-0167](0167-the-theme-view-render.md) paints the palette: an identity line, four swatches, and a `use` button. A button that does nothing and swatches that cannot be edited would make the gallery a picture rather than a surface. The machinery for both gestures is landed: `ui.view.complete` completes a subject-open command against the presenting screen ([ADR-0100](0100-screen-theme.md)'s `ui.screen.set_theme` has no live caller yet), and the drop clause ([ADR-0142](0142-the-drop-clause-and-the-release-rule.md)) is a pure acceptance read yielding a command whose batch the machinery executes.

The two writes are deliberately different: `use` writes the screen's preference (which palette the UI wears), while a drop writes the palette entity itself (what the palette _contains_). No new command machinery, no board theme, no navigation.

## Decision

**One tag-complete button, one retract-carried slot command, one accepting drop clause.**

1. **`use` writes the presenting screen.** The render applies `ui.button.mini` with tag `"use"`; the view's `ui.view.handle` matches the two-slot tagged click, completes `ui.screen.set_theme(theme)` against the morph's presenting screen through `ui.view.complete`, and executes the completed command with `db.command.execute`. This is the first live consumer of `ui.screen.set_theme` outside test setup. The screen preference persists across navigation (ADR-0100), and the command's own no-op suppression means clicking the active theme changes nothing. Browse mode operates the button; select mode masks view-bound delivery for a non-palette morph (ADR-0070), so the drag gestures belong to select mode and the button belongs to browse.

2. **`color.theme.set(theme, slot_attr, rgba)` is a typed command.** Its `db.command.batch` clause guards the slot through the theme's own `db.schema.attr_required` datoms — the attr must be one of `background`, `tint`, `tone`, `foreground` — and checks the value with `type.check(color.rgba(), value)`. It retracts the slot's old datom and asserts the new one in one batch (the ordinary retract-carried write, ADR-0009), suppresses a same-value write to an empty batch, and mints nothing. An unlisted slot or a non-RGBA value is a veto: zero solutions, no transaction. Drop edits the palette entity for every screen that uses it; `use` edits only the screen's preference.

3. **The tear-off carries the raw slot value.** Each swatch section stamps `ui.section.drag(ui.drag(value, color()))` with the slot's real `color.rgba` value — not a resolved copy, not the symbolic slot selector — and the `color` view as its tear-off presentation (ADR-0167's shared geometry walk). A dropped color is therefore already the type the slot command accepts; there is no conversion, no resolution at drop time, and the source theme is untouched (copy semantics).

4. **The drop clause's accept matrix.** `ui.view.drop(cmd, morph, pt, value)` re-derives the four swatch rects through `color.theme.slots`, hit-tests the frame-local point against them (half-open top-left), checks `type.check(color.rgba(), value)`, and yields `color.theme.set(theme, slot, value)`:

   - **Accept**: a real RGBA on any of the four swatches — exactly one solution, one stamped command.
   - **Decline**: a release on the identity line, the `use` button, the gaps, or outside the row — no slot matched.
   - **Decline**: `color.transparent()`, a symbolic slot selector, or any non-color value — the type check fails, so no slot→slot nesting and no non-colors can enter a theme.

   Zero solutions decline silently: nothing commits, and the drop does **not** fall through to spawn. A non-accepting frame declines for the same reason a non-fitting value does. No accept cue is painted in this slice — decline is the absence of a cue, the v1 posture ADR-0142 names.

5. **Purity and solution discipline.** Both clauses are reads: the handler reads stored state and returns a command for the executor; the drop clause computes geometry and returns a command, committing nothing itself. The handle is a single `try/then/else` chain over event shapes; the drop's shared walk yields at most one solution per point. The entry's `test()` covers the command's guard and no-op path, the handle's tag dispatch, and the drop's accept/decline matrix. A Rust driver test covers the real press/tear/release path: drag one theme's slot onto another's swatch, assert the target datom and that the source theme is untouched, then a decline.

## Consequences

- The gallery is alive in both modes: `use` is a browse-mode action; tear-off and drop are select-mode gestures. A theme switch recolors every symbolic style at draw time with no scene rebuild (ADR-0002); a slot drop changes the palette for every screen that presents it.
- Retract-carried slot writes mean undo restores the previous color exactly; the no-op suppression keeps repeated drops off the log.
- A symbolic color can no longer be stored into a theme slot through the UI — the guard is the same `db.attr.type(color.rgba())` the schema declares, checked in-language.
- With no accept cue, a declined drop is silent. A user can retry but cannot see why the first release did nothing; accept highlighting joins the gesture-feedback line later.
- The shared geometry is load-bearing in two clauses. The `color.theme.slots` test and the render's test pin it, so a future row-layout edit must change both readers together.

## Amendment (2026-12-20)

[ADR-0277](0277-the-tear-off-landing-policy.md)'s amendment supersedes the no-fall-through sentence: a tear-off release over a declining swatch or any other non-accepting frame now falls through to the screen-parented spawn at the ghost's released top-left. The clause's accept/decline matrix and silent-decline contract are otherwise unchanged.
