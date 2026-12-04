# ADR-0063: `string.parse` — the in-language read half of the round-trip contract, the goal-as-clause form, incomplete-vs-invalid classification, and the define migration onto the command flow

- **Status**: Accepted
- **Date**: 2026-12-02

## Context

`string.render` and `string.display` are the write halves of the round-trip contract — any value renders to source, ready for `parse_top` — but the read half is engine-only: parsing lives in `parse_top` (called by the CLI REPL, the loader, and the driver's evaluation hook), and nothing in-language can parse. ADR-0062 decision 6 anticipated the builtin with pinned requirements (purity, ok/fail, structured errors, runnable form plus names, goal/definition classification) and named what it would change: the REPL's Enter decision, the in-language parse-error path, and the define migration onto the command flow. The REPL vocabulary and driver hook (ADR-0062's implementation) are landed, making this the last piece of workplan 8.8.

The front end's shape fixes the design space. `parse_top` recovers at separators and returns `Vec<Spanned<Ast>>` with `ParseError { span, message }` — spans are byte offsets (ADR-0030), and ran-out-of-input failures are detectable today only by convention (an empty span at end-of-input, "found end of input" message texts scattered across the parser and lexer). `lower` turns the items into one flat conjunction predicate plus the named top-level list — first-occurrence order, `_` placeholders excluded, repeated names deduplicated. A named clause literal in predicate position lowers to `Predicate::Define`, which performs the ADR-0048 definition transaction when the machine runs it — how a REPL define works today, boundary-internal per ADR-0049 decision 5's two-path split.

Forces bearing on the shape:

- **Batch clauses are pure and single-solution** (ADR-0059), and a zero-solution expansion is a silent veto — so a batch that parses must never gate its datoms on the parse succeeding: the transcript records what was typed, malformed or not.
- **A parked choicepoint cannot cross an in-language call boundary** (ADR-0062 decision 4): whatever parse produces, interactive enumeration stays boundary-driven. Parse changes who can assemble a goal, not where solutions are enumerated.
- **Resolution must be pure for parse to be pure.** ADR-0023 already made it so: written names resolve through the committed `db.ident` records (forward hit) with the UUIDv5 derivation as the deterministic fallback — reading never requires recording. The CLI's lowering takes `&mut Idents` out of habit; the recording habit is a CLI-loop concern, not a semantic one.
- **Values already carry the stored variable shape.** Id-carrying varrefs (`VarId::scoped` — the ADR-0059 decision 5 disjoint id space) are ground, storable, decode-round-trippable values, and `apply`'s dynamic form executes clause values by re-embedding ("every re-embed renames, which makes the stored ids safe"). A parse product in the stored form is therefore executable in-language with machinery that already exists.

## Decision

### 1. `string.parse(result, source)` — the pure read half

A static builtin beside `string.render`/`string.display` — not reserved (reservation gates effect heads; parse reads the string and committed ident state, performs nothing). Output-first (ADR-0006), one result slot carrying the ADR-0028 checked-decode convention: `ok(form)` / `fail(error)`. **Parse failure is an expected condition — fail, never throw.** Identical source against identical checkout state parses to an identical result.

The result union has four shapes:

- `ok(string.parse.goal(clause, names))` — the buffer is a goal;
- `ok(string.parse.definition(name, clause))` — the buffer is exactly one definition item;
- `fail(db.error.parse.incomplete(message, span))` — the failure is exhaustion: more input could fix it;
- `fail(db.error.parse.invalid(message, span))` — everything else: no continuation can.

`span` is a `[start, end]` byte-offset list (ADR-0030's pinned units); `message` is the parser's existing error text. The two `db.error` cases join per ADR-0016's cases-join-when-need-appears — the producers now exist — each with its own `db.error.message` clause so the transcript renders it through the seeded message walk. Multi-error recovery stays engine behavior: the fail value carries the first error.

### 2. The goal form: the named variables are the clause's parameters

A goal lowers to a **clause value `clause(params, body)`** — the loader's serialization shape, capture-pairs list included — whose `params` are exactly the named top-level variables as stored varrefs, in first-occurrence order, positionally aligned with `names` (the strings; `_` excluded, deduplicated). This is the execution interface, not just packaging:

- **Env seeding is apply's argument list.** The caller builds one arg per name — the env's binding where present, a fresh variable where not — and `apply(args, clause)` unifies them against the params; a solution's bindings read back in those same args. ADR-0062 decision 3's SWI semantics (seed by name, accepted solutions re-bind) cost zero new machinery.
- **Goals and definitions are the same value type.** A goal is the clause with the named vars as parameters; a definition is the clause with its written parameters. Both are the stored form: `string.render` round-trips them (the id-carrying-varref exemption the standing one), `db.datom` reads them, the bytecode cache keys on them — parsed code is stored code, the code-as-data stance end to end.
- **The parked-stream boundary does not move.** `apply` runs inside one invocation; `;` stays boundary-held. Parse changes who assembles the goal, never where solutions are enumerated.

### 3. Definitions carry the name, not an id

A goal _calling_ an unrecorded name has a defined reading — the ADR-0023 v5 fallback, dispatch throwing does-not-exist — but a definition _site_ creates the record, so there is nothing to resolve to. `string.parse.definition` returns the head's name string (and the clause value); identity belongs to the define path (decision 5).

### 4. Incomplete vs invalid is an engine classification

`ParseError` gains an explicit **`incomplete` flag**, set at every ran-out-of-input site — expect-EOF, expression-EOF, unterminated bracket/map/`end`, unterminated string and escape. **Incomplete ⟺ exhaustion** (the prefix could still parse); **invalid ⟺ everything else** (`foo(1))` is invalid, `foo(1` is incomplete). The classification fully subsumes the CLI's `needs_continuation` heuristic — all four of its cases (unbalanced brackets, unterminated strings, `::`/`try` without `end`) are exhaustion failures the parser now reports structurally. The parser's recovery-at-separator behavior is unchanged.

**One form per buffer**: a goal (zero or more plain items, conjoined; lone data terms discarded per the lower rule) or exactly one definition item. A buffer mixing the two — today a conjunction whose `Predicate::Define` registers mid-run — fails invalid: the REPL's real sequences are separate submissions, and multi-item files are the `:load` surface, which stays engine-side (glossary entries, `db.doc`, `db.id` — a file-parse surface and AST-as-data tooling forms are deferred, not decided against).

### 5. The define migration is decided here: REPL defines join the command flow

`repl.session.define` is a typed command (ADR-0059's shape, subject the session) whose pure `db.command.batch` computes ADR-0048 stage 3's exact datoms from the parsed name and clause value: the `db.ident` record for the head (the recorded entity when the name is taken — define replaces the arity family on the same entity; its UUIDv5 derivation via `uuid.derive` when unrecorded — ADR-0023(b)'s create-by-writing rule, the language surface of the derivation, and the id the engine's define transaction already records, so a recursive define's parsed self-calls co-refer with the record without any identity machinery), ident records for missing namespace prefixes (ADR-0047's batch-local existence constraint; the prefix walk as its own glossary helper), the `predicate()` clause assert, and the arity-family retracts. Identical re-definitions stay no-ops (the batch suppression). The engine's `Predicate::Define` arm remains the CLI's path; the web REPL's defines ride the command.

**This amends ADR-0049 decision 5**: REPL defines leave the boundary-internal list (which keeps boot seeding, `:load`, and the glossary test runner) and become **policy-interposable** — a `provide` on the command's commit head vetoes or redirects definitions like any write. The accountability story completes: every REPL act — keystroke, submission, solution step, now definitions — is a stamped, auditable command.

### 6. The REPL migrates: real parse at Enter, in-language error entries, the scanner retires

- **Enter's decision is the real parse** (ADR-0062 decision 5's upgrade): parse ok → submit; parse incomplete → insert the newline; parse invalid → submit anyway, so the error lands in the transcript. The ported heuristic's whole job is done by the parser's own classification; `repl.session.view.needs_continuation` and the `repl.session.view.scan.*` vocabulary **retire** with their tests — dead vocabulary is debt.
- **Parse errors leave the driver**: `repl.session.submit`'s own pure batch parses the buffer — parse-ok appends the input entry as today; fail-invalid appends the input entry **plus** the error entry carrying the structured `db.error.parse.*` value. The no-veto rule is structural: the batch branches on the classification and records both readings of the intent; it never gates the input entry's append on the parse succeeding. The driver's parse-error path becomes defense-in-depth (the driver still re-parses at evaluation — the entry value is the truth, and determinism is re-verified, not trusted).
- The CLI's loop is unchanged in v1 — its heuristic works and its defines are boundary-internal by construction; adopting the classification for its continuation prompt is optional convergence, not required.

## Consequences

**Easier:**

- The round-trip contract closes in-language: `parse(render(v))` becomes testable as ordinary glossary tests, and the inspector, source view, and editor tooling get value↔source conversion without the driver.
- The REPL's Enter decision is the real parser; the scanner's character arithmetic and its enter-drain discipline (the collection-before-effect workaround ADR-0062 decision 5 pinned) retire with the code that needed them.
- Parse errors are structured, message-table-rendered data — the transcript's error entries carry typed values instead of pre-formatted strings, and the driver's error path shrinks to defense.
- Definitions are policy-interposable: ADR-0049's accountability story covers the last boundary-internal REPL act, and undo reads a define like any typed command.
- The write gates' groundness reading sharpened: the decodes' old premise — "varrefs-as-data have no producer, so any surviving var leaf is unmaterialized" — retired with the migration, and the scoped/live id space (ADR-0059 decision 5) became the discriminator (a scoped leaf is parsed code, storable; an unscoped leaf an unmaterialized trail, still rejected). Without it, a code-carrying typed command could never commit — the engine's own define transaction already stamps the same shape.
- Goals and definitions share one value type — the stored form — so parsed code is `db.datom`-readable, `string.render`-printable, cache-keyable code with no new representation.

**Harder:**

- Every ran-out-of-input site in the parser and lexer must set the flag — a standing invariant on parser edits, policed by drift tests (the retired heuristic's four cases become the classification test matrix before the vocabulary goes).
- Parsed goals embed varrefs in user-visible values: printed forms lean on the id-carrying-varref exemption, and presenting a goal's bindings by name needs the `names` list as context — presentation, not data.
- Two define paths until the CLI converges (the command flow vs the engine's `Predicate::Define` arm) — documented divergence, same datoms by construction.
- One-form-per-buffer is a restriction relative to today's mixed buffers; the CLI keeps its behavior, `string.parse` classifies the mixture invalid.

**Follow-up work this creates:**

- The parser change (the flag, the classification drift tests), then the glossary entries: `string.parse` with the result and error constructors, the two `db.error.parse.*` cases with message clauses, and `repl.session.define` with its executable batch tests (the ADR-0048 datom list computed from a parsed definition).
- The REPL migration: the enter clause onto `string.parse`, the submit batch's classification branch, the scanner retirement, the driver's defense-only re-parse.
- The CLI's optional adoption of the classification; the file-parse surface (`:load` in-language) and AST-as-data tooling forms as separately-scoped futures.
