# ADR-0254: The `db.doc.view` parameter contract

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0253 re-boards the demo around its types and turns the board and specimen captions into `db.doc` datoms on their subjects rendered by `db.doc.view`. That makes `db.doc.view` the one entity-prose presentation, so captions and prose renderings need the same style freedom the retired `demo.doc`/`demo.doc.styled` pair had without minting demo-only variants again: the card, the header face/size, and the body layout style each need to be selectable per morph. ADR-0091's 4-arg `ui.doc.view` body-style overload already proves the body-style parameter; the remaining fork is how those choices are declared and read, how the header band derives from the heading style, and how the defaults stay byte-identical to the pre-param view.

## Decision

1. **Three declared params beside the view.** `mnt/stdlib/db.mnt` declares three `db.attr()` entities beside `db.doc.view` — all `db.constraint.one()` and typed to their style entity: `db.doc.view.card.style()` (`ui.rect.style()`, default `ui.style.card()`), `db.doc.view.heading.style()` (`ui.text.style()`, default `ui.doc.style.heading()`), and `db.doc.view.body.style()` (`ui.text.style()`, default `ui.doc.style.body()`, promoting ADR-0091's arity overload into a param). The view declares them with the standard `ui.view.param(ui.view.param(attr, default))` datoms; readers use `ui.view.param.of`, per-morph overrides ride the existing `ui.view.param.set` command — no new param protocol and no per-arity shapes.

2. **The header band derives from the heading style.** The render reads the resolved heading style's `ui.style.font_face` instance metrics (ascent + descent + line gap = native line height) and `ui.style.font_size`, applies the zoom rule (`max(1, floor(size / native + 0.5))` — the same rounding as `font.measure`/`scale_of_native`), then sets the body's top offset to `native * zoom + 8.0`. The default `ui.doc.style.heading()` is the headline large cut at 1× (32px line height), so the band is the historical 40 logical pixels; a compact heading style shrinks the whole header band, not just its glyphs. Card, heading text, body layout (`ui.doc.view` 4-arg), and link recomputation (`ui.doc.links` 4-arg, handler included) all read the same three param values.

3. **Defaults are byte-identical; create opens carry no params.** The defaults resolve to the pre-param entities and the 40px band, so every existing `db.doc.view` morph renders byte-identically until changed deliberately. `ui.morph.create` takes no new params, so a browse click that opens a fresh doc morph inherits the view declarations' defaults and the source's size/placement behavior is unchanged. A malformed style is a strict contract failure (the caller chose a style), contained per morph like any render failure, while missing `db.doc`/non-entity/out-of-contract docs still degrade to the empty card.

4. **Tests pin the contract.** The view's `test()` attrs assert the three declaration datoms, the default reads, a per-morph override changing card style, heading style and derived band (20px for the body style's 12px line height), body style reaching the laid-out fragments, and the existing link/overlay/empty-card behavior unchanged; the doc-gallery golden stays byte-identical on the defaults. Demo content re-blesses later only because its prose and layouts moved, not because the default render changed.

5. **Amendments.** ADR-0200 is amended: the passive value view `demo.doc`/`demo.doc.styled` retires (its last consumer, the captions, now renders through `db.doc.view`; the `text.of` normalization concern lives in the standard view). ADR-0091 is amended: its arity-4 body-style overload is promoted into `db.doc.view.body.style()`, and its styled-variant depiction moves onto the text board through that param rather than a demo-private styled view. The `ui.doc.view`/`ui.doc.links` 3/4-arg contract itself is unchanged.

## Consequences

**Easier**: captions and prose are one view, themed per morph with the existing declared-param machinery; compact headings shrink the band automatically; no demo-private doc presentation remains.

**Harder**: the render now reads face metrics before the empty-card branch, so a heading style naming no face/size fails the morph's render rather than silently painting defaults (the strict param posture); the band's arithmetic is duplicated in-language from the zoom rule and must track the font metrics contract; every default-preserving test and golden is the guard.

**Follow-up work**: none new — ADR-0253's type-boards workstream executes the demo re-boarding under this contract.
