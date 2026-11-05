# Phase 2: Session store (named clauses) + backtracking over ranges — plan for execution

**Status**: ready to execute. **Scope owner**: ADR-0022 (read it first — this
phase is the "② session store (named clauses) + backtracking over ranges" line
of its phase plan). Like the phase-1 plan, this file is an execution plan, not
a subsystem doc — exempt from the four-section doc convention, deletable once
phase 2 lands. Do not edit ADRs (beyond the one scheduled amendment in item 1)
or the open-questions table while executing; if you hit an underspecified
point, choose the minimal ADR-consistent option, note it in a code doc
comment, and list it in your hand-off report.

## Goal

Two user-visible capabilities land, per ADR-0022(e) and ADR-0017:

1. **Named clauses become callable definitions.** `name(params):: body end`
   at the REPL registers into the session store; calls resolve against it
   (the ADR-0022(e) scaffolding for code-in-DB).
2. **`range.to`/`range.through` enumerate — the first real multi-solution
   goals**, proving the phase-1 choicepoint/resume kernel on real work, plus
   `range(out, range_value)` for iterating a range carried as a value.

When done, this transcript works (user input after `>`; typed input is not
echoed — the `;` is shown on the ` ? ` prompt line for readability):

```
> double(x, y):: y = x + x end
ok()
> double(3, y)
y = 6
> double(3, 6)
ok()
> upto(n, out):: range.to(out, 0, n) end
ok()
> upto(3, x)
x = 0
 ? ;
x = 1
 ? ;
x = 2
 ? ;
fail()
> range.to(x, 1, 4), log(x)
1
x = 1
 ? ;
2
x = 2
 ? ;
3
x = 3
 ? ;
fail()
> r = range.to(0, 11), range(n, r), n > 8
r = range.to(0, 11)
n = 9
 ? ;
r = range.to(0, 11)
n = 10
 ? ;
fail()
> range.to(3, 1, 3)
fail()
> range.through(3, 1, 3)
ok()
> nope(1)
Error: nope/1 does not exist
```

Definitions print `ok()` (a definition contributes no named top-level vars).
A call to an undefined name or a defined name at the wrong arity throws the
same does-not-exist error as builtins (ADR-0022(d) as amended; explicitly
requested by the phase-1 hand-off). An empty range goal fails (`range.to` is
half-open: `range.to(3, 1, 3)` has no members).

## Read first

1. `docs/adr/0022-prototype-interpreter-scope.md` — decisions (b), (d), (e),
   (g); the phase plan; the two phase-① amendments (float cut, throw-on-
   unknown-goal).
2. `docs/adr/0017-range-values-and-goals.md` — the range family: one entity,
   two readings, disambiguated by arity; enumeration semantics; `_` bounds
   in goal position are infinite ranges (§5).
3. `docs/language.md` § Clause (lines ~24–70 and ~185–210) — clause shape
   (`clause(params, body)` box), parameter/argument unification, output-first
   argument order.
4. `docs/plans/phase-1-interpreter-kernel.md` — the substrate this builds on,
   especially "Solver shape" and the Cont/resume contract.
5. `docs/adr/0013` — splat hoisting (clause-head parameter expressions
   interact with it; see work item 3).

## Existing substrate (do not re-create)

- `src/interp/machine.rs` — DFS kernel over an explicit choicepoint stack;
  `Flow::Choice(Cont)` + `Resume::Builtin` re-entry with pre-binding subst
  snapshots, proven by the test-only `__test.gen`/`__test.gen3` generators.
  Kernel contract to preserve (load-bearing for item 5): a `Flow::Proceed`
  out of a dispatch means *a candidate was just bound* — `backtrack` returns
  `Resumed` and the run loop re-solves the restored pending-goal deque,
  which is how that solution is produced (`test_gen` binds its final
  candidate, then returns `Proceed`); a generator with nothing left returns
  `Flow::Fail`. `Machine::ask` resets subst/goals/choicepoints/emitted per
  entry. **The clause store must survive `ask`** — as the session ident
  table already does (lowering registers into `machine.idents` across
  entries) — update `ask`'s doc comment accordingly.
- `src/interp/builtins.rs` — `Flow` (`Proceed`/`Choice`/`Fail`/`Throw`),
  `Cont` (test-only payloads today), `HEAD_NAMES`, `VALUE_HEAD_NAMES`,
  `does_not_exist`, `type_mismatch` (ADR-0016 shape), `int_op`'s
  materialize/throw/unify pattern (copy its discipline for range bounds).
- `src/interp/lower.rs` — clause literals lower to inert `Term::Clause` in a
  fresh scope (`lower_clause`); **known wart**: with a non-empty body the
  first body item's `hoisted.drain(..)` already absorbs param-expression
  splat hoists into the body (the right place), but an *empty* body drains
  nothing and the hoists escape into the enclosing goal — `p(x + 1):: end`
  alone runs `+(t, x, 1)` on an unbound `x` and throws type_mismatch at
  *definition* time (live in phase 1; work item 3 fixes it). Named top-level
  var collection excludes clause scopes already (tested).
- `src/interp/unify.rs` — `materialize` (a `Term::Clause` renders as the
  documented `clause(params, body)` box of two lists — language.md § Clause),
  `unify_values` with occurs check.
- `src/interp/repl.rs` — `run_session`/`evaluate`; the multi-line
  continuation heuristic already keeps `::`-without-`end` buffers open, so
  multi-line definitions need no REPL work.
- `src/interp/printer.rs` + session reverse-ident table — box heads render
  from `idents`; `range.to(0, 10)` as a *value* renders once the range heads
  are seeded (work item 5).

## Work items

### 1. ADR-0022 amendment (scheduled by the phase-1 plan)

The phase-1 plan committed: "ADR-0022 gets a one-line amendment in phase ②
when the session store is formalized." Add one blockquote amendment after
decision (e), in the style of the two phase-① amendments:

> **Amendment (2026-11-05, phase-② planning):** the session store is
> formalized. Ident ids come from `idents::id(name)` — deterministic UUIDv5
> from a fixed namespace, not minted UUIDv7 — matching `idents.rs`'s
> precedent and giving cross-session stability (the "minting UUIDv7" wording
> above is superseded). Store semantics pinned for the prototype: one clause
> per (name, arity); a definition *replaces* any prior definition of the same
> (name, arity) (REPL reconsult reading); a definition whose head collides
> with a builtin head is rejected at lowering; definitions register
> left-to-right as entries evaluate. Multi-clause alternatives per (name,
> arity) are not provided — that resolution question is owned by the future
> code-in-DB ADR, where this store migrates.

No other ADR or open-questions-table edits. DESIGN.md's ADR index is
unchanged (the ADR already exists).

### 2. IR: clause definitions become a goal (`ir.rs`)

```rust
pub enum Goal {
    Call { head: String, args: Vec<Term> },
    Conj(Vec<Goal>),
    /// A named clause literal (`name(params):: body end`): registers
    /// `name` in the session store when evaluated, then succeeds (one
    /// solution). Anonymous clause literals stay inert `Term::Clause` data.
    Define { name: String, clause: Term }, // clause is always Term::Clause (debug_assert)
}
```

Making registration a *goal* (not a lowering output) gives the right
semantics everywhere for free: definitions register left-to-right with the
goals around them, including definitions nested in clause bodies, and a
definition textually after a throw is never reached. No choicepoint — a
definition is deterministic and is not rolled back by backtracking (the store
is session state, like `log`'s stdout; note this in the `step` doc comment).
A `Define` spliced from a clause body re-registers (the renamed clause) each
time the enclosing clause is called — idempotent under replace semantics.

`unify.rs`'s `goal_value` gains a `Define` arm (the new variant breaks the
match): a `Define` inside a clause viewed as *data* materializes as its
documented `clause(name(params), body)` box, and materializing it never
registers — registration happens only when the machine *runs* the goal.

### 3. Lowering (`lower.rs`)

- `Ast::BoxClause(head, params, body)` with a named head lowers in **goal
  position** to `Goal::Define { name: head, clause: Term::Clause{...} }`
  instead of an inert data term (`lower_goal_item` gains the arm;
  `lower_expr` keeps the inert path — see the expression-position bullet
  below). `Ast::ListClause` (anonymous) is unchanged in both positions.
- **Fix the hoist leak**: with a non-empty clause body, the first body
  item's `hoisted.drain(..)` already absorbs param-expression splat hoists
  into the body — but an **empty body** drains nothing, so the hoists escape
  into the enclosing goal: `p(x + 1):: end` alone runs `+(t, x, 1)` at
  definition time on an unbound `x` → spurious type-mismatch throw
  (reproducible in phase 1 today). Fix: capture hoists locally in
  `lower_clause` and fuse them to the **front of the stored body**
  explicitly, so placement no longer depends on the body's first item. The
  machine's call sequence (item 4) runs them at call time, after
  parameter/argument unification. This is the minimal reading of ADR-0013's
  innermost-enclosing-goal rule for clause heads: the hoists belong to the
  clause, not the definition site. Known limitation, handed to phase ③ with
  the comprehension work (do not solve here): a head expression cannot run in
  reverse (`[n * n]::`-style slots need `n` before the hoist) — ADR-0014/0015
  desugaring must account for it when `list.collect` lands.
- **Builtin-head collision check**: a `Define` whose head is in
  `builtins::HEAD_NAMES` (which grows to include the range heads, item 5) is
  a new `LowerError` variant → `Error: log/1 is a builtin`. Rejecting at
  lowering beats silent shadowing (dispatch checks builtins first — a
  registered clause would be unreachable) and beats dispatch-order surprises.
  Heads colliding with `VALUE_HEAD_NAMES` (`clause`, `db.error.type_mismatch`)
  are **allowed**: those names are value-box heads, not callables, and no
  builtin dispatches them.
- **Expression position stays data**: a named `BoxClause` in argument/
  expression position (`apply([1], double(x, y):: … end)` — phase ③'s
  `list.collect` consumes clause values) keeps lowering to an inert
  `Term::Clause`: no registration, no collision check (a `log`-headed clause
  *value* stays legal data). Only goal-position `BoxClause` becomes
  `Goal::Define`, and the builtin-head collision error applies to that path
  only.
- Register the clause head in the reverse-ident table (`self.register(head)`)
  so `clause(some.clause(...), ...)` values and error messages render by name.
- Update `lower`'s doc comment: `Define` goals carry their own scopes;
  top-level named-var collection must continue to exclude clause vars
  (already true via the scope push — add a test).
- The REPL prints nothing new: a lone `Define` entry has no named vars → the
  existing `ok()` path.

### 4. Machine: the session store + clause calls (`machine.rs`)

- Store: `clauses: HashMap<(String, usize), Term>` (the `usize` is arity;
  values are `Term::Clause`). Public surface: `fn define(&mut self, name,
  arity, clause)` (replace semantics per the item-1 amendment) and a lookup
  used by dispatch. `ask` does **not** clear it — like the ident table, it
  is session state; update `ask`'s doc comment ("nothing persists between
  asks") to say so.
- Dispatch order in `dispatch`: static builtin table → clause store
  `(head, arity)` → `#[cfg(test)]` registered builtins → does-not-exist
  throw. Arity miss on a defined name is the same does-not-exist throw (no
  clause at that arity) — identical to the builtin arity miss, per ADR-0022(d)
  as amended.
- **Clause call = rename, unify, splice — no choicepoint.** On a store hit:
  1. Alpha-rename the clause: one map covering every `VarId` in the clause
     IR tree — params and body goals (they share the clause scope), nested
     `Goal::Define` clauses, and nested anonymous `Term::Clause` data
     anywhere (call args, maps, lists) — to fresh `VarId`s, keeping var
     names for display. This makes recursion and repeated calls sound with
     the flat subst — caller and callee can never collide, and
     per-invocation locals are fresh.
  2. Unify renamed params against the materialized call args (reuse
     `unify2`'s discipline: non-ground map key → `Fail`). Unification failure
     fails the call — a clause that doesn't accept its arguments is control
     flow, not an error (fail/throw split).
  3. Splice the renamed body goals (`param-hoists ++ body`, already fused by
     item 3) onto the **front** of the pending-goal deque and proceed.
- Because the body splices into the deque, backtracking into a clause body
  works through the existing choicepoint machinery with **zero kernel
  changes**: a generator inside the body records a choicepoint whose pending
  goals are the remaining renamed body goals *and* the caller's remaining
  goals; DFS resumes inside the clause and re-enters the caller naturally.
  The call itself is deterministic in position (≤ 1 clause per (name,
  arity)), so no `Resume` variant is needed. Say this in a doc comment — it
  is the load-bearing claim of the phase.
- `does_not_exist`'s doc comment now covers clause dispatch misses too
  (comment-only change; message unchanged).

### 5. Range builtins (`builtins.rs`) — the first real `Flow::Choice` users

Add to `HEAD_NAMES`: `range.to`, `range.through`, `range` (seeds the printer
and feeds the item-3 collision check).

Extend `Cont` with one payload:

```rust
/// Range enumeration state (ADR-0017 §6): `next` is the next *unyielded*
/// candidate (always a representable `i64`; advance with `checked_add`,
/// `None` = no further candidate); `max: None` = infinite (unbound
/// ceiling); `inclusive` selects `..=max` vs `..<max`.
Range { next: i64, max: Option<i64>, inclusive: bool },
```

**The kernel's resume contract, restated because it is load-bearing** (read
it off `test_gen` and `backtrack` before writing these): a `Flow::Proceed`
out of a dispatch — first call *or* resume — means **a candidate was just
bound**; the run loop then re-solves the restored pending-goal deque, which
is how that solution is produced. A dispatch that finds no further candidate
— at entry (empty range) or on resume (exhausted, or every remaining
candidate failed to unify) — returns `Flow::Fail`. A resume-`Proceed` with
nothing bound would fall back into the run phase, re-solve the restored
deque, and duplicate the last solution. The test-only generators already
follow this shape (`test_gen` binds its final candidate, then `Proceed`).

The test-only payloads stay (they still carry the snapshot regression
proof); mark `TestGen`/`TestGen3` `#[cfg(test)]` only if it stays clean,
otherwise leave them with `cfg_attr` allow-dead-code as they are.
`Flow::Choice` becomes real: drop its
`#[cfg_attr(not(test), allow(dead_code))]` and update the `Flow`/`Cont` doc
comments that still say "phase-1 builtins never produce it".

Builtins, following `int_op`'s materialize/throw/unify discipline. Shared
skeleton: deref `min` — ground int required, unbound or non-int →
`Throw(type_mismatch("number", received))`, matching the comparisons
(unbound `min` has no enumeration start — pinned below); deref `max` —
ground int → bounded, **unbound → infinite enumeration** (ADR-0017 §5:
`range.to(n, 0, _)` is valid in goal position; a named unbound var is
indistinguishable from `_` at run time, so it enumerates forever too — the
`;` protocol or a caller bound stops it), non-int → the same throw. Then
deref `out`: **ground `out` tests by membership, not enumeration**
(ADR-0017 §6 "with a ground `out` it tests — by construction"; required,
not optional, because it is also the termination guard for unbounded max —
`range.to(-5, 0, _)` must fail cleanly instead of advancing forever): a
ground int tests membership (`Proceed`/`Fail`, no choicepoint); a ground
non-int fails (unify-consistent — bounded enumeration would fail the same
way). Unbound/var `out` enumerates: take the start candidate (`min`, or
`cont.next` on resume); loop — candidate past the bound (half-open
`c >= max`, inclusive `c > max`) → `Fail` (this is the call-time empty
check too: `range.to(x, 3, 1)` fails here); unify candidate with `out` —
on success, if a further candidate exists (`checked_add(c, 1)` is `Some`
and within the bound) → `Flow::Choice(Range{ next: c + 1 })`, else →
`Flow::Proceed` (final candidate bound, no choicepoint); on failure advance
internally (`checked_add`; exhausted → the `Fail` above) — the builtin
consumes its own failing candidates rather than hopping choicepoints.
Overflow past `i64::MAX` (`checked_add` → `None`) ends even the infinite
case, and stays representable because `next` stores the *unyielded*
candidate.

- `range.to/3` — `range.to(out, min, max)`, half-open `[min, max)`, per the
  shared skeleton.
- `range.through/3` — same skeleton, inclusive (`min..=max`); empty when
  `min > max` → `Fail`; yielding `i64::MAX` then ends via `checked_add` →
  `None` → final-candidate `Proceed` / resume-`Fail`.
- `range/2` — `range(out, range_value)`: membership/iteration over a range
  carried as a value (ADR-0017 §3 usage sketch). Deref `range_value`, match
  its box head **by uuid** (`idents::id("range.to")` — not by round-tripping
  through the session name table): that head with exactly two items runs the
  same skeleton — int items give the bounds; an unbound *max* item =
  infinite (ADR-0017 §5's partially-ground value stance); an unbound *min*
  item has no enumeration start → `Throw(type_mismatch("number", "var"))`,
  the same pinned stance as the goal form. Anything else — wrong head,
  `range.through` as a value (avoided by ADR-0017 §4; a `range/2` hit on one
  is a dispatch miss on the value form, not a reinterpretation), wrong item
  count, non-int item, non-box, unbound value — throws
  `type_mismatch("range", received)`, where `received` is `type_name()`
  (`"box"` for wrong-headed/ill-formed boxes).
- Value form in expression position needs nothing new: `r = range.to(0, 10)`
  lowers to an inert `Term::Box` and renders `range.to(0, 10)` once
  `range.to` is seeded — add a printer round-trip case. **Goal position with
  the value arity is neither reading**: `lower_goal_item` turns any
  goal-position box into a `Goal::Call`, so bare `range.to(0, 10)` at the
  top level is a 2-arg call → does-not-exist throw (`range.to/2 does not
  exist`, ADR-0022(d) as amended) — pinned and tested below, not a
  trivially-true data item.

New `LowerError` variant for item 3's collision check; update
`builtins.rs`'s header doc (phase-② table now includes the range goals).

### 6. REPL (`repl.rs`) — verification only

No structural change expected: definitions are `Define` goals (→ `ok()`),
the continuation heuristic already handles multi-line `:: ... end`, reporting
rules are unchanged. Add the acceptance transcript as a `run_session` test.
If anything here *does* need code, it is a bug in the above items — fix
there, not in the REPL.

## Pinned decisions — do not re-litigate

All ADR-0022 unless noted:

- **One clause per (name, arity); define replaces** (item-1 amendment). The
  clause store is named-lambda semantics, matching language.md § Clause's
  single head+body reading of a clause; multi-definition resolution is the
  code-in-DB ADR's problem. Consequence, stated plainly: no base/recursive
  clause pairs until then — single-clause recursion is mechanically sound
  (each call alpha-renames fresh; the pending-goal deque grows on the heap,
  not the Rust stack) but can never ground out without a base clause, so
  every self-recursive call chain yields zero solutions or diverges; phase
  ③'s `try_then_else` gives single-clause conditionals.
- **Definitions are goals**: left-to-right registration, evaluation-time,
  not rolled back by backtracking.
- **Builtin-head collision rejected at lowering**; `VALUE_HEAD_NAMES`
  collisions allowed.
- **Clause call = rename → unify params → splice body**; no choicepoint at
  the call; param-unification failure is `Fail` (control flow).
- **Head-expression hoists run at call time, after param unification, at the
  front of the body** (ADR-0013 innermost-goal rule applied to clause heads).
  Reverse-mode limitation is phase ③'s comprehension question.
- **Range bounds**: ground int required for `min` (unbound/non-int →
  type_mismatch throw — no enumeration start exists; pinned as the minimal
  ADR-consistent stance, ADR-0017 §5 cites only unbound ceilings) — same for
  an unbound *min item* in a `range/2` value; unbound ceiling → infinite
  enumeration (ADR-0017 §5); the `;` protocol bounds it, a later caller
  goal only *filters* (it cannot stop the enumeration — e.g.
  `range.to(x, 0, _), x = 2` re-enumerates forever after its one
  solution), and real bounding arrives with later phases'
  `collect_while`/cancellation;
  `range.to` half-open, `range.through` inclusive goal-level only (§4 —
  never a value form); `checked_add` everywhere; empty range fails (control
  flow).
- **Ground `out` tests by membership, not enumeration** (ADR-0017 §6):
  `Proceed`/`Fail`, no choicepoint — required, not optional, because it is
  the termination guard for unbounded max; ground non-int `out` fails
  (unify-consistent).
- **Generator resume contract** (kernel, restated): `Proceed` out of a
  dispatch ⇔ a candidate was just bound; a dispatch with nothing left — at
  entry or on resume — returns `Fail`.
- **Goal position with the value arity is a dispatch miss**: bare
  `range.to(0, 10)` lowers to a 2-arg call → does-not-exist throw
  (ADR-0022(d) as amended); only expression-position range boxes are inert
  values.
- **Named clause literals are `Define` only in goal position**;
  expression-position named clauses stay inert clause values — no
  registration, no builtin-collision check.
- **`range/2` accepts only `range.to`-headed two-int boxes** as range values;
  anything else throws `type_mismatch("range", received)`.
- **Strict numerics and the does-not-exist throw** carry over unchanged from
  phase 1 (ADR-0022(c) amendment, (d) as amended).

## Testing

- `lower.rs`: named `BoxClause` → `Goal::Define` in goal position;
  expression-position named `BoxClause` stays an inert `Term::Clause`
  (lower `apply([1], double(x, y):: y = x + x end)` → the clause arg is a
  clause box, no `Define` in the goals); builtin-head collision error
  (`log(x):: ok() end` → `Error: log/1 is a builtin`); `VALUE_HEAD_NAMES`
  collision allowed; clause head registered in the reverse-ident table;
  param-expression hoist fused into the stored body, not leaked —
  regression: `p(x + 1):: end` alone → `ok()` (throws type_mismatch today;
  the empty body is the leak), and `p(x + 1):: q(x) end` alone → `ok()`
  (absorbed by the body drain — passes before and after); top-level named
  vars exclude `Define`.
- `machine.rs`:
  - define + call both directions: `double(3, y)` binds caller var through
    the renamed param (`y = 6`); `double(3, 6)` proceeds; `double(3, 7)`
    fails.
  - unknown name and arity miss → does-not-exist throw (the amended (d)).
  - replace-on-redefine: re-`Define` then call reflects the new body only.
  - a `Goal::Define` nested in a clause body registers (the renamed clause)
    when the outer clause is called, and again on each call — idempotent
    under replace semantics.
  - **backtracking through a call boundary** (the phase's load-bearing
    test): `upto(n, out):: range.to(out, 0, n) end, upto(2, x)` → x = 0, 1
    — [0, 2) is half-open (ADR-0017 §1); solutions enumerate across the
    splice; snapshot/restore correct.
  - recursion, terminating (multi-solution recursion is inexpressible this
    phase — see Pinned decisions): `down(n, m):: m = n - 1 end, count(n)::
    n > 0, log(n), down(n, m), count(m) end, count(2)` → logs `2`, `1`,
    then `fail()` — count(0)'s guard fails, DFS unwinds the three nested
    splices, the stream ends cleanly. Proves alpha-renamed recursive calls
    at depth and cross-boundary restore. Variant with the guard preceded by
    `range.to(k, 0, 1),` additionally re-enters generators at two recursion
    depths (still 0 solutions — the point is clean unwinding).
  - throw inside a clause body unwinds the stream; a definition after a
    throw in the same entry never registers.
  - param-hoist runs at call time: `p(x, y):: y = q(x + 1) end`-shaped test
    with a helper; and the leak-fix regression at machine level (`p(x + 1)::
    end` alone → `ok()`, no type-mismatch throw — today it throws at
    definition time).
- Range builtins (machine level):
  - `range.to(x, 1, 3)` → exactly 1, 2 — assert the count is 2, not 3
    (a resume-exhaustion `Proceed` would duplicate `x = 2`; this is the
    contract regression); `range.through(x, 1, 3)` → 1, 2, 3;
    `range.to(x, 3, 1)` → Fail; `range.to(3, 1, 3)` → Fail (half-open);
    `range.through(3, 1, 3)` → Proceed.
  - ground-out membership: `range.to(2, 1, 3)` Proceed, `range.to(5, 1, 3)`
    Fail.
  - **resume after outer failure**: `range.to(x, 1, 3), log(x), fail()` —
    the generator re-enters after `fail()` and still yields 1, then 2
    (`[1, 3)` = {1, 2}; real-builtin replay of the `__test.gen3` snapshot
    regression).
  - unbound ceiling → infinite: take 3 solutions of `range.to(x, 0, _)`,
    drop the iterator cleanly; ground non-member against unbounded max
    fails fast: `range.to(-5, 0, _)` → Fail (would advance forever without
    the membership fast path); overflow ends it: `range.to(x, i64::MAX - 1,
    i64::MAX)` → 1 solution, `range.through(x, i64::MAX - 1, i64::MAX)` → 2.
  - unbound/non-int `min` and non-int bounds → type_mismatch throw.
  - goal position with the value arity: bare `range.to(0, 10)` → throws
    `range.to/2 does not exist` (2-arg call; ADR-0022(d) as amended).
  - `range/2`: enumerate `r = range.to(0, 10)` fully (incl. `;`-protocol
    path), test ground member, type_mismatch throw on a list / an unbound
    value / a `range.through`-headed value; unbound max item → infinite
    (take-bounded test); unbound min item → `type_mismatch("number",
    "var")` throw.
- `printer.rs`: `range.to(0, 10)` renders and round-trips.
- `repl.rs`: the acceptance transcript above as literal input/output; a
  multi-line definition through the continuation prompt; redefine + call in
  one session; `Error: nope/1 does not exist` for an undefined call.
- Existing tests stay green (you are adding, not editing, decided behavior).

## Workflow

- Repo uses **jj, not git** — no VCS commands; leave changes in the working copy.
- Gates, in order: `cargo +nightly fmt` → `cargo build` → `cargo test`.
- Rust edition 2024; no new deps.

## Out of scope (later phases, unchanged)

③ collections + comprehensions (`list.collect`, `map.collect`, `apply`,
`try_then_else`, `try_and` — and resolving the head-expression reverse-mode
question with the ADR-0014 desugaring); ④ `catch`/`throw` builtins +
standard error rendering (incl. the `db.error.unhandled` root wrap); ⑤
`db.datom`/`db.query` wiring. No phase scheduled: floats and `//3`
(ADR-0022(c) pins apply when they land). Deferred with owners: `provide`/
`use`, cancellation, `collect_while` (ADR-0011); `random.in_range`
(ADR-0018 — rides the `random` `use` effect); bytes (#29); multi-clause
named predicates and code-in-DB resolution (future ADR; this phase's store
migrates into it); map-unification answer (#31 stays open, placeholder
stands).

## Hand-off report

When done, report: what landed (files + LOC), the acceptance transcript as
actually run, every place you chose an unspecified behavior (with the
choice), test counts, and anything that should feed the phase-③ plan —
especially (i) how clause literals behave as *values* passed toward
`list.collect` (phase ③'s consumers), (ii) the head-expression reverse-mode
limitation and where it bites the ADR-0014 desugaring, and (iii) whether the
splice-based clause call needed any kernel change (it is planned not to).
Also report: (iv) that this phase is ADR-0017 §5's flagged
"interpreter-phase confirmation" — unbound ceilings enumerate, and the `;`
protocol / caller goals bound them — so the pending-confirmation clauses in
ADR-0017's consequences, DESIGN.md question #51's summary row, and
stdlib.md's "Infinite ranges" paragraph can be closed in the next scheduled
doc pass; and (v) that multi-solution recursion is inexpressible until the
multi-clause store (code-in-DB ADR) or phase ③'s `try_then_else` — phase ③'s
conditional work should note it as the first user-visible fix.
