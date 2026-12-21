# ADR-0213: The color constructor and the create-and-mount skeleton

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

The constructor registry ([ADR-0135](0135-the-constructor-registry-and-the-new-flow.md)) holds three members — `demo.morph.new.value` (`value()`), `demo.morph.new.entity` (`db.entity()`), and `demo.morph.new.bitmap.open` (`bitmap()`, the [ADR-0138](0138-the-creation-form.md) form flow) — while `color.rgba` has a standard channel editor (`color.editor`, [ADR-0177](0177-the-color-editors-render.md)/[ADR-0178](0178-the-color-editors-interaction.md)) and a swatch view ([ADR-0166](0166-the-color-view.md)) but no way to mint a color from the environment. The cheapest missing constructor is the degenerate no-form one: a color needs no parameters before existence, so the registry's rows-are-commands path can mint an opaque-black `color.rgba` and mount its editor.

This fourth constructor is also a recorded trigger. [#a690af7f3e20](../../docs/backlog/a690af7f3e20-create-mount-skeleton.md) (dormant) names a **fourth constructor copy** as the reopen condition for promoting the create-and-mount skeleton. [ADR-0180](0180-the-standard-create-writer.md) folded the five required asserts, the selection, the mode handoff, and the param writes into `ui.morph.create`, but left each constructor — or its batch — repeating the family cascade (`origin + 12 + 20·n`, the family count) and the writer lookup/`apply` wiring. A fourth constructor must not grow a fourth copy.

The pattern workstream fired the same trigger in parallel and landed the skeleton first as [ADR-0218](0218-the-pattern-constructor.md)'s `demo.create.mount(batch, new, value, view, screen, params, family)`. The fork this record decides is therefore the color constructor's exact contract and its adoption of `demo.create.mount` alongside the pattern form flow and the phase-2 theme duplicate.

## Decision

**Phase 1 registers `demo.morph.new.color` through the registry's degenerate no-form flow, applying the shared demo-level predicate `demo.create.mount` (ADR-0218) that all six constructors now call.**

1. **`demo.morph.new.color(screen, new)` is the color constructor.** It is an ordinary `db.command()` member carrying `db.schema(db.create())` and `db.create.type(color.rgba())` — the type names the user-conceived product, the color itself, not the editor the flow mechanically mounts. Its `db.shape` is `[ui.screen(), ui.morph()]`, so the standard picker's rows-are-commands path completes the screen and mints the fresh morph id at the gesture; the batch clause stays pure. The flow has no form: one command mints the product and mounts the standard `color.editor()` view (the ADR-0135 type-reading rule — the product's type is `color.rgba()`, the mounted presentation is its editor). The minted default is **opaque black, `color.rgba(0, 0, 0, 1.0)`**: the swatch reads immediately against the editor's card, and every channel row starts at a known position. The stored size is the editor's standard `size(260.0, 154.0)`. No last-used-color memory is introduced. The row label is the type head's ident through `demo.create.row_label` (`color.rgba`); no label attr is minted.

2. **The create-and-mount skeleton is `demo.create.mount(batch, new, value, view, screen, params, family)` (ADR-0218).** The demo-level predicate absorbs the family cascade arithmetic, the params pass-through, and the standard writer's lookup-and-`apply` wiring:

   - `n` counts morphs already parented to the presenting screen whose view is a member of `family` (the caller's list of same-family views).
   - The screen's `ui.screen.origin` supplies `ox`/`oy`; the position is `origin + 12 + 20·n` on both axes.
   - The skeleton looks up `ui.morph.create`'s batch clause and applies it with `[new, value, view, screen, point(px, py), params]`.
   - The writer already owns the five required asserts, the selection, and the `ui.screen.mode` retraction, so the skeleton's composition is the full create-and-mount gesture.

   **What stays in each caller**: the product `value`, the presentation `view`, the size (and any extra data) as `params`, the `family` view list, the command's registration (`db.create`/`db.create.type`/`db.shape`), and the mint discipline. Fresh ids are minted at the gesture (`uuid.now` is an effect; batch clauses are pure); the skeleton writes only to the supplied fresh id and remains assert-only. **Why demo-level**: the cascade is chrome aesthetics and the family list is demo knowledge; no consumer outside the demo constructors exists, so standard-vocabulary placement would not pay for itself. `demo.create.mount` is an ordinary `db.schema(predicate())` entry in `docs/demo.mnt`.

3. **The existing constructors apply the shared skeleton.** `demo.morph.new.value` and `demo.morph.new.entity` pass the shared editor family `[value.editor(), db.entity.editor()]` (their two views count together, as before); `demo.morph.new.bitmap.open` passes `[demo.form.bitmap()]`; `demo.morph.new.color` passes `[color.editor()]`; the pattern form flow passes `[demo.form.pattern()]` (ADR-0218); the theme duplicate passes `[color.theme()]` (ADR-0214). The original three constructors' names, ids, shapes, `db.create.type` values, sizes, and resulting datoms are unchanged — the migration is a write-path refactor, so their `test()` attrs keep pinning the same observables and no golden moves. Each batch clause shrinks to its skeleton call.

4. **The create menu's geometry re-verifies at 92 logical pixels after the merge.** `demo.morph.new.open` remains the standard `ui.picker()` mounted through `ui.picker.mount`; with six constructors its frame height is `8 + 14·6 = 92` at the unchanged width `200`, which fits the screen's chrome. No redesign is needed. The enumeration and menu tests pin the number explicitly: `demo.create.constructors` returns six members in id order (`demo.morph.new.value`, `demo.morph.new.entity`, `demo.morph.new.bitmap.open`, `demo.morph.new.color`, `demo.morph.new.color.theme`, `demo.morph.new.pattern.open` — row labels `value`, `db.entity`, `bitmap`, `color.rgba`, `color.theme`, `pattern`), and the open test asserts the frame is `size(200.0, 92.0)`. The click bands remain the picker's 4-pixel pad plus 14-pixel rows; the color row is fourth (y 46..60) and the theme row fifth (y 60..74), with the pattern form sixth.

5. **Undo and audit read the create as one gesture.** The command commits one transaction stamped `db.tx.command` with the constructor box verbatim (`demo.morph.new.color(screen, new)`). The minted color is the morph's `ui.morph.value` datum, not a second entity: undo of the create transaction retracts the mounted editor morph and its minted value together with the selection/handoff writes. When the create rides a menu pick, `ui.picker.run` composes the picker close and the constructor into that one transaction, so one undo restores the pre-pick world (the menu and its selection; a standing select mode when the handoff retracted it). Later channel edits are their own stamped commands and remain independent under surgical undo.

6. **#a690af7f3e20's skeleton half closes; its clause half stays dormant.** The color constructor was the fourth copy the item's reopen condition named, and the pattern workstream's fourth copy fired the same trigger; the promotion lands once as `demo.create.mount` (ADR-0218). The `ui.view.create(out, morph, value, params)::` clause remains deferred on ADR-0181's unchanged trigger — nothing here derives a morph param from the morph being created; the opaque-black default is a constructor constant, and every phase-2 context-derived attr is command-batch work, not a view param default.

**Rejected alternatives:**

- **Leave the cascade in each constructor and let the fourth copy stand.** Rejected by #a690af7f3e20's recorded trigger: a fourth copy is exactly the pressure the item named, and the callers now differ only in data (value, view, params, family) that belongs in a signature.
- **Promote the skeleton to standard vocabulary.** Rejected: the cascade and family counts are demo aesthetics with no second consumer; `ui.morph.create` remains the standard write contract, and the demo-level predicate is its composition.
- **Fold the cascade into `ui.morph.create` with a `family` slot.** Rejected already in ADR-0180 decision 9: a standard writer would then know the demo's counting convention.
- **Give the color constructor a form or a last-used-color memory.** Rejected: a color needs no parameters before existence, and last-used memory is state with no consumer.
- **Derive the color from the active theme.** Rejected for phase 1: the constructor is the degenerate default product, not a duplicate; phase 2's theme duplicate is a separate flow.

## Consequences

**Easier:** a constructor is now data plus one skeleton call — later constructors cannot regrow the cascade or writer wiring. `color.rgba` is mintable from the create menu in two clicks and immediately editable in `color.editor`. One undo removes the whole create, whether issued from the menu in browse or with the select-mode handoff.

**Harder:** the skeleton's signature is a fixed seven-slot shape; a constructor whose mount needs extra params or a non-screen parent would extend it rather than reuse it unchanged. The family list is caller-supplied demo knowledge, so a mistyped family silently changes the cascade count — the constructor test attrs pin each cascade delta. The freshness probe must require the new demo ident so pre-color sessions re-land once; the re-land is an ordinary recorded transaction, keeping the seed-once posture intact.

**Follow-up work:** phase 2's `demo.morph.new.color.theme` constructor uses the same skeleton ([ADR-0214](0214-the-theme-constructor.md)); `ui.view.create` stays filed on ADR-0181's conditions; the pattern form flow and the color/theme constructors all consume `demo.create.mount` ([ADR-0218](0218-the-pattern-constructor.md)).

## Amendment (2026-12-16, the theme constructor and the pattern merge)

[ADR-0214](0214-the-theme-constructor.md) adds the theme duplicate (`demo.morph.new.color.theme`). The pattern workstream landed the shared skeleton in parallel as ADR-0218's `demo.create.mount`; decision 2 names that predicate and decision 4's geometry is the merged six-row frame (`8 + 14·6 = 92`). The writer and the color/theme constructors are otherwise unchanged.

## Doc sync landed with this record

`docs/glossary.mnt`: `ui.morph.create`'s and `db.create`'s doc prose names the demo-level `demo.create.mount` skeleton; `docs/demo.mnt`: `demo.create.mount` (from ADR-0218), `demo.morph.new.color`, updated docs/tests, six-member registry enumeration, six-row menu geometry pin, delivery-path browse/select/undo tests; `docs/browser.md`: the create-tier paragraph (six constructors, the skeleton predicate, the color flow, #a690af7f3e20's skeleton half closed); `docs/backlog/a690af7f3e20-create-mount-skeleton.md`: skeleton half closed, clause half dormant with trigger unchanged; `docs/adr/0180-the-standard-create-writer.md`: appended amendment; `docs/DESIGN.md`: the ADR index rows; `src/runtime.rs`: the demo freshness probe requires the new demo ident.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
