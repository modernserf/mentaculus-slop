# ADR-0049: The command approval flow — commands are effects, approval is handler performance, the command is a value recorded in the transaction

- **Status**: Accepted
- **Date**: 2026-11-17

## Context

The docs fix the command's role but not its flow. Every mutation is a transaction, and every transaction records its triggering command (database.md's invariant; DESIGN.md's "commands gate all mutations"); the command is "a message that, when handled **and approved**, produces a database transaction; recorded in the transaction for undo". ADR-0011 decision 1 already places writes at the effect boundary — "database writes via commands are effects performed at the top boundary" — and the machinery that implies now exists: receiver selection innermost-first with head-match commitment (ADR-0034), base handlers as root-provided natives whose reserved heads a user `provide` shadows (ADR-0044), inline handler execution over per-task snapshots with the session checkout as the single writer (ADR-0045). What nobody has decided is the question the glossary's own wording opens: **who approves commands, and how is approval expressed?** (open question #9, work-plan T4.1, gating T4.2's real command/transaction surface).

The prototype answers neither half: the write stand-ins (`db.transact/1`/`db.retract/1`, ADR-0022(g) as amended) self-approve — each call mints a bare UUIDv7 command id, stamps it on the transaction as `db.tx.command` bytes, and drops it. The transaction records _that_ a command ran, never _what_; nothing is queryable beyond the opaque id, and undo could read nothing meaningful. REPL defines and `:load` transact boundary-internally through the same path.

Forces:

- **The approver must exist where the write does.** Effects interleave with concurrent solution computation; collectors join; a cancelled task performs no further writes. An approval step living outside the effect machinery — interactive prompts taken by the engine, a policy registry the engine consults — would need its own concurrency story, its own cancellation rules, its own snapshot semantics: a second effect system beside the first.
- **The signals already exist.** The fail/throw/delegation triad decided decline generally (ADR-0034 rejected the then-block as "a third signal in disguise"); an approve/reject value protocol would repeat that mistake.
- **Undo wants commands as data.** The point of recording the triggering command is that undo (5.3) can later read what was done and why. An opaque dropped id serves nothing; the docs' promise "recorded in the transaction for undo" is currently unkeepable beyond the id.
- **Security is not the concern.** Mentaculus is a single-actor live environment. The flow's job is accountability (what was done, under which intent) and policy (scopes that vet writes), not preventing the language from writing — no design in this space should be judged as a sandbox.

## Decision

### 1. A command is a `use` effect; approval is handler performance

The in-language write vocabulary sends commands through the effect channel — `log`'s mechanic (ADR-0044's landed ruling): the command heads are reserved engine vocabulary, the bare call dispatches as a builtin that sends through the channel, and a user `provide` on the head interposes. The receiver that services a command **approves it by performing the transaction** — handling and approval are one act at the boundary, and the committed handler body's solution is the approval's trace. Decline is spelled with the existing signals, ADR-0034's general rule applied to commands:

- **throw** — loud decline: the transaction never happens; the abortive escape unwinds from the send site (receivers between the send and the provide can catch it, per the splice), conventionally carrying a standard error value;
- **fail** — silent veto: by head-match commitment a failed interposed handler gives the send zero solutions and never falls through to the base handler — a scope can refuse every write in its extent this way;
- **delegation** — pass the decision outward: the handler re-`use`s the command, which skip-self (a running receiver is not its own receiver) makes serviceable at outer receivers, ultimately the base handler.

There is no approve/reject value protocol, no engine-side policy registry, no third signal. Stated plainly, the non-goal: **the approval flow is not a security boundary.** A handler is in-language code and can approve its own; the language can always express a write, and the flow decides what gets committed under whose recorded intent. Its value is accountability and policy expression, not prevention.

### 2. Who approves: the environment boundary — the base handler is the default approver

The base command handlers are **root-provided natives** (the `log`/`random`/`uuid.now` precedent): reserved heads, committing through the engine's write path. They are the default approver — the environment's standing policy. A user `provide` on a command head is a **policy scope**, interposed innermost-first exactly as any base-handler shadow. Concretely, per deployment:

- **REPL (the prototype):** the root base handler approves every well-formed command on the operator's behalf. Self-approval is thereby promoted from placeholder to the documented default — the operator's standing approval for their own session. No interactive confirmation exists in the prototype loop; per-write prompts would be unusable in a live environment where effects interleave and collectors join.
- **Browser (the ADR-0001 era):** the server side provides the base handler; committing gestures arrive as commands (quick gestures stay browser-local per ADR-0010's two tiers), and approval policy is server-side — which, since code is data, means DB-resident clauses the environment can inspect and edit live. Interactive confirmation ("are you sure?") is a handler-behavior choice a policy scope or replacement base handler can make; the machinery gains nothing.

The approver's identity is **not recorded as data** in v1: the boundary is single-actor, so "who approved" adds nothing the boundary doesn't already mean. Approval metadata rides the transaction entity as attrs — the commit-metadata pattern (ADR-0008 puts message, tags, and timestamps on the commit; per-transaction approval metadata goes on the transaction the same way), or inside command values — when multi-actor deployment arrives (with ADR-0001); this record pins the shape so the extension is additive.

### 3. The command is a value, recorded in the transaction

A command is a **value** — the message the sender constructed — and the transaction records it directly: the stamp `(tx, db.tx.command, command-value)` is one datom on the transaction entity. There is **no command entity and no command id**: a command entity written by exactly one transaction and referenced by exactly one stamp is a 1:1 indirection with no work to do — an id, a payload attr, and a ref stamp re-derive what the datom itself already is. The transaction id is the handle (decision 6: senders hold it; undo operates on it), and reading a transaction's command is the EAVT prefix `(tx, db.tx.command)` — the command→transaction reverse lookup an entity's VAET edge would have offered is navigation nobody needs. Metadata about a transaction rides the transaction entity — the commit-metadata pattern (ADR-0008) — which is where approver identity will go if it ever exists (decision 2).

The value's shape follows the vocabulary that sends it, at that vocabulary's chosen granularity: the generic write stamps its triple list verbatim (the submitted batch is the intent — large batches pay one duplicate write, and the typed command vocabulary is the compact spelling when it arrives); boundary-internal writers stamp their subject (a definition's clause value, a load's provenance — small by construction); and future typed commands (merge is a command, ADR-0043) stamp their command box. The typed case is the deep fit: a typed command is a value whose handler interprets it, and the database records the box. The stored value is ground per the store's discipline. Boot/seed transactions carry **no** command datom — absence is the conventional "no triggering command" marker (the nil-uuid convention retires with the id). Undo reads the command from the transaction by the stamp, and because a command is a value, undo can re-read and re-send exactly what it is compensating — the docs' "recorded in the transaction for undo" becomes literal. ADR-0009's self-inversion covers the stamp like any datom: a compensating transaction carries its own command.

### 4. One command, one transaction — the base contract

The base handler performs **exactly one transaction per received command**, and every transaction records exactly one command value. Multi-step intents are spelled as several commands — each self-inverting per ADR-0009, undo per-transaction, and the audit trail richer for it. A policy scope may send additional commands around its delegation (a skip-self re-`use` reaches the base handler); each is its own command, honestly recorded — the scope's writes never masquerade as the sender's. This keeps the invariant exact: "every transaction records its triggering command" — one command, one transaction, no fan-out semantics to invent. If a future vocabulary genuinely needs one command spanning several transactions, it is an extension of this record, not a silent reading.

### 5. Two write paths; the command record is universal

- **In-language sends** — the command vocabulary (the migrated `db.transact`/`db.retract`, the future typed vocabulary: merge is a command per ADR-0043's surface requirements; branch/undo operations per T5.1) rides the channel and is policy-interposable.
- **Boundary-internal writes** — the environment acting as operator: boot seeding, REPL defines, `:load`, the glossary test runner — transact directly through the engine write path with a boundary-minted command value, **not channel-mediated** (not policy-interposable in v1). The intent is expressed by the act itself: the operator typed the definition or the load.

> **Amendment (2026-12-02, ADR-0063):** REPL defines are narrowed out of this list — prospectively, effective when ADR-0063's define migration lands: the typed `repl.session.define` command moves them onto the channel (the pure batch computes ADR-0048 stage 3's same datoms; a `provide` interposes like on any write), making definitions policy-interposable. The list keeps boot seeding, `:load`, and the glossary test runner; the CLI's loop keeps the engine's `Predicate::Define` arm until it converges.

Both paths stamp command entities — "every transaction records its triggering command" stays universal, so undo and tooling see one uniform record. The split is the v1 accountability stance, stated so it is not rediscovered: policy scopes do **not** see defines and loads in the prototype. Reopen trigger: multi-actor deployment (ADR-0001) may route boundary-internal writes through the flow when the "operator" stops being one person.

### 6. The committing solution names the committed transaction

The send's solution binds the committed transaction's id (a uuid value) in an output slot — `db.transact(tx, triples)` / `db.retract(tx, triples)`, outputs-first per ADR-0006. The arity change from the stand-in's `/1` is the stand-in migration's sanctioned breaking change (T4.2). Undo (5.3) and tooling speak in transaction ids; the command is readable from the transaction by the stamp; a command that a policy scope declined by delegation-but-no-commit simply has no solution — absence, not an error, is how "nothing committed" reads to a caller that asked by unification.

### 7. Rejection and failure surfaces ride the existing errors

Decode errors throw `db.error.type_mismatch`; engine rejection throws `db.error.constraint` — constraint enforcement (lookup-before-commit, explicit retraction, requiredness) is **integrity, not approval**: the engine gates every commit regardless of who approved, and its rejections are unchanged by this record. No new error case joins the enum now — the base handler never declines by policy, so v1 has no producer for a dedicated decline error; a case in the `db.error.rejected` spirit joins when real producers appear (interactive approval, policy vocabulary), per ADR-0016's cases-join-when-need-appears discipline. Policy scopes spell declines with whatever the existing taxonomy offers them (decision 1).

### 8. Cancellation, snapshots, and determinism ride the effect contracts unchanged

Nothing new is invented here because nothing new is needed. The cancel check lives at the send boundary (sends already observe it — ADR-0044 decision 7's guarantee becomes structural); the base handler commits to the session checkout inline mid-send (ADR-0045's receiver execution), the writing task's view advances to the fresh basis (ADR-0045 decision 6), and parked readers keep their spawn snapshots. Deterministic testing needs no new mechanism: a scoped `provide` replaces the base handler for the extent of a test — ADR-0018's seeded-handler pattern applied to writes — so tests script approvals, declines, and payload transformations without touching the engine.

## Consequences

- **T4.2 is mechanical.** Migrate the stand-ins to sends (the `log` mechanic), stamp the command value in the write path (the write signature's minted-id parameter becomes the command value; boot/seed transactions drop the stamp), add the output slot, and retire the self-approval placeholder wording across glossary, docs, and code comments. The semantic forks are all decided here.
- **Undo gains its data.** Transactions carry their command values, so 5.3's compensating-transaction story can read — and re-send — what it is compensating. The undo mechanism's own residual questions (transaction vs. ref op, buried reverts) stay 5.3's.
- **Approval policy becomes ordinary code.** Vetting, vetoing, redirecting, logging-before-delegating, and interactive confirmation are all expressible as provide scopes over reserved command heads — composable, dynamically scoped, snapshot-pure to read, and testable by the existing deterministic-provide pattern. The power cuts both ways: a scope whose body fails silently vetoes every write in its extent (head-match commitment) — intended, and identical to the commitment rule everywhere else.
- **The stand-in's error surface survives migration** — the same decode and constraint throws, now thrown from the base handler; programs that catch them today keep working.
- **`db.tx.command` values change type** (bytes → the command value itself) in the prototype; readers of the stamp must expect an arbitrary ground value. Boot/seed transactions lose the nil stamp — absence becomes the marker, and the code/tests asserting the nil convention update at migration.
- **Trust sits with the operator, as stated.** Nothing here prevents a hostile clause from approving its own writes; multi-actor permission models, approver-identity metadata, and boundary-internal writes joining the flow are all explicit future work at the ADR-0001 boundary, not gaps in this one.

## Amendment (2026-12-16, ADR-0205)

The undo promise is fulfilled by `db.tx.undo(target)` / `db.tx.undo.resolve(target, resolution)` (ADR-0205): undo reads the target transaction's recorded effect datoms (`db.tx.datoms`) and stamps its own command box through the ordinary command flow; transaction metadata (`db.tx.command`, `db.tx.at`) is excluded from the state projection. Every transaction also stamps `db.tx.at` (unix ms at commit; boot zero; replay-preserving) per ADR-0206.
