# #a690af7f3e20 — Create-and-mount skeleton and the view constructor clause

- **Kind**: decided, dormant
- **Status**: skeleton half closed by ADR-0218 (`demo.create.mount`); the `ui.view.create` clause half stays dormant, reopen on a value-derived create default
- **Origin**: `docs/browser.md`; ADR-0180, ADR-0181
- **Depends on**: —
- **Blocks**: —

## Question

The standard `ui.morph.create` writer (ADR-0180) absorbed the five required asserts, the selection, the mode handoff, and the param writes; the three constructors now apply its batch. The cascade arithmetic (`origin + 12 + 20·n`, the family count) stays demo-level by design, so a **fourth constructor copy** is the trigger for a demo-level shared predicate.

The view's own constructor clause, `ui.view.create(out, morph, value, params)::`, stays deferred with its postures pinned (ADR-0181): `out` is an assert-only list of `attr(value)` items; it supplies only the undeclarable subset; the resolution ladder is caller params → clause → declared constant → absent; and every emitted attr must be declared via `ui.view.param` on that view. It reopens when a view needs a default **computed from the morph at creation** (its value, parent, or screen) — no view has one today, since every current default is a constant declaration or a render-time fallback. `ui.view.init` is not minted.

## Closure note (2026-12-16, pattern workstream)

The fourth-constructor trigger fired with the pattern form flow. `demo.create.mount(batch, new, value, view, screen, params, family)` now owns the family cascade arithmetic and the `ui.morph.create` application; `demo.morph.new.value`, `demo.morph.new.entity`, `demo.morph.new.bitmap.open`, and `demo.morph.new.pattern.open` all apply it (ADR-0218). The skeleton half closes; the `ui.view.create` clause half remains deferred with its trigger unchanged.
