# #c88d6bfabee2 — Source-level id references for pinned entries

- **Kind**: undecided
- **Status**: open
- **Origin**: Triage for the `board-export` workstream; `docs/language.md`; ADR-0050, ADR-0109, ADR-0195, ADR-0196
- **Depends on**: —
- **Blocks**: exporting graphs that reference unnamed entities

## Question

Every source entry pins its identity with `db.id(...)`, but there is no source spelling for referencing an entity by that id. A reference in a value is a 0-item box whose head is the target entity, and box heads resolve through `db.ident` (reserved vocabulary, pending entries, core idents, stored `db.ident` datoms). An entity with no `db.ident` therefore renders through the `<box:id>` placeholder and cannot be cited in source at all; ADR-0109 made that deliberate for anonymous entries ("no source spelling exists for citing a bare uuid as a box head — that is the feature").

The `board-export` workstream requires an ident for every reference target for now and fails loudly when a rendered value would contain `<box:id>`; [ADR-0195](../adr/0195-entry-rendering-and-reference-policy.md) decides that policy for the entry writer `db.entity.entry` (and [ADR-0196](../adr/0196-board-export-walk.md) for `ui.board.export`), refusing with a string naming the owning entity, attr, and offending value, and refusing a board without a `db.ident` the same way. That is enough for a board whose morphs reference named vocabulary and named boards, but not for a runtime-created board or value entity that is referenced by another exported entity (a fresh board named only by `db.id`, a bitmap/sound entity held in a morph value, a button navigating an unnamed board). Since every entry already pins its own identity, a source-level id reference would make anonymous reference graphs expressible without minting names.

Forces bearing on the question:

- **Identity already has a source spelling** — `db.id` on every non-reserved entry. A reference spelling should agree with that model rather than invent a second identity regime.
- **Naming is the alternative** — requiring one ident per reference target keeps source readable and uses today's loader unchanged; a generated-name convention would export arbitrary graphs without changing notation, at the cost of invented names and `db.ident` datoms.
- **Notation vs printer** — ADR-0109's printer disposition kept anonymous-entry forms out of `string.render`; any id-reference spelling must decide whether it is loader notation only or also a value-printer form, and how it interacts with the standing `<box:id>` round-trip exemption (ADR-0030).
- **Loader/validator questions** — resolution order against pending entries, id-collision checks, whether a reference may forward-cite an entry in the same file, and whether an id reference can be written as a box head in every position or only in value/item positions.

Reopen with the first consumer that needs to export or hand-author a reference to an entity that should stay unnamed; the board-export outcome and its failure mode are the concrete baseline.
