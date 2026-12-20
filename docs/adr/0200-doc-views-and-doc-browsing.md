# ADR-0200: Doc views and doc browsing — `db.doc.view`, the passive value view, and the entity subject rule

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

Structured documents (`text.*` blocks/inlines, ADR-0035) already render through the native `ui.doc.view` layout function, and the demo's `demo.doc` / `demo.doc.styled` views are the only document presentations. Three gaps remained before a user could browse an entity's prose: no standard view reads an entity's `db.doc`; the passive value view passes its value straight to `ui.doc.view` without normalizing bare-string documents through `text.of`; and link targets are discarded by the layout walk. The `doc-browser` workstream charter fixes the two-view split, entity view contract lean, and registry questions for an ADR; this record decides those, while ADR-0201 decides the layout link-region seam and interaction.

## Decision

1. **Two views share one layout core.** A passive doc-value view presents a document value; an interactive entity-doc view presents an entity's `db.doc`. Both stay thin over `ui.doc.view`. The standard entity-doc browser is minted as **`db.doc.view`** (`db.schema(ui.view())`, `db.shape`-free, `ui.view.of(value())`), reading `morph.value` as the entity reference. **`demo.doc` and `demo.doc.styled` stay demo-only passive value views** (no promotion to standard vocabulary in this pass — the second-consumer bar has not been met for a value presentation), now normalizing their value through `text.of` so bare-string documents render. The two demo views remain unlisted; `db.doc.view` is listed through `ui.view.of(value())` (the `db.entity`/`test.view` entity-view declaration posture — there is no entity type expression), so the registry picker offers it for any morph value and a non-entity value degrades to the empty card. `db.doc` remains an attr-only schema entity; `db.doc.view` names the entity-doc browser and `ui.doc.view` stays the layout function.

2. **The entity subject rule is `db.entity`'s.** A 0-item box names the entity itself; a completed box names its head entity; a non-box value is out of contract and renders the empty card. The render reads the subject's `db.doc` datom(s) through `db.datom`; because the attr is not constraint-one, it takes the **first value in `db.datom` value order** as the single deterministic document (the clause is single-solution: collect the datoms, `list.first`, normalize). No `db.doc`, a non-entity value, or an out-of-contract doc degrades to the empty card (card rect alone), never a render throw. The morph's `ui.morph.value` stays the entity reference while the rendered document changes.

3. **Card geometry and body style.** `db.doc.view` uses the standard `ui.style.card()` full-bleed rect, an 8-logical-pixel inset, and `ui.doc.view`'s default 3-arg body style; the doc layout width is `morph.size.width - 16.0` (the card padding is shared by the render and the handler's link recomputation). No morph params are declared. The entity's ident/label is not shown as a header.

4. **No provider state or renders beyond reads.** Rendering is pure reads (morph size/value, subject `db.doc`, `text.of`, `ui.doc.view`, `ui.doc.links`) plus element-tree construction; link overlays are render data. A browse link click executes one standard command through the ordinary command flow (ADR-0201); a select drag uses the existing tear-off machinery unchanged.

## Consequences

**Easier**: any entity with a `db.doc` becomes browsable in place under a standard view; bare-string docs work everywhere `text.of` is used; the registry can offer the view without a new type-expression form; `demo.doc`'s gallery and goldens stay unchanged apart from the normalization path.

**Harder**: `db.doc`'s multi-valuedness means the browser shows the first doc in value order while other docs remain stored; a non-box value or docless entity renders an empty card without explaining why (the standard-view stance); the `db.doc` family now carries an attr and a view, a name-neighborhood a reader must disambiguate through arity/schema roles (recorded in the glossary entries).

**Follow-ups**: ADR-0201 records the link-region seam, live section wrapping, click command, and tear-off stance. Deferred refinements are backlog items #e7bcceeafbdd (closed by ADR-0277/0278) (source-sized ghost/spawn, screen-layer tear-off) and [#0fa024f55ef2](../backlog/0fa024f55ef2-doc-link-affordances.md) (external string links, hover/cursor/accept cues).

**Amended 2026-12-16 (follow-up)**: the rendered doc branch now heads the wrapper with the subject's `db.label_of` display name in `ui.doc.style.heading` (the headline family's large cut, 32px) at the top-left, then shifts the `ui.doc.view` tree down a 40-logical-pixel band (32px header line plus 8px gap); the handler's link recomputation (index-based) is unaffected. Non-entity values and entities with no `db.doc` still degrade to the empty card.

**Amended 2026-12-16 (ADR-0202)**: browse link clicks no longer re-point the morph in place through `ui.morph.set_value` (retired); a click opens a fresh morph on the presenting screen at the source's size and root-converted position plus (12, 12), selected through `ui.morph.create`, leaving the source untouched. Select drags tear the target off under `value()` instead of `db.doc.view()`.

**Amended 2026-12-21 (ADR-0253/ADR-0254)**: the passive demo value views `demo.doc` and `demo.doc.styled` retire — their last consumer (the demo captions) now stores prose as `db.doc` on the subject and renders it through `db.doc.view`, whose three declared style params (card/heading/body) cover the styled variants and whose header band derives from the heading style's line height plus the 8px gap. The passive value-view posture and the `text.of` concern dissolve with the view.

**Amended 2026-12-20 (ADR-0277, ADR-0278)**: the deferred source-sized ghost/spawn and screen-layer tear-off refinements landed; backlog item #e7bcceeafbdd is closed. Doc links tear under `db.doc.view()` at its declared 240×120 size and land screen-parented at the ghost's released top-left by default.
