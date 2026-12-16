# Workstream: derived-vocab

Charter (seeded from triage in the primary workspace): land the four enabler capabilities that make policy-over-primitives predicates expressible in-language, then migrate the "quick" derived-vocabulary roster from native builtins to DB-resident glossary clauses and record the updated builtin tier boundary.

## Problem

ADR-0025 and ADR-0033 lifted the blocker on derived stdlib vocabulary (DB-resident clauses, lexical capture, ordered multi-clause dispatch), and later workstreams migrated pieces: the `test.*` assertions, `ord.*` wrappers, lift converters, `db.pull`, song plan/helpers, `db.entity.entry`, `ui.board.export`. The remaining `HEAD_NAMES` surface still mixes kernel, effect, storage, render, unicode, media, and engine-introspection primitives with policy predicates that belong in the glossary once the language can express them.

A fresh audit of the current builtins (triage, 2026-12-15) split the surface into three tiers:

- **Must stay native** — operators/unification (`, !=`, comparisons, arithmetic, `==`, unary `-`), control/effects/meta (`ok`, `fail`, `throw`, `use`, `log`, `apply`, `collect_while`, `collect.stop`, `random*`, `uuid.now`, `ui.focus`/`unfocus`, `sound.play`/`schedule`/`stop`, `test.run`, and the reserved non-dispatch `catch`/`provide`/`try_then_else`/`try_and`), collection mechanisms (`list.collect`, `map.collect`, `list.count`), database surface (`db.datom`, `db.query`, `db.transact`, `db.retract`, `db.command.commit`), the range primitive (`range.to`, `range.through`; `range`/2 moves with the quick roster), value introspection/rendering/ordering (`box/3`, unary type checks, `ord.cmp`, `float.floor`, `string.display`, `string.render`, `string.render.pretty`, `string.parse`, `string.parse.value`, `string.concat`, `uuid.*`), Unicode-pinned strings (`string.length`, `string.graphemes`, `string.trim*`, `string.utf8.*`), bytes/media/engine readers (`bytes.*` accessors, `bitmap.*`, `sound.of`/`silence`/`envelope`, `song.of`, `font.*`, `ui.doc.view`, `parser.*`, `parse.run`), and the structural/traversal primitives (`list.cons`, `list.at`, `map.keys`).
- **Quick** — 20 policy predicates that become small glossary clauses once a small set of language gaps are closed: `list.length`, `list.first`, `list.rest`, `list.append`, `list.concat`, `list.reverse`, `list.index`, `list.map`, `list.filter`, `map.length`, `map.values`, `map.items`, `map.get`, `map.member`, `range`, `string.join`, `string.pad_start`, `string.pad_end`, `string.split`, `span.of`.
- **Significant remainder** — feasible but larger, or blocked on a further primitive/design: bytes hex/base64 codecs, parser combinators (capture serialization), bitmap/sound/song media predicates, `list.sort` and `map.put`/`map.remove` (mixed set/pair map construction), string trim (pinned `White_Space` exposure), plus the glossary relocation to `stdlib/`. These are recorded as backlog items, not this workstream.

Four enabler gaps block the quick roster from being written cleanly:

1. **No ground/type information in-language.** Clauses cannot reproduce `ground_probe`'s `type_mismatch("ground", "var")` throw or the exact `type_mismatch(expected, received)` received slot, blocking `range`/2, `list.index`, `map.get`, `map.member`.
2. **No predicate arity introspection.** `list.map`/`list.filter` must fail the whole predicate for a wrong-arity function clause, distinct from an item having zero solutions; `apply`'s per-item failure cannot distinguish them.
3. **No byte-exact string search/slice.** `string.split` needs byte-exact non-overlapping matching, and `span.of` is defined over byte offsets, line, and column; grapheme primitives alone cannot express either.
4. **No bytes construction/bitwise arithmetic.** Bytes are opaque with no way to build them from ints or operate bitwise, which keeps the bytes codecs and media packing native (the enabler is included here so the backlog items that depend on it have a settled vocabulary).

## Decisions already made at triage (do not relitigate)

- **The enabler set is exactly the four capabilities above, as native builtins.** Each ships with glossary entries (`db.doc` + executable `test()` attrs), stdlib docs, and the usual `HEAD_NAMES`/core-seed/drift-test wiring. Exact names, argument order, failure conventions, and value/arity overload shapes are ADR questions below; the lean names are the ones used in triage (`ground/1`, `value.type_name/2`, a predicate-arity predicate, `string.find`/`string.slice`, `bytes.of` plus bitwise ops).
- **The quick roster is exactly the 20 predicates listed above.** Migrate them from dispatch arms and `HEAD_NAMES` to DB-resident glossary clauses: remove the `predicate.builtin()` marker, un-reserve the heads, add `db.schema(predicate())`, `db.shape`, a `db.doc`, and executable `test()` attrs, and keep the exact-set drift test green. No other builtin migrates in this workstream.
- **Parity is exact, not approximate.** Each migrated clause preserves the native contract it replaces: fail vs throw, `type_mismatch` expected/received strings, out-slot unification, strict input slots, map set-member handling (`map.keys` includes set members; `map.values` excludes them; `map.items` emits `[k, fail()]` for them), determinism/choicepoint behavior, and strictness on wrong-shaped inputs.
- **The must-native tier stays native.** The audit boundary is recorded in an ADR, including the structural/traversal primitives (`list.cons`, `list.at`, `map.keys`), the generators (`list.member`, `map.item`), and the media/parser/unicode/rendering stratum that remain engine-side. Significant remainder items are linked from the ADR rather than smuggled into the migration.
- **Hot-path tradeoff is explicit.** Several quick-roster predicates are called heavily from glossary clauses (`list.append` especially). The migration is accepted; if measurement shows a roster member cannot move without a material suite regression, record that predicate and its measurement in the ADR's boundary instead of silently skipping it or changing semantics.
- **Byte-offset contract for string primitives.** The new search/slice primitives are byte-exact, because both `string.split` (byte-exact non-overlapping matches) and `span.of` (byte offset, line, column counted in bytes) are defined in bytes. Grapheme semantics stay with `string.length`/`string.graphemes`.
- **No special forms or loader changes.** Enablers are ordinary native predicates; the migrated vocabulary is ordinary `predicate()` data compiled by the existing loader and dispatched through the existing DB-clause path. The WebAssembly artifact is rebuilt because the engine builtin table changes.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Enabler vocabulary surface (first ADR).** Decide exact names, argument order (out/subject first, ADR-0006), arity, strictness/failure conventions, and placement for each capability:
  - Ground check and type-name inspection: what exactly `ground/1` tests (matching `ground_probe`'s resolvedness contract, including variables nested in values), whether it is a test predicate; what `value.type_name/2` (or equivalent) returns for each `Value::type_name()` case including unresolved vars, and how clauses construct the `db.error.type_mismatch` box to reproduce throws exactly.
  - Clause/predicate arity introspection: what forms it accepts (inline clause literal, variable carrying a clause value, call box), what it reports (visible parameter count, captures separate per ADR-0033), and how non-callables fail vs throw so `list.map`/`list.filter` match `ClauseCall::prepare` parity.
  - String search/slice: exact surface and byte-offset semantics (`string.find` from an offset? `string.slice` half-open?), behavior on offsets inside a UTF-8 codepoint or out of bounds (fail vs throw, matching the family convention), empty needle, and whether any name collides with deferred `string.slice` vocabulary.
  - Bytes construction/bitwise ops: `bytes.of` from an int list (range validation 0-255, strictness), and the bitwise surface needed by codecs/media (per-byte vs scalar ints, same-length requirement, which operations). Scope it to the operations that unblock the backlog items, not a full future media API.
  - Core idents/seeds, `HEAD_NAMES`/value-head reservations (if any), glossary entries/doc locations, stdlib documentation, and drift/machine tests. State whether one ADR covers all four or whether string/bytes primitives earn a second ADR from the reserved range; unused numbers are burned.
- **Quick migration and updated tier boundary (second ADR).** Record the exact 20-predicate roster and its parity/test claims, the removal of each dispatch arm/`HEAD_NAMES` entry/`predicate.builtin()` marker, the updated Tier-K/M audit (must-native roster with reasons, migrated roster, deferred significant roster linked to backlog hashes), the glossary placement/family organization, and any hot-path measurement or exceptional native retention. Decide whether ADR-0025's Tier-M table and ADR-0033's migrated-vocabulary notes get append-only amendment pointers.
- **Reserved third ADR.** Spare for an enabler split (e.g., a separate string/bytes primitive family ADR) or a discovery that warrants its own decision; burn it if unused.

## Slices

1. **ADR: enabler vocabulary** — the first ADR of the reserved range: exact surfaces, failure conventions, byte-offset semantics, bytes/bitwise scope, documentation/test claims; update `docs/DESIGN.md`'s ADR index.
2. **Enabler builtins** — implement ground/type-name inspection, clause arity introspection, byte-exact string find/slice, and `bytes.of` + bitwise ops in the native builtin table with dispatch arms, reservations/core seeds as decided, glossary entries with executable `test()` attrs, machine tests for failure/throw/edge cases, and stdlib docs updates. Rebuild the WebAssembly core and run the browser smoke probe.
3. **ADR: quick roster and tier boundary** — the second ADR: exact roster, parity rules, updated Tier-K/M audit, linked backlog remainder items, hot-path notes, documentation sync.
4. **Quick list roster migration** — migrate `list.length`, `list.first`, `list.rest`, `list.append`, `list.concat`, `list.reverse`, `list.index`, `list.map`, `list.filter` to glossary clauses; remove their dispatch arms/`HEAD_NAMES` entries/`predicate.builtin()` markers; add executable tests covering strictness, throws, generators, wrong-arity function clauses, and multiple solutions; update glossary docs/stdlib § Lists.
5. **Quick map and range roster migration** — migrate `map.length`, `map.values`, `map.items`, `map.get`, `map.member`, `range`/2 to glossary clauses with parity tests for set-member maps, ground-key throws, option returns, range-value head/arity/unbound bounds throws, and infinite-max behavior; remove dispatch/registry/markers; update stdlib § Maps/§ Ranges and glossary docs.
6. **Quick string and span roster migration** — migrate `string.join`, `string.pad_start`, `string.pad_end`, `string.split`, `span.of` to glossary clauses with tests for strict inputs, empty separator/list/pad edge cases, grapheme-cluster padding, byte-exact splitting, and span line/column boundaries; remove dispatch/registry/markers; update stdlib § Strings/§ Parsing and glossary docs.
7. **Docs, measurements, and closeout** — update the owning docs (`docs/stdlib.md` family ledger notes, `docs/glossary.mnt` entries, ADR amendment pointers), verify the backlog items for the significant remainder are linked and any new remainders are minted, confirm the updated audit boundary matches `HEAD_NAMES` and `predicate.builtin()` drift tests, record any hot-path measurements, run all gates, and hand off for review.

## Out of scope

- Migrating any predicate outside the 20-predicate quick roster; in particular `list.sort`, `map.put`/`map.remove`, bytes codecs, parser combinators, bitmap/sound/song predicates, string trim, generators (`list.member`, `map.item`), and structural/traversal primitives (`list.cons`, `list.at`, `map.keys`).
- Glossary relocation to `stdlib/` and family-per-file splitting (backlog item `#9f6fa1549e6c`), namespace migration (`#451b93c51f44`), vocabulary placement sweep (`#8b169fa73ac7`), and the self-hosted planner (`#c820602c9404`).
- Changes to existing builtin semantics, new special forms, loader/dispatch architecture changes beyond removing migrated arms, or web UI/shell changes beyond the wasm rebuild.
- Optimizing the interpreter beyond any measurement needed to justify a hot-path retention.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Because engine builtins are added and removed, rebuild the WebAssembly core (`./web/build.sh`, or `bin/build-dist` for the full artifact) and run `node web/smoke-node.cjs`. Screenshot goldens must remain byte-identical unless an ADR explicitly touches a painted surface (none expected). The exact-set drift tests (`HEAD_NAMES` ↔ `predicate.builtin()` glossary markers), glossary `test()` runner, doc-example drift tests, and backlog/ADR index sync tests must stay green.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index lines for the reserved range, plus any backlog index rows created or closed during the workstream.
- `docs/stdlib.md` — enabler vocabulary notes and the migrated-family ledger notes (Lists, Maps, Ranges, Strings, Parsing, Primitives).
- `docs/glossary.mnt` — new enabler entries, migrated predicate entries with `db.doc`/`predicate()`/`test()` attrs, and removal of `predicate.builtin()` from migrated entries.
- `docs/language.md` / `docs/database.md` — only if the ADR makes a notation/introspection-facing contract change.
- `docs/adr/0025-db-resident-clauses.md`, `docs/adr/0033-inline-clause-lexical-capture.md`, `docs/adr/0047-namespaces.md` — append-only amendment pointers only if the ADR decides they are needed.
- Backlog items for the significant remainder and the glossary relocation (`#9f6fa1549e6c`, `#b01d8d281334`, `#109207044a13`, `#bedd1266cb7c`, `#aece28bbfde4`, `#c9bc270d6192`) remain open and linked; any new deferral discovered during the workstream gets its own item and index row.
- `web/mentaculus_core.wasm` — rebuilt after the builtin-table changes.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/derived-vocab.md` itself is this charter.

Status: merged into main on 2026-12-16.
