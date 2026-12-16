# ADR-0059: Typed commands — the `db.command` vocabulary, `db.command.view`, and command context

- **Status**: Accepted
- **Date**: 2026-11-30

## Context

ADR-0049 landed the approval flow and reserved the typed-command case: "future typed commands stamp their command box ... a typed command is a value whose handler interprets it, and the database records the box". Nothing interpreted boxes yet. Every view that wanted to mutate state spelled its writes by hand against the generic write — the demo's board link and the inspector's home button each duplicated the same read-then-clear-then-reassert dance, three transactions per navigation, the ADR-0009 discipline spelled out per handler. And the UI had no general control: a button was per-view code.

Two design questions had to be answered together:

- **What is a typed command?** A command is already a value (ADR-0049 decision 3); what makes a _vocabulary_ of them — how a box names its transaction, where the expansion lives, what the log records.
- **Whose context is it?** Navigation acts on "the screen presenting this button" — but the screen is not part of a button's identity. Should a button's stored command carry the screen id (a complete command in UI data), or should the stored command be partial with the view completing it at gesture time?

Forces bearing on the context question, with the CQRS / DDD / event-sourcing literature as prior art:

- In CQRS, a command names its intent **and its target aggregate** — the aggregate id is part of the command, and an _application service_ constructs the full command from the gesture context (which view, which selection, which window). The UI layer never stores half a command; it _composes_ one.
- In event sourcing, the log records complete facts. A partial intent is authoring data, never a log record.
- In Mentaculus the corresponding split is already structural: `ui.morph.value` is UI data (a lens, re-parentable, seeded once); `db.tx.command` is the log (truth, stamped per transaction, read back by undo). Storing a complete command in the morph would duplicate context the parent chain already carries — and go stale the moment the morph is re-parented or the same view is presented elsewhere: the button would navigate the screen it was _authored on_, not the screen it is _on_.
- The subject slot is a settled convention: ADR-0006 puts the primary subject first (`ui.screen.navigate(screen, board, params)`). "Subject missing" is therefore a _detectable_ shape — a box one item short of its vocabulary's arity.

Forces bearing on the machinery:

- The expansion (command box → transaction batch) must be **pure** — the same discipline as `ui.view.render` (ADR-0054): reads the checkout, writes nothing. That is what makes a command inspectable before it commits and deterministic to expand.
- The expansion must be **single-solution** — ADR-0049 decision 4's one command, one transaction. A naive `apply` in predicate position would commit one transaction per expansion solution (writes are effects; the multi-clause search is a generator — the ADR-0053 discipline).
- The engine cannot expand a command inside the send: the base handler runs mid-send, and `Machine::ask` resets task state — a nested clause application from handler code has no machinery. Expansion must happen _in-language_, with only the commit engine-side.
- The commit must stamp **the command box**, not the batch — ADR-0049 decision 3's typed case. The generic write stamps what it is given; a typed commit needs its own reserved head on the `log` mechanic.
- The batch must carry **ops per datom**. ADR-0009 made retracts explicit: a cardinality-one update is retract-plus-assert in one transaction, but `db.transact`/`db.retract` carry the op in the _head_, uniform per call. One command, one transaction therefore needs batch items shaped like the stored datom minus its transaction slot — `(op, entity, attribute, value)`.

## Decision

### 1. A typed command is a box whose head is a `db.command()` member implementing `db.command.batch`

The `db.command` schema (the message-that-becomes-a-transaction entity, ADR-0049) gains the interface-method shape, `ui.view()`'s pattern: `db.schema.attr_required(db.command.batch())` — every command implements the **expansion clause**, a predicate-typed attr whose parameters are the command box's items after an outputs-first batch slot:

```
ui.screen.navigate(
    db.schema(db.command())
    db.command.batch(batch, screen, board, params)::
        ... reads the checkout, computes the op-tagged batch ...
    end
)
```

The clause is **pure** — reads the checkout, performs nothing — so the command is inspectable before it commits and the expansion is deterministic (the ADR-0054 render discipline applied to writes). **Failure is a veto**: an expansion with zero solutions produces no transaction — silent, the head-match-commitment signal (ADR-0034). A **throw is a loud decline** — `ui.screen.navigate` with a non-map params throws `db.error.type_mismatch("map", "string")` out of `map.get`, catchable like any decline. A **multi-solution expansion is a malformed command definition** and throws — one command, one transaction (ADR-0049 decision 4), never one transaction per solution.

Batch items are **op-tagged datoms**: 4-item `[op, entity, attribute, value]` lists, the stored datom shape minus its transaction slot, with the op made data — the new `db.op` enum (`db.op.assert()` / `db.op.retract()`, 0-item boxes). This is what lets one command, one transaction carry the retracts ADR-0009 requires alongside its asserts; the generic write keeps its 3-item batches with the op riding the head. Op values are matched by name through the ident table (the base handlers' convention), so the vocabulary lives in the glossary like every enum.

The batch **suppresses no-ops**: a command whose values equal what is present emits no datoms for them — the resize precedent (the shell's same-EAV retract/assert pair nets to absence, so a no-op must not be spelled). A navigation to the presented board with the origin it already has commits an empty batch.

### 2. `db.command.execute` expands in-language; `db.command.commit` commits engine-side

The executor is a **DB-resident glossary predicate**, not engine machinery — the expansion needs `apply`, and `apply` runs in-language (`Machine::ask` resets task state, so a nested clause application from inside a send handler has no machinery; the seam the driver uses lives outside the drive):

```
db.command.execute(tx, cmd)::
    box(cmd, head, items)
    try db.datom(head, db.command.batch(), clause)
    then ok()
    else throw(db.error.type_mismatch("a db.command() value", cmd))
    end
    ... arity check against the clause's parameters ...
    list.collect(batches, [b]::
        list.append(args, [b], items)
        apply(args, clause)
    end)
    ... zero solutions: fail (veto) ...
    ... more than one: throw type_mismatch("one batch", batches) ...
    db.command.commit(tx, cmd, batch)
end
```

The collect is the determinism assertion: the expansion is enumerated to exhaustion _before_ anything commits, so a multi-solution command definition cannot commit one transaction per solution. A box short of its clause's arity — the subject-open spelling, decision 4 — throws at the executor: `db.command.execute` has no context to complete with; completion is the executing view's job. The executor is deliberately **not reserved**: a definition replaces it as policy, and the write stays gated because the commit head is reserved.

The commit is a **reserved send-through builtin** on the `log` mechanic (the generic write's mechanic, ADR-0044 decision 3): `db.command.commit(tx, cmd, batch)` — the base handler decodes the command box (a ground box headed by the command entity) and the op-tagged batch, commits exactly one transaction, and stamps it with **the command box verbatim** in `db.tx.command` — ADR-0049 decision 3's typed case, now landed: undo and audit read the intent the way it was sent. The committed transaction's id binds the outputs-first tx slot; decode errors and constraint rejections ride the existing throws (decision 7); a policy `provide` on the head interposes innermost-first — veto by failure, loud decline by throw, delegation by re-send (decision 1). In-language callers go through `db.command.execute`; the bare commit call exists for policy scopes and tests.

### 3. Context: the command stays pure; the executing view binds the gesture's context

**A command names its subject** (ADR-0006's subject-first) — `ui.screen.navigate(screen, board, params)`'s first item. **UI data may carry subject-open commands** — the box short by exactly the subject slot — and **the executing view completes them at gesture time**. This is the CQRS division of labor: the command names its intent; the executing view plays the application service that constructs the full command from the interaction context.

For the standard button the rule is concrete and arity-driven: a box one item short of its vocabulary's arity has its subject missing; the view prepends **the screen presenting the morph**, found by the new structural walk `ui.screen.of(out, entity)` — the screen itself, the board it presents, or any morph up the `ui.morph.parent` chain to either. That unifies the three scans the demo handlers had each spelled by hand (the board link's free-screen scan, the shape's parent-then-board probe, the chrome's parent read) as one predicate — single-solution under the presentation model (ADR-0055: exactly one screen presents at a time; multi-screen presentation reopens it).

The log, not the button, is truth: the transaction stamps the **completed** command, so undo and audit read what actually ran, while the stored value stays re-parentable — the button navigates the screen it _is on_, wherever that is. The event-sourcing invariant holds by construction: the log never records a partial intent; the partial command is authoring data, a lens onto completed commands.

Commands whose subject is _not_ context-suppliable are authored complete — the button executes them as-is. A subject-open box reaching the bare executor throws (arity mismatch): the REPL has no context to complete with.

### 4. `db.command.view`: the standard control

`db.command.view()` is a `ui.view()` entity whose morph's `ui.morph.value` is the command a click executes. Render: the labeled card — `ui.style.button` chrome (glossary style instance, theme-resolved at draw time), the label at `ui.doc.style.body`, the capture set naming `{pointer.down, click}` (the ADR-0055 authoring rule: a view that wants clicks must win the press). The label is extra data — `db.command.view.label`, the ADR-0054 extra-data model with the button's own vocabulary — falling back to the command head's `db.ident` name, so a bare button reads as its intent. Handle: click → read the command → complete a subject-open box → `db.command.execute` — single-solution by construction (the ADR-0053 try-chain discipline).

`ui.screen.navigate(screen, board, params)` is the first typed command: re-points `ui.screen.board`, lands the pan on `params`'s `ui.screen.origin()` or the (0, 0) reset, the retracts carried per ADR-0009, the no-ops suppressed, one command, one transaction. The demo's board buttons become `db.command.view` morphs whose values are subject-open `ui.screen.navigate` commands (`demo.link` and `demo.link.label` retire), and the inspector's home button executes the same command vocabulary from chrome.

### 5. The stored-varref id space is disjoint from the live one

Landing the vocabulary surfaced a latent engine defect: the loader compiles clause values with `VarId::scoped(n)` — plain small numbers — while live variables mint `VarId::fresh()` from the same zero-origin counter. Data-side unification touches stored values without alpha-renaming (`db.datom` unifies row values against query variables; `=` compares; the occurs check walks), so a query variable could alias — or occur-check false-positive against — a stored clause value's internal varrefs. Reading code as data through `db.datom`, which this vocabulary's executor does on every command, made the collision deterministic.

Fix: `scoped(n)` occupies a disjoint id space (the high bit set), idempotent so the value encoding's decode round-trips the stored id exactly. Stored varrefs can never alias a running task's variables; `call_clause`'s alpha-renaming discipline is unchanged; the loader's reproducible-numbering property (identical text → identical stored values) is preserved. This is the prototype's "counter vs uuid" decision point (the VarId doc's stated follow-up) settled for the stored-vs-live axis.

> **Amendment (2026-12-07, [ADR-0093](0093-view-punning.md)):** decision 4's `db.command.view` merged into the `db.command` schema entity itself — a schema entity is its own default view — and its `db.command.view.label` extra data moved into the schema namespace as `db.command.label`. The decision's mechanics (the batch clause, the executor, subject-open completion at gesture time) are unchanged; only the names moved, one namespace shallower.

## Consequences

**Easier:**

- Mutating views are controls now: a button is a morph whose value is a command — authoring UI action is authoring a value, the same code-as-data stance as everything else.
- One command, one transaction is _enforceable_ at the vocabulary layer (collect + length check), not just documented; the cardinality-one retraction discipline lives in the command's batch, spelled once instead of per handler.
- Undo (T5.3) gains typed intent: the stamp is the command box, and the batch is the datom list minus the tx slot — inversion reads the ops off the batch.
- Policy scopes gate typed commands exactly like generic writes (provide on `db.command.commit`), and the executor itself is replaceable vocabulary.

**Harder:**

- Commands are pure expansions over the checkout: they cannot send effects, and a command that wants to _conditionally not act_ must express it as an empty batch (the no-op suppression), not a side channel.
- Two batch shapes now exist (3-item with the op in the head for the generic write; 4-item op-tagged for typed commands) — documented, but two spellings to know.
- The button's subject-completion is arity-driven: a command vocabulary whose subject is _not_ the first item must either follow the convention or be authored complete. The convention is ADR-0006's, so this is a constraint on new command vocabulary, not a per-call burden.
- `ui.screen.of` is single-solution by the one-screen presentation convention; multi-screen presentation reopens it and with it every context-binding handler.

**Follow-up work this creates:**

- The remaining demo views (`demo.shape`'s selection write, the editor's write helper) can migrate to typed commands as their vocabularies settle — `demo.selected` wants a `ui.screen.select` command, the editor wants buffer-edit commands.
- `db.tx.command` values now include command boxes; the doc view (and any inspector UI) can render stamps as intent.
- Undo (T5.3) reads stamps as intent and batches as data; revert-of-a-typed-command may want an inverse-command vocabulary rather than raw datom flipping.
- The op vocabulary (`db.op.*`) is where constraint-valued and index-valued batch items would go if the generic write ever migrates onto the op-tagged shape.
- VarId's final shape (uuid vs counter) stays T-era work; the stored/live split is the axis this record pins.

## Rejected alternatives

- **Engine-side expansion** (the `db.command.execute` base handler applying the stored clause): needs a nested clause application mid-send; `Machine::ask` resets task state, so it would mean new continuation machinery. In-language expansion over landed pieces won.
- **Complete commands in UI data** (the button stores `ui.screen.navigate(screen-id, ...)`): duplicates context the parent chain carries, goes stale on re-parenting, and makes every authoring site name its screen. The demo data cannot even spell it cleanly — the screen is a runtime ident record, not a glossary head.
- **Placeholder values in command boxes** (`screen.context()` slots resolved by the executor): makes the stored command self-describing but puts context knowledge in the command vocabulary instead of the executing view, and needs a substitution pass over nested values. The subject-open arity shape says the same thing with no new machinery.
- **3-item batches with a parallel retracts list** (`db.command.batch` yielding asserts and retracts separately): two lists to keep aligned; the 4-item datom shape is the stored datom minus the tx slot and reads as one record.
- **Stamping the batch** (the generic write's shape): loses the typed-command case ADR-0049 decision 3 reserved — the log would record the expansion, not the intent.
- **A `ui.style.button` per demo look**: the button's chrome is vocabulary (glossary style instance, theme-resolved), restyleable by editing the entity — the `ui.doc.style.*` precedent; demo-specific looks stay demo data on the morphs that want them.

## Amendment (2026-12-16, ADR-0205/0207)

The follow-up question "revert-of-a-typed-command may want an inverse-command vocabulary" is answered: no inverse-command vocabulary. Undo is a typed command (`db.tx.undo`) whose batch clause computes datom-level three-way compensation from the logged effect datoms; the stamped command remains audit and label. Undo-of-undo is the redo story.
