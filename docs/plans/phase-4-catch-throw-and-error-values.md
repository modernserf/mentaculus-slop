# Phase 4: `catch`/`throw` + standard error values — plan for execution

**Status**: ready to execute. **Scope owner**: ADR-0022 — this phase is the
"④ `catch`/`throw` + standard error values" line of its phase plan, and its
decision (h) ("errors keep their decided shape"; only `provide`/`use` is cut).
The semantics executed are language.md § Dynamic Scope & Nonlocal Flow
(`catch(clause, [body...])` / `throw(goal)`) and ADR-0016 (the error value
model). language.md § Dynamic Scope is silent on handler *variable scope*;
this plan pins that v1 stance (Pinned decisions: "handler scope") for the
next doc pass to fold into language.md, like the other plan-file pins. Like
the phase-1/2/3 plans, this file is an execution plan, not a subsystem doc — exempt from the four-section doc convention, deletable once
phase 4 lands. Do not edit ADRs or the open-questions table while executing
(no amendment is scheduled this phase); if you hit an underspecified point,
choose the minimal ADR-consistent option, note it in a code doc comment, and
list it in your hand-off report.

State at planning time: phase ③ landed (collections, comprehensions,
`try_then_else`/`try_and`, `apply`, `string.concat`); 225 tests green. The
throw machinery is phase-①-shaped: a throw unwinds the *entire stream* in one
step (the choicepoint stack is abandoned, not walked); the only standard
error value thrown is `db.error.type_mismatch` — dispatch misses
(`does_not_exist`) and integer overflow throw plain strings; the REPL prints
`Error: <render_display(value)>` at the root. `catch`/`throw` do not exist;
`catch(err:: ...)` — the ADR-0016 catch-all — does not parse (a `::` after a
bare ident is not accepted anywhere); clause literals drop their head in
expression position (`lower.rs`'s `Ast::BoxClause` arm), so the documented
headful value shape `clause(head, goals)` is unrepresentable (the catch
handler itself is IR-level — item 3 — but the data-shape fix is
prerequisite hygiene, and `Goal::Define`'s stored clause joins it).

## Goal

Four user-visible capabilities land:

1. **`throw/1`** — `throw(value)` aborts the current goal stream with an
   arbitrary value (ADR-0011 decision 6): a runtime builtin, so the payload
   may be computed or variable-bound at run time. Goals after the throw are
   unreachable; the throw bubbles through enclosing goals, clause calls,
   `try_then_else` blocks (suppressing else — a throw is abortive, not a
   failure), and collect bodies (phase-③ hand-off item).
2. **`catch/2`** — `catch(handler:: body end, [goals...])` establishes a
   dynamically scoped handler over the body goals. Matching is unification
   of the thrown value against the handler's head pattern
   (`bar(message)::` exact-shape, `err::` catch-all); a caught throw runs
   the handler **in the catch's enclosing scope** — its head pattern and
   body lower where the `catch` sits, so pattern bindings are ordinary
   enclosing-scope variables that the handler body and the goals after the
   catch block both see (Pinned decisions: "handler scope"; ISO `catch/3`'s
   reading, and the only reading under which stdlib.md's decided `result/2`
   sketch — `out = fail(err)` must bind the caller's `out` — works), and
   control **resumes after the catch block** (language.md: the A, B, C log
   order). Throws that match no enclosing handler keep bubbling to the root.
3. **Standard error values complete** — `db.error.does_not_exist` joins the
   enum (ADR-0016: "more join when concrete need appears" — the need is
   phase-①'s dispatch-miss throw); every throw reaching the root is wrapped
   in `db.error.unhandled` per ADR-0022(h); the REPL renders standard errors
   through a native message table (the prototype stand-in for the per-case
   `db.error.message` goals), replacing the ad-hoc `Error:` lines that the
   ADR-0022(d) amendment explicitly pinned "until standard error rendering
   lands in phase ④".
4. **Headful clause literals** — clause literals carry their head pattern in
   the IR and in their value form: `bar(message):: body end` as data is
   `clause(bar(message), [goal values...])`, exactly language.md § Clause's
   documented desugaring (the current engine drops the head — a latent
   inconsistency this phase fixes; clause-as-data needs the head, and
   `Goal::Define`'s stored clause joins the same shape). The catch handler
   itself is not a clause value — it lowers as `Goal::Catch`'s pattern +
   handler body (item 3).

When done, this transcript works (user input after `>`; the `;` is shown on
the ` ? ` prompt line for readability):

```
> catch(bar(message):: log("B") end, [log("A"), throw(bar("error")), log("unreachable")]), log("C")
A
B
C
message = "error"
> catch(err:: log(err) end, [throw(42)])
42
err = 42
> catch(bar(a, b):: log([a, b]) end, [catch(bar(m):: log(m) end, [throw(bar(1, 2)), log("no")]), log("mid")]), log("outer")
[1, 2]
outer
a = 1
b = 2
m = _
> catch(bar(m):: fail() end, [throw(bar(1))]), log("after")
fail()
> catch(bar(m):: range.to(k, 1, m), log(k) end, [throw(bar(3))]), log("after")
1
after
m = 3
k = 1
 ? ;
2
after
m = 3
k = 2
 ? ;
fail()
> catch(bar(m):: x = m end, [try_then_else([throw(bar(9))], [x = 1], [x = 2]), log("never")]), log(x)
9
m = 9
x = 9
> q(l):: l = [x for range.to(x, 1, 3), throw(bar(x))] end
ok()
> catch(bar(m):: log(m) end, [q(l)])
1
m = 1
l = _
> l = [x for catch(err:: x = 99 end, [throw("no")])]
l = [99]
> catch(db.error.type_mismatch(e, r):: log(r) end, [z = 1 + y(), fail()])
box
e = "number"
r = "box"
z = _
> throw("boom")
Error: boom
> throw(db.error.not_found(foo()))
Error: not found: foo()
> throw(db.error.wrapped("ctx", db.error.type_mismatch("int", "string")))
Error: type mismatch: expected int, received string
> x = 1 + foo()
Error: type mismatch: expected number, received box
> nope(1)
Error: nope/1 does not exist
> x = 3037000500 * 3037000500
Error: integer overflow in *
```

Notes on the transcript: solution lines carry the handler's pattern
bindings exactly — under the handler-scope pin the pattern variables are
ordinary named top-level variables, so entries print them (`message =
"error"`, `err = 42`, `m`/`k`/`a`/`b`/`e`/`r`), unbound ones rendering
`_`; single-solution entries end with a blank-line answer at ` ? `
(elided, as in the earlier phase transcripts). Entry 1 is language.md's
A, B, C example — the thrown bindings arrive through the pattern
(`message = "error"`), goals after the throw in the body are unreachable,
and control resumes *after the catch block*; entry 2 is the ADR-0016
catch-all (`err = 42`); entry 3 shows bubbling — `bar(1, 2)` fails to
unify with the inner `bar(m)` (arity mismatch), pops past it, and is
caught by the outer `bar(a, b)` handler; each pop restores its own
catch-entry state, so the inner catch's trailing `log("mid")` is
*discarded* (the ISO continuation reading — the matching catch's restore
rewinds past it) and the inner pattern `m` stays unbound (`m = _`);
entry 4 pins handler failure (the catch contributes nothing —
`log("after")` never runs and a failed catch leaves no solution line);
entry 5 shows the handler participating in backtracking (two handler
solutions, each flowing into the goals after the catch; `range.to(k, 1,
3)`'s half-open bound exhausts after k = 2 — the final candidate's resume
Proceeds, per the carry-over generator contract); entry 6 shows a throw
inside `try_then_else`'s try block unwinding past the IfElse guard — else
is suppressed (a throw is abortive, not a failure), `log("never")` never
runs, and the handler body's `x = m` writes the *enclosing* `x`, which
`log(x)` after the catch reads — the handler-scope pin's discriminating
behavior; entries 7–9 are the phase-③ hand-off item (a throw crossing a
collect boundary in both directions — the definition, the catch outside
the collect, and the catch inside a comprehension body, where the handler
body's `x = 99` binds the comprehension's head slot — only possible
because the handler lowers in the enclosing scope); entry 10 is
exact-case matching on a standard error value — note `y()` in argument
position is inert box *data*, so the throw is
`db.error.type_mismatch("number", "box")` and the handler matches (the
same reading as the `x = 1 + foo()` line below), with `z` left unbound
(the hoisted `+(t, 1, y())` threw before `z = ` ran); the error lines pin
the new rendering — `does not exist` and the overflow text are
*unchanged* from today (the former now rides the standard case's message,
the latter is a non-standard payload rendered bare inside `unhandled`),
while the type-mismatch lines change deliberately from data rendering
(`db.error.type_mismatch("goal", "box")`) to the case's message.

## Read first

1. `docs/adr/0022-prototype-interpreter-scope.md` — decisions (d) as
   amended (dispatch miss = does-not-exist *throw*, rendered at the root
   "until standard error rendering lands in phase ④" — that deferral
   expires here), (g) (`catch`/`throw` are in the v1 builtin surface),
   (h) (error shape: root wrap in `db.error.unhandled`), (i) (lowering as
   the desugaring layer).
2. `docs/adr/0016-error-value-model.md` — the whole error value model:
   errors are box values, `db.error.message` is a goal-typed attr computed
   per case (the interface-method pattern), `db.error.unhandled` is what the
   root boundary raises, `db.error.wrapped`'s message renders the inner
   error's message (display-level chain-walking with no chain API), and
   matching in `catch` is plain unification — exact case or bare-variable
   catch-all; enum-wide catch waits on #50.
3. `docs/language.md` § Dynamic Scope & Nonlocal Flow (the
   `catch`/`throw` paragraphs) — the contracts this phase implements:
   dynamic scope, unification matching, handler runs with the thrown
   bindings, control resumes after the catch block, unhandled = bubbles to
   root. Question #21 (receiver-selection order, receiver failure) is open —
   this phase pins a v1 stance (see Pinned decisions), it does not resolve
   it. The section is silent on handler *variable scope*; the handler-scope
   pin in Pinned decisions fills that gap.
4. `docs/language.md` § Clause — the documented clause desugarings:
   anonymous → `clause([args], [goals])`, named → `clause(head, [goals])`.
   The headful value shape this phase introduces is the *documented* one —
   read the section before item 2.
5. `docs/plans/phase-3-collections-and-comprehensions.md` — the substrate:
   `for_each_solution`'s checkpoint contract (throws propagate as `Err`
   after restore — the reason catch-around-collect works), the Witness/
   IfElseGuard machinery whose invariants the unwind must respect, and the
   hand-off item this phase delivers (item 7's boundary tests).
6. `docs/plans/phase-1-interpreter-kernel.md` — the Cont/resume contract
   and the generator discipline; `docs/plans/phase-2-session-store-and-
   ranges.md` — the clause store and the `Term::Clause` data shape the
   head slot extends.

## Existing substrate (do not re-create)

- `src/interp/machine.rs` — the DFS kernel: explicit choicepoint stack
  (`ChoicePoint { goals, subst, resume }`), `Resume::Builtin` (generator
  re-entry) and `Resume::IfElseGuard` (the soft-cut guard);
  `step()`'s Call arm turns `Flow::Throw(v)` into `Step::Thrown(v)`
  immediately — the stack is abandoned wholesale, which is exactly what
  item 4 replaces; `backtrack()` surfaces a resumed generator's throw as
  `Backtrack::Thrown` (the second unwind entry point); `ask()` resets
  `resuming`/`witness_seen`/`next_witness` per entry; `rename_term`/
  `rename_goal` do whole-tree alpha-renaming with a shared map (what the
  handler rename rides); `for_each_solution` checkpoints goals/choicepoints/
  subst/resuming and restores on every exit path, propagating a throw as
  `Err` — catch inside an enumeration works over it unchanged, and a throw
  crossing the boundary unwinds *after* the restore (both tested, item 7).
  The witness set needs no unwind attention (serials are per-execution,
  never reused; leftover entries from caught throws are harmless and
  cleared by the next `ask` — the same argument `for_each_solution`'s doc
  comment already makes).
- `src/interp/builtins.rs` — `Flow::Throw(Value)` as the abortive escape;
  `does_not_exist(head, arity)` (currently a `Value::str`) and
  `type_mismatch(expected, received)` (the ADR-0016 box) as the throw
  constructors; `int_op`'s overflow string throw; `VALUE_HEAD_NAMES`
  (engine-constructed value heads the printer seeds — `db.error.
  type_mismatch` and `clause` today); the phase-③ `value_to_term`
  re-embedding helper (note: it `debug_assert`s id-less var leaves —
  unusable for thrown values, which may carry trail vars; item 5 adds the
  right helper instead of stretching this one).
- `src/interp/unify.rs` — `unify_values` (occurs check, map semantics),
  `materialize` (Term → Value; `None` = ADR-0004 goal failure),
  `goal_value` (Goal → Value for clause-as-data, incl. the IfElse call-box
  arm — the precedent for item 2's Catch arm). **The gap this phase fills**:
  there is no Term-vs-Value unifier — clause calls unify Term-vs-Term via
  `call_clause`, and the handler head must unify against a materialized
  thrown Value (item 5).
- `src/interp/lower.rs` — `lower_control_construct` (the goal-position
  recognition site `try_then_else`/`try_and` ride — `catch` joins it);
  `lower_clause` (fresh scope, end-placed param hoists —
  expression-position headful clause values ride it; the catch handler
  does *not* — it lowers in the current scope, item 3); the
  `Ast::BoxClause` expression arm that drops the head (item 3 fixes it);
  `LowerError::ControlBlockShape` (the malformed-construct precedent).
- `src/interp/ir.rs` — `Term::Clause { params, body }` (no head — item 2
  adds one); `Goal::{Call, Conj, Define, IfElse, Witness}` (`Catch` joins).
- `src/parser.rs` — `finish_ident` (the `(`-or-bare-ident continuation
  where the bare-head form must be recognized); `Ast::BoxClause(head,
  params, body)` / `Ast::ListClause(params, body)`; `::` is consumed only
  after `)` (BoxClause) or `]` (ListClause) — the bare-head gap.
- `src/interp/printer.rs` — `render` (round-trip) / `render_display`
  (write-style: strings render bare — the reason today's string throws
  print unquoted); `Idents` reverse lookup; `VALUE_HEAD_NAMES` seeding.
- `src/interp/repl.rs` — `evaluate`'s stream loop: `Some(Err(v))` prints
  `Error: {render_display}` after draining emitted logs (item 8 wraps
  there); the `::`-without-`end` continuation heuristic (no change needed —
  catch bodies ride it).
- `docs/glossary.mnt` — the five existing `db.error.*` entries (each:
  `db.doc` + `db.schema(db.error())` + `db.schema.extends(db.error())` +
  `db.shape([...])`), validated by `cargo test`; item 6 adds
  `db.error.does_not_exist` in the same shape.

## Work items

### 1. IR: headful clause data + `Goal::Catch` (`ir.rs`)

- `Term::Clause` gains `head: Option<Term>` — for clause-as-data only (the
  handler is *not* a `Term::Clause`; see `Goal::Catch` below):
  ```rust
  /// A clause literal. `head` is the head *pattern* for headful data
  /// forms: `Some` for expression-position `name(params):: body end` —
  /// the documented value shape `clause(head, goals)` (language.md §
  /// Clause) — and for bare variable heads (`err::` → `Some(var(err))`).
  /// `None` for anonymous `[params]:: body end` clause literals, whose
  /// value form stays `clause(params, goals)`. Goal-position named
  /// definitions (`Goal::Define`) also carry `head: Some(box(name,
  /// params))`, so the store's clause, its materialized value, and
  /// `goal_value`'s Define arm all agree on the documented shape (today
  /// `goal_value` hand-constructs it while a materialized stored clause
  /// would render the anonymous one). `params` is kept alongside the head
  /// box because clause *calls* unify against it (the store contract,
  /// ADR-0022(e)) — the head is inert for dispatch. The `catch` handler
  /// lowers as [`Goal::Catch`]'s pattern + handler body in the enclosing
  /// scope, never as this data form.
  Clause { head: Option<Term>, params: Vec<Term>, body: Vec<Goal> },
  ```
  Mechanical fallout: every existing `Term::Clause { params, body }`
  construction site gains a `head` value (`None` on the ListClause paths;
  `Some` from item 3's BoxClause paths), and the destructuring sites gain
  the field too (`call_clause`, the `Goal::Define` runtime arm,
  `materialize`, `goal_value`'s Define arm); `rename_term` renames the
  head with the shared map when present.
- `Goal::Catch { pattern: Term, handler_body: Vec<Goal>, body: Vec<Goal> }`:
  ```rust
  /// The dynamic-scope handler (`catch(handler, [body])`, language.md):
  /// `pattern` is the handler's head pattern — a head box folding its
  /// params (`bar(m)` → `box(bar, [m])`) or a bare variable (`err::` →
  /// `var(err)`, the ADR-0016 catch-all). `handler_body` and `body` lower
  /// in the **enclosing scope** (they co-refer with surrounding goals —
  /// the IfElse-blocks precedent, not the clause-body precedent; Pinned
  /// decisions "handler scope"). Running it pushes a `Resume::Catch`
  /// choicepoint snapshot of the catch-entry state, then executes `body`;
  /// a throw unwinds to the nearest handler whose pattern unifies with
  /// the thrown value, restores that snapshot, unifies — the bindings
  /// land in the live subst, so the handler body *and* the goals after
  /// the catch block see them — and splices the handler body; control
  /// resumes after the catch block. No fresh rename at unwind: pattern
  /// vars are the enclosing scope's own ids (per-call-renamed when the
  /// enclosing clause was called), and the restore + one-event-per-catch
  /// make freshness unnecessary.
  ```
  - `rename_goal` gains the arm: rename the pattern and both goal vectors
    with the shared map (a clause call alpha-renames a `Catch` like
    anything else — enclosing-scope co-reference is exactly what the
    shared map preserves).
  - `goal_value` gains the arm: a `Catch` inside a clause viewed as *data*
    materializes as its call box — `catch(clause(patternValue, [goal
    values]), [body goal values])` (the documented handler-as-clause
    value shape, hand-constructed the way `goal_value`'s Define arm is;
    the `Goal::IfElse` precedent). It never *runs* from a value.

### 2. Parser: bare-head clause literals (`parser.rs`)

`err:: body end` must parse — it is the ADR-0016/stdlib.md catch-all
handler form (`catch(err:: ...)`), quoted in two decided docs but not
accepted by the front end. In `finish_ident`'s no-`(` path, check for
`::` before returning a plain `Ast::Ident` and produce a new variant:

```rust
/// `err:: body end` — a clause literal whose head is a bare variable
/// (the catch-all handler form; ADR-0016 — as the handler it supplies
/// `Goal::Catch`'s bare-variable pattern, item 3). The head is a variable
/// pattern, not a name: goal position is rejected at lowering (a bare
/// head has no (name, arity) store key — ADR-0022(e)); expression
/// position lowers to a headful clause with `head: Some(var)` (`_::`
/// lowers the head as a fresh unnamed var — the `_` placeholder
/// precedent).
VarClause(String, Vec<Spanned<Ast>>),
```

No ambiguity: `::` after a bare ident is currently a parse error, so this
only legalizes what the docs already show. Add parser tests (the form
parses; it formats back; `x = err:: ok() end` and `_:: ok() end` parse as
data; a goal-position `err:: ok() end` is rejected at lowering, item 3).

### 3. Lowering: catch recognition + headful clause values (`lower.rs`)

- **`catch` joins `lower_control_construct`'s recognition site** (goal
  position, head `catch`, exactly 2 items):
  - Item 0 is the handler — accepted only as `Ast::BoxClause` or the new
    `Ast::VarClause`. **Nothing pushes a scope**: the head expression and
    the handler body lower in the **current scope** (Pinned decisions
    "handler scope"). BoxClause folds its params into the head pattern box
    (`pattern = Term::Box { head: idents::id(name), items: lowered params
    }` — register the head name so the printer can render it); VarClause
    gives `pattern = Term::Var` (`_` → a fresh unnamed var). A headless
    handler (anonymous `Ast::ListClause`) is a `LowerError` — there is no
    head pattern to unify against (matching is unification on the thrown
    value, ADR-0016 §7; a param-list is not a pattern).
  - Item 1 must be an `Ast::List`; its elements lower via
    `lower_goal_item` in the **current scope** (they co-refer with
    surrounding goals). Produces `Goal::Catch { pattern, handler_body,
    body }` — one scope across handler head, handler body, catch body,
    and the enclosing goals.
  - Malformed forms (wrong arity, non-list body, headless handler) are a
    new `LowerError` variant (`CatchShape`-shaped — pick the exact shape;
    render like `ControlBlockShape` does).
- **Expression-position BoxClause keeps its head** (the latent gap):
  `Ast::BoxClause(head, params, body)` lowers to `lower_clause(params,
  body)` with `head: Some(...)` filled as above — clause values gain the
  documented named shape. Anonymous ListClause values stay `clause(params,
  goals)` (backward compatible — the collect/apply goal checks are IR-level
  and unaffected). Update any phase-② data-shape tests that assert a
  BoxClause value as `clause([params], [goals])` — the new shape is the
  language.md-documented one; list them in the hand-off. Goal-position
  named definitions (`Goal::Define`) fill `head: Some(box(name, params))`
  too — the store's clause, its materialized value, and `goal_value`'s
  Define arm then all agree on the documented named shape (today
  `goal_value` hand-constructs that shape while a materialized stored
  clause would render the anonymous one).
- **Goal-position VarClause is rejected**: a bare head has no (name, arity)
  store key → `LowerError` (test it).
- **HEAD_NAMES += `"catch"`, `"throw"`** — feeds the lowering collision
  check (a user clause may not define them) and seeds the printer. `catch`
  never dispatches (lowering rewrites its goal-position calls first), so no
  builtin arm: a splat-hoisted `@catch(h, [g])` hoists `catch(out, h, [g])`
  (the fresh `out` is prepended, ADR-0013) and throws `catch/3 does not
  exist` at run time — pin as acceptable (the `@apply(...)` → `apply/3`
  precedent: control constructs are not value-producing). `throw` *does*
  dispatch (item 6).
- Update `lower.rs`'s header phase table.

### 4. Machine: the handler choicepoint and one-at-a-time unwind (`machine.rs`)

- **`Resume::Catch { pattern: Term }`** — pushed by `step()`'s new
  `Goal::Catch` arm: splice `body` onto the deque front (the IfElse arm's
  splice, minus the witness), snapshot `goals` + `subst` (the catch-entry
  state) into a `ChoicePoint` carrying the pattern, continue. Doc comment
  pins:
  - **Catch-entry state**: the handler runs against the snapshot restored
    at unwind time — bindings the body made before the throw are discarded
    (ISO `catch/3`'s reading); the thrown value is the only channel that
    carries body-side bindings *into* the handler. The handler's pattern
    and handler-body variables are the enclosing scope's *live* ids — no
    fresh rename at unwind (Pinned decisions "handler scope").
  - **One event per catch**: the choicepoint is *consumed* by the unwind
    (popped when its handler is consulted) — a throw in goals after the
    catch is out of its dynamic scope; an outer generator re-running the
    body re-pushes a fresh Catch choicepoint. Together with the catch-
    entry restore this is what makes the missing rename sound: a second
    event always runs through a fresh catch execution whose entry subst
    has the pattern vars unbound again.
  - **Ordinary backtracking does not re-enter it**: when the body's
    solutions exhaust and the stack unwinds normally past the Catch CP,
    its backtrack arm restores and keeps popping (the catch contributes
    nothing further — it is not a generator).
- **`unwind_throw(&mut self, v: Value) -> ...`** — the single unwind path,
  called from both throw sites: `step()`'s Call arm (a builtin threw) and
  `backtrack()`'s resumed-generator throw (currently `Backtrack::Thrown`).
  Loop: pop the top choicepoint; restore its `goals` + `subst`;
  - `Resume::Catch { pattern }` → unify the pattern against `v` via
    `unify_term_value` (item 5) — directly, no renaming: the pattern's
    VarIds are the enclosing scope's live ids, so a successful unify's
    bindings are visible to the handler body *and* to the goals after the
    catch block:
    - unify succeeds → splice the handler body onto the deque front,
      return "caught" (the run loop continues; the goals after the catch
      sit behind on the restored deque — control resumes after the catch
      block, language.md);
    - unify fails → keep popping (bubble up — shape/arity mismatch is "no
      match", the unification reading);
  - anything else (`Resume::Builtin`, `Resume::IfElseGuard`) → keep
    popping. An IfElseGuard discarded by a throw means else never runs —
    a throw is abortive, not a failure (the transcript's entry 6 pins it).
  - Stack exhausted → root throw: return `Step::Thrown(v)` /
    `Backtrack::Thrown(v)` exactly as today (the REPL is the boundary —
    machine.rs's header already says so; item 8 wraps there).
  Restoration order note: each pop restores *before* consulting, so a
  caught throw leaves the machine in the matching catch's entry state —
  inner continuations between an unmatched inner catch and the matching
  outer one are discarded (the transcript's entry 3 pins `mid` never
  running) — and a non-caught throw leaves the outermost restored state;
  `ask` resets the rest. No `witness_seen` interaction (see Existing
  substrate).
- **`Goal::Catch` run-loop arm**: push the choicepoint (above), continue —
  deterministic at entry, no dispatch.
- **`backtrack()` gains the `Resume::Catch` arm**: restore, keep popping
  (the "ordinary backtracking" pin above). A caught throw never reaches
  this arm (the CP was popped during unwind).
- The stream contract is unchanged: `Step::Thrown` still ends the stream
  (yielded once) — but a throw caught *inside* the goal never surfaces,
  so multi-solution streams continue naturally.

### 5. Unification: `unify_term_value` (`unify.rs`)

The handler head is a *pattern* (live `Term` vars); the thrown payload is a
*Value*. The handler-scope pin (no fresh rename; enclosing-scope pattern
vars) makes this the same discipline `call_clause` already uses —
materialize the term side, `unify_values` — so the "missing mirror" is a
thin wrapper, not a structural walker:

```rust
/// Unify a pattern `Term` against a materialized `Value` (the catch
/// handler's head against a thrown payload). Materialize the pattern
/// against `subst` (bound vars resolve; unbound ones become trail-var
/// leaves — the same discipline as `call_clause`'s param unify) and hand
/// both sides to `unify_values`, which binds through the shared occurs
/// check. `None` (a map-shaped pattern whose key is non-ground) fails per
/// ADR-0004 — the same reading `unify2` takes. Thrown payloads may carry
/// trail vars; because there is no renaming, a pattern var and a same-id
/// payload var **alias** (variable identity is preserved across a throw —
/// Pinned decisions). Never stretch `value_to_term` here — it
/// `debug_assert`s id-less var leaves and is the Value→Term direction
/// this wrapper doesn't need.
pub(crate) fn unify_term_value(subst: &mut Subst, term: &Term, value: &Value) -> bool
```

Patterns are never clause-shaped (item 3 accepts only a box head or a
bare variable), so no `Term::Clause` arm is needed; a thrown clause
*value* unifies as the ordinary box it is. Tests: var binding in both
directions (pattern var ← ground payload; bound pattern term ← payload),
occurs check (`catch(bar(x):: ... end, [x = 1, throw(bar(x))])` must
bind, not loop), shape/arity mismatch fails (bubbles), nested boxes and
maps, a non-ground pattern key fails, and the identity pin: a catch-all
over a payload carrying a trail var aliases — `catch(err:: ... end,
[throw(what)])` with unbound `what` leaves `err` and `what` as one
variable (binding one binds the other).

### 6. The `throw/1` builtin (`builtins.rs`)

Dispatch arm `("throw", 1)` — a runtime builtin (the payload may be a
variable bound at run time, per ADR-0011 decision 6 "arbitrary value"):

- Deref + `materialize` the argument against `subst`:
  - `Some(v)` → `Flow::Throw(v)` — done. The value may be anything: a box
    (the `bar("error")` idiom — goal-shaped *data*, never dispatched), a
    string, an int, a standard error box, or a value carrying trail vars
    (pinned: legal; trail-var identity is preserved across the throw —
    item 5 / Pinned decisions).
  - `None` (a map-shaped payload with a non-ground key) → `Flow::Fail` —
    ADR-0004's dynamic rule (the value cannot be produced; the same reading
    `unify2` takes). A failing throw is odd but consistent; flag in the
    doc comment and the hand-off.
- An *unbound* variable argument materializes to a trail var and is thrown
  (pinned: legal — `catch(err:: ... end, [throw(what)])` with unbound
  `what` leaves `err` and `what` aliased as one variable; identity is
  preserved, no renaming — item 5 / Pinned decisions).

### 7. Boundary interactions — collect + catch (the phase-③ hand-off item)

No new machinery — `for_each_solution` already propagates throws as `Err`
*after* restoring checkpointed state, so:
- **Catch inside a collect body**: the handler CP is pushed inside the
  enumeration, pops inside it; `l = [x for catch(err:: x = 99 end,
  [throw("no")])]` collects `[99]` (transcript entry 8 — the handler
  body's `x` IS the comprehension's head slot, which is exactly the
  enclosing-scope handler pin at work; assert it).
- **Throw crossing the boundary outward**: the body's throw restores the
  enumeration's state, then unwinds *outside* the collect —
  `catch(bar(m):: log(m) end, [q(l)])` with a throwing collect body logs
  `1` (transcript entry 7). Both directions tested (item: Testing).
- A catch CP pushed *below* a checkpoint (enclosing the collect call)
  survives the restore intact — the unwind reaches it normally. Test the
  nesting: collect inside catch inside collect.

### 8. Standard error values + rendering (`builtins.rs`, `printer.rs`, `repl.rs`)

- **`db.error.does_not_exist`** — `does_not_exist(head, arity)` now
  constructs the standard box `db.error.does_not_exist(name, arity)`
  (`db.shape([string(), int()])`: the head name, the arity). Joining the
  enum is pre-authorized by ADR-0016 ("more join when concrete need
  appears"); add the glossary entry (item 10) and the `stdlib.md` case-list
  line. The message (below) preserves the phase-① amendment's pinned REPL
  text exactly: `<name>/<arity> does not exist`.
- **VALUE_HEAD_NAMES** += the engine-constructed/known case heads
  (`db.error.does_not_exist`; seed the remaining cases for rendering:
  `db.error.not_found`, `db.error.unhandled`, `db.error.wrapped`,
  `db.error.parse`) — the printer needs them to render error *values* (the
  type_mismatch precedent).
- **The native message table** (`printer.rs`) — the prototype stand-in for
  ADR-0016's per-case `db.error.message` goals (the engine-side dispatch
  the model describes; noted for the DB-wiring phase, where the goals could
  run for real):
  ```rust
  /// The human-facing message for a standard error value (ADR-0016: the
  /// message is computed, never stored — dispatch on the case entity).
  /// `None` for anything whose head is not a known case: non-standard
  /// thrown values render as data at the boundary. Prototype note: the
  /// per-case `db.error.message` *goals* run when the database wires in;
  /// this table is the native stand-in (ADR-0022(e) session-store fork).
  pub(crate) fn error_message(v: &Value, idents: &Idents) -> Option<String>
  ```
  Case messages (exact strings executor-finalizable under the constraints
  below; nested values render via `render_display`):
  - `type_mismatch(e, r)` → `type mismatch: expected <e>, received <r>`
    (the REPL's type-mismatch lines change deliberately — today's data
    rendering was pinned "until standard error rendering lands in ④").
  - `does_not_exist(n, a)` → `<n>/<a> does not exist` (unchanged text).
  - `not_found(v)` → `not found: <v>`.
  - `parse(span, expected)` → `parse error: expected <expected>` (the
    span slot is not rendered — diagnostics ride #43).
  - `wrapped(ctx, err)` → the *inner* error's message (ADR-0016 decision
    4 — display-level chain walking; recurse into `error_message(err)`),
    falling back to rendering `err` as data when it is not standard.
  - `unhandled(v)` → `v` standard → its message (the root wrap must not
    bury the real error); else the payload rendered bare — so
    `throw("boom")` prints `Error: boom` and the overflow string keeps
    today's text.
- **The root wrap** (`repl.rs`'s `evaluate`, the `Some(Err(v))` arm): the
  thrown value becomes `db.error.unhandled(v)` (ADR-0022(h) — "a throw
  reaching the root boundary becomes db.error.unhandled and the REPL
  prints it"), then renders via `error_message`, falling back to
  `render_display`. The wrap is a *boundary* concern (the kernel returns
  the raw payload — a future programmatic boundary, e.g. the ADR-0010 UI
  transport, does the same wrap). Emitted-log drain stays ahead of the
  Error line (logs from caught-throw bodies keep global evaluation order —
  free, as in phase ③).
- **Overflow stays a plain string throw** — no arithmetic case exists in
  the enum (ADR-0016's set is need-driven); the wrap renders it bare, so
  today's `integer overflow in *` text survives unchanged.
- Update the machine tests that assert throw *shapes*: the dispatch-miss
  tests' `thrown_string` helper expects `Value::str` — it now sees the
  `does_not_exist` box; assert via `error_message` (text unchanged) or the
  box head + slots, and say which in the hand-off. The REPL expected texts
  for type-mismatch lines change (transcript's error entries — including
  the phase-③ acceptance transcript's `Error:
  db.error.type_mismatch("goal", "box")` line, which becomes `Error: type
  mismatch: expected goal, received box`); list every touched test.

### 9. REPL (`repl.rs`) — verification beyond item 8

No structural change expected: `catch` is an ordinary goal (its solutions
and its caught-throw-free streams ride the existing `;` protocol); the
`::`-without-`end` heuristic already covers multi-line handlers. Add the
acceptance transcript as a `run_session` test. If anything else here needs
code, it is a bug in items 1–8 — fix there.

### 10. Docs (non-ADR, additive)

- `docs/glossary.mnt` — `db.error.does_not_exist` entry in the exact
  five-attr shape of its sibling cases (`db.doc`, `db.schema(db.error())`,
  `db.schema.extends(db.error())`, `db.shape([string(), int()])`);
  `cargo test`'s glossary validator is the gate.
- `docs/stdlib.md` § Errors — add the case to the list ("all cases to
  date"); one sentence in **Catching** noting the root boundary wraps in
  `db.error.unhandled` and standard errors render via their message goals
  (native stand-in during the prototype). Do not touch the #50 sentence.
- No language.md edit is scheduled — its catch/throw contracts are what
  this phase implements; the doc-pass items below ride the hand-off.

## Pinned decisions — do not re-litigate

All ADR-0022 / ADR-0016 / language.md unless noted:

- **Matching is unification on the thrown value** (ADR-0016 §7): exact
  head-pattern (`bar(m)::`) and bare-variable catch-all (`err::`); shape or
  arity mismatch = no match = bubble. **Enum-wide catch stays open (#50)** —
  nothing this phase.
- **Control resumes after the catch block** (language.md): the handler
  runs with the thrown bindings; goals following the catch run whether or
  not a throw happened (and once per handler solution when the handler has
  generators — entry 5 of the transcript).
- **Handler scope (v1 stance — the B1 reading)**: the handler's head
  pattern and body goals lower in the catch's *enclosing scope* (the
  IfElse-blocks precedent, not the clause-body precedent); the unwind
  performs **no fresh rename** — soundness: every unwind restores the
  catch-entry subst first, and one-event-per-catch means a second throw
  needs a fresh catch execution, so stale pattern bindings cannot survive
  into a second event. Pattern bindings are ordinary enclosing-scope
  variables: visible to the handler body, to the goals after the catch
  block, and to the REPL solution line (handler vars are named top-level
  vars). This is ISO catch/3's reading and the only reading under which
  stdlib.md's decided `result/2` sketch works (`out = fail(err)` must
  bind the caller's `out`). Placeholder exactly like ADR-0022(c)'s map
  unification stance: the next doc pass folds it into language.md §
  Dynamic Scope.
- **The handler runs in the catch-entry state**: the unwind restores the
  catch choicepoint's snapshot before unifying, so body-side bindings made
  before the throw are discarded (ISO catch/3's reading); the thrown value
  is the only channel that carries body-side bindings *into* the handler —
  and the handler's pattern bindings are the channel back out (previous
  pin).
- **One event per catch**: the handler CP is consumed at unwind — a second
  throw in the same body execution has no handler (bubbles); an outer
  generator re-running the body re-establishes a fresh one. Ordinary
  backtracking into an exhausted body does not re-enter the handler.
- **Handler failure fails the catch** — the v1 stance under open question
  #21 (receiver failure): the catch contributes zero solutions; goals after
  it do not run (transcript entry 4). The then-block sketch in language.md
  stays open; this pin is a placeholder exactly like ADR-0022(c)'s map
  unification stance.
- **Innermost-first** handler selection: DFS pops the nearest handler CP
  first (entry 3 of the transcript). Question #21's selection-order concern
  is thereby *pinned as innermost-first for v1* — the natural kernel
  reading; noted as a placeholder, not a resolution.
- **A throw is abortive, not a failure**: unwinding discards ordinary CPs
  and IfElseGuards alike — else blocks never run for a thrown-over try
  (entry 6); collect enumerations restore-then-propagate.
- **Throw carries any value** (ADR-0011 decision 6): boxes, strings, ints,
  standard errors, values with trail vars. `throw`'s payload materializing
  to `None` (non-ground map key) **fails the goal** (ADR-0004's dynamic
  rule — the chosen minimal behavior; flag in the hand-off).
- **Trail vars across a throw keep their identity**: no renaming, no
  copying — the payload's trail vars are ordinary subst slots, and a
  pattern var unifies with a same-id payload var by aliasing
  (`catch(err:: ... end, [throw(what)])` binds `err` and `what` as one
  variable; binding one later binds the other — Prolog's ball reading,
  item 5).
- **Standard rendering**: standard errors render via the native message
  table (the `db.error.message` stand-in); non-standard payloads render as
  data; everything at the root is wrapped in `db.error.unhandled` first.
  `does not exist` and the overflow text are unchanged; the
  type-mismatch lines change deliberately.
- **`db.error.does_not_exist` joins the enum** (`[string(), int()]`) —
  ADR-0016's need-based extension clause; glossary + stdlib.md updated;
  no ADR edit (the ADR text already authorizes it).
- **Headful clause values are the documented shapes** (language.md §
  Clause): anonymous → `clause(params, goals)` (unchanged), headful →
  `clause(head, goals)` (fixed this phase — previously the head was
  dropped, a latent inconsistency catch forced into the open).
- The phase-①/②/③ pins carry over unchanged: strict numerics, does-not-
  exist throw, generator resume contract (`Proceed` ⇔ a candidate just
  bound), witness-set scoping, `for_each_solution`'s checkpoint contract,
  builtin-head collision rejection at lowering.

## Testing

- `parser.rs`: `err:: body end` parses + formats; `x = err:: ok() end` and
  `_:: ok() end` parse as data; drift test still green (language.md's
  `bar(message)::` example unchanged).
- `lower.rs`:
  - `catch(bar(m):: body end, [g1, g2])` → `Goal::Catch` with pattern
    `box(bar, [m])`, handler body + catch body in the current scope (a
    shared var has one `VarId` across handler body, catch body, and the
    enclosing goal — the handler-scope pin).
  - Catch-all: `catch(err:: body end, [...])` → pattern `var(err)`.
  - Headless handler (`catch([x]:: ok() end, [...])`) → the new
    `LowerError`; wrong arity and non-list body likewise; goal-position
    VarClause → `LowerError`.
  - Headful expression clause: `x = bar(m):: ok() end` → `Term::Clause`
    with `head: Some`, params retained; anonymous stays `head: None`.
  - HEAD_NAMES: `catch(...):: ok() end` → `Error: catch/2 is a builtin`;
    same for `throw`.
  - `rename_goal`/`goal_value` arms: a clause body containing `Catch`
    alpha-renames whole; clause-as-data renders the catch call box.
  - Expression-position `catch(...)`/`throw(...)` stay inert boxes (the
    `try_then_else` precedent — recognition is goal-position-only).
- `unify.rs`: the `unify_term_value` matrix (see item 5), incl. the occurs
  check and the identity-preserved aliasing pin.
- `machine.rs`:
  - The transcript's semantic entries end-to-end with exact bindings:
    A/B/C ordering with `message = "error"`; catch-all binds the payload
    (`err = 42`); bubbling past an arity-mismatched inner handler to an
    outer matching one (and past a fully non-matching one) — assert the
    inner catch's trailing goals do NOT run (continuation discard) and
    the inner pattern stays unbound; handler failure kills the catch;
    handler backtracking (two solutions, order, post-catch goals re-run
    per solution, pattern bindings visible in each); throw over an IfElse
    guard (else suppressed, witness leftovers harmless — assert the outer
    goal still solves); `throw` with a computed payload (`throw(bar(x))`
    after `x = 5`).
  - The handler-scope discriminating tests: a handler body writes an
    enclosing var and a goal after the catch reads it (entry 6's shape);
    the stdlib `result/2` sketch's handler shape — `catch(error(err)::
    out = fail(err) end, [...])` — binds the enclosing `out`.
  - Handler re-run under an outer generator re-binds the same pattern
    vars cleanly (the no-rename soundness argument, exercised).
  - Catch inside collect; throw crossing the collect boundary outward;
    collect inside catch inside collect (CP-below-checkpoint nesting);
    the catch-inside-comprehension entry collects `[99]` (only possible
    under the enclosing-scope handler — assert it).
  - Uncaught throws: stream ends, raw payload returned (the wrap is the
    REPL's — assert the kernel returns `bar("error")`, not `unhandled`).
  - Re-run the existing throw tests: dispatch-miss shape assertions
    updated per item 8; overflow text asserted unchanged.
- `printer.rs`: `error_message` per case (exact strings), the
  `wrapped`/`unhandled` recursion, `None` for non-standard values; a
  headful clause value renders + round-trips (`clause(bar(m), [ok()])`).
- `builtins.rs`: `throw` happy path, `None`-payload Fail pin, unbound
  payload pin; `does_not_exist` builds the standard box.
- `repl.rs`: the acceptance transcript as literal input/output (the error
  lines as pinned — two unchanged, type-mismatch changed; the
  handler-scope binding lines as pinned — `message`/`err`/`a`/`b`/`m`/
  `k`/`x`/`e`/`r` appear on solution lines); multi-line handler through
  the continuation prompt; emitted logs drain before the solution/Error
  line (a caught throw yields a solution line, never an Error line).
- Existing tests stay green except the deliberate updates item 8 lists
  (run, don't assume — phase-③'s rule).

## Workflow

- Repo uses **jj, not git** — no VCS commands; leave changes in the
  working copy.
- Gates, in order: `cargo +nightly fmt` → `cargo build` → `cargo test`.
- Rust edition 2024; no new deps.

## Out of scope (later phases, unchanged)

⑤ `db.datom`/`db.query` wiring against `db.rs`'s checkout. Deferred with
owners: `provide`/`use` (ADR-0011 — the resume-at-use-site semantics are a
different machinery; the handler CP here does not generalize to it);
receiver-failure bubbling and the then-block sketch (#21 — the pins above
are placeholders); enum-wide catch via schema membership (#50); spans and
`db.error.parse` *raising* (diagnostics, #43 — only the message string
exists here); the `db.error.message` goals running for real (DB wiring —
the native table migrates then); real `try_and` concurrency,
`collect_while`/cancellation, production-order collection (ADR-0011 over
this kernel); floats and `//3`; multi-clause named predicates and
code-in-DB resolution (future ADR); the rest of the string vocabulary (#49).

## Hand-off report

When done, report: what landed (files + LOC), the acceptance transcript as
actually run, every unspecified behavior you had to choose (with the
choice), test counts, and anything that should feed the phase-⑤ plan. In
particular:

1. **Kernel deltas**: whether `Resume::Catch` + `unwind_throw` were enough
   (planned: yes — the splice/resume contracts, the generator discipline,
   and `for_each_solution` are untouched; confirm and say so), whether
   the two throw sites (builtin `Flow::Throw`, resumed-generator
   `Backtrack::Thrown`) routed through one unwind cleanly, and that
   no-rename-at-unwind held (no stale pattern binding across events — the
   restore + one-event argument, exercised by the re-run test).
2. **The unwind's interaction with the witness set**: planned — none
   (serials per-execution, never reused; leftover entries harmless,
   `ask`-cleared). Confirm against a test that throws over an IfElse and
   then backtracks in the enclosing goal.
3. **Message strings as landed**: the exact `error_message` outputs, and
   the full list of REPL expected-text changes (planned: type-mismatch
   lines only; `does not exist` + overflow unchanged).
4. **The headful-clause fallout**: every existing test that asserted the
   head-dropping BoxClause value shape (planned: few; list them), and
   whether the store/call path needed anything (planned: nothing — `head`
   is inert for dispatch).
5. **`db.error.does_not_exist`**: glossary entry validated, stdlib.md
   updated — flag both for the next doc pass along with the language.md
   additions this phase's pins imply (v1 handler-failure stance,
   innermost-first selection, the bare-head clause form, the headful value
   shapes, and the handler-scope stance — language.md § Dynamic Scope
   gains a handler-variable-scope paragraph). None are scheduled edits
   this phase; the next doc pass should fold them in. Note too that
   stdlib.md's `result/2` sketch is implementable as written under the
   handler-scope pin — say so for the lift-converter phase.
6. **Callable clause values / code-in-DB**: the native message table is
   the third prototype stand-in (after the ident table and the clause
   store) that migrates when the database wires in — say so explicitly so
   the DB-phase ADR's problem list records it.
