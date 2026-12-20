# #30e845d3b2a4 — A shared parent container schema family via db.schema.extends

- **Kind**: decided, dormant
- **Status**: dormant — reopen when a second "any-parent" consumer appears (confirmed dormant at the tear-off-landing landing, ADR-0277: the spawn slot spells the inline union; no second consumer exists)
- **Origin**: the tear-off-landing triage (2026-12); `docs/workstreams/tear-off-landing.md`; ADR-0003 (type expressions), database.md "Types"
- **Depends on**: —
- **Blocks**: —

## Decision

Parent-carrying slots keep spelling the closed union `union(ui.board(), ui.screen(), ui.morph())` — `ui.morph.parent`'s own declared type — rather than a container schema. The considered alternative: mint `ui.parent()` and point `db.schema.extends` at it from `ui.board()`, `ui.screen()`, and `ui.morph()`, so concrete boards, screens, and morphs become transitively members and one schema name types every "any parent" slot. Rejected for now: an extends edge is global schema-graph state — receiver-head matching (ADR-0034 walks it), every `type.check` call site, and the requiredness/conflict scans all traverse it — so it is the wrong price for one slot's widening (the tear-off workstream's `ui.morph.spawn` slot), and it forks the vocabulary's existing name for the set. The union is slot-local and precedented (ADR-0180's create widened to it first).

## What reopens this

The container family earns its keep when the set wants to be **open** rather than closed: user-declared container families joining at runtime (a user schema extending `ui.parent()` would make its members spawn/drop targets without a vocabulary edit), or a second/third vocabulary surface wanting "any parent" as a first-class family (re-pointing `ui.morph.parent`'s attr type at it is the natural first). The tradeoffs above are the record; nothing engine-side exists to build until then.
