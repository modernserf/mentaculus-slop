# ADR-0078: Faces as database content — the `ui.font` schemas, style referencing the instance, and the derived face table

- **Status**: Accepted
- **Date**: 2026-12-05

## Context

Faces are the last harness resources that live outside the database. ADR-0056 compiled them at build time from checked-in Bits'n'Picas sources into the binary — the right call while a face was opaque build output — but it left `ui.style.font_face` as a bare string naming "whatever the harness publishes", with the naming scheme explicitly undecided, and ADR-0056's own follow-ups anticipated the pressure: a second display size was "the set, not the model, growing", and `font_style` flags (#23) had no face to ride. Meanwhile ADR-0075 landed the general machinery faces want: `bitmap` as a queryable, editable, theme-resolved-at-draw-time pixel value with a resource path that re-uploads in place on content change. A bitmap font is bitmaps (glyphs) plus proportions (metrics) — both are ordinary data, and both now have a home.

The forces:

- **Font editing wants to be the pixel editor's problem, not a build step.** Drawing a glyph is exactly what the ADR-0075 editor does; adjusting an advance is a metadata edit of the kind every other entity supports. The Bits'n'Picas → `.kbitx` → `build.rs` loop makes font work a compile-restart cycle in a system whose whole point is editing live state through the log.
- **Style should reference data, not names.** `ui.style.font_face("body")` is the one remaining string-typed reference in the style vocabulary; every sibling (`ui.rect.style`, `ui.text.style` consumers, `ui.fill_pattern`) is a ref. ADR-0056's unknown-name→headline fallback was a determinism patch for string resolution, not a design.
- **The renderer cannot read the database per glyph.** Every render batch re-measures wrapped text (`string.render.pretty`, the doc view, the wrap rule) and re-paints runs; a per-character `db.datom` walk on that path is the exact cost the published-metrics design exists to avoid. Whatever the storage shape, the hot path needs a derived table.
- **The wire already carries the answer.** Resources upload by entity id and refresh in place on content change (the reconciler's keying: an op's identity is the entity it references) — glyph bitmaps ride that path for free if they are bitmaps.

## Decision

**Face data moves into the database as three schemas; the bundled faces boot-seed; rendering reads a derived face table, never the datoms.**

### 1. Three schemas: family, instance, character

A **family** (`ui.font()`) groups the drawn cuts of one typeface — the Bits'n'Picas concept. An **instance** (`ui.font.instance()`) is the metrics-bearing unit — ADR-0056's "face": one size/style cut with the face-level metrics `ui.font.instance.ascent`, `descent`, `line_gap`, `cap_height`, `x_height`, and `blank_advance` (the no-glyph advance; the space glyph's advance is its instance). The ADR-0056 zoom rule keys off exactly `ascent + descent + line_gap` of the instance. A **character** (`ui.font.character()`) is one glyph: `ui.font.character.codepoint` (int), `width` (the per-glyph advance), `offset` (a `[int, int]` pair — left bearing and bitmap-top-above-baseline, the ADR-0056 per-glyph metric triple with the baseline offset now stored rather than implicit) — and it **extends `bitmap()`** via `db.schema.extends`, inheriting `bitmap.size`, `bitmap.encoding` (glyphs are `bitmap.encoding.mono1()` — 1-bit-first, theme-resolved at draw, ADR-0075's stance), and `bitmap.data` in the pinned packing. The whole ADR-0075 pipeline applies to glyphs unchanged: `bitmap.get`/`set`/`put`, `bitmap.view`, the paint-through-the-log command shape, the render-tolerant malformed-data posture.

```
some.font(
    db.schema(ui.font())
)
some.font.small(
    db.schema(ui.font.instance())
    ui.font(some.font())
    ui.font.instance.ascent(12)
    ui.font.instance.descent(3)
    ui.font.instance.line_gap(1)
    ui.font.instance.cap_height(9)
    ui.font.instance.x_height(6)
    ui.font.instance.blank_advance(7)
)
some.font.small.a(
    db.schema(ui.font.character())
    ui.font.instance(some.font.small())
    ui.font.character.codepoint(97)
    ui.font.character.width(7)
    ui.font.character.offset([1, 11])
    bitmap.size([6, 10])
    bitmap.encoding(bitmap.encoding.mono1())
    bitmap.data($...)
)
```

**Style references the instance, not the family**: `ui.style.font_face` retargets from `string()` to `ui.font.instance()` (cardinality one, unchanged). The instance is what has metrics — the zoom rule, `measure`, and paint all read it — so the family-as-target shape would leave something else picking the cut and compose `font_size` with the wrong object. The family exists for grouping: the specimen view enumerates a family's instances, and `ui.font.default(instance)` (optional, one per family) gives "set the family, get the canonical cut" convenience where wanted. In a bitmap-font world each cut is hand-drawn anyway; instance-per-cut is inherent, not duplication to engineer away.

**Glyph entities carry no idents.** Lookup is (instance, codepoint); nothing names a glyph. Authored seed data may write dotted idents for readability (as above), but the vocabulary never requires them — anonymous entities with refs are the normal shape, and thousands of glyph ident records are datom volume without a consumer.

### 2. The bundled faces boot-seed; ADR-0056's "no runtime font loading" is amended, not replaced

Headline, body, and harness compile at build time from their checked-in `.kbitx` sources exactly as ADR-0056 decided — the authoring format and the compile step survive intact — but the compiled faces **seed into the database at boot** (the `seed_demo` posture; boot transactions carry no command, the genesis exemption): one instance entity per face plus one character entity per glyph, ids stable via the `db.id` pseudo-attr so re-seeding is a no-op under ADR-0058's seed-once discipline. The harness face (the metric-trivial 8×8 cell the contract fixtures ride) seeds too — the goldens keep pinning the same bytes. What changes is the reading: there is no parallel engine-side face registry, and `ui.style.font_face` resolves one way, through refs. The cost is seed-transaction size (glyph bytes), the same log-growth story ADR-0075 accepted for bitmaps generally. User-authored faces join the same way — drawn in the app's own editor, or loaded, as ordinary entities on any branch.

### 3. Rendering reads derived data: the engine-side face table and the resource path

The log is the source of record; rendering never reads glyph datoms. Two caches, one invalidation rule (a transaction touching any entity under the instance's subtree — instance attrs, characters, their bitmaps):

- **The face table (layout half, engine-side).** The machine maintains a per-instance table — summary metrics plus the codepoint→(advance, offset, bitmap-ref) map — built lazily on first reference, invalidated per transaction by the same trigger the reconciler's resource-refresh uses. In-language measurement (`font.measure`-style vocabulary) reads the table; the wrap rule and `string.render.pretty` consume it. This is ADR-0056's published metrics with the table's source moved from build-time compile to DB read. The base-char combining-sequence rule carries over unchanged (a cluster takes its base char's glyph; a missing glyph advances the instance's `blank_advance` and paints no ink).
- **The resource path (paint half, browser-side).** Because characters are bitmaps, no bespoke face wire format exists: the instance summary and advance table upload as one resource keyed by the instance id; each glyph's bytes upload as an ordinary bitmap resource keyed by its character entity id. First emission referencing a face triggers the load; new windows catch up by replay (`log()`). Editing one glyph costs one glyph re-upload — the reconciler's per-entity keying already gives the granularity a face-wide reload would lack.

No DB-resident packed-cache entity (the bytecode-cache shape applied literally): fonts need no cross-host content-addressing, and engine-side table + resource-side uploads under one invalidation trigger stay coherent by construction. The cache entity joins only if a consumer appears that reads faces without going through the engine or the reconciler. Glyph lookup is the compound (instance, codepoint) — not AVET's single-attr shape; the in-language lookup vocabulary (`font.glyph(out, instance, codepoint)`) rides the face table, which the paint path reads anyway.

### 4. Resolution and failure

Omitted `ui.style.font_face` resolves to the app face's instance (headline's, per ADR-0056's stance). A **dangling ref** — an instance id with no entity, or an instance whose subtree was retracted — is a **render failure under the per-morph failure containment**, not a silent fallback: string-era unknown-name→headline papered over unresolvable names, and a ref can be checked, so layout determinism now rests on requiredness and containment instead of a fallback that would silently re-face text. Unknown codepoints are not failures — they advance `blank_advance` and paint nothing, per ADR-0056's blank rule.

### 5. Views and gestures

The vocabulary lands with its views (the standard-view posture throughout):

- **The specimen view** (`ui.font.view`) renders a family's instances laying sample strings through the measurement vocabulary — "sphinx of black quartz" per instance, the face's own self-presentation. _(Amended 2026-12-07, the font-gallery workstream: the sample is the full pangram — uppercase, digits, punctuation — wrapped through `ui.doc.view`'s body-style parameter (ADR-0091) at the face's native 1×; the style picked prefers a referencing style at the instance's native zoom over the first referencing style outright, so a 2× heading style naming the instance no longer sets the specimen at double size. The living spec is the glossary `db.doc`s and `docs/browser.md`.)_
- **The character table** (`ui.font.instance.view`) lists an instance's characters — a glyph-aware `db.entity.view` shape: one row per character in codepoint order, a swatch rendering each glyph (the drawn-swatch precedent, `ui.doc.style.marker`) beside advance and offset.
- **The character editor** is `bitmap.view`'s editor machinery plus margin carets: drag carets adjust `offset` and `width`, each commit a typed command — `ui.font.character.set.offset` / `ui.font.character.set.width`, subject-open, guarded retract/assert pairs (the `ui.morph.resize` per-attr-guard lesson), snapped to whole pixels, no-op-suppressed. Drawing pixels rides the ADR-0075 paint commands unchanged; glyphs are small enough that whole-`bitmap.data` rewrite per stroke is nothing.

## Consequences

Implementation is a WORKPLAN row alongside the 7.7 polish: the glossary entries (the three schemas plus attrs, `ui.font.default`, the lookup and measurement vocabulary, the three views, the set commands), `ui.style.font_face`'s retarget and the style-entity migrations (the glossary instances, demo styles, `ui.doc.style.*`), the boot-seed path over the compiled faces, the face table in the machine, the resource uploads through emit/reconcile/wire, and the views. The bundled faces' `.kbitx` sources and `build.rs` compile are untouched — ADR-0056's authoring loop stands.

**Easier:** font editing is live state — draw a glyph in the app's own editor, adjust an advance with a caret drag, both committed through the ordinary command flow with the log as audit trail; faces branch and merge like every other entity (a font experiment is a branch, ADR-0008); `ui.style.font_face` joins the ref-typed style vocabulary and the string-era fallback retires; the specimen view makes the face set self-documenting.

**Harder:** boot carries the glyph bytes (seed transaction size; the retention story owns growth); the face table is new derived state the machine must invalidate correctly — a missed trigger shows stale advances, and the invalidation test suite owes the same discipline as the reconciler's; the goldens re-bless as the resource path replaces direct binary face access (byte-identical render is the acceptance criterion, not a goal); the harness face's contract fixtures must keep meaning what they meant, which pins its seeded bytes to the compiled cell exactly.

**Follow-up work:** `font_style` flags (#23) now have a data shape to ride — a face variant is another instance in the family — but no face ships bold/italic yet, and whether style flags select instances or synthesize remains #23's; outline (TTF-class) faces, if ever wanted, would be a second character kind sharing the schema, not a fork of it; PNG import/export per ADR-0075's codec family applies to glyph bitmaps as-is; ADR-0056's build-time-compile decision is recorded as amended by this ADR's decision 2 (the compile survives; the binary residency does not).

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
