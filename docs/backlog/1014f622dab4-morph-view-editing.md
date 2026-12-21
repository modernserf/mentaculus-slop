# #1014f622dab4 — Morph view editing: in-palette re-pointing fields

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/browser.md`; ADR-0082, ADR-0086, ADR-0172, ADR-0144–0146; ADR-0186–0187; ADR-0313–0316
- **Depends on**: —
- **Blocks**: —

## Task

The view editing surface is largely landed: the standalone `value.editor` and `db.entity` views, the view registry (`ui.view.of`, `ui.view.fits`), the view-as picker (`demo.morph.view.as` mounting `ui.picker()` with the `demo.view.query`/`.mark`/`.label` config, whose row click runs `demo.view.as.apply` and re-points the target in place, ADR-0172/0210/0211), the per-view inspector extension (ADR-0144–0146), and the cell tier (ADR-0147–0150). The inspector also offers both pick intents explicitly: the view cell replaces the selected morph's view in place, while the `+` beside it (`demo.morph.view.add`) opens the same `ui.picker()` view configured with `demo.view.as.add` and adds a fresh presentation of the value under the chosen view (ADR-0186, ADR-0187). That closes the add/replace affordance.

The multi-selection half landed with the selection workstream (ADR-0313–0316): card-many `ui.screen.selected`, the `ui.screen.select` command family, the marquee tool and shift toggles, the portable `ui.selection` snapshot tear-off, selection fan-out commands, and the inspector's `n selected`/`n views` tier. What remains is the generic in-palette editing the cell tier does not provide:

- **In-palette re-pointing fields** — value/view/geometry fields in the morph tier itself, activeness-gated like the actions, with the ADR-0054 type-compatibility invariant checked on the field's write (the transform's fits guard is the precedent). Each view declares its param interface (`ui.view.param`), so re-pointing surfaces exactly the new view's declared params, prefilled with defaults; the generic declaration-driven editor is this item's fields work.

The `ui.view.init`/`ui.view.create` constructor clause is tracked separately in #a690af7f3e20.
