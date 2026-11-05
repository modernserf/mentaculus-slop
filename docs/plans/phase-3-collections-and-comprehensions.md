# Phase 3: Collections + comprehensions — plan for execution

**Status**: ready to execute. **Scope owner**: ADR-0022 (read it first — this
phase is the "③ collections + comprehensions" line of its phase plan, and
decision (b)'s "`try_and` is ordinary conjunction for now" simplification).
Like the phase-1/2 plans, this file is an execution plan, not a subsystem doc
— exempt from the four-section doc convention, deletable once phase 3 lands.
Do not edit ADRs or the open-questions table while executing (no amendment is
scheduled this phase — the one semantic supersession this phase makes is of a
*phase-② plan pin*, recorded in item 1); if you hit an underspecified point,
choose the minimal ADR-consistent option, note it in a code doc comment, and
list it in your hand-off report.

State at planning time: phase ② landed (session store, `range.to`/
`range.through`/`range`, clause calls via rename/unify/splice); 187 tests
green; comprehensions still rejected at lowering
(`LowerError::NotYetImplemented("comprehensions (phase 3)")`).

## Goal

Four user-visible capabilities land:

1. **Comprehensions** — `[x for ...goals...]`, `{x for ...goals...}`,
   `{k => v for ...goals...}` work in expression position, as the ADR-0014
   desugaring over `list.collect`/`map.collect` + the splat, with binding
   slots that are clause-head slots (ADR-0015) — including expression heads
   like `[n * n for range.to(n, 1, 4)]`, which is the reverse-mode case the
   phase-② hand-off flagged.
2. **The collect builtins** — `list.collect(list, goal)` (input order) and
   `map.collect(map, goal)` (sorted, keys ground), the language's collection
   mechanism, callable directly.
3. **The control constructs** — `try_then_else` (the soft cut: *every* try
   solution flows through the then block; zero try solutions run else) and
   `try_and` (ordinary sequential conjunction for now, per ADR-0022(b)).
   `try_then_else` also delivers phase-② hand-off item (v): the first
   user-visible terminating single-clause recursion (conditional base case).
4. **`apply`** — `apply([args], goal)` calls a clause (args unify with the
   parameter list) or a box call (args are prepended), including over a
   range value carried in a variable: `r = range.to(0, 3), apply([n], r)`.

Plus one ADR-0022(g) surface item with no other home: `string.concat(out, a,
b)` (flagged in item 7 — the phase-② plan's ③ list omitted it; ADR-0022(g)
still requires it before v1 is complete; strike this item if you'd rather
defer it to phase ④).

When done, this transcript works (user input after `>`; the `;` is shown on
the ` ? ` prompt line for readability):

```
> squares = [n * n for range.to(n, 1, 4)]
squares = [1, 4, 9]
> big = [x for range.to(x, 1, 10), x > 7]
big = [8, 9]
> none = [x for fail()]
none = []
> sums = [a + b for range.to(a, 1, 3), range.to(b, 1, 3)]
sums = [2, 3, 3, 4]
> m = {x => x * x for range.to(x, 1, 4)}
m = {1 => 1, 2 => 4, 3 => 9}
> s = {x for range.to(x, 1, 4)}
s = {1, 2, 3}
> list.collect(l, [x]:: range.through(x, 1, 3) end), log(l)
[1, 2, 3]
l = [1, 2, 3]
> range.to(y, 1, 3), l = [x for range.to(x, 1, 3)]
y = 1
l = [1, 2]
 ? ;
y = 2
l = [1, 2]
 ? ;
fail()
> classify(x, out):: try_then_else([x > 0], [out = "pos"], [out = "nonpos"]) end
ok()
> classify(5, r)
r = "pos"
> classify(-3, r)
r = "nonpos"
> classify(0, r)
r = "nonpos"
> both(x, y):: try_then_else([range.to(x, 1, 3)], [y = x * 10], [y = 0]) end
ok()
> both(x, y)
x = 1
y = 10
 ? ;
x = 2
y = 20
 ? ;
fail()
> range.to(z, 1, 3), try_then_else([fail()], [q = 1], [q = z])
z = 1
q = 1
 ? ;
z = 2
q = 2
 ? ;
fail()
> apply([n], range.to(0, 3))
n = 0
 ? ;
n = 1
 ? ;
n = 2
 ? ;
fail()
> r = range.to(0, 3), apply([n], r)
r = range.to(0, 3)
n = 0
 ? ;
r = range.to(0, 3)
n = 1
 ? ;
r = range.to(0, 3)
n = 2
 ? ;
fail()
> apply([choice, 1, 2], [x, y, z]:: x = z end)
choice = 2
> try_and([range.to(a, 1, 3)], [b = a * a])
a = 1
b = 1
 ? ;
a = 2
b = 4
 ? ;
fail()
> count(n):: try_then_else([n > 0], [log(n), count(n - 1)], [ok()]) end
ok()
> count(2)
2
1
ok()
> string.concat(out, "foo", "bar"), log(out)
foobar
out = foobar
> list.collect(l, range.to(x, 1, 3))
Error: db.error.type_mismatch("goal", "box")
```

Notes on the transcript: `count(2)` terminates — the hand-off item (v) fix
(single-clause recursion with a `try_then_else` base case); `classify(0, r)`
is the else-fallthrough; `both(x, y)` shows every try solution flowing
through then (the else never runs); the third `try_then_else` transcript
entry shows else re-running under an outer generator's backtracking;
`apply([choice, 1, 2], ...)` prints only `choice` — clause-scoped vars are
not top-level named vars (phase-② behavior). The final line pins the
collect-goal-shape error (item 5). All `range.to` bounds are half-open —
`[min, max)` (ADR-0017 §1): `range.to(x, 1, 4)` enumerates 1, 2, 3; the
collect entry uses `range.through` where the inclusive form reads better.

## Read first

1. `docs/adr/0022-prototype-interpreter-scope.md` — decisions (b) (DFS
   kernel; `try_and` = ordinary conjunction for now), (g) (the v1 builtin
   surface this phase completes: `apply`, `try_then_else`, `list.collect`,
   `map.collect`, `string.concat`), (i) (lowering as the desugaring layer;
   comprehension rewrites are ADR-0014/0015's).
2. `docs/adr/0014-comprehension-desugaring.md` — comprehensions are exact
   sugar: `[x for goals]` ≡ `@list.collect([x]:: goals end)`, hoisted by the
   splat, fresh var in the output slot, clause in tail position; composition
   with ADR-0013's hoisting is free; `list.collect` always succeeds and the
   enclosing goal re-collects under backtracking.
3. `docs/adr/0015-comprehension-binding-slots.md` — every binding slot is a
   clause-head slot (expressions allowed, all three forms); collected value
   = the collect call's fresh argument unified against the head slot;
   solutions whose head cannot be produced contribute nothing (the
   relational filter reading — realized in this phase by map-key insertion
   failure only; see item 5's pins).
4. `docs/language.md` § control-flow vocabulary (lines ~53–95) — the exact
   contracts: `apply` (clause form unifies with the parameter list; box form
   prepends), `try_then_else` (soft cut, every try solution → then; zero →
   else), `try_and`, `list.collect` (input order), `map.collect` (sorted).
5. `docs/adr/0013` (splat hoisting) and `docs/adr/0006` (argument order —
   collect/apply put the clause/box goal in tail position).
6. `docs/plans/phase-2-session-store-and-ranges.md` — the substrate and the
   kernel contract restatements; its "Pinned decisions" section contains the
   one pin this phase supersedes (head-hoist placement, item 1).
7. `docs/plans/phase-1-interpreter-kernel.md` — the Cont/resume contract and
   the generator discipline (`Proceed` ⇔ a candidate was just bound).

## Existing substrate (do not re-create)

- `src/interp/machine.rs` — the DFS kernel: explicit choicepoint stack,
  `subst` a persistent `im::HashMap` (O(1) snapshots — this is what makes
  this phase's checkpointed enumeration cheap), `Flow::Proceed`/`Choice`/
  `Fail`/`Throw`, `Resume::Builtin` re-entry, `call_clause` (rename → unify
  params → splice, no choicepoint), `Goal::Define` handled in the run loop.
  `step()` returns `Step::Solution/Fail/Thrown`; `ask` resets per-entry
  state; the clause store and ident table survive `ask`. **The gap this
  phase fills**: nothing can enumerate an embedded goal to exhaustion yet —
  `Solutions`/`step` exist but are top-level only. Item 4 adds the
  checkpointed helper; the kernel's splice/resume contracts themselves need
  no change (planned — verify and report).
- `src/interp/builtins.rs` — `int_op`'s materialize/throw/unify discipline
  (copy it for `string.concat` and the goal-slot type checks); `range/2`'s
  "deref and classify the value, else `type_mismatch(expected,
  type_name())`" pattern (copy for collect's/apply's goal slot); `log1`'s
  `emit` (log ordering inside collect bodies stays correct for free — see
  item 4); `does_not_exist`, `type_mismatch` (ADR-0016 shape); `HEAD_NAMES`
  (printer seeding + the lowering collision check), `VALUE_HEAD_NAMES`
  (`clause` box head — clause *values* materialize to it).
- `src/interp/lower.rs` — `lower_clause` (fresh scope, param-hoist capture
  and fusion into the stored body — item 1 changes *where* they fuse);
  `hoisted` flushing at `lower_goal_item` (the splat machinery
  comprehensions ride); the doc comment that hands the head-expression
  reverse-mode limitation to this phase; `LowerError` variants.
- `src/interp/unify.rs` — `materialize` (Term → Value; `Term::Map` enforces
  ground keys and returns `None` = goal failure — the ADR-0004 dynamic
  rule; `Term::Clause` materializes to the documented `clause(params, body)`
  box via `goal_value`; unbound vars stay `Value::var_trail`); the private
  `resolved` groundness helper (reuse it — make it `pub(crate)` if needed —
  for map.collect's key check); `unify_values` with occurs check.
- `src/interp/printer.rs` — `Idents` with `name(&Uuid) -> Option<&str>` (the
  reverse lookup apply's box form needs); map rendering (`k => v` /
  bare-key, sorted order) and list rendering already round-trip.
- `src/ast.rs` — `ListComp { binding, goals }`, `SetComp { binding, goals }`,
  `MapComp { key, value, goals }` all parse (ADR-0015 lifted the
  bare-identifier restriction; the parser tests cover expression heads).
- The machine test `param_hoists_run_at_call_time_after_unification` passes
  under BOTH hoist placements (verified by analysis: caller-bound params
  unify before the body either way; the wrong-argument case fails at the
  end-of-body hoist instead of the front-of-body hoist — same observable
  outcome), so item 1 breaks no existing test. State this in the hand-off
  and re-run to confirm.

## Work items

### 1. Clause-head hoists fuse to the END of the stored body (`lower.rs`)

The phase-② hand-off's known limitation: a head expression cannot run in
reverse (`[n * n]::`-style slots need `n` *after* the body binds it, not
before). ADR-0014's comprehension clause is exactly that shape — the head
slot references body-goal variables and the collect's fresh argument aliases
it. Front placement would throw `type_mismatch` on every expression-head
comprehension.

Change `lower_clause` to fuse the captured param hoists to the **end** of
the stored body (after all body goals) instead of the front. Rationale,
recorded here as the supersession of the phase-② plan's pin ("param-hoists
run at call time, at the front of the body"):

- **Subsumption.** For a normal call, params unify against caller-bound
  args before the body runs; if the body doesn't rebind the head-expression
  variables, the hoist computes the same thing at the end. Ordering relative
  to the body only matters when the body binds those variables (reverse
  mode) — and end placement is what makes that work.
- **New capability, relational reading.** `p(x + 1, y):: range.to(x, 1, 4)
  end, p(n, m)` now enumerates `(1, 2), (2, 3), (3, 4)` — the head
  expression computes per solution after the body binds `x`. Under front
  placement this threw.
- **Effect-order edge, accepted.** With caller-unbound args, body effects
  (logs, spliced definitions) now run *before* a head-expression hoist
  throws, and `p(x + 1):: fail() end` with unbound `x` now fails cleanly
  instead of throwing — the relational reading (the clause's solutions are
  what fail or succeed; a head that never computes throws only for solutions
  that reach it). This is the reading ADR-0015(b) already takes for
  comprehension heads.
- ADR-0013's clause-head application was never ADR-pinned (ADR-0022(i) is
  generic; the front placement was a phase-② plan pin), so no ADR edit.
- Update the `lower_clause` and `call_clause` doc comments (both say "fused
  at the front"); update the `empty_body_param_hoist_does_not_throw_at_
  definition_time` comment if it mentions placement, and the
  `param_hoists_run_at_call_time_after_unification` test comment (says
  "fused to the front of the body"). Existing tests stay green (analysis
  above); add the reverse-mode test (Testing section).

### 2. IR: `Goal::IfElse` (`ir.rs`)

```rust
/// The soft-cut conditional (`try_then_else`, language.md): every try
/// solution flows through the then block with that solution's bindings;
/// zero try solutions run the else block once. Lowering produces this from
/// the `try_then_else([...], [...], [...])` goal form; the blocks lower in
/// the enclosing scope (their variables co-refer with surrounding goals).
IfElse { try_goals: Vec<Goal>, then_goals: Vec<Goal>, else_goals: Vec<Goal> },
```

- `rename_goal` gains the arm (rename all three block vectors with the
  shared map — clause calls alpha-rename an `IfElse` like anything else),
  plus a trivial identity arm for `Goal::Witness` (item 4's machine-
  synthesized marker: never in stored IR — lowering never produces it —
  but the match must be total).
- `unify.rs`'s `goal_value` gains the arm: an `IfElse` inside a clause viewed
  as *data* materializes as its call box — `try_then_else(...)` headed by
  `idents::id("try_then_else")`, three list items, each block a list of
  goal values (the `Goal::Conj` precedent). It never *runs* from a value.

`goal_value`'s match also needs a total `Witness` arm — unreachable
(`debug_assert!`, `None`) for the same reason: the marker exists only
inside a running IfElse's spliced deque, never in clause data.

`try_and` needs no IR change — it lowers to `Goal::Conj` (item 3), the
ADR-0022(b) documented simplification.

### 3. Lowering: comprehensions and the control constructs (`lower.rs`)

- **Comprehensions** (drop the `NotYetImplemented` arm):
  - `ListComp { binding, goals }` → fresh `out`; `clause = lower_clause(
    [binding], goals)` (the binding slot IS a clause-head slot — ADR-0015 —
    so item 1's end placement makes expression heads work); push hoist
    `list.collect(out, clause)`; return `out`. **Free variables are
    clause-local — pin this explicitly**: `lower_clause` lowers the
    binding and the body goals in a fresh scope, and the collect's
    alpha-rename covers the whole clause tree, so a body goal cannot
    co-refer with an enclosing variable (`y = 5, l = [x for ok(), x = y]`
    collects `[_]`, not `[5]` — the body's `y` is a fresh, never-bound
    clause var). This matches the direct spelling
    `list.collect(l, [x]:: … end)` exactly (inline clause literals have
    their own scope — phase-② behavior) and is forced by the architecture:
    whole-tree renaming would detach any outer alias. Read ADR-0014's
    "the body goals see exactly the enclosing scope" as "scope = the
    desugared clause literal's own scope at the point of use", and flag
    that sentence for the next doc pass (hand-off item 6). `SetComp` is the same with
    head `map.collect` (the bare map form is a key-only collection —
    glossary `map.collect`). `MapComp { key, value, goals }` →
    `lower_clause([key, value], goals)` with `map.collect` (ADR-0005's pair
    binding = the two-parameter inline clause).
  - The hoist lands in `self.hoisted`, so the existing flush machinery gives
    exactly the ADR-0014 rewrite for free: the collect call hoists
    immediately before the innermost enclosing goal, sibling splats
    left-to-right, nested splats innermost-first, and a comprehension nested
    inside another splat composes without new rules. No new lowering rules.
- **`try_and`** — a goal-position `Ast::Box` with head `try_and` and exactly
  two `Ast::List` items: lower each list's elements via `lower_goal_item` in
  the *current scope* (blocks share the enclosing scope — their variables
  co-refer with surrounding goals, unlike clause bodies), concatenate in
  order, produce `Goal::Conj`. This is ADR-0022(b)'s simplification; the
  ADR-0011 concurrent version lands over the same kernel later.
- **`try_then_else`** — same recognition (head match, exactly three
  `Ast::List` items) → `Goal::IfElse` with the three lowered blocks.
- Malformed forms (wrong arity, non-list block) are a new `LowerError`
  variant (`NotGoalList { head }`-shaped — pick the exact shape), rendered
  as a REPL error like the other lowering errors.
- **`apply` gets no lowering change** — it is a runtime builtin (item 6),
  because its goal argument may be a variable bound at run time
  (`r = range.to(0, 3), apply([n], r)`). In *expression* position `apply`,
  `try_and`, `try_then_else` stay inert boxes via the generic `Ast::Box`
  path (legal data, never dispatched — pin with a test).
- Add to `HEAD_NAMES`: `list.collect`, `map.collect`, `apply`,
  `try_then_else`, `try_and`, `string.concat`. This seeds the printer and
  feeds the phase-② collision check: a user clause may not define these
  heads (`try_then_else/3 is a builtin`). `try_then_else`/`try_and` never
  dispatch (lowering rewrites their goal-position calls first), so no
  builtin arms exist for them — a splat-hoisted `@try_then_else(...)`
  call would throw `try_then_else/2 does not exist` at run time; pin that
  as acceptable (splat over a control construct is meaningless — control
  constructs are not value-producing).
- Update `lower.rs`'s header doc comment (phase-③ table) and the handed-over
  limitation comment (resolved by item 1).

### 4. Machine: the witness set, the else-guard, and checkpointed enumeration (`machine.rs`)

Four additions, none touching the existing splice/resume contracts:

- **`witness_seen: HashSet<u32>` + `next_witness: u32`** fields — the
  Witness marker (below) inserts its owner serial into the set: once per
  try-segment candidate, at the try/then boundary. The set is cleared and
  the allocator reset by `ask` — choicepoints (guards included) do not
  survive an ask, so no serial can be live across the reset. NOT
  checkpointed by `for_each_solution`: owner scoping makes cross-construct
  pollution structurally impossible (below). It is the else-guard's "did
  try produce anything" oracle. `Step::Solution` does not write it — a
  top-level solution implies its segment's witnesses already ran, so a
  solution-time mark would be redundant.
- **The try witness and the else-guard choicepoint.** The guard must answer
  "did *my* try segment produce any candidate" — and a mark written at
  `Step::Solution` cannot: a try that yields candidates whose then block
  always fails produces no top-level solution, yet it must still suppress
  else (language.md runs else only when the try block has **no solutions**
  — the pinned sharp edge). So the count is driven by a **witness marker**
  spliced at the try/then boundary — owner-tagged, because a single shared
  counter cannot tell WHICH construct's try produced a candidate: a nested
  IfElse whose own try succeeds but whose then+else fail would leak its
  bump into the outer guard's decision (the witness-leak regression).
  `Goal` gains an internal variant:
  ```rust
  /// Internal only: synthesized by `step()`'s IfElse arm when it splices
  /// `try ++ [Witness] ++ then`. Never appears in stored IR (lowering
  /// never produces it; `rename_goal`/`goal_value` carry trivial
  /// unreachable arms). The owner serial is allocated per IfElse
  /// execution; running the marker records it in the machine's witness
  /// set — once per try candidate, at the try/then boundary — and the
  /// matching guard consults ONLY its own serial on pop, so nested
  /// constructs' witnesses can never reach each other's else decision.
  /// It sits after the try goals on the deque, so it runs iff the try
  /// conjunction succeeded for that candidate.
  Witness { owner: u32 },
  ```
  and `Resume` gains:
  ```rust
  /// try_then_else's guard (phase ③): pushed before the try block runs,
  /// popped only after everything above it is exhausted. If the owner's
  /// witness ran (its serial is in `witness_seen`), the try block produced
  /// at least one candidate → the IfElse contributes nothing more (fail
  /// outward; else is suppressed — even if the then block then failed for
  /// every candidate). Otherwise splice the else block. The owner serial is
  /// allocated per IfElse execution, so another construct's witnesses — a
  /// nested IfElse, an embedded enumeration — can never reach this
  /// decision: an inner IfElse that fails after its own try succeeded
  /// leaves the outer else to the OUTER witness, which never ran.
  IfElseGuard { else_goals: Vec<Goal>, owner: u32 },
  ```
  `step()`'s `Goal::IfElse` arm: allocate the execution's owner serial
  (`next_witness`, monotonic), snapshot `subst` (O(1) clone) + pending
  goals, push the guard choicepoint (with that `owner`), splice
  `try_goals ++ [Goal::Witness { owner }] ++ then_goals` onto the front of
  the deque, continue the run loop. The run loop's `Witness` arm is
  `self.witness_seen.insert(owner)` and continue — no dispatch, no
  choicepoint (deterministic). The marker
  sits between try and then, so the try generator's choicepoint records
  `[Witness, then…, rest…]` as its pending goals and the marker re-runs per
  candidate on backtracking. **Empty try block: the witness runs
  immediately** — an empty conjunction is one trivial candidate (`ir.rs`'s
  `Conj([])` precedent) — so then runs and else is suppressed; pin that.
  Then-block generators record ordinary choicepoints *above* the
  guard, so DFS gives the soft-cut shape for free: every try candidate
  drives a full DFS of the then block before the next candidate (then-goals'
  choicepoints pop first — they were pushed later); when try's alternatives
  exhaust, the guard pops. `backtrack()`'s guard arm: restore
  goals+subst as usual, then — the owner's serial is in `witness_seen`
  (`remove` consumes the entry) → return `Backtrack::Fail`-equivalent
  (continue popping outward; the IfElse is spent — the restore is wasted
  work when suppressing, harmless); else splice `else_goals` onto the
  restored deque and return `Resumed`. Load-bearing invariant to state in
  the doc comment: **the guard's decision reads ONLY its own owner serial**
  — inserted by witnesses spliced by THIS IfElse execution (serials are
  per-execution and never reused, so no other construct — a nested IfElse,
  an embedded enumeration — can write it); the guard pops only after all
  choicepoints above it exhaust, goals after the IfElse cannot have run yet
  (they sit behind the IfElse on the deque), else-block goals run only
  after the guard has already popped, and the witness set needs no
  checkpointing around embedded enumeration (below). Nested `IfElse`
  composes: an inner IfElse is an outer try-block goal — when it SUCCEEDS,
  the outer witness runs too and suppresses the outer else; when it FAILS
  (its own then+else failed after its try succeeded), only the INNER serial
  is marked and the outer else correctly runs (the witness-leak
  regression — a shared `solutions` counter got this wrong; the original
  draft of this section pinned a falsified invariant claiming a shared
  count "came from witnesses of its own try/then segment").
- **`for_each_solution`** — the checkpointed enumeration helper
  (`pub(crate)`: the collect builtins in `builtins.rs` call it):
  ```rust
  /// Enumerate `goals` to exhaustion against checkpointed machine state,
  /// invoking `f` once per solution with the machine's subst as of that
  /// solution. An `ask`-equivalent reset: `resuming` is set to `false` at
  /// entry — a plain save/restore would leave the inherited `true` in
  /// place, the first `step()` would backtrack into the empty choicepoint
  /// stack, and every collect would return `[]`. Restores goals,
  /// choicepoints, subst, and `resuming` on every exit path; a throw
  /// inside propagates as `Err` (after restore). `emitted` is
  /// intentionally NOT checkpointed — `log` output stays in global
  /// evaluation order.
  ///
  /// The witness set needs no checkpointing: an IfElse executed inside
  /// the enumeration allocates its own owner serial (per-execution,
  /// never reused), so its witnesses land on entries no outer guard can
  /// read — the pollution case is structurally impossible. Guards
  /// popped inside the enumeration consume their entries normally; a
  /// throw may leave an entry behind, which is harmless (the serial is
  /// never reused) and cleared by the next `ask`.
  pub(crate) fn for_each_solution(&mut self, goals: Vec<Goal>, f: impl FnMut(&Self)) -> Result<(), Value>;
  ```
  Implementation: save the four fields, install `goals` as the deque, set
  `resuming = false`, loop `step()` — `Solution` → `f(self)` (the caller
  materializes what it needs from `subst` before the next step advances
  state); `Fail` → restore, `Ok`; `Thrown(v)` → restore, `Err(v)`.
  Owner scoping is what keeps an embedded enumeration from convincing an
  *outer* else-guard that its try succeeded (the pollution case —
  regression-tested; no restore needed, the serials simply never
  collide). Nested collects
  recurse `for_each_solution` on the native Rust stack — a documented
  prototype limit (the clause-call path avoids native recursion via the
  deque; embedded enumeration inherently nests). Depth = comprehension
  nesting depth, fine for v1.

### 5. The collect builtins (`builtins.rs` + one dispatch arm each)

Shared skeleton, following `range/2`'s classify discipline:

- **Goal-slot check (both)**: `args[1]` must be a `Term::Clause` (the only
  callable *value* whose IR survives materialization — a clause value box
  cannot round-trip to goals; noted for the future code-in-DB ADR).
  Anything else → `Flow::Throw(type_mismatch("goal", received))` where
  `received` is the term's shape (`"box"`, `"int"`, `"str"`, `"var"` — for a
  var, deref one level: bound to a clause *value* box or unbound → the same
  throw). The transcript's last line pins this. This makes the comprehension
  desugaring (which always synthesizes a clause) the idiomatic form, and
  keeps `list.collect(l, [x]:: ... end)` direct.
- **`list.collect/2`** — `list.collect(list, goal)`: alpha-rename the clause
  (one map over the whole tree, `call_clause`'s discipline); exactly one
  parameter required — a fresh elem var is unified with the materialized
  renamed `params[0]` (both fresh → always succeeds; the alias *is*
  ADR-0015(b)'s "the collect call's fresh argument unified against the head
  slot"); a clause with any other arity → `Flow::Fail` (unification-consistent:
  a one-slot fresh call against a k-slot head fails to unify). Then
  `for_each_solution(renamed_body, |m| push materialize(subst, elem))` —
  shallow materialize: unbound vars stay `var_trail` (a list may carry
  variables; there is **no filter on lists** — a solution whose head slot
  stays unbound contributes an unbound element; ADR-0015(b)'s "cannot be
  produced" is realized for lists only by body-goal failure, which yields
  no solution at all). One more head case to pin: a head materialization
  returning `None` — the only route is a map-shaped head with a non-ground
  inner key (ADR-0004) — means the head **cannot be produced**: that
  solution contributes nothing (the ADR-0015(b) filter reading), never a
  whole-collect failure. Build an `im::Vector` in solution order = DFS order
  = **input order** (language.md). Finally unify `out` (deref `args[0]`)
  with `Value::list(items)` — `int_op`'s unify tail. Always succeeds,
  including zero solutions → `[]` (ADR-0014). No choicepoint, no `Cont`.
- **`map.collect/2`** — same skeleton with one or two parameters: one →
  key-only entries (set form); two → `params[0]`/`params[1]` unify with
  fresh key/value elems (the pair form). Other arities → `Flow::Fail`.
  Per solution: materialize the key (`None` → skip, the list case's rule
  above); **if it is not ground, skip the
  solution** (reuse `unify.rs`'s `resolved` helper — ADR-0004's dynamic
  insertion failure, a realization of ADR-0015(b)'s filter
  reading: "solutions whose head cannot be produced contribute nothing");
  materialize the value (`None` → skip, same rule; otherwise it may carry
  var trails — glossary `map`: values may
  contain variables); `OrdMap::insert` — **duplicate keys: the last solution
  wins** (map semantics; input order is meaningless for maps, language.md).
  Unify `out` with `Value::map`. Zero solutions → `{}`.
- **Throw propagation**: a throw inside a collect body propagates out of
  `for_each_solution` → `Flow::Throw` (the machine's throw-unwinds-the-
  stream contract, unchanged). **Log interleaving**: `log` inside a collect
  body appends to the shared `emitted` deque, which `for_each_solution`
  deliberately does not checkpoint — output stays in evaluation order, and
  the REPL's existing drain-at-yield prints body logs before the solution
  line (the transcript's `list.collect(l, ...)` + `log(l)` entry exercises
  the outer case; the tests cover a body log).
- **Re-collection under backtracking** is free and must be tested: the
  collect call sits in the *outer* deque; `for_each_solution` restores
  everything, so a choicepoint recorded before the collect re-runs it whole
  (ADR-0014's "under backtracking, the enclosing goal re-runs the collect").
- Dispatch arms: `("list.collect", 2)`, `("map.collect", 2)`. Update
  `builtins.rs`'s header table (phase-③ row).

### 6. `apply/2` (`builtins.rs`)

`apply(args_list, goal)` — the runtime dispatch arm ("apply", 2):

- **Args list**: term-level dispatch on `args[0]` — the items must stay
  `Term`s (`call_clause` materializes them elementwise, and `Goal::Call`
  args are `Term`s), so a blanket materialize would strand them as
  `Value`s:
  - `Term::Box { head: LIST, items }` — the syntactic list: its items are
    the arg `Vec<Term>` for both forms.
  - `Term::Var` → deref one level: bound to a list *value* → re-embed its
    items with `value_to_term` (below) and proceed with either form —
    `l = [1, 2], apply(l, …)` works; bound to anything else, or unbound →
    `type_mismatch("list", received)`.
  - any other term shape → `type_mismatch("list", type_name())` (the
    `range/2` discipline).
  - **`value_to_term`** (new small helper, shared with the dynamic goal
    form below): `Value` → `Term` re-embedding — Int/Str/Box/Map
    round-trip (box head uuids pass through; map entries keep their
    `Option` value shape); a var leaf carrying an id re-embeds as
    `Term::Var { id }` and stays live against `subst` (materialize
    resolves it when the pushed call runs); `Bytes`/`Float`/id-less vars
    are unreachable in phase-1 IR — `debug_assert` + the honest throw.
- **Goal arg, term-level dispatch** (do *not* blanket-materialize — the
  clause's IR must survive):
  - `Term::Clause` → **clause form**: language.md — "the arguments are
    unified with the clause's parameter list". Extract the list items as
    `Vec<Term>`, check `list_items.len() == params.len()` — mismatch →
    `Flow::Fail` (list unification reading: `[a, b]` does not unify with a
    3-slot parameter list) — and only then call
    `call_clause(&clause, &list_items)` (rename → unify elementwise →
    splice). **The length check must be explicit: `call_clause`'s zip
    truncates silently.** It can never fire for store-dispatched calls
    (the store is keyed by `(name, arity)`), so apply's clause form is the
    only path that can hit a mismatch — without the check,
    `apply([1], double(x, y):: y = x + x end)` would run the body with `y`
    unbound and succeed with `y = 2` instead of failing. Pin: Fail, not
    throw.
  - `Term::Box { head, items }` → **box form**: "the arguments are
    prepended to the box's existing items" — build
    `Goal::Call { head: idents.name(head-uuid), args: list_items ++ items }`,
    `push_front` it, return `Flow::Proceed`. The pushed call re-dispatches
    through the normal path, so generators compose (`apply([n], range.to(0,
    3))` enumerates through apply). Operator heads compose per ADR-0006
    with no special case (`apply([out], +(3, 4))` → `+(out, 3, 4)`,
    output first; prepending reads backwards only for the operand-only
    spelling — user error under ADR-0006, not a rule). `Idents::name` is `Some` for every
    lowered head (lowering registers them all) — `debug_assert` with a
    graceful `does_not_exist` fallback.
  - `Term::Var` → deref one level in `subst`: bound to a box *value* →
    box form over that value (the dynamic case: `r = range.to(0, 3),
    apply([n], r)` — the transcript's second apply entry): the value's
    items are `Value`s, so re-embed them with `value_to_term`, and the
    head is recovered through `Idents::name` — the reason apply needs the
    reverse-ident table at all; bound to a
    clause *value* box (head `clause`) → `type_mismatch("goal", "clause")`
    throw — a materialized clause value has no IR goals to call; callable
    clause values wait for code-in-DB (hand-off item); unbound →
    `type_mismatch("goal", "var")`; any other value →
    `type_mismatch("goal", type_name())`.
- In expression position apply stays an inert box (no lowering change —
  item 3); `@apply(...)` hoists `apply(out, args, goal)` → the 3-arg call
  throws `apply/3 does not exist` at run time. Pin as acceptable.

### 7. `string.concat/3` (scoping flag)

`string.concat(out, a, b)` — concatenation (stdlib.md Strings: `+` is
int/float only, so concatenation is a stdlib predicate). Pure `int_op`
discipline: deref `a`, `b`; both ground strings → else
`type_mismatch("string", type_name())`; unify `out` with the concatenation.
UTF-8 closedness is free (Rust strings are UTF-8). **Flag**: the phase-②
plan's out-of-scope list for ③ omitted this head, but ADR-0022(g)'s v1
surface includes it and no later phase claims it — this plan includes it;
strike if you'd rather land it with phase ④'s error work.

### 8. REPL (`repl.rs`) — verification only

No structural change expected: collections and control constructs are
ordinary goals; the transcript's multi-line definitions ride the existing
`::`-without-`end` heuristic; error rendering is unchanged (throws render
`Error: <value>` — the transcript's `db.error.type_mismatch("goal", "box")`
line pins it). Add the acceptance transcript as a `run_session` test. If
anything here needs code, it is a bug in items 1–7 — fix there.

## Pinned decisions — do not re-litigate

All ADR-0022 unless noted:

- **Clause-head hoists run after the body** (item 1) — supersedes the
  phase-② front-placement pin; the rationale and the accepted effect-order
  edge are recorded in item 1. Existing phase-② tests stay green.
- **Comprehensions are exactly the ADR-0014 desugaring** — no evaluation-time
  comprehension node; the IR never sees one (lowering produces collect
  calls). Binding slots are clause-head slots (ADR-0015) — enabled by item 1.
- **Comprehension free variables are clause-local** (item 3): the scope is
  the desugared clause literal's own, matching the direct
  `list.collect(l, [x]:: … end)` spelling; ADR-0014's "enclosing scope"
  sentence is flagged for the doc pass (hand-off item 6).
- **Collect's goal argument must be a `Term::Clause`**; anything else throws
  `type_mismatch("goal", received)`. A materialized clause *value* box is
  not callable (its IR is gone) — callable clause values are the code-in-DB
  ADR's problem.
- **`list.collect`: exactly one head parameter**, unified with the fresh
  elem; other arities → Fail. **No filter**: every body solution contributes
  its head materialization, unbound heads included (var trails) — except a
  materialization returning `None` (map-shaped head, non-ground inner
  key), which contributes nothing; input order
  = DFS order; always succeeds (`[]` on zero solutions); re-collects under
  backtracking; body throws propagate; body logs keep global order.
- **`map.collect`: one or two head parameters** (set / pair forms); other
  arities → Fail. **Non-ground key → the solution contributes nothing**
  (ADR-0004 dynamic insertion failure; a realization of
  ADR-0015(b)'s filter, alongside the `None`-materialization skip); a
  `None` key or value materialization likewise contributes nothing; values
  may carry var trails; duplicate keys —
  last solution wins; maps are sorted, input order does not apply; always
  succeeds (`{}` on zero solutions).
- **`try_then_else` is the soft cut** (language.md): every try solution
  drives the then block (with that solution's bindings, then-block
  generators enumerating under it); zero try solutions run else once; try
  solutions suppress else *permanently* — even if the then block then fails
  (the witness marker: it records its owner serial at the try/then
  boundary, before the then block runs, so suppression never depends on
  the then block succeeding). An empty try block is one trivial candidate —
  the witness runs immediately, then runs, else suppressed. Else re-runs
  per outer solution when try is empty (the guard re-pushes on every
  pass). Blocks share the enclosing scope.
- **The guard invariant**: a guard's pop decision reads only its own
  owner serial (per-execution, never reused — witnesses are spliced at
  run time, never stored in IR), so no other construct — a nested IfElse,
  an embedded enumeration — can write it; no checkpointing is needed
  around `for_each_solution` for embedded enumeration not to suppress an
  outer else.
- **`try_and` is sequential conjunction** (ADR-0022(b) documented
  simplification): `try_and([a...], [b...])` ≡ `a..., b...` in order. Real
  concurrency + production-order joining arrive with ADR-0011's machinery
  over the same kernel.
- **`apply` is a runtime builtin**: clause form = explicit length check
  (`call_clause`'s zip truncates — the check cannot be skipped) then
  `call_clause` with the args-list items (mismatch → Fail); box form =
  prepend + push-front `Goal::Call` (works on values bound at run time,
  incl. range values, via the `value_to_term` re-embedding helper); args
  list may be carried in a var (re-embedded); non-list first arg and
  non-callable second arg → the documented `type_mismatch` throws;
  expression-position apply is inert data; `@apply(...)` throws `apply/3
  does not exist`.
- **`string.concat` is strict**: ground strings only, else
  `type_mismatch("string", received)`.
- **Nested embedded enumeration recurses the native stack** (depth =
  comprehension nesting) — a documented prototype limit; the clause-call
  path stays deque-based.
- The phase-①/② pins carry over unchanged: strict numerics, does-not-exist
  throw, one clause per (name, arity) with replace semantics, generator
  resume contract (`Proceed` ⇔ a candidate just bound), builtin-head
  collision rejection at lowering.

## Testing

- `lower.rs`:
  - `[x for goals]` → hoisted `list.collect(out, clause)` + the binding as
    the clause's single param (shape assertions); `{x for goals}` and
    `{k => v for goals}` → `map.collect` with 1- and 2-param clauses.
  - Comprehension free variables are clause-local: lower
    `y = 5, l = [x for ok(), x = y]` — the body's `y` gets a fresh
    clause-scope `VarId`, distinct from the top-level `y`'s (item 3's
    pin).
  - Head-expression comprehension: the clause's stored body has the range
    goal *before* the `*` hoist (end placement — the item-1 regression).
  - Clause-head reverse mode at lowering level: `p(x + 1, y):: range.to(x,
    1, 3) end` stores `range.to` ahead of `+(t, x, 1)`.
  - `try_and([a, b], [c])` → `Conj[a, b, c]` in order; `try_then_else` →
    `IfElse`; blocks lowered in the current scope (a shared var has one
    `VarId` across blocks and the enclosing goal); wrong arity / non-list
    block → the new `LowerError`.
  - Comprehension nested in a splat: hoist order is collect-call before the
    enclosing splatted call (ADR-0014 composition).
  - Expression-position `try_and`/`try_then_else`/`apply` stay inert boxes.
  - New heads in `HEAD_NAMES`: `try_and(...):: ... end` →
    `Error: try_and/2 is a builtin` (collision check).
- `machine.rs`:
  - Comprehensions end-to-end: the transcript's `squares`, `big`, `none`,
    `sums`, `m`, `s` entries — assert exact bindings (this is the ADR-0014
    semantic oracle the ADR's consequences ask for: `a + b` ≡ `@+(a, b)`
    observed in *results*; expected values reflect half-open `range.to`
    bounds — ADR-0017 §1).
  - Explicit `list.collect` with an inline clause; zero solutions → `[]`;
    unbound head element → a var trail in the list (no filter); wrong head
    arity (2-param clause into list.collect) → Fail; body throw propagates;
    body `log` order.
  - `map.collect`: pair + set forms; sorted output; duplicate keys last-wins
    (two solutions inserting the same key); unbound key skipped —
    observable, not just an empty collect:
    `{x for [x]:: range.to(n, 1, 3), try_then_else([n > 1], [x = n], [])
      end}` → `{2}` (n = 1's solution leaves `x` unbound and contributes
    nothing; n = 2 inserts — if the skip misbehaved into a whole-collect
    failure this would be `{}`); the degenerate form
    `{x for [x]:: try_then_else([fail()], [x = 1], []) end}` → `{}`
    (zero try solutions, the empty else leaves `x` unbound, skipped);
    non-ground key skipped (a box containing a var); value var
    trail preserved.
  - Re-collection: the transcript's `range.to(y, 1, 3), l = [...]` entry —
    both solutions carry a fully re-collected `l`.
  - Nested collect: `[[i, j] for range.to(i, 1, 3)]`-shaped test with an
    inner comprehension over `i` (two outer solutions) — inner enumeration
    restores outer state.
  - The **pollution regression**: `try_then_else([q(l), fail()], [r = 1],
    [r = 2]), q(out):: list.collect(out, [x]:: range.to(x, 1, 2) end) end`
    → `r = 2` (the inner collect's solutions must not suppress the outer
    else).
  - `try_then_else`: `classify` (then/else fallthrough); `both(x, y)` (every
    try solution flows through then, in try order, else suppressed);
    then-block generator enumerating under each try solution
    (`try_then_else([range.to(x, 1, 3)], [range.to(y, 1, x)], [])` →
    x ∈ {1, 2} (half-open): x=1 → range.to(y, 1, 1) is empty → that try
    candidate contributes nothing, x=2 → y=1 — exactly `[(2, 1)]`); else
    once per outer solution (the
    transcript's `z`/`q` entry); try-with-solution-but-failing-then → no
    else (the witness bump — the language.md sharp edge, e.g.
    `try_then_else([range.to(x, 1, 3)], [fail()], [x = 99])` → zero
    solutions, `x = 99` never binds); empty try block → then runs once,
    else suppressed (`try_then_else([], [e = 1], [e = 2])` → `e = 1`);
    throw in try unwinds; nested `IfElse`.
  - `try_and` ≡ conjunction: solution set and order.
  - `apply`: box form (syntactic + var-bound value incl. a range value);
    clause form (the language.md `choice` example, exact bindings); args
    list carried in a var (`l = [1, 2], apply(l, …)`) drives the
    `value_to_term` path for both forms; length
    mismatch → Fail (the explicit check — a 1-arg apply against a 2-param
    clause must not run the body with the second param unbound); generators
    compose through apply; non-list first arg →
    throw; unbound/clause-value/non-box second arg → the documented throws;
    `@apply(...)` → `apply/3 does not exist`.
  - Clause-head reverse mode at machine level: `p(x + 1, y):: range.to(x,
    1, 4) end, p(n, m)` → `(1,2), (2,3), (3,4)`; plus the effect-order pin:
    `p(x + 1):: log("side") end` with unbound `x` logs "side" then throws
    (the accepted edge, asserted deliberately).
  - Re-run the two phase-② hoist tests unchanged (item 1's no-break claim).
- `builtins.rs`: `string.concat` happy path, non-string operand throw,
  bound-out check.
- `printer.rs`: collected list and map values render + round-trip
  (`[1, 4, 9]`, `{1 => 1, 2 => 4}`, `{1, 2, 3}`); a map with a var-trail
  value renders `_`.
- `repl.rs`: the acceptance transcript as literal input/output; a multi-line
  comprehension definition through the continuation prompt; the
  `type_mismatch("goal", "box")` error line.
- Existing tests stay green (the item-1 analysis says the phase-② hoist
  tests pass under both placements — confirm by running, not by editing).

## Workflow

- Repo uses **jj, not git** — no VCS commands; leave changes in the working copy.
- Gates, in order: `cargo +nightly fmt` → `cargo build` → `cargo test`.
- Rust edition 2024; no new deps.

## Out of scope (later phases, unchanged)

④ `catch`/`throw` builtins + standard error rendering (the
`db.error.unhandled` root wrap; note for phase ④: throws now propagate out
of `for_each_solution` — `catch` around a collect body must work, add a
test there); ⑤ `db.datom`/`db.query` wiring against `db.rs`'s checkout.
Deferred with owners: real `try_and` concurrency, production-order
collection, `collect_while`/cancellation (ADR-0011 — over this kernel);
floats and `//3` (ADR-0022(c) pins apply when they land); `provide`/`use`;
multi-clause named predicates and code-in-DB resolution (future ADR — the
store migrates; callable clause *values* are noted there too); the rest of
the string vocabulary (#49: `string.length`, `string.graphemes`, utf8 —
they ride the same `int_op`-style discipline when scheduled).

## Hand-off report

When done, report: what landed (files + LOC), the acceptance transcript as
actually run, every unspecified behavior you had to choose (with the
choice), test counts, and anything that should feed the phase-④ plan. In
particular:

1. **Kernel deltas**: whether `Goal::IfElse` (+ the machine-synthesized
   `Witness` marker) + the guard + the counter were
   enough (planned: yes — the splice/resume contracts and the generator
   discipline are untouched; confirm and say so).
2. **The guard mechanism in practice**: the witness-marker counter is
   designed to implement try-succeeded-but-then-failed suppression exactly
   (no divergence from the language.md soft-cut text expected) — confirm
   against the tests, and say whether language.md's soft-cut paragraph
   needs a note for the empty-try pin (one trivial candidate → then runs).
3. **End-placement observations**: the reverse-mode wins, the accepted
   effect-order edge as actually tested, and whether any phase-② test
   needed *interpretation* (planned: none needed edits).
4. **`string.concat`**: landed here or deferred (per item 7's flag).
5. **Callable clause values**: the apply-on-materialized-clause throw and
   the collect-goal-shape pin — both belong in the future code-in-DB ADR's
   problem list; say so explicitly so the gap is recorded.
6. **Doc-pass items to carry**: ADR-0017 §5's flagged interpreter-phase
   confirmation clauses (unbound ceilings) — check whether the phase-②
   hand-off's item (iv) doc pass happened; if not, it should ride the next
   scheduled doc pass with this phase's language.md updates (none are
   scheduled this phase — language.md already states the contracts this
   phase implements). Also carry: ADR-0014's consequence sentence ("the
   body goals see exactly the enclosing scope at the point of use") needs
   the clause-local reading recorded (item 3's pin) — same doc pass.
