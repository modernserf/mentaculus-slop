# #573a7441c849 — Test fixture remainder: remaining inline setups and niche worlds

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/testing.md`; ADR-0296
- **Depends on**: —
- **Blocks**: —

## Task

ADR-0296's migration landed the shared fixture vocabulary and migrated the repeated worlds across the stdlib and demo suites. Deliberately deferred remainder, to be migrated only if the repetition grows or a fixture becomes clearly cleaner:

- `mnt/demo.mnt` still keeps some multi-entity fixture setups inline: editable-table tests whose subject plus table-morph setup is split across two transactions with extra morph attributes (`ui.morph.size`), slideshow tests with non-default cursor/deck-shape combinations beyond the three wrapped arities, and match-3 tests whose game block also carries an animation or non-default morph geometry.
- Gallery style specimens (`demo.gallery.style.twin`, `.radii`), animation views, and the palette pair remain inline as one/two-use cases (ADR-0118).
- Niche stdlib setups that are single-use or carry malformed/intentional values stay inline (for example non-square pattern fixtures and `db.tx.history.view` setups with behavior-specific extra writes).

No behavior, assertions, or constructors were deferred; this item is vocabulary consolidation only.
