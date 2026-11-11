# Mentaculus Design Overview

Mentaculus is a retrofantastical virtual computing environment. Its user interface is influenced by early GUI programming environments — Smalltalk, Oberon, Lisp machines. The core language is based on Prolog, with Clojure and Erlang influences. Persistent data is accessed through a Datalog-like database.

## Vision

A self-contained computing world: a live, explorable environment where code and data live together in a database, and where the UI is built out of the same values users manipulate. Prior iterations of this project exist; some ideas from them may be referenced or revived as work proceeds.

## Concept Map

The three subsystems relate as follows:

- **Language** — the medium of code. A **box** is simultaneously a data structure and a call form. Code is data.
- **Database** — the single source of mutable state. All mutable state lives in the database, including source code. Boxes carry database ids, binding code to data.
- **Browser** — where values become visible. A **view** is code (stored in the database) that maps values to UI; a **morph** is a visible representation of a value.

```
 language (boxes, clauses)          browser (views, morphs)
        │  code is data                    │  views are code
        ▼                                  ▼
     database (EAVT log) ──── values feed ───► morphs on boards/screen
        ▲
        └── commands gate all mutations
```

## Cross-Cutting Principles

- **All values are immutable.** Mutability is handled exclusively via the database.
- **State lives only in the database.** The language has no mutable variables; the database is the single source of mutable state.
- **Code lives in the database.** Source is stored as data (`code` attrs on entities), loaded/interpreted; compiled bytecode is cached as DB-resident derived data keyed by (source content hash, compiler version) (ADR-0007).
- **Commands gate transactions.** Every database update goes through a command, and the triggering command is recorded in the transaction — this is the basis for undo.

## Glossary

| Term | Meaning |
|---|---|
| box | Basic compound data structure: an id (database id) plus a list of values. Used for both data and calls. Name settled — kept (ADR-0029). |
| clause | Head (parameter list) + body (predicate list), represented as a "clause" box containing two "list" boxes. |
| ident (`db.ident`) | Attribute mapping human-readable names to database ids; code refers to names, storage holds ids. |
| schema | A set of attrs that must be present in an entity. |
| attr | Defines an attribute's valid value types (`db.attr.type`), which indexes its values join (`db.index` — a membership declaration, not a constraint), and its constraints (`db.constraint`). |
| constraint | Integrity enforced at transaction boundaries, as distinct from indexes: `db.constraint.one()` (explicit retraction, ADR-0009) and `db.constraint.unique()` (lookup-before-commit via AVET, so unique implies AVET) (ADR-0007). The "at least one" dual is **requiredness**, declared per schema via `db.schema.attr_required` and enforced through schema membership, not the constraint set (ADR-0020). |
| view | Code that produces a UI for values of a type. |
| morph | Visible representation of a value: value + view + position + parent + optional extra data. |
| board | 2D layout plane (dashboard/slide analogy) on which morphs are positioned. |
| screen | 2D plane morphs can attach to; moves independently of boards. |
| `ui.primitive` | Parent schema for rendering predicates — the only way pixels appear on screen; `ui.section` nodes group and clip them. |
| `ui.section` | Scene node of the display protocol (ADR-0010): position, size, ordered children, capture set, id; children relative + clipped; painter's-algorithm z-order. |
| `ui.size` | A size in logical pixels: (width, height) floats; mirrors `ui.position`. |
| `ui.capture` | Set of event kinds a `ui.section` receives; vocabulary and encoding open. |
| `ui.text` | Renders one line of text, top-left anchored; no wrapping/multi-style/alignment. |
| `ui.line` | Stroked line between two positions; stroke is drawn outset. |
| `ui.rect` | Rectangle with stroke drawn inset; corner rounding via style attribute. |
| `ui.image` | Renders an image, top-left anchored. |
| `ui.text.style` | Text styling (font, size, flags); referenced by id, shared across elements. |
| `ui.line.style` | Line styling (stroke width, color, bitmask pattern); referenced by id, shared. |
| `ui.rect.style` | Rect styling (stroke + fill + fill pattern + corner radius); referenced by id, shared. |
| `ui.position` | A point on the coordinate plane: float (x, y), origin top-left, logical pixels (one logical pixel ≈ several device pixels — the chunky retro grid). |
| `point` | Stdlib geometry value: (x, y) floats, same top-left/y-down orientation as `ui.position`; distinct from the display-protocol value (`ui.position.of` converts). |
| `size` | Stdlib geometry value: (width, height) floats, non-negative by convention; distinct from `ui.size` (`ui.size.of` converts). |
| `rect` | Stdlib geometry value: origin + size (`db.shape([point(), size()])`); contains/intersect/union ops; value conversion to the `ui.rect` protocol entity is deferred, not decided against. |
| color | A color value referenced by style entities: RGBA value, `color.transparent()`, or a symbolic theme slot (ADR-0002). |
| `color.theme` | Named 4-color palette (background, tint, tone, foreground); its slots are symbolic color values resolved at draw time (ADR-0002). |
| `pattern` | 1-bit mask over a variable-size square grid of logical pixels, bytes-backed; stroke and fill patterns (ADR-0002). |
| image | An image value: pixel data plus metadata; encoding is open (question #26). |
| command | A message that, when approved, produces a database transaction; recorded in the transaction for undo. |
| list | Immutable ordered collection; `[a, b]` is sugar for `list(a, b)`. |
| map | Immutable sorted map/set, a box sibling (list is a box with `list` head ident, `[a, b]` sugar); keys ground at insertion (no bindable vars); `=>` pairs, bare items are set members (ADR-0004). |
| string | A language primitive with a stdlib operation vocabulary: graphemes are the user-facing unit (`string.length` counts grapheme clusters, `string.graphemes` enumerates them), segmentation pinned to UAX #29 / Unicode 17.0.0; UTF-8 is the canonical bytes↔text encoding (`string.utf8.encode`/`string.utf8.decode`); equality is byte-exact (no normalization); concatenation is `string.concat` (no `+` string overload, ADR-0012). |
| bytes | A language primitive (`$`-hex literals, ADR-0027) with a stdlib operation vocabulary: byte-indexed addressing (`bytes.length`/`concat`/`at`/`slice`; `at` yields int 0–255, `slice` half-open with exact bounds) and the hex/base64 interchange encoding pairs with checked decodes (ok/fail), canonical forms only; opaque, byte-exact, ordered byte-lexicographically (ADR-0028). |
| predicate | An element of a clause's body; may have multiple solutions, evaluated with backtracking and concurrency. |
| `predicate.builtin` | Schema marker for builtin predicates: engine-dispatched, not DB-resident clauses (ADR-0025). Documentation only — the engine's builtin table is the source of truth, kept in exact-set sync by a drift test; extends `predicate()`, so members are predicates transitively. |
| entity | The unit of stored state in the EAVT log. |
| transaction | The unit of database mutation; records its triggering command (the basis for undo). |
| commit | A node in the branching transaction log: a set of transactions plus metadata and parent references; commits form the DAG (ADR-0008). |
| branch | A named reference to a commit (ADR-0008). |
| basis | The small set of commits whose union defines a working state (ADR-0008). |
| checkout | A materialized index view over a basis; recomputable from the lossless log (ADR-0008). |
| index | One of EAVT / AEVT / AVET / VAET — the same datoms keyed in different orders. Membership per attr is declared via `db.index`; AVET is opt-in (auto-enabled by `db.constraint.unique()`). Constraints are not indexes (ADR-0007). |
| `db.datom` | Planned pattern predicate over the checkout's basis view: `db.datom(e, a, v)`; the engine picks the index per call from the binding shape (EAVT probe / AVET / AEVT range / scan); solutions stream in index order. The low-level index API stays engine-internal; this is its language surface (ADR-0021). |
| `db.query` | Planned query unit: `db.query(out, [pattern, ...])` — conjunction of patterns solved against one checkout; the unit is pure, so the planner may permute patterns within it (the only reordering allowed); solution order is planner-deterministic (ADR-0021). |
| `db.transact` | Write stand-in: one transaction of asserted `[entity, attr, value]` triples per call, auto-minted UUIDv7 command id; ground discipline (assert never binds), standard error throws, effect semantics — never rolled back by backtracking (ADR-0021, ADR-0022(g)). |
| `db.retract` | Retraction stand-in: the mirror of `db.transact` — exact-value triple retraction, one transaction per call, same notation and error surface (ADR-0021, ADR-0022(g)). |
| value | An immutable datum: primitives, boxes, lists, maps, and database entities. Stored values are always ground and admit a total ordering (type-tag-first, fixed NaN placement). The top type expression (`value()` = "any"). |
| type expression | Declarative type grammar (data, not programs): primitive refs, schema refs, fixed-length lists, `list.of`/`map.of`, `union(...)`, type variables (ADR-0003). |
| `db.shape` | Attr holding a box-valued entity's positional type shape — one datom, a list of type expressions; carrying it makes the entity's instances box values (ADR-0003). |
| `db.type` | Schema marker for entities whose instances may appear in type-expression position (ADR-0003). |
| `type.check` | Predicate checking value conformity: walks the declarative type-expression grammar (ADR-0003). The primitive refs ship today as direct unary predicates — `int(x)`, `string(x)`, `map(x)`, `box(x)` (stdlib.md "Primitives"); `type.check` itself covers the compound grammar and is planned. |
| `db.error` | Enum-type schema for standard error values (ADR-0016): a thrown error is a box headed by a case entity conforming to its `db.shape`; the `db.error.message` attr is predicate-typed, implemented per case (computed, never stored); cases `not_found`, `type_mismatch`, `unhandled`, the cause-chaining wrapper `wrapped`, and `parse` (failure span + expected description), with `does_not_exist`, `constraint`, `ambiguous_clause`, and `multiple_solutions` (the lift converters' determinism assertion) joining when concrete need appeared. Throw accepts any value — convention, never engine-enforced; enum-wide catch open (#50); diagnostics are the `diagnostic` value — a report value, not an error (stdlib.md "Parsing", #43); parse failure carries `db.error.parse`. |
| `boolean` / `option` / `result` | Lift converters (stdlib.md "Booleans, options, and results", #45): DB-resident glossary clauses turning a predicate's outcome into the `ok`/`fail` value triple — `boolean(out, predicate)` lifts success/failure, `option(out, predicate)` the value slot (apply's prepend convention: `option(o, map.get(m, k))` → `ok(v)`), `result(out, predicate)` reifies throws via the catch-all (`fail(error)`, determinism assertion included). Exactly one solution each; multi-solution predicates throw `db.error.multiple_solutions(count)`. |
| `span` | A position in a string: `db.shape([int(), int(), int()])` — byte offset (0-based), line and column 1-based in bytes; LF separator, no normalization, tabs one byte; a point, not a range (ranges deferred). The interchange value — the engine's front end converts at the edge (`span.of` computes line/column from a byte offset). (stdlib.md "Parsing", #43) |
| `parser` | A first-class parser value: a box wrapping a clause (`[rest, out]::`) binding `ok([value, rest'])` or `fail(db.error.parse(span, expected))` — deterministic, at most one solution per input (ambiguity/multiple-parse enumeration deferred). Combinators `parser.succeed`/`fail`/`literal`/`map`/`seq`/`alt`/`many` and `parse.run`; failure is a value, never a throw; `many` carries a progress guard. (stdlib.md "Parsing", #43) |
| `diagnostic` | A user-facing report value, not an error: `db.shape([string(), span()])` — message plus position; produced by tooling (parser front ends, `expect.*`/`test.*`), rendered by UIs; severity levels deferred. (stdlib.md "Parsing", #43) |

Naming note: both core names are settled (ADR-0029) — "box" stays (the dual data/call role is documented and the alternatives examined collided or missed a role), and the callable — definition, call site, or closure — is a "predicate" (renamed from "goal"; see the resolved open questions).

This table is a one-line summary. The full, authoritative glossary — written as DB entity notation, one entry per box — lives in the data file [glossary.mnt](glossary.mnt); this table is only a summary gloss. When editing a definition, edit glossary.mnt first. Every glossary entity carries a `db.doc` definition, and concepts bolded in the design docs correspond to glossary entities; the glossary is authoritative for definitions. `cargo test` validates the data file.

## Subsystem Docs

- [Language](language.md) — values, boxes, clauses, collections, control flow, dynamic scope.
- [Database](database.md) — EAVT log, commits and branches, idents, types, code-as-data, commands.
- [Browser](browser.md) — views, morphs, boards, screen, rendering and events.

Cross-cutting docs:

- [Standard Library](stdlib.md) — the standard value types (time, structured text, errors, parsing, spans, bytes, ids, geometry, randomness, streams).
- [Work Plan](WORKPLAN.md) — living, dependency-structured plan for documented-but-unimplemented work (a tracking doc, not a design doc).

## ADR Index

- [0000 — ADR Template](adr/0000-adr-template.md)
- [0001 — Architecture-agnostic core; deployment deferred](adr/0001-architecture-deferred.md)
- [0002 — Color values, theme slots, and bitmask patterns](adr/0002-color-and-patterns.md)
- [0003 — Type expressions: declarative type grammar, `db.shape`, conformity vs. static analysis](adr/0003-type-expressions.md)
- [0004 — Map/set keys: ground keys, placeholder freshness, entity-id key identity](adr/0004-map-keys.md)
- [0005 — Map pair syntax: dedicated map syntax, full-expression sides, pair comprehension bindings](adr/0005-map-pair-syntax.md)
- [0006 — Argument order: output/subject first, inputs last, clauses in tail position, constructed-before-constituents](adr/0006-argument-order.md)
- [0007 — Ids, index model, and the bytecode cache: UUIDv7, constraints-not-indexes, AVET opt-in, DB-resident cache](adr/0007-ids-and-index-model.md)
- [0008 — Branching transaction log: commit DAG over the EAVT store, basis checkouts, retention by reachability](adr/0008-branching-transaction-log.md)
- [0009 — Explicit retraction: `db.constraint.one` moves from engine auto-retraction to transaction-carried retracts, verified at commit](adr/0009-explicit-retraction.md)
- [0010 — UI display protocol: Mentaculus as display server, browser as compositor, `ui.section`, absolute layout with published text metrics, two-tier gestures](adr/0010-ui-protocol.md)
- [0011 — Effects, cancellation, and the fail/throw taxonomy: effects via `provide`/`use`, cooperative effect-boundary cancellation, throw-as-cancellation, `collect_while` contract](adr/0011-effects-and-cancellation.md)
- [0012 — Fixed operator set: enumerated infix operators, box-equivalence sugar, string concatenation via `string.concat`, permissive prefix position](adr/0012-fixed-operator-set.md)
- [0013 — Splat desugaring: `@` as pure predicate-lift sugar with free backtracking; splat-after `@@` dropped](adr/0013-splat-desugaring.md)
- [0014 — Comprehension desugaring: `[x for ...]` as exact sugar over the splat and `list.collect`/`map.collect`; binding grammar still open](adr/0014-comprehension-desugaring.md)
- [0015 — Comprehension binding slots: clause-head slots, expressions allowed; ADR-0005 pair-side restriction lifted; question #20 resolved](adr/0015-comprehension-binding-slots.md)
- [0016 — Error value model: errors as box values, `db.error` enum-type schema, predicate-typed message attr (interface-method pattern), cause chaining via the `db.error.wrapped` wrapper case](adr/0016-error-value-model.md)
- [0017 — Range values and predicates: `range`/`range.to`/`range.through` replace the retired arithmetic range clauses; one entity, two readings disambiguated by arity; conformance unchanged; question #51 resolved](adr/0017-range-values-and-goals.md)
- [0018 — Random source: randomness as a `use` effect, no generator value; `random`/`random.in_range` interface](adr/0018-random-source.md)
- [0019 — Uuid values: a uuid is a 0-item box whose tag is the uuid, no `uuid` primitive type; `uuid.of`/`uuid.parse`/`uuid.format`/`uuid.now` generation vocabulary; question #44 (uuid portion) resolved](adr/0019-uuid-values.md)
- [0020 — Schema requiredness: `db.schema.attr_required` enforced at commit — at least one value per required attr, transitive through `db.schema.extends`, batch-local checks with a declaration-time member scan](adr/0020-schema-attr-required.md)
- [0021 — Query interface ownership: the database owns the planned datom-pattern interface (`db.datom`/`db.query`), per-pattern index selection and within-form permutation only; low-level index access engine-internal, high-level vocabulary user-space](adr/0021-query-interface-ownership.md)
- [0022 — Prototype interpreter scope: tree-walking REPL over a desugared IR, DFS kernel (concurrency deferred), day-one unification/arithmetic pins, session store in place of code-in-DB, v1 builtin surface, phase plan](adr/0022-prototype-interpreter-scope.md)
- [0023 — Ident resolution: the session ident table resolves written names — the database's `db.ident` record drives resolution, the reserved vocabulary keeps its UUIDv5 ids](adr/0023-ident-resolution.md)
- [0024 — Operator entities: operator symbols are db.idents, glossary entries carry docs and executable tests, comparisons are numeric order](adr/0024-operator-entities.md)
- [0025 — DB-resident clauses: dispatch fallback to loaded `predicate()` attrs, idempotent `:load` with carried retracts, the `db.error.ambiguous_clause` stage-1 throw, and the builtin migration tiers](adr/0025-db-resident-clauses.md)
- [0026 — Float semantics: IEEE arithmetic with `inf`/`nan` literals and canonical NaN, `/` always float, `=` as the value ordering (`nan = nan` succeeds — the NaN test), `==` strict IEEE numeric equality (zeros collapse, NaN unequal), unary negation `-(out, x)`, forced-decimal printing](adr/0026-float-semantics.md)
- [0027 — Bytes literal: `$`-prefixed case-insensitive hex with `_` separators and even digit count, `$` the empty bytes value, canonical lowercase separator-free printing, `bytes/1` joins the runtime type-check family](adr/0027-bytes-literal.md)
- [0028 — Bytes operations: the byte-indexed family (`length`/`concat`/`at`/`slice`, inherited failure convention, `at` yields int, half-open exact-bounds slice) and the hex/base64 interchange encoding pairs with checked decodes, canonical forms only](adr/0028-bytes-operations.md)
- [0031 — Pattern-matching grammar: patterns are expressions in unification positions — no separate pattern grammar, term-nesting structure matching, entity-id name matching, clause-local head scope, exact map/literal patterns, pattern failure is failure, dispatch deferred](adr/0031-pattern-matching-grammar.md)
- [0029 — Naming the callable: "goal" renames to "predicate"; "box" stays](adr/0029-goal-renames-to-predicate.md)
- [0030 — Notation remainder: closed surfaces (escapes, `_` separators, source conventions, the six-keyword set), control-construct blocks retiring the try call forms, wide backtick stropping, DB notation as the stored-source format, and the printer's round-trip contracts (question #2 resolved)](adr/0030-notation-remainder.md)

## Open Questions

Consolidated from all subsystem docs. This table is the agenda for deep-dive passes.

| # | Question | Owning doc | Suggested decision path |
|---|---|---|---|
| 1 | **Resolved** (ADR-0029): "box" stays — the data/call duality it carries is documented and stable, and every alternative examined (`term`, `form`, `tuple`, `cell`, `node`, `object`) either collides with an existing use, misses one of the two roles, or drags unwanted connotations. Row kept for numbering stability | language.md | resolved (ADR-0029) |
| 2 | **Resolved** (ADR-0030): the notation remainder is decided — the closed escape set (`\"`, `\\`, `\n`, `\t`, `\u{...}`, raw UTF-8 legal content), numeric `_` separators, pinned source conventions (UTF-8, byte spans, LF lines, CR as whitespace-or-content, line comments only), the hard-keyword set closed at six (`end` `for` `try` `then` `else` `and`), the control-construct keyword blocks (`try B and B end`, `try B then B [else B] end`) retiring the `try_and`/`try_then_else` call forms (heads survive as engine-reserved serialization shapes), wide backtick stropping as the printer's canonical form for non-bare-eligible names, DB notation as the stored-source format, and the round-trip guarantee's three standing exemptions (`<box:id>`, id-carrying varrefs, unrenderable names). The enforced subset is documented in language.md ("Concrete Syntax"); the operator set was already decided (ADR-0012, ADR-0024). Pattern-form syntax questions remain owned by #5 | language.md | resolved (ADR-0030) |
| 3 | Module/namespace story | language.md | ADR |
| 4 | **Resolved** (ADR-0011): minimal taxonomy — fail (zero solutions, consumed by control flow) vs. throw (abortive escape carrying an arbitrary predicate value, dispatched by `catch` via unification); throw propagation is cancellation; unhandled throw bubbles to the root. Standard error-value schemas since decided in ADR-0016 (stdlib.md "Errors"); classes and stack traces still deferred. Row kept for numbering stability | language.md | resolved (ADR-0011) |
| 5 | **Resolved** (ADR-0031): no separate pattern grammar — a pattern is an ordinary expression in a unification position (clause-head parameter slots, `catch`/`provide` handler heads, `=`); structure matching is term nesting; name matching is entity-id identity via the ADR-0023 indirection (never strings); repeated free names co-refer (equality constraints); map patterns match exact key sets with ground keys (ADR-0004, ADR-0022(c) ratified); literals are exact (strict numerics, byte-exact strings, the NaN test); box-pattern heads are idents (no head wildcards, no id literals); no type annotations or schema-membership patterns (the latter is question #50, still open); pattern failure is failure — zero solutions, never a throw; head patterns bind but do not dispatch (multi-clause selection is owned by the code-in-DB work, ADR-0025 stage 2). Row kept for numbering stability | language.md | resolved (ADR-0031) |
| 6 | **Resolved** (ADR-0011): cancellation is cooperative and observed at effect boundaries — a cancelled task runs pure computation arbitrarily further but terminates without performing its next `use` effect; cancellation is silent; collectors signal cancellation and join to quiescence. Row kept for numbering stability | language.md | resolved (ADR-0011) |
| 7 | State/history retention — liveness policy. Shape decided (ADR-0008): retention is per-branch reachability — a datom is retained if its transaction is reachable from any live ref (branch, tag, open checkout basis); GC collects the rest. Still open: what makes a ref live, and when checkouts/branches are collected | database.md | shaped by ADR-0008; discuss liveness policy |
| 8 | Storage engine: embedded existing vs. custom | database.md | defer to prototype |
| 9 | Transaction approval flow (who approves commands, how) | database.md | discuss |
| 10 | **Resolved** (ADR-0007): ids are UUIDv7 (RFC 9562), transaction ids too, so log order ≈ time order; accepted caveats: approximate order under clock skew, time leakage, 16-byte key size. Row kept for numbering stability | database.md | resolved (ADR-0007) |
| 11 | How view code executes: server interpreter vs. client-side WASM. The display protocol is transport-independent (ADR-0010), so the decision is purely about latency/round-trip budget | browser.md | ADR (depends on ADR-0001) |
| 12 | Event protocol: routing and gesture policy decided in ADR-0010. Remaining sub-question: capture-set vocabulary — which event kinds exist, keyboard focus model | browser.md | partially decided (ADR-0010); capture-set vocabulary discuss |
| 13 | Coordinate systems for boards/screen/morphs: largely resolved by ADR-0010 (messages in the target section's local coordinates; browser resolves the nested transform chain; screen/board motion browser-local until commit). Residual: section size/clip representation when nested sections exceed parents | browser.md | partially decided (ADR-0010); residual clip-composition detail |
| 14 | How the retrofantastical aesthetic manifests in rendering primitives | browser.md | discuss |
| 15 | Deployment: Rust server + JS client vs. WASM-in-browser | adr/0001 | ADR-0001 (deferred; decide after persistence prototyping) |
| 16 | Structured rich-text type for `db.doc` (currently plain string) | database.md | discuss |
| 17 | Validating glossary entries against actual schemas — partially landed: `cargo test` runs the validator lint (`src/validator.rs`) over the glossary data file (`docs/glossary.mnt`); deeper validation (shape conformance, live-schema checking) deferred; a related idea — generating this table from the glossary — folds in here | database.md | partially landed (validator lint); deeper validation deferred |
| 18 | **Resolved** (ADR-0029): "goal" renames to "predicate" — one family word covering definition, call site, and closure value, the way "function" does in JavaScript; code-as-data collapses Prolog's reason for the predicate/goal split. Surface renames: the `predicate()` attr, `predicate.builtin`, the `apply` type-mismatch strings; the sweep applied across glossary, docs, ADRs, and engine internals. Row kept for numbering stability | language.md | resolved (ADR-0029) |
| 19 | **Resolved** (ADR-0011): `collect_while(result, init_state, predicate)` (ADR-0006 argument order) collects in production order (deliberately unlike `list.collect`'s input order), threads state between solutions, stops via the `collect.stop(final_state)` escape, cancels and joins remaining producers; take-first-n is a counting wrapper clause, timeouts are external cancellation. Row kept for numbering stability | language.md | resolved (ADR-0011) |
| 20 | **Resolved** (ADR-0014, ADR-0015): the comprehension is a strict desugaring (ADR-0014) whose binding slots are clause-head slots — expressions allowed as clause heads allow, in the pre-for slot and both pair sides (ADR-0005's bare-identifier restriction lifted); pattern-form questions were owned by the pattern-matching grammar open question, now resolved (ADR-0031) — comprehension slots inherit the full pattern grammar. Row kept for numbering stability | language.md | resolved (ADR-0014, ADR-0015) |
| 21 | Handler-failure propagation for `provide`/`catch`: when a matching receiver clause fails, does control bubble up to the next receiver or does the execution fail? Would a `then`-block design (analogous to the try/then/else soft cut) distinguish bubble-up failure from real failure? Receiver-selection order among nested receivers is also unsettled. Includes the inline TODO in the provide example (what happens if `check(input)` fails?) | language.md | discuss |
| 22 | **Resolved** (ADR-0011): an uncaught `throw` — or an unmatched `use`, symmetrically — bubbles to the root, failing the whole computation and tearing down all tasks; programs establish catch-all error boundaries at the top. Row kept for numbering stability | language.md | resolved (ADR-0011) |
| 23 | Text style flags: flag attrs vs. enum attr vs. bitmask on `ui.text.style` | browser.md | discuss |
| 24 | Dash-style: whether a separate dash-length mechanism is needed beyond the decided bitmask patterns (`ui.style.stroke_pattern` is a `pattern()`, ADR-0002) | browser.md | discuss |
| 25 | **Resolved** (ADR-0002): color representation is RGBA values + `color.transparent()` + symbolic theme slots. Row kept for numbering stability | adr/0002 | resolved |
| 26 | Image representation: encoding (PNG? raw bytes + metadata?) and how views supply image data | browser.md | discuss |
| 27 | Style identity and lifecycle: how style entities are created/edited and whether views share a registry | browser.md | discuss |
| 28 | Current theme selection: how the active `color.theme` is chosen globally so symbolic slot selectors resolve | browser.md | discuss |
| 29 | **Resolved** (ADR-0027): `bytes` literals are `$`-prefixed case-insensitive hex — `$A9F4_F00F` — `_` a separator between digits only, even digit count required (zero digits allowed: `$` is the empty bytes value); the printer's canonical form is lowercase, no separators; `bytes/1` joined the runtime type-check family (ADR-0027). Row kept for numbering stability | language.md | resolved (ADR-0027) |
| 30 | Type compatibility relation for static analysis: subtype-directional (`<:`) vs. intersection/unification-based. Decided in ADR-0003 that types are data; this fixes how the best-effort pass compares them. Value conformity (`type.check`) does not depend on it | database.md | discuss, then ADR |
| 31 | Map unification: how (and whether) maps unify (`{X => 1} = {a => Y}`); key semantics decided in ADR-0004, unification explicitly deferred | language.md | discuss, then ADR; deferred by ADR-0004 |
| 32 | **Resolved** (ADR-0013): splat-before (`@`) is pure desugaring — fresh output variable, predicate hoisted before the enclosing call, free backtracking, failure identical to the desugared form; splat-after (`@@`) dropped. Row kept for numbering stability | language.md | resolved (ADR-0013) |
| 33 | Text index: full-text search over string values as an inverted index — in this model, AVET over tokens (tokenize the value, index `(entity, token)` postings). Sub-questions: tokenization rules; relevance ranking (BM25/tf-idf) in scope vs. plain term→entity lookup; update cost. Datomic never shipped native full-text — no canonical design to copy | database.md | discuss, then ADR |
| 34 | Merge semantics for datoms: how divergent bases combine at a merge commit; syntactic union is wrong for cardinality-one attrs; Pijul/Dolt prior art | database.md | discuss, then ADR (deferred by ADR-0008) |
| 35 | Undo under branching: compensating transaction vs. branch reset; explicit retraction for `db.constraint.one` decided via ADR-0009 (transactions self-inverting); residual sub-questions: undo as transaction vs. ref operation, revert of buried transactions (blocked on #34), strictness, sugar | database.md | partially decided (ADR-0009); residual sub-questions discuss |
| 36 | Golden test for metric conformance: mechanism for verifying browser rasterization against the published text metrics and wrap rule (ADR-0010); blocked until a rendering engine exists to probe | browser.md | defer until renderer exists |
| 37 | Z escape hatch: whether a float-above-siblings z-order escape is ever needed beyond ADR-0010's painter's algorithm. Expected: no — the drag ghost is browser-side local feedback | browser.md | discuss, expected close as no |
| 38 | Text-editing event detail: which raw events stream in the view-mediated text-editing gesture, coalescing rule, and how provisional edits reconcile with authoritative renders (ADR-0010) | browser.md | discuss, then ADR |
| 39 | Capture-set event vocabulary: which event kinds exist for `ui.section` capture sets, and the keyboard focus model (remaining sub-question of #12, ADR-0010) | browser.md | discuss, then ADR |
| 40 | What does the time model expose — instant/duration/civil? One clock, one zone? How do instants interoperate with UUIDv7 tx ids? | stdlib.md | discuss |
| 41 | Structured text shape: block tree schema, inline markup, relation to views; resolves #16 | stdlib.md | discuss, then ADR |
| 42 | **Resolved** (ADR-0016; stdlib.md "Errors"): standard error values are box values — `db.error` is the enum-type schema (extends `db.type()` via `db.schema.extends`; one requirement, the predicate-typed `db.error.message` attr, implemented per case as a `[msg, err]::` predicate — the interface-method pattern; message computed, never stored). Initial cases at ADR-0016 time, each a `db.schema(db.error())` case extending it via `db.schema.extends`: `db.error.not_found` (`[value()]`, the sought value), `db.error.type_mismatch` (`[string(), string()]`, expected/received type names), `db.error.unhandled` (`[value()]`, the original thrown value, the top-level boundary case), `db.error.wrapped` (`[value(), value()]` — slot 0 context, slot 1 the wrapped error); `db.error.parse` joined the enum later via #43; diagnostics resolved in stdlib.md "Parsing" (#43); `db.error.does_not_exist` (dispatch miss, ADR-0022(d) as amended), `db.error.constraint` (write stand-ins, phase ⑤), `db.error.ambiguous_clause` (multiple DB-resident clauses at one (name, arity), ADR-0025 stage 1), and `db.error.multiple_solutions` (the lift converters' determinism assertion, stdlib.md "Booleans, options, and results") joined when concrete need appeared | stdlib.md | resolved |
| 43 | **Resolved** (in place, stdlib.md "Parsing"): `span` is a stdlib box value — db.shape([int(), int(), int()]): byte offset (0-based), line and column 1-based in bytes (LF separator, no normalization, tabs one byte; a point, ranges deferred); parser values are boxes wrapping a clause ([rest, out]::) — deterministic, at most one solution; combinators parser.succeed/fail/literal/map/seq/alt/many and parse.run; parse failure is the ok/fail result reading carrying the standard error db.error.parse (db.shape([span(), string()]) — failure span, expected description), a value not a throw; the diagnostic value is decided (db.shape([string(), span()]) — message + span; severity deferred) | stdlib.md | resolved |
| 44 | **Resolved** (uuid portion; ADR-0019; stdlib.md "Uuids"): no `uuid` primitive type — a uuid value is a 0-item box whose tag is the uuid, inheriting box equality/ordering/groundness; generation vocabulary `uuid.of(out, bytes)` (ok/fail for 16 bytes), `uuid.parse(out, s)` / `uuid.format(out, u)` (canonical RFC 9562 form), `uuid.now(out)` (UUIDv7, nullary, a `use` effect); box-literal syntax cannot denote a uuid box (heads come from `db.ident`), so construction is via the generation predicates; no schema membership — no `uuid()` type expression, verification via the checked conversions (by convention, 0-item boxes are uuid values). The `bytes` literal syntax resolved under #29 (ADR-0027) | stdlib.md | resolved (uuid portion; ADR-0019) |
| 45 | **Resolved** (in place, stdlib.md "Booleans, options, and results"); landed: yes — `option`/`result` values exist as the `ok`/`fail` value triple, overloaded by arity (boolean / option / result readings), with lift converters `boolean`/`option`/`result` and exactly-one-solution semantics (multiple solutions of a lifted predicate are an error, thrown as `db.error.multiple_solutions(count)`). The converters are DB-resident glossary clauses, never builtins: `boolean` counts a plain wrapped predicate (the `test.ok` convention); `option`/`result` count the predicate applied with a prepended value slot (`apply([value], predicate)` — partial calls bind out-first, 0-item boxes call named clauses with the slot); `result` reifies any throw as `fail(error)` through the catch-all handler, determinism assertion included. Current working names | stdlib.md | resolved |
| 46 | **Resolved** (in place, stdlib.md "Geometry"): `point`/`size`/`rect` as plain box values, `rect` stored origin + size; component-wise arithmetic (`point.add`/`sub`/`translate`, `size.add`/`sub`/`scale`), boolean `rect.contains.*`, `rect.intersect` (ok/fail) and `rect.union` (bounding box); `point`→`ui.position` and `size`→`ui.size` are structural value copies (`ui.position.of`, `ui.size.of`); `rect`→`ui.rect` deferred (ui.rect is a protocol entity, not a value); transforms out of scope | stdlib.md | resolved |
| 47 | **Resolved** (ADR-0018; stdlib.md "Random"): randomness is a `use` effect with no generator value — `random(float())` and `random.in_range(int(), range())`; seeding and splitting are handler-implementation concerns | stdlib.md | resolved |
| 48 | First-class stream value vs. predicate convention for producers | stdlib.md | discuss |
| 49 | **Resolved** (in place, stdlib.md "Strings"): graphemes are the user-facing unit (`string.length` counts grapheme clusters, `string.graphemes` enumerates them); segmentation is pinned to UAX #29 as of Unicode 17.0.0 (engine-side via `unicode-segmentation` 1.13.x; the pinned Unicode version is part of the language contract); equality is byte-exact — no normalization, which is deferred, not rejected; UTF-8 is the canonical bytes↔text encoding (`string.utf8.encode` always succeeds, `string.utf8.decode` is `fail()` on invalid bytes); strings stay an opaque primitive with an operation vocabulary, never a list of graphemes | stdlib.md | resolved |
| 50 | Does `catch` extend to schema-membership matching — a clause head naming a schema (`db.error(err)`) matching any thrown value whose box head is a member case? Plain unification is case-exact (a thrown box's head entity is the case, not the enum), so enum-wide error catching waits on this; exact-case and bare-variable catches work today (ADR-0016) | language.md | discuss |
| 51 | **Resolved** (ADR-0017): the enumeration primitive is `range.to`/`range.through` — one entity, two readings (predicate in call position, value in box position, disambiguated by arity); `range.to(out, min, max)` is half-open `[min, max)`, `range.through(out, min, max)` inclusive and predicate-level convenience only; the retired arithmetic range clauses are superseded (see the ADR); conformance needs no new rules (existing schema-membership + `db.shape` composition); infinite ranges (`_` bounds) iterate only under `collect_while`/cancellation, with the partially-ground value form pending interpreter-phase confirmation | language.md | resolved (ADR-0017) |
| 52 | Planner statistics for `db.query` join ordering: per-attr cardinality as maintained derived data vs. computed on demand; estimate staleness across transactions. Correctness never depends on statistics — only reorder quality does (ADR-0021) | database.md | discuss |
| 53 | Pattern vocabulary scope for the planned query interface: which filter predicates over bindings join the vocabulary (comparisons, `type.check`); whether negation and aggregation exist as patterns or are left to predicate composition and user clauses (ADR-0021) | database.md | discuss, then ADR if negation/aggregation land |
| 54 | Self-hosted planner: the planner as an in-language predicate the engine calls with (patterns, exposed statistics), shipping an engine-default planner — planning as code-as-data without changing the ADR-0021 contract | database.md | discuss; not needed for v1 |
| 55 | AVET non-retro-indexing and the (·,a,v) shape: the attribute+value pattern answers from AVET when declared, but AVET holds datoms only from the attr's declaration on — pre-declaration values are invisible to that shape (the gap the `db.constraint.unique` lookup-backstop union covers); accept as documented (Datomic-style), retro-index on declaration, or serve the shape from AEVT+filter always (ADR-0021) | database.md | discuss |
| 56 | Ordering vocabulary beyond numeric comparison: the standard-order predicate family (`ord.cmp(compare, a, b)`, `ord.min(min, a, b)`, …) over the type-tag-first value ordering used for map keys, indexes, and collections, and string-comparison predicates following collation rules rather than code-point order — the infix comparison operators are numeric by decision (ADR-0024) | stdlib.md | discuss |
| 57 | Inline-clause free-variable capture: comprehension and inline-clause bodies are wholly clause-local — free names mint fresh variables that never co-refer with the enclosing scope (pinned by plan: the collect's whole-tree alpha-rename would detach any shared alias, and the glossary loader compiles stored clauses the same way), so stored-clause vocabulary over arguments is blocked — the stdlib's derived list/map vocabulary (e.g. `map.values` as `[v for map.item(k, v, m)]` inside a stored clause) is engine-side until this is decided, and `apply` throws on a clause *value*; what capture semantics should inline clauses have — stay clause-local (status quo), value-capture at collect/construct time, explicit capture lists? | language.md | discuss, then ADR |
| 58 | **Resolved** (ADR-0028; stdlib.md "Bytes"): the bytes operation family — byte-indexed vocabulary `bytes.length`/`concat`/`at`/`slice` (the lists/maps failure convention inherited; `at` yields int 0–255; `slice` half-open with exact bounds, no clamping) plus the interchange encoding pairs `bytes.hex.encode`/`decode` (canonical lowercase, case-insensitive checked decode, no `_`) and `bytes.base64.encode`/`decode` (RFC 4648 basic, strict canonical decode — no whitespace, padding required, non-canonical trailing bits rejected), checked decodes riding the ok/fail reading; encodings named by the data, never the carrier; empty-bytes closure throughout; no comparison vocabulary (the total ordering is the comparison; #56 owns ordering predicates); deferred: search, reverse index, `bytes.of`, split/join, bitwise, URL-safe base64, digest | stdlib.md | resolved (ADR-0028) |

## Architecture Decision Summary

The core (language + DB engine + view logic) is planned as a platform-neutral Rust crate. Deployment — a Rust server with a JS client, versus the Rust core compiled to WASM running in the browser — is deliberately deferred. See [ADR-0001](adr/0001-architecture-deferred.md) for the comparison, recommendation, and decision criteria.
