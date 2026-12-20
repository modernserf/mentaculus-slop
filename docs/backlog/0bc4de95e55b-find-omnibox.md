# #0bc4de95e55b — The find seat's omnibox: enumerate and create from existing values

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0148, ADR-0149 (find's reserved seat and its follow-up); #d384d594a0c4 (the value cell's click needs this roster)
- **Depends on**: —
- **Blocks**: —

## Task

The inspector's find button is a reserved seat — captureless-disabled since ADR-0148/0149, waiting for the omnibox-style search over **existing values**: the enumeration the demo has no surface for today (every create path mints fresh; nothing lists what already exists). The work: a value roster (entities and stored values, searchable by ident/label/rendered form), the find seat's dispatch mounting it, and the pick semantics — ADR-0149's framing says "creating a morph of an existing value", so a pick mounts a fresh presentation (the constructor registry's mount skeleton) rather than editing in place. The cell-gestures workstream (#d384d594a0c4) lands the v1 roster (named entities, capped) and the find seat's flat-roster dispatch; what remains here is the search experience and any broader enumeration (raw literals, presented `ui.morph.value` datoms) beyond the named-entity roster. Roster derivation is an open design point — a query over `db.datom`/`ui.morph.value` reads, with the `ui.screen.history` lesson (ADR-0068's amendment) as the cost warning against any per-render full scan.
