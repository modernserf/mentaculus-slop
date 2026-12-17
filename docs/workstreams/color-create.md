# Workstream: color-create

Charter (seeded from triage in the primary workspace): grow the constructor registry to the color families — phase 1 registers the degenerate **new color** constructor (`db.create.type(color.rgba())`) and, as its recorded trigger fires, promotes the create-and-mount skeleton the three existing constructors duplicate; **STOP for human review**; phase 2 registers the **new theme** constructor (`db.create.type(color.theme())`) that duplicates the screen's active theme.

## Problem

The inspector inventory found the create registry at three members — `demo.morph.new.value` (`value()`), `demo.morph.new.entity` (`db.entity()`), `demo.morph.new.bitmap.open` (`bitmap()`, the ADR-0138 form flow) — and every other viewable product with no creator at all. The color families are the cheapest next step and the most lopsided: `color.rgba` has a standard channel editor (`color.editor`, ADR-0177/0178) and a swatch view (`color`, ADR-0166) but no way to mint a color from the environment; `color.theme` has a punned view with slot drop targets (`color.theme.set`, ADR-0168) and five demo themes, all pinned source definitions.

Phase 1 is also a recorded trigger, not just an addition: #a690af7f3e20 (dormant) names **a fourth constructor copy** as the reopen condition for promoting the create-and-mount skeleton — the cascade arithmetic (`origin + 12 + 20·n`, the family count) and the writer wiring that `demo.morph.new.value` and `demo.morph.new.entity` still duplicate (browser.md's ADR-0180 paragraph: "each constructor keeps only its cascade arithmetic … so #a690af7f3e20 closes partially"). The color constructor is that fourth copy; the promotion lands with it or the trigger was false.

Phase 2 then exercises the registry's form-less flow against a product that is _derived_ rather than minted from constants: a new theme whose four required slots are read off the screen's active theme — the first constructor whose batch computes its product from context instead of spelling literals.

## Decisions already made at triage (do not relitigate)

- **Phase 1's constructor is the degenerate no-form flow.** One command, `demo.morph.new.color`, carrying `db.schema(db.command())`, `db.schema(db.create())`, and `db.create.type(color.rgba())` — the user-conceived product is the color, and the mounted editor is `color.editor` (the ADR-0135 type-reading rule). No form: a color needs no parameters before existence. The batch mints the color, applies the standard `ui.morph.create` writer (ADR-0180) presenting `color.editor`, and the writer's selection + mode retraction ride (the create gesture is the enter-editing gesture).
- **The skeleton promotion is in scope, not a follow-up.** Phase 1 promotes the duplicated create-and-mount logic into one shared demo-level predicate the constructors' batches call; the three existing constructors rewire onto it in the same slice, so the fourth constructor does not grow the duplication. #a690af7f3e20's skeleton half closes; the `ui.view.create` clause half stays dormant — nothing here derives a morph _param_ from the morph at creation (ADR-0181 decision 4's kinds all still hold).
- **The minted default is the ADR's to pin** (lean: opaque black, `color.rgba(0, 0, 0, 1.0)` — the swatch reads immediately against the editor's card, and every channel row starts at a known position). No last-used-color memory; that is state with a consumer that does not exist.
- **Naming follows the registry's product-family convention**: `demo.morph.new.color` names the flow the way `demo.morph.new.value` does; the `db.create.type` attr carries the precise product (`color.rgba()`). Phase 2's is `demo.morph.new.color.theme`. Row labels are the type heads (`color`, `color.theme`) — no label attrs (ADR-0135).
- **The create menu's geometry re-verifies at four rows.** The menu is the standard `ui.picker` mounted by `demo.morph.new.open` (ADR-0210/0211); ADR-0135's amendment already re-decided open geometry once for the third constructor. Four rows must fit the tier's band or the frame grows — a check with a number in it, not a redesign.
- **Phase 2's theme constructor duplicates the screen's active theme.** `demo.morph.new.color.theme`, `db.create.type(color.theme())`: the batch reads `ui.screen.theme` (falls back to the effective default when the datom is absent — the same theme `ui.screen.set_theme` restores), composes the new theme's four required slots (`color.background`, `color.foreground`, `color.tint`, `color.tone`) from it, mints the entity, and mounts the punned `color.theme` view. Pure reads in the batch clause; one stamped command through `ui.morph.create`; select + mode handoff ride the writer.
- **Phase 2 does NOT reopen `ui.view.create`.** Deriving the product's _attrs_ from the screen is command-batch work; ADR-0181's clause supplies morph params only, and no phase-2 morph needs a context-derived param. If the execution session finds itself reaching for the clause, the design is wrong.
- **Duplication copies the four required slots and nothing else** (lean, ADR to pin): no `db.doc`, no label, a fresh id. The duplicate is an editable starting point, not an archival copy; the "duplicate a _chosen_ theme" variant (picker over sources) is deferred with the trigger "a consumer who wants a specific source".
- **No Rust machinery work is expected.** Constructors are vocabulary and demo data; the writer, the registry scan, and the picker are landed. The wasm rebuild at each phase's end is hygiene.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Phase 1 ADR — the constructor and the skeleton.** The minted default; the skeleton predicate's name and signature (what it absorbs: cascade arithmetic, writer application, the mint discipline — and what stays in each caller); whether the predicate is demo-level or earns stdlib placement (lean: demo-level — the cascade is chrome aesthetics, and no second consumer outside the demo constructors exists); the four-row menu geometry; the undo/audit story pinned as expectations (undo removes the mounted editor morph and the minted color; one `db.tx.command` stamp); the registry enumeration test.
- **Phase 2 ADR — the theme duplicate.** The exact duplication semantics (slots only, fresh id, no doc/label); the absent-`ui.screen.theme` fallback read; purity of the batch's reads against the ADR-0025/ADR-0044 effect rules; the mounted view and the post-create editing loop (slot drop targets live via `color.theme.set`); the review surface — the theme gallery board (`demo.board.gallery.theme`) is static demo data, so the lean is no board change: the review surface is the create flow itself plus undo.

## Phases

### Phase 1 — the color constructor and the skeleton promotion (this review gate's scope)

1. **ADR: the color constructor and the create-and-mount skeleton** — the minted default, the skeleton predicate, the rewire of the three existing constructors, the menu geometry, the undo expectations, the #a690af7f3e20 skeleton-half closure; DESIGN.md ADR index row.
2. **Vocabulary + registration** — the `demo.morph.new.color` entry (command, batch, `db.create` registration, `db.create.type`, tests); the skeleton predicate and the three rewires; the registry enumeration test asserting four members; menu geometry adjustment if the ADR's number demands it.
3. **Browser verification + doc sync** — driver tests through the delivery path (create in browse; create in select with the mode handoff; undo); wasm rebuild; `browser.md`'s create-tier paragraph; the backlog item update; WORKPLAN row.

**STOP. Human review of phase 1 before phase 2 begins.**

### Phase 2 — the theme constructor (post-approval)

4. **ADR: the theme duplicate** — the duplication semantics, the fallback read, the review surface.
5. **Vocabulary + registration** — the `demo.morph.new.color.theme` entry and tests; the five-row registry enumeration test.
6. **Browser verification + doc sync** — driver tests (duplicate → edit a slot via drop → undo restores); wasm rebuild; `browser.md` + WORKPLAN rows.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus `cargo run -- render-demo` drift: the only changed goldens are the create menu's (if a row count or frame changes) — every other golden byte-identical.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index rows; no concept-map changes expected (the registry and editor precedents exist).
- `docs/browser.md` — the create-tier paragraph (member count, the skeleton predicate, the two new constructors).
- `docs/glossary.mnt` / `docs/demo.mnt` — the constructor entries, the skeleton predicate, the rewires, tests.
- `docs/backlog/a690af7f3e20-create-mount-skeleton.md` — the skeleton half closes at phase 1; the item's remainder (the `ui.view.create` clause) keeps it dormant with its trigger unchanged.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- **Merge-order note**: the `pattern` workstream's create slice consumes the skeleton this workstream promotes; if both are open at merge time, land this one first.

Status: triaged; awaiting sandbox handoff.
