# ADR-0091: The doc view's body-style parameter

- **Status**: Accepted
- **Date**: 2026-12-06

## Context

`ui.doc.view(out, doc, width)` lays a document's body role out with two hardwired resources: the role table's `ui.doc.style.body()` entity (the fragments' style) and the bundled body metrics (`bundled_metrics("body", 14.0)` — the measuring surface the ADR-0056 layout constants derive from). The font-gallery workstream needs the specimen's sample laid out through the doc view in an arbitrary face's style — the specimen row's wrap must ride the picked style's metrics and paint its fragments in that style, not the body table's.

The fork:

- **A second view** — a `ui.doc.view.styled` variant duplicating the layout walk. Two copies of hot layout code drift.
- **A body-style parameter as an arity-4 overload** — one view, the default expressible as the delegation. The vocabulary already carries the shape: `ord.lt`/`ok`/`fail` overload by arity, and `string.render.pretty/4` takes a style entity in exactly this posture (strict `style_metrics` resolution).

The overload was chosen. The contract:

- `ui.doc.view(out, doc, width, body_style)` — the 4-arg form replaces the body role's style _and_ layout metrics with the parameter's. Resolution is strict `style_metrics` (the `font.measure` posture: a non-entity style, a dangling instance ref, or a missing face/size attr throws — the caller chose the style, so a faceless style is a contract violation, not an omission to default).
- The derived layout constants (block gap, heading extra, item indent, bullet length) recompute from the parameter's line height by the same formulas as before.
- Code and link fragments keep the role table's styles; the underline and marker styles are unchanged; em/strong stay identity — the parameter governs the body role only.
- The 3-arg form delegates to the 4-arg with `ui.doc.style.body()`, so every existing caller — `demo.doc`, the reconciler tests, the galleries — is untouched; the 3-arg form's layout is byte-identical to the pre-overload view (the bundled measuring surface, not the `ui.doc.style.body` entity's own resolution, exactly as before).

The engine-side implementation threads the body metrics and style entity through `doc_layout`/`doc_layout_block` (`doc_wrap` was already metrics-parameterized); machine dispatch gains `("ui.doc.view", 4)` beside the 3-arg arm.

## Decision

`ui.doc.view` is overloaded by arity (the `ord.lt` precedent): the 4-arg form takes the body role's style parameter with strict `font.measure`-posture resolution, the 3-arg form delegates with `ui.doc.style.body()`. The heading role stays table-driven — no parameter, no second overload arm; a demonstrated need reopens.

## Consequences

- **Easier**: any caller can wrap text in any style through the standard doc view — the specimen row is one `ui.doc.view/4` call; the demo gallery depicts the variant (`demo.doc.styled`), keeping "parameter variants are depicted on the demo's doc gallery board" true.
- **Harder**: the 4-arg form throws where the 3-arg form would silently render — intentional (the caller chose the style); a dangle is contained per-morph by the ADR-0054 failure containment.
- **Not decided here**: a heading-style parameter (the specimen's heading needs are zero today); the in-language wrap surface (8.7, out of scope).

**Amended 2026-12-21 (ADR-0253/ADR-0254)**: the arity-4 body-style overload is promoted into `db.doc.view.body.style()` (default `ui.doc.style.body()`), and the styled-variant depiction (`demo.doc.styled`) moves to a `db.doc.view` specimen on the text board using that declared param. The `ui.doc.view`/`ui.doc.links` 3/4-arg contract itself is unchanged.
