# ADR-0058: The demo as source — `docs/demo.mnt`, seed-once, and the attr manifest

- **Status**: Accepted
- **Date**: 2026-11-30

## Context

The demo content split two ways. The renderer's golden screenshots rode glossary entries — `demo.scene` and `demo.doc.scene`, hardcoded element-tree clauses — while the app demo (the screen, the three boards, their morphs) was `seed_demo` in `src/runtime.rs`: ~350 lines of Rust value construction asserting datoms about fresh `now_v7()` entities, one stamped transaction per boot. The `demo.*` namespace itself was split between the two: `demo.theme.classic` and the style tokens were glossary data, `demo.board` and `demo.editor` and `demo.card` were runtime-seeded entities, and the names overlapped — the seeded card morph claimed the `db.ident` string `demo.card`, which the glossary's _view_ entry already owned, resolved by first-match luck.

The costs were concrete. The seed's documents were Rust strings — a wrong shape (`text.code` with its slot wrapped in a list, where `text.code`'s own `db.shape([string()])` demands a bare string) shipped silently, surfacing only as per-morph render containment: the text board's showcase never painted and no test looked. Fresh ids per boot meant the demo's entities had no stable identity in logs, tests, or tooling, and every boot re-seeded, so the boards were not editable content — any edit was overwritten by the next run's transaction. The glossary — the language's defining document, drift-tested, rendered as HTML — carried application data alongside vocabulary.

The forward force: the system's own story is that mutable state, including source and content, lives in the database as reviewed data. The demo is the first content the project ships; defining it beside the vocabulary, in DB notation, is the posture the storage engine ([ADR-0050](0050-storage-engine.md)'s `db.id` in source) and the code-in-DB landing ([ADR-0048](0048-code-in-db-landing.md)) already set up. The lifecycle question decides how source relates to stored sessions: vocabulary has a re-land precedence (the freshness probe re-lands the bundled glossary over stale logs), but the boards are _content the user may have edited_ — re-landing would clobber.

Forces bearing on it:

- **Vocabulary and data are different documents.** The glossary is the language's exemplar: every entry documented, drift-tested, rendered. Sixteen instances of pixel coordinates and prose are content, not vocabulary.
- **Load order is a hard constraint**: the loader resolves each file's idents at its own transaction (pass 2), so a glossary entry cannot reference a name defined in a file that loads later. Demo entries reference vocabulary (`ui.section`, `text.*`, the morph schema) in one direction only.
- **Stored sessions persist** ([ADR-0051](0051-deployment-browser-hosted-core.md)'s OPFS/IndexedDB logs): whatever the lifecycle is, it must not fork them shut at boot.
- **Painter's order is entity-id order** (the driver sorts each parent's morphs ascending), so the seed's creation order was load-bearing for stacking.

## Decision

1. **The demo is one data file: `docs/demo.mnt`.** The entire `demo.*` namespace moves — design tokens, views, extra-data attrs, golden carriers, and now the screen, boards, and morphs as entries with stable minted `db.id`s. Entries require no `db.doc` (the validator's data mode: every other rule — item heads resolve, doc and shape well-formedness, arity distinctness — stands, checked against the union with the glossary). The glossary keeps zero demo entities: vocabulary stays, demo data seeds. A glossary→demo reference is unresolvable at load, so the namespace had to move as one block — the data-first, views-later split considered first was unworkable.

2. **The demo file is seed-once.** The probe — does a demo ident resolve? — skips when the session already carries the demo (a previous boot's demo-file frames, or an older log's glossary frames; either way the content stands). The source never clobbers stored demo state: the boards are editable, and a hard reset re-seeds. `force` (the dev-mode edit-and-keep-state loop) re-lands. The one fork the posture cannot absorb — a log whose demo idents point at entities disagreeing with the file's pinned ids — refuses the load; the boot continues without it, loudly (hard reset to re-seed). The seed transaction is gone: the demo load's commits are a fresh log's first user frames.

3. **The screenshot manifest is an attr, not a predicate.** `test.screenshot(path)` rides on the carrier; the runner scans the datoms. Carriers are demo morphs rendered in isolation — the view invocation's tree (the same `invoke_view` path the driver assembles) wrapped in a root section at `ui.morph.size`, positioned at the origin, themed from the parent board: the frameless frame content. The old manifest predicate — clauses referencing carrier entities, solved through dispatch — went, along with its cross-file ordering constraint: the golden paths now live on the rendered entities themselves.

4. **One demo, in context and in isolation.** The hardcoded golden scenes retired; the goldens render board morphs — the graphics board's gallery (the primitives: card, rule, pattern swatch, gradient image, rounded rect, outset line) for `demo.bmp`, the text board's showcase (heading, markup runs, items, links) for `doc.bmp`. Every demo entity is board content, experienceable on the boards and screenshot-tested alone.

5. **Painter's order stays entity-id order, and the mint preserves file order.** One `mint` pass assigns ascending UUIDv7s, so entry order in the file is stacking order; the seed's z-order is reproduced by construction. Entity-id order is an implementation convenience, not a design — the layering model is question #37's to settle.

## Consequences

- `seed_demo` is deleted; boots are deterministic; the boot sequence on every platform is glossary → demo load → render, and a stored log replays with its own demo content untouched. Logs from before the split carry the old fresh-id entities and simply never load the new file — their content stands until a hard reset.
- The seed's content is validated at load: a typo'd box head or undefined ident fails the boot loudly instead of rendering as containment. The check runs in CI through `lint_demo` and the demo entries' own `test()` attrs.
- The ident collisions are gone: the card morph is `demo.morph.text.card` (the view keeps `demo.card`), the chrome morph is `demo.morph.chrome`, and instance names follow `demo.morph.<board>.<role>`.
- Structure changes to the demo (a new board, renamed morphs) do not reach existing sessions — they keep their old boards until reset. That is accepted for the demo phase; real user-content evolution is the retention/GC future (question #7), not this file's.
- Entity-id stacking is a mint-order convention, not a design: the layering model (CSS `z-index` and beyond) is question #37's to settle.
- The demo entries are reviewed like code — the diff of a board change reads as data, the first concrete step toward content authored _in_ the system rather than beside it.
