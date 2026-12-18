# ADR-0044: Effect handler machinery — searched handlers, receiver extent, base handlers, and the unmatched-use error

- **Status**: Accepted
- **Date**: 2026-11-14

## Context

Wave 2 begins: the `provide`/`use` handler machinery is the engine's largest missing piece (work plan T1.2–1.5). ADR-0011 fixed the semantics — effects only via `provide`/`use`, cooperative cancellation at effect boundaries, the fail/throw taxonomy, the `collect_while` contract — and ADR-0034 fixed the receiver rules — innermost-first selection, head-match commitment, the use-site splice, skip-self delegation, and schema-head family matching. But six contracts the implementation needs on day one are implied by those records without being pinned, and each has either a natural reading or a prototype precedent. Deciding them now, in one record, keeps T1.2 from silently choosing behavior in code — the ADR-0022 lesson, where placeholders became ratification work later.

Forces:

- **The splice is or isn't literal.** ADR-0034 decision 3 says a failing provide handler gives the `use` "zero solutions" — phrasing that only means something if handler bodies can have multiple solutions — and "runs as-if-spliced at the use site" demands an answer: does backtracking re-enter a committed handler?
- **Commitment must not become re-selection.** ADR-0034 rejected dispatch-by-body-success at the receiver level; an exhaustion-triggers-outward-search rule would reimport it through the back door.
- **The environment needs an owner.** ADR-0011 decision 1 says "the top level of a program provides the base handlers"; ADR-0018/0019 rely on entropy- and clock-backed base handlers and on `provide`-scoped deterministic replacements for tests. What the base handlers are, where they live, and how `log` — still a native stand-in (ADR-0022(g)) — joins the machinery are undecided.
- **Errors at the boundary.** An unmatched `use` bubbles to the root (#22, ADR-0011 decision 5), but the rendering is unnamed: `db.error.unhandled` (ADR-0016) is defined for throws.
- **The `collect_while` result.** ADR-0011 decision 7 says "the final state and the collection so far become the result", but its three-argument signature `collect_while(result, init_state, predicate)` has one output slot for two values — the shape was never given one. The ADR-0006 order rule already knows how to say this: outputs first, one slot each.

## Decision

### 1. Receiver bodies are searched — the splice is literal

The handler body runs at the resume point with the resume point's continuation, exactly as spliced: each solution of the committed handler body is one solution of the send (`use`) or one solution flowing into the catch's remainder, and backtracking re-enters the committed body for its next solution. ADR-0034's "zero solutions" and "backtracks from the catch-entry state" are this rule read at one solution; this record generalizes it.

- **Exhaustion is ordinary failure.** When the committed body's solutions run out, the send (or the catch's continuation) has no further solutions — consumed by ordinary control flow at the resume point. Selection never re-opens: an exhausted receiver does not fall through to enclosing receivers. Commitment (ADR-0034 decision 2) fixes _which_ body services the event, not how many solutions it yields; re-selection on exhaustion would be dispatch-by-body-success reimported through backtracking. A handler that wants the next receiver spells delegation — `use`ing the same predicate again, which skip-self makes serviceable at outer receivers — exactly as ADR-0034 decision 4 already requires.
- **`catch` adds no generality.** The thrown context is discarded (the ISO continuation reading, ADR-0034 decision 3); the handler body's solutions flow into the catch entry's continuation. The event is consumed once — when the handler body is exhausted, backtracking pops the receiver without re-delivery. (The prototype's existing rule — "the catch is not a generator" — becomes stated semantics.)
- **Bindings flow through the splice.** The handler head unifies with the sent value in the send site's environment, so a handler's bindings are visible to the continuation after the resume point — the output-slot idiom (`use(random(x))` binding `x`) is this rule, not a special case.

### 2. Receivers have the dynamic extent of their receiver form

A `provide` or `catch` registers its receiver for exactly the execution of its body — visible to sends occurring within it, invisible after it. Registration and deregistration follow the machine's frames: the receiver rides the receiver form's frame, so body completion, body failure, a throw past the form, backtracking past it, and cancellation teardown all deregister it. Two corollaries:

- **A handler running at a use site is inside the extent.** The use site is within the provide body's execution, so the spliced handler body — including its delegation re-`use` — still sees the receiver; skip-self (ADR-0034 rule 2) keeps it from servicing its own events.
- **No escape closes over a receiver.** There are no first-class continuations; backtracking is the only escape, and frames unwind with it. A receiver cannot leak to computation outside its body.

### 3. Base handlers are root-provided natives; user provides shadow innermost-first

The machine's root context registers the environment's base handlers — native receivers, not glossary clauses:

- `log/1` — renders one value display-style to the engine's output sink (the ADR-0022(g) stand-in's behavior, now delivered through the receiver chain);
- `random/1`, `random.in_range/2` — entropy-backed (ADR-0018);
- `uuid.now/1` — clock-backed (ADR-0019).

A user `provide` for any of these heads services sends innermost-first — the ordinary selection rule — so ADR-0018's deterministic-testing mechanism needs nothing new: a test scopes a seeded handler over its body and the base handler never sees the send. Whether `log(value)` reaches the channel as a front-end rewrite to `use(log(value))` or as a builtin that sends through it is the prototype's mechanic; the semantics are identical and programs cannot tell — a provided `log/1` intercepts either way, and the base handler is what remains when none does. One small contract pinned while naming the base handlers: **`random.in_range` over a range value with no members fails** — there is no member to draw, and absence is failure under the fail/throw split.

_(Since landed (T1.5): all four base handlers run on the prototype. The mechanic ruling generalized — each dispatches as a builtin that sends through the channel, `log`'s mechanic, so the bare call and `use(...)` reach the same handler, and the heads are reserved engine vocabulary so no user clause can split-brain an effect; a provide shadows it instead. Base-handler heads match **by name** through the session ident table — the `range/2` precedent — so sends from glossary-stored clauses (loader-minted v7 head ids) reach the natives too. The draw source is machine-internal: a splitmix64 PRNG seeded from fresh UUIDv7 random bits at construction (ADR-0018 decision 1's seeding-as-handler-concern; never checkpointed with execution state — ADR-0044 decision 6's no-rollback rule). One companion contract pinned with the implementation: **`random.in_range` over an infinite range throws `db.error.type_mismatch`** — no uniform draw exists over unbounded members; absence is failure, unboundedness is a domain error.)_

### 4. An unmatched `use` reaching the root renders `db.error.unhandled`

Symmetric with an unhandled throw (#22): the raw send is not converted mid-flight — it services no `catch` on the way out (catches serve throws, provides serve sends; the channels stay separate under the taxonomy), cancels sibling tasks as it bubbles, and the root boundary raises `db.error.unhandled` with slot 0 carrying the sent predicate value (ADR-0016's case, extended by this record). Rationale: converting at the point of exhaustion would need a conversion site inside programs and would let catch-all error boundaries silently swallow missing provides — ADR-0011's consequences keep "forgot the handler" loud. The REPL renders it through the standard error path; no new `db.error` case joins the enum.

### 5. `collect_while` takes four arguments — the final state is a named output

`collect_while(result, final_state, init_state, predicate)` — outputs first (`result`, `final_state`), then the inputs (`init_state` and the clause in tail position), per ADR-0006. The fall-through discipline is unchanged (ADR-0011 decision 7): each falling-through solution is appended and its final bindings carry as the next iteration's state; `collect.stop(final)` completes the collection, binds `final_state`, and the machinery cancels and joins remaining producers before returning. ADR-0011's three-argument spelling carried the final state invisibly; the refinement is made now, before implementation, so the signature never ships wrong. (Supersedes ADR-0011 decision 7's signature line; noted there.)

The producer clause takes exactly **three parameters `[state0, item, state]`** (pinned with the signature, before implementation): `state0` receives the accumulated state at each call, `item`'s final materialization is what a falling-through solution appends, and `state`'s final materialization carries as the next call's state — the received state and the next solution's bindings ADR-0011 names, given slots (the received state and the updated state are two slots because a received state is bound at call time and cannot carry a new one out through the same variable). Other parameter counts fail the predicate (the list.collect arity precedent). Two corollaries pinned with it:

- **Exhaustion completes.** A producer call that yields zero solutions ends the collection normally — `final_state` is the carried state (the `init_state` if nothing was ever produced). Stop is for early completion mid-stream; a finite producer without a stop call collects all its solutions. This is forced by the derived primitives: take-first-n over a producer shorter than n must terminate.
- **The interrupted call contributes nothing.** A `collect.stop` thrown from inside a producer call unwinds mid-body: that call never completes a solution, so its item is not appended — decision 1's literal splice applied to the escape. A counting wrapper therefore stops the call AFTER the n-th and names the n-th count as the final state (`try c > n then collect.stop(c0) else ok() end` over a `[c0, item, c]` counter); take-first-n appends n items and binds the final state n. _(Since named (T8.4, [ADR-0046](0046-streams-producer-convention.md)): take-first-n is the glossary clause `collect.take` — check-before-pull, so an infinite producer terminates after exactly n pulls with no interrupted call, and the final state binds the rest.)_
- **Multi-solution calls drive to quiescence.** Each call is enumerated fully — its solutions append in DFS order — before the next call runs with the carried state; production order is the order calls produce, call by call, solution by solution. A call that never exhausts and never stops is an infinite stream — the user's bound (stop or deadline) is the termination story, per ADR-0011. _(Since landed (T1.4): "DFS order" within a call is the kernel's branch-slotted order — each solution is captured with its producing task's branch path and assembled lexicographically, which coincides with DFS order — so production order survives the concurrent schedule. See ADR-0045 decision 4's landed note.)_

### 6. A collection is one solution; it re-collects under backtracking

`list.collect`, `map.collect`, and `collect_while` have exactly one solution per call (the comprehension precedent, ADR-0014: "re-collected under backtracking"). Backtracking past a collect re-runs the collection from its `init_state` — fresh state threading, fresh producer execution. Effects performed inside a producer body are not undone by the re-run (effects have no rollback — the ADR-0021 write-stand-in discipline generalized), so an effectful producer performs its effects again per iteration; producers that must not re-effect structure their bodies accordingly (ADR-0011's "clean up before the boundary" constraint applies per iteration).

### 7. Native effect stand-ins observe cancellation

`db.transact`/`db.retract` are semantically effects (ADR-0022(g)) even while they stay native pending the T4 command surface. A cancelled task performs no further transactions: the stand-ins check the cancel flag before committing, and on observing it they terminate the calling task's evaluation with no transaction, no solutions, and no error — cancellation is silent (ADR-0011 decision 3). This keeps decision 2's guarantee universal — "no further effects" includes DB writes — without front-running T4; the self-approval placeholder is untouched.

## Consequences

- **T1.2 has no residual semantic forks.** Selection (ADR-0034) plus splice/search, extent, base handlers, and boundary rendering (this record) pin the whole surface; the implementation is mechanics: receiver frames on choicepoint frames, the send path with skip-self dispatch, and the decided head forms (exact, catch-all variable, schema family).
- **Multi-solution handlers are expressive but binding.** A provide handler written as a generator makes the `use` a generator; handler bodies must be written reentrantly — state threads through clause arguments, never through session globals.
- **The log-ordering examples become fully decidable.** language.md's A,B,C,D orderings follow from rules 1–3 without residue; the provide and catch examples graduate from parse-only snapshots to executable drift tests when the machinery lands.
- **`db.error.unhandled` gains a second producer without a schema change** — slot 0 is `value()`, already general; boundary rendering dispatches on the case.
- **The stand-ins' cancel check is unobservable until tasks land** (T1.3) — it is written with 1.2 and exercised by 1.3, per the execution architecture of ADR-0045. _(Since exercised (T1.3): the flag, the send/stand-in checks, and the deadline mechanism are in the prototype; since T1.4 the flag is per-task and the deadline per-drive — see ADR-0045's landed notes.)_
- **`collect_while`'s join is drop-parked, not step-to-termination.** The prototype's pull model drives the producer call by call; at stop or cancellation the parked producer is dropped — never driven again, its remaining solutions never generated — so join-before-return holds trivially and take-first-n over an infinite pure producer terminates (ADR-0017 §5's advertised use). ADR-0045's rotation carries the same rule forward: cancelled tasks are dropped at cancellation, not stepped.
- Deferred, unchanged: error classes and stack traces (question #4's residue), the command/approval surface for real writes (T4), and stream vocabulary (#48 — decided at wave's end, 8.4).

## Amendment (2026-12-17, ADR-0231)

Decision 3's base-handler family gains an inward sibling: `env.unix/1` is a reserved-head, boundary-_sourced_ ambient read rather than a send-through builtin. It reads the render pass's seeded second directly — no receiver is consulted (a user `provide` cannot shadow it) and cancellation does not interact — while the outward family (`log`, `random`, `random.in_range`, `uuid.now`, `sound.*`, `ui.focus`/`ui.unfocus`, and the command heads) stays send-through. Handler deliveries block the ambient env in v1, so handler clauses cannot read it.
