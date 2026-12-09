# Workstream: anonymous-entries

Charter (seeded from triage in the primary workspace): anonymous database entries in source — the top-level bare map/set literal

```
{
    db.id("01a23790-0000-7000-8000-0000000000b1")
    repl.entry.session(demo.repl.session.live())
    repl.entry.seq(1)
    repl.entry.kind(repl.entry.input())
    repl.entry.value("x = 1, y = x + 2")
}
```

as a DB-notation entry form alongside the named box: an entity with attrs but no `db.ident`, pinned by its `db.id`, for the seed data that is consumed by query and never named.

## Problem

Every source entry must carry a head ident today: `parse_entries` (`src/validator.rs`) accepts only `Ast::Box { head, items }` at top level, and the loader's pass 1 (`src/glossary.rs`) resolves every head to an id — `db.id` required on non-reserved heads (ADR-0050 decision 5), a `db.ident` datom emitted for every newly named entity. So instance data whose idents nobody consumes is forced to mint names anyway: `docs/demo.mnt` carries the eight `demo.repl.entry.live.N` entries (and similar series) whose idents are referenced nowhere — grep confirms no source, code, or doc consumer; the transcript entries are read back by query over their `repl.entry.*` attrs. The names are syntax-tax: invented, maintained, and never used, exactly the state ADR-0078 called out for glyph entities ("authored seed data may write dotted idents for readability … but anonymous entities with refs are the normal shape") — except there the seed path is engine-side Rust (`faces.rs`), because source syntax cannot express an anonymous entity at all.

**Triage findings on "isn't this already supported somewhere?"** — the memory is real but it is not a notation feature yet, and the WASM shell is not the gap:

- **The syntax already parses.** The user's example is, token for token, a legal top-level map/set literal today — `{ db.id("…") attr(v) … }` lexes and parses as `Ast::Map` with key-only items (the set spelling; maps and sets are one sorted type). It fails one layer up: `parse_entries` rejects any top-level non-Box with "expected a top-level entry box".
- **There is no WASM-specific gap.** All three load paths — the native REPL's `:load`, the cargo drift tests, and the web boot (`src/web.rs` → `runtime::load_glossary_text`) — funnel through the same `load_glossary_into`/`parse_entries`. Once the loader admits the form, the WASM shell gets it for free with a wasm rebuild.
- **What exists today is engine-side only.** Anonymous entities are constructed in code (the `faces.rs` glyph seeding, ADR-0078), and the printer renders unnamed entities through the `<box:id>` placeholder (one of the round-trip contract's three standing exemptions). The `db.entity` view and `db.datom` read unnamed entities fine. Nothing on the source-notation side exists.

## Decisions already made at triage (do not relitigate)

- **The syntax is the top-level bare map/set literal, key-only items only.** Braces are the collection whose items are already bare boxes; each key-only item is one attr datom. `=>` pair items inside an anonymous entry are a load error, not datoms-of-something-else — an entry is a set of attrs, and mixed forms would make the brace's reading ambiguous.
- **`db.id` stays what it is: the reader-consumed pseudo-attr** (ADR-0050 decision 5's posture extended to headless entries — the source is the authoritative record of the id, consumed never stored, forbidden to collide, and the `--mint` fixup pass learns to insert the `db.id("…")` line after the `{`). The idempotence story is unchanged: reload keys on the pinned id and replaces the entity's attrs in one transaction (the ADR-0048 `:load` discipline verbatim); an anonymous entry never mints at load.
- **No `db.ident` datom is emitted.** The entry's items land on a bare id; the entity is referenced by lookup (query over its attrs, VAET reverse-enumeration) and never by name. An anonymous entry that another entry tries to name is unspellable by construction — that is the feature, not a limitation to paper over.
- **One shared loader; no shell work.** The change is parser/validator/loader + mint; the WASM rebuild at the end is hygiene, not a deliverable.
- **Validator rules carry over unchanged in kind:** item heads must resolve (against the same file-set union the loader lints against); `db.doc` stays optional in data files (anonymous entries are instance data — the glossary file keeps named, documented entries; an anonymous entry in the glossary is out of scope for this workstream).
- **The REPL surface is a real fork, and the lean is loader-only in v1.** Top-level `{…}` in REPL input currently evaluates as a map value expression; retyping it as a define would silently change existing REPL semantics. The ADR decides, with the default posture: the anonymous entry is file/`--mint`/`--load` notation, and the REPL keeps `db.transact` for live writes.

## ADR questions (decide in the ADR, don't relitigate the lean)

- **Is `db.id` required or optional on an anonymous entry?** Lean required, with `--mint` assigning ids — the ADR-0050 discipline needs no second id regime, and the alternatives (content-derived v5, mint-v7-at-load) either invent a new derivation rule or break reload idempotence.
- **Clause items inside anonymous entries** (`[params]:: … end`, named clauses): the item compiler is head-agnostic, so allowing them is nearly free and lets a `db.command`-carrying datum be anonymous; v1 could also reject loudly. Lean: allow, since the compile path does not consult the entry head.
- **Printer disposition:** the anonymous-entry form is _loader notation_, not a value notation — an unnamed entity still prints through the `<box:id>` placeholder, and `string.render` grows no entry-form renderer in v1. State this explicitly so the round-trip contract stays clean.
- **`db.schema` on anonymous entries:** an ordinary optional attr (the example carries none); the validator's `db.shape`/schema-conformance machinery is out of scope here (question #17's remainder stands).

## Slices

1. **ADR: anonymous entries** — the notation (top-level bare map/set, key-only items, `db.id` posture), the no-`db.ident` semantics, the idempotence rule, the REPL-fork decision, the clause-item and printer dispositions. DESIGN.md ADR index + open-questions table updated in the same slice.
2. **Parser + validator** — `parse_entries` admits top-level `Ast::Map` entries (a headless `Entry` shape); validator item-head/`db.doc` rules applied to the headless form; doc-example drift tests extended.
3. **Loader** — pass 1 id resolution for headless entries (`db.id` extract, collision and mint rules), pass 2 item compilation shared with the named path; load-summary counters; loader tests (load, reload idempotence, collision, pair-item rejection).
4. **Mint fixup** — `mint_db_ids` inserts the id line after the `{` for headless entries; idempotence and collision tests.
5. **Migration + doc sync** — the demo's never-referenced-by-ident entry series (`demo.repl.entry.live.1..8` first, others only where grep proves no ident consumer); language.md § Glossary entry format (or a sibling section), database.md's loader paragraph; WORKPLAN row; wasm rebuild + smoke.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index line and the concept-map/table rows the ADR touches.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/language.md` and `docs/database.md` — the entry-format and loader prose.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.
