# ADR-0062: The web REPL — `repl.session` state, typed session commands, boundary-performed evaluation, and `repl.session.view`

- **Status**: Accepted
- **Date**: 2026-12-02

## Context

The REPL is the prototype's interactive surface (ADR-0022(f): the top level is a predicate, solutions enumerated with the `;` protocol) but it exists only as the CLI loop — stdin in, stdout out, the evaluation machinery (`parse_top`, `lower`, `machine.ask`, the definition transaction) callable from nowhere else. The browser app has everything else: views that render values, morphs that carry them, typed commands that gate mutations (ADR-0059), and a driver that turns gestures into transactions. The natural next consumer of that machinery is a REPL morph: a session entity holding the transcript and interaction state, a view rendering it, and the keyboard loop the ADR-0053 reference field already proved.

The fork is not whether — it is where each responsibility lands. Forces bearing on it:

- **State lives only in the database.** The CLI REPL's buffer, its solution cursor, and its transcript are process-local; a web REPL must put them in the log or lose them on reload. The no-provisional-edits stance (ADR-0053) already ruled the keyboard loop's shape: every visible character arrives through the machine, one command per keystroke.
- **Commands gate mutations** (ADR-0059): a view handler that writes with `db.transact` by hand duplicates the retraction discipline per clause and bypasses typed intent. The editor's write helper predates the vocabulary; its follow-up note ("the editor wants buffer-edit commands") names the debt.
- **Evaluation is not a pure expansion.** A submitted goal reads the checkout, but it also enumerates solutions — an interactive, effectful, potentially infinite process — and may itself transact (defines, `db.transact` inside the goal). A `db.command.batch` clause is pure and single-solution; the evaluation cannot be one.
- **There is no in-language parse.** `string.render` is the writeq half of the round-trip contract; the read half (`parse_top`) is engine-only. Until that changes, assembling a goal from stored source text is a driver act.
- **The `;` protocol parks a choicepoint.** The CLI holds a live `Solutions` across prompts. A parked choicepoint is machine task-table state; it cannot cross an in-language call boundary — there is no "run this goal and hand me the rest of the stream" primitive. Whatever the design, interactive enumeration is driven from outside any single in-language invocation.

## Decision

### 1. The session holds state; the transcript is entry entities

`repl.session()` is the schema of the session entity — the line being typed and the shell's memory:

- `repl.session.input` — the input buffer (string, one);
- `repl.session.caret` / `repl.session.anchor` — the grapheme indices (ADR-0053's selection model), session-scoped so every window presenting the session sees the same line;
- `repl.session.env` — the binding environment, a map (name → value), one (decision 3);
- `repl.session.seq` — the transcript counter (int, one).

The transcript is **not** an attr on the session — a growing list value is rewritten whole per append (the ADR-0009 retract-plus-assert discipline, quadratic over a session, and one giant value in every index). It is a set of **`repl.entry()` entities**: `repl.entry.session` (ref), `repl.entry.seq` (int — the order), `repl.entry.kind` (enum-type schema over `repl.entry.input()` / `repl.entry.output()` / `repl.entry.error()`), and `repl.entry.value` (the structured value — the submitted source string for input entries; a bindings map for a solution step; the wrapped `db.error.unhandled` payload for errors; `ok()` / `fail()` and drained `log` lines as output values). Values are stored structured, never pre-rendered: the view renders through `string.render`, so the log stays re-renderable data and the round-trip contract's exemptions stay the only rendering caveat.

One caveat pins the constraint shape: `db.constraint.unique` is global per attr, so `repl.entry.seq` cannot be unique-constrained — two sessions would collide on seq 1. V1 runs one seeded session (demo data, stable pinned id per the ADR-0058 seed-once discipline, presented by a `repl.session.view` morph — chrome placement natural: a terminal is viewport-fixed), and ordering rides the counter each appender advances; multi-session compounds the key or revisits the constraint vocabulary when it arrives.

### 2. The interaction vocabulary is typed commands

Every interactive write is a subject-first `db.command()` member with a pure `db.command.batch` clause (ADR-0059's shape), executed by the view handler through `db.command.execute`:

- **`repl.session.edit(session, buffer, caret, anchor)`** — one keystroke's state update: the ADR-0053 write helper's retracts-and-asserts as one op-tagged batch, the ADR-0009 explicit retraction and the no-op suppression both free. One keystroke, one command, one transaction — the no-provisional-edits stance unchanged.
- **`repl.session.submit(session, entry)`** — the Enter commit: appends the buffer as an `input` entry (seq = counter + 1, computed purely in the batch), clears the buffer, advances the counter. Decision 4 performs the evaluation; this command only records the intent.
- **`repl.session.next(session)`** — the `;` intent. Its expansion is empty (the no-op suppression commits an empty stamped transaction — the resize precedent), and that is the point: the log records that another solution was requested, and decision 4's transactions answer it.

`submit` takes an `entry` item because this is the **first command vocabulary that creates entities**: `uuid.now` is a send (the entropy base handler, ADR-0018/0019), and a batch clause is pure — it cannot send. So the executing view mints the entry id at gesture time and hands it in, the ADR-0059 view-as-application-service division applied to identity. Entity creation by command is now a pattern, not a special case: mint at the gesture, pass in the items.

### 3. The environment is SWI-style: persistent bindings, seeded goals

`repl.session.env` makes the REPL a live environment instead of a print loop. The semantics are SWI's:

- Each submitted goal is **seeded** — the env's bindings unify into the goal's same-named variables before evaluation, so `X = db.query(...)` then `db.query.view(X)` works, and resubmitting a line re-poses it against the bindings it produced.
- Each **accepted** solution updates the env with that solution's bindings (merged, same-name replaces): taking a solution by pressing Enter again is accepting its bindings, and `;`-walking a goal re-binds per step.
- Only **ground values** enter the env (the store's ground-before-assert discipline); a variable bound to a variable renders as its placeholder and stays out.
- Rebinding against a conflicting binding simply fails (unification — the Prolog-honest reading; Erlang-shell error-and-`f()` semantics rejected). A `repl.session.forget` vocabulary is the named follow-up, not v1.

### 4. Evaluation is boundary-performed: the driver answers what the commands ask

The evaluation itself is **not** in-language — there is no in-language parse, and even with one, a parked choicepoint cannot cross an in-language call boundary (no spawn-a-goal primitive exists). So the seam is the one ADR-0049 already drew:

- The **driver observes the committed command stamps** (`db.tx.command` — the same seam as the pan commit's driver handling, triggered by typed intent in the log rather than a routed event). On a `repl.session.submit` stamp it parses, lowers, seeds the env, and asks; on a `repl.session.next` stamp it drives the parked stream one solution further. The submitted source rides the input entry's stored value — the submit batch has already cleared the buffer attr, so the entry is the only honest reading of the intent. Parking is a machine-level detach: the stream's per-query execution state moves off the live fields (`park`/`resume_query`), so an event delivery's handler ask — which resets them — cannot destroy a waiting stream, and the parked tasks keep their spawn snapshots per ADR-0045 decision 6.
- Each result step lands as one **boundary-internal transaction** (ADR-0049 decision 5 — the environment acting as operator), appending the solution/error/output entries and carrying the env update in the same transaction. The goal's own effects — defines (ADR-0048's one-transaction path, still boundary-internal), `db.transact` inside the goal, `log` output — run through the ordinary machinery mid-evaluation, exactly as in the CLI; the goal's writes stay policy-interposable command sends.
- The result transactions stamp **`repl.session.eval(session, entry)`** — a registered `db.command()` member whose expansion is deliberately empty. Requiredness forces the shape (ADR-0020: `db.command.batch` is `attr_required`, so a batch-less member cannot register); the empty batch is honest: the command's work is performed at the boundary, and the stamp links every result transaction to its input entry. `submit`/`next` stamp their own intent transactions; `eval` stamps everything they precipitate — one input entry, one evaluation, however many `;` it took. Undo (T5.3) reads the whole session as intent: input, evaluation, and the goal's own writes, each a stamped transaction.
- The **first solution takes the same path** as the rest: the handler never applies the goal in-language, so there is no two-regime split (a first solution in-language would park an unreachable remainder and force `;` to re-run — duplicating effects). Asymmetry is avoided by keeping all enumeration boundary-side.

### 5. The `;` protocol is Enter-again; the parked stream is volatile

- **Enter on a non-empty buffer submits; Enter on an empty buffer — or after solutions are pending — requests the next solution.** Terminal muscle memory, and it keeps the field one key for everything.
- **Continuation is view-side.** The CLI's completeness heuristic (unbalanced brackets, unterminated strings, `::`/`try` without `end`) is pure character arithmetic; it ports to a pure glossary predicate (`repl.session.view.needs_continuation(buffer)`), so the handler decides Enter-means-newline versus Enter-means-submit in view code, the check drained through a collection before the branch (the single-solution dispatch discipline's collection half: a user-clause try condition leaves the scan's parked alternatives stepping at the write send's detour, where a second solution flows through the then-branch on its spawn snapshot — the search must be exhausted before the first effect). When the parse builtin lands (decision 6), the heuristic upgrades to a real parse with an incomplete-vs-invalid classification; until then the ported heuristic is the contract.
- **The stream is volatile.** The driver holds the parked `Solutions` across drives — the CLI precedent, the same machine — but a reload rebuilds the machine from the log, and the cursor cannot resume: the log records which solutions were enumerated (derivable from the entries), but re-driving a dead stream would re-run the goal and duplicate its effects (`random`, `uuid.now` — effects do not replay). So after a reload, `;` is a no-op and re-submission is the way to walk the solutions again. Accepted divergence, pinned here so it is not rediscovered; the transcript itself survives reload intact — it is log data.

### 6. The view is `repl.session.view()`; parse is anticipated, not required

**`repl.session.view()`** is the standard view (beside `db.command.view`, `db.query.view`, `db.entity.view`); the session data lives in `repl.*`. Render (pure, ADR-0054's discipline): the card, the transcript bands at the 16-logical-pixel body band — input entries prefixed `> `, solution bindings as `name = value` lines, errors toned through the seeded message clauses — and the input line at the bottom, buffer text plus the `ui.caret` prop (ADR-0053). Capture `{pointer.down, pointer.move, key}` — the reference field's set, the press winning per the authoring rule — with the click-to-focus policy (`ui.focus` on `pointer.down`). Handle: the single-solution try-chain dispatch (ADR-0053's one-clause discipline — effectful dispatch is single-solution by construction): keys to `repl.session.edit`, Enter per the continuation predicate to `edit`/`submit`/`next`. Pure render re-runs per quiescent batch, so appended entries appear with no view-side knowledge of the driver. V1 shows the last page of the transcript, clipped; scrollback browsing waits on the in-morph scroll gesture.

The **parse builtin is anticipated, not blocked on**. The design isolates it behind one seam: entry values stay raw source (source is truth — the ADR-0007 derived-data stance; parsed forms are derived and stay unstored), and the eval assembly is the only parse-dependent part, so landing parse later is a migration of one hook, not a redesign. What parse changes when it lands, stated so the follow-up ADR inherits the analysis: parse errors move in-language (the handler pre-parses and records the error entry itself — the driver drops out of the error path); the continuation heuristic upgrades to real parse; defines can migrate onto the command flow (a `db.command.batch` computing ADR-0048's datoms from a parsed head and clause value — making REPL defines policy-interposable, an amendment to ADR-0049 decision 5's boundary-internal list); and the parked-stream boundary does **not** move — no parse design changes the fact that interactive enumeration is boundary-driven. What that ADR must deliver for the REPL: purity (batch clauses and renders may call it), the ok/fail result shape (ADR-0028's checked-decode convention — parse failure is an expected condition, fail, never throw), structured errors (spans, incomplete-vs-invalid), a runnable form plus the named-variable table in appearance order (env seeding and binding output both consume it), and goal/definition scope classification. Decided in [ADR-0063](adr/0063-string-parse.md): `string.parse` with the goal-as-clause form (the named variables are the clause's parameters), the incomplete/invalid engine classification, and the define migration onto the command flow.

> **Amendment (2026-12-07, [ADR-0093](0093-view-punning.md)):** decision 6's `repl.session.view` merged into the `repl.session` schema entity itself — a schema entity is its own default view — and the cell extra data moved into the schema namespace as `repl.session.cell`. The render/handle split and the typed-command flow are unchanged.

## Consequences

**Easier:**

- The REPL is ordinary vocabulary: a session is an entity, the transcript is queryable datoms, and the whole interaction history — keystrokes, submissions, solutions, goal writes — is a stamped, undoable, multi-window-converging record. T5.3's undo reads it as intent with no REPL-specific machinery.
- The keyboard loop reuses the proven gesture stack end to end: ADR-0053's capture set, focus policy, caret prop, and dispatch discipline; ADR-0059's command flow; ADR-0049's two write paths. No new protocol, no new event kind, no new effect.
- Evaluation is one seam. When parse lands, the driver's assembly becomes glossary code without touching the schema, the stamps, or the stream contract.

**Harder:**

- The driver gains a second observed-stamp behavior (beside pan handling) — a small but real coupling between the driver and this vocabulary's head idents; the doc view and audit see `repl.session.eval` as a command whose expansion is empty, which needs its doc to explain (the stamp-only role).
- Per-solution transactions are chatty: a thousand-solution goal walked by `;` is a thousand transactions. Accepted — transaction granularity is handler policy (ADR-0053's ruling), the entries are the transcript, and the alternative (batched appends) breaks the per-step env and cursor story.
- Two windows typing into one session interleave keystrokes per transaction — a shared terminal, not per-window composition. Accepted for v1; per-window buffers would be a session-per-window story instead.
- The volatile stream is a visible divergence between live and reloaded sessions: `;` stops answering after reload until re-submission.

**Follow-up work this creates:**

- The glossary entries: the `repl.session` / `repl.entry` schemas and attrs, the four command heads, the entry-kind enum, `repl.session.view.needs_continuation`, and `repl.session.view` itself — validator-checked, with executable `test()` attrs for the command batches.
- The driver hook: stamp observation, parse/lower/seed/ask, per-step transaction appends, stream parking; the driver tests drive the loop the way the editor gesture tests do.
- `repl.session.forget` (and possibly a clear-transcript command) as the env-management vocabulary.
- The parse builtin ADR — with this record's decision 6 as its requirements input, and the defines-onto-the-command-flow migration as its biggest consequence.
- In-morph scrollback once the scroll gesture grows a morph-local form; undo of an evaluation (reverting the eval transactions without un-asking the goal) rides T5.3's general answer.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
