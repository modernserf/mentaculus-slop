# Phase 6: Ident resolution — written names resolve through the session ident table — plan for execution

**Status**: ready to execute. **Scope owner**: ADR-0023 (accepted at planning
time — this phase is its implementation) amending ADR-0022(e)'s amendment
chain: the phase-② stance "ident ids come from `idents::id(name)`" is demoted
from the rule to the fallback, and the ident table's write side migrates for
resolution (rendering migrated in phase ⑤; the clause store stays put with
its owning ADR). The semantics executed are database.md § Ident (names↔ids,
renames as metadata edits) and ADR-0021's "idents resolve at the caller" —
with the caller's resolution finally consulting the database's records. Like
the phase-1–5 plans, this file is an execution plan, not a subsystem doc —
exempt from the four-section convention, deletable once phase 6 lands. One
ADR-0022 amendment line is scheduled (work item 1); otherwise do not edit
ADRs or the open-questions table while executing. The design questions this
phase could have raised are *decided* in ADR-0023 (reserved-name pinning,
last-writer-wins, the clause-staleness edge, orphaned datoms) — pinned
decisions, not placeholders; if you hit an underspecified point beyond them,
choose the minimal ADR-consistent option, note it in a code doc comment, and
list it in your hand-off report.

State at planning time: phases ①–⑤ landed (kernel; session store + ranges;
collections + comprehensions; `catch`/`throw` + error values; database wiring
plus the `:load` bootstrap and the join-odometer resume fix); 285 tests
green. The machine owns a session `Db` + one live `Checkout`; the REPL's
`:load <path>` commits a file through the glossary loader as one atomic
transaction and syncs the minted `db.ident` datoms into the printer's
reverse-ident table — so loaded names *render* (`t => db.shape()`) but do
not *resolve*: `Idents::register` recomputes UUIDv5 unconditionally, so
`db.query(out, [db.datom(int(), db.doc(), v)])` fails with zero rows while
the manual indirection (`db.datom(t, db.ident(), "int"), …`) works. Eight
`debug_assert_eq!(head_id, crate::idents::id(head))` sites in `lower.rs` pin
the recomputation stance.

## Goal

One user-visible capability lands: **a written name denotes what the
database says it denotes.** After `:load docs/glossary.mnt`, names written in
any position — box heads in values, slots, goal heads — resolve through the
session ident table to the loaded entities:

```
> :load docs/glossary.mnt
loaded docs/glossary.mnt: 141 entries, 547 datoms, one transaction
> db.query(out, [db.datom(int(), db.doc(), v)])
out = {v => "a signed integer."}
v = _
 ? ;
fail()
> db.datom(int(), db.ident(), "int")
ok()
```

The manual `db.ident` indirection stays working (it is user space, ADR-0021)
but stops being the only path. Everything already working stays working:
create-by-writing (`sky()` before any record exists) still denotes the
UUIDv5 derivation, so every existing transcript is unchanged; reserved
vocabulary (`db.datom`, `list`, `log`, …) cannot be hijacked by a shadow
record; and the reverse table's rendering rules are untouched.

## Read first

1. `docs/adr/0023-ident-resolution.md` — the whole decision: (a) the
   bidirectional table as a database projection with its three sync points;
   (b) resolution = forward-map hit, else UUIDv5 fallback; (c) the reserved
   vocabulary pinned; (d) database-wins semantics — re-points, retracts,
   last-writer-wins, orphaned datoms accepted; (e) the clause-staleness edge
   accepted; (f) the loader unchanged.
2. `docs/adr/0022-prototype-interpreter-scope.md` — (e) and its amendment
   chain (the stance this phase amends; the clause store's migration stays
   deferred), (g) as amended by phase ⑤ (the session database, the write
   stand-ins, `:load`).
3. `docs/database.md` § Ident — the decided design this implements (you
   write the `db.ident`; stored as the id; renames are metadata edits); §
   Queries — "idents resolve at the caller" (the caller now resolves through
   the table).
4. `docs/language.md` — "Id indirection" (line-level statement of the same
   design; no language-level change lands here — resolution was never a
   language rule, it was a session-table rule).
5. `src/glossary.rs` — the loader's module doc (why v7 ids, why resolution
   must go through stored datoms) and `id_existing` (pending → core idents →
   stored records — the order that makes (f) of the ADR free).

## Existing substrate (do not re-create)

- **`Idents`** (`src/interp/printer.rs`) — the reverse map (`names: HashMap
  <Uuid, String>`), `register(name)` (UUIDv5 derive + reverse insert),
  `register_entity(id, name)` (reverse overwrite — database wins), `name()`.
  Exactly three `register_entity` call sites exist, one per ADR-0023(a) sync
  point: `Machine::new`'s boot walk (`machine.rs`), `Machine::transact`'s
  post-commit loop (`machine.rs`, asserts only today), and `repl::load_file`'s
  post-load walk (`repl.rs`).
- **`Lowerer::register`** (`src/interp/lower.rs`) — the single funnel every
  written box head, operator, and clause head passes through (~12 call
  sites). Resolution changes inside `Idents::register`; no lowerer plumbing
  changes.
- **`HEAD_NAMES` / `VALUE_HEAD_NAMES`** (`src/interp/builtins.rs`) and
  **`idents::ALL`** (`src/idents.rs`) — together the reserved vocabulary of
  ADR-0023(c).
- **`Db::entities_by_value` / `Checkout::datoms(None, Some(DB_IDENT), …)`**
  (`src/db.rs`) — the record-reading primitives the sync walks use (already
  in place at all three sites).
- **The phase-⑤ acceptance transcript** (`repl.rs` tests) — the create-
  by-writing workflow (`[sky(), db.ident(), "sky"]`) that decision (b) must
  not disturb; it runs byte-identical after this phase.

## Work items

### 1. ADR-0022 amendment line (scheduled)

Append a phase-⑥ amendment to `docs/adr/0022-prototype-interpreter-scope.md`
(the phase-①/②/⑤ amendment precedent), one paragraph: the ident table's
write side migrates for *resolution* — written names resolve through the
session ident table's forward map per ADR-0023, demoting the phase-②
UUIDv5-derive stance to the fallback for unrecorded names; the clause store
and message table stay put (ADR-0023(e) records the clause-staleness edge).

### 2. The forward map and the reserved guard (`printer.rs`)

- `Idents` gains `ids: HashMap<String, uuid::Uuid>`; `register(name)` becomes
  forward-hit-else-derive (deriving inserts both maps, as today's reverse
  insert); `register_entity(id, name)` overwrites both maps — except the
  forward insert is skipped when `name` is reserved (c): a helper over
  `idents::ALL` ∪ `HEAD_NAMES` ∪ `VALUE_HEAD_NAMES` names.
- Update the struct and method doc comments (the current `register` doc
  pins "UUIDv5, deterministic" as the rule; ADR-0023(b) is the new rule).
- Rendering *rules* unchanged: reverse stays database-wins unconditionally,
  `<box:…>` fallback untouched. The retract sync (work item 3) changes
  reverse-map *contents* — a mutual retracted record un-renders — not the
  rules; the asymmetry it leaves (a forked-then-retracted entity keeps
  rendering by name: its mutual guard fails) is pinned decision 4's
  consequence, not a bug to fix.

### 3. The sync points (`machine.rs`, `repl.rs`)

- Boot walk and `:load` walk: no structural change — they already iterate
  committed `db.ident` datoms into `register_entity`, which now drives both
  maps. Known corner, accepted: the walks read EAVT order (entity, then tx),
  so a name fork's boot-time winner is last-*by-entity-order*, which can
  differ from the in-session last-*writer* — a fork's winner may flip across
  a restart. Forks are an accepted consequence (d); note the corner in the
  walk's doc comment and the hand-off report.
- `Machine::transact`: collect *retracted* ident triples alongside the
  asserted ones; on commit success, a retract of `(e, DB_IDENT, name)` drops
  `names[e]`/`ids[name]` only when they still map to each other (a re-point
  must not be undone by a stale retract). Update the method doc ("sync idents"
  paragraph) to state both directions and the last-writer-wins rule.
- `repl::load_file`: doc comment gains the resolution sentence (its existing
  "re-loading mints fresh ids" note stays — the loader's `id_existing`
  resolves records first, so re-loads re-mint only names the database has
  never seen).
- `Machine::define`: doc comment gains the ADR-0023(e) clause-staleness
  note — clause bodies lower at definition time and bake the head ids
  resolved then, so a definition written before a `:load` or a re-point
  keeps the old resolution until redefined (code-in-DB subsumes; this
  comment is the ADR's only deliverable for the edge).

### 4. Demote the v5 pins (`lower.rs`)

- Remove the eight `debug_assert_eq!(head_id, crate::idents::id(head))`
  sites (lines ~209, 259, 311, 337, 399, 411, 435, 657): they assert the
  demoted stance. The invariant they guarded moves into `Idents::register`
  (ADR-0023(b)/(c) in one place). Only four sites are provably safe to keep
  — the operator heads (311, 337, 411, 435: BinaryOp/PrefixOp ops from
  ADR-0012's fixed set, all in `HEAD_NAMES`, so `register` still derives
  v5 for them). The other four must go: 209 (`fn splat` — its single
  caller passes arbitrary box heads via `@`, so `@foo(x)` over a recorded
  `foo` would panic the assert), 259 and 399 (box literal heads —
  arbitrary user names), 657 (catch handler head — a user clause name).
  When in doubt, remove.
- Module doc: "Every lowered box head is registered in the session
  reverse-ident table" → "resolved through the session ident table (forward
  hit, else UUIDv5 derivation — ADR-0023)".
- No dispatch changes: `Goal::Call` heads dispatch by name string; only
  value-position heads and slots carry ids.

### 5. Tests (`repl.rs`)

- **The goal transcript**: `:load` + `db.query(out, [db.datom(int(),
  db.doc(), v)])` — one solution, `v = "a signed integer."`, `;` exhausts;
  plus the identity round-trip `db.datom(int(), db.ident(), "int")` →
  `ok()`. The `loaded …` line is asserted by prefix only — the counts stay
  unpinned (the glossary is a living doc; the phase-⑤ test's deliberate
  stance).
- **Create-by-writing unchanged**: transact `[x(), db.ident(), "x"]` then
  `db.datom(x(), a, v)` resolves to x's entity (the ADR-0023(b) fallback in
  its pre-record form) — already covered by the phase-⑤ transcript, but pin
  the post-record form: a later `db.datom(x(), db.ident(), "x")` → `ok()`.
- **Database wins (the fork)**: write `foo()` (datoms on the derivation),
  then record `"foo"` on a fresh entity, then `foo()` resolves to the new
  entity — the pre-record datoms are orphaned (`fail()` by name). This is
  the behavior flip the phase exists for; under the old rule the last probe
  succeeded.
- **Retract and re-point**: record `"n"` on e1; retract in one tx and
  re-assert on e2 in the next; `n()` follows e2. Then retract-only: `n()`
  falls back to the derivation (no record → v5) and yields no rows —
  provided no data datoms were written under `"n"` before the record; the
  fallback re-reaches any such pre-record datoms, so the test writes none.
- **Reserved pin**: transact an imposter claiming `"db.datom"`; the record
  stores and renders, and nothing is hijacked: `db.datom(…)` still
  dispatches the builtin (dispatch is by head string), and the pattern-head
  check still sees the pinned derivation — `db.query(out, [db.datom(e,
  db.datom(), v)])` → `fail()`, zero rows, never a does-not-exist throw.
- Full suite green with every phase transcript byte-identical.

### 6. Docs

- `docs/database.md` § Ident: one bullet — the prototype realization (the
  session ident table is a bidirectional projection of committed `db.ident`
  datoms; written names resolve through it; reserved vocabulary pinned;
  ADR-0023 pointer).
- Code doc comments per work items 2–4. `glossary.rs`'s module doc softens
  ("resolution must go through stored datoms" → the session resolves through
  the synced table, whose source is those datoms).
- No language.md change ("Id indirection" is already the decided wording);
  no glossary.mnt change (`db.ident`'s `db.doc` already says it: "code
  refers to names, storage holds ids"); no new open-question rows — the
  residuals (name uniqueness, clause staleness) are ADR-0023 follow-up work
  with owning ADRs.

## Pinned decisions — do not re-litigate

1. **Resolution = forward hit, else derivation** (ADR-0023(b)); the derivation
   is a *provisional* id for unrecorded names, never re-derived for recorded
   ones.
2. **Reserved vocabulary pinned to the derivation** (c): `idents::ALL` ∪
   `HEAD_NAMES` ∪ `VALUE_HEAD_NAMES`; shadow records render but never resolve.
3. **The table is a projection** (a): three sync points, no lazy per-head
   database queries in the lowerer; last-writer-wins on conflicting records
   (d); the database layer does not enforce `db.ident` uniqueness today.
4. **Retract sync drops only mutual mappings** (work item 3).
5. **Clause staleness accepted** (e): definitions bake ids until redefined;
   code-in-DB subsumes.
6. **Orphaned datoms accepted** (d): write-before-record forks leave old
   datoms reachable only by explicit id.
7. **The loader is untouched** (f).

## Verification

- `cargo +nightly fmt`, `cargo build`, `cargo test` after each work item;
  the doc-example drift tests and glossary lint gate the docs step.
- The Goal transcript, run by hand, plus its pinning test.
- Every existing transcript test byte-identical (the create-by-writing
  workflow is the canary for decision (b) regressions).

## Hand-off report

List: any assert site kept vs removed (work item 4) and why; any doc comment
rewordings beyond the named ones; confirmation that `lower.rs` plumbing is
otherwise untouched; the boot-walk fork-order corner (work item 3) as
accepted; the deferred follow-ups (name-uniqueness validation,
clause-staleness closure) with their owning-ADR pointers.
