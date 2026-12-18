# #a690af7f3e20 — Create-and-mount skeleton and the view constructor clause

- **Kind**: decided, dormant
- **Status**: the create-and-mount skeleton half is closed — `demo.create.mount` is shared by all nine constructors (ADR-0218, ADR-0213, ADR-0214, ADR-0221, ADR-0224, ADR-0232); the `ui.view.create` clause half stays dormant, reopening on a value-derived create default
- **Origin**: `docs/browser.md`; ADR-0180, ADR-0181, ADR-0213, ADR-0214, ADR-0218
- **Depends on**: —
- **Blocks**: —

## Question

The standard `ui.morph.create` writer (ADR-0180) absorbed the five required asserts, the selection, the mode handoff, and the param writes, leaving the cascade arithmetic (`origin + 12 + 20·n`, the family count) and the writer wiring duplicated in each constructor. A **fourth constructor copy** was the recorded trigger for a demo-level shared predicate. The trigger fired in both the pattern and color-create workstreams; the merged skeleton is `demo.create.mount(batch, new, value, view, screen, params, family)` (ADR-0218, with ADR-0213/ADR-0214's color and theme constructors applying it): every constructor — `demo.morph.new.value`, `.entity`, `.bitmap.open`, `.pattern.open`, `.color`, and `.color.theme` — supplies only its value, view, params, and family roster. The skeleton half of this item is closed.

The view's own constructor clause, `ui.view.create(out, morph, value, params)::`, stays deferred with its postures pinned (ADR-0181): `out` is an assert-only list of `attr(value)` items; it supplies only the undeclarable subset; the resolution ladder is caller params → clause → declared constant → absent; and every emitted attr must be declared via `ui.view.param` on that view. It reopens when a view needs a default **computed from the morph at creation** (its value, parent, or screen) — no view has one today, since every current default is a constant declaration or a render-time fallback, and the theme duplicate's context-derived slots are command-batch work rather than a view param default (ADR-0214). `ui.view.init` is not minted.

## Closure note (2026-12-16)

The fourth-constructor trigger fired with the pattern form flow. `demo.create.mount(batch, new, value, view, screen, params, family)` now owns the family cascade arithmetic and the `ui.morph.create` application; `demo.morph.new.value`, `demo.morph.new.entity`, `demo.morph.new.bitmap.open`, and `demo.morph.new.pattern.open` all apply it (ADR-0218), and the color-create workstream's `demo.morph.new.color` and `demo.morph.new.color.theme` apply it too (ADR-0213, ADR-0214); the REPL session constructor `demo.morph.new.repl.session` applies it as well (ADR-0221), and the match-3 constructor `demo.morph.new.match3` applies it too (ADR-0224), and the clock constructor `demo.morph.new.clock` as well (ADR-0232). The skeleton half closes; the `ui.view.create` clause half remains deferred with its trigger unchanged.
