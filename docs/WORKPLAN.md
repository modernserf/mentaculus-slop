# Mentaculus Work Plan

A living, high-level plan for the documented-but-unimplemented work, structured around dependencies and blockers. This is a tracking document, not a design doc — it has no Open Questions section of its own; open questions stay in their owning docs and in [DESIGN.md](DESIGN.md)'s consolidated table. Update the status markers here as work lands (statuses: `todo` → `in progress` → `landed`), and re-check the dependency edges when a decision changes what blocks what.

## Where we are

**Landed:** concrete-syntax front end (`src/lexer.rs`, `src/parser.rs`), value model (`src/value.rs`), in-memory database slice (`src/db.rs`: transactions, constraints, checkouts, the ADR-0008 commit/branch/basis _data model_ — no language surface yet), glossary validator lint (`src/validator.rs`), and the prototype interpreter through ADR-0022 phases ①–⑥: DFS kernel + REPL, session clause store, collections/comprehensions, `catch`/`throw` + standard errors, `db.datom`/`db.query` + the `db.transact`/`db.retract` write stand-ins, and ident resolution (ADR-0023). ADR-0025 stage 1 (DB-resident clauses, `db.error.ambiguous_clause`, `:load`) is in. ADR-0034 (receiver heads: T1.1) landed — receiver commitment/selection decided and the catch side enforced (type-member matching, the error enum's schema edges seeded core-side) — and T1.2 landed on top of it: the `provide`/`use` machinery (ADR-0044's contracts) runs on the prototype — receiver frames with dynamic extent, the send path with skip-self delegation, the `log` base handler on the channel (user provides shadow it; ADR-0018's deterministic-testing mechanism works), and the unmatched-use bubble rendering `db.error.unhandled(sent)` at the boundary; language.md's A/B/C/D examples execute as drift tests, and T1.3 landed on top of that: cancellation runs on the prototype (the cancel flag with send/write-stand-in checks, silent `Flow::Cancelled` teardown, the deadline mechanism with its deterministic poles), and `collect_while/4` + the `collect.stop` reserved escape work to ADR-0044's pinned shape — `[state0, item, state]` producers, exhaustion completing, the interrupted call contributing nothing, one solution with re-collection, take-first-n proven derivable as a counting wrapper. T1.5 landed with that: the entropy/clock base handlers run on the channel as root-provided natives — `random`/`random.in_range` (empty fails, infinite throws, the draw source machine-internal per ADR-0018's seeding-as-handler-concern) and `uuid.now` (fresh v7 stamps as 0-item boxes) — each dispatching as a builtin that sends through the channel (`log`'s mechanic), heads reserved so a user clause can never split-brain an effect, and ADR-0018's deterministic-`provide` testing mechanism proven end-to-end (machine, REPL, and executable glossary test attrs); T1.4 landed on top of that: the concurrent kernel (ADR-0045) — the machine is a task table driven by the effect-boundary scheduler; generator alternatives fork parked child tasks (LIFO base policy reproduces DFS exactly for pure programs, the pre-existing suite passing unchanged being the equivalence criterion), serviced sends detour through ready-task round-robins whose order effects observe, solutions slot by branch path so input/production order survives interleaving, throw-unwinds cancel parked sibling subtrees at fork boundaries, and cancel flags/read snapshots/deadlines are per-task/per-drive. T1 is complete. The ordering vocabulary (T8.1, ADR-0037) landed with its implementation — the `ord.*` family over the standard value ordering, with the core-seeded `ord.ordering` enum and executable glossary tests. Streams are decided (T8.4, ADR-0046, wave 2's last item): the producer convention — no first-class stream value, the pull protocol is `apply`, and `collect.take` names take-first-n as a derived glossary clause binding the rest — closing #48 with one vocabulary entry and zero engine changes. The 8.6 follow-up also landed: every glossary `db.doc` is in the ADR-0035 block form with parenthesized cross-references linkified into `text.link` runs — the docs' reference graph is now data the doc browser (T7) can render and resolve. AVET retro-indexing on declaration (T2.3, ADR-0039) is decided — the (·,a,v) shape is complete and the `unique` lookup-backstop is retired on paper; the prototype's backfill/purge seam in `Checkout::apply` is follow-up implementation. Datom merge semantics (T5.2, ADR-0043) is decided — the union view is the object (pointwise over parent states; the merge commit names it), the engine never chooses, and resolution rides explicit retraction in the merge transaction; the prototype's two-parent arm in `Checkout` is follow-up implementation.

**Everything below is documented but not built.**

## Dependency map

```
 naming (✓ closed)          language-design ADRs (#3)
        │                          │
        │  costlier after         ▼
        │  code-in-DB)      [T1] effects & concurrency (ADR-0011) ✓ complete
        │                        │  gates: ✓ provide/use, cancellation + collect_while,
        │                        │         effect builtins, concurrent kernel
        ▼                        ▼
   [T3] code-in-DB (ADR-0007) ◄─ needs settled clause/ident semantics
        │  gates: bytecode cache, modules impl (#3), self-hosted planner (#54)
        ▼
   [T4] commands & approval (#9) ── gates ──► write-stand-in migration, undo (#35), UI mutation
        │
        ▼
   [T5] branching maturity: merge semantics (✓ ADR-0043) → undo under branching (#35) → retention/GC (#7)
        ▼
   [T6] storage engine (#8) ── gates ──► text index (#33); informs deployment (ADR-0001)

   [T2] query maturation (#52 #53 #55) — mostly independent; #54 after T3

   [T7] browser vertical slice:
        ADR-0001 deployment (#15) ◄── informed by T6
              │
              ▼
        renderer (ADR-0010) → event vocab (#39) / text editing (#38) → golden tests (#36)
        view execution model (#11) ◄── depends on ADR-0001

   [T8] stdlib breadth: time (#40) · structured text (#41→#16)
        streams (#48 ✓ ADR-0046 — producer convention; reopen on stored mid-stream state or multiplexed events)
        static analysis (#30) ◄── blocked on C-track type decisions
```

## Tracks

### T1 — Effects & concurrency (ADR-0011)

The largest semantic gap between docs and engine. `provide`/`use`, cooperative cancellation at effect boundaries, production-order `collect_while`, and the concurrent multi-solution kernel replacing the DFS-only stance (ADR-0022(b) is a documented simplification, not a fork).

| Item                                                                                                            | Status                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Blocked by | Unblocks                                                                       |
| --------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------- | ------------------------------------------------------------------------------ |
| 1.1 Handler-failure propagation decision (#21) + enum-wide catch (#50)                                          | landed (ADR-0034; catch-side type-member matching enforced, the provide-side contracts pinned for 1.2)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | —          | 1.2                                                                            |
| 1.2 `provide`/`use` handler machinery                                                                           | landed (receiver frames + servicing exclusion on the machine; the send path with skip-self delegation; `log` migrated onto the channel with the native root handler; unmatched-use bubble marker renders `db.error.unhandled(sent)` at the boundary; language.md's A/B/C/D examples execute as drift tests)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | 1.1        | 1.3, 1.4, T8 streams                                                           |
| 1.3 Cancellation + `collect_while` contract                                                                     | landed (the cancel flag with send/write-stand-in checks and silent `Flow::Cancelled` teardown; the deadline mechanism armed at scheduler level — ADR-0045 decision 7's poles tested; `collect_while/4` + `collect.stop` per ADR-0044 decision 5's pinned `[state0, item, state]` shape — exhaustion completes, the interrupted call contributes nothing, one solution re-collected; take-first-n proven derivable as a counting wrapper clause; the cancel flag and deadline now ride per-task/per-drive state — T1.4's task table landed)                                                                                                                                                                                                                                                                                                                                                             | 1.2        | take-first-n (derivable), timeouts (mechanism landed)                          |
| 1.4 Concurrent multi-solution kernel                                                                            | landed (ADR-0045's task table + effect-boundary scheduler on the prototype: generator alternatives fork parked child tasks born-resuming into their re-entry, the LIFO base policy reproduces DFS exactly for pure programs — the pre-existing suite passing unchanged is the equivalence criterion — and serviced sends park the sender into a detour whose ready tasks step in construction order before it resumes; solution slotting by branch path keeps input/production order under interleaving; throw-unwind cancels parked sibling subtrees at fork boundaries; per-task cancel flags and spawn snapshots; the deadline rides drives and is observed at collect-producer solution boundaries; the IfElse else-decision is shared across forked branches so it runs exactly once; four effect-ordering tests re-pinned to the deterministic schedule per decision 5's non-contractual ruling) | 1.2        | effect interleaving observable (ADR-0011 contracts, demonstrated); T1 complete |
| 1.5 Effect-backed builtins: `random` (ADR-0018), `uuid.now` (ADR-0019), `log` migration off its native stand-in | landed (all four base handlers on the channel as root-provided natives: name-matched fallthrough in `send` (the `range/2` precedent — glossary-stored sends reach them), heads reserved and dispatching as send-through builtins (`log`'s mechanic, ADR-0044 decision 3's ruling generalized), the machine-internal splitmix64 draw source seeded from fresh UUIDv7s, `random.in_range` empty fails / infinite throws, deterministic `provide` handlers proven at machine, REPL, and glossary-test-attr level)                                                                                                                                                                                                                                                                                                                                                                                         | 1.2        | stdlib effects                                                                 |

### T2 — Query maturation (ADR-0021 follow-ons)

Mostly independent of the other tracks; each is a discuss-then-decide row.

| Item                                                                         | Status                                                                                                                                                                                                                        | Blocked by                 | Unblocks                                                          |
| ---------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------- | ----------------------------------------------------------------- |
| 2.1 Planner statistics stance (#52)                                          | landed (ADR-0040: per-checkout maintained exact counts — staleness dissolves by construction; no statistics built until a measured reorder-quality problem; the shape is pinned for 2.4)                                      | —                          | better join ordering; 2.4's exposure question has a settled shape |
| 2.2 Pattern vocabulary scope (#53): filter predicates, negation, aggregation | landed (ADR-0041: filter patterns join the planned unit with a place-after-binders rule; negation and aggregation stay user-space, decided not deferred; prototype `db_query` extension is follow-up implementation; row 2.6) | —                          | richer queries; the reorder contract refined in place             |
| 2.3 AVET non-retro-indexing stance (#55)                                     | landed (ADR-0039: retro-index on declaration, symmetric purge, membership pointwise in the basis; `unique` backstop removed; prototype backfill/purge seam in `Checkout::apply` is follow-up implementation; row 2.7)         | —                          | index-model closed                                                |
| 2.4 Self-hosted planner (#54)                                                | todo                                                                                                                                                                                                                          | T3 (planner as code-in-DB) | —                                                                 |
| 2.5 Text index (#33)                                                         | todo                                                                                                                                                                                                                          | T6 storage decisions       | search over strings                                               |
| 2.6 Filter-pattern `db_query` extension (ADR-0041 follow-up)                 | todo                                                                                                                                                                                                                          | —                          | filter patterns executable in the prototype                       |
| 2.7 AVET backfill/purge seam in `Checkout::apply` (ADR-0039 follow-up)       | todo                                                                                                                                                                                                                          | —                          | the ADR-0039 index model in code                                  |

### T3 — Code-in-DB (ADR-0007, ADR-0025 follow-ons)

The clause store, message table, and ident write side are recorded prototype stand-ins (ADR-0022(e) amendments); they migrate to DB-resident code here.

| Item                                                                               | Status | Blocked by                                                      | Unblocks                                             |
| ---------------------------------------------------------------------------------- | ------ | --------------------------------------------------------------- | ---------------------------------------------------- |
| 3.1 Modules/namespace decision (#3)                                                | todo   | — (ADR)                                                         | 3.2 layout, stdlib organization                      |
| 3.2 Clause-store + message-table migration to DB-resident code                     | todo   | 3.1 (layout), T1.1 (settled handler/catch semantics ride along) | persistence of user code, 3.3, 2.4                   |
| 3.3 Ident write-side completion (ADR-0023(e) staleness edge closes)                | todo   | 3.2                                                             | —                                                    |
| 3.4 Bytecode compiler + DB-resident cache (ADR-0007)                               | todo   | 3.2                                                             | performance; the IR is already the target            |
| 3.5 Stdlib derived-vocabulary migration into glossary clauses (ADR-0033 follow-on) | todo   | —                                                               | stdlib vocabulary as executable glossary (T8/T3 era) |

### T4 — Commands & approval (#9)

Every update goes through a command; the write stand-ins currently self-approve (ADR-0022(g) amendment). This track replaces that stand-in.

| Item                                                                     | Status | Blocked by      | Unblocks                           |
| ------------------------------------------------------------------------ | ------ | --------------- | ---------------------------------- |
| 4.1 Approval flow decision (#9): who approves, how approval is expressed | todo   | — (discuss/ADR) | 4.2                                |
| 4.2 Real command/transaction surface; write-stand-in migration           | todo   | 4.1             | UI-driven mutation (T7), undo (T5) |

### T5 — Branching maturity (ADR-0008/0009 follow-ons)

The commit/branch/basis data model exists in `db.rs`; nothing above it does.

| Item                                                                                                       | Status                                                                                                                                                                                                                                                                                                                                                                                                                               | Blocked by                                        | Unblocks                                         |
| ---------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------- | ------------------------------------------------ |
| 5.1 Branch/commit language surface (predicates over refs and bases)                                        | todo                                                                                                                                                                                                                                                                                                                                                                                                                                 | 4.2 (mutations are commands)                      | user-visible branching                           |
| 5.2 Merge semantics ADR (#34)                                                                              | landed (ADR-0043: the union view is the object — pointwise over parent states, the merge commit names it; the engine never chooses, conflicts are exactly the union's constraint violations, resolution rides explicit retraction in the merge transaction; unique-GCA with criss-cross rejection; source merges structurally; surface requirements pinned for T4.2/T5.1, prototype two-parent `Checkout` arm is follow-up; row 5.5) | —                                                 | 5.3 (buried-revert mechanism), collaborative use |
| 5.3 Undo under branching: residual decisions (#35) — undo as transaction vs. ref op, revert of buried txns | todo                                                                                                                                                                                                                                                                                                                                                                                                                                 | 4.1 (buried-revert mechanism decided by ADR-0043) | —                                                |
| 5.4 Retention/liveness GC (#7): what makes a ref live, when branches/checkouts collect                     | todo                                                                                                                                                                                                                                                                                                                                                                                                                                 | 5.1 (refs must exist first)                       | long-lived data                                  |
| 5.5 Two-parent merge arm in `Checkout` (ADR-0043 follow-up)                                                | todo                                                                                                                                                                                                                                                                                                                                                                                                                                 | —                                                 | merge semantics exercised in the prototype       |

### T6 — Storage & persistence

| Item                                                           | Status                    | Blocked by                                  | Unblocks                              |
| -------------------------------------------------------------- | ------------------------- | ------------------------------------------- | ------------------------------------- |
| 6.1 Storage engine decision (#8): embedded existing vs. custom | todo (defer to prototype) | T4/T5 exercised enough to know the workload | durable persistence, informs ADR-0001 |
| 6.2 Durable log + cache storage                                | todo                      | 6.1                                         | restartable sessions                  |

### T7 — Browser vertical slice (ADR-0010 + ADR-0001)

The display protocol is fully decided and transport-independent; nothing renders. The first predicate is one morph on a board driven by view code.

| Item                                                                                                                                      | Status              | Blocked by                                                                | Unblocks                    |
| ----------------------------------------------------------------------------------------------------------------------------------------- | ------------------- | ------------------------------------------------------------------------- | --------------------------- |
| 7.1 Deployment ADR-0001 (#15): Rust server + JS client vs. WASM core                                                                      | todo                | T6 (persistence prototyping informs it)                                   | 7.3, #11                    |
| 7.2 Renderer: compositor over `ui.section` scenes, painter's algorithm, published text metrics                                            | todo                | protocol only (ADR-0010 decided) — can start before 7.1 as a test harness | 7.4–7.7, golden tests       |
| 7.3 View execution model (#11): server-interpreted vs. client WASM                                                                        | todo                | 7.1                                                                       | views running for real      |
| 7.4 Capture-set event vocabulary + keyboard focus (#39, #12)                                                                              | todo                | 7.2 (needs something to receive events)                                   | interactive morphs          |
| 7.5 Text-editing gesture (#38)                                                                                                            | todo                | 7.4                                                                       | text UIs                    |
| 7.6 Golden metric-conformance tests (#36)                                                                                                 | todo                | 7.2 (explicitly blocked until a renderer exists)                          | metric contract enforcement |
| 7.7 Theme selection (#28), style lifecycle (#27), images (#26), text-style flags (#23), dash-style (#24), z escape (#37), aesthetic (#14) | todo (discuss rows) | 7.2 for anything render-observable                                        | UI polish                   |

### T8 — Stdlib breadth

| Item                                                                           | Status                                                                                                                                                                                                                                                    | Blocked by        | Unblocks                                                                                                                         |
| ------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| 8.1 Ordering vocabulary (#56): `ord.*` family over the standard value ordering | landed (ADR-0037; `ord.ordering` enum, `ord.cmp`/`min`/`max`, wrapper predicates; implemented with glossary tests in the same pass)                                                                                                                       | —                 | bytes' deferred comparison needs closed; collated string comparison and comparator-driven generics are separate future decisions |
| 8.2 Time model (#40): instant/duration/civil, UUIDv7 interop                   | todo                                                                                                                                                                                                                                                      | — (discuss)       | timestamps, scheduling                                                                                                           |
| 8.3 Structured text (#41, resolves #16 rich-text `db.doc`)                     | landed (ADR-0035)                                                                                                                                                                                                                                         | —                 | rendered docs in the browser (feeds T7); glossary `db.doc` entries migrated to the structured form (8.6)                         |
| 8.4 Streams: first-class value vs. predicate convention (#48)                  | landed (ADR-0046: the producer convention — no first-class stream value; the pull protocol is `apply`; `collect.take` glossary clause names take-first-n and binds the rest; effects-as-streams for environment-sourced sequences; reopen triggers named) | T1.2 (landed)     | I/O vocabulary rides effects when it arrives                                                                                     |
| 8.5 Static analysis / type-compatibility relation (#30)                        | todo                                                                                                                                                                                                                                                      | discuss, then ADR | best-effort static pass over predicate bodies                                                                                    |
| 8.6 Glossary `db.doc` migration to structured text (ADR-0035 follow-up)        | landed (all 231 entries in the block form; parenthesized cross-references linkified into `text.link` runs across ~45 sites — ADR references, doc-section references, the `database.md` markdown leftover; validator-checked)                              | —                 | glossary consistent with ADR-0035                                                                                                |

### T9 — Language-design debt & naming

Cheap discuss/ADR rows; resolving them early is disproportionately valuable because renames and semantics changes get costlier once code lives in the DB (T3) and the browser exists (T7).

| Item                                                                                                                              | Status                                                                              | Blocked by | Unblocks                                                                                                                                                                                          |
| --------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- | ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 9.1 Name for "box" (#1) and "goal" (#18)                                                                                          | **landed** (ADR-0029: box stays; goal → predicate, swept across glossary/docs/code) | —          | stable vocabulary before T3/T7 make it pervasive                                                                                                                                                  |
| 9.2 Concrete-syntax remainder (#2)                                                                                                | landed (ADR-0030)                                                                   | —          | notation closed                                                                                                                                                                                   |
| 9.3 Pattern-matching grammar (#5, incl. untracked pattern-form sub-questions)                                                     | landed (ADR-0031)                                                                   | —          | comprehension slots inherit the full pattern grammar; #50 resolved as a receiver-head-only rule (ADR-0034); multi-clause dispatch ordering remains open elsewhere (ADR-0025 stage 2)              |
| 9.4 Map unification (#31) — promote the ADR-0022(c) placeholder to a real decision                                                | landed (ADR-0032)                                                                   | —          | unifier closed; map patterns (ADR-0031) cite ADR-0032 as their underlying rule                                                                                                                    |
| 9.5 Inline-clause free-variable capture (#57) — gates engine-side vs. DB-resident stdlib vocabulary, and `apply` on clause values | landed (ADR-0033)                                                                   | —          | lexical capture landed; the stdlib derived-vocabulary migration into glossary clauses is unblocked (follow-on: 3.5, T8/T3 era); parser-serialization capture pairs deferred (ADR-0033 decision 6) |

## Suggested sequencing (waves)

Waves are preferences, not gates — independent tracks (T2, T8 discuss rows, T9) can interleave whenever a blocker stalls. Checkboxes mirror the track-table statuses (see Update protocol).

1. **Wave 1 — decide the cheap gates.** Pure discussion/ADR work; every later track consumes at least one of these. Naming (9.1) has a soft deadline before T3.
   - [x] T9 complete (9.1–9.5)
   - [x] 1.1 handler-failure propagation + enum-wide catch (ADR-0034)
   - [x] 2.1 planner statistics stance (ADR-0040)
   - [x] 2.2 pattern vocabulary scope (ADR-0041)
   - [x] 2.3 AVET retro-indexing stance (ADR-0039)
   - [x] 5.2 merge semantics (ADR-0043)
2. **Wave 2 — effects.** T1.2–1.5, then 8.4. The engine's biggest missing semantic machinery; unblocks the stdlib's effect-backed surface.
   - [x] 1.2 `provide`/`use` handler machinery
   - [x] 1.3 cancellation + `collect_while` contract
   - [x] 1.4 concurrent multi-solution kernel
   - [x] 1.5 effect-backed builtins (`random`, `uuid.now`, `log` migration)
   - [x] 8.4 streams (producers ride effects) — **wave 2 complete**
3. **Wave 3 — code-in-DB.** T3 (3.1 → 3.2 → 3.3 → 3.4). Moves the prototype from session scaffolding to the decided architecture.
   - [ ] 3.1 modules/namespace decision (#3)
   - [ ] 3.2 clause-store + message-table migration
   - [ ] 3.3 ident write-side completion
   - [ ] 3.4 bytecode compiler + DB-resident cache
4. **Wave 4 — commands, branching, persistence.** T4 → 5.1 → 5.3 → 5.4; T6 once the command surface has been exercised.
   - [ ] 4.1 approval flow decision (#9)
   - [ ] 4.2 real command/transaction surface; write-stand-in migration
   - [ ] 5.1 branch/commit language surface
   - [ ] 5.3 undo under branching (#35)
   - [ ] 5.4 retention/liveness GC (#7)
   - [ ] 6.1 storage engine decision (#8)
   - [ ] 6.2 durable log + cache storage
5. **Wave 5 — browser.** 7.2 can start any time (test-harness renderer); 7.1/7.3/7.4+ follow Wave 4. 7.6 closes ADR-0010's metric contract.
   - [ ] 7.2 renderer (ADR-0010) — can start any time
   - [ ] 7.1 deployment ADR-0001 (#15)
   - [ ] 7.3 view execution model (#11)
   - [ ] 7.4 capture-set event vocabulary + keyboard focus (#39, #12)
   - [ ] 7.5 text-editing gesture (#38)
   - [ ] 7.6 golden metric-conformance tests (#36)
6. **Wave 6 — breadth & polish.** T2 remainder (2.4, 2.5), T8 remainder (8.2, 8.5), T7 polish rows (7.7).
   - [ ] 2.4 self-hosted planner (#54)
   - [ ] 2.5 text index (#33)
   - [ ] 8.2 time model (#40)
   - [ ] 8.5 static analysis (#30)
   - [ ] 7.7 polish rows (theme selection #28, style lifecycle #27, images #26, text-style flags #23, dash-style #24, z escape #37, aesthetic #14)

### Unsequenced follow-ups

Implementation debt from landed ADRs, tracked as rows in their tracks but not assigned to a wave — interleave whenever the owning track is touched.

- [ ] 2.6 filter-pattern `db_query` extension (ADR-0041)
- [ ] 2.7 AVET backfill/purge seam in `Checkout::apply` (ADR-0039)
- [ ] 3.5 stdlib derived-vocabulary migration into glossary clauses (ADR-0033; T8/T3 era)
- [ ] 5.5 two-parent merge arm in `Checkout` (ADR-0043)
- [x] 8.6 glossary `db.doc` migration to structured text (ADR-0035)

## Update protocol

- When an item lands: flip its status, note the ADR/PR, and re-verify its "Unblocks" column against reality.
- When a decision changes dependencies: redraw the affected edges in the dependency map in the same edit.
- Keep the sequencing checklist in sync: flip a wave checkbox or tick an unsequenced follow-up in the same edit that flips its track-table status.
- Open questions themselves are never tracked here — resolve them in the owning doc and the DESIGN.md table (per AGENTS.md), then reference.
