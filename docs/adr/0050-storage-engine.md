# ADR-0050: The storage engine — the log is the storage: durable append-only frames, source-stable boot identities via `db.id`, and a substrate-agnostic engine-internal seam

- **Status**: Accepted
- **Date**: 2026-11-18

## Context

Open question #8 (database.md, work-plan T6.1) asks whether the database's durable form uses an embedded existing engine or a custom one, and has deferred to the prototype "until the workload is known." The workload is now known: ADR-0049/T4.2 landed the real write path — every mutation is a command, the command value is stamped on the transaction, and the engine commits stamped datom batches through `Db::transact`, which already appends them to an in-memory log (`self.log`, TEAV-sorted). ADR-0043 decided merge semantics on top of the same log shape without changing the write path. The remaining T5 items (branch surface, undo, retention GC) are consumers of durable storage, not shapers of it — the blocker is satisfied, and the question is ripe as wave 4's storage row, informing ADR-0001 (deployment).

The engine's architecture already fixes most of what a storage engine would otherwise decide:

- **The log is already the database's truth.** ADR-0008's commit/branch/basis data model, ADR-0025/0048's code-in-DB (the clause value is the source of record), and the database invariant that views are derived by per-transaction replay all make the transaction log the sole authority. Indexes (EAVT/AEVT/AVET/VAET), the `im` state trees, the ident table, and every cache are deterministic functions of the log.
- **Derived data has a landed precedent.** ADR-0039 makes the AVET indexes derived-and-rebuildable by decision; ADR-0048's deferred bytecode cache pins "cache off the stored clause, cold-start acceptance — retract every bytecode entity, the loaded program still runs." Durability of anything but the log would repeat, at the storage layer, the exact conflation database.md § Storage already rules out: "indexes are deterministic, complete, and lossless relative to the log; caches are evictable and cold-startable."
- **The development loop has a hard requirement.** Iterating on `docs/glossary.mnt` (and the future `stdlib/` split, ADR-0047) must not discard logged session state: edit the source, restart, and the user's data is still there. Storage that replays a boot frozen at save-time would stale every glossary edit; storage that re-boots from source must keep boot-state identity stable across reloads.

Forces:

- **Replay must not rewrite history.** `Db::transact` mints the transaction id at commit (`uuid::Uuid::now_v7()`). A replay that re-minted ids would corrupt every stored reference to a transaction (basis edges, `db.tx.command` stamps' subjects, undo handles) and break ADR-0019's v7 time-ordering story.
- **Boot identity must survive source edits.** Glossary _attribute_ idents are deterministic UUIDv5-from-name (ADR-0023's pinned vocabulary, drift-tested), so user data referencing attributes survives any reload. Glossary _entry_ entities, though, mint fresh v7 ids at load (ADR-0023(f)'s database-backed-resolution stance — deliberately not name-derivable, so renames cannot collide with a fallback derivation). Dev-mode reload under fresh minting would dangle every logged ref to a boot-seeded entity.
- **Deployment is not decided.** ADR-0001 (Rust server vs. WASM core) is still open. A native embedded engine (sled/rocksdb/lmdb/sqlite) does not exist in a browser; browser storage (OPFS/IndexedDB) does not exist on a server. Whatever is chosen must not pre-commit the deployment answer.
- **Storage sits below the language.** The database is the single mutable thing; the language never observes load/store. ADR-0049's boundary-internal writes (boot, defines, `:load`) are the existing precedent for writes the channel does not mediate — durability is the same layer, one step further out.

## Decision

### 1. The log is the storage — log-only durability

The durable form of the database is **the transaction log and nothing else**. Indexes, checkout state trees, the ident table, and caches are derived data, rebuilt on load by replay; none of them are persisted. This is not a v1 simplification but the architecture's own consequence: ADR-0008 makes views derivable by definition, ADR-0039 makes the index model derived by decision, and ADR-0048's cold-start criterion states the acceptance shape — a loaded program runs from the log alone. The question's original framing ("embedded existing vs. custom") dissolves rather than resolves: what remains to build is an **append-and-replay frame log**, small enough to custom-build precisely because everything else is derived. An embedded existing engine remains a _substrate_ option (decision 2), not a design fork.

### 2. The seam is engine-internal and substrate-agnostic

Storage sits **below the language**: the database is entirely in memory during execution; the engine loads the log before the session starts and appends frames at commit. There is no language surface — no `use` effect, no builtin, no observable difference between a fresh session and a restored one (consistent with ADR-0049's boundary-internal write path; durability is the environment's concern, one layer out). The load/append boundary is a narrow internal interface (append frame · replay frames · the frame codec), kept small enough that ADR-0001's deployment choice binds it — file system on a server, OPFS/IndexedDB in a browser — without the database knowing which. This decouples 6.1 from 7.1: the storage decision _provides the seam_; the deployment decision _chooses what binds it_. A file-backed implementation is the first binding; an embedded engine (sled/sqlite/…) may replace it later as a substrate swap behind the same seam, should its crash-safety or compaction machinery ever be worth the dependency.

### 3. One commit, one frame; replay reuses the logged ids

The unit of durability is the **transaction frame**: one committed transaction — its tx id plus the stamped TEAV-ordered datom batch exactly as `Db::transact` appended it (command datom included, boot transactions carrying none per ADR-0049) — serialized with the value encoding and a length prefix plus checksum for torn-tail detection. Writes happen at each commit; the prototype fsyncs eagerly (posture configurable later). Replay is **load-faithful, not regenerate-faithful**: the tx ids come from the frames, never re-minted — `Db::transact` gains a replay mode taking the caller-supplied id. Replayed transactions re-run the engine's ordinary write path _including constraint verification_: the checks passed at original commit, so replaying them is a free integrity audit of the log on every load, and a log that fails replay reports the failing transaction instead of silently loading a lie. Replay order is log order, which reproduces the same checkout states by construction (the TEAV discipline already guarantees this for same-basis sequential commits).

### 4. Boot transactions carry epoch-zero ids

Transactions committed during boot (the core-ident schema seed, the glossary load) are given **deterministic v7-shaped ids with a zero timestamp**: `unix_ts_ms = 0`, version 7 preserved, the random fields carrying a small boot sequence number (schema seed, glossary load, …). They sort before every real transaction (real v7 timestamps are nonzero, keeping ADR-0019's ordering story intact), they are trivially recognizable (zero timestamp + version 7), they are deterministic across boots, and they stay honest about being synthetic. Boot transactions still carry no command stamp — ADR-0049's absence-is-the-marker convention is untouched. This replaces minting with nothing: it is a change of id _source_ at the two boot call sites, not a new transaction kind.

### 5. Source-stable boot identities: the `db.id` pseudo-attr

Glossary entry entities become **explicitly identified in source**. A first-level entry head may carry a `db.id` item — a reader-handled pseudo-attr taking the entry's uuid in canonical string form:

```
some_entity(
    db.id("0198a7b6-c5d4-3e2f-9a8b-7c6d5e4f3a2b")
    db.doc([text.para(["…"])])
    …
)
```

The loader reads it instead of minting: the source is the authoritative record of the id, and the `db.ident` datom lands with exactly that id. The pseudo-attr is **consumed, not stored** — the `db.ident` record already carries the name→id mapping, and a second stored copy is redundant state that could drift. This does not amend ADR-0023's resolution stance; it completes it. ADR-0023(f)'s principle — resolution goes through stored `db.ident` datoms, never recomputation — is preserved: the loader simply gains a third way to learn an id (explicit in source, alongside the reserved-vocabulary pins and fresh minting), and it is the most explicit one. Name-derived boot ids (the v5 alternative) were rejected _because_ they fight ADR-0023: a renamed entry would fork, the old name's fallback derivation silently denoting the entity behind the database's back. With explicit ids, a rename carries its id along, the old name falls back to a derivation matching nothing — exactly ADR-0023(b)'s intended rename semantics.

Rules: `db.id` appears at most once, on the first-level head only; **required** for every non-reserved entry (the loader errors on its absence) and **forbidden** on reserved-vocabulary heads (their pinned v5 derivations are the single source — `idents::ALL`/`builtins::is_reserved`); ids must not be nil, all-max, collide with another entry's id, or collide with any core ident's id. Fresh ids are minted as v7 (the existing convention) by a loader fixup mode — `--mint`, which assigns ids to `db.id`-less entries and rewrites the file, the `render-demo --bless` precedent — run as part of the one-time editorial pass over the 231 existing entries. User-side minting is untouched: a name written at the REPL with no record still resolves to its fresh v7 via ADR-0023(b)'s fallback.

### 6. Dev mode: skip the boot frames, reload from source

Playback gains a **dev mode** (a session-start option, prototype-side): frames whose tx id is an epoch-zero boot id are skipped, and boot runs from source instead — the ordinary glossary load, which now reproduces the same entity ids (decision 5) and the same boot-transaction ids (decision 4). Because both are deterministic, dev reload is **lossless**: every logged datom — attributes, clause bodies, refs to glossary entities — replays identically over the fresh boot. Editing `docs/glossary.mnt` and restarting keeps all logged state; a renamed entry simply renders under its new name. Deleted entries leave their logged datoms asserting over an id no longer registered (no constraint requires a registered subject) — they read back fine and render as raw uuids until re-asserted. Correctness mode — full replay including boot frames — stays the default for real sessions and remains the cold-start criterion: the log alone, no source, reproduces everything.

### 7. Crash posture: truncate the torn tail; corruption is loud

A trailing frame that fails its length/checksum (torn write) is **discarded** — the log ends at the last complete frame, the classic log semantic, and the last committed transaction survives intact because a frame is written whole per commit. Corruption _within_ the log (bad frame mid-file, replay constraint failure, unparseable value) fails the load loudly and is not auto-repaired — recovery tooling is deferred until a real corpus exists to recover. Backups are file copies (or substrate-native snapshots, if a substrate swap ever happens); no export/import vocabulary exists in v1.

### 8. Compaction is 5.4's problem; the format must not preclude it

Log-only durability accumulates retractions indefinitely (ADR-0043's resolution rides explicit retraction; ADR-0009 makes every transaction self-inverting), so unbounded growth is the accepted v1 posture. Retention/liveness GC (#7, work-plan 5.4) owns log rewriting — a rewrite is a full replay of the live prefix into a fresh log, and per-branch reachability (ADR-0008) defines what "live" means. Decision here: the single append-only file is fine to start; the frame format and seam must not preclude segmentation and rewrite (a frame stream over segments satisfies both). No compaction triggers, thresholds, or tooling are built now.

## Consequences

- **6.1 is decided; 6.2's shape changes.** The remaining storage work is implementation: the frame codec and file binding, the replay-mode transact, epoch-zero boot ids at the two boot call sites, and the durable-load wiring (work-plan 6.2, renamed — its "+ cache storage" half dissolves, caches being derived by decision 1).
- **The glossary gains 231 id lines.** The `--mint` editorial pass touches every entry (one compact line each) — the one-time price of source-stable identity, paid before any durable log exists to record id churn. The `stdlib/` relocation (3.5) inherits the mechanism: every source-loaded definition file requires explicit ids.
- **Dev loop requirement satisfied.** Edit glossary source → restart → logged state intact, with no casualty list: the "refs to boot entities dangle" tradeoff from the fresh-mint alternative disappears entirely, because boot identities no longer depend on minting order.
- **ADR-0001 is genuinely open.** The seam's substrate-agnosticism means deployment (server vs. WASM) chooses a binding, not a storage redesign; the 6.1 → 7.1 dependency edge weakens from "informs" to "provides the seam for."
- **Replay is the database's own integrity check.** Every load re-verifies every constraint against every intermediate basis — cheap relative to startup, and it converts silent log corruption into a named failure at the offending transaction.
- **The workload question behind 2.5 (text index) is unaffected**: an inverted index over tokens is still an index — derived, rebuildable, persisted never.
- **Deferred, not decided here**: compaction/liveness (5.4), substrate swap criteria (a measured need, ADR-0040's stance), crash-recovery tooling, and any export/import vocabulary.

## Amendment (2026-12-17, stdlib split)

The `stdlib/` relocation this record anticipated is recorded at [ADR-0230](0230-stdlib-relocation-and-multi-source-load.md): the five `mnt/stdlib/*.mnt` files keep per-entry `db.id` source identity as decided here, and load together in one vocabulary transaction; `mnt/demo.mnt` remains a separate source.
