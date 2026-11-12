# ADR-0034: Receiver heads — commitment, selection, and type-member matching

- **Status**: Accepted
- **Date**: 2026-11-11

## Context

ADR-0011 fixed the fail/throw taxonomy and throw-propagation-as-cancellation,
but two questions about the *receivers* — the `catch` and `provide` forms that
service `throw`/`use` events — were deliberately left open:

- **Handler-failure propagation (#21).** When a receiver clause *matches* but
  its body fails, does control bubble up to the next receiver (the body's
  failure read as a decline), or is it ordinary failure? Would a
  `then`-block design (analogous to the retired `try_then_else`) distinguish
  bubble-up failure from real failure? And in which order do nested receivers
  get consulted at all? ADR-0011 decision 5 explicitly deferred both the
  propagation rule and the selection order; the `provide` example in
  language.md carried an inline TODO (`check(input)` failing inside a
  handler).
- **Enum-wide catch (#50).** `catch` matches by unification (ADR-0011
  decision 5), which is case-exact for box values: a thrown standard error is
  a box whose head entity is the *case* (`db.error.type_mismatch`), so a head
  naming the enum itself (`db.error(err)`) cannot unify. ADR-0016 §7 left
  enum-wide error filtering waiting on this.

T1.2 (the `provide`/`use` handler machinery) needs both settled before it can
pin its resume contracts; the prototype's `catch` already implements a de
facto stance (innermost unwind, head-match commitment, handler failure as
ordinary failure) that a decision should ratify rather than silently bless.

Forces:

- **The two-signal taxonomy** (ADR-0011 decision 6): fail and throw, no more.
  A "decline" signal — bubble-up-on-handler-failure or a then/else form —
  would be a third signal in disguise, and the hard-keyword set is closed
  (ADR-0030).
- **Head patterns bind, not dispatch** (ADR-0031): selection among receivers
  must not become dispatch-by-body-success — that is the clause-dispatch
  reading the language rejected, reimported at the receiver level.
- **Snapshot determinism**: receiver selection reads must be pure functions
  of the task's snapshot (ADR-0011 decision 1), or concurrent solution
  computation could select different receivers for the same event.
- **Types are data**: schemas, cases, and their edges are ordinary datoms
  (ADR-0003, ADR-0016); a family test should read the same relation the type
  system reads, not invent a parallel one.

## Decision

### 1. Selection is by head match, innermost-first

A `use`/`throw` event consults receivers nearest-first: the innermost
enclosing receiver whose head matches services the event; a head that does
not match *declines*, and the search continues outward. Dynamic scope's
usual innermost-wins, and exactly the unwind order the prototype's
choicepoint stack already implements. With several nested receivers the
first head match wins — the outer ones are never consulted for that event.

### 2. A matching head commits the receiver

The head alone decides selection. Once a head matches, that receiver is
**committed**: it services exactly that one event, its body runs, and
*nothing about the body can push the event to another receiver*. One event,
one receiver — the machine's "one event per catch" consumption rule, now the
stated semantics. A running receiver is not its own receiver: a `use` inside
a `provide` handler consults receivers beyond its own `provide` (T1.2 must
implement handler bodies outside their own provide's extent, or the
equivalent skip-self dispatch), so delegation terminates.

### 3. Handler-body failure is ordinary failure — no bubble-up

A committed receiver's body is an ordinary body; its failure is ordinary
failure, consumed by control flow at the resume point:

- **`catch`**: the handler body is spliced at the catch entry (the ISO
  continuation reading — the thrown context's continuations are discarded),
  so a failing handler backtracks from the catch-entry state. The prototype
  already does exactly this; this ADR ratifies it.
- **`provide`**: the handler body runs as-if-spliced at the **use site**
  (that is what resume-at-use-site means), so a failing handler gives the
  `use` **zero solutions**, consumed by ordinary control flow at the use
  site; a throw from a provide handler unwinds from the use site, so
  receivers between the `use` and the `provide` can catch it.

This resolves the provide example's TODO: `check(input)` failing inside the
handler fails the handler body; the `use` of `foo` has zero solutions; the
`provide` body yields zero solutions; the enclosing conjunction prunes —
`log("C")` and `log("D")` do not run for that path. Failure is failure all
the way out; nothing is retried.

### 4. Decline is spelled, not implied

A handler that wants the *next* receiver says so with the signals that
exist: a catch handler **re-throws** (the consumed catch stays consumed; the
new throw unwinds outward from the catch entry); a provide handler
**delegates** by `use`ing the same predicate again in its handler body (rule
2's skip-self rule makes the outer receiver serviceable; it resumes at the
inner use). The **then-block design is rejected**: it would make failure a
decline signal in disguise or add a third one, and it would reopen the
notation surface ADR-0030 closed. The taxonomy stays two-signal.

### 5. Type-member matching for schema heads (#50)

A receiver head whose box-head ident names a **schema** — an entity carrying
the metaclass witness `db.schema(entity, db.schema())`, the same datom
ADR-0016 gives `db.error` — matches by **family membership** instead of
exact unification:

- The sent/thrown value must be a **box** whose head entity reaches the
  named schema through the schema graph: `db.schema` membership or
  `db.schema.extends` edges on the first step, extends edges only beyond
  that (membership is transitive through extends, database.md § Types) —
  cycle-safe. So `catch(db.error(err):: …)` catches every standard error
  case, and a sub-enum's cases are caught by the root enum's head.
- The head carries **at most one slot**, which unifies with the **whole**
  thrown value: `err` binds the error box, and the case split happens in the
  handler by ordinary box unification
  (`err = db.error.wrapped(ctx, cause)`). The slot is an ordinary
  unification position, so it can itself be a pattern — family filter at the
  head, exact shape-match in the slot, the two mechanisms composing. A
  zero-slot head (`db.error()`) is a pure filter; **two or more slots never
  match** — a schema is not a constructor, so there is no item-level reading
  (a degenerate form, documented as such).
- **Head matching tests provenance, not conformance.** Selection asks "is
  this a `db.error`", witnessed by the head entity's schema edges; it does
  not check the items against the case's `db.shape`. A shape-violating case
  box is still a family member — strict conformance is `type.check`'s
  question, spelled in the handler body. Making the head a full
  `type.check` would need the type-expression walker at the unwind path and
  would silently drop malformed errors past every family boundary — the
  wrong robustness trade for error handling.
- **The reads are snapshot-pure** — plain `db.schema`/`db.schema.extends`
  reads against the task's snapshot — so receiver selection stays
  snapshot-deterministic (ADR-0011 decision 1), and the family is **open**:
  a case (or a whole user enum) transacted at runtime is catchable the
  moment its edges land. User enums need nothing engine-side: declaring
  `db.schema(my_enum())` on the enum and case entities is the whole
  declaration.
- A box *literally headed by a schema entity* is not caught by that schema's
  head (a type is not a constructor); the catch-all — or exact `=` in the
  handler — covers it. The reserved `collect.stop` tag (ADR-0011 decision 7)
  is unaffected: not a schema member, still interceptable only by an exact
  head or the catch-all.
- The exception is **scoped to receiver heads** (`catch` and `provide`,
  symmetrically — both select foreign values): `=`, clause heads, and
  comprehension slots keep the exact patterns of the pattern grammar
  (ADR-0031 stands). #50's resolution is a receiver-selection rule, not a
  general pattern form.

## Consequences

- **Enum-wide error filtering works**: `catch(db.error(err):: …)` is the
  error-boundary spelling; exact-case and catch-all heads are unchanged, and
  the three head forms (schema, exact case, variable) compose in nested
  boundaries.
- **Commitment makes receiver semantics compositional.** A handler's body
  behaves like any body — its failure and its throws compose with
  backtracking, try-blocks, and outer receivers exactly as any other code's
  do. No "which receiver will my failure land on" reasoning; the answer is
  always "none — it's ordinary failure".
- **The prototype ratifies and extends.** `unwind_throw` now matches
  receiver heads through `receiver_head_matches` (exact unification for
  ordinary heads, the schema-graph walk for schema heads); the error enum's
  schema edges are core seeds (`Db::new()` transacts them alongside the
  ident seeds), so a bare session catches the whole enum. Loading the
  glossary re-points the non-reserved names (`db.error`, `db.type`) per
  ADR-0023(d) and the idempotence diff swaps the seed edges for the loaded
  ones — database-wins, with the walk reading whichever entity the session
  currently resolves.
- **T1.2's contract is pinned**: provide/use implements rules 1–4 (selection
  order, commitment, use-site splice, skip-self delegation) and matches its
  heads through the same receiver-head rule; the write stand-ins and
  `collect.stop` migration ride the same machinery unchanged.
- **Degenerate forms are silent by the pattern rule**: a ≥2-slot schema head
  matches nothing — pattern failure is failure (ADR-0031), not an error. A
  lint for it (and for heads naming nothing resolvable) is future diagnostic
  work, not semantics.
- **Handler-failure diagnostics stay deferred** with the rest of the
  error-taxonomy residue (question #4): the language cannot distinguish a
  handler's failure from any other failure, and should not need to.
