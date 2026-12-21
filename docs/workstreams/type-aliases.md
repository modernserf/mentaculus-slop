# Workstream: type-aliases

Charter (seeded from triage in the primary workspace): add named type aliases to the closed type-expression grammar so a repeated compound expression — starting with structured text's `list.of(union(string(), text.inline()))` — can be defined once as data and referenced wherever a type expression is accepted.

## Problem

Type expressions are declarative data drawn from a closed grammar ([ADR-0003](../adr/0003-type-expressions.md), [database.md](../database.md) § Types): primitives, `value()`, schema refs, `box()`, fixed-length lists, `list.of`, `map.of`, `union`, `predicate()`, and type variables. There is no construct for naming an arbitrary compound expression.

The structured-text family repeats `list.of(union(string(), text.inline()))` in six `db.shape` declarations in `mnt/stdlib/core.mnt` (`text.para`, `text.heading`, `text.em`, `text.strong`, `text.link`'s label, and `text.items` nested inside another `list.of`), with the same shapes copied into the validator fixture in `src/validator.rs` and described in `docs/stdlib.md` / the ADR-0035/0036 prose. Every new inline-content-carrying case will repeat it again.

Existing schema refs do not solve this. A schema ref like `text.inline()` matches by `db.schema` / `db.schema.extends` membership (schema-as-enum) plus the member head's `db.shape`; it cannot stand for an arbitrary compound expression. `string` values are primitive `ValueData::String` values, not boxes, and schema-ref conformance requires a box head; `list` is variadic and has no encodable `db.shape`, so a schema ref cannot express "a list whose elements are strings or inline cases."

The grammar is implemented in two places that must stay in lockstep: the in-language walker `type.check` / `type.check.expr` in `mnt/stdlib/core.mnt`, and the native write-path mirror `Db::value_conforms` / `schema_ref_conforms` in `src/db.rs` (ADR-0295 enforces declared `db.attr.type` on writes). The static validator in `src/validator.rs` polices `db.type` membership and every ref used in type position (`db.attr.type`, `db.shape`, `ui.view.of`, `db.create.type`). A type alias has to be understood by all three, and any alias definition has to be validated rather than silently trusted.

## Decisions already made at triage (do not relitigate)

- **Named aliases are a general type-expression mechanism**, not a text-only special case. An alias names an arbitrary type expression as data in the database; it is not a new value kind, not a schema-as-enum membership edge, and not a source-level macro or textual substitution.
- **Alias resolution is transparent.** Checking a value against an alias is checking it against the alias's target expression, including when the target is a compound expression (`list.of`, `union`, fixed-length lists, maps, schema refs, primitives, or another alias). Type-position uses — `db.attr.type`, `db.shape`, `ui.view.of`, `db.create.type`, `type.check`, and future predicate signatures — treat an alias as the expression it names.
- **Aliases are data in `db.type`.** An alias definition lives in the glossary/stdlib alongside other type entities and is loaded/transacted like the rest of the vocabulary. Resolution reads the current database basis, not the source text.
- **Reuse the existing type-expression surface.** Alias references are spelled as ordinary `name()` refs in type position; no parser, formatter, lint, or new value-constructor syntax change is in scope. The exact entity/attr encoding is an ADR decision, but the grammar stays a closed data grammar plus named alias refs.
- **Aliases are non-parameterized in v1.** Parameterized type constructors already exist as schema refs with positional `db.shape` (`ll(t)`); parameterized aliases are deferred unless the ADR records a concrete need.
- **One semantics across every reader.** The in-language `type.check` walker, the native `value_conforms` write-path mirror, and the static validator must agree on alias dereferencing. Aliases may chain; cycles and malformed definitions fail safely (validator rejection and a guarded runtime path, never an infinite walk), and the ADR pins the exact policy.
- **The structured-text expression migrates to a stdlib alias.** The alias is defined once, the six `text.*` shapes and the validator fixture use it, and conformance behavior, stored values, and screenshot goldens remain unchanged. Historical ADR records are not rewritten; any amendment is append-only.
- **No new type constructors, schema-enum changes, UI work, or golden changes.** The static type-compatibility relation remains backlog item [#369147761c97](../backlog/369147761c97-type-compatibility.md); this workstream adds names for expressions, not a new compatibility relation.

## ADR questions (decide in the reserved range, don't relitigate the lean)

- **Alias representation and spelling.** Exact entity/attr names (`db.type.alias`, `db.type.of`, or another name under `db.type`), where the attr and alias entities live in the stdlib (`core.mnt` versus `db.mnt`), whether the target attr declares `db.attr.type(db.type())` like the other type-holding attrs, whether any core seed / reserved ident is required, and whether an alias entity is a pure `db.type` member or may also carry schema membership. Decide how an alias ref is recognized (`name()` with zero items, or a distinct constructor spelling if the ADR rejects the zero-item reuse), whether alias args are rejected as malformed, and how an alias entity with both an alias target and schema membership behaves.
- **Resolution and conformance semantics.** State that alias dereferencing happens before grammar matching, that alias chains resolve transitively, and whether a target expression is read from the current basis / transaction batch. Pin cycle handling (validator rejects cycles; runtime guards against a cycle instead of looping — fail, throw, or an ADR-chosen error), malformed/missing target values, aliases whose target changes in a later transaction, and the behavior of `type.check(db.type(), alias)` versus `type.check(alias, value)`. Confirm schema-as-enum membership and `db.shape` rules are unchanged beneath an alias.
- **Validation and write-path enforcement.** Specify the validator checks: alias definitions' targets are valid type expressions whose refs are `db.type` members (directly or through the schema graph), no dangling/cyclic alias chains, and the alias-definition attr joins the type-position scan if it is not already covered by the `db.attr.type(db.type())` gate. Specify the native `Db::value_conforms` dereference and cycle guard (it must enforce aliases on `db.attr.type` writes per ADR-0295), the matching `type.check` clause/dispatch in `mnt/stdlib/core.mnt`, and the tests proving the two walkers agree on compound targets, alias chains, aliases in every type-holding attr, malformed targets, and cycles. State whether boot/seed ordering needs anything special for aliases referenced by earlier entries.
- **Structured-text alias name and migration/docs.** Choose the stdlib alias name for `list.of(union(string(), text.inline()))` (the docs call these runs/inline content; the lean is a name in the `text.*` family such as `text.runs` or `text.inline.content`), its `db.doc` entry, and its executable tests. List the exact migration sites: the six `db.shape` occurrences in `mnt/stdlib/core.mnt`, the validator fixture, and `docs/stdlib.md` prose; decide whether any other stdlib/doc occurrence joins. State the `docs/database.md` § Types update (grammar, matching, validator gate), the `docs/language.md` type-notation sentence, and any append-only amendment pointer on ADR-0003/0294.

## Slices

1. **ADR: named type aliases** — record the alias representation/spelling, resolution and cycle policy, validator and write-path enforcement, the inline-content alias name and migration, and the docs/test obligations. Update the ADR index in `docs/DESIGN.md`.
2. **Alias mechanism: data, walkers, and write path** — add the alias definition vocabulary and entries in the owning stdlib file(s); teach `type.check` in `mnt/stdlib/core.mnt` and `Db::value_conforms` in `src/db.rs` to dereference aliases (with cycle guards) and enforce them on writes; add glossary `test()` attrs and Rust tests covering compound targets, chained aliases, all type-holding attrs, malformed definitions, and cycles.
3. **Validator and static gates** — extend `src/validator.rs` to validate alias definitions (targets are type expressions, refs reach `db.type`, acyclic, no dangling targets) and keep the type-position usage gate accepting alias refs; add validator tests for valid/invalid alias entries and update the validator fixture shapes. Keep glossary tests and corpus validation green.
4. **Structured-text migration and docs** — define the chosen stdlib alias, replace the six `text.*` shapes (including `text.items`' nested list) and the validator fixture, and update `docs/database.md`, `docs/language.md`, `docs/stdlib.md`, and the alias/glossary entry docs as the ADR decides. Confirm every existing text test and screenshot golden is byte-identical.
5. **Closeout and backlog drain** — reconcile `docs/DESIGN.md` indexes and any append-only ADR amendment pointers; mint backlog items for any deferred remainder (parameterized aliases, richer cycle diagnostics, static-analysis integration) or record that none remain; run the full gates and hand off for review.

## Out of scope

- Parameterized aliases, user-defined type constructors, or a new compatibility/subtyping relation (the latter remains [#369147761c97](../backlog/369147761c97-type-compatibility.md)).
- Changing schema-as-enum semantics, `db.shape` arity rules, `type.check`'s existing grammar behavior, or the declared-`db.attr.type` enforcement model.
- Source-level macros, parser/formatter/lint syntax changes, UI changes, or screenshot golden changes.
- Rewriting historical ADR prose; amendments are append-only pointers.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Goldens must remain byte-identical. If the native engine change touches the WASM-facing core (`src/db.rs` / validator-adjacent core), rebuild the web wasm with `./web/build.sh` and run `node web/smoke-node.cjs`; `.mnt`-only slices need no wasm rebuild.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index row(s) for the reserved range and any backlog index rows created/closed.
- `docs/database.md` — § Types (alias grammar, matching/dereference, validator/type-position gate) and any cross-reference from the existing type-expression paragraph.
- `docs/language.md` — the type-notation paragraph where `list.of(t)` / `db.shape` type expressions are introduced.
- `docs/stdlib.md` — structured-text inline-content paragraph and the alias entry's documented role.
- `mnt/stdlib/core.mnt`, `mnt/stdlib/db.mnt` — alias definition vocabulary/entries, the `text.*` alias, `type.check` alias handling, and any executable `test()` attrs; keep entries sorted and formatted.
- `src/db.rs`, `src/validator.rs` — native conformance dereference, write-path enforcement, static alias validation, and the validator fixture.
- `docs/adr/` — the new ADR(s) and append-only amendment pointers to ADR-0003/0294 if the ADR calls for them.
- Any deferred work minted as backlog items with index rows; `docs/workstreams/type-aliases.md` is this charter (status recorded at merge).
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.

Status: merged into main on 2026-12-21.
