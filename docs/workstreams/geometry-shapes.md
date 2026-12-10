# Workstream: geometry-shapes

Charter (seeded from triage in the primary workspace): consolidate the geometry vocabulary in one ADR — retire the unused `rect` value family, merge the display-protocol geometry values (`ui.position`/`ui.size`) into the core `point`/`size` values, and pun `bitmap.size` as attr + shape — recording the partial #46 amendment and the doc-only reading of `db.attr.type` the pun rides on.

## Problem

Three overlapping debts in the geometry vocabulary (stdlib.md § Geometry, the #46 landing), found while surveying what the shapes are actually used for:

**`rect` is dead vocabulary.** The value (`db.shape([point(), size()])`) and all four ops (`rect.contains.point`, `rect.contains.rect`, `rect.intersect`, `rect.union`) appear at zero call sites — only in their own glossary entries and the tests pinning them. Morphs and `ui.rect` both define origin and size independently; nothing composes a rect value. The "add on concrete need" convention applied honestly says retire it.

**The `point`/`size` vs `ui.position`/`ui.size` split buys nothing.** All four are plain box values with the identical `db.shape([float(), float()])` — the protocol values are not entities, despite stdlib.md's "ui.* entities belong to the display protocol" framing. The orientation is pinned identical (top-left, y-down — conversion "never flips axes", the docs' own words), so there is no unit distinction to preserve either. The split manufactures work: a frame-edge conversion the machinery performs internally (`ui.position.of`/`ui.size.of`, never called from language code), and a live inconsistency — `ui.morph.size` already declares `db.attr.type(size())` (the core entity) while `ui.section.size` declares `db.attr.type(ui.size())`. Same shape, two spellings, chosen per attr.

**`bitmap.size` is a bare list.** The pixel dimensions of a bitmap travel as `[int(), int()]` — no self-describing value form — even though the attr-pun mechanism exists (`bitmap.encoding`, the `repl.entry.kind` precedent) and the conformity walker already supports the schema-ref spelling with no matching-rule change: `type.check.schema`'s membership walk has an identity base case, so the box value `bitmap.size(3, 2)` matches the type expression `bitmap.size()` by the head itself plus the head's `db.shape`.

## Decisions already made at triage (do not relitigate)

- **Core `point`/`size` win; no new namespace.** `ui.position`, `ui.size`, `ui.position.of`, `ui.size.of` retire. All stored values, event payloads (`ui.event.click(point(...))`, `ui.event.resized(point(...), size(...))`, …), and section props spell `point()`/`size()`. A `vector.*` namespace was proposed and rejected: "vector" collides with the list mental model, position is not a displacement, and two 2-tuple types do not warrant a namespace beside `list`/`map`/`bytes` living bare.
- **Floats throughout.** `int()` was a triage-sketch typo; subpixel rendering is pinned in `ui.position`'s own doc.
- **`rect` retires wholesale** — the value and the four ops. Not decided against forever: the ops rejoin when hit-testing/clipping composes rects. `ui.rect` (the render primitive) is untouched — it never referenced the `rect` value type.
- **`bitmap.size` is punned attr + shape**: the attr entity gains `db.shape([int(), int()])`, making `bitmap.size(3, 2)` a box value and `bitmap.size()` a type expression; `pattern.size` retargets `db.attr.type(bitmap.size())`. The layering is by fundamentality, not history: bitmap is the general pixel-grid value, pattern the 1-bit special case (ADR-0075's own "one convention for every pixel-grid value" framing) — the same direction `ui.image.image` retargeted to `bitmap()`. ADR-0075's "the `pattern.size` precedent" phrasing gets refreshed when touched.
- **The pun is doc-only.** `db.attr.type` is documentation, not a transaction gate — machine.rs ("strict conformance is `type.check`'s") and validator.rs ("full structural shape conformance is the follow-up") both say so. Write sites are conventioned to `bitmap.size(w, h)`; glossary `test()` attrs pin conformance via `type.check`. The deferred attr-type enforcement pass is explicitly **not** in scope and is not driven by this workstream.
- **No matching-rule change.** The identity base case covers the pun; database.md's matching-rules prose may need one clarifying sentence about the self-referential spelling, decided in the ADR.

## ADR questions (decide in the ADR, don't relitigate the lean)

- **The #46 amendment shape**: the row is resolved; the ADR records the partial amendment (the rect portion reopened, the `*.of` conversions superseded by the merge) and how DESIGN.md's row and stdlib.md § Geometry are updated.
- **Type-position status of `point`/`size` after the merge**: every geometry `db.attr.type` then names the core values; whether `point`/`size` need `db.type` membership (the validator's `TYPE_CAPABLE` list) or ride the same doc-only status `bitmap.encoding` has.
- **Migration inventory**: the retarget sites — `runtime.rs` (`Ids`, the geometry helpers, event payload constructors), `emit.rs`/`reconcile.rs` (`ui.section.size` values), `doc_tests.rs`, the glossary entries and their `test()` attrs — and whether golden manifests re-bless (expected: not; a value's spelling is not a render change — verify, don't assume).
- **`pattern.size`'s entry after the retarget**: how much doc it keeps vs cross-references `bitmap.size`; survey whether any other `[int(), int()]`-typed attrs should retarget now or stay until need.
- **The merged entries' docs**: the "distinct from ui.position; ui.position.of converts" paragraphs retire; the two-unit story collapses into one — floats, top-left origin, y-down, logical pixels where the display protocol meets them. What the merged `point`/`size` docs claim.

## Slices

1. **ADR: the geometry shape cleanup** — the three decisions, the #46 amendment record, the doc-only pun reading, the migration inventory, the type-position ruling; DESIGN.md's ADR index updated in the same slice.
2. **Merge geometry** — `ui.position`/`ui.size`/`ui.position.of`/`ui.size.of` retired; event payloads, section props, machinery helpers, glossary entries, and the geometry docs retargeted to `point()`/`size()`.
3. **Drop `rect`** — the value and its four ops retired, stdlib.md § Geometry rewritten.
4. **The `bitmap.size` pun** — `db.shape` added to the attr, `pattern.size` retargeted, write sites spelled `bitmap.size(w, h)`, `type.check` tests pinning the pun.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index line, the glossary's `point`/`size`/`rect` summary lines, the #46 row amendment.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/stdlib.md` — the Geometry section rewritten around the merged vocabulary.
- `docs/browser.md` — the ADR-0054 sentence about stored geometry converted at the frame.
- `docs/database.md` — the matching-rules sentence, if the ADR decides one.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or other workstreams' charters.

Status: merged into main on 2026-12-10.
