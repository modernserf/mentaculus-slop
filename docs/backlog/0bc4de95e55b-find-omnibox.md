# #0bc4de95e55b — The find seat's omnibox: enumerate and create from existing values

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0148, ADR-0149 (find's reserved seat and its follow-up); ADR-0290/0291 (the inspector navigator and its morph-picker roster)
- **Depends on**: —
- **Blocks**: —

## Task

The inspector's find button is a reserved seat — captureless-disabled since ADR-0148/0149, waiting for the omnibox-style search over **existing values**: the enumeration the demo has no surface for today (every create path mints fresh; nothing lists what already exists). The work: a value roster (entities and stored values, searchable by ident/label/rendered form), the find seat's dispatch mounting it, and the pick semantics — ADR-0149's framing says "creating a morph of an existing value", so a pick mounts a fresh presentation (the constructor registry's mount skeleton) rather than editing in place.

The abandoned `cell-gestures` first pass planned a v1 named-entity roster and find dispatch, but neither landed; its hash (#d384d594a0c4) was closed when `inspector-nav` landed. `inspector-nav` shipped the **morph** picker over the selectable closure (ADR-0291) and the value cell's morph-selection click (ADR-0290) — neither is a value roster, and the find seat is still captureless-disabled. This item therefore owns the whole omnibox surface, not just search polish on a landed roster. The picker config/mount/pick shape is the precedent; roster derivation stays an open design point — a query over `db.datom`/`ui.morph.value` reads, with the `ui.screen.history` lesson (ADR-0068's amendment) as the cost warning against any per-render full scan.
