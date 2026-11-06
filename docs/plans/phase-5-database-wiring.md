# Phase 5: Database wiring — `db.datom`/`db.query` + session writes — plan for execution

**Status**: ready to execute. **Scope owner**: ADR-0022 — this phase is the
"⑤ `db.datom`/`db.query` wiring against `db.rs`'s checkout" line of its phase
plan. The semantics executed are ADR-0021 (the database owns the planned
datom-pattern interface; the engine plans primitive patterns; no Datalog
evaluator) and database.md § Queries / § Index membership policy / § Values
and groundness. The language-level transaction surface is *not* decided
anywhere — the command/approval flow is open question #9 and code-in-DB has a
future ADR — so this plan ships the same kind of bridge phase ① shipped for
`log`: native write stand-ins, recorded as such, migrating when the owning
ADRs land. Like the phase-1–4 plans, this file is an execution plan, not a
subsystem doc — exempt from the four-section doc convention, deletable once
phase 5 lands. One ADR-0022 amendment is scheduled (work item 1); otherwise
do not edit ADRs or the open-questions table while executing — questions
#9/#52/#53/#54/#55 all stay open, and this plan's stances are placeholders
recorded here and in the amendment, the same move as ADR-0022(c)'s map
unification. If you hit an underspecified point beyond that, choose the
minimal ADR-consistent option, note it in a code doc comment, and list it in
your hand-off report.

State at planning time: phases ①–④ landed (kernel, session store + ranges,
collections + comprehensions, `catch`/`throw` + standard error values);
261 tests green. The throw machinery is phase-④-shaped (`Resume::Catch`,
`unwind_throw`, `db.error.unhandled` root wrap, the native message table in
`printer.rs`'s `error_message`). `src/db.rs` already contains the entire
ADR-0021 middle layer — `Checkout::datoms(entity, attribute, value)` with
`plan_datom`'s binding-shape dispatch, AVET gating, retraction-aware reads —
plus `Db::transact` (ground-before-assert, command datom, constraint checks,
UUIDv7 tx stamping) and `Db::new`'s core-ident seeding. Nothing in the
interpreter touches any of it: the machine has no `Db`, the session store is
still the ident table + clause map, and `db.datom`/`db.query` dispatch-miss
into `does_not_exist`. Phase ④'s hand-off flagged the native message table as
the third prototype stand-in awaiting DB wiring; this phase adds a fourth
(the write stand-ins) but migrates none of the three — code-in-DB stays
deferred.

## Goal

Six user-visible capabilities land:

1. **A session database.** The machine owns a real `Db` and one live
   `Checkout` (the session basis), booted through `Db::new()`'s core-ident
   seeding. State persists across REPL entries — transactions are effects,
   never rolled back by backtracking or by `for_each_solution` checkpointing.
   This begins the ident table's read-side migration (ADR-0022(e)): the
   database is seeded with `db.ident` datoms for every core ident, and
   committed user idents sync into the session reverse-ident table, so
   entity uuids render by name.
2. **`db.transact/1` and `db.retract/1`** — the write stand-ins. Each call is
   one transaction: a list of `[entity, attr, value]` triples (3-item list
   boxes), asserted or retracted against the session basis, stamped with an
   auto-minted UUIDv7 command id (the approval flow, #9, is open — the
   stand-in approves itself). `Db::transact`'s rejections surface as
   standard throws: a non-ground value slot throws
   `db.error.type_mismatch("ground", "var")`; a constraint violation throws
   the new `db.error.constraint(entity, attr, constraint)` (capability 5).
3. **`db.datom/3`** — the ADR-0021 pattern goal. Binding-shape dispatch
   through `Checkout::datoms` (all eight shapes, AVET gating included),
   solutions in index order, retracted datoms absent, one solution per stored
   datom (duplicate asserts match twice). Attribute and entity slots are
   attr/entity uuids — box literals resolve at the caller through the ident
   table, exactly database.md's "idents resolve at the caller". Unknown attrs
   and plain misses fail; never an error.
4. **`db.query/2`** — the planned unit. Patterns are ordinary boxes —
   `db.datom(e, a, v)` values in a list. The unit is data-in/data-out: the
   pattern list is evaluated at call time (enclosing bindings enter as
   constants; free variables in the patterns are pattern-local), the planner
   permutes patterns for selectivity (the only reordering anywhere), and
   `out` binds to the variable bindings — a map from id-carrying
   variable-reference values to their solution bindings, the first real
   consumer of the decided groundness machinery (database.md, "an id-carrying
   variable reference is a ground, storable value"). The v1 planner is a
   fixed shape-class ranking with no statistics — the placeholder stance for
   #52 — and its determinism contract holds: same query + same checkout ⇒
   same plan ⇒ same order.
5. **`db.error.constraint`** joins the ADR-0016 enum ("more join when
   concrete need appears" — the need is `db.transact`'s constraint throw):
   `db.error.constraint(entity, attr, constraint)`, mirroring
   `TxError::ConstraintViolation`'s fields as value slots, with a message
   table entry.
6. **Variable-reference rendering.** Id-carrying varrefs render as their
   name — presentation-only, exempt from the round-trip guarantee exactly
   like the printer's `<box:id>` placeholder (a varref cannot be written in
   source; the notation question #2/#5 owns that). Id-less vars keep
   rendering `_`.

When done, this transcript works (user input after `>`; the `;` is shown on
the ` ? ` prompt line for readability; `sky`/`sea`/`magenta` are idents whose
UUIDv5 ids order magenta < sky < sea, which is what the index-order lines
below reflect):

```
> db.transact([[sky(), db.ident(), "sky"], [sea(), db.ident(), "sea"], [sky(), color.background(), 1], [sea(), color.background(), 2], [sky(), color.foreground(), 10], [sea(), color.foreground(), 20]])
ok()
> db.datom(e, color.background(), 1)
e = sky()
> db.datom(sky(), color.background(), 1)
ok()
> db.datom(sky(), color.background(), 2)
fail()
> db.datom(e, color.background(), v)
e = sky()
v = 1
 ? ;
e = sea()
v = 2
 ? ;
fail()
> db.query(out, [db.datom(e, color.background(), v), db.datom(e, color.foreground(), 10)])
out = {e => sky(), v => 1}
> db.query(out, [db.datom(e, color.background(), v), db.datom(e, color.foreground(), f)])
out = {e => sky(), v => 1, f => 10}
 ? ;
out = {e => sea(), v => 2, f => 20}
 ? ;
fail()
> db.query(out, [db.datom(_, color.background(), v)])
out = {v => 1}
 ? ;
out = {v => 2}
 ? ;
fail()
> ident(out, name):: db.datom(id, db.ident(), name), out = id end
ok()
> ident(e, "sky")
e = sky()
> db.datom(e, db.ident(), "sea")
e = sea()
> db.transact([[color.background(), db.constraint(), db.constraint.unique()], [color.background(), db.index(), db.index.avet()]])
ok()
> db.datom(e, color.background(), 1)
fail()
> db.datom(e, color.background(), v)
e = sky()
v = 1
 ? ;
e = sea()
v = 2
 ? ;
fail()
> db.transact([[magenta(), db.ident(), "magenta"], [magenta(), color.background(), 2]])
Error: constraint violation: db.constraint.unique() on color.background()
> catch(db.error.constraint(en, at, c):: log(c) end, [db.transact([[sea(), color.background(), 2]])])
db.constraint.unique()
en = sea()
at = color.background()
c = db.constraint.unique()
> db.retract([[sea(), color.background(), 2]])
ok()
> db.transact([[magenta(), db.ident(), "magenta"], [magenta(), color.background(), 2]])
ok()
> db.datom(e, color.background(), 2)
e = magenta()
> x = 5, db.transact([[sea(), color.background(), y]])
Error: type mismatch: expected ground, received var
```

Notes on the transcript: entry 2 is the (attr, value) shape before any AVET
declaration — AEVT range + value filter; entry 5 is the attr-only shape
(AEVT range) streaming in entity order — sky's id sorts before sea's, which
is why sky's row comes first; entry 6 demonstrates the planner's only
permutation (the (attr, value) pattern plans ahead of the attr-only pattern,
and the literal `10` enters as a bound constant) while `out` carries exactly
the named pattern variables; entry 7 is the join with three pattern-local
variables, `out`'s key order following first-occurrence (e, v, f); entry 8
pins placeholder exclusion from `out`; entries 9–10 are the resolution
vocabulary as a *user clause* over the pattern goal — no `db.ident` builtin
exists (the high layer is user space, ADR-0021); entry 11 declares AVET +
`unique` on `color.background` in one transaction (metadata datoms take
effect before data datoms within a tx — here there are none); entry 12 is
the documented AVET non-retro-indexing gap (#55) observed end-to-end —
sky's `1` was asserted before the declaration, so the (attr, value) shape
now misses it, while entry 13's attr-only shape still sees both rows;
entry 14 is the unique-constraint throw — the constraint's lookup-backstop
unions AVET with a scan, so sea's pre-declaration `2` is still seen; entry
15 catches the new standard error value as data; entries 16–18 complete the
retract-retry cycle, with magenta's `2` visible to the (attr, value) shape
because it was asserted *after* the AVET declaration; entry 19 shows the
non-ground throw — assert never binds (`y` stays unbound), matching
ground-before-assert. Persistence across entries is exercised throughout:
every entry after the first reads entry-state written by earlier ones.

## Read first

1. `docs/adr/0022-prototype-interpreter-scope.md` — the phase plan (line ⑤),
   (e) as amended (the session store and its migration stance — this phase
   begins the ident table's read-side migration; the clause store does not
   move), (f) (REPL interaction; the value printer's standing round-trip
   target — varrefs join `<box:id>` in the exemption list), (g) (the builtin
   surface this phase extends), (i) (the IR is the future bytecode
   compiler's input).
2. `docs/adr/0021-query-interface-ownership.md` — the whole contract this
   phase implements: the middle layer is the database's language surface;
   per-pattern index selection from binding shapes; permutation allowed only
   within the pure `db.query` unit; planner-deterministic (not
   programmer-predictable) solution order; no Datalog evaluator; engine
   consumers share one lookup implementation (already true in `db.rs`).
3. `docs/database.md` § Queries — the pattern-goal and planned-unit
   paragraphs (all eight shapes, index order, fully-ground-or-free slots,
   partially-ground values plan free and unify per solution, duplicate
   asserts match twice, fail-never-error, AVET-only-from-declaration + #55,
   `out` bound to the variable bindings, permutation bounds); § Index
   membership policy (AVET opt-in, `unique` implies AVET, VAET
   ref-value-driven — no VAET arm this phase); § Values and groundness
   (id-carrying variable references are ground, storable values — the `out`
   map's keys); § Types (the `db.index`/`db.constraint` datom shapes the
   transcript declares); § Ident (names↔ids, resolution at the caller).
4. `docs/adr/0016-error-value-model.md` — errors are box values; the enum
   extends when concrete need appears (`db.error.constraint` joins here);
   the message table renders standard cases natively until
   `db.error.message` goals run (code-in-DB).
5. `docs/adr/0019-uuid-values.md` — uuid values are 0-item boxes; the
   database's ref-value convention. Entity and attribute slots are uuid
   values; a bound slot holding any other value can never match.
6. `docs/adr/0004-map-keys.md` — keys are ground at insertion, values may
   vary. The `out` map is engine-constructed with varref keys (ground by
   definition — they carry ids) and resolved values.
7. `docs/plans/phase-4-catch-throw-and-error-values.md` § Hand-off — the
   third-stand-in note (message table) this phase's amendment references,
   and the error-rendering conventions (`error_message` in `printer.rs`).

## Existing substrate (do not re-create)

- **`Checkout::datoms(entity, attribute, value)`** (`src/db.rs`) — the
  planned lookup, complete: `plan_datom` dispatches all eight binding shapes
  (`EavtProbe`, `Avet` when the attr declares it — a `unique` constraint
  counts, else `AevtFilter`, `EavtRange`, `AevtRange`, `Scan`), streams in
  the serving index's order, no dedup, retracted datoms absent, yields only
  `Op::Assert` datoms with asserting tx. Slots are `Option` (free) or
  `&Value` (bound); `db.rs` tests already assert on `plan_datom`'s choices.
- **`Db`** — the log + `transact` (ground check per datom via
  `Value::ground`, fresh UUIDv7 tx, `db.tx.command` datom from `cmd_id`,
  constraint verification, TEAV-stamped apply-or-nothing), `new()` (seeds
  `idents::ALL` as `db.ident` datoms through one transaction), `checkout()`
  (full-log replay in tx order), `ident_id(name)` (log walk over `db.ident`
  datoms — not used by the interpreter; `idents::id` is the derivation
  point).
- **`TxError`** — `NonGroundValue { entity, attribute }` and
  `ConstraintViolation { entity, attribute, constraint }` with
  `ConstraintKind::{One, Unique, Required}`.
- **`Value`** (`src/value.rs`) — `is_ref()`/`ref_id()` (0-item box ⇔ uuid
  value), `ground()` (id-carrying varrefs are ground), `ValueData::Var {
  name, id: Option<VarId> }` (id-less = bindable), total ordering
  (type-tag-first, varrefs by id, id-less vars by name), `Value::map`
  (`im::OrdMap<Value, Option<Value>>`).
- **The machine's generator contract** (`src/interp/machine.rs`) —
  `Flow::Choice(Cont)` + choicepoint snapshot/restore: `range.to`'s
  `Cont::Range` is the template for row-walking generators (bind candidate →
  `Proceed`; on resume the machine has restored the entry subst → advance).
  `for_each_solution` checkpoints only goals/choicepoints/subst/resuming —
  adding `Db`/`Checkout` fields to `Machine` touches no checkpoint path.
  `unify_term_value(term, value)` is the per-slot binding primitive;
  `resolve_value`/`materialize` classify slots.
- **`HEAD_NAMES`/`VALUE_HEAD_NAMES`** (`src/interp/builtins.rs`) — the
  seeding + lowering-collision lists; `Idents::register` is deterministic
  (`idents::id`, UUIDv5).
- **The printer's placeholder precedent** (`src/interp/printer.rs`) —
  unknown-id boxes render `<box:id>` (documented as not round-trippable);
  `error_message`'s match arms are the native message table.

## Work items

### 1. ADR-0022 amendment (scheduled)

Append a phase-⑤ amendment to `docs/adr/0022-prototype-interpreter-scope.md`
(the phase-① and phase-② amendment precedent), recording:

- (g)'s surface gains `db.datom`/`db.query` (ADR-0021's middle layer, the
  phase line) and the write stand-ins `db.transact`/`db.retract` — native
  builtins, one transaction per call, auto-minted UUIDv7 command id, the
  **fourth prototype stand-in** (after the ident table, the clause store,
  and the phase-④ message table), migrating when the command/approval (#9)
  and code-in-DB ADRs land. The amendment does not decide the real
  transaction surface — it records the bridge.
- (e)'s migration status: the ident table's read-side migration begins (the
  database seeds core idents; committed idents sync into the printer's
  reverse table). The clause store and the message table stay put
  (code-in-DB deferred).
- The placeholder stances for the open questions this phase touches but does
  not resolve: #52 (the v1 planner ranks shape classes, no statistics),
  #55 (AVET non-retro-indexing observed, unchanged), #9 (self-approving
  command stand-in), #2/#5 (varrefs render by name, notation open).

### 2. Machine: the session database (`machine.rs`)

Add `db: Db` and `checkout: Checkout` to `Machine`; `Machine::new` (and
`Default`) boot with `Db::new()` + `db.checkout()`. Add
`fn transact(&mut self, op: Op, triples: Vec<(uuid::Uuid, uuid::Uuid,
Value)>) -> Result<TxId, TxError>` — split-borrows `db`/`checkout` into
`Db::transact(&mut self.db, &mut self.checkout, cmd_id, datoms)` with
`cmd_id = uuid::Uuid::now_v7()` (the stand-in's self-approval), building
`Datom`s with the given `Op`. On success, sync idents: register into
`self.idents` every `(entity → name)` implied by an `Op::Assert` triple whose
attr is `db.ident` (value must be a string; skip others silently — the
sync is best-effort presentation, not semantics). Boot seeding: after the
`HEAD_NAMES`/`VALUE_HEAD_NAMES` loops, register every name in
`idents::ALL` (so `db.ident()`, `db.constraint.unique()`, `db.index.avet()`
… render by name), and sync any `db.ident` datoms already in the log the
same way (one walk of `checkout.datoms(None, Some(DB_IDENT), None)`).

Document on the fields: the session basis is the log's default checkout in
`Db::transact`'s sense; nothing checkpoints it — backtracking never rolls a
transaction back (transactions are effects, ADR-0011's model; a
`db.transact` inside a `collect` body or a clause body mutates per goal
order, observably).

### 3. `db.datom/3` (`builtins.rs`)

A `Choice` builtin shaped like `range_to`, plus a shared slot classifier:

- **Slot classification** (one helper, reused by `db.query`): deref +
  materialize each slot term. An id-less var (or unbound after
  materialization) → `Free`. A ref value (`is_ref()`) → `Bound(uuid)` (via
  `ref_id()`). A ground non-ref value → `NeverMatches` (entity/attr slots
  hold uuid values; anything else — int, string, non-empty box, map — fails
  the goal: fail-never-error, database.md). A value containing id-less vars
  (only possible in the value slot) → `FreeButUnify` (database.md: "plans as
  a free slot and unifies per solution").
- **Execution**: map the slots to `Option<&Value>` probes (`Bound(uuid)` →
  `Value::box_(uuid, vec![])`; `FreeButUnify` and `Free` → `None`;
  `NeverMatches` → `Flow::Fail` immediately), call
  `machine.checkout.datoms(e, a, v)`, materialize to `Vec<Datom>` — the
  **snapshot-at-call** (pin: reads are pure; a transaction committed later
  in the same entry never affects an in-flight enumeration; this is
  language.md's "a task holds a basis checkout as a fixed snapshot"). Empty
  snapshot → `Flow::Fail`.
- **`Cont::DatomRows { rows: Vec<Datom>, next: usize, e/a/v: Term }`** —
  new variant (builtins.rs `Cont`). First execution binds row 0's values
  into the subst via `unify_term_value` on each slot term (entity/attr →
  `Value::box_(uuid, vec![])`, value → the stored `Value` clone) and
  returns `Flow::Choice`. On resume (subst restored by the machine), advance
  `next`, re-bind; exhausted → `Flow::Fail`. Note in the `Cont` docs:
  unification failure of a *later* row's partially-ground value slot skips
  that row (continue advancing), not the whole goal.

Register `"db.datom"` in `HEAD_NAMES`.

### 4. `db.query/2` (`builtins.rs`)

The planned unit, data-in/data-out:

- **Evaluate the pattern list**: materialize the second argument term. Non-list
  (non-`list` box, or not a box/map) → throw
  `db.error.type_mismatch("list", received-type-name)`. Empty list → one
  solution, `out` = the empty map (`Flow::Proceed`; nothing to plan).
- **Validate patterns**: each item must be a box whose head id is
  `idents::id("db.datom")` with exactly 3 items. Wrong head or arity →
  throw `db.error.does_not_exist(rendered-head, item-count)` (the pattern
  *is* the call — a dispatch miss; the head renders by ident name when the
  session table knows it, `<box:…>` otherwise, matching the
  does-not-exist message convention). A non-box item → throw
  `db.error.type_mismatch("pattern box", received-type-name)`.
- **Plan (v1 placeholder for #52)**: classify each pattern's three slots at
  unit entry (the classifier of item 3, against the machine subst —
  `FreeButUnify` counts as free for planning). Rank by shape class:
  3 bound = 0; attr+value = 1; entity+attr = 2; attr only = 3; entity only
  = 4; value-only/nothing = 5. Stable-sort patterns by rank (written order
  preserved within a class). The plan is fixed at entry — no re-planning —
  but slot dereference at row-evaluation time is dynamic, so an outer
  pattern's bindings tighten an inner pattern's filtering automatically.
- **Evaluate**: materialize each planned pattern's rows at entry
  (`checkout.datoms` → `Vec<Datom>`; the unit is pure — no write goal can
  run inside it — so entry-time snapshots are the one-checkout contract).
  Nested-loop join over a scratch subst (`self.subst.clone()` at entry,
  `Subst` is `im`): per candidate row, deref each slot against the scratch
  subst (now possibly bound by an outer loop), skip rows whose bound slots
  don't match, `unify_term_value` free slots into the scratch. Full join
  success → build `out`: an `OrdMap` with one item per *named* pattern
  variable (`Term::Var { name: Some(_), id }` — placeholders are
  `name: None` and are excluded; distinct = distinct `VarId`; key =
  `Value::var_trail(name, id)`, the id-carrying varref) mapped to the
  variable's scratch-resolved value; `unify_term_value` the `out` term with
  `Value::map(map)` in the *machine* subst → `Flow::Choice`.
- **`Cont::QueryJoin { patterns: Vec<PatternPlan>, indices: Vec<usize>,
  base: Subst, out: Term, vars: Vec<(String, VarId)> }`** — new variant;
  `PatternPlan { rows: Vec<Datom>, slots: [Term; 3] }`. Resume: reset
  scratch from `base`, advance the innermost non-exhausted index
  (odometer), rebuild downward; exhausted everywhere → `Flow::Fail`.

Register `"db.query"` in `HEAD_NAMES`. Document on the builtin: patterns are
pattern-local — free variables bind inside the unit and flow out only
through `out`; enclosing bindings enter as constants through evaluation;
`out` is unified, not assigned (an `out` term that fails to unify with the
bindings map fails the goal, ordinary unification).

### 5. Write stand-ins: `db.transact/1`, `db.retract/1` (`builtins.rs`)

- **Decode the argument**: materialize the term; must be a `list` box whose
  items are 3-item `list` boxes (the `[e, a, v]` triple notation — note in
  the docs that database.md's DB-notation triples `(e, a, v)` have no
  concrete-syntax reading yet; the list form is the v1 stand-in notation).
  Entity and attr slots must be ref values (`ref_id()`); the value slot is
  any value (groundness is `Db::transact`'s check). Wrong shape anywhere →
  throw `db.error.type_mismatch("[entity, attr, value]", received)`.
- **Execute**: `machine.transact(Op::Assert, triples)` /
  `machine.transact(Op::Retract, triples)`; `Ok(_) | Err(NonGroundValue…)`.
- **`TxError` → throws**: `NonGroundValue` →
  `db.error.type_mismatch("ground", "var")` (expected/received type names
  per ADR-0016; "ground" is the expected store-shape name — noted as a
  stand-in choice). `ConstraintViolation { entity, attribute, constraint }`
  → `db.error.constraint(entity, attr, constraint)` (item 6), with
  `ConstraintKind` mapped to its ident value (`db.constraint.one()` /
  `db.constraint.unique()`; `Required` cannot occur yet — `db.rs` enforces
  requiredness outside `transact`'s constraint check; map it anyway for
  totality, flagged in a comment).
- Deterministic, single-solution: `Flow::Proceed` on success. Document the
  effect marking: rides no handler machinery (like `log`), migrates onto
  ADR-0011 / the command ADR with the real transaction surface.

Register `"db.transact"`, `"db.retract"` in `HEAD_NAMES`.

### 6. `db.error.constraint` — enum, values, messages (`builtins.rs`, `printer.rs`, `stdlib.md`, glossary)

- ADR-0016 shape: `db.error.constraint(entity, attr, constraint)` — three
  `value()` slots (uuid values all). Constructor next to `does_not_exist`/
  `type_mismatch`; head joins `VALUE_HEAD_NAMES` (it is an error *value*,
  never callable).
- Message table (`printer.rs` `error_message`): `"constraint violation:
  {constraint} on {attr}"` with both slots rendered as values (e.g.
  `constraint violation: db.constraint.unique() on color.background()`).
- Additive docs: stdlib.md "Errors" gains the case (the phase-④ precedent —
  `db.error.does_not_exist` was added there in-phase); a glossary entry in
  `docs/glossary.mnt` (`db.doc` + `db.schema(db.error())` + extends, matching
  the sibling cases) — `cargo test`'s glossary lint must stay green.

### 7. Printer: varref rendering (`printer.rs`)

`ValueData::Var { name: Some(n), id: Some(_) }` renders as `n` (the
id-carrying varref — `out`'s keys). `id: None` keeps `_`. Document the
round-trip exemption next to the `<box:id>` placeholder: varrefs are
engine-constructed data (a source variable re-parses to a fresh id), name is
presentation only, value equality/ordering is by id. The standing
`value_roundtrip` test target is unaffected (varrefs never appear in
parser-produced values); add a printer test asserting the new arm and the
map rendering `{e => sky()}` shape.

### 8. REPL (`repl.rs`) — verification only

No protocol changes. The transcript's cross-entry persistence, ident sync
rendering (`e = sky()` — entity uuids rendering as 0-item box literals by
synced name), and error lines all flow through existing paths. Confirm the
` ? ` protocol under multi-solution `db.datom`/`db.query` entries and that
`log` output interleaves with solution lines unchanged.

### 9. Docs (non-ADR, additive)

- Work item 1's amendment (the only ADR edit).
- stdlib.md + glossary per item 6.
- Flags for the next doc pass (do **not** edit these this phase; list them
  in the hand-off report): database.md § Queries gains the pins (the `out`
  varref-map shape, snapshot-at-call, the v1 shape-class planner, the
  `[e, a, v]` triple notation as stand-in, the `db.query` data-in/data-out
  contract); the glossary's `db.datom`/`db.query` `db.doc` strings gain the
  same one-line refinements; language.md is untouched (no new language-level
  semantics — the goals are builtin surface).

## Pinned decisions — do not re-litigate

1. **The session database lives on `Machine`.** `db: Db` + `checkout:
   Checkout`, one basis, persisted across REPL entries. No checkpoint path
   saves or restores it — transactions are effects; backtracking never
   un-writes one. This is the prototype reading of "a task holds a basis
   checkout as a fixed snapshot"; multi-basis (branches, as-of) is ADR-0008
   territory, untouched.
2. **Snapshot-at-call for datom reads.** `db.datom` and `db.query`
   materialize their rows when the call (or unit) first executes; later
   transactions in the same entry are invisible to in-flight enumerations.
   The discriminating test: a choicepoint held across a `db.transact` must
   not see the new rows on resume.
3. **Writes are native stand-ins.** `db.transact`/`db.retract`, one
   transaction per call, self-approved (auto-minted UUIDv7 command id, #9
   open). No rollback, no retry, no batching beyond the one list argument.
   They migrate when the command/approval and code-in-DB ADRs land; this
   plan decides nothing about that surface.
4. **Slot readings are fail-never-error.** A bound entity/attr slot that is
   not a ref value fails the goal (it can never match a uuid value); an
   unknown attr fails; a plain miss fails. Only `db.transact`'s decode
   errors and `TxError`s throw (wrong shapes are type mismatches — a decode
   problem, not a miss).
5. **Triples are 3-item list boxes** `[e, a, v]` — the stand-in notation
   until the DB-notation triple `(e, a, v)` gets a concrete-syntax decision
   (#2 territory). Entity/attr slots are written as box literals
   (`sky()`, `db.ident()`); resolution through `idents::id` at the caller
   is the whole story — there is no `db.ident` resolution builtin
   (resolution-as-goal is a user clause; the transcript shows it).
6. **`db.query` is data-in/data-out.** Patterns are pattern-local;
   enclosing bindings enter as constants through evaluation; results flow
   only through `out` — a map keyed by id-carrying variable references
   (named variables only, placeholders excluded, first-occurrence key
   order). `out` is unified, not assigned. The row-list alternative (one
   list per pattern) was considered and rejected: rows are derivable from
   `db.datom` directly; bindings-as-data is what the planned unit adds.
7. **The v1 planner is shape classes, no statistics.** Rank + stable sort at
   unit entry, fixed plan, dynamic slot deref at row-evaluation time.
   Planner-determinism holds by construction. #52 stays open — this is a
   placeholder stance, like ADR-0022(c)'s map unification.
8. **`db.error.constraint(entity, attr, constraint)`** — three `value()`
   slots mirroring `TxError::ConstraintViolation`; the message renders
   constraint and attr as values. `NonGroundValue` maps to
   `db.error.type_mismatch("ground", "var")` — a stand-in shape, revisited
   with the transaction ADR.
9. **Varrefs render by name, exempt from round-trip** — the `<box:id>`
   precedent; notation owned by #2/#5.
10. **The clause store, message table, and bytecode ambitions do not move.**
    Code-in-DB is deferred with its owning ADR; this phase migrates only
    the ident table's read side (seed + sync).
11. **No floats, no VAET arm, no tx-slot patterns, no predicate patterns
    (#53), no history/as-of reads.** `db.datom`'s value slot compares by
    value equality on stored values only; partially-ground value terms
    unify per solution (unification may bind pattern variables, never
    stored data).

## Testing

New tests in `src/interp/` (machine/builtins style — `run_ok`/solutions
helpers as the earlier phases added them) plus the printer test of item 7;
`src/db.rs` is untouched (its `plan_datom` assertions already cover the
index layer). Aim for:

1. **Shape coverage end-to-end** (through the goal layer, not just
   `plan_datom`): all-bound probe; attr+value before declaration (AEVT
   filter) and after (AVET — miss for pre-declaration values, the #55 gap,
   pinned by test); entity+attr; attr-only; entity-only; value-only; scan.
   Assert solution *sets* and *determinism* (two identical queries →
   identical sequences) rather than predicting uuid order.
2. **Index-order composition**: `db.datom` feeding `list.collect` preserves
   index order (the ADR-0021 order-composition guarantee); duplicate assert
   (same value, two txs, no retract) matches twice, adjacent.
3. **Retraction**: retracted datoms absent from every shape; re-assert
   visible again.
4. **Snapshot-at-call** (pin 2's discriminating test): hold a `db.datom`
   choicepoint across a `db.transact` (e.g. via a clause that fails after
   the write) — resumed enumeration excludes the new rows; a *fresh*
   enumeration sees them.
5. **`db.query`**: permutation safety (a query whose written order is
   pessimal yields the same solution set as its hand-ordered equivalent);
   joins across two patterns with a shared variable; constants entering
   from the enclosing scope; placeholder exclusion; varref key identity
   (same variable in two patterns → one key); empty pattern list → one
   solution, `out = {}`; `out` unification failure fails the goal; planner
   determinism (identical entry twice → identical output).
6. **Writes**: transact/retract round trip; persistence across
   `run_session` entries; metadata-then-data in one tx (AVET usable in the
   declaring tx); unique violation throw (including the pre-declaration
   backstop case); `one` violation via explicit-retraction rejection;
   `required` violation (an `attr_required` declaration stranding an
   existing member — the ADR-0020 declaration-time scan surfacing through
   the throw); non-ground throw; wrong triple shape throws; `db.transact` inside a
   `range.to` loop mutates per iteration (effect observability).
7. **Errors as data**: catching `db.error.constraint` and matching on
   slots; the message table output for the new case; `does_not_exist` for
   foreign pattern heads (`db.query(out, [foo(x)])`) and wrong arities.
8. **Rendering**: entity uuids render by synced ident; `db.ident()` and
   `db.constraint.unique()` render by boot-seeded name; varref keys render
   by name inside `out`'s map; the acceptance transcript as a session test.
9. **Regression**: the full existing suite green — in particular, no
   existing test observable changes except that the four new heads now
   dispatch instead of throwing `does_not_exist`.

## Workflow

- `cargo +nightly fmt`, `cargo build`, `cargo test` after each work item;
  the glossary lint (item 6) gates the docs step.
- This repository uses **`jj` (jujutsu)**, not git — no git-specific
  workflows.
- Keep `Cont` variants and the slot classifier documented at their
  definitions (they are the phase's only new kernel-adjacent machinery);
  everything else follows the range-generator template.

## Out of scope (later work, unchanged)

- **Code-in-DB and store migration** — the clause store, the native message
  table, and `db.ident` as engine-delegated resolution all stay; the future
  code-in-DB ADR owns their migration (phase-④ hand-off item 6 recorded the
  message table; the amendment adds the write stand-ins to its problem
  list).
- **The real transaction surface** — command/approval flow (#9), language
  level transaction goals, `db.constraint.one` sugar, undo (#35). The
  stand-ins decide none of it.
- **Branches, as-of/history reads** (ADR-0008 basis selection); **VAET
  arm** for ref values; **tx-slot patterns** (ADR-0021's noted extension);
  **AVET retro-indexing** (#55 — observed, not changed); **predicate
  patterns, negation, aggregation** (#53); **planner statistics** (#52);
  **self-hosted planner** (#54); **live/incremental queries**.
- **`provide`/`use`, `collect_while`, real concurrency** (ADR-0011 over
  this kernel); **floats and `//3`** (ADR-0022(c) amendment); **multi-clause
  predicates**; **uuid generation goals** (`uuid.*` — entity ids come from
  box-literal idents this phase); **`db.error.message` goals running for
  real** (the native table stands in).

## Hand-off report

When done, report: what landed (files + LOC), the acceptance transcript as
actually run (with the real magenta/sky/sea ordering if it differs from the
computed one), every unspecified behavior you had to choose (with the
choice), test counts, and anything that should feed the next plan or the
future DB ADR. In particular:

1. **Kernel deltas**: confirm none were needed — `Flow::Choice` +
   `Cont` resume carried both new generators, `for_each_solution`
   checkpointing needed no `Db` awareness, and no existing `Resume`/witness
   path changed.
2. **Snapshot-vs-live**: the pin-2 discriminating test's actual behavior,
   and whether any test *wanted* live reads (if so, note it — that is #55-
   adjacent evidence for the docs pass, not a reason to change the pin).
3. **The planner as landed**: the exact rank table, any tie-breaking
   subtleties, and the determinism test's shape. Flag whether static
   planning produced any visibly bad order in the tests (evidence for #52's
   eventual resolution).
4. **`out` ergonomics**: how the varref-keyed map reads in practice at the
   REPL, whether the by-name rendering suffices, and anything the notation
   questions (#2/#5) should hear about it.
5. **Error strings as landed**: the exact `error_message` output for
   `db.error.constraint` and the non-ground type-mismatch line, plus every
   REPL expected-text change.
6. **Stand-in inventory**: confirm the amendment records the fourth
   stand-in (writes) and the ident table's partial migration, and list
   anything else the codein-DB ADR's problem list should carry (e.g. the
   `Required` mapping's totality comment).
