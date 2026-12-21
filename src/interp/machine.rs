//! The DFS solver kernel (ADR-0022(b)): a depth-first backtracking enumerator
//! with sequential conjunction, over an explicit choicepoint stack.
//!
//! State shape: `subst` is a persistent `im::HashMap` (O(1) snapshots for
//! choicepoints and for `!=`'s throwaway probe); each choicepoint records the
//! pending predicates, a subst snapshot, and a `Resume` that re-enters the
//! generator builtin with its private [`Cont`] on revisit. `range.to` /
//! `range.through` / `range` are the real resumable builtins (ADR-0017);
//! the test-only generators keep proving the snapshot/restore machinery
//! (no eager `Vec<Solution>` collection).
//!
//! Session store (ADR-0022(e) as amended): `clauses` maps `(name, arity)` to
//! the registered `Term::Clause` — one clause per (name, arity), a definition
//! replacing any prior one. Clause calls are *deterministic in position*:
//! rename, unify params, splice the body onto the pending-predicate deque — no
//! choicepoint at the call. Backtracking into a clause body needs zero kernel
//! changes: a generator inside the body records its choicepoint with the
//! pending predicates *as of the choice*, which already include the remaining
//! renamed body predicates and the caller's remaining predicates (they were spliced
//! onto the same deque), so DFS resumes inside the clause and re-enters the
//! caller naturally. The store is session state: it survives `ask` (like the
//! ident table) and is not rolled back by backtracking (like `log`'s
//! stdout).
//!
//! Behavior contract: first failure backtracks to the most recent choicepoint
//! (restoring subst + pending predicates); exhaustion of all choicepoints ends the
//! stream; a dispatch miss throws does-not-exist (ADR-0022(d) as amended
//! 2026-11-05); a throw unwinds one choicepoint at a time via
//! `unwind_throw` — the nearest `Resume::Catch` whose receiver head matches
//! the thrown value handles it (exact unification, or type-member matching
//! when the head names a schema — ADR-0034; restoring that catch's entry state and
//! splicing its handler body); an uncaught throw surfaces as `Step::Thrown`
//! and ends the stream — the root boundary (the REPL's `db.error.unhandled`
//! wrap) is the caller's job, ADR-0022(h).
//!
//! Phase ③ additions (all over the same kernel; the splice/resume contracts
//! and the generator discipline are untouched): `Predicate::IfElse` —
//! the try/then/else soft cut (ADR-0030(6) block syntax) — runs via a guard choicepoint plus a
//! machine-synthesized, owner-tagged [`Predicate::Witness`] marker: each IfElse
//! execution allocates its own serial and the guard reads only its own
//! serial on pop, so nested constructs cannot pollute each other's else
//! decision; [`Machine::for_each_solution`] enumerates an embedded predicate
//! to exhaustion against checkpointed state, which is what the collect
//! builtins (ADR-0014's collection mechanism) are built on.
//!
//! Phase ⑤ additions: the session database — the machine owns a `Db` plus
//! one live `Checkout` (the session basis, persisted across asks, ADR-0022(g)
//! as amended). `db.datom`/`db.query` read it through call-time row snapshots
//! (a transaction committed mid-enumeration never affects in-flight reads —
//! the reads are pure); `db.transact`/`db.retract` commit to it through the
//! channel — send-through builtins whose native base handler (the default
//! approver, ADR-0049) writes via `Db::transact` — effects, never
//! checkpointed by `for_each_solution` and never rolled back by backtracking.

use crate::db::{Checkout, Datom, Db, Op, TxError, TxId};
#[cfg(test)]
use crate::interp::builtins::BuiltinFn;
use crate::interp::builtins::{self, Cont, Flow};
use crate::interp::ir::{Predicate, Term};
use crate::interp::printer::Idents;
use crate::interp::unify::{
    Subst, deref_value, materialize, resolve_value, storable, unify_term_value, unify_values,
};
use crate::value::{Value, ValueData, VarId};
use std::collections::{HashMap, HashSet, VecDeque};

/// One enumeration step of the solution stream.
#[derive(Debug)]
pub enum Step {
    /// A solution was produced; the payload is delivered by
    /// `run_task`'s capture (branch-slotted into the sink), so the
    /// step result itself carries nothing.
    Solution,
    Fail,
    Thrown(Value),
    /// The running task was cancelled at an effect boundary (ADR-0011
    /// decision 2, ADR-0044 decision 7): silent termination — no solutions,
    /// no error, nothing services it. Drive loops end the stream; collectors
    /// complete with partial results.
    Cancelled,
    /// The serviced-send boundary (T1.4, ADR-0045 decision 2): the task
    /// parks and the scheduler may step other ready tasks before resuming
    /// it. Only [`Machine::run_task`] sees this; the drive loops never do.
    Yield,
    /// Backtracking reached a fork choicepoint: the task was parked below
    /// its forked child in the table (already captured — `backtrack` did
    /// it). The scheduler drives the child's chain first, DFS order.
    Parked,
}

/// One queued playback — the `sound.play` / `sound.schedule` effect's
/// out-of-band request (ADR-0174, ADR-0183). The machine records the target,
/// the play-time gain, and — for a tracked effect — the minted voice and the
/// absolute owner-clock frame it starts at. The worker drains the queue after
/// the batch and hands it to the host's audio seam. Nothing about a play is
/// scene state: it never enters the message log, so replay, catch-up, and
/// reconnect stay silent by construction.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSend {
    /// The sound entity (a 0-item box's tag — the shared-resource model).
    pub sound: uuid::Uuid,
    /// The play-time gain multiplier (already carrying the transport's stored
    /// gain when the refill export built it); the screen's volume/mute resolve
    /// at the host boundary, not here.
    pub gain: f64,
    /// The machine-minted voice — `None` for an untracked `sound.play` (start
    /// at arrival), `Some` for a scheduled play the owner's registry can stop.
    pub voice: Option<uuid::Uuid>,
    /// The absolute owner-clock frame the voice starts at — `None` means now.
    pub at: Option<i64>,
}

/// One solution: the named top-level variables, deref'd, in display
/// (first-occurrence) order. Still-unbound vars carry an id-less
/// `Value::var`, which renders `name = _`.
#[derive(Debug, Clone)]
pub struct Solution {
    pub bindings: Vec<(String, Value)>,
}

/// How to re-enter a suspended construct when its choicepoint is revisited.
#[derive(Clone)]
enum Resume {
    Builtin {
        head: String,
        args: Vec<Term>,
        cont: Cont,
    },
    /// the soft cut's guard (phase ③): pushed before the try block runs,
    /// popped only after everything above it is exhausted. If the owner's
    /// witness ran (its serial is in `witness_seen`), the try block produced
    /// at least one candidate → the IfElse contributes nothing more (fail
    /// outward; else is suppressed — even if the then block then failed for
    /// every candidate). Otherwise splice the else block. The owner serial is
    /// allocated per IfElse execution, so another construct's witnesses — a
    /// nested IfElse, an embedded enumeration — can never reach this
    /// decision: an inner IfElse that fails after its own try succeeded
    /// leaves the outer else to the OUTER witness, which never ran.
    IfElseGuard {
        else_predicates: Vec<Predicate>,
        owner: u32,
    },
    /// The dynamic-scope handler (phase ④): pushed by `step()`'s `Predicate::Catch`
    /// arm — a snapshot of the catch-entry state (predicates + subst) plus the
    /// receiver head to match against and the handler body to splice. Consumed at
    /// unwind (`unwind_throw` pops it when its handler is consulted — one
    /// event per catch); ordinary backtracking past an exhausted body
    /// restores and keeps popping (the catch is not a generator — it
    /// contributes nothing further). A discarded guard means else never runs
    /// for a thrown-over try: a throw is abortive, not a failure.
    Catch {
        pattern: Term,
        handler_body: Vec<Predicate>,
    },
    /// The provide receiver's extent marker (ADR-0044): pushed when a
    /// `Predicate::Provide` registers its receiver — the CP snapshot (pending
    /// predicates + subst + receiver stack as of the provide entry, taken
    /// BEFORE the registration) is the extent boundary. Popped by ordinary
    /// backtracking past an exhausted provide body (contributes nothing —
    /// the provide is not a generator) and discarded by unwind past it (a
    /// throw aborts the body): either pop restores the pre-registration
    /// receiver stack, deregistering the receiver. Forward completion is
    /// the [`Predicate::ProvideExit`] marker's job — the receiver stack is
    /// snapshot/restored, not truncated, so re-entry through backtracking
    /// re-carries the registration (a body generator's re-entry keeps its
    /// receiver visible).
    ProvideBody,
    /// The fork bookkeeping (T1.4, ADR-0045 decision 1): pushed on the
    /// FORKER's stack when a generator alternative forks a parked child
    /// task. The child carries the alternative; this CP records WHERE the
    /// fork sits in the forker's dynamic extent. Ordinary backtracking
    /// popping it parks the task directly below the child in the scheduler
    /// table, so the LIFO policy drives the child's whole chain before this
    /// task resumes popping (DFS order preserved). Throw-unwinding popping
    /// it CANCELS the child's subtree — the alternatives stacked above a
    /// matching catch die with the throw (ADR-0011 decision 5's "the throw
    /// aborts the whole computation below the matching catch", the DFS
    /// choicepoint-pop discard reading made structural).
    Fork { child: u64 },
}

/// A suspended alternative: the predicates still to prove, the subst as of the
/// choice, the generator re-entry, and the receiver-state snapshots (see the
/// field comments).
#[derive(Clone)]
pub(crate) struct ChoicePoint {
    predicates: VecDeque<Predicate>,
    subst: Subst,
    resume: Resume,
    /// The receiver stack as of the choice (persistent vector — the clone is
    /// O(1)). Restored on pop, so provide-receiver deregistration (ADR-0044
    /// decision 2's extent rule) rides every pop path and re-entry through
    /// backtracking re-carries the registrations that were live at the
    /// choice.
    receivers: im::Vector<Receiver>,
    /// The servicing exclusion as of the choice — restored on pop, so
    /// re-entering a handler body through backtracking keeps skipping self
    /// (delegation inside re-entered handler solutions still terminates).
    servicing: Vec<u64>,
    /// The grouped-commit token context as of the choice (ADR-0265).
    group_token: Option<Value>,
    group_frames: Vec<(u64, Option<Value>)>,
}

/// A registered provide receiver (ADR-0034/0044): the handler head pattern
/// and body, plus the registration serial — the servicing exclusion's
/// handle and the `HandlerExit` marker's payload. Native base handlers
/// (log, random, random.in_range, uuid.now — T1.5) are NOT frames:
/// the send path falls through to them after the stack walk misses, so user
/// provides shadow innermost-first and delegation reaches the native
/// handler (ADR-0044 decision 3) with no extent bookkeeping for
/// always-live context.
#[derive(Clone)]
pub(crate) struct Receiver {
    id: u64,
    pattern: Term,
    handler_body: Vec<Predicate>,
}

/// A parked task (T1.4, ADR-0045 decision 1): one solution-branch's suspended
/// execution state, held by the scheduler's table while another task runs.
/// Forked children are born "resuming" into their birth generator's re-entry
/// (the choicepoint stack clone carries the re-entry as its top CP), so the
/// first `step` backtracks straight into the generator — exactly the state a
/// DFS choicepoint snapshot would have restored, held in a table cell instead
/// of a stack frame.
#[derive(Clone)]
pub(crate) struct ParkedTask {
    id: u64,
    /// The branch path: the alternative index taken at every fork site along
    /// the path, in the order the sites were encountered. The SLOT KEY
    /// (ADR-0045 decision 4): solutions sort lexicographically by branch, and
    /// the lex order is exactly DFS order — the input-order contract for
    /// `list.collect`, the production order for `collect_while`.
    branch: Vec<u32>,
    /// Born-resuming and not yet past its birth generator's re-entry: the
    /// task's first fork re-forks its BIRTH site, so the child's branch
    /// INCREMENTS the last element instead of appending (the alternative
    /// index at the birth site is already the last element).
    virgin: bool,
    /// Parked at a send boundary, awaiting its detour's turn: excluded from
    /// other detours' ready snapshots and from the base-policy pick (its
    /// resumption belongs to its own detour — the sender runs last there).
    /// Cleared for fork births and fork-boundary parks; set by the Yield
    /// park.
    detoured: bool,
    predicates: VecDeque<Predicate>,
    choicepoints: Vec<ChoicePoint>,
    subst: Subst,
    resuming: bool,
    receivers: im::Vector<Receiver>,
    servicing: Vec<u64>,
    group_token: Option<Value>,
    group_frames: Vec<(u64, Option<Value>)>,
    cancel: bool,
    /// The task-lifetime read snapshot (ADR-0045 decision 6): a clone of the
    /// spawning task's view taken at fork. The task reads the database
    /// through it for its whole life, so a write committed by another task
    /// while this one is parked never becomes visible to it — the
    /// call-time-snapshot semantics made structural. Shared by `Arc` (ADR-0192):
    /// forks and captures clone the handle, never the checkout indexes.
    snapshot: std::sync::Arc<Checkout>,
    /// The drive whose enumeration consumes this task's solutions (forks
    /// inherit the innermost active drive at fork time).
    sink: u64,
}

/// One drive (T1.4): an enumeration being scheduled — the root query's
/// solution stream, or one collect family's producer drive. The drive owns a
/// sink (who collects the solutions), the interest terms whose bindings are
/// captured per solution, the inherited deadline, and the two abort channels:
/// a producer's unmatched throw (delivered to the drive's Rust frame, which
/// re-raises it gracefully — the DFS `Step::Thrown` path) and a cancellation
/// observed at a yield point (partial results, silent).
#[derive(Clone)]
struct Drive {
    sink: u64,
    /// The root query drive captures whole named solutions; collect drives
    /// capture their interest terms' resolved values.
    root: bool,
    interest: Vec<Term>,
    deadline: Option<std::time::Instant>,
    captured: Vec<(Vec<u32>, Sunk)>,
    thrown: Option<Value>,
    cancelled: bool,
}

/// One solution's capture, delivered to the drive's owner.
#[derive(Clone)]
enum Sunk {
    /// The named top-level bindings (root drive).
    Root(Solution),
    /// The interest terms, deep-resolved at capture time in the completing
    /// task's subst (`None` where materialization failed — the map-key
    /// filter; the owning builtin applies its own per-slot rules).
    Vars(Vec<Option<Value>>),
}

/// One open detour (ADR-0045 decision 2): a sender parked at an effect
/// boundary, plus the ready tasks that will step (in construction order)
/// before it resumes. The sender rides LAST in `pending` — running it last
/// IS the resumption.
#[derive(Clone)]
struct Detour {
    sink: u64,
    pending: VecDeque<u64>,
}

#[derive(Clone)]
pub struct Machine {
    pub(crate) subst: Subst,
    pub(crate) idents: Idents,
    // Execution state the collection machinery (builtins' `collect_while`)
    // checkpoints and drives directly — crate-visible for that seam, like
    // `subst`. These flat fields ARE the running task's execution state
    // (T1.4): the scheduler loads a parked task's state here to run it and
    // captures the fields back on park.
    pub(crate) predicates: VecDeque<Predicate>,
    pub(crate) choicepoints: Vec<ChoicePoint>,
    named: Vec<(String, VarId)>,
    /// The session database (phase ⑤, ADR-0022(g) as amended): the log plus
    /// one live `Checkout` — the session basis, booted through `Db::new()`'s
    /// core-ident seeding and persisted across REPL entries. This is the log's
    /// default checkout in `Db::transact`'s sense, and NOTHING checkpoints it:
    /// transactions are effects (ADR-0011's model) — backtracking never rolls
    /// a transaction back, and `for_each_solution`'s checkpointing (predicates/
    /// choicepoints/subst/resuming only) deliberately does not save or restore
    /// it. A `db.transact` inside a `collect` body or a clause body mutates
    /// per predicate order, observably. The datom READS are pure against a call-time
    /// snapshot (builtins materialize rows when the call executes — language.md's
    /// "a task holds a basis checkout as a fixed snapshot"); multi-basis
    /// (branches, as-of) is ADR-0008 territory, untouched.
    pub(crate) db: Db,
    pub(crate) checkout: Checkout,
    /// True once a step has begun: the next step must *backtrack* (not
    /// re-run the exhausted predicate deque, which would spuriously re-solve).
    /// Reset by `ask`.
    pub(crate) resuming: bool,
    // ---- running-task identity + task-scoped state (T1.4) ----
    /// The running task's id (table allocation order).
    task_id: u64,
    /// The running task's branch path — the slot key for its solutions.
    task_branch: Vec<u32>,
    /// The running task's virgin flag: born-resuming and not yet past its
    /// birth generator's re-entry (its first fork re-forks the birth site —
    /// the child's branch increments the last element rather than appending).
    task_virgin: bool,
    /// The running task's read snapshot (ADR-0045 decision 6): every
    /// database READ dispatches through this checkout, never the session
    /// writer. Shared by `Arc` (ADR-0192): forks/captures share the
    /// immutable snapshot handle; advanced (copy-on-write) to a fresh
    /// `Arc<Checkout>` of the session basis after the task's OWN write (a
    /// task sees the log as of its spawn plus its own writes — other tasks'
    /// writes stay invisible).
    pub(crate) view: std::sync::Arc<Checkout>,
    /// The running task's sink: the drive that consumes its solutions.
    task_sink: u64,
    /// The scheduler's table of parked tasks (T1.4). LIFO is the base
    /// policy (ADR-0045 decision 2: depth-first with switching) — the most
    /// recently forked alternative is the next branch DFS would have taken,
    /// so pure programs run in exactly the DFS order. The fork discipline
    /// (a forker parks below its child) keeps this true through control
    /// constructs as well.
    tasks: Vec<ParkedTask>,
    next_task: u64,
    /// Persistent fork registry (task id → parent id), surviving task death:
    /// cancellation walks it, so a dead intermediate task's descendants are
    /// still found (the table's own parent links would strand them).
    parents: std::collections::HashMap<u64, Option<u64>>,
    /// Open detours (ADR-0045 decision 2), stack-nested: each holds the
    /// ready tasks that step — in construction order — before its parked
    /// sender resumes (the sender rides last in `pending`). Only the innermost
    /// detour of the running drive is ever processed.
    detours: Vec<Detour>,
    /// The active drives (T1.4): the root query's stream, plus one per
    /// running collect family drive. Stack-nested — a collect drive runs
    /// inside its collector's `run_task`.
    drives: Vec<Drive>,
    next_sink: u64,
    /// The IfElse guard decisions, SHARED across tasks (T1.4): a guard
    /// choicepoint is cloned into every forked branch, but the else decision
    /// belongs to the IfElse EXECUTION, not to a branch — exactly one branch
    /// (the first to reach its clone on the way out) decides and records the
    /// owner serial here; every later pop of a clone contributes nothing.
    /// Shared witness_set + shared decisions + per-execution owner serials
    /// keep nested constructs from polluting each other (the same owner
    /// scoping as before — a nested IfElse allocates its own serial).
    guard_decided: std::collections::HashSet<u32>,
    /// The owner-tagged witness set (phase ③): the IfElse `step()` arm
    /// allocates a fresh serial per execution (`next_witness`) and splices
    /// `Predicate::Witness { owner }` after the try predicates; the Witness arm inserts
    /// the serial here. The guard consults **only its own serial** on pop —
    /// "did a candidate complete MY try conjunction" — so a nested IfElse's
    /// witnesses (a different serial) can never suppress an outer else when
    /// the inner construct itself failed. The witness runs at the try/then
    /// boundary — not at `Step::Solution` time — because a try whose then
    /// block always fails yields no solution yet must still suppress else
    /// (language.md's sharp edge). Serials are monotonic within a query and
    /// never reused; entries are consumed when their guard pops, and the set
    /// is cleared by `ask`. Not checkpointed by `for_each_solution` — owner
    /// scoping makes cross-construct pollution structurally impossible (see
    /// that fn's doc). T1.4: the set is MACHINE-GLOBAL, not per-task state —
    /// a try's candidates run in forked sibling branches, and the guard's
    /// decision (made by whichever branch reaches its guard clone first)
    /// must see every branch's candidates: a sibling that succeeded inserted
    /// its witness here before the deciding branch's clone-pop, else would
    /// wrongly run.
    witness_seen: std::collections::HashSet<u32>,
    /// Allocator for `witness_seen` owner serials. Reset by `ask` along with
    /// the set — choicepoints (guards included) do not survive an ask, so no
    /// serial can be live across the reset.
    next_witness: u32,
    /// `log/1` output pending drain. The machine buffers instead of writing
    /// straight to stdout so `run_session` can keep every byte going through
    /// one writer (tests capture it); the REPL drains at each yield point,
    /// which preserves ordering against solution lines.
    emitted: VecDeque<String>,
    /// Registered provide receivers, innermost at the end (T1.2,
    /// ADR-0034/0044). A persistent vector: choicepoints snapshot it O(1)
    /// and restore on pop, so extents ride the machine's frames — a
    /// receiver's registration is live exactly while its provide body
    /// executes (forward completion deregisters via the spliced
    /// [`Predicate::ProvideExit`] marker; backtrack/unwind restore the
    /// pre-registration snapshots; re-entry through body choicepoints
    /// restores the registration). NOT checkpointed per collection beyond
    /// the save/restore in `for_each_solution` — dynamic scope crosses
    /// embedded enumerations (a `use` inside a collect body must find outer
    /// receivers).
    pub(crate) receivers: im::Vector<Receiver>,
    /// Registration serial for receivers — monotonic within a machine,
    /// never reused (an id's exclusion can never outlive its receiver).
    next_receiver: u64,
    /// The servicing exclusion (ADR-0034 rule 2 — a running receiver is not
    /// its own receiver): ids of receivers whose handler bodies are
    /// currently executing, stacked by nested delegation. The send path
    /// skips every id here — read transitively, a delegation chain
    /// terminates among in-flight handlers and a committed receiver is
    /// never re-entered mid-service. A handler body's entry pushes its id;
    /// the spliced [`Predicate::HandlerExit`] marker pops it when the body
    /// completes; choicepoints snapshot the whole exclusion (restored on
    /// pop) so re-entered handler solutions skip self again.
    pub(crate) servicing: Vec<u64>,
    /// The active grouped-commit token (ADR-0265): set while a grouped
    /// command's send/commit extent is being serviced, inherited by nested
    /// command writes, and restored when the extent ends. `group_frames`
    /// pairs each explicit grouped provide-handler invocation with the
    /// previous token for the HandlerExit restore.
    pub(crate) group_token: Option<Value>,
    pub(crate) group_frames: Vec<(u64, Option<Value>)>,
    /// The running task's cancellation flag (T1.3, ADR-0011 decision 2 /
    /// ADR-0044 decision 7). Under the pull model the "running task" is the
    /// machine's inline execution state — producers park/restore around
    /// their driving (the `for_each_solution` save/restore discipline), and
    /// the flag rides those checkpoints, so a cancelled PRODUCER never
    /// cancels its COLLECTOR. The task table materializes in T1.4 (ADR-0045
    /// decision 1), and the flag moves into `Task` then. Set by the
    /// scheduler's deadline observation and read at every effect boundary:
    /// a send is not serviced for a cancelled task (it terminates there) —
    /// since T4.2 this covers the command sends too, so a cancelled task
    /// commits no transaction (decision 7).
    pub(crate) cancel: bool,
    /// The scheduled-cancellation deadline (ADR-0045 decision 7), armed at
    /// machine level and INHERITED by every drive at creation: the
    /// mechanism behind timeout races, with no language surface (the time
    /// family, question #40, owns `duration`). Observed per task at yield
    /// points — sends (the command vocabulary included, T4.2) and every
    /// task's solution boundary — by cancelling the losing task (silent,
    /// partial results where a collector is driving). Tests arm it through
    /// [`Machine::arm_deadline`].
    armed_deadline: Option<std::time::Instant>,
    /// The draw source behind the `random`/`random.in_range` base handlers
    /// (T1.5, ADR-0018): entropy-seeded at machine construction, advanced
    /// per draw. Handler-internal state — never checkpointed with execution
    /// state (a draw performed stays performed; ADR-0044 decision 6's
    /// no-rollback rule) and never exposed to programs (ADR-0018 decision
    /// 1 — no generator value, seeding/splitting are handler concerns).
    rng: Rng,
    /// The render pass's ambient seed (ADR-0231): `Some(seconds)` while the
    /// display driver is inside a render pass, so every `env.unix` read in
    /// the pass binds the same second. Outside a pass (`None`) a query
    /// snapshots the host clock once at entry instead — the per-ask default
    /// for REPL entries and test attrs.
    env_pass: Option<i64>,
    /// The running query's ambient `env.unix` seed: `Some(seconds)` when the
    /// environment is readable, `None` when the invocation context suppresses
    /// it (handler deliveries in v1 — ADR-0231). Reset per query entry.
    env_unix: Option<i64>,
    /// Whether the current entry context suppresses ambient env reads — the
    /// driver's handler-delivery boundary sets it so handler clauses cannot
    /// read the env in v1 (ADR-0231).
    env_blocked: bool,
    /// The display-state sends (ADR-0054 decision 6): `ui.focus(m)` /
    /// `ui.unfocus()` land here through `send`'s native fallthrough — the
    /// `log` mechanic — and the display driver drains the queue after each
    /// batch, translating morph refs into `SetFocus` messages on the frame
    /// sections it assembled (a morph with no rendered frame is a no-op, the
    /// ADR-0052 deleted-section precedent). Display state is not database
    /// state: no transaction, no approval flow.
    pub(crate) display_sends: Vec<Option<uuid::Uuid>>,
    /// The play sends (ADR-0174): `sound.play(snd)`/`sound.play(snd, gain)`
    /// land here through `send`'s native fallthrough — the `log` mechanic —
    /// and the worker drains the queue after the batch into the out-of-band
    /// audio fan-out. A play is an effect in time, never scene state: the
    /// queue is not the message log, so a joining window replays nothing
    /// audible.
    pub(crate) audio_sends: Vec<AudioSend>,
    /// The tracked stops (ADR-0183): `sound.stop(voice)` lands here, and the
    /// batch carries the voice ids so the owner cancels exactly those nodes —
    /// including a scheduled voice that has not started yet.
    pub(crate) audio_stops: Vec<uuid::Uuid>,
    /// The transport basis last shipped to the audio owner (ADR-0183):
    /// `(playing, rate, frames, start, looping)`. A transport command changes
    /// no play, so the batch boundary ships the basis on its own when it
    /// moved; the outer `Option` distinguishes "never compared" from "no
    /// transport to ship".
    #[cfg_attr(not(test), allow(dead_code))] // read by the wasm-gated batch boundary + tests
    pub(crate) audio_transport_sent: Option<Option<crate::wire::AudioTransport>>,
    /// The mix the host was last told about — `(volume, muted)` as drained
    /// (ADR-0174 decisions 7-8). A volume/mute command changes no play, so
    /// the batch boundary ships the pair on its own when it differs from this
    /// value; a play always carries it regardless, which keeps a new audio
    /// owner correct after a handoff without a second protocol.
    #[cfg_attr(not(test), allow(dead_code))] // read by the wasm-gated batch boundary + tests
    pub(crate) audio_mix_sent: Option<(f64, bool)>,
    /// Dynamically-registered builtins — test-only in phase 1 (the static
    /// table dispatches by match; a generator builtin needs registration).
    #[cfg(test)]
    registered: std::collections::HashMap<(String, usize), BuiltinFn>,
}

/// The entropy-backed draw source (ADR-0018): a splitmix64 PRNG seeded from
/// the random bits of two fresh UUIDv7 draws at construction (bytes 8..16
/// are pure rand_a/rand_b). Implementation detail of the base handlers —
/// programs observe only that draws are unpredictable, which is all
/// "entropy-backed" promises; a deterministic `provide`d handler is the
/// reproducibility mechanism (ADR-0018 decision 4), not a seed knob.
#[derive(Clone)]
struct Rng {
    state: u64,
}

impl Rng {
    fn from_entropy() -> Self {
        let mix = |u: uuid::Uuid| {
            u64::from_le_bytes(u.as_bytes()[8..16].try_into().expect("uuid is 16 bytes"))
        };
        let mut rng = Rng {
            state: mix(crate::ids::now_v7()) ^ mix(crate::ids::now_v7()),
        };
        if rng.state == 0 {
            // splitmix64's forbidden state (the addend maps it back to 0)
            rng.state = 0xA076_1D64_78BD_642F;
        }
        rng
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform f64 in [0, 1): the high 53 mantissa bits — every representable
    /// multiple of 2^-53 in range, none outside.
    fn next_unit_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// Uniform i64 in [min, max) by rejection sampling on 64-bit draws —
    /// unbiased across the full i64 span (the count is computed in u128,
    /// so `min = i64::MIN, max = i64::MAX` works).
    fn next_i64_in(&mut self, min: i64, max: i64) -> i64 {
        debug_assert!(
            min < max,
            "empty range is the caller's failure (ADR-0044 decision 3)"
        );
        let count = (max as i128 - min as i128) as u128;
        let zone = (u64::MAX as u128 / count) * count; // largest multiple of count ≤ u64::MAX
        loop {
            let x = self.next_u64() as u128;
            if x < zone {
                return (min as i128 + (x % count) as i128) as i64;
            }
        }
    }
}

/// Outcome of rewinding to the most recent choicepoint.
enum Backtrack {
    Resumed,
    Exhausted,
    Thrown(Value),
    /// Cancellation observed while re-entering a resumed generator
    /// (defensive: the drive loops check the flag before stepping, so this
    /// is unreachable today — kept total so a future yield point cannot
    /// silently resume a cancelled task).
    Cancelled,
    /// Backtracking reached a fork boundary (T1.4): the task was captured
    /// and parked below its forked child in the table — the scheduler drives
    /// the child's chain first (DFS hand-off). `step` maps this to
    /// `Step::Parked`; `run_task` returns without re-capturing.
    Parked,
}

impl Machine {
    /// Mint a voice — the machine's one identity source for playing instances
    /// ([ADR-0183](../../docs/adr/0183-the-playback-spine.md) decision 4): a
    /// fresh UUIDv7, the `uuid.now` box shape, never reused. The
    /// `sound.schedule` base handler and the refill export both call this, so
    /// a language-made play and a refill-made play share one discipline; plan
    /// itself never mints (it is pure, which is what keeps its dumps exact).
    pub(crate) fn mint_voice(&mut self) -> uuid::Uuid {
        crate::ids::now_v7()
    }

    /// A fresh machine: empty subst, builtin heads seeded into the session
    /// ident table (ADR-0022(e)), then the session database booted:
    /// every core ident registered by name (so `db.ident()`,
    /// `db.constraint.unique()`, `db.index.avet()` … render by name) and any
    /// `db.ident` datom already in the log synced into the table (phase ⑤
    /// rendered them; phase ⑥ — ADR-0023 — also lets them drive resolution).
    ///
    /// Known corner, accepted (ADR-0023(d)): the boot walk reads EAVT order
    /// (entity, then tx), so a name fork's boot-time winner is
    /// last-*by-entity-order*, which can differ from the in-session
    /// last-*writer* — a fork's winner may flip across a restart. Forks are
    /// an accepted consequence; the database layer does not enforce
    /// `db.ident` name uniqueness today.
    pub fn new() -> Self {
        let (db, checkout) = Self::boot_from_source(None);
        Self::assemble(db, checkout)
    }

    /// Open a durable session (ADR-0050): the frame log at `path` is the
    /// storage — loaded before the session starts, appended at every commit.
    /// Three regimes:
    ///
    /// * **Fresh log** — boot from source with the append handle attached
    ///   first, so the three boot transactions themselves land in the file
    ///   (the correctness-mode reload needs no source).
    /// * **Existing log, correctness mode** (`dev == false`, the default for
    ///   real sessions) — every frame, boot included, replays through the
    ///   ordinary write path with constraint verification (the free
    ///   integrity audit); the loaded program runs from the log alone, the
    ///   cold-start criterion.
    /// * **Existing log, dev mode** (`dev == true`) — boot frames are
    ///   skipped and boot runs from source instead: the
    ///   edit-glossary-and-keep-state development loop, lossless by
    ///   determinism (the `db.id` regime's source-stable entity ids and the
    ///   epoch-zero boot ids reproduce the same boot state, and the user
    ///   frames replay identically over it).
    pub fn open(path: &std::path::Path, dev: bool) -> Result<Self, String> {
        let (frames, log) = crate::storage::FrameLog::open(path).map_err(|e| e.to_string())?;
        Self::load(frames, log, &path.display().to_string(), dev)
    }

    /// The three regimes over arbitrary log bytes plus a sink — the
    /// substrate binding's constructor (ADR-0051 decision 2). `bytes` is
    /// the stored log image (empty = fresh); `sink` receives every later
    /// commit. The caller has already applied the crash posture to the
    /// substrate ([`crate::storage::parse_log`]'s `valid_len` is its
    /// instruction; replay through the ordinary write path re-attests it).
    pub fn open_bytes(
        bytes: &[u8],
        dev: bool,
        sink: impl crate::storage::LogSink + 'static,
        what: &str,
    ) -> Result<Self, String> {
        let frames = if bytes.is_empty() {
            // Fresh substrate: nothing to parse; the boot below records the
            // magic + the boot frames through the sink.
            Vec::new()
        } else {
            crate::storage::parse_log(bytes)
                .map_err(|e| match e {
                    crate::storage::ParseError::BadMagic => {
                        format!("log at {what}: not a mentaculus log (bad magic)")
                    }
                    crate::storage::ParseError::Corrupt { offset, detail } => {
                        format!("log at {what} corrupt at {offset}: {detail}")
                    }
                })?
                .frames
        };
        Self::load(frames, sink, what, dev)
    }

    /// Shared load: the three boot regimes over parsed frames plus the
    /// append sink — the file path and the substrate path, identically
    /// (the seam's point).
    fn load(
        frames: Vec<crate::storage::Frame>,
        sink: impl crate::storage::LogSink + 'static,
        what: &str,
        dev: bool,
    ) -> Result<Self, String> {
        if frames.is_empty() {
            let (db, checkout) = Self::boot_from_source(Some(Box::new(sink)));
            Ok(Self::assemble(db, checkout))
        } else if dev {
            let (mut db, mut checkout) = Self::boot_from_source(None);
            for frame in &frames {
                if !crate::db::is_boot_tx(&frame.tx) {
                    db.replay_transact(&mut checkout, frame.datoms.clone(), frame.tx)
                        .map_err(|e| format!("replay failed at {}: {e:?}", what))?;
                }
            }
            db.attach_sink(sink);
            Ok(Self::assemble(db, checkout))
        } else {
            let mut db = Db::replay_frames(&frames)
                .map_err(|e| format!("replay failed at {}: {e:?}", what))?;
            db.attach_sink(sink);
            let checkout = db.checkout();
            Ok(Self::assemble(db, checkout))
        }
    }

    /// Sync committed `db.ident` datoms into the ident table — the post-load
    /// walk the REPL's `:load` runs (ADR-0023(a)'s third sync point): loaded
    /// names resolve and render by name. No-op-cost on a fresh boot (the
    /// walk just ran); cheap otherwise.
    pub fn sync_ident_datoms(&mut self) {
        let ident_datoms: Vec<Datom> = self
            .checkout
            .datoms(None, Some(crate::idents::DB_IDENT), None)
            .collect();
        for d in ident_datoms {
            if let Ok(name) = d.value.resolve_string() {
                self.idents.register_entity(d.entity, name);
            }
        }
    }

    /// The boot-from-source path: `Db::new()`'s two epoch-zero seed
    /// transactions (Boot 1 — the core ident seeds; Boot 2 — the core
    /// schema graph) plus the message-table seed load (Boot 3). `sink`
    /// attaches before the seeds when the session is durable on a fresh
    /// log, so the boot frames themselves are recorded.
    fn boot_from_source(sink: Option<Box<dyn crate::storage::LogSink>>) -> (Db, Checkout) {
        let mut db = match sink {
            Some(log) => Db::new_durable(log),
            None => Db::new(),
        };
        let mut checkout = db.checkout();
        // The message-table seeds (ADR-0048's message-table migration): the
        // `db.error.*` case entries' `db.error.message` clause items, loaded
        // at every boot — the boundary renderer's bare-session parity (the
        // third ADR-0022(g) stand-in retired; the per-case knowledge lives
        // in the clauses, identical to the real glossary's items — the drift
        // test pins value equality). Boot transaction 3 (ADR-0050 decision
        // 4): the epoch-zero id makes the seed stable across boots, which is
        // what dev-mode playback (decision 6) replays against
        // deterministically.
        crate::glossary::load_glossary_into(
            &mut db,
            &mut checkout,
            crate::interp::printer::MESSAGE_CLAUSES_SOURCE,
            None,
            crate::db::TxStamp::Boot(3),
        )
        .expect("message-clause seed load failed");
        (db, checkout)
    }

    /// The shared assembly: the ident table's seeded registrations, the
    /// machine state over the given (db, checkout), the committed
    /// `db.ident` datom walk, and the test builtins. Every constructor
    /// lands here — `new`'s in-memory boot and `open`'s three durable
    /// regimes alike — so the ident sync (ADR-0023(a)) covers replayed
    /// frames the same way it covers live commits.
    fn assemble(db: Db, checkout: Checkout) -> Self {
        let mut idents = Idents::new();
        for name in builtins::HEAD_NAMES {
            idents.register(name);
        }
        for name in builtins::VALUE_HEAD_NAMES {
            idents.register(name);
        }
        for (name, _) in crate::idents::ALL {
            idents.register(name);
        }
        let view = std::sync::Arc::new(checkout.clone());
        let mut machine = Self {
            subst: Subst::default(),
            idents,
            predicates: VecDeque::new(),
            choicepoints: Vec::new(),
            named: Vec::new(),
            db,
            checkout,
            resuming: false,
            task_id: 0,
            task_branch: Vec::new(),
            task_virgin: true,
            view,
            task_sink: 0,
            tasks: Vec::new(),
            next_task: 1,
            parents: std::collections::HashMap::from([(0, None)]),
            detours: Vec::new(),
            drives: Vec::new(),
            next_sink: 0,
            guard_decided: std::collections::HashSet::new(),
            witness_seen: std::collections::HashSet::new(),
            next_witness: 0,
            emitted: VecDeque::new(),
            receivers: im::Vector::new(),
            next_receiver: 0,
            servicing: Vec::new(),
            group_token: None,
            group_frames: Vec::new(),
            cancel: false,
            armed_deadline: None,
            display_sends: Vec::new(),
            audio_sends: Vec::new(),
            audio_stops: Vec::new(),
            audio_transport_sent: None,
            audio_mix_sent: None,
            rng: Rng::from_entropy(),
            env_pass: None,
            env_unix: None,
            env_blocked: false,
            #[cfg(test)]
            registered: std::collections::HashMap::new(),
        };
        // Sync committed `db.ident` datoms into both maps (one walk of the
        // planned lookup's attr shape): the database's db.ident record wins
        // over any lowering-registered literal name (renames are metadata
        // edits); non-string values skip silently, everything else is
        // authoritative (ADR-0023(a)). The same walk re-runs after every
        // glossary load ([`Self::sync_ident_datoms`]).
        machine.sync_ident_datoms();
        #[cfg(test)]
        machine.register_builtin("__test.gen", 1, builtins::test_gen);
        #[cfg(test)]
        machine.register_builtin("__test.gen3", 1, builtins::test_gen3);
        machine
    }

    /// Apply one transaction against the session basis (phase ⑤, the write
    /// stand-ins' engine side): build the batch's `Datom`s with the given op,
    /// split-borrow `db`/`checkout` into `Db::transact` (ground check, fresh
    /// UUIDv7 tx, command datom, constraint checks, apply-or-nothing), with
    /// `cmd_id = uuid::Uuid::now_v7()` — the stand-in's self-approval (the
    /// flow is decided — ADR-0049: commands are channel sends whose servicing
    /// handler approves by performing the transaction, the command a value
    /// recorded in the transaction's `db.tx.command` attr; this stand-in
    /// migrates onto that flow with the real command surface, T4.2).
    ///
    /// On success, sync idents — both directions (ADR-0023(a)/(d)): every
    /// `Op::Assert` triple whose attr is `db.ident` registers
    /// `(entity → name)` into both maps of the session ident table, and
    /// every `Op::Retract` ident triple drops the mapping — only while the
    /// two maps still map to each other (`retract_entity`'s mutual guard),
    /// so a stale retract cannot undo a later re-point. Asserts are
    /// last-writer-wins per name (renames are metadata edits; the database
    /// layer does not enforce `db.ident` name uniqueness today). Value must
    /// be a string; non-string values skip silently — the table projects
    /// only genuine `db.ident` records. Reserved names render but never
    /// drive resolution (ADR-0023(c), guarded in `register_entity`).
    /// The human-facing message for a standard error value (ADR-0016:
    /// computed, never stored — the case entity's `db.error.message` clause
    /// attr, the interface-method pattern made literal). The engine keeps
    /// only this generic invocation: read the attr, run the clause with the
    /// error box, assert exactly one solution carrying a string. `None` for
    /// anything else — a case with no message attr (never, for the standard
    /// seven: the boot seeds carry them) and non-standard values alike —
    /// callers render as data at the boundary. The cause-chain walk lives in
    /// the clauses (wrapped/unhandled read the inner error's attr and apply
    /// it), so no per-case knowledge stays in Rust (ADR-0048).
    pub(crate) fn standard_error_message(&mut self, v: &Value) -> Option<String> {
        let (id, _) = v.resolve_box().ok()?;
        let clauses = self
            .checkout
            .attr_values(id, crate::idents::DB_ERROR_MESSAGE);
        let clause = clauses.first()?;
        let msg_id = crate::value::VarId::scoped(0);
        let args = Value::list(vec![
            Value::var_trail("msg".to_string(), msg_id.clone()),
            v.clone(),
        ]);
        let predicates = Predicate::Call {
            head: "apply".to_string(),
            args: vec![
                builtins::value_to_term(&args).ok()?,
                builtins::value_to_term(clause).ok()?,
            ],
        };
        let mut sols = self.ask(predicates, vec![("msg".to_string(), msg_id)]);
        let steps: Vec<_> = sols.by_ref().collect();
        if steps.len() != 1 {
            return None;
        }
        let b = steps[0].as_ref().ok()?;
        let found = b.bindings.iter().find(|(n, _)| n == "msg")?;
        match &*found.1.0 {
            ValueData::String(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// Validate a group token value: a ground 0-item box (a uuid value
    /// minted by `uuid.now`, ADR-0265 decision 1).
    fn validate_group_token(&mut self, v: &Value) -> Result<Value, Value> {
        let d = deref_value(&self.subst, v);
        let g = resolve_value(&self.subst, &d);
        if !storable(&g) {
            return Err(builtins::type_mismatch("ground", "var"));
        }
        match &*g.0 {
            ValueData::Box { items, .. } if items.is_empty() => Ok(g),
            _ => Err(builtins::type_mismatch("uuid value", g.type_name())),
        }
    }

    /// Extract an explicit group token from a grouped `db.command.commit/4`
    /// send box, if present.
    fn sent_group_token(&mut self, sent: &Value) -> Result<Option<Value>, Value> {
        let d = deref_value(&self.subst, sent);
        let (head, items) = match &*d.0 {
            ValueData::Box { id, items } => (*id, items.clone()),
            _ => return Ok(None),
        };
        if self.idents.name(&head) == Some("db.command.commit") && items.len() == 4 {
            self.validate_group_token(&items[3]).map(Some)
        } else {
            Ok(None)
        }
    }

    pub(crate) fn transact(
        &mut self,
        triples: Vec<(Op, uuid::Uuid, uuid::Uuid, Value)>,
        command: Value,
    ) -> Result<TxId, TxError> {
        self.transact_grouped(triples, command, None)
    }

    /// Commit one transaction with optional group-token metadata (ADR-0265).
    pub(crate) fn transact_grouped(
        &mut self,
        triples: Vec<(Op, uuid::Uuid, uuid::Uuid, Value)>,
        command: Value,
        group: Option<Value>,
    ) -> Result<TxId, TxError> {
        // Per-triple ops: a definition's transaction asserts the new clause
        // and carries the retracts of the arity family it replaces (the
        // ADR-0009 carry-the-retract discipline — one transaction, mixed ops).
        let mut assert_idents: Vec<(uuid::Uuid, String)> = Vec::new();
        let mut retract_idents: Vec<(uuid::Uuid, String)> = Vec::new();
        for (op, entity, attribute, value) in &triples {
            if *attribute == crate::idents::DB_IDENT {
                if let Ok(s) = value.resolve_string() {
                    match op {
                        Op::Assert => assert_idents.push((*entity, s.to_string())),
                        Op::Retract => retract_idents.push((*entity, s.to_string())),
                    }
                }
            }
        }
        let datoms: Vec<Datom> = triples
            .into_iter()
            .map(|(op, entity, attribute, value)| Datom {
                entity,
                attribute,
                op,
                value,
                // overwritten by transact's tx stamping; kept for construction
                tx: uuid::Uuid::nil(),
            })
            .collect();
        // The boundary-internal write path (ADR-0049 decision 5): the
        // environment acting as operator — defines, `:load`, test setup —
        // transacts directly with its subject as the command value (a
        // definition stamps its clause value), not channel-mediated. The
        // in-language write path (the base command handler) passes the
        // submitted batch instead. Both stamp, so the record is universal.
        let result = self
            .db
            .transact_grouped(&mut self.checkout, Some(command), group, datoms);
        if result.is_ok() {
            crate::perf::count::write();
            for (id, name) in assert_idents {
                self.idents.register_entity(id, &name);
            }
            for (id, name) in retract_idents {
                self.idents.retract_entity(id, &name);
            }
            // The writing task's read snapshot advances to the fresh basis
            // (ADR-0045 decision 6): a task sees the log as of its spawn
            // plus its own writes — its own post-write reads observe them
            // (the call-time-snapshot behavior), while tasks parked before
            // the write keep their spawn snapshot and never see it. Forks
            // made after the write inherit the advanced view.
            self.view = std::sync::Arc::new(self.checkout.clone());
        }
        result
    }

    /// Register a builtin under `(head, arity)` (test-only in phase 1).
    #[cfg(test)]
    pub fn register_builtin(&mut self, head: &str, arity: usize, f: BuiltinFn) {
        self.registered.insert((head.to_string(), arity), f);
    }

    /// The definition transaction (ADR-0048, stage 3 — defines transact; the
    /// session store retired): one boundary-internal command (ADR-0049
    /// decision 5, the clause value its stamp) asserting the
    /// clause value on the `predicate()` attr and carrying the retracts of
    /// the arity family it replaces — **define replaces the arity family**,
    /// the store's replace semantics being what survived unification. An
    /// unrecorded head gains its `db.ident` record (create-by-writing
    /// formalized — the name resolves to its v5 derivation, ADR-0023(b), and
    /// the record names that same id), as do any missing dotted prefixes
    /// (bare namespace nodes; ADR-0047's existence constraint satisfied
    /// batch-locally in the same transaction). A value identical to an
    /// existing arity-matching clause is left untouched — a re-assert would
    /// double-match `db.datom`, and a same-value retract + re-assert in one
    /// transaction ends retracted (TEAV orders Assert before Retract;
    /// ADR-0025's load-diff rule). The transaction is an effect: never
    /// rolled back by backtracking, binds no variables (the clause carries
    /// its own scope; calls alpha-rename it fresh). TxErrors surface as
    /// standard throw values — the caller unwinds them, catchable like any
    /// builtin throw. The ADR-0023(e) staleness edge closes by construction:
    /// the definition lowers at define time and re-lowers on re-definition
    /// and re-load; a rename (re-point) flows through re-definition only —
    /// no clause-rewrite machinery.
    fn define_transact(&mut self, name: &str, clause: &Term) -> Result<(), Value> {
        let Term::Clause {
            params,
            body: clause_body,
            capture_slots: clause_capture_slots,
            captures: clause_captures,
            ..
        } = clause
        else {
            // Unreachable via lowering (the run arm debug-asserts the same
            // invariant); release skips the definition rather than panicking.
            debug_assert!(false, "Define carries a non-clause term");
            return Ok(());
        };
        let arity = params.len();
        // Store the HEADLESS form — `clause(params, predicates, capture-pairs)`,
        // the loader's definition serialization (language.md § Glossary entry
        // format). The lowered term carries its head (the name box) for
        // display; the stored form's params list is the arity carrier, and
        // stored_clause_body reconstructs from exactly this shape.
        let headless = Term::Clause {
            head: None,
            params: params.clone(),
            body: clause_body.clone(),
            capture_slots: clause_capture_slots.clone(),
            captures: clause_captures.clone(),
        };
        let Some(value) = materialize(&self.subst, &headless) else {
            // The serialization exceeded the stored form's grammar — the one
            // real case is a map pattern with a bindable key (materialize's
            // ADR-0004 insertion rule; ADR-0025's "no brace maps as terms
            // yet" stored-form limit, now shared by the define path). Reject
            // the definition loudly — the groundness throw, the write
            // stand-ins' precedent: a transaction never contains an unbound
            // var, and a non-ground map key is exactly that (the silent-skip
            // alternative would strand the name with no clauses).
            return Err(builtins::type_mismatch("ground", "var"));
        };
        let entity = self
            .idents
            .resolve(name)
            .unwrap_or_else(|| crate::idents::id(name));
        let mut triples: Vec<(Op, uuid::Uuid, uuid::Uuid, Value)> = Vec::new();
        if self.idents.resolve(name).is_none() {
            triples.push((
                Op::Assert,
                entity,
                crate::idents::DB_IDENT,
                Value::string(name.to_string()),
            ));
        }
        let mut stem = name;
        while let Some(dot) = stem.rfind('.') {
            stem = &stem[..dot];
            let stem_id = self
                .idents
                .resolve(stem)
                .unwrap_or_else(|| crate::idents::id(stem));
            if self.idents.resolve(stem).is_none() {
                triples.push((
                    Op::Assert,
                    stem_id,
                    crate::idents::DB_IDENT,
                    Value::string(stem.to_string()),
                ));
            }
            let namespace_box = Value::box_(crate::idents::DB_NAMESPACE, Vec::new());
            let already_node = self
                .view
                .attr_values(stem_id, crate::idents::DB_SCHEMA)
                .iter()
                .any(|v| v == &namespace_box);
            if !already_node {
                triples.push((Op::Assert, stem_id, crate::idents::DB_SCHEMA, namespace_box));
            }
        }
        let predicate_attr = crate::idents::PREDICATE;
        let mut identical = false;
        for existing in self.view.attr_values(entity, predicate_attr) {
            if builtins::stored_clause_arity(&existing) == Some(arity) {
                if existing == value {
                    identical = true;
                } else {
                    triples.push((Op::Retract, entity, predicate_attr, existing));
                }
            }
        }
        if !identical {
            triples.push((Op::Assert, entity, predicate_attr, value.clone()));
        }
        // The definition's command is its subject — the clause value (the
        // boundary-internal write path, ADR-0049 decisions 3/5: the intent
        // is expressed by the act of defining; the record stays universal).
        // An identical re-definition stamps the clause it re-affirmed.
        self.transact(triples, value)
            .map(|_| ())
            .map_err(|e| match e {
                TxError::NonGroundValue { .. } => builtins::type_mismatch("ground", "var"),
                TxError::ConstraintViolation {
                    entity,
                    attribute,
                    constraint,
                } => builtins::constraint_violation(
                    entity,
                    attribute,
                    builtins::constraint_ident(constraint),
                ),
                TxError::Storage(detail) => builtins::storage_error(detail),
            })
    }

    pub(crate) fn emit(&mut self, line: String) {
        self.emitted.push_back(line);
    }

    /// Drain `log` output emitted outside any query (the display driver's
    /// containment diagnostics), in order.
    #[cfg_attr(not(test), allow(dead_code))] // the driver tests' introspection seam
    pub(crate) fn drain_emitted(&mut self) -> Vec<String> {
        self.emitted.drain(..).collect()
    }

    /// The ambient render-pass seed (ADR-0231): the driver installs the
    /// pass's host-clock second once at pass start and clears it after;
    /// `env.unix` reads it through each invocation's query entry.
    pub(crate) fn set_env_pass(&mut self, seed: Option<i64>) {
        self.env_pass = seed;
    }

    /// The running query's ambient `env.unix` seed (ADR-0231), if the
    /// invocation context allows the read.
    pub(crate) fn ambient_unix(&self) -> Option<i64> {
        self.env_unix
    }

    /// Suppress (or restore) ambient env reads for the next query entries —
    /// the handler-delivery boundary's context switch (ADR-0231: handler
    /// clauses cannot read the env in v1). Returns the previous flag.
    pub(crate) fn set_env_blocked(&mut self, blocked: bool) -> bool {
        let prev = self.env_blocked;
        self.env_blocked = blocked;
        prev
    }

    /// Begin enumerating solutions of `predicate`, reporting `named` variables
    /// (display order) per solution. Resets the per-entry state: subst,
    /// pending predicates, choicepoints, `log` output, named variables — top-level
    /// entries are independent. The *session* state persists across asks: the
    /// reverse-ident table (lowering registers into it) and the clause store
    /// (`Predicate::Define` registers into it) — both are the seeds of `db.idents`
    /// and DB-resident code (ADR-0022(e) as amended).
    pub fn ask(&mut self, predicate: Predicate, named: Vec<(String, VarId)>) -> Solutions<'_> {
        let sink = self.begin_query(predicate, named, Vec::new());
        Solutions {
            machine: self,
            done: false,
            sink,
        }
    }

    /// [`Self::ask`] with seed bindings — the web REPL's environment
    /// seeding (ADR-0062 decision 3): each `(var, value)` unifies into the
    /// fresh query's substitution before the root task is captured, so the
    /// submitted goal evaluates against the session's binding environment
    /// (an env binding conflicts with the goal exactly as any earlier
    /// unification would — SWI's persistent-bindings semantics).
    pub fn ask_seeded(
        &mut self,
        predicate: Predicate,
        named: Vec<(String, VarId)>,
        seeds: Vec<(VarId, Value)>,
    ) -> Solutions<'_> {
        let sink = self.begin_query(predicate, named, seeds);
        Solutions {
            machine: self,
            done: false,
            sink,
        }
    }

    /// The shared body of [`Self::ask`] / [`Self::ask_seeded`]: reset the
    /// per-entry state, unify the seeds, capture the root task. Returns the
    /// root sink.
    fn begin_query(
        &mut self,
        predicate: Predicate,
        named: Vec<(String, VarId)>,
        seeds: Vec<(VarId, Value)>,
    ) -> u64 {
        crate::perf::count::ask();
        self.subst = Subst::default();
        self.predicates = VecDeque::from([predicate]);
        self.choicepoints.clear();
        // Receiver state is per-enumeration: no frame from a prior ask can
        // survive (their CPs were cleared, but the stacks themselves need the
        // reset — a stale receiver would service this entry's sends).
        self.receivers = im::Vector::new();
        self.servicing.clear();
        self.group_token = None;
        self.group_frames.clear();
        self.emitted.clear();
        self.named = named;
        self.resuming = false;
        self.witness_seen.clear();
        self.guard_decided.clear();
        self.next_witness = 0;
        // Per-query task state (T1.4): each ask is a fresh root task on a
        // fresh table, under a fresh root drive. The armed deadline (set
        // before the ask) is inherited by the drive at creation.
        self.tasks.clear();
        self.detours.clear();
        self.drives.clear();
        self.next_task = 1;
        self.parents.clear();
        self.parents.insert(0, None);
        let sink = self.next_sink;
        self.next_sink += 1;
        self.drives.push(Drive {
            sink,
            root: true,
            interest: Vec::new(),
            deadline: self.armed_deadline,
            captured: Vec::new(),
            thrown: None,
            cancelled: false,
        });
        self.task_id = 0;
        self.task_branch = Vec::new();
        self.task_virgin = true;
        self.view = std::sync::Arc::new(self.checkout.clone());
        self.task_sink = sink;
        self.cancel = false;
        // The ambient env seed (ADR-0231): constant for the whole entry —
        // the render pass's seeded second inside a pass, the host clock's
        // second at entry outside one, unavailable inside a handler delivery.
        self.env_unix = if self.env_blocked {
            None
        } else if let Some(seed) = self.env_pass {
            Some(seed)
        } else {
            Some((crate::ids::now_ms() / 1000) as i64)
        };
        // The seeds (ADR-0062 decision 3): unified before the root task is
        // captured, so every branch of the query starts from them.
        for (id, value) in seeds {
            crate::interp::unify::unify_term_value(
                &mut self.subst,
                &crate::interp::ir::Term::Var { name: None, id },
                &value,
            );
        }
        // The root task enters the scheduler's table: the drive loop runs
        // table tasks, and the root query is task 0's evaluation.
        let root = self.capture_task();
        self.tasks.push(root);
        sink
    }

    /// Arm (or clear) the scheduled-cancellation deadline (ADR-0045 decision
    /// 7): the mechanism behind timeout races, with no language surface this
    /// wave. Every drive created while armed inherits the deadline, and each
    /// task observes it at yield points — sends, write stand-ins, and
    /// solution boundaries — cancelling the losing task (silent, partial
    /// results where a collector is driving).
    pub fn arm_deadline(&mut self, deadline: Option<std::time::Instant>) {
        self.armed_deadline = deadline;
    }

    /// The scheduler's deadline observation at a yield point (ADR-0045
    /// decision 7): past the running drive's inherited deadline → cancel the
    /// running task and report the boundary. Returns `true` when the task is
    /// now cancelled and the caller must terminate it silently
    /// (`Flow::Cancelled`).
    pub(crate) fn observe_deadline(&mut self) -> bool {
        if let Some(d) = self.drives.last().and_then(|d| d.deadline) {
            if std::time::Instant::now() >= d {
                self.cancel = true;
            }
        }
        self.cancel
    }

    /// Push one predicate onto the FRONT of the pending deque — used by `apply`'s
    /// box form to queue the re-dispatched call (the pushed call re-runs the
    /// normal dispatch path, so generators compose through apply).
    pub(crate) fn push_goal_front(&mut self, g: Predicate) {
        self.predicates.push_front(g);
    }

    // ---- task table mechanics (T1.4, ADR-0045 decision 1) ----

    /// Share the running task's immutable read view (ADR-0192), counting the
    /// O(1) handle clone for the work-budget tests (ADR-0194).
    fn shared_view(&self) -> std::sync::Arc<Checkout> {
        crate::perf::count::view_clone();
        self.view.clone()
    }

    /// Capture the running task's full state into a [`ParkedTask`], keeping
    /// its identity, branch, sink, and snapshot. The flat fields ARE the
    /// running task's state, so this is a pure snapshot of them.
    fn capture_task(&self) -> ParkedTask {
        ParkedTask {
            id: self.task_id,
            branch: self.task_branch.clone(),
            virgin: self.task_virgin,
            detoured: false,
            predicates: self.predicates.clone(),
            choicepoints: self.choicepoints.clone(),
            subst: self.subst.clone(),
            resuming: self.resuming,
            receivers: self.receivers.clone(),
            servicing: self.servicing.clone(),
            group_token: self.group_token.clone(),
            group_frames: self.group_frames.clone(),
            cancel: self.cancel,
            snapshot: self.shared_view(),
            sink: self.task_sink,
        }
    }

    /// Load a parked task into the flat execution fields and run it.
    fn load_task(&mut self, t: ParkedTask) {
        self.task_id = t.id;
        self.task_branch = t.branch;
        self.task_virgin = t.virgin;
        self.predicates = t.predicates;
        self.choicepoints = t.choicepoints;
        self.subst = t.subst;
        self.resuming = t.resuming;
        self.receivers = t.receivers;
        self.servicing = t.servicing;
        self.group_token = t.group_token;
        self.group_frames = t.group_frames;
        self.cancel = t.cancel;
        self.view = t.snapshot;
        self.task_sink = t.sink;
    }

    /// Cancel a task and its whole descendant subtree (ADR-0011 decision 5's
    /// sibling cancellation, and unwind's fork-discarding): removed from the
    /// table, silently — cancellation has no observable trace (ADR-0011
    /// decision 3). Parent chains read the persistent registry (`parents`),
    /// so descendants of already-dead intermediate tasks are found too.
    fn cancel_subtree(&mut self, id: u64) {
        loop {
            let Some(next) = self
                .tasks
                .iter()
                .find(|t| self.descends_from(t.id, id))
                .map(|t| t.id)
            else {
                break;
            };
            self.tasks.retain(|t| t.id != next);
        }
    }

    /// Is `id`'s task `root` itself or one of its descendants? Walks the
    /// persistent parent registry (dead tasks included).
    fn descends_from(&self, id: u64, root: u64) -> bool {
        let mut cur = id;
        for _ in 0..self.parents.len() + 1 {
            if cur == root {
                return true;
            }
            match self.parents.get(&cur) {
                Some(&Some(p)) => cur = p,
                Some(&None) | None => return false,
            }
        }
        false
    }

    /// Run one parked task to its next yield (T1.4 scheduler core). The
    /// yield events: a solution (captured into the task's sink, task done),
    /// failure/exhaustion (task done), an unmatched throw (recorded on the
    /// task's drive — the drive's Rust frame re-raises it gracefully, the
    /// DFS `Step::Thrown` path), cancellation (task dropped, silent), a
    /// send boundary (parked into a fresh detour — the sender rides last,
    /// so the ready tasks step before it resumes), and a fork-handoff
    /// backtracking parking (already captured by `backtrack`).
    fn run_task(&mut self, t: ParkedTask) {
        self.load_task(t);
        loop {
            match self.step() {
                Step::Yield => {
                    // The effect boundary (ADR-0045 decision 2): park the
                    // sender into a fresh detour — the ready tasks (this
                    // drive's table tasks, in construction order) ride
                    // ahead of it, so they step before the sender resumes.
                    let detour = Detour {
                        sink: self.task_sink,
                        // The ready tasks: this drive's table tasks NOT
                        // already parked at a send boundary (those await
                        // their own detours — sweeping them up here would
                        // double-schedule an outer sender).
                        pending: self
                            .tasks
                            .iter()
                            .filter(|t| t.sink == self.task_sink && !t.detoured)
                            .map(|t| t.id)
                            .collect(),
                    };
                    let mut sender = self.capture_task();
                    sender.detoured = true;
                    self.detours.push(detour);
                    if let Some(d) = self.detours.last_mut() {
                        d.pending.push_back(sender.id);
                    }
                    self.tasks.push(sender);
                    return;
                }
                Step::Solution => {
                    // A task's solution is its last act: capture it into
                    // the sink and drop the task (ADR-0045 decision 1 —
                    // sibling solutions are the concurrent units, one
                    // solution each). The per-solution deadline
                    // observation is a yield point for COLLECT producers
                    // only (T1.3's mechanism — a producer between
                    // solutions observes the armed deadline, the
                    // deterministic poles tested there); a ROOT task's
                    // solution delivers unconditionally, because a pure
                    // query observes nothing (ADR-0045 decision 2: a
                    // computation past its deadline is stopped at effect
                    // boundaries, and the root has none between its
                    // solution and delivery).
                    let in_collect = self
                        .drives
                        .iter()
                        .find(|d| d.sink == self.task_sink)
                        .is_some_and(|d| !d.root);
                    if in_collect && self.observe_deadline() {
                        self.finish_cancelled();
                        return;
                    }
                    self.deliver_solution();
                    return;
                }
                Step::Fail => return,
                Step::Cancelled => {
                    self.finish_cancelled();
                    return;
                }
                Step::Parked => return, // already captured by backtrack
                Step::Thrown(v) => {
                    // The task's own stack exhausted without a matching
                    // catch (unwind_throw popped it clean, cancelling the
                    // forked alternatives along the way — ADR-0011
                    // decision 5). The throw is recorded on the task's
                    // drive: the drive's Rust frame (the Solutions
                    // iterator or the collect builtin) re-raises it
                    // through the ordinary `Step::Thrown` path, so every
                    // Rust-level checkpoint unwinds gracefully.
                    let sink = self.task_sink;
                    for d in self.drives.iter_mut() {
                        if d.sink == sink {
                            d.thrown = Some(v);
                            d.cancelled = false;
                            break;
                        }
                    }
                    self.cancel_drive(sink);
                    return;
                }
            }
        }
    }

    /// Record cancellation on the running task's drive and drop the task
    /// (silent — ADR-0011 decision 3).
    fn finish_cancelled(&mut self) {
        let sink = self.task_sink;
        for d in self.drives.iter_mut() {
            if d.sink == sink {
                d.cancelled = true;
                break;
            }
        }
    }

    /// Cancel every live table task of one drive (the tree below a throw —
    /// ADR-0011 decision 5's "the whole computation below the matching
    /// catch" — and the tasks a stop/cancelled collection abandons).
    fn cancel_drive(&mut self, sink: u64) {
        self.tasks.retain(|t| t.sink != sink);
        self.detours.retain(|d| d.sink != sink);
    }

    /// Capture the running task's solution into its drive's buffer,
    /// slotting by branch (ADR-0045 decision 4).
    fn deliver_solution(&mut self) {
        let branch = self.task_branch.clone();
        let sink = self.task_sink;
        let Some(idx) = self.drives.iter().position(|d| d.sink == sink) else {
            return;
        };
        let sunk = if self.drives[idx].root {
            Sunk::Root(self.collect_solution())
        } else {
            let interest = self.drives[idx].interest.clone();
            let values = interest
                .iter()
                .map(|t| materialize(&self.subst, t).map(|v| resolve_value(&self.subst, &v)))
                .collect();
            Sunk::Vars(values)
        };
        self.drives[idx].captured.push((branch, sunk));
    }

    /// The scheduler loop (T1.4): run this drive's tasks — innermost detour
    /// first (its pending list, sender last), then the base policy (LIFO =
    /// depth-first, ADR-0045 decision 2) — until `until` fires or the drive
    /// reaches quiescence (no live tasks, no open detours). Returns `true`
    /// when `until` fired, `false` at quiescence.
    fn drive(&mut self, sink: u64, until: &dyn Fn(&Self) -> bool) -> bool {
        loop {
            let thrown = self
                .drives
                .iter()
                .find(|d| d.sink == sink)
                .is_some_and(|d| d.thrown.is_some());
            // `until` may not fire while this drive still has an open
            // detour: the parked senders' solutions are pending, and they
            // sort EARLIER by branch than what just arrived (a detour's
            // sender resumed last). Completing the detour chain first keeps
            // every delivery a coherent batch.
            let detours_open = self.detours.iter().any(|d| d.sink == sink);
            if thrown || (until(self) && !detours_open) {
                return true;
            }
            // Innermost detour of THIS drive first (a nested drive's detour
            // sits on top only while that drive's loop is running — which
            // suspends this loop — so the top detour here is always ours).
            if let Some(d) = self.detours.last() {
                if d.sink == sink {
                    let front_live = d.pending.front().copied();
                    match front_live {
                        Some(tid) => {
                            let pos = self.tasks.iter().position(|t| t.id == tid);
                            match pos {
                                Some(i) => {
                                    let t = self.tasks.remove(i);
                                    self.run_task(t);
                                }
                                None => {
                                    // A dead task in the pending list (a
                                    // sibling's throw cancelled it, or it
                                    // completed during a nested detour):
                                    // skip it.
                                    if let Some(d) = self.detours.last_mut() {
                                        d.pending.pop_front();
                                    }
                                }
                            }
                            continue;
                        }
                        None => {
                            self.detours.pop();
                            continue;
                        }
                    }
                }
            }
            // Base policy: LIFO among this drive's parked tasks — the most
            // recently forked alternative is the branch DFS takes next.
            // Detour-parked senders are not candidates: their resumption
            // belongs to their detour.
            let Some(i) = self
                .tasks
                .iter()
                .rposition(|t| t.sink == sink && !t.detoured)
            else {
                return false; // quiescence
            };
            let t = self.tasks.remove(i);
            self.run_task(t);
        }
    }

    /// Push a choicepoint, snapshotting the receiver extent + servicing
    /// exclusion as of the choice (ADR-0044 decision 2: extents ride the
    /// machine's frames). The one construction site for every choicepoint —
    /// the per-choice snapshots cannot be forgotten at any of the push
    /// arms.
    fn push_choicepoint(&mut self, predicates: VecDeque<Predicate>, subst: Subst, resume: Resume) {
        self.choicepoints.push(ChoicePoint {
            predicates,
            subst,
            resume,
            receivers: self.receivers.clone(),
            servicing: self.servicing.clone(),
            group_token: self.group_token.clone(),
            group_frames: self.group_frames.clone(),
        });
    }

    /// The fork (T1.4, ADR-0045 decision 1): a generator alternative becomes
    /// a parked child task. The FIRST solution stays with the running task
    /// (it continues past the call); the alternative forks as a child born
    /// resuming into the generator's re-entry — exactly the state a DFS
    /// choicepoint would have restored, held in the scheduler's table
    /// instead of a stack frame. The forker keeps a `Resume::Fork`
    /// choicepoint for unwind bookkeeping: its ordinary backtrack parks
    /// below the child (the DFS hand-off); an unwind through it cancels the
    /// child's subtree (the alternatives a throw discards). Called from both
    /// fork sites — `step()`'s fresh-call Choice and `backtrack()`'s
    /// resumed-generator re-entry Choice. `predicates` is the birth
    /// continuation the child resumes with — the CALL SITE's pre-dispatch
    /// snapshot, taken before `dispatch` could splice anything: a
    /// DB-clause alternative forks after the first clause's body landed on
    /// the deque, and the child must start from the clean call-site
    /// continuation, never the spliced pair (ADR-0048 stage 2).
    fn fork_alternative(
        &mut self,
        head: &str,
        args: &[Term],
        cont: Cont,
        before: Subst,
        predicates: VecDeque<Predicate>,
    ) {
        crate::perf::count::fork();
        let child_branch = {
            let mut parent = self.task_branch.clone();
            if self.task_virgin && !parent.is_empty() {
                // Birth-site re-fork: the alternative index at the birth
                // generator is already the path's last element — the child
                // takes the next one (the parent keeps its own).
                *parent.last_mut().expect("non-empty") += 1;
                parent
            } else {
                // A fresh fork site: the parent records its own
                // (implicit-first) alternative, the child takes the second.
                parent.push(1);
                let mut child = parent.clone();
                *child.last_mut().expect("just pushed") += 1;
                child
            }
        };
        // Commit the parent's updated path (the fresh-site case recorded its
        // implicit alternative; the birth re-fork left the parent's path
        // untouched).
        if !(self.task_virgin && !self.task_branch.is_empty()) {
            self.task_branch.push(1);
        }
        self.task_virgin = false;
        let mut cps = self.choicepoints.clone();
        cps.push(ChoicePoint {
            predicates: predicates.clone(),
            subst: before.clone(),
            resume: Resume::Builtin {
                head: head.to_string(),
                args: args.to_vec(),
                cont: cont.clone(),
            },
            receivers: self.receivers.clone(),
            servicing: self.servicing.clone(),
            group_token: self.group_token.clone(),
            group_frames: self.group_frames.clone(),
        });
        let birth_cp = cps;
        let child_id = self.next_task;
        self.next_task += 1;
        let sink = self.drives.last().map(|d| d.sink).unwrap_or(self.task_sink);
        let child_subst = before.clone();
        self.parents.insert(child_id, Some(self.task_id));
        self.push_choicepoint(
            self.predicates.clone(),
            before,
            Resume::Fork { child: child_id },
        );
        self.tasks.push(ParkedTask {
            id: child_id,
            branch: child_branch,
            virgin: true,
            detoured: false,
            predicates,
            choicepoints: birth_cp,
            // Born resuming: the first step backtracks into the birth CP,
            // whose snapshots overwrite these — but they carry the
            // choice-time state honestly regardless.
            subst: child_subst,
            resuming: true,
            receivers: self.receivers.clone(),
            servicing: self.servicing.clone(),
            group_token: self.group_token.clone(),
            group_frames: self.group_frames.clone(),
            cancel: false,
            snapshot: self.shared_view(),
            sink,
        });
    }

    /// Pop one choicepoint, restoring its predicates + subst AND the
    /// snapshotted receiver stack (provide-receiver deregistration, ADR-0044
    /// decision 2) and servicing exclusion (so re-entering a handler body
    /// through backtracking keeps skipping self). Both pop paths — ordinary
    /// backtracking and throw unwinding — go through here.
    fn pop_choicepoint(&mut self) -> Option<ChoicePoint> {
        let cp = self.choicepoints.pop()?;
        self.receivers = cp.receivers.clone();
        self.servicing = cp.servicing.clone();
        self.group_token = cp.group_token.clone();
        self.group_frames = cp.group_frames.clone();
        Some(cp)
    }

    /// The send path (T1.2, ADR-0034 selection + ADR-0044 machinery): consult
    /// provide receivers innermost-first, skipping the servicing exclusion; a
    /// head match COMMITS the receiver — its handler body is spliced at the
    /// send site (the splice is literal: no state restore, the send site's
    /// subst and pending predicates stay, ADR-0044 decision 1), each handler
    /// solution is one send solution, and a [`Predicate::HandlerExit`]
    /// marker after the body ends the servicing exclusion when the body
    /// completes, so the continuation after the resume point finds the
    /// receiver again. No match on the stack falls through to the native
    /// base handlers (ADR-0044 decision 3 — root-provided natives, shadowed
    /// innermost-first by user provides, reachable by delegation because the
    /// fallthrough is not a frame). Still no match: the send is unmatched —
    /// the reserved bubble marker (decision 4) unwinds past every catch and
    /// renders `db.error.unhandled(sent)` at the root boundary.
    pub(crate) fn send(&mut self, sent: Value) -> Flow {
        // Cancellation is observed at effect boundaries (ADR-0011 decision
        // 2): a send is not serviced for a cancelled task — the task
        // terminates here, the pending send never runs. Deadline first (the
        // scheduler observes it at yield points — ADR-0045 decision 7), then
        // the flag itself (set by the collectors or an earlier observation).
        if self.observe_deadline() {
            return Flow::Cancelled;
        }
        let explicit_group = match self.sent_group_token(&sent) {
            Ok(g) => g,
            Err(e) => return Flow::Throw(e),
        };
        for idx in (0..self.receivers.len()).rev() {
            let (id, pattern) = {
                let r = &self.receivers[idx];
                (r.id, r.pattern.clone())
            };
            // Skip-self is transitive: every in-flight handler body is
            // skipped, so delegation chains terminate and a committed
            // receiver is never re-entered mid-service (ADR-0034 rule 2
            // read across nesting).
            if self.servicing.contains(&id) {
                continue;
            }
            if !self.receiver_head_matches(&pattern, &sent) {
                continue; // declines — the search continues outward
            }
            // Committed: splice the body ++ exit marker ++ yield marker at
            // the send site. The receiver stays registered (unlike the
            // consumed catch) — its extent is the provide body's, and
            // subsequent sends inside that extent find it again. The yield
            // marker (T1.4) sits BEHIND the exit marker: the boundary is
            // reached after the handler body runs to its resume point
            // (ADR-0045 decision 3's inline execution), not at the splice.
            let handler_body = self.receivers[idx].handler_body.clone();
            self.servicing.push(id);
            if let Some(g) = &explicit_group {
                let prev = self.group_token.replace(g.clone());
                self.group_frames.push((id, prev));
            }
            // Splice body ++ exit ++ yield, built back-to-front (the IfElse
            // arm's discipline): each push_front lands BEFORE the previous,
            // so the final front-to-back order is body, exit, yield.
            self.predicates.push_front(Predicate::Yield);
            self.predicates
                .push_front(Predicate::HandlerExit { receiver: id });
            for g in handler_body.into_iter().rev() {
                self.predicates.push_front(g);
            }
            return Flow::Proceed;
        }
        // Native base handlers (ADR-0044 decision 3): the four root-provided
        // natives, shadowed innermost-first by user provides (the walk above)
        // and reachable by delegation because this fallthrough is not a
        // frame. Heads match BY NAME through the session ident table (the
        // range_member precedent — machine-baked UUIDv5 and glossary-stored
        // v7 provenances both resolve to the same name, so sends from stored
        // clauses reach the base handlers too). A failed draw unification is
        // ordinary failure — the send has zero solutions (pattern failure is
        // failure, ADR-0031); the draw checks live after the name checks so
        // no ident borrow is held across the subst/rng mutation.
        if let crate::value::ValueData::Box { id, items } = &*sent.0 {
            // log — display-style render to the output sink, the ADR-0022(g)
            // stand-in's behavior delivered through the receiver chain.
            if self.idents.name(id) == Some("log") && items.len() == 1 {
                // deref before rendering (ADR-0066): the payload's var may be
                // bound only through a trail chain, and the display-style
                // render owes the value, not the variable's name
                let line = crate::interp::printer::render_display(
                    &deref_value(&self.subst, &items[0]),
                    &self.idents,
                );
                self.emit(format!("{line}\n"));
                self.predicates.push_front(Predicate::Yield);
                return Flow::Proceed;
            }
            // random — uniform float in [0, 1) (ADR-0018 decision 2).
            if self.idents.name(id) == Some("random") && items.len() == 1 {
                let out = deref_value(&self.subst, &items[0]);
                let draw = Value::float(self.rng.next_unit_f64());
                if unify_values(&mut self.subst, &out, &draw) {
                    self.predicates.push_front(Predicate::Yield);
                    return Flow::Proceed;
                } else {
                    return Flow::Fail;
                }
            }
            // random.in_range — uniform int over a finite range value's
            // members (ADR-0018 decision 3): boundaries belong to the range
            // value (stored ranges are half-open `range.to` boxes), empty
            // fails (ADR-0044 decision 3), an infinite range throws (no
            // uniform draw over unbounded members — domain error, not
            // absence).
            if self.idents.name(id) == Some("random.in_range") && items.len() == 2 {
                let out = deref_value(&self.subst, &items[0]);
                let rv = deref_value(&self.subst, &items[1]);
                let (min, max) = match self.range_value_bounds(&rv) {
                    Ok(bounds) => bounds,
                    Err(throw) => return Flow::Throw(throw),
                };
                let Some(max) = max else {
                    return Flow::Throw(crate::interp::builtins::type_mismatch(
                        "finite range",
                        rv.type_name(),
                    ));
                };
                if min >= max {
                    return Flow::Fail; // no member to draw — absence is failure
                }
                let draw = Value::int(self.rng.next_i64_in(min, max));
                if unify_values(&mut self.subst, &out, &draw) {
                    self.predicates.push_front(Predicate::Yield);
                    return Flow::Proceed;
                } else {
                    return Flow::Fail;
                }
            }
            // uuid.now — a fresh UUIDv7 as a 0-item box (ADR-0019: no uuid
            // primitive; the box tag is the uuid).
            if self.idents.name(id) == Some("uuid.now") && items.len() == 1 {
                let out = deref_value(&self.subst, &items[0]);
                let fresh = Value::box_(crate::ids::now_v7(), Vec::new());
                if unify_values(&mut self.subst, &out, &fresh) {
                    self.predicates.push_front(Predicate::Yield);
                    return Flow::Proceed;
                } else {
                    return Flow::Fail;
                }
            }
            // sound.play — the play effect (ADR-0174): the sound entity and
            // the optional play-time gain land in the out-of-band queue the
            // worker drains after the batch. A play is an effect in time,
            // never scene state: heads reserved (a provide shadows), exactly
            // one solution per send, answered synchronously — playback is
            // fire-and-forget and nothing enters the message log, so replay,
            // catch-up, and reconnect stay silent by construction. The
            // builtin normalized the sent shape, so a malformed send here is
            // only the delegation case.
            if self.idents.name(id) == Some("sound.play") && (items.len() == 1 || items.len() == 2)
            {
                let target = deref_value(&self.subst, &items[0]);
                let sound = match target.resolve_box() {
                    Ok((sound, rest)) if rest.is_empty() => sound,
                    _ => {
                        return Flow::Throw(builtins::type_mismatch("sound", target.type_name()));
                    }
                };
                let gain = if items.len() == 2 {
                    let g = deref_value(&self.subst, &items[1]);
                    match &*g.0 {
                        ValueData::Int(i) => *i as f64,
                        ValueData::Float(f) => *f,
                        _ => return Flow::Throw(builtins::type_mismatch("number", g.type_name())),
                    }
                } else {
                    1.0
                };
                self.audio_sends.push(AudioSend {
                    sound,
                    gain,
                    voice: None,
                    at: None,
                });
                self.predicates.push_front(Predicate::Yield);
                return Flow::Proceed;
            }
            // sound.schedule — the tracked play (ADR-0183): the machine mints
            // a voice (a fresh UUIDv7 0-item box, the uuid.now binding shape),
            // enqueues the play with its absolute owner-clock frame, and binds
            // the voice into the send's out slot. `sound.stop(voice)` enqueues
            // the cancel. Both share the untracked head's tier: reserved, a
            // provide shadows, exactly one solution per send, nothing in the
            // message log. The refill export is v1's only producer (it mints
            // through the same function), so the two paths can never mint or
            // enqueue differently.
            if self.idents.name(id) == Some("sound.schedule")
                && (items.len() == 3 || items.len() == 4)
            {
                let voice_slot = deref_value(&self.subst, &items[0]);
                let sound = match deref_value(&self.subst, &items[1]).resolve_box() {
                    Ok((sound, rest)) if rest.is_empty() => sound,
                    _ => {
                        return Flow::Throw(builtins::type_mismatch(
                            "sound",
                            deref_value(&self.subst, &items[1]).type_name(),
                        ));
                    }
                };
                let at = match &*deref_value(&self.subst, &items[2]).0 {
                    ValueData::Int(i) => *i,
                    _ => return Flow::Throw(builtins::type_mismatch("int", "frame time")),
                };
                let gain = if items.len() == 4 {
                    let g = deref_value(&self.subst, &items[3]);
                    match &*g.0 {
                        ValueData::Int(i) => *i as f64,
                        ValueData::Float(f) => *f,
                        _ => return Flow::Throw(builtins::type_mismatch("number", g.type_name())),
                    }
                } else {
                    1.0
                };
                let voice = self.mint_voice();
                self.audio_sends.push(AudioSend {
                    sound,
                    gain,
                    voice: Some(voice),
                    at: Some(at),
                });
                let fresh = Value::box_(voice, Vec::new());
                if !unify_values(&mut self.subst, &voice_slot, &fresh) {
                    return Flow::Fail; // a pre-bound voice slot never matches
                }
                self.predicates.push_front(Predicate::Yield);
                return Flow::Proceed;
            }
            if self.idents.name(id) == Some("sound.stop") && items.len() == 1 {
                let voice = match deref_value(&self.subst, &items[0]).resolve_box() {
                    Ok((voice, rest)) if rest.is_empty() => voice,
                    _ => {
                        return Flow::Throw(builtins::type_mismatch(
                            "voice",
                            deref_value(&self.subst, &items[0]).type_name(),
                        ));
                    }
                };
                self.audio_stops.push(voice);
                self.predicates.push_front(Predicate::Yield);
                return Flow::Proceed;
            }
            // ui.focus / ui.unfocus — the display-state sends (ADR-0054
            // decision 6): root-provided base handlers on the log mechanic,
            // heads reserved, performed by recording the target for the
            // display driver to translate into `SetFocus` at the boundary.
            // No transaction, no approval flow — display state is not
            // database state; exactly one solution per send. A target that
            // is not an entity ref (a 0-item box) throws type_mismatch; a
            // ref with no rendered frame is the driver's no-op (the
            // ADR-0052 deleted-section precedent).
            if self.idents.name(id) == Some("ui.focus") && items.len() == 1 {
                let target = deref_value(&self.subst, &items[0]);
                match target.resolve_box() {
                    Ok((morph, items)) if items.is_empty() => {
                        self.display_sends.push(Some(morph));
                    }
                    _ => {
                        return Flow::Throw(builtins::type_mismatch(
                            "entity ref",
                            target.type_name(),
                        ));
                    }
                }
                self.predicates.push_front(Predicate::Yield);
                return Flow::Proceed;
            }
            if self.idents.name(id) == Some("ui.unfocus") && items.is_empty() {
                self.display_sends.push(None);
                self.predicates.push_front(Predicate::Yield);
                return Flow::Proceed;
            }
            // db.transact / db.retract — the command vocabulary's generic
            // write (T4.2, ADR-0049): the root-provided base handlers, the
            // environment's standing approval (decision 2 — the REPL's
            // self-approval promoted from placeholder to documented
            // default). Decode errors and constraint rejections ride the
            // existing errors, thrown from here (decision 7).
            if (self.idents.name(id) == Some("db.transact")
                || self.idents.name(id) == Some("db.retract"))
                && items.len() == 2
            {
                let op = if self.idents.name(id) == Some("db.transact") {
                    Op::Assert
                } else {
                    Op::Retract
                };
                return self.command_base_handler(&items[0], &items[1], op);
            }
            // db.command.commit — the typed command's commit (ADR-0059, the
            // ADR-0049 decision 3 typed-command case): the base handler
            // decodes the command box (a ground box whose head is the
            // command entity — the stamp is this box verbatim, the record
            // undo and audit read) and the op-tagged batch, and commits
            // exactly one transaction. Same error surface as the generic
            // write (decision 7); cancellation was observed at the send
            // boundary (decision 8).
            if self.idents.name(id) == Some("db.command.commit")
                && (items.len() == 3 || items.len() == 4)
            {
                let group = if items.len() == 4 {
                    Some(items[3].clone())
                } else {
                    None
                };
                return self.typed_command_base_handler(&items[0], &items[1], &items[2], group);
            }
        }
        Flow::Throw(unmatched_use_marker(sent))
    }

    /// The command base handler (ADR-0049): decode the triples batch,
    /// commit one transaction stamped with the command — the submitted
    /// batch, rebuilt ground from the decoded triples (decision 3: the
    /// generic write stamps its triple list verbatim, ground per the
    /// store's discipline) — and bind the committed transaction's fresh id
    /// into the send's output slot (decision 6, unification: a pre-bound
    /// slot that mismatches the committed id reads as plain failure — the
    /// transaction is an effect and is never rolled back). Cancellation was
    /// observed at the send boundary before any receiver was consulted
    /// (decision 8: the effect contracts ride unchanged).
    fn command_base_handler(&mut self, tx_slot: &Value, triples_val: &Value, op: Op) -> Flow {
        let triples = match builtins::decode_write_triples(&self.subst, triples_val) {
            Ok(t) => t,
            Err(throw) => return Flow::Throw(throw),
        };
        let command = Value::list(
            triples
                .iter()
                .map(|(e, a, v)| {
                    Value::list(vec![
                        Value::box_(*e, Vec::new()),
                        Value::box_(*a, Vec::new()),
                        v.clone(),
                    ])
                })
                .collect::<Vec<_>>(),
        );
        let triples = triples
            .into_iter()
            .map(|(entity, attribute, value)| (op, entity, attribute, value))
            .collect();
        let group = self.group_token.clone();
        match self.transact_grouped(triples, command, group) {
            Ok(tx) => {
                let fresh = Value::box_(tx.0, Vec::new());
                let out = deref_value(&self.subst, tx_slot);
                if !unify_values(&mut self.subst, &out, &fresh) {
                    return Flow::Fail; // pre-bound slot mismatch: committed, no solution
                }
                self.predicates.push_front(Predicate::Yield);
                Flow::Proceed
            }
            Err(e) => Flow::Throw(builtins::write_tx_error(e)),
        }
    }

    /// The typed command's base handler (ADR-0059, ADR-0049 decision 3's
    /// typed-command case landed): decode the command box — a ground box
    /// whose head is the command entity, stamped verbatim so the log records
    /// the intent the way it was sent — and the op-tagged batch, then commit
    /// exactly one transaction. Same unification surface as the generic
    /// write: a pre-bound tx slot that mismatches the committed id reads as
    /// plain failure (the transaction is an effect, never rolled back).
    fn typed_command_base_handler(
        &mut self,
        tx_slot: &Value,
        cmd_val: &Value,
        batch_val: &Value,
        explicit_group: Option<Value>,
    ) -> Flow {
        let explicit_group = match explicit_group {
            Some(g) => match self.validate_group_token(&g) {
                Ok(g) => Some(g),
                Err(e) => return Flow::Throw(e),
            },
            None => None,
        };
        let group = explicit_group.or_else(|| self.group_token.clone());
        let cmd = deref_value(&self.subst, cmd_val);
        let ValueData::Box { .. } = &*cmd.0 else {
            return Flow::Throw(builtins::type_mismatch(
                "a db.command() value",
                cmd.type_name(),
            ));
        };
        // The stamp is stored verbatim: the command box must be fully
        // materialized in the STORE's sense — `Value::ground()`, where an
        // id-carrying varref is a ground stored value (ADR-0059 decision 5).
        // `resolved()` here would reject every code-carrying command: a
        // definition command's clause value is exactly the varref-carrying
        // shape the engine's own define transaction stamps (ADR-0048), and
        // the batch's value slots already face the store's `ground()` check
        // in `transact`. (The define migration, ADR-0063 decision 5, made
        // this deterministic — the first typed command that carries code.)
        let cmd = resolve_value(&self.subst, &cmd);
        if !storable(&cmd) {
            return Flow::Throw(builtins::type_mismatch("ground", "var"));
        }
        let batch = match builtins::decode_op_batch(&self.subst, &self.idents, batch_val) {
            Ok(b) => b,
            Err(throw) => return Flow::Throw(throw),
        };
        let triples = batch
            .into_iter()
            .map(|(op, e, a, v)| (op, e, a, v))
            .collect();
        match self.transact_grouped(triples, cmd, group) {
            Ok(tx) => {
                let fresh = Value::box_(tx.0, Vec::new());
                let out = deref_value(&self.subst, tx_slot);
                if !unify_values(&mut self.subst, &out, &fresh) {
                    return Flow::Fail; // pre-bound slot mismatch: committed, no solution
                }
                self.predicates.push_front(Predicate::Yield);
                Flow::Proceed
            }
            Err(e) => Flow::Throw(builtins::write_tx_error(e)),
        }
    }

    /// Read a range value's bounds (ADR-0017 §4/§5): a `range.to`-headed
    /// two-item box, `min` a ground int (an unbound min has no enumeration
    /// start — the pinned `range/2` stance), `max` an int or unbound
    /// (unbound = infinite ceiling). `Err` carries the throw value; the
    /// head/item discipline is `range/2`'s (`range_member`), matched by
    /// name for provenance symmetry.
    fn range_value_bounds(&self, rv: &Value) -> Result<(i64, Option<i64>), Value> {
        let ValueData::Box { id, items } = &*rv.0 else {
            return Err(crate::interp::builtins::type_mismatch(
                "range",
                rv.type_name(),
            ));
        };
        if self.idents.name(id) != Some("range.to") || items.len() != 2 {
            return Err(crate::interp::builtins::type_mismatch(
                "range",
                rv.type_name(),
            ));
        }
        let min_v = deref_value(&self.subst, &items[0]);
        let min = match &*min_v.0 {
            ValueData::Int(x) => *x,
            ValueData::Var { .. } => {
                return Err(crate::interp::builtins::type_mismatch("number", "var"));
            }
            _ => {
                return Err(crate::interp::builtins::type_mismatch(
                    "range",
                    rv.type_name(),
                ));
            }
        };
        let max_v = deref_value(&self.subst, &items[1]);
        let max = match &*max_v.0 {
            ValueData::Int(x) => Some(*x),
            ValueData::Var { .. } => None, // infinite ceiling (ADR-0017 §5)
            _ => {
                return Err(crate::interp::builtins::type_mismatch(
                    "range",
                    rv.type_name(),
                ));
            }
        };
        Ok((min, max))
    }

    /// Dispatch one call. Static builtin table first, then the session
    /// clause store by `(head, arity)`, then the test-registered builtins;
    /// anything else is the does-not-exist throw (ADR-0022(d) as amended
    /// 2026-11-05) — an arity miss on a defined name is the same throw (no
    /// clause at that arity), identical to the builtin arity miss. `cont` is
    /// `Some` only on choicepoint revisit; a clause call never carries one
    /// (the call is deterministic in position and creates no choicepoint).
    fn dispatch(&mut self, head: &str, args: &[Term], cont: Option<&Cont>) -> Flow {
        match (head, args.len()) {
            ("=", 2) => builtins::unify2(self, args, cont),
            ("!=", 2) => builtins::not_unify2(self, args, cont),
            ("<", 2) => builtins::lt(self, args, cont),
            (">", 2) => builtins::gt(self, args, cont),
            ("<=", 2) => builtins::le(self, args, cont),
            (">=", 2) => builtins::ge(self, args, cont),
            ("+", 3) => builtins::add(self, args, cont),
            ("-", 3) => builtins::sub(self, args, cont),
            ("*", 3) => builtins::mul(self, args, cont),
            ("/", 3) => builtins::div3(self, args, cont),
            // `==` is the comparison tier's equality member (ADR-0026(7):
            // strict IEEE — zeros collapse, NaN unequal; `=` stays exact,
            // total_cmp equality, NaN unifiable — ADR-0026(6)). `-/2` is
            // numeric negation (ADR-0026(9)); the bare `-(x)` call has NO
            // arm — negation needs an output slot — and dispatch-misses.
            ("==", 2) => builtins::num_eq(self, args, cont),
            ("-", 2) => builtins::neg2(self, args, cont),
            ("ok", 0) => builtins::ok0(self, args, cont),
            ("fail", 0) => builtins::fail0(self, args, cont),
            ("log", 1) => builtins::log1(self, args, cont),
            // T1.5 (ADR-0018/0019/0044): the entropy/clock base handlers
            // join `log` on the channel — each dispatches as a builtin that
            // sends through it (log's mechanic; ADR-0044 decision 3's
            // "programs cannot tell" ruling generalized). The actual draw/
            // stamp lives in `send`'s native fallthrough, so a user-provided
            // `random/1`/`random.in_range/2`/`uuid.now/1` intercepts the
            // bare spelling too, and the heads stay reserved engine
            // vocabulary (no user clause can split-brain the effect).
            ("random", 1) => builtins::random1(self, args, cont),
            ("random.in_range", 2) => builtins::random_in_range2(self, args, cont),
            ("uuid.now", 1) => builtins::uuid_now1(self, args, cont),
            // ADR-0231: the inward boundary-sourced env read — a reserved
            // head read directly (not a use send; no provide extent, no
            // cancellation interaction).
            ("env.unix", 1) => builtins::env_unix1(self, args, cont),
            // The display-state sends (ADR-0054 decision 6) dispatch on the
            // log mechanic too: the builtin sends through the channel, the
            // base handler above records the target, and a user provide on
            // the head intercepts instead.
            ("ui.focus", 1) => builtins::ui_focus1(self, args, cont),
            ("ui.unfocus", 0) => builtins::ui_unfocus0(self, args, cont),
            ("range.to", 3) => builtins::range_to(self, args, cont),
            ("range.through", 3) => builtins::range_through(self, args, cont),
            // Phase ③: the collection mechanism (ADR-0014) and the runtime
            // application/string heads. the try constructs have NO
            // arms here — lowering rewrites their predicate-position calls first
            // (IfElse / Conj); a splat-hoisted arithmetic call
            // dispatch-misses below, which is the pinned outcome (splat over
            // a control construct is meaningless — control constructs are
            // not value-producing). Phase ④: `throw` dispatches (runtime
            // builtin — ADR-0011 decision 6); `catch` has NO arm for the
            // same reason as the soft cut (lowering rewrites it first; the
            // splat-hoisted `@catch(h, [g])` → `catch(out, h, [g])`
            // dispatch-misses below, pinned acceptable).
            ("list.collect", 2) => builtins::list_collect(self, args, cont),
            ("list.count", 2) => builtins::list_count(self, args, cont),
            ("map.collect", 2) => builtins::map_collect(self, args, cont),
            ("apply", 2) => builtins::apply2(self, args, cont),
            ("string.concat", 3) => builtins::string_concat(self, args, cont),
            ("string.display", 2) => builtins::string_display(self, args, cont),
            ("string.render", 2) => builtins::string_render(self, args, cont),
            // The pretty sibling (ADR-0077): the layout walk over the
            // canonical form against a pixel width measured in the
            // caller-chosen style's face — value's stacked-line
            // presentation, presentation only.
            ("string.render.pretty", 4) => builtins::string_render_pretty(self, args, cont),
            // The font vocabulary (glossary font.*, ADR-0078 decision 3):
            // lookup, enumeration, and measurement riding the face table.
            ("font.glyph", 3) => builtins::font_glyph(self, args, cont),
            ("font.characters", 2) => builtins::font_characters(self, args, cont),
            ("font.measure", 3) => builtins::font_measure(self, args, cont),
            // The grapheme view (glossary string.length/string.graphemes,
            // stdlib.md "Strings" #49): graphemes are the user-facing
            // unit; segmentation pinned to UAX #29 / Unicode 17.0.0.
            ("string.length", 2) => builtins::string_length(self, args, cont),
            ("string.graphemes", 2) => builtins::string_graphemes(self, args, cont),
            // The convenience family (glossary string.split/join/trim*/
            // pad_*, stdlib.md "Strings"): the round-trip pair and the
            // layout predicates; White_Space pinned to Unicode 17.0.0, pad
            // widths in graphemes.
            ("string.trim", 2) => builtins::string_trim(self, args, cont),
            ("string.trim_start", 2) => builtins::string_trim_start(self, args, cont),
            ("string.trim_end", 2) => builtins::string_trim_end(self, args, cont),
            // The canonical bytes↔text pair (glossary string.utf8.*): the
            // trivial encode, the checked decode (ok/fail value reading).
            ("string.utf8.encode", 2) => builtins::string_utf8_encode(self, args, cont),
            ("string.utf8.decode", 2) => builtins::string_utf8_decode(self, args, cont),
            // The read half of the round-trip contract (ADR-0063): source
            // text → the stored form, the four-shape result union; and the
            // derivation surface (ADR-0023(b)'s create-by-writing rule) the
            // repl.session.define batch resolves entity ids with. Both pure.
            ("string.parse", 2) => builtins::string_parse(self, args, cont),
            // The value-read half (ADR-0082 decision 1): source text → the
            // value it denotes — one ground expression in data position,
            // nothing executes; ok(value) / the structured parse-error
            // values. Pure, beside its string.parse siblings.
            ("string.parse.value", 2) => builtins::string_parse_value(self, args, cont),
            ("uuid.derive", 2) => builtins::uuid_derive(self, args, cont),
            // The checked uuid↔text pair (ADR-0019): the canonical hyphenated
            // form both directions — format the write half, parse the checked
            // ok/fail read. Both pure.
            ("uuid.parse", 2) => builtins::uuid_parse(self, args, cont),
            ("uuid.format", 2) => builtins::uuid_format(self, args, cont),
            // The bytes operation family (stdlib.md "Bytes", ADR-0028):
            // byte-indexed accessors plus the hex/base64 interchange
            // encoding pairs. Failure convention inherited: strict input
            // slots throw type_mismatch, out slots unify, bounds violations
            // fail the predicate; the checked decodes carry their outcome as a
            // value (the ok/fail reading). All deterministic.
            ("bytes.length", 2) => builtins::bytes_length(self, args, cont),
            ("bytes.concat", 3) => builtins::bytes_concat(self, args, cont),
            ("bytes.at", 3) => builtins::bytes_at(self, args, cont),
            ("bytes.slice", 4) => builtins::bytes_slice(self, args, cont),
            ("bytes.hex.encode", 2) => builtins::bytes_hex_encode(self, args, cont),
            ("bytes.hex.decode", 2) => builtins::bytes_hex_decode(self, args, cont),
            ("bytes.base64.encode", 2) => builtins::bytes_base64_encode(self, args, cont),
            ("bytes.base64.decode", 2) => builtins::bytes_base64_decode(self, args, cont),
            // The bitmap family (ADR-0075): the authoring gate and the
            // per-pixel pair over bitmap entities — reads through the task's
            // read checkout, bounds violations fail, content violations
            // throw (the bytes discipline with the ADR's authoring-gate
            // split).
            ("bitmap.of", 4) => builtins::bitmap_of(self, args, cont),
            ("bitmap.get", 4) => builtins::bitmap_get(self, args, cont),
            ("bitmap.set", 5) => builtins::bitmap_set(self, args, cont),
            ("bitmap.put", 6) => builtins::bitmap_put(self, args, cont),
            // The drawing family (ADR-0128): the uniform-fill constructor
            // and the CopyBits-style blit family over raw triples — the
            // packing invariant checked on both sides, blit clipping (the
            // render-tolerant ethos) where put vetoes.
            ("bitmap.fill", 4) => builtins::bitmap_fill(self, args, cont),
            ("bitmap.blit", 9) => builtins::bitmap_blit(self, args, cont),
            // The pattern family (ADR-0216): the per-bit pair and the
            // uniform-fill constructor over the 1bpp square mask entity.
            ("pattern.get", 4) => builtins::pattern_get(self, args, cont),
            ("pattern.set", 5) => builtins::pattern_set(self, args, cont),
            ("pattern.fill", 3) => builtins::pattern_fill(self, args, cont),
            ("bitmap.blit.or", 9) => builtins::bitmap_blit_or(self, args, cont),
            ("bitmap.blit.xor", 9) => builtins::bitmap_blit_xor(self, args, cont),
            ("bitmap.blit.bic", 9) => builtins::bitmap_blit_bic(self, args, cont),
            // The sound family (ADR-0173/0174): the authoring gate, the
            // silence constructor, the waveform read, and the play effect
            // (the send-through pair — the native root handler enqueues,
            // a provide shadows).
            ("sound.of", 6) => builtins::sound_of(self, args, cont),
            ("sound.silence", 4) => builtins::sound_silence(self, args, cont),
            ("sound.envelope", 3) => builtins::sound_envelope(self, args, cont),
            ("sound.play", 1) => builtins::sound_play1(self, args, cont),
            ("sound.play", 2) => builtins::sound_play2(self, args, cont),
            // The tracked play effects (ADR-0183): the scheduled play binds a
            // machine-minted voice; the stop names one.
            ("sound.schedule", 3) => builtins::sound_schedule1(self, args, cont),
            ("sound.schedule", 4) => builtins::sound_schedule2(self, args, cont),
            ("sound.stop", 1) => builtins::sound_stop1(self, args, cont),
            // The song value's authoring gate (ADR-0184): the cue list's
            // shape and timeline invariants, each cue's sound verified
            // through the sound reader. plan and the list helpers are
            // DB-resident clauses (the glossary's Songs block).
            ("song.of", 4) => builtins::song_of(self, args, cont),
            // The parsing family (stdlib.md "Parsing", #43): span.of computes
            // the span value; parse.run invokes a parser value's wrapped
            // clause through call_clause (the store-clause splice mechanism);
            // the combinators construct parser boxes wrapping
            // engine-materialized clauses whose bodies call the public
            // builtins — no hidden helpers (see builtins.rs's family note).
            ("parse.run", 3) => builtins::parse_run(self, args, cont),
            // The standard doc view (browser.md "Views"; wave 4 item 7.8):
            // db.doc structured text laid out as an element tree — one
            // section per block (browser.md's pinned sentence), the wrap
            // rule extended to runs, styles resolved from the ui.doc.style.*
            // role table at draw time. Overloaded by arity (the ord.lt
            // precedent, ADR-0091): the 4-arg form takes the body role's
            // style parameter (strict style_metrics resolution), the 3-arg
            // form delegates with ui.doc.style.body().
            ("ui.doc.view", 3) => builtins::ui_doc_view(self, args, cont),
            ("ui.doc.view", 4) => builtins::ui_doc_view(self, args, cont),
            ("ui.doc.links", 3) => builtins::ui_doc_links(self, args, cont),
            ("ui.doc.links", 4) => builtins::ui_doc_links(self, args, cont),
            // The multiline field's wrap/line observation seam (ADR-0247).
            ("ui.field.wrap", 4) => builtins::ui_field_wrap(self, args, cont),
            ("parser.succeed", 2) => builtins::parser_succeed(self, args, cont),
            ("parser.fail", 2) => builtins::parser_fail(self, args, cont),
            ("parser.literal", 2) => builtins::parser_literal(self, args, cont),
            ("parser.map", 3) => builtins::parser_map(self, args, cont),
            ("parser.seq", 3) => builtins::parser_seq(self, args, cont),
            ("parser.alt", 3) => builtins::parser_alt(self, args, cont),
            ("parser.many", 2) => builtins::parser_many(self, args, cont),
            ("throw", 1) => builtins::throw1(self, args, cont),
            // T1.2 (ADR-0034/0044): `use` dispatches (a runtime builtin like
            // `throw` — the sent predicate may be computed or variable-bound
            // at run time); `provide` has NO arm (lowering rewrites its
            // predicate-position calls first — the catch precedent).
            ("use", 1) => builtins::use1(self, args, cont),
            // Phase ⑤: the database surface (ADR-0021's middle layer + the
            // write stand-ins). `db.datom` is a row-walking generator;
            // `db.query` the planned unit (data-in/data-out); `db.transact`/
            // `db.retract` deterministic writes — one transaction per call,
            // self-approved (ADR-0022(g) as amended).
            ("db.datom", 3) => builtins::db_datom(self, args, cont),
            ("db.query", 2) => builtins::db_query(self, args, cont),
            // ADR-0206 engine read surfaces over the log and transaction
            // boundaries: contractual log order, tx effect datoms, as-of
            // datom membership/enumeration, and the stamped commit time.
            ("db.tx.log", 1) => builtins::db_tx_log(self, args, cont),
            ("db.tx.at", 2) => builtins::db_tx_at(self, args, cont),
            ("db.tx.datoms", 2) => builtins::db_tx_datoms(self, args, cont),
            ("db.tx.datom", 4) => builtins::db_tx_datom(self, args, cont),
            // T1.3: the bounded collection (ADR-0011 decision 7, ADR-0044
            // decision 5) and its completion escape. `collect.stop` throws
            // the reserved-tag escape; the collection machinery recognizes
            // it (is_collect_stop), and a deliberate catch against the tag
            // remains possible (ADR-0011 decision 7).
            ("collect_while", 4) => builtins::collect_while(self, args, cont),
            ("collect.stop", 1) => builtins::collect_stop(self, args, cont),
            // T4.2 (ADR-0049 decision 1): the command vocabulary's generic
            // write dispatches as a send-through builtin (log's mechanic) —
            // `db.transact(tx, triples)` / `db.retract(tx, triples)`,
            // outputs-first tx slot (ADR-0006); the base handler in `send`
            // is the default approver. ADR-0059 joins the typed command's
            // commit on the same mechanic: `db.command.commit(tx, cmd,
            // batch)` — the base handler stamps the command box itself
            // (decision 3's typed-command case), the glossary's
            // `db.command.execute` the in-language half that expands.
            ("db.transact", 2) => builtins::db_write2(self, args, cont, Op::Assert),
            ("db.retract", 2) => builtins::db_write2(self, args, cont, Op::Retract),
            ("db.command.commit", 3) => builtins::db_command_commit3(self, args, cont),
            ("db.command.commit", 4) => builtins::db_command_commit4(self, args, cont),
            // ADR-0071: the test runner's in-language surface — one test,
            // one snapshot/restore, the ok()/fail(detail) result (the
            // ADR-0064 harness's verdict loop, shared with the cargo gate).
            ("test.run", 2) => builtins::test_run(self, args, cont),
            // The list and map operation vocabulary (stdlib.md
            // "Lists"/"Maps"). `list.member`/`map.item` are generators (the
            // Cont::ListItems/MapItems state, the range/db.datom resume
            // contract); the rest are deterministic. Failure convention:
            // strict input slots throw type_mismatch, absence/empty fail the
            // predicate, out slots unify.
            ("list.cons", 3) => builtins::list_cons(self, args, cont),
            ("list.at", 3) => builtins::list_at(self, args, cont),
            ("list.member", 2) => builtins::list_member(self, args, cont),
            ("list.sort", 2) => builtins::list_sort(self, args, cont),
            ("map.put", 4) => builtins::map_put(self, args, cont),
            ("map.remove", 3) => builtins::map_remove(self, args, cont),
            ("map.item", 3) => builtins::map_item(self, args, cont),
            ("map.keys", 2) => builtins::map_keys(self, args, cont),
            // The ordering vocabulary (stdlib.md "Ordering", ADR-0037):
            // predicates over the STANDARD value ordering — no strict input
            // slots (every value admits the ordering; only unresolved inputs
            // fail), out slots unify, deterministic single-solution. The
            // `ord.lt`/`ord.gt` heads double as the ordering enum's case
            // values at arity 0 (the ok/fail arity-split precedent).
            // `ord.cmp` is the family's one native member (ADR-0038) — the
            // primitive the rest of the family is written over in
            // mnt/stdlib/*.mnt (the boolean/option/result path): the
            // wrappers and selectors are DB-resident clauses, dispatched
            // through the db_clauses fallback once the glossary is loaded.
            // Their heads left HEAD_NAMES (the drift test forbids predicate()
            // clauses on marked heads); ord.lt/ord.gt stay reserved through
            // VALUE_HEAD_NAMES, whose pinned derivations are exactly where
            // the loader stores their entries' clauses.
            ("ord.cmp", 3) => builtins::ord_cmp(self, args, cont),
            // The derived-vocabulary enablers (ADR-0197): ground/type-name
            // inspection, predicate arity introspection, byte-exact string
            // find/slice, and bytes construction with scalar-int bitwise ops.
            ("ground", 1) => builtins::ground1(self, args, cont),
            ("value.type_name", 2) => builtins::value_type_name(self, args, cont),
            ("predicate.arity", 2) => builtins::predicate_arity(self, args, cont),
            ("string.find", 3) => builtins::string_find(self, args, cont),
            ("string.find", 4) => builtins::string_find4(self, args, cont),
            ("string.slice", 4) => builtins::string_slice(self, args, cont),
            ("bytes.of", 2) => builtins::bytes_of(self, args, cont),
            ("int.and", 3) => builtins::int_and(self, args, cont),
            ("int.or", 3) => builtins::int_or(self, args, cont),
            ("int.xor", 3) => builtins::int_xor(self, args, cont),
            ("int.not", 2) => builtins::int_not(self, args, cont),
            ("int.shl", 3) => builtins::int_shl(self, args, cont),
            ("int.shr", 3) => builtins::int_shr(self, args, cont),
            ("int.div", 3) => builtins::int_div(self, args, cont),
            ("int.mod", 3) => builtins::int_mod(self, args, cont),
            // box/3: the box value's structural view (glossary box) —
            // box(v, id, items): decompose when v resolves, construct when
            // it doesn't; never throws.
            ("box", 3) => builtins::box3(self, args, cont),
            // The runtime type-check predicates (stdlib.md "Primitives"):
            // the predicate-form mirror of the declarative primitive type
            // expressions (database.md § Types). Never throws — another
            // type and an unresolved argument both fail the predicate.
            ("int", 1) => builtins::type_check("int", self, args),
            ("float", 1) => builtins::type_check("float", self, args),
            // The float→int conversion (ADR-0075's coordinate math): the
            // greatest int ≤ f; non-float throws type_mismatch, inf/nan and
            // out-of-range magnitudes throw (the int-overflow discipline —
            // a float that floors outside the int range is not an int).
            ("float.floor", 2) => builtins::float_floor(self, args, cont),
            ("string", 1) => builtins::type_check("string", self, args),
            ("bytes", 1) => builtins::type_check("bytes", self, args),
            ("map", 1) => builtins::type_check("map", self, args),
            ("box", 1) => builtins::type_check("box", self, args),
            // predicate/1: the callable-value check — a clause box (an inline
            // clause literal materializes to the same box). The declarative
            // mirror is the closed-grammar predicate() ref; the schema-ref
            // catch-all in type.check.expr never sees it.
            ("predicate", 1) => builtins::predicate1(self, args),
            _ => {
                // DB-resident clauses (ADR-0025, stage 1; multi-clause ADR-0048
                // stage 2; the session store retired, stage 3): the builtins'
                // miss falls back to the session checkout before the
                // registered stand-ins and the throw. Precedence is pinned:
                // static builtins, then loaded code. More than one
                // arity-matching clause is the ordered multi-clause search —
                // no silent pick, no throw.
                if let Some(clauses) = self.db_clauses(head, args.len()) {
                    return self.call_db_clauses(clauses, args, cont);
                }
                #[cfg(test)]
                if let Some(&f) = self.registered.get(&(head.to_string(), args.len())) {
                    return f(self, args, cont);
                }
                Flow::Throw(builtins::does_not_exist(head, args.len()))
            }
        }
    }

    /// Call a clause through the DB dispatch's splice (or through `apply`'s
    /// clause form): **rename, unify, splice — no choicepoint.** This is the
    /// phase-② load-bearing mechanism:
    ///
    /// 1. Alpha-rename the clause — one map covering every `VarId` in the
    ///    clause IR tree (params and body predicates, which share the clause
    ///    scope; nested `Predicate::Define` clauses; nested anonymous
    ///    `Term::Clause` data anywhere) — to fresh ids, keeping var names for
    ///    display. Recursion and repeated calls are therefore sound with the
    ///    flat subst: caller and callee can never collide, and per-invocation
    ///    locals are fresh.
    /// 2. Unify the renamed params against the materialized call args (the
    ///    `unify2` discipline: a non-ground map key fails the predicate).
    ///    Unification failure fails the call — a clause that doesn't accept
    ///    its arguments is control flow, not an error (fail/throw split).
    /// 3. Splice the renamed body (param hoists fused at the END of the
    ///    stored body by lowering — phase ③'s supersession of the phase-②
    ///    front placement, which is what lets head expressions run in
    ///    reverse) onto the **front** of the pending-predicate deque and proceed.
    ///
    /// Because the body lands on the same deque, backtracking into a clause
    /// body works through the existing choicepoint machinery with zero
    /// kernel changes: a generator inside the body records a choicepoint
    /// whose pending predicates are the remaining renamed body predicates *and* the
    /// caller's remaining predicates; DFS resumes inside the clause and re-enters
    /// the caller naturally. The call itself is deterministic in position
    /// (≤ 1 clause per (name, arity)), so no `Resume` variant is needed.
    /// `Proceed` out of this function means only "params unified, body
    /// queued" — never "a candidate was just bound" (that contract belongs
    /// to generator builtins).
    pub(crate) fn call_clause(&mut self, clause: &Term, args: &[Term]) -> Flow {
        let Term::Clause {
            params,
            body,
            capture_slots,
            captures,
            ..
        } = clause
        else {
            // Unreachable: the store only holds `Term::Clause` (debug-
            // asserted at `define`). Fail keeps the dispatch total.
            return Flow::Fail;
        };
        // 1. Alpha-rename the whole clause tree with one map. Capture slots
        //    rename like params; the caller terms do not (ADR-0033).
        let mut renamed = HashMap::new();
        let params: Vec<Term> = params
            .iter()
            .map(|p| rename_term(&mut renamed, p))
            .collect();
        let capture_slots: Vec<Term> = capture_slots
            .iter()
            .map(|p| rename_term(&mut renamed, p))
            .collect();
        let body: Vec<Predicate> = body
            .iter()
            .map(|g| rename_predicate(&mut renamed, g))
            .collect();
        // 2. Unify params against the materialized call args, then capture
        //    slots against the caller terms — the aliasing that IS lexical
        //    capture (reads see the enclosing binding; writes go through).
        for (p, a) in params
            .iter()
            .zip(args.iter())
            .chain(capture_slots.iter().zip(captures.iter()))
        {
            let (Some(pv), Some(av)) = (materialize(&self.subst, p), materialize(&self.subst, a))
            else {
                return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
            };
            if !unify_values(&mut self.subst, &pv, &av) {
                return Flow::Fail;
            }
        }
        // 3. Splice the renamed body onto the front of the pending deque.
        for g in body.into_iter().rev() {
            self.predicates.push_front(g);
        }
        Flow::Proceed
    }

    /// The dispatch fallback to DB-resident clauses (ADR-0025, stage 1) —
    /// code-in-DB's execution half. Runs after the static builtins miss (the
    /// session store retired as a dispatch source — ADR-0048, stage 3):
    ///
    /// 1. Resolve the head name through the session ident table's forward
    ///    map (read-only — an unrecorded name has no entity, so no stored
    ///    clauses; derivation would mint a phantom). Reserved names resolve
    ///    to their pinned derivation — which is exactly where the loader
    ///    stores a reserved entry's clauses (pass 1 pins reserved heads to
    ///    the derivation, ADR-0023(c)), so a reserved head reaches its stored
    ///    clauses here the moment the static table has no arm at its
    ///    (name, arity): `ord.lt`/2 and `ord.gt`/2, the DB-resident wrapper
    ///    readings of the ordering case values (ADR-0038).
    /// 2. Read the entity's `predicate()` attr values from the session checkout
    ///    (EAVT order — deterministic) and keep those whose stored param
    ///    count equals the call arity. Zero → `None`, the miss proceeds
    ///    unchanged (the (name, arity) convention — a value-arity call on a
    ///    predicate entity misses exactly like a builtin's).
    /// 3. The ordered multi-clause search (ADR-0048, stage 2): the first
    ///    matching clause splices through `call_clause` and — more clauses
    ///    remaining — yields `Flow::Choice(Cont::DbClauses)`; the fork
    ///    machinery (T1.4) installs the alternative, one parked child per
    ///    remaining clause. Clause-index order is the outermost ordering
    ///    key; the schedule is the deterministic non-contractual one
    ///    (ADR-0045 decision 5). Recursion is free — the spliced body's
    ///    calls dispatch again through here.
    ///
    /// No caching in this slice: reconstruction is deterministic, and the
    /// bytecode cache (ADR-0007, source-hash keyed) is a later layer. The
    /// `test()` attr is dispatch-inert — it stays the test runner's domain.
    fn db_clauses(&mut self, head: &str, arity: usize) -> Option<Vec<Value>> {
        let entity = self.idents.resolve(head)?;
        let predicate_attr = crate::idents::PREDICATE;
        let stored = self.view.attr_values(entity, predicate_attr);
        let matching: Vec<Value> = stored
            .into_iter()
            .filter(|v| builtins::stored_clause_arity(v) == Some(arity))
            .collect();
        if matching.is_empty() {
            None
        } else {
            Some(matching)
        }
    }

    /// Run the ordered multi-clause search (ADR-0048, stage 2). Fresh entry
    /// (`cont == None`) walks the clauses in index order; the first whose
    /// head unifies against the call args splices and — more clauses
    /// remaining — yields `Flow::Choice(Cont::DbClauses)` for the fork
    /// machinery to install (the generator contract: the first solution
    /// stays with the running task, the alternative forks as a parked
    /// child). Resume walks from the continuation's `next`. Every clause
    /// attempt snapshots the subst and restores it on failure — a failing
    /// head unification is control flow (the call_clause discipline), and
    /// partial bindings must not leak into the next clause's attempt.
    fn call_db_clauses(&mut self, clauses: Vec<Value>, args: &[Term], cont: Option<&Cont>) -> Flow {
        let start = match cont {
            Some(Cont::DbClauses { next, .. }) => *next,
            _ => 0,
        };
        for (i, stored) in clauses.iter().enumerate().skip(start) {
            let before = self.subst.clone();
            let clause = match builtins::stored_clause_body(self, stored) {
                Ok((params, body, capture_slots, captures)) => Term::Clause {
                    head: None,
                    params,
                    body,
                    capture_slots,
                    captures,
                },
                Err(e) => return Flow::Throw(e),
            };
            if matches!(self.call_clause(&clause, args), Flow::Proceed) {
                return if i + 1 < clauses.len() {
                    Flow::Choice(Cont::DbClauses {
                        clauses: clauses.clone(),
                        next: i + 1,
                    })
                } else {
                    Flow::Proceed
                };
            }
            self.subst = before;
        }
        Flow::Fail
    }

    /// Advance the stream by one step: run predicates until a solution, a failure
    /// that exhausts all choicepoints, or a throw. On re-entry after a
    /// solution, resume by *backtracking* — re-running the exhausted predicate
    /// deque would spuriously re-solve.
    /// One enumeration step. Crate-visible: the collection machinery
    /// (`collect_while`) drives it solution-by-solution with per-solution
    /// interception (append/carry/stop/cancel), which `for_each_solution`'s
    /// exhaustive callback cannot express.
    pub(crate) fn step(&mut self) -> Step {
        crate::perf::count::solver_step();
        if self.resuming {
            match self.backtrack() {
                Backtrack::Exhausted => return Step::Fail,
                Backtrack::Thrown(v) => return Step::Thrown(v),
                Backtrack::Cancelled => return Step::Cancelled,
                Backtrack::Parked => return Step::Parked,
                Backtrack::Resumed => {}
            }
        }
        self.resuming = true;
        loop {
            // Run phase: consume pending predicates in order.
            let mut failed = false;
            'run: while let Some(predicate) = self.predicates.pop_front() {
                match predicate {
                    Predicate::Conj(gs) => {
                        // splice: flat conjunction, sequential order
                        for g in gs.into_iter().rev() {
                            self.predicates.push_front(g);
                        }
                    }
                    Predicate::IfElse {
                        try_predicates,
                        then_predicates,
                        else_predicates,
                    } => {
                        // The soft cut (language.md): snapshot the state as
                        // of the IfElse (O(1) im clone) — the guard rewinds
                        // to it before deciding — push the guard
                        // choicepoint, then splice `try ++ [Witness] ++
                        // then`. The witness sits AFTER the try predicates: it
                        // runs iff the try conjunction succeeded for that
                        // candidate, recording THIS execution's owner serial
                        // before the then block runs (so suppression never
                        // depends on the then block succeeding, and the
                        // per-execution serial keeps nested IfElse witnesses
                        // — other serials — from ever reaching this guard).
                        // The try generator's
                        // choicepoint records `[Witness, then…, rest…]` as
                        // its pending predicates, so the marker re-runs per
                        // candidate on backtracking. Then-block generators
                        // record ordinary choicepoints ABOVE the guard, so
                        // DFS gives the soft-cut shape for free: every try
                        // candidate drives a full DFS of the then block
                        // before the next; when try's alternatives exhaust,
                        // the guard pops. An empty try block is one trivial
                        // candidate (`Conj([])` precedent): the witness runs
                        // immediately, then runs, else suppressed.
                        let owner = self.next_witness;
                        self.next_witness += 1;
                        let before = self.subst.clone();
                        // The guard's CP snapshot is the pending predicates as of
                        // the IfElse; the ACTIVE deque KEEPS them — the
                        // splice lands on the FRONT, so the run continues
                        // through the predicates after the IfElse once the
                        // try/witness/then prefix completes (a solution
                        // fires only after those ran too). On guard pop the
                        // restore rewinds to exactly this deque, and the
                        // else block splices in front of the same remaining
                        // predicates — else runs at the IfElse's position.
                        let remaining = self.predicates.clone();
                        let subst = before;
                        self.push_choicepoint(
                            remaining,
                            subst,
                            Resume::IfElseGuard {
                                else_predicates,
                                owner,
                            },
                        );
                        for g in then_predicates.into_iter().rev() {
                            self.predicates.push_front(g);
                        }
                        self.predicates.push_front(Predicate::Witness { owner });
                        for g in try_predicates.into_iter().rev() {
                            self.predicates.push_front(g);
                        }
                    }
                    Predicate::Witness { owner } => {
                        self.witness_seen.insert(owner);
                    }
                    Predicate::Yield => {
                        // Internal marker (never in stored IR): the serviced-
                        // send boundary (ADR-0045 decision 2) — run_task
                        // parks the task and steps the ready tasks before
                        // resuming it. Deterministic — no dispatch, no
                        // choicepoint. The pending deque still has work (the
                        // continuation after the resume point), so the flag
                        // clears: the task's next step CONTINUES the run
                        // loop rather than backtracking (resuming=true means
                        // "the last step ended at a solution").
                        self.resuming = false;
                        return Step::Yield;
                    }
                    Predicate::HandlerExit { receiver } => {
                        // Internal marker (never in stored IR): the send path
                        // splices it after a committed handler body; running
                        // it ends that body execution's servicing exclusion,
                        // so the continuation after the resume point — the
                        // provide body's own code — finds the receiver again
                        // (ADR-0044 decision 1). Backtracking into the body
                        // re-enters through choicepoints whose servicing
                        // snapshots re-carry the exclusion (restored by
                        // `pop_choicepoint`), so delegation inside re-entered
                        // solutions still skips self. The guard matches the
                        // TOP of the stack: nested delegation pops its own id
                        // only. Deterministic — no dispatch, no choicepoint.
                        if self.servicing.last() == Some(&receiver) {
                            self.servicing.pop();
                        }
                        if self.group_frames.last().map(|(r, _)| *r) == Some(receiver) {
                            if let Some((_, prev)) = self.group_frames.pop() {
                                self.group_token = prev;
                            }
                        }
                    }
                    Predicate::Provide {
                        pattern,
                        handler_body,
                        body,
                    } => {
                        // The dynamic-scope effect handler (language.md
                        // § Dynamic Scope, ADR-0034/0044): push the extent
                        // choicepoint FIRST (its receivers snapshot is the
                        // pre-registration stack — its pop deregisters), then
                        // register the receiver, then splice body ++ exit
                        // marker (the marker handles forward completion — a
                        // send after the provide call is out of the extent;
                        // ADR-0044 decision 2). Backtrack/unwind past the form
                        // restore the pre-registration snapshot; re-entry
                        // through body choicepoints restores the registration.
                        // Deterministic at entry — no dispatch, no choicepoint
                        // of its own; the receiver persists across events
                        // (unlike the consumed catch), and skip-self while its
                        // handler runs is the servicing exclusion's job.
                        let id = self.next_receiver;
                        self.next_receiver += 1;
                        let (predicates, subst) = (self.predicates.clone(), self.subst.clone());
                        self.push_choicepoint(predicates, subst, Resume::ProvideBody);
                        self.receivers.push_back(Receiver {
                            id,
                            pattern,
                            handler_body,
                        });
                        // Body ++ ProvideExit, built back-to-front: the
                        // marker lands BEHIND the body.
                        self.predicates
                            .push_front(Predicate::ProvideExit { receiver: id });
                        for g in body.into_iter().rev() {
                            self.predicates.push_front(g);
                        }
                    }
                    Predicate::ProvideExit { receiver } => {
                        // Internal marker (never in stored IR): spliced by
                        // the Provide arm after the body; running it
                        // deregisters the receiver — forward completion ends
                        // the extent (ADR-0044 decision 2), so a send later
                        // in the same conjunction does not find it. Innermost
                        // check: nested provides exit LIFO. Re-entry through
                        // backtracking restores the registration via the body
                        // choicepoints' receiver snapshots.
                        if self.receivers.back().map(|r| r.id) == Some(receiver) {
                            self.receivers.pop_back();
                        }
                    }
                    Predicate::Catch {
                        pattern,
                        handler_body,
                        body,
                    } => {
                        // The dynamic-scope handler (language.md § Dynamic
                        // Scope): snapshot the catch-entry state (O(1) im
                        // clone), push the Catch choicepoint, then splice
                        // the body onto the front (the IfElse arm's splice,
                        // minus the witness). The CP is consumed at unwind —
                        // one event per catch: a throw in the predicates AFTER the
                        // catch is out of its dynamic scope (bubbles outward);
                        // an outer generator re-running the body re-pushes a
                        // fresh CP. The unwind restores this snapshot before
                        // unifying, so body-side bindings made before the
                        // throw are discarded (ISO catch/3's reading) and the
                        // handler runs in the catch-entry state; the pattern's
                        // vars are the enclosing scope's own live ids (no
                        // fresh rename — sound because every event runs
                        // through a fresh catch execution whose entry subst
                        // has the pattern vars unbound again). Ordinary
                        // backtracking past an exhausted body restores and
                        // keeps popping: the catch contributes nothing further
                        // (it is not a generator). Deterministic at entry —
                        // no dispatch.
                        let (predicates, subst) = (self.predicates.clone(), self.subst.clone());
                        self.push_choicepoint(
                            predicates,
                            subst,
                            Resume::Catch {
                                pattern,
                                handler_body,
                            },
                        );
                        for g in body.into_iter().rev() {
                            self.predicates.push_front(g);
                        }
                    }
                    Predicate::Define { name, clause } => {
                        // Stage 3 (ADR-0048): the definition transacts — one
                        // boundary-internal command in ADR-0049's shape (the
                        // clause value stamped as the command, cancellation
                        // observed first, ADR-0044 decision 7; never rolled
                        // back by backtracking; binds no variables — the
                        // clause carries its own scope, calls alpha-rename it
                        // fresh). Succeeds with exactly one solution.
                        if self.observe_deadline() {
                            return Step::Cancelled;
                        }
                        match self.define_transact(&name, &clause) {
                            Ok(()) => {}
                            Err(v) => match self.unwind_throw(v) {
                                Backtrack::Resumed => {}
                                Backtrack::Thrown(v) => return Step::Thrown(v),
                                Backtrack::Cancelled => return Step::Cancelled,
                                // unreachable (unwind_throw neither exhausts nor parks), kept total
                                Backtrack::Exhausted | Backtrack::Parked => {}
                            },
                        }
                    }
                    Predicate::Call { head, args } => {
                        // Snapshot before the call (O(1) im clones): a
                        // choicepoint must rewind to the state as it was
                        // BEFORE the builtin bound anything, or the resumed
                        // generator would re-unify against its own first
                        // solution; and the pending-deque snapshot is the
                        // birth continuation a Choice's fork installs (the
                        // subst snapshot alone would let a DB-clause fork
                        // inherit the first clause's spliced body —
                        // ADR-0048 stage 2). Non-choice calls just drop the
                        // snapshots.
                        let before = self.subst.clone();
                        let pending = self.predicates.clone();
                        match self.dispatch(&head, &args, None) {
                            Flow::Proceed => {}
                            Flow::Fail => {
                                failed = true;
                                break 'run;
                            }
                            Flow::Cancelled => return Step::Cancelled,
                            Flow::Choice(cont) => {
                                // The fork point (T1.4, ADR-0045 decision 1):
                                // sibling solutions of one goal are the
                                // concurrent units — the alternative forks a
                                // parked child task; see `fork_alternative`.
                                self.fork_alternative(&head, &args, cont, before, pending);
                            }
                            Flow::Throw(v) => match self.unwind_throw(v) {
                                // Caught: the handler body is spliced onto the
                                // restored deque — fall back into the run loop
                                // and execute it (the predicates after the catch sit
                                // behind it).
                                Backtrack::Resumed => {}
                                Backtrack::Thrown(v) => return Step::Thrown(v),
                                // unreachable (unwind_throw never returns it), kept total
                                Backtrack::Cancelled => return Step::Cancelled,
                                // unreachable: unwind never parks (its fork arm
                                // cancels, it never backtracks into one)
                                Backtrack::Parked => unreachable!("unwind never parks"),
                                Backtrack::Exhausted => {
                                    unreachable!("unwind_throw never returns Exhausted")
                                }
                            },
                        }
                    }
                }
            }
            if !failed {
                return Step::Solution;
            }
            // Backtrack: most recent choicepoint first (restore subst +
            // pending predicates), re-entering its generator.
            match self.backtrack() {
                Backtrack::Exhausted => return Step::Fail,
                Backtrack::Thrown(v) => return Step::Thrown(v),
                Backtrack::Cancelled => return Step::Cancelled,
                Backtrack::Parked => return Step::Parked,
                Backtrack::Resumed => continue,
            }
        }
    }

    /// Pop choicepoints until a generator resumes, the stack empties, or a
    /// throw surfaces. Restores subst + pending predicates per choicepoint. An
    /// IfElseGuard decides on pop: its own owner's witness suppresses
    /// else (keep popping outward); otherwise splice the else block. A
    /// resumed generator's throw routes through `unwind_throw` (the second
    /// unwind entry point — the same handler search as a builtin throw).
    fn backtrack(&mut self) -> Backtrack {
        loop {
            let Some(cp) = self.pop_choicepoint() else {
                return Backtrack::Exhausted;
            };
            self.predicates = cp.predicates;
            self.subst = cp.subst;
            match cp.resume {
                Resume::Catch { .. } => {
                    // Ordinary backtracking past an exhausted catch body: the
                    // CP was never consumed by an unwind (a caught throw pops
                    // it during unwind, so a caught throw never reaches this
                    // arm). The catch is not a generator — it contributes
                    // nothing further; keep popping outward.
                    continue;
                }
                Resume::ProvideBody => {
                    // Ordinary backtracking past an exhausted provide body:
                    // contributes nothing further (the provide is not a
                    // generator). The receiver deregistration already
                    // happened in pop_choicepoint's truncation — this pop IS
                    // the extent boundary (ADR-0044 decision 2). Keep popping
                    // outward.
                    continue;
                }
                Resume::IfElseGuard {
                    else_predicates,
                    owner,
                } => {
                    // Load-bearing guard invariant: the decision reads ONLY
                    // this guard's own owner serial — inserted by witnesses
                    // spliced by THIS IfElse execution (serials are
                    // per-execution and never reused, so no other construct
                    // — a nested IfElse, an embedded enumeration — can write
                    // it). The guard pops only after all choicepoints above
                    // it exhaust, predicates after the IfElse cannot have run yet
                    // (they sat behind it on the deque), else-block predicates run
                    // only after the guard has popped, and the witness set
                    // needs no checkpointing around embedded enumeration (see
                    // `for_each_solution`). Nested IfElse composes: an inner
                    // IfElse is an outer try-block predicate — when it SUCCEEDS,
                    // the outer witness runs too and suppresses the outer
                    // else; when it FAILS (its own then+else failed after its
                    // try succeeded), only the INNER serial is marked and the
                    // outer else correctly runs (the witness-leak regression).
                    //
                    // T1.4: the guard CP is CLONED into every forked branch
                    // (forks snapshot the stack), but the else decision
                    // belongs to the IfElse EXECUTION, not to a branch —
                    // exactly one branch (the first to reach a clone on the
                    // way out — under the base policy, the last alternative's
                    // task) decides and records the owner in the SHARED
                    // `guard_decided` set; every later clone pop contributes
                    // nothing. The shared witness set makes the decision
                    // read all branches' candidates (branches insert their
                    // own witnesses as they run).
                    if self.guard_decided.contains(&owner) {
                        // Another branch already decided this IfElse:
                        // contribute nothing; keep popping outward.
                        continue;
                    }
                    self.guard_decided.insert(owner);
                    if self.witness_seen.remove(&owner) {
                        // The try block produced at least one candidate:
                        // else is suppressed — even if the then block then
                        // failed for every candidate (the witness ran
                        // before then did). The IfElse is spent; keep
                        // popping outward. (The predicates/subst restore above is
                        // wasted work when suppressing — harmless; the
                        // remove also consumes the entry.)
                        continue;
                    }
                    // Zero try candidates: splice the else block onto the
                    // restored deque (bindings as of the IfElse — no try
                    // bindings exist). The guard re-pushes on every pass,
                    // so else re-runs per outer solution when try is empty.
                    for g in else_predicates.into_iter().rev() {
                        self.predicates.push_front(g);
                    }
                    return Backtrack::Resumed;
                }
                Resume::Fork { child } => {
                    // Ordinary backtracking into a fork boundary (T1.4):
                    // this task's own alternative is spent — the parked
                    // child IS the next branch DFS would take. Park directly
                    // BELOW the child in the table: the LIFO base policy
                    // then drives the child's whole chain (everything it
                    // forks parks above it) before this task resumes
                    // popping — the DFS order, restated as table positions.
                    // (The child is live here: a throw would have cancelled
                    // it through this CP's unwind arm, and its chain dying
                    // leaves this task as the table top.)
                    let parked = self.capture_task();
                    let pos = self
                        .tasks
                        .iter()
                        .position(|t| t.id == child)
                        .unwrap_or(self.tasks.len());
                    self.tasks.insert(pos, parked);
                    return Backtrack::Parked;
                }
                Resume::Builtin { head, args, cont } => {
                    // Snapshot BEFORE the resume dispatch binds — the same invariant
                    // the run loop enforces with its `before` clone. A choicepoint
                    // recorded after the resume bound its Nth solution would make the
                    // N+1th revisit re-unify against the still-bound output var and
                    // silently drop every later solution. `pending` is the restored
                    // continuation captured before the resume dispatch — a DB-clause
                    // resume splices the next clause's body onto the deque, and the
                    // fork's child must start from the clean continuation (generators
                    // splice nothing, so for them this is the deque they always forked
                    // with).
                    let pending = self.predicates.clone();
                    let before = self.subst.clone();
                    match self.dispatch(&head, &args, Some(&cont)) {
                        Flow::Proceed => return Backtrack::Resumed, // exhausted cleanly
                        Flow::Fail => continue,                     // backtrack further out
                        Flow::Cancelled => return Backtrack::Cancelled,
                        Flow::Choice(next) => {
                            // The birth re-entry's next alternative forks a
                            // sibling child (T1.4) — no choicepoint is
                            // pushed: this task keeps exactly its one
                            // alternative, the sibling takes the next.
                            self.fork_alternative(&head, &args, next, before, pending);
                            return Backtrack::Resumed;
                        }
                        Flow::Throw(v) => return self.unwind_throw(v),
                    }
                }
            }
        }
    }

    /// The single unwind path for a throw (phase ④), called from both throw
    /// sites: `step()`'s Call arm (a builtin threw) and `backtrack()`'s
    /// resumed-generator throw. Pop choicepoints one at a time, restoring
    /// each one's predicates + subst BEFORE consulting it:
    ///
    /// - `Resume::Catch` → match the receiver head against the thrown value
    ///   via `receiver_head_matches` — exact unification for ordinary heads,
    ///   type-member matching for heads naming a schema (ADR-0034), either
    ///   way directly, no renaming: the pattern's VarIds are
    ///   the enclosing scope's live ids, so a successful unify's bindings are
    ///   visible to the handler body AND to the predicates after the catch block.
    ///   Unify succeeds → splice the handler body onto the restored deque and
    ///   return `Resumed` (the run loop continues; control resumes after the
    ///   catch block). Unify fails → keep popping (shape/arity mismatch is
    ///   "no match" — the unification reading, ADR-0016 §7; bubble up).
    ///   The CP is popped either way — one event per catch.
    /// - Anything else (`Builtin`, `IfElseGuard`) → keep popping: unwinding
    ///   discards ordinary CPs and IfElseGuards alike — else blocks never run
    ///   for a thrown-over try (a throw is abortive, not a failure).
    ///
    /// Stack exhausted → root throw: the caller returns `Step::Thrown(v)` /
    /// `Backtrack::Thrown(v)` exactly as before phase ④ (the REPL is the
    /// boundary — it wraps in `db.error.unhandled`, ADR-0022(h)). Restoration
    /// order note: each pop restores before consulting, so a caught throw
    /// leaves the machine in the matching catch's entry state — inner
    /// continuations between an unmatched inner catch and the matching outer
    /// one are discarded (the ISO continuation reading) — and a non-caught
    /// throw leaves the outermost restored state. The witness set needs no
    /// attention: serials are per-execution, never reused; leftover entries
    /// from caught throws are harmless and cleared by the next `ask`.
    fn unwind_throw(&mut self, v: Value) -> Backtrack {
        loop {
            let Some(cp) = self.pop_choicepoint() else {
                return Backtrack::Thrown(v);
            };
            self.predicates = cp.predicates;
            self.subst = cp.subst;
            // An unmatched use's bubble (ADR-0044 decision 4) services no
            // catch: the reserved marker passes every receiver — catches
            // serve throws, provides serve sends, the channels stay separate
            // under the taxonomy. The truncations pop_choicepoint performed
            // on the way past are correct: the bubble aborts every body it
            // crosses, provides included.
            if is_unmatched_use(&v) {
                continue;
            }
            match cp.resume {
                Resume::Catch {
                    pattern,
                    handler_body,
                } => {
                    if self.receiver_head_matches(&pattern, &v) {
                        // Caught: splice the handler body onto the FRONT of
                        // the restored deque — the predicates after the catch sit
                        // behind it, so control resumes after the catch block
                        // (language.md's resume-point contract).
                        for g in handler_body.into_iter().rev() {
                            self.predicates.push_front(g);
                        }
                        return Backtrack::Resumed;
                    }
                    // No match: keep popping (the CP is consumed — one event
                    // per catch).
                }
                Resume::Fork { child } => {
                    // Unwinding past a fork boundary (T1.4, ADR-0011
                    // decision 5): the alternative the child carries dies
                    // with the throw — the DFS choicepoint-pop discard
                    // reading, made structural. The child's whole descendant
                    // subtree cancels silently; the unwind keeps popping
                    // (outer forks' children cancel the same way, until a
                    // matching catch stops the unwind — everything below it
                    // dies, nothing above it is touched).
                    self.cancel_subtree(child);
                }
                Resume::Builtin { .. } | Resume::IfElseGuard { .. } | Resume::ProvideBody => {}
            }
        }
    }

    /// Receiver-head matching (ADR-0034): does `pattern` — a catch/provide
    /// handler head — select this event, `v` the thrown value? A box-pattern
    /// head naming a schema (an entity carrying `db.schema(db.schema())`,
    /// the metaclass witness ADR-0016 gives `db.error`) matches by **family
    /// membership**: `v` must be a box whose head entity reaches that schema
    /// through the schema graph (`schema_family_member` below), and the
    /// head's single slot — `catch(db.error(err):: …)` — unifies with the
    /// whole thrown value; a zero-slot head is a pure filter; two or more
    /// slots never match (a schema is not a constructor). Head matching
    /// tests provenance, not conformance: a shape-violating case box is
    /// still a family member — strict conformance is `type.check`'s
    /// question, spelled in the handler body. Every other head — a
    /// non-schema ident or a bare variable — is the exact unification
    /// pattern it always was (ADR-0016 §7). The membership reads are pure
    /// reads of the session snapshot, so receiver selection stays
    /// snapshot-deterministic and the family is open: a case transacted at
    /// runtime is catchable the moment its edges land.
    fn receiver_head_matches(&mut self, pattern: &Term, v: &Value) -> bool {
        let Term::Box { head, items } = pattern else {
            return unify_term_value(&mut self.subst, pattern, v);
        };
        // A 3-item `db.command.commit(tx, cmd, batch)` policy scope also
        // interposes on a grouped 4-item send: it unifies the commit's
        // first three slots and lets the token travel as context (ADR-0265).
        if items.len() == 3 && self.idents.name(head) == Some("db.command.commit") {
            let d = deref_value(&self.subst, v);
            if let ValueData::Box { id, items: vitems } = &*d.0 {
                if *id == *head && vitems.len() == 4 {
                    let trunk =
                        Value::box_(*id, vitems.iter().take(3).cloned().collect::<Vec<_>>());
                    return unify_term_value(&mut self.subst, pattern, &trunk);
                }
            }
        }
        if !self.is_schema_entity(*head) {
            return unify_term_value(&mut self.subst, pattern, v);
        }
        if items.len() > 1 {
            return false; // a schema head is not a constructor: 0 or 1 slots
        }
        let crate::value::ValueData::Box { id, .. } = &*deref_value(&self.subst, v).0 else {
            return false; // only a box has a head entity whose membership could match
        };
        if !self.schema_family_member(*id, *head) {
            return false;
        }
        match items.first() {
            Some(slot) => unify_term_value(&mut self.subst, slot, v),
            None => true,
        }
    }

    /// Is `entity` a schema? The witness is the metaclass edge
    /// `db.schema(entity, db.schema())` — the same datom ADR-0016 gives
    /// `db.error` ("the enum is a schema") and the glossary gives the
    /// metaschema itself (the self-membership fixed point).
    fn is_schema_entity(&self, entity: uuid::Uuid) -> bool {
        let metaschema = Value::box_(crate::idents::DB_SCHEMA, Vec::new());
        self.view
            .attr_values(entity, crate::idents::DB_SCHEMA)
            .iter()
            .any(|v| v == &metaschema)
    }

    /// Does `entity` reach `schema` through the schema graph? First step:
    /// `db.schema` membership or `db.schema.extends` edges out of `entity`
    /// (an enum case carries just the `db.schema` edge — reading both here
    /// means either edge matches); further steps:
    /// extends edges only — the inheritance edge, "membership is transitive
    /// through extends" (database.md § Types), so a sub-enum's cases reach
    /// the root enum. Cycle-safe (visited set); an edge value is an entity
    /// ref (a 0-item box), and any box value contributes its head id.
    pub(crate) fn schema_family_member(&self, entity: uuid::Uuid, schema: uuid::Uuid) -> bool {
        let mut frontier = vec![entity];
        let mut visited = HashSet::from([entity]);
        // (edges read from the running task's view — snapshot-pure)
        let mut first = true;
        while let Some(node) = frontier.pop() {
            let mut edges = self
                .checkout
                .attr_values(node, crate::idents::DB_SCHEMA_EXTENDS);
            if first {
                edges.extend(self.view.attr_values(node, crate::idents::DB_SCHEMA));
                first = false;
            }
            for edge in edges {
                let crate::value::ValueData::Box { id, .. } = &*edge.0 else {
                    continue; // not an entity ref — no id to walk or match
                };
                if *id == schema {
                    return true;
                }
                if visited.insert(*id) {
                    frontier.push(*id);
                }
            }
        }
        false
    }

    /// Enumerate `predicates` to exhaustion against checkpointed machine state,
    /// invoking `f` once per solution with the machine as of that solution
    /// (the caller materializes what it needs from `subst` before the next
    /// step advances state). This is the phase-③ substrate for the collect
    /// builtins — the first way an *embedded* predicate enumerates to exhaustion
    /// (`Solutions`/`step` are top-level only).
    ///
    /// An `ask`-equivalent reset: `resuming` is set to `false` at entry — a
    /// plain save/restore would leave the inherited `true` in place, the
    /// first `step()` would backtrack into the empty choicepoint stack, and
    /// every collect would return `[]`. Restores predicates, choicepoints, subst,
    /// and `resuming` on every exit path; a throw inside propagates as `Err`
    /// (after restore). `emitted` is intentionally NOT checkpointed — `log`
    /// output stays in global evaluation order.
    ///
    /// The witness set needs no checkpointing: an IfElse executed inside the
    /// enumeration allocates its own owner serial (per-execution, never
    /// reused), so its witnesses land on entries no outer guard can read —
    /// the pollution case (an embedded enumeration convincing an outer
    /// else-guard that its try succeeded) is structurally impossible.
    /// Guards popped inside the enumeration consume their entries normally;
    /// a throw may leave an entry behind, which is harmless (the serial is
    /// never reused) and cleared by the next `ask`. Nested collects recurse
    /// `for_each_solution` on the native Rust stack — a documented prototype
    /// limit (the clause-call path avoids native recursion via the deque;
    /// embedded enumeration inherently nests). Depth = comprehension
    /// nesting depth, fine for v1.
    /// Drive an embedded predicate list to quiescence, capturing every
    /// solution's interest-term bindings (T1.4). This is the collect
    /// family's producer drive: the CALLER's execution state is checkpointed,
    /// the producer is installed as the running task's pending predicates,
    /// and the SCHEDULER runs — the producer's generator alternatives fork
    /// parked child tasks (ADR-0045 decision 1) whose solutions land in this
    /// drive's sink, slotting by branch (decision 4: lexicographic branch
    /// order is DFS order, so input order holds regardless of completion
    /// order). Returns the captures sorted by branch; the owning builtin
    /// applies its own per-slot filters.
    ///
    /// The checkpoint discipline is the historical one, extended: predicates,
    /// choicepoints, subst, resuming, the servicing exclusion, the receiver
    /// stack (dynamic scope crosses embedded enumerations — a `use` inside a
    /// collect body must find outer receivers — but neither the exclusion nor
    /// a body-registered receiver may leak past the drive), and the cancel
    /// flag (a cancelled PRODUCER must not cancel its COLLECTOR). The view
    /// (read snapshot) is the running task's and does not change across the
    /// drive — the producer forks inherit it at fork time.
    pub(crate) fn for_each_solution(
        &mut self,
        predicates: Vec<Predicate>,
        interest: Vec<Term>,
    ) -> Result<Vec<(Vec<u32>, Vec<Option<Value>>)>, Value> {
        let saved_predicates = std::mem::replace(&mut self.predicates, predicates.into());
        let saved_choicepoints = std::mem::take(&mut self.choicepoints);
        let saved_subst = self.subst.clone();
        let saved_resuming = self.resuming;
        let saved_servicing = std::mem::take(&mut self.servicing);
        let saved_group_token = self.group_token.take();
        let saved_group_frames = std::mem::take(&mut self.group_frames);
        let saved_receivers = self.receivers.clone();
        let saved_cancel = self.cancel;
        let saved_env_unix = self.env_unix;
        // A top-level enumeration (the glossary test runner's direct
        // for_each_solution, ADR-0231) snapshots the ambient second the same
        // way begin_query does; a nested collect inside a live query keeps
        // its outer pass's seed, and a blocked handler context stays
        // unavailable.
        if self.env_unix.is_none() && !self.env_blocked {
            self.env_unix = Some(
                self.env_pass
                    .unwrap_or((crate::ids::now_ms() / 1000) as i64),
            );
        }
        let saved_witness_seen = std::mem::take(&mut self.witness_seen);
        let saved_guard_decided = std::mem::take(&mut self.guard_decided);
        let saved_next_witness = self.next_witness;
        // The running task's IDENTITY fields ride the checkpoint too: the
        // drive loads parked tasks (mutating id/branch/virgin/sink/view),
        // and the caller must resume as exactly the task it was.
        let saved_id = self.task_id;
        let saved_branch = self.task_branch.clone();
        let saved_virgin = self.task_virgin;
        let saved_sink = self.task_sink;
        let saved_view = self.shared_view();
        self.resuming = false;
        let sink = self.next_sink;
        self.next_sink += 1;
        self.drives.push(Drive {
            sink,
            root: false,
            interest,
            deadline: self.armed_deadline,
            captured: Vec::new(),
            thrown: None,
            cancelled: false,
        });
        // The running task becomes this drive's agent: its pending predicates
        // are the producer body, and its solutions belong to the collect
        // drive. Parked into the table under the collect sink, the scheduler
        // runs it exactly like any other task (its forks inherit the sink);
        // the branch path it carries is the collector's own, which is the
        // DFS position of the producer's inline solutions. The caller's real
        // state is restored after quiescence below.
        self.task_sink = sink;
        let agent = self.capture_task();
        self.tasks.push(agent);
        self.drive(sink, &|_| false);
        let drive = self.drives.pop().expect("drive stack underflow");
        self.predicates = saved_predicates;
        self.choicepoints = saved_choicepoints;
        self.subst = saved_subst;
        self.resuming = saved_resuming;
        self.servicing = saved_servicing;
        self.group_token = saved_group_token;
        self.group_frames = saved_group_frames;
        self.receivers = saved_receivers;
        self.cancel = saved_cancel;
        self.env_unix = saved_env_unix;
        self.witness_seen = saved_witness_seen;
        self.guard_decided = saved_guard_decided;
        self.next_witness = saved_next_witness;
        self.task_id = saved_id;
        self.task_branch = saved_branch;
        self.task_virgin = saved_virgin;
        self.task_sink = saved_sink;
        self.view = saved_view;
        debug_assert!(
            self.tasks.iter().all(|t| t.sink != sink),
            "drive quiescence left tasks behind"
        );
        if let Some(v) = drive.thrown {
            // A producer's unmatched throw: the drive's remaining tasks were
            // cancelled at record time; the caller re-raises through the
            // ordinary Flow::Throw path (the DFS contract — a body throw
            // propagates out of the enumeration).
            return Err(v);
        }
        if drive.cancelled {
            // The producer died at an effect boundary (flag or past
            // deadline): silent — the collector completes with partial
            // results via the cancellation sentinel, which every caller
            // converts to `Flow::Cancelled` (ADR-0011 decision 3; the
            // collector itself is NOT cancelled — the flag was restored).
            return Err(cancelled_marker());
        }
        let mut captured = drive.captured;
        captured.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(captured
            .into_iter()
            .map(|(branch, sunk)| match sunk {
                Sunk::Root(_) => unreachable!("collect drives never capture root solutions"),
                Sunk::Vars(values) => (branch, values),
            })
            .collect())
    }

    fn collect_solution(&self) -> Solution {
        let mut bindings = Vec::with_capacity(self.named.len());
        for (name, id) in &self.named {
            let v = match self.subst.get(id) {
                // deep resolve: structures may hold vars bound by later
                // predicates in the conjunction (`a = foo(b, b), b = 2` must
                // report `a = foo(2, 2)`)
                Some(bound) => resolve_value(&self.subst, bound),
                None => Value::var(name.clone()),
            };
            bindings.push((name.clone(), v));
        }
        Solution { bindings }
    }
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

/// Is `v` the unmatched-use bubble marker? (ADR-0044 decision 4 — the
/// reserved tag: the pinned derivation of an engine-reserved name, carrying
/// the sent predicate in slot 0. `unwind_throw` never services it with a
/// catch; the root boundary unwraps it via [`unmatched_use_payload`].)
fn is_unmatched_use(v: &Value) -> bool {
    matches!(
        &*v.0,
        crate::value::ValueData::Box { id, items }
            if *id == crate::idents::id("db.unhandled.use") && items.len() == 1
    )
}

/// The unmatched-use bubble marker (ADR-0044 decision 4): a reserved-tag box
/// carrying the sent predicate in slot 0.
fn unmatched_use_marker(sent: Value) -> Value {
    Value::box_(crate::idents::id("db.unhandled.use"), vec![sent])
}

/// The cancellation sentinel (T1.3): how [`Machine::for_each_solution`] and
/// the collect machinery report a cancelled task to their builtin callers —
/// a reserved-tag box (the unmatched-use marker's discipline), never
/// user-visible: every caller converts it to [`Flow::Cancelled`] (silent
/// task termination), never to a catch-serviced throw.
pub(crate) fn cancelled_marker() -> Value {
    Value::box_(crate::idents::id("db.cancelled"), vec![])
}

/// Is `v` the cancellation sentinel?
pub(crate) fn is_cancelled(v: &Value) -> bool {
    matches!(
        &*v.0,
        crate::value::ValueData::Box { id, items }
            if *id == crate::idents::id("db.cancelled") && items.is_empty()
    )
}

/// Is `v` the `collect.stop` completion escape (ADR-0011 decision 7)? A box
/// headed by the reserved `collect.stop` ident, one slot carrying the final
/// state (deep-resolved at throw time by [`builtins::collect_stop`]).
pub(crate) fn is_collect_stop(v: &Value) -> bool {
    matches!(
        &*v.0,
        crate::value::ValueData::Box { id, items }
            if *id == crate::idents::id("collect.stop") && items.len() == 1
    )
}

/// The root boundary's view of a thrown value (ADR-0044 decision 4): an
/// unmatched use arrives as the reserved bubble marker — unwrap it so the
/// SENT PREDICATE is what `db.error.unhandled` carries; any other thrown
/// value passes through unchanged.
pub(crate) fn unmatched_use_payload(v: &Value) -> Value {
    if let crate::value::ValueData::Box { id, items } = &*v.0 {
        if *id == crate::idents::id("db.unhandled.use")
            && let Some(sent) = items.front()
        {
            return sent.clone();
        }
    }
    v.clone()
}

/// Alpha-rename an IR term for a clause call (also the collect builtins'
/// rename discipline): every `VarId` in the tree maps
/// to a fresh id via the shared `map` (so co-references stay co-referential),
/// names kept for display. Covers clause data nested anywhere — box items,
/// map entries, nested `Term::Clause` literals.
pub(crate) fn rename_term(map: &mut HashMap<VarId, VarId>, t: &Term) -> Term {
    match t {
        Term::Int(i) => Term::Int(*i),
        Term::Float(f) => Term::Float(*f),
        Term::Str(s) => Term::Str(s.clone()),
        Term::Bytes(b) => Term::Bytes(b.clone()),
        Term::Var { name, id } => Term::Var {
            name: name.clone(),
            id: map.entry(id.clone()).or_insert_with(VarId::fresh).clone(),
        },
        Term::Box { head, items } => Term::Box {
            head: *head,
            items: items.iter().map(|i| rename_term(map, i)).collect(),
        },
        Term::Map { entries } => Term::Map {
            entries: entries
                .iter()
                .map(|(k, v)| (rename_term(map, k), v.as_ref().map(|v| rename_term(map, v))))
                .collect(),
        },
        Term::Clause {
            head,
            params,
            body,
            capture_slots,
            captures,
        } => Term::Clause {
            head: head.as_ref().map(|h| Box::new(rename_term(map, h))),
            params: params.iter().map(|p| rename_term(map, p)).collect(),
            // Capture slots are clause-owned — renamed like params. Captures
            // co-rename through the same map: for a NESTED literal they point
            // at the enclosing tree's variables, which this same map is
            // renaming, so co-reference survives. The ROOT literal's captures
            // are never taken from the renamed copy — call sites read them
            // from the original clause and append them unrenamed (the caller
            // terms are the enclosing scope's live variables, ADR-0033).
            capture_slots: capture_slots.iter().map(|p| rename_term(map, p)).collect(),
            captures: captures.iter().map(|p| rename_term(map, p)).collect(),
            body: body.iter().map(|g| rename_predicate(map, g)).collect(),
        },
    }
}

/// Alpha-rename an IR predicate; nested `Predicate::Define` clauses rename their
/// clause term too, so a definition registered from inside a called clause
/// carries only fresh per-call ids (idempotent under replace semantics).
/// An `IfElse` alpha-renames all three block vectors with the shared map —
/// clause calls rename it like anything else. A `Catch`/`Provide` renames its
/// pattern and both predicate vectors with the shared map: enclosing-scope co-
/// reference is exactly what the shared map preserves (the handler's pattern
/// and body co-refer with the construct's body and the predicates after it —
/// one call-level renaming keeps them co-referential). `Witness`/`HandlerExit`
/// never appear in stored IR (machine-synthesized inside a running splice), so
/// their arms are trivial identities for match totality.
pub(crate) fn rename_predicate(map: &mut HashMap<VarId, VarId>, g: &Predicate) -> Predicate {
    match g {
        Predicate::Call { head, args } => Predicate::Call {
            head: head.clone(),
            args: args.iter().map(|a| rename_term(map, a)).collect(),
        },
        Predicate::Conj(gs) => {
            Predicate::Conj(gs.iter().map(|g| rename_predicate(map, g)).collect())
        }
        Predicate::Define { name, clause } => Predicate::Define {
            name: name.clone(),
            clause: rename_term(map, clause),
        },
        Predicate::IfElse {
            try_predicates,
            then_predicates,
            else_predicates,
        } => Predicate::IfElse {
            try_predicates: try_predicates
                .iter()
                .map(|g| rename_predicate(map, g))
                .collect(),
            then_predicates: then_predicates
                .iter()
                .map(|g| rename_predicate(map, g))
                .collect(),
            else_predicates: else_predicates
                .iter()
                .map(|g| rename_predicate(map, g))
                .collect(),
        },
        Predicate::Witness { owner } => Predicate::Witness { owner: *owner },
        Predicate::Yield => Predicate::Yield,
        Predicate::Catch {
            pattern,
            handler_body,
            body,
        } => Predicate::Catch {
            pattern: rename_term(map, pattern),
            handler_body: handler_body
                .iter()
                .map(|g| rename_predicate(map, g))
                .collect(),
            body: body.iter().map(|g| rename_predicate(map, g)).collect(),
        },
        Predicate::Provide {
            pattern,
            handler_body,
            body,
        } => Predicate::Provide {
            // The Catch arm's discipline: pattern, handler body, and provide
            // body rename with the SHARED map — enclosing-scope co-reference
            // is exactly what one call-level renaming preserves (the
            // handler's pattern co-refers with the provide body's variables
            // and the predicates after the provide call).
            pattern: rename_term(map, pattern),
            handler_body: handler_body
                .iter()
                .map(|g| rename_predicate(map, g))
                .collect(),
            body: body.iter().map(|g| rename_predicate(map, g)).collect(),
        },
        Predicate::HandlerExit { receiver } => Predicate::HandlerExit {
            // Never in stored IR (the Witness discipline): machine-
            // synthesized inside a running send splice; trivial identity for
            // match totality.
            receiver: *receiver,
        },
        Predicate::ProvideExit { receiver } => Predicate::ProvideExit {
            // Same discipline as HandlerExit.
            receiver: *receiver,
        },
    }
}

/// The solution stream returned by [`Machine::ask`]: an iterator over
/// solutions, ending after a `Thrown` is yielded once (an *uncaught* throw
/// unwinds the stream — a throw caught inside the predicate never surfaces, so
/// multi-solution streams continue naturally).
pub struct Solutions<'m> {
    machine: &'m mut Machine,
    done: bool,
    /// The root drive's sink (fixed at ask time — the running task's sink
    /// field changes as the scheduler loads tasks).
    sink: u64,
}

impl<'m> Solutions<'m> {
    /// Drain `log` output emitted since the last drain, in order.
    pub fn take_emitted(&mut self) -> Vec<String> {
        self.machine.emitted.drain(..).collect()
    }

    /// The session reverse-ident table, for rendering values.
    pub fn idents(&self) -> &Idents {
        &self.machine.idents
    }

    /// Park the stream (ADR-0062 decision 5): move its per-query execution
    /// state off the machine's live fields, leaving the machine free for
    /// other asks — an event delivery's handler invocation, a fresh REPL
    /// evaluation. Resume with [`Machine::resume_query`]. Draining `log`
    /// output is the caller's job before parking (the CLI's per-solution
    /// discipline); a parked stream's tasks never run while parked, so they
    /// perform no effects, and on resume they keep their spawn snapshots
    /// per ADR-0045 decision 6 — writes committed while the stream waited
    /// stay invisible to it, exactly as any parked reader's are.
    pub fn park(self) -> ParkedQuery {
        let m = self.machine;
        ParkedQuery {
            subst: std::mem::take(&mut m.subst),
            predicates: std::mem::take(&mut m.predicates),
            choicepoints: std::mem::take(&mut m.choicepoints),
            receivers: std::mem::take(&mut m.receivers),
            servicing: std::mem::take(&mut m.servicing),
            group_token: m.group_token.take(),
            group_frames: std::mem::take(&mut m.group_frames),
            emitted: std::mem::take(&mut m.emitted),
            named: std::mem::take(&mut m.named),
            resuming: std::mem::take(&mut m.resuming),
            witness_seen: std::mem::take(&mut m.witness_seen),
            guard_decided: std::mem::take(&mut m.guard_decided),
            next_witness: std::mem::take(&mut m.next_witness),
            tasks: std::mem::take(&mut m.tasks),
            detours: std::mem::take(&mut m.detours),
            drives: std::mem::take(&mut m.drives),
            next_task: std::mem::take(&mut m.next_task),
            parents: std::mem::take(&mut m.parents),
            task_id: std::mem::take(&mut m.task_id),
            task_branch: std::mem::take(&mut m.task_branch),
            task_virgin: std::mem::take(&mut m.task_virgin),
            view: std::mem::take(&mut m.view),
            task_sink: std::mem::take(&mut m.task_sink),
            cancel: std::mem::take(&mut m.cancel),
            env_unix: m.env_unix.take(),
            sink: self.sink,
        }
    }
}

/// A parked solution stream (ADR-0062 decision 5): the detached execution
/// state of a live enumeration. The web REPL's parked `;` stream is the
/// intended producer — [`ask`](Machine::ask) clears the live fields
/// (top-level entries are independent), so a stream left in place would be
/// silently destroyed by the next delivery; parking moves the state out
/// instead, and [`resume_query`](Machine::resume_query) restores it
/// wholesale. Between park and resume nothing drives the parked tasks.
pub struct ParkedQuery {
    subst: Subst,
    predicates: VecDeque<Predicate>,
    choicepoints: Vec<ChoicePoint>,
    receivers: im::Vector<Receiver>,
    servicing: Vec<u64>,
    group_token: Option<Value>,
    group_frames: Vec<(u64, Option<Value>)>,
    emitted: VecDeque<String>,
    named: Vec<(String, VarId)>,
    resuming: bool,
    witness_seen: std::collections::HashSet<u32>,
    guard_decided: std::collections::HashSet<u32>,
    next_witness: u32,
    tasks: Vec<ParkedTask>,
    detours: Vec<Detour>,
    drives: Vec<Drive>,
    next_task: u64,
    parents: std::collections::HashMap<u64, Option<u64>>,
    task_id: u64,
    task_branch: Vec<u32>,
    task_virgin: bool,
    view: std::sync::Arc<Checkout>,
    task_sink: u64,
    cancel: bool,
    /// The stream's ambient env seed (ADR-0231): preserved across park and
    /// resume so `env.unix` stays constant within the query's pass.
    env_unix: Option<i64>,
    /// The stream's root sink (fixed at ask time — see [`Solutions`]).
    sink: u64,
}

impl Machine {
    /// Resume a parked stream (ADR-0062 decision 5): restore the detached
    /// execution state wholesale and rebuild the [`Solutions`] handle. The
    /// machine's live fields may hold anything (a handler ask's leftovers
    /// — every restored field overwrites); the resumed stream's tasks keep
    /// their parked spawn snapshots. No other ask may run while the caller
    /// drives the resumed stream — park again to yield (the web REPL's
    /// one-step-per-enter rhythm).
    pub fn resume_query(&mut self, parked: ParkedQuery) -> Solutions<'_> {
        self.subst = parked.subst;
        self.predicates = parked.predicates;
        self.choicepoints = parked.choicepoints;
        self.receivers = parked.receivers;
        self.servicing = parked.servicing;
        self.group_token = parked.group_token;
        self.group_frames = parked.group_frames;
        self.emitted = parked.emitted;
        self.named = parked.named;
        self.resuming = parked.resuming;
        self.witness_seen = parked.witness_seen;
        self.guard_decided = parked.guard_decided;
        self.next_witness = parked.next_witness;
        self.tasks = parked.tasks;
        self.detours = parked.detours;
        self.drives = parked.drives;
        self.next_task = parked.next_task;
        self.parents = parked.parents;
        self.task_id = parked.task_id;
        self.task_branch = parked.task_branch;
        self.task_virgin = parked.task_virgin;
        self.view = parked.view;
        self.task_sink = parked.task_sink;
        self.cancel = parked.cancel;
        self.env_unix = parked.env_unix;
        Solutions {
            machine: self,
            done: false,
            sink: parked.sink,
        }
    }
}

impl Iterator for Solutions<'_> {
    type Item = Result<Solution, Value>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let sink = self.sink;
        loop {
            // Surface a root-level unmatched throw first (the drive's abort
            // channel): the whole enumeration ends with the error — the DFS
            // `Step::Thrown` contract.
            if let Some(d) = self.machine.drives.iter_mut().find(|d| d.sink == sink) {
                if let Some(v) = d.thrown.take() {
                    self.done = true;
                    return Some(Err(v));
                }
                // Deliver the lex-least buffered solution: slotting makes
                // this the branch-earliest pending solution (ADR-0045
                // decision 4) — the REPL's `;` order is the DFS order.
                if !d.captured.is_empty() {
                    let mut best = 0;
                    for (i, (branch, _)) in d.captured.iter().enumerate() {
                        if branch < &d.captured[best].0 {
                            best = i;
                        }
                    }
                    let (_, sunk) = d.captured.remove(best);
                    let Some(solution) = (match sunk {
                        Sunk::Root(s) => Some(s),
                        Sunk::Vars(_) => None,
                    }) else {
                        continue;
                    };
                    return Some(Ok(solution));
                }
            }
            // Drive the root task tree until a solution or throw arrives —
            // or quiescence ends the stream (cancellation included: the
            // stream ends silently, ADR-0011 decision 3).
            let got = self.machine.drive(sink, &|m| {
                m.drives
                    .iter()
                    .any(|d| d.sink == sink && !d.captured.is_empty())
            });
            if !got {
                self.done = true;
                return None;
            }
        }
    }
}

/// The ADR-0064 per-test snapshot: a full-value clone of the machine.
///
/// Coverage is by construction — `snapshot` clones every field because it
/// clones the machine — so a field added to `Machine` cannot silently
/// escape the snapshot the way it could a hand-listed struct. The contract
/// this relies on: `Machine` stays plain data (no interior mutability, no
/// hand-rolled partial `Clone`). If either changes, rollback isolation
/// breaks silently; `rollback_restores_every_field_group` below is the
/// guard that notices.
///
/// Runtime since ADR-0071: the cfg(test) gate came off when the test
/// runner grew its in-language surface — `test.run` (ADR-0071) snapshots
/// and restores around each run, which is what makes a test-running view
/// render a pure read. The cfg(test) harness (`src/glossary.rs`'s
/// `run_test_attrs`) and the builtin are the two callers of the same
/// mechanism; the guard test keeps both honest.
impl Machine {
    pub(crate) fn snapshot(&self) -> Machine {
        crate::perf::count::snapshot();
        self.clone()
    }

    /// Restore a [`snapshot`](Self::snapshot): every observable field returns
    /// to its snapshotted value — db, both checkouts, the ident table, the
    /// entropy source, scheduler residue, receivers, display sends, the log
    /// buffer (ADR-0064). Assignment, named for the contract at call sites.
    pub(crate) fn restore(&mut self, snap: Machine) {
        *self = snap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_top;

    /// ---- T1.4: the concurrent kernel (ADR-0045) ----

    /// Sibling branches interleave through the effect channel under the
    /// pinned schedule: each branch logs at its start, runs pure work, logs
    /// again — the parked siblings step at the first branch's send boundary,
    /// so the second logs batch after all the firsts. The LOG ORDER is the
    /// deterministic schedule (decision 2), and the RESULT is still
    /// construction-ordered (decision 4's slotting: branch order = DFS
    /// order, regardless of completion order) — the one deliverable the DFS
    /// kernel could not produce.
    #[test]
    fn sibling_branches_interleave_effects_but_results_stay_slot_ordered() {
        let (steps, logs) = run_with_log(concat!(
            "list.collect(xs, [x]:: range.to(x, 1, 4), log(x), ok(), log(x * 10) end)"
        ));
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "xs").map(|(_, v)| v.clone()),
            Some(Value::list(im::Vector::from(vec![
                Value::int(1),
                Value::int(2),
                Value::int(3)
            ])))
        );
        assert_eq!(logs, vec!["1\n", "2\n", "3\n", "30\n", "20\n", "10\n"]);
    }

    /// A throw in one branch cancels its sibling subtree silently
    /// (ADR-0011 decision 5): the k=2 branch throws after logging; its
    /// parked k=3 child (forked from the same generator) is cancelled — its
    /// log never runs — and the collection abandons, propagating the throw.
    #[test]
    fn a_branch_throw_cancels_parked_siblings_and_abandons_the_collection() {
        let (steps, logs) = run_with_log(concat!(
            "list.collect(xs, [x]:: range.to(x, 1, 4), x = 2, log(\"boom\"), throw(\"stop\") end)"
        ));
        assert_eq!(steps.len(), 1);
        assert_eq!(thrown_string(steps[0].as_ref().unwrap_err()), "stop");
        // Only the throwing branch's log ran; the cancelled k=3 child's
        // effect never happened (ADR-0011 decision 3 — cancellation is
        // silent and unobservable by the cancelled).
        assert_eq!(logs, vec!["boom\n"]);
    }

    /// Per-task read snapshots (ADR-0045 decision 6): a branch parked at a
    /// send boundary reads its spawn snapshot when it resumes — another
    /// branch's write committed during the detour stays invisible. The k=1
    /// branch parks at its log; the detour runs the k=2 branch, which
    /// transacts; the k=1 branch's subsequent read finds nothing.
    #[test]
    fn a_parked_branch_never_sees_another_tasks_write() {
        let (steps, logs) = run_with_log(concat!(
            "list.collect(xs, [x]:: range.to(x, 1, 3), log(\"go\"), ",
            "try x = 1, db.datom(thing.one(), attr.n(), v), log([\"read\", v]) then ok() ",
            "else db.transact(_, [[thing.one(), attr.n(), x]]) end end)"
        ));
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        // Both branches complete: the parked branch's datom finds nothing in
        // its spawn snapshot, so its try-block fails and its else fires
        // (transacting x = 1) — the branch still completes through the else.
        assert_eq!(
            b.iter().find(|(n, _)| n == "xs").map(|(_, v)| v.clone()),
            Some(Value::list(im::Vector::from(vec![
                Value::int(1),
                Value::int(2)
            ])))
        );
        // The discriminator: no "read" line — the parked branch's read saw
        // its spawn snapshot, not the detour-committed write. (Had the write
        // leaked, the datom would have matched and logged ["read", 2].)
        assert_eq!(logs, vec!["go\n", "go\n"]);
    }

    /// The else decision is shared across forked branches (T1.4): a try
    /// whose candidates all fail runs the else block EXACTLY ONCE, even
    /// though every branch carries a clone of the guard choicepoint — the
    /// first branch to reach its clone decides, the shared decided-set
    /// suppresses the rest.
    #[test]
    fn the_else_decision_runs_once_across_forked_branches() {
        let (steps, logs) = run_with_log(concat!(
            "try range.to(x, 1, 4), fail() then ok() else log(\"else\") end"
        ));
        assert_eq!(steps.len(), 1);
        assert_eq!(logs, vec!["else\n"]);
    }

    /// The witness set is shared across forked branches too (T1.4): one
    /// candidate succeeding suppresses else even when the DECIDING branch is
    /// a sibling whose own candidate failed — the deciding branch (parked
    /// below the succeeded candidate's fork) reaches its guard clone only
    /// after that sibling inserted its witness into the shared set. With
    /// per-task witness sets the clone would predate the sibling's witness
    /// and else would wrongly run.
    #[test]
    fn a_sibling_success_suppresses_else_even_when_the_decider_failed() {
        let (steps, logs) = run_with_log(concat!(
            "try range.to(x, 1, 4), ok() then fail() else log(\"else\") end"
        ));
        // Both candidates ran their witnesses, both then-blocks failed, the
        // guard suppressed else — zero solutions, zero logs.
        assert_eq!(steps.len(), 0);
        assert_eq!(logs, Vec::<String>::new());
    }

    /// ---- general machinery ----

    /// ADR-0064's field-coverage guard: `snapshot` is a full-value clone,
    /// so field coverage is by construction — this test pins the BEHAVIOR.
    /// Drive real mutations through every group a run can touch (the write
    /// path, entropy, the log buffer, display sends, the scheduler's
    /// allocators, receivers, the direct fields), restore, and assert each
    /// is back at its snapshotted value; then assert the restored machine
    /// solves identically to a fresh one. The contract only holds while
    /// `Machine` stays plain data — see `snapshot`'s doc.
    #[test]
    fn rollback_restores_every_field_group() {
        fn solve_on(m: &mut Machine, src: &str) -> Vec<Vec<(String, Value)>> {
            let items = parse_top(src).expect("parse failed");
            let (predicate, named) =
                crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed");
            m.ask(predicate, named)
                .map(|s| s.expect("no throw").bindings)
                .collect()
        }

        let src = concat!(
            "uuid.now(u)\n",
            "random(r)\n",
            "db.transact(_, [[u, db.doc(), \"written\"]])\n",
            "log(\"logged\")\n",
            "ui.focus(u)\n",
            "list.collect(xs, [x]:: range.to(x, 1, 3) end)\n",
            "provide(log(out):: ok() end, [use(log(1))])\n",
        );
        let mut m = Machine::new();
        let items = parse_top(src).expect("parse failed");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed");

        let pre_datoms = m.db.datoms().count();
        let pre_checkout = m.checkout.datoms(None, None, None).count();
        let pre_view = m.view.datoms(None, None, None).count();
        let pre_rng = m.rng.state;
        let pre_task = m.next_task;
        let pre_sink = m.next_sink;
        let pre_receiver = m.next_receiver;

        let snap = m.snapshot();

        // Run: the write commits, entropy advances, the log buffers, the
        // display send records, the collect forks tasks and allocates its
        // drive, the provide registers. Every group must actually diverge —
        // the sanity half: a group that cannot diverge proves nothing
        // about restore.
        let steps: Vec<_> = m
            .ask(predicate, named)
            .map(|s| s.expect("no throw"))
            .collect();
        assert!(!steps.is_empty());
        assert!(
            m.db.datoms().count() > pre_datoms,
            "the write did not commit"
        );
        let post_checkout = m.checkout.datoms(None, None, None).count();
        assert!(
            post_checkout > pre_checkout,
            "the write did not advance the checkout"
        );
        // The checkout is the log's default checkout: it tracks the log
        // exactly — the write's op datom plus the command stamp (ADR-0049).
        assert_eq!(
            post_checkout,
            m.db.datoms().count(),
            "checkout tracks the log"
        );
        assert_ne!(
            m.rng.state, pre_rng,
            "random did not advance the draw source"
        );
        assert!(!m.emitted.is_empty(), "log did not buffer");
        assert!(!m.display_sends.is_empty(), "ui.focus did not record");
        assert!(m.next_task > pre_task, "the collect did not fork tasks");
        assert!(
            m.next_sink > pre_sink,
            "the collect did not allocate a drive"
        );
        assert!(
            m.next_receiver > pre_receiver,
            "the provide did not register"
        );

        // The direct fields too (same-module access): cancellation, the
        // deadline, the ident table.
        m.cancel = true;
        m.arm_deadline(Some(std::time::Instant::now()));
        m.idents
            .register_entity(uuid::Uuid::nil(), "rollback_guard");

        m.restore(snap);

        assert_eq!(m.db.datoms().count(), pre_datoms);
        assert_eq!(m.checkout.datoms(None, None, None).count(), pre_checkout);
        assert_eq!(m.view.datoms(None, None, None).count(), pre_view);
        assert_eq!(m.rng.state, pre_rng);
        assert_eq!(m.next_task, pre_task);
        assert_eq!(m.next_sink, pre_sink);
        assert_eq!(m.next_receiver, pre_receiver);
        assert!(m.emitted.is_empty());
        assert!(m.display_sends.is_empty());
        assert!(!m.cancel);
        assert!(m.armed_deadline.is_none());
        assert!(m.idents.name(&uuid::Uuid::nil()).is_none());

        // The headline: the restored machine solves identically to a fresh
        // one — same goal, same solutions, same order.
        let goal = "list.collect(xs, [x]:: range.to(x, 1, 3) end)";
        assert_eq!(solve_on(&mut m, goal), solve_on(&mut Machine::new(), goal));
    }

    /// ADR-0192: the task read view is an immutable `Arc<Checkout>` snapshot.
    /// A task's OWN write advances its view copy-on-write (subsequent reads
    /// see it), while a sibling fork's view keeps the spawn snapshot; the
    /// `for_each_solution` checkpoint restores the caller's `Arc` handle; and
    /// `snapshot`/`restore` still isolate db/checkout/view because restoring
    /// installs the snapshotted handle without aliasing live mutations.
    #[test]
    fn task_view_snapshots_share_the_handle_and_isolate_on_write() {
        // Own write visible in the same task: the transacted datom matches the
        // following read because `transact` replaced the task view handle.
        let steps = run(concat!(
            "db.transact(_, [[thing.one(), attr.v(), 7]]), ",
            "db.datom(thing.one(), attr.v(), 7)"
        ));
        assert_eq!(steps.len(), 1, "own write is visible to the writing task");

        // Sibling isolation is the existing detour test
        // (`a_parked_branch_never_sees_another_tasks_write`); here pin the
        // handle-level restoration around an embedded enumeration: a write in
        // the collect body is visible inside the producer (captured l = [7]),
        // but the caller's view handle is restored, so its following read in
        // the same ask still uses the older snapshot and fails.
        let steps = run(concat!(
            "l = [v for db.transact(_, [[thing.two(), attr.v(), 8]]), ",
            "db.datom(thing.two(), attr.v(), v)], ",
            "db.datom(thing.two(), attr.v(), 8)"
        ));
        assert!(
            steps.is_empty(),
            "for_each_solution restored the caller view snapshot"
        );
        let steps = run(concat!(
            "l = [v for db.transact(_, [[thing.three(), attr.v(), 9]]), ",
            "db.datom(thing.three(), attr.v(), v)]"
        ));
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "l"),
            vec![Value::int(9)],
            "the producer task sees its own write"
        );

        let mut m = Machine::new();
        let pre_view = m.view.clone();
        let pre_count = m.view.datoms(None, None, None).count();
        let snap = m.snapshot();
        let steps = run_entry(
            &mut m,
            "db.transact(_, [[thing.one(), attr.v(), 11]]), db.datom(thing.one(), attr.v(), 11)",
        );
        assert_eq!(steps.len(), 1);
        assert!(
            m.view.datoms(None, None, None).count() > pre_count,
            "own write advanced the view"
        );
        assert!(
            !std::sync::Arc::ptr_eq(&m.view, &pre_view),
            "the write copy-on-wrote a fresh view handle"
        );
        // A live clone shares the post-write handle but stays isolated if it
        // writes later (copy-on-write, never in-place index mutation).
        let mut clone = m.clone();
        let clone_before = clone.view.clone();
        let orig_count = m.view.datoms(None, None, None).count();
        run_entry(
            &mut clone,
            "db.transact(_, [[thing.two(), attr.v(), 12]]), db.datom(thing.two(), attr.v(), 12)",
        );
        assert_eq!(m.view.datoms(None, None, None).count(), orig_count);
        assert!(std::sync::Arc::ptr_eq(&clone.view, &clone_before) == false);
        assert!(std::sync::Arc::ptr_eq(&m.view, &pre_view) == false);

        m.restore(snap);
        assert!(std::sync::Arc::ptr_eq(&m.view, &pre_view));
        assert_eq!(m.view.datoms(None, None, None).count(), pre_count);
    }

    /// Lower + run a source snippet, collecting (bindings | throw) per step.
    fn run(src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect()
    }

    fn int_binding(bindings: &[(String, Value)], name: &str) -> i64 {
        bindings
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.resolve_int().expect("int"))
            .unwrap_or_else(|| panic!("no binding for {name}"))
    }

    fn thrown_string(v: &Value) -> String {
        match &*v.0 {
            crate::value::ValueData::String(s) => s.clone(),
            other => panic!("expected a string throw, got {other:?}"),
        }
    }

    /// The message a thrown value renders with at the REPL boundary (the
    /// message-table migration, ADR-0048: the case entity's
    /// `db.error.message` clause attr, boot-seeded for bare sessions — the
    /// per-case knowledge lives in the clauses, the engine keeps only this
    /// generic invocation). Standard cases assert via this: the dispatch-miss
    /// throw is the `db.error.does_not_exist` box, and its message text is
    /// unchanged from the string era.
    fn thrown_message(v: &Value) -> String {
        let mut m = Machine::new();
        m.standard_error_message(v)
            .unwrap_or_else(|| thrown_string(v))
    }

    /// Run a snippet, returning (solutions, emitted log lines) — the effects
    /// tests' window on the receiver machinery (T1.2). Log lines carry their
    /// trailing newline (the output sink's record format).
    fn run_with_log(src: &str) -> (Vec<Result<Vec<(String, Value)>, Value>>, Vec<String>) {
        let items = parse_top(src).expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        let mut sols = machine.ask(predicate, named);
        let mut out = Vec::new();
        for s in sols.by_ref() {
            out.push(s.map(|sol| sol.bindings));
        }
        (out, sols.take_emitted())
    }

    fn log_lines(lines: &[String]) -> Vec<&str> {
        lines.iter().map(|l| l.trim_end()).collect()
    }

    fn solution_count(results: &[Result<Vec<(String, Value)>, Value>]) -> usize {
        results.iter().map(|r| if r.is_ok() { 1 } else { 0 }).sum()
    }

    /// Assert the result list is exactly one Err carrying the unmatched-use
    /// bubble marker (ADR-0044 decision 4), returning the unwrapped sent
    /// predicate.
    fn assert_unmatched_use(results: &[Result<Vec<(String, Value)>, Value>]) -> Value {
        assert_eq!(results.len(), 1, "one thrown step");
        let Err(v) = &results[0] else {
            panic!("expected the unmatched-use marker, got a solution")
        };
        assert!(
            matches!(&*v.0, crate::value::ValueData::Box { id, .. }
                if *id == crate::idents::id("db.unhandled.use")),
            "expected the reserved bubble marker, got {v:?}"
        );
        crate::interp::machine::unmatched_use_payload(v)
    }

    // ---- T1.2: the provide/use receiver machinery (ADR-0034/0044) ----

    #[test]
    fn resume_at_use_site_the_abcd_order() {
        // The language.md § Dynamic Scope example (the doc-example
        // graduation runs the same text in doc_tests.rs): the handler body
        // runs with the use site's bindings and control resumes at the use
        // site — A, B, C, D.
        let (results, emitted) = run_with_log(concat!(
            "provide(foo(result, input)::\n",
            "    log(\"B\")\n",
            "    result = \"result\"\n",
            "end, [\n",
            "    log(\"A\")\n",
            "    use(foo(result, \"input\"))\n",
            "    log(\"C\")\n",
            "] )\n",
            "log(\"D\")"
        ));
        assert_eq!(log_lines(&emitted), vec!["A", "B", "C", "D"]);
        assert_eq!(solution_count(&results), 1);
    }

    #[test]
    fn handler_failure_is_ordinary_failure_at_the_use_site() {
        // ADR-0034 decision 3 / ADR-0044 decision 1: a committed handler's
        // body failure gives the use zero solutions, consumed by ordinary
        // control flow — the provide body prunes, D never logs, and nothing
        // retries elsewhere (commitment never re-opens).
        let (results, emitted) = run_with_log(concat!(
            "provide(h(x):: fail() end, [\n",
            "    log(\"A\")\n",
            "    use(h(1))\n",
            "    log(\"D\")\n",
            "])"
        ));
        assert_eq!(log_lines(&emitted), vec!["A"]);
        assert_eq!(solution_count(&results), 0);
    }

    #[test]
    fn handler_bodies_are_searched_multi_solution() {
        // ADR-0044 decision 1: the splice is literal — each handler-body
        // solution is one solution of the send, in DFS order; bindings made
        // in the handler flow into the continuation.
        let (results, _emitted) = run_with_log(concat!(
            "provide(h(x)::\n",
            "    range.to(i, 1, 3)\n",
            "    x = i * 10\n",
            "end, [use(h(y))])"
        ));
        assert_eq!(solution_count(&results), 2);
        let ys: Vec<i64> = results
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .map(|b| int_binding(b, "y"))
            .collect();
        assert_eq!(ys, vec![10, 20]);
    }

    #[test]
    fn backtracking_reenters_the_committed_handler_body() {
        // The searched-handler rule across backtracking: the continuation
        // runs per handler solution; its failure re-enters the committed
        // body for the next solution (never re-selection — the outer
        // receiver is not consulted on exhaustion, ADR-0044 decision 1).
        let (results, emitted) = run_with_log(concat!(
            "provide(h(x):: range.to(x, 1, 3) end, [\n",
            "    provide(outer(x):: log(\"reselect\") end, [ok()])\n",
            "    use(h(y))\n",
            "    log(\"after\")\n",
            "    fail()\n",
            "])"
        ));
        // Two handler solutions, each logging "after" once; the outer
        // receiver never services anything (exhaustion is failure, not
        // re-selection).
        assert_eq!(log_lines(&emitted), vec!["after", "after"]);
        assert_eq!(solution_count(&results), 0);
    }

    #[test]
    fn delegation_skips_the_running_receiver() {
        // ADR-0034 rules 2+4: a provide handler delegates by useing the same
        // predicate again — the running receiver is not its own receiver, so
        // the outer one services the delegated send.
        let (results, emitted) = run_with_log(concat!(
            "provide(h(x):: log(\"outer\") end, [\n",
            "    provide(h(x):: log(\"inner\") use(h(x)) end, [use(h(1))])\n",
            "])"
        ));
        assert_eq!(log_lines(&emitted), vec!["inner", "outer"]);
        assert_eq!(solution_count(&results), 1);
    }

    #[test]
    fn delegation_inside_reentered_handler_solutions_still_skips_self() {
        // The servicing exclusion survives backtracking INTO the handler
        // body: solution 2's delegation use must still skip the running
        // receiver (the choicepoint servicing snapshot), or the inner
        // provide would service its own delegation and never terminate.
        let (results, emitted) = run_with_log(concat!(
            "provide(h(x):: log(\"outer\") end, [\n",
            "    provide(h(x):: range.to(i, 1, 3) use(h(x)) end, [use(h(1))])\n",
            "])"
        ));
        assert_eq!(log_lines(&emitted), vec!["outer", "outer"]);
        assert_eq!(solution_count(&results), 2);
    }

    #[test]
    fn nested_handler_splices_service_in_order() {
        // One handler body sending to another receiver: the inner send
        // commits the next receiver that matches (skip-self only excludes
        // the running one), runs to ITS resume point inside the outer
        // handler's execution, and control unwinds naturally.
        let (results, emitted) = run_with_log(concat!(
            "provide(k(x):: log(\"k\") end, [\n",
            "    provide(j(x):: use(k(x)) log(\"j-done\") end, [use(j(1))])\n",
            "])"
        ));
        assert_eq!(log_lines(&emitted), vec!["k", "j-done"]);
        assert_eq!(solution_count(&results), 1);
    }

    #[test]
    fn receiver_extent_ends_with_the_provide_body() {
        // ADR-0044 decision 2: the receiver is visible only within its
        // body's execution — a send after the provide completes is unmatched.
        let results = run(concat!("provide(h(x):: ok() end, [ok()])\n", "use(h(1))"));
        let sent = assert_unmatched_use(&results);
        assert!(
            matches!(&*sent.0, crate::value::ValueData::Box { id, .. }
                if *id == crate::idents::id("h")),
            "the marker's payload is the sent predicate, got {sent:?}"
        );
    }

    #[test]
    fn catch_never_services_a_use() {
        // ADR-0044 decision 4: the unmatched-use bubble services no catch on
        // the way out — catches serve throws, provides serve sends, the
        // channels stay separate.
        let results = run("catch(err:: log(\"caught\") end, [use(h(1))])");
        assert_unmatched_use(&results);
    }

    #[test]
    fn user_provide_shadows_the_log_base_handler() {
        // ADR-0044 decision 3: the root base handlers are shadowed
        // innermost-first; the user handler's OWN log send skips self (the
        // servicing exclusion) and reaches the native base handler.
        let (_results, emitted) = run_with_log(concat!(
            "provide(log(x):: log(\"user\") ok() end, [log(5)])"
        ));
        assert_eq!(log_lines(&emitted), vec!["user"]);
    }

    #[test]
    fn log_reaches_the_native_base_handler_through_the_channel() {
        // The ADR-0022(g) stand-in's behavior on the machinery: log/1 sends
        // and the native root handler renders — including from inside an
        // embedded enumeration, where dynamic scope crosses the collect's
        // checkpoint boundary (the receivers stack survives the save/restore).
        let (results, emitted) = run_with_log("L = [x for range.to(x, 1, 3) log(\"iter\")]");
        assert_eq!(log_lines(&emitted), vec!["iter", "iter"]);
        assert_eq!(solution_count(&results), 1);
    }

    #[test]
    fn bindings_flow_through_the_splice() {
        // ADR-0044 decision 1: the handler head unifies with the sent value
        // in the send site's environment — the output-slot idiom
        // (`use(h(y))` binding y) is this rule, not a special case.
        let (results, _emitted) = run_with_log("provide(h(x):: x = 42 end, [use(h(y))])");
        assert_eq!(solution_count(&results), 1);
        assert_eq!(int_binding(results[0].as_ref().unwrap(), "y"), 42);
    }

    #[test]
    fn schema_heads_match_provide_sends_by_family() {
        // ADR-0034 decision 5 applies symmetrically to provides: a head
        // naming a schema matches family membership, the single slot unifies
        // with the whole sent value.
        let (results, emitted) = run_with_log(concat!(
            "provide(db.error(err):: log(\"family\") err = err end, [\n",
            "    use(db.error.not_found(\"x\"))\n",
            "])"
        ));
        assert_eq!(log_lines(&emitted), vec!["family"]);
        assert_eq!(solution_count(&results), 1);
    }

    #[test]
    fn unhandled_throw_still_renders_the_thrown_value() {
        // Boundary discipline unchanged for throws: the raw payload rides
        // out (the ADR-0022(h) wrap); only the use bubble unwraps.
        let results = run("throw(boom(7))");
        assert_eq!(results.len(), 1);
        let Err(v) = &results[0] else {
            panic!("expected the throw")
        };
        assert!(
            matches!(&*v.0, crate::value::ValueData::Box { id, .. }
                if *id == crate::idents::id("boom")),
            "the raw thrown value surfaces, got {v:?}"
        );
    }

    #[test]
    fn later_bindings_flow_into_earlier_structures() {
        // the reported regression: a was unified before b was bound, and the
        // solution printed stale unbound leaves
        let steps = run("a = foo(b, b), b = 2");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(int_binding(b, "b"), 2);
        let a = &b.iter().find(|(n, _)| n == "a").unwrap().1;
        assert_eq!(
            *a,
            Value::box_(crate::idents::id("foo"), vec![Value::int(2), Value::int(2)])
        );
        // list and map positions resolve the same way
        let steps = run("x = [y], y = 2");
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "x").unwrap().1,
            Value::list(vec![Value::int(2)])
        );
        let steps = run("m = {1 => y}, y = 2");
        let b = steps[0].as_ref().unwrap();
        let mut expect = im::OrdMap::new();
        expect.insert(Value::int(1), Some(Value::int(2)));
        assert_eq!(
            b.iter().find(|(n, _)| n == "m").unwrap().1,
            Value::map(expect)
        );
        // never-bound vars still render as unresolved leaves
        let steps = run("x = [y]");
        let b = steps[0].as_ref().unwrap();
        assert!(matches!(
            &*b.iter().find(|(n, _)| n == "x").unwrap().1.0,
            crate::value::ValueData::Box { items, .. } if matches!(&*items[0].0, crate::value::ValueData::Var { .. })
        ));
    }

    #[test]
    fn conjunction_order_and_sequential_binding() {
        let steps = run("x = 1, y = x + 2");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(int_binding(b, "x"), 1);
        assert_eq!(int_binding(b, "y"), 3);
        // display order = first occurrence
        let names: Vec<&str> = b.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["x", "y"]);
    }

    #[test]
    fn dfs_enumerates_and_restores_snapshots() {
        // the injected two-solution generator proves DFS order and that a
        // downstream predicate re-runs with restored subst per solution
        let steps = run("__test.gen(x), y = x * 10");
        assert_eq!(steps.len(), 2);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "x"), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "y"), 10);
        assert_eq!(int_binding(steps[1].as_ref().unwrap(), "x"), 2);
        assert_eq!(int_binding(steps[1].as_ref().unwrap(), "y"), 20);
        // after exhaustion the stream ends
        let steps = run("__test.gen(x)");
        assert_eq!(steps.len(), 2);
    }

    #[test]
    fn a_three_solution_generator_loses_nothing() {
        // regression: backtrack recorded the choicepoint's subst AFTER the
        // resume dispatch had bound the output var, so every revisit past the
        // second solution re-unified against a still-bound var and silently
        // dropped the rest of the stream (a downstream predicate also proves the
        // restored subst is the pre-binding one)
        let steps = run("__test.gen3(x), y = x * 10");
        assert_eq!(steps.len(), 3);
        for (step, (x, y)) in steps.iter().zip([(1, 10), (2, 20), (3, 30)]) {
            let b = step.as_ref().unwrap();
            assert_eq!((int_binding(b, "x"), int_binding(b, "y")), (x, y));
        }
    }

    #[test]
    fn nested_two_and_three_solution_generators_dfs_in_order() {
        // the outer generator is re-entered through backtrack's Choice path
        // twice (x: 1 → 2 → 3) — exactly the path whose snapshot was wrong
        let steps = run("__test.gen3(x), __test.gen(y)");
        assert_eq!(steps.len(), 6);
        let expected = [(1, 1), (1, 2), (2, 1), (2, 2), (3, 1), (3, 2)];
        for (step, (x, y)) in steps.iter().zip(expected) {
            let b = step.as_ref().unwrap();
            assert_eq!((int_binding(b, "x"), int_binding(b, "y")), (x, y));
        }
    }

    #[test]
    fn fail_after_a_choicepoint_discards_bindings() {
        // gen(X), fail() — zero solutions: backtracking runs and the whole
        // conjunction fails (bindings from a failed conjunction discarded)
        let steps = run("__test.gen(x), fail()");
        assert!(steps.is_empty());
    }

    #[test]
    fn nested_choicepoints_backtrack_innermost_first() {
        // two generators: DFS order (1,1) (1,2) (2,1) (2,2) — restored
        // subst must keep the outer choicepoint's binding while the inner
        // one re-enumerates
        let steps = run("__test.gen(x), __test.gen(y)");
        assert_eq!(steps.len(), 4);
        let expected = [(1, 1), (1, 2), (2, 1), (2, 2)];
        for (step, (x, y)) in steps.iter().zip(expected) {
            let b = step.as_ref().unwrap();
            assert_eq!((int_binding(b, "x"), int_binding(b, "y")), (x, y));
        }
    }

    #[test]
    fn throw_unwinds_the_stream() {
        let steps = run("__test.gen(x), oops(x), __test.gen(y)");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_err());
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "oops/1 does not exist"
        );
    }

    #[test]
    fn dispatch_miss_throws_does_not_exist() {
        let steps = run("oops(1)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "oops/1 does not exist"
        );
        // arity miss on a known head is the same throw
        let steps = run("log(1, 2)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "log/2 does not exist"
        );
        // division landed (ADR-0026(3)); the head/arity rendering lives on —
        // exercised by a still-missing head below
        let steps = run("x = 1 / 2");
        assert_eq!(
            steps[0].as_ref().unwrap(),
            &[("x".to_string(), Value::float(0.5))]
        );
        // unary minus at predicate position: -/1 has no builtin (negation is
        // -/2, ADR-0026(9) — the bare one-arg call has no output slot)
        let steps = run("-y");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "-/1 does not exist"
        );
        // the @(x) box form likewise
        let steps = run("@(x)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "@/1 does not exist"
        );
        // the throw is now the standard db.error.does_not_exist box (phase
        // ④): head + arity slots
        let steps = run("oops(1)");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items[0], Value::string("oops".into()));
        assert_eq!(items[1], Value::int(1));
    }

    // ---- DB-resident clause dispatch (ADR-0025, stage 1) ----

    /// Minimal loadable glossary fixture: the attr entities a clause-bearing
    /// entry needs (`predicate` is loader-minted, not a core ident), plus two
    /// clause entities. `=`, `+`, and `range.to` are builtin heads — clause
    /// bodies compile them to their UUIDv5 derivations, which the boot-seeded
    /// ident table resolves by name at reconstruction.
    const DISPATCH_FIXTURE: &str = r#"
predicate(db.doc("the predicate attr") db.schema(db.attr()))
test(db.id("9ca92ec7-67e9-54f1-b3c9-5cfbe1acf402") db.doc("the test attr") db.schema(db.attr()))
db.attr(db.id("2d49d879-a951-55fb-84db-7b7ea9072549") db.doc("attr schema"))
db.doc(db.id("edcf9643-fdd6-5332-99e6-b611a46f4176") db.doc("the doc attr"))
double(db.id("a1400000-0000-4000-8000-0000000000c1") db.doc("double family") db.schema(db.namespace()))
chain(db.id("a1400000-0000-4000-8000-0000000000c2") db.doc("chain family") db.schema(db.namespace()))
twice(db.id("a1400000-0000-4000-8000-0000000000c3") db.doc("twice family") db.schema(db.namespace()))
literal(db.id("a1400000-0000-4000-8000-0000000000c4") db.doc("literal family") db.schema(db.namespace()))
span(db.doc("span family") db.schema(db.namespace()))
double.it(
    db.id("af4694aa-dc00-5f14-8403-94cf2e24f6d6")
    db.doc("doubles its second argument")
    [out, n]::
        out = n + n
    end
)
threes(
    db.id("61b39212-3080-53c8-8487-d07d0525e8f9")
    db.doc("enumerates 0, 1, 2")
    [x]::
        range.to(x, 0, 3)
    end
)
chain.a(
    db.id("bca41f7f-361e-57fe-9ce6-84f05392a784")
    db.doc("delegates to another DB-resident clause")
    [x]::
        chain.b(x)
    end
)
chain.b(
    db.id("87eb29ba-5396-553c-8152-e815c6bceff1")
    db.doc("the delegate — a generator body")
    [x]::
        range.to(x, 0, 2)
    end
)
twice.over(
    db.id("7e24e3c2-3f26-5bca-abe7-10d96be2da2e")
    db.doc("a second 2-param clause — the clause-order test's donor")
    [out, n]::
        out = n * n
    end
)
literal.head(
    db.id("c98688e4-2e29-5f5f-9bbb-3fcda943ccfe")
    db.doc("two clauses; the first head requires the literal 0")
    [out, 0]::
        out = "zero"
    end
    [out, n]::
        out = n
    end
)
spans(
    db.id("fdfa9884-4893-5bfc-a03b-11ae2899a4b8")
    db.doc("enumerates 0, 1, 2 — the clause-order test's first clause")
    [x]::
        range.to(x, 0, 3)
    end
)
span.b(
    db.id("fc04d206-b34b-5961-8985-abe98fdba8e5")
    db.doc("two single-param clauses — the clause-order test's donor")
    [x]::
        x = 90
    end
    [x]::
        x = 91
    end
)
"#;

    /// A machine with `text` loaded and the ident table synced (the `:load`
    /// walk — the same harness the glossary test runner uses).
    #[test]
    fn durable_sessions_restart_from_the_log() {
        let dir = std::env::temp_dir().join(format!(
            "mentaculus-machine-durable-{}",
            uuid::Uuid::now_v7().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.mntlog");

        // fresh file: the three boot transactions are recorded (the
        // correctness-mode reload needs no source)
        {
            let (_, log) = crate::storage::FrameLog::open(&path).unwrap();
            let _machine = Machine::open(&path, false).unwrap();
            drop(log);
        }
        let (frames, _) = crate::storage::FrameLog::open(&path).unwrap();
        assert_eq!(frames.len(), 3, "Boot 1, Boot 2, Boot 3 recorded");
        assert!(frames.iter().all(|f| crate::db::is_boot_tx(&f.tx)));

        // session 1: a definition (the REPL define path — ADR-0048 stage
        // 3's defines-transact) plus a datum through the ordinary transact
        let mut m = Machine::open(&path, false).unwrap();
        // the house define-and-call conjunction: the definition transacts
        // (ADR-0048 stage 3), the trailing call answers
        let steps = ask_on(&mut m, "persisted(out):: out = 41 + 1 end, persisted(out)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 42);
        m.transact(
            vec![(
                Op::Assert,
                crate::idents::id("the.datum"),
                crate::idents::DB_IDENT,
                Value::string("the datum name".to_string()),
            )],
            Value::string("the command".to_string()),
        )
        .unwrap();
        drop(m);

        // correctness mode: the log alone reproduces everything — the
        // definition dispatches, the datum resolves, the command stamp rode
        // its transaction
        let mut m = Machine::open(&path, false).unwrap();
        let steps = ask_on(&mut m, "persisted(out)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 42);
        assert_eq!(
            m.checkout
                .attr_values(crate::idents::id("the.datum"), crate::idents::DB_IDENT),
            vec![Value::string("the datum name".to_string())]
        );
        assert_eq!(
            m.db.ident_id("the datum name"),
            Some(crate::idents::id("the.datum"))
        );
        let user_tx = {
            let (frames, _) = crate::storage::FrameLog::open(&path).unwrap();
            frames.into_iter().nth(4).unwrap().tx
        };
        let cmds = m
            .checkout
            .attr_values(user_tx, crate::idents::DB_TX_COMMAND);
        assert_eq!(cmds, vec![Value::string("the command".to_string())]);

        // dev mode: boot from source, replay the user frames — same state,
        // and bare-session parity (the message-table seeds) survives the
        // dev re-boot because Boot 3 re-runs from source deterministically
        let mut m = Machine::open(&path, true).unwrap();
        let steps = ask_on(&mut m, "persisted(out)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 42);
        assert_eq!(
            m.checkout
                .attr_values(crate::idents::id("the.datum"), crate::idents::DB_IDENT),
            vec![Value::string("the datum name".to_string())]
        );
        let err = builtins::does_not_exist("nope", 1);
        assert_eq!(
            m.standard_error_message(&err).unwrap(),
            "nope/1 does not exist"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn machine_loaded(text: &str) -> Machine {
        let mut m = Machine::new();
        crate::glossary::load_glossary_into(
            &mut m.db,
            &mut m.checkout,
            text,
            None,
            crate::db::TxStamp::Fresh,
        )
        .expect("fixture load failed");
        for d in m
            .checkout
            .datoms(None, Some(crate::idents::DB_IDENT), None)
            .collect::<Vec<_>>()
        {
            if let Ok(name) = d.value.resolve_string() {
                m.idents.register_entity(d.entity, name);
            }
        }
        m
    }

    /// Parse, lower against the machine's (synced) ident table, and ask —
    /// the ask lands on the same machine whose DB holds the clauses.
    fn ask_on(m: &mut Machine, src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed");
        m.ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect()
    }

    #[test]
    fn db_resident_clause_dispatches() {
        let mut m = machine_loaded(DISPATCH_FIXTURE);
        // the stored predicate() attr runs as a user-defined predicate
        let steps = ask_on(&mut m, "double.it(out, 21)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 42);
        // a generator body composes through the splice: the DB clause's
        // solutions stream to the caller like any builtin's
        let steps = ask_on(&mut m, "threes(x)");
        assert_eq!(steps.len(), 3);
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, [0, 1, 2]);
        // chained dispatch: a DB clause body calling another DB clause
        let steps = ask_on(&mut m, "chain.a(x)");
        assert_eq!(steps.len(), 2);
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, [0, 1]);
    }

    #[test]
    fn define_replaces_the_loaded_arity_family() {
        let mut m = machine_loaded(DISPATCH_FIXTURE);
        // the REPL define transacts (ADR-0048 stage 3): the fixture's
        // arity-2 clause is retracted in the same transaction, the new
        // clause asserted — replace-the-arity-family, not a shadow
        let steps = ask_on(
            &mut m,
            "double.it(n, out):: out = n end, double.it(out, 21)",
        );
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 21);
        // the replaced family is gone: the new body answers arity-2 calls
        let steps = ask_on(&mut m, "double.it(out, 5)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 5);
    }

    #[test]
    fn db_clause_arity_miss_is_the_does_not_exist_throw() {
        let mut m = machine_loaded(DISPATCH_FIXTURE);
        // a defined name with no clause at that arity misses like a builtin's
        let steps = ask_on(&mut m, "double.it(out)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "double.it/1 does not exist"
        );
        // and an unknown name is unchanged
        let steps = ask_on(&mut m, "never.loaded(x)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "never.loaded/1 does not exist"
        );
    }

    #[test]
    fn multi_clause_entities_search_in_clause_order() {
        // two predicate() attrs of the same arity on one entity: stage 2's
        // ordered search (ADR-0048) — the first match splices, the rest ride
        // out as forked alternatives. The shape is hand-written here
        // (transacted directly); the loader produces it from repeated clause
        // items (example.flip in the glossary exercises that path).
        let mut m = machine_loaded(DISPATCH_FIXTURE);
        let target = m.idents.resolve("double.it").unwrap();
        let donor = m.idents.resolve("twice.over").unwrap();
        let predicate_attr = m.idents.resolve("predicate").unwrap();
        let donor_clause = m.checkout.attr_values(donor, predicate_attr).pop().unwrap();
        m.transact(
            vec![(Op::Assert, target, predicate_attr, donor_clause.clone())],
            donor_clause,
        )
        .expect("transact failed");
        // both clauses are 2-param; the call matches both — clause 1's
        // solutions, then clause 2's (clause-index order, ADR-0048)
        let steps = ask_on(&mut m, "double.it(out, 1)");
        assert_eq!(steps.len(), 2);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 2); // 1 + 1
        assert_eq!(int_binding(steps[1].as_ref().unwrap(), "out"), 1); // 1 * 1
    }

    #[test]
    fn head_pattern_failure_falls_through_to_the_next_clause() {
        let mut m = machine_loaded(DISPATCH_FIXTURE);
        // clause 1's head requires the literal 0; the call arg 7 fails that
        // unification — control flow, not a miss — and clause 2 runs
        let steps = ask_on(&mut m, "literal.head(out, 7)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 7);
        // with arg 0 both clauses match: clause 1's solution first, then
        // clause 2's (clause-index order)
        let steps = ask_on(&mut m, "literal.head(out, 0)");
        assert_eq!(steps.len(), 2);
        let outs: Vec<Value> = steps
            .iter()
            .map(|s| {
                s.as_ref()
                    .unwrap()
                    .iter()
                    .find(|(n, _)| n == "out")
                    .expect("out bound")
                    .1
                    .clone()
            })
            .collect();
        assert_eq!(outs[0], Value::string("zero".into()));
        assert_eq!(outs[1], Value::int(0));
    }

    #[test]
    fn clause_alternatives_compose_with_inner_generators() {
        let mut m = machine_loaded(DISPATCH_FIXTURE);
        let target = m.idents.resolve("spans").unwrap();
        let donor = m.idents.resolve("span.b").unwrap();
        let predicate_attr = m.idents.resolve("predicate").unwrap();
        let donor_clause = m.checkout.attr_values(donor, predicate_attr)[0].clone();
        m.transact(
            vec![(Op::Assert, target, predicate_attr, donor_clause.clone())],
            donor_clause,
        )
        .expect("transact failed");
        // clause 1 enumerates 0, 1, 2; clause 2 binds 90 — clause-index order
        // is the outermost ordering key (ADR-0048 decision 1), so the inner
        // generator's solutions all precede the second clause's
        let steps = ask_on(&mut m, "spans(x)");
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, [0, 1, 2, 90]);
    }

    #[test]
    fn inequality_is_not_unifiable() {
        // bound, apart → succeeds
        let steps = run("x = 1, x != 2");
        assert_eq!(steps.len(), 1);
        // bound, equal → fails
        let steps = run("x = 1, x != 1");
        assert!(steps.is_empty());
        // unbound: the probe unifies, so != fails and binds nothing
        let steps = run("x != 1");
        assert!(steps.is_empty());
    }

    // ---- ADR-0031: pattern-matching grammar (patterns are expressions in
    // unification positions; the engine's by-construction behavior is the
    // contract) ----

    #[test]
    fn nested_box_patterns_in_clause_heads_match_structurally() {
        // a nested literal pattern binds the leaves (decision 2); the head
        // variables are clause-local (decision 4), so the body surfaces them
        let steps = run("grab.it(pair(pair(a, b), c), out, out2, out3):: \
                        out = a, out2 = b, out3 = c end, \
                        grab.it(pair(pair(7, 8), 9), out, out2, out3)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 7);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out2"), 8);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out3"), 9);
        // arity mismatch fails the match
        let steps = run("grab.it(pair(a, b), out):: ok() end, \
                        grab.it(pair(1, 2, 3), out)");
        assert!(steps.is_empty());
    }

    #[test]
    fn repeated_names_in_a_pattern_are_an_equality_constraint() {
        // decision 4: co-refering free names constrain both positions
        let steps = run("same.pair(x, x):: ok() end, same.pair(1, 1)");
        assert_eq!(steps.len(), 1);
        let steps = run("same.pair(x, x):: ok() end, same.pair(1, 2)");
        assert!(steps.is_empty());
    }

    #[test]
    fn pattern_mismatch_is_failure_not_a_throw() {
        // decision 9: a non-matching pattern yields zero solutions; the run
        // ends silently — no error value surfaces
        let steps = run("grab.it(foo(1), out):: ok() end, grab.it(bar(1), out)");
        assert!(steps.is_empty());
    }

    #[test]
    fn int_never_matches_float_in_a_pattern() {
        // decision 6: strict numerics
        let steps = run("lit.one(1):: ok() end, lit.one(1)");
        assert_eq!(steps.len(), 1);
        let steps = run("lit.one(1):: ok() end, lit.one(1.0)");
        assert!(steps.is_empty());
    }

    #[test]
    fn map_patterns_match_exact_key_sets_with_ground_keys() {
        // decision 5: equal key sets, pairwise values (literal int keys —
        // a bare ident in key position is a variable, the bindable-key case
        // below)
        let steps = run("grab.m({1 => v}, out):: out = v end, grab.m({1 => 5}, out)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "out"), 5);
        // a different key set fails
        let steps = run("grab.m({1 => v}, out):: ok() end, grab.m({2 => 5}, out)");
        assert!(steps.is_empty());
        // a bindable pattern key fails the MATCH dynamically (ADR-0004) —
        // but the stored form cannot carry it: keys ground at insertion, so
        // the definition transaction rejects with the groundness throw (the
        // stored-form grammar limit, ADR-0025's "no brace maps as terms yet",
        // now shared by the define path — ADR-0048's deviation note). The
        // ground-key map patterns above store and match exactly.
        let steps = run("grab.m({k => v}, out):: ok() end");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "type mismatch: expected ground, received var"
        );
    }

    #[test]
    fn name_patterns_never_match_strings() {
        // decision 3: matching compares entity ids, never name strings
        let steps = run("lit.head(foo(x), out):: ok() end, lit.head(\"foo\", out)");
        assert!(steps.is_empty());
    }

    // ---- ADR-0032: map unification (exact key sets, keys never bind) ----

    #[test]
    fn map_values_unify_pairwise_and_bind() {
        // value slots bind through = — either side may hold the variable
        let steps = run("x = {1 => y}, y = 1, x = {1 => 1}");
        assert_eq!(steps.len(), 1);
        let steps = run("x = {1 => y}, y = 1, x = {1 => 2}");
        assert!(steps.is_empty());
        // several pairs unify in one match
        let steps = run("{1 => a, 2 => b} = {1 => x, 2 => y}, a = 1, b = 2");
        assert_eq!(steps.len(), 1);
    }

    #[test]
    fn map_keys_never_bind() {
        // {X => 1} = {a => Y} — question #31's own example — fails: a
        // bindable key fails the match even against a ground counterpart
        let steps = run("{x => 1} = {1 => 1}");
        assert!(steps.is_empty());
        // symmetric
        let steps = run("{1 => 1} = {x => 1}");
        assert!(steps.is_empty());
    }

    #[test]
    fn map_key_sets_must_be_exact() {
        let steps = run("{1 => a, 2 => b} = {1 => 1, 2 => 2}");
        assert_eq!(steps.len(), 1);
        // subset matching is rejected
        let steps = run("{1 => a} = {1 => 1, 2 => 2}");
        assert!(steps.is_empty());
    }

    #[test]
    fn set_members_unify_only_with_set_members() {
        let steps = run("{1} = {1}");
        assert_eq!(steps.len(), 1);
        // an absent value is not a value that unifies with a present one
        let steps = run("{1} = {1 => 1}");
        assert!(steps.is_empty());
    }

    #[test]
    fn map_against_non_map_fails() {
        let steps = run("{1 => 1} = foo(1)");
        assert!(steps.is_empty());
        // a bare variable binds the whole map as usual
        let steps = run("x = {1 => 1}");
        assert_eq!(steps.len(), 1);
    }

    // ---- ADR-0033: lexical capture for inline clause literals ----

    #[test]
    fn comprehensions_consume_enclosing_collections() {
        // the headline case: a comprehension body iterates an enclosing
        // binding (clause-locality made this impossible)
        let steps = run("ys = [1, 2, 3], l = [x for list.member(x, ys)]");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "l"),
            vec![Value::int(1), Value::int(2), Value::int(3)]
        );
        // maps too
        let steps = run("m = {1 => \"a\", 2 => \"b\"}, vs = [v for map.item(k, v, m)]");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "vs"),
            vec![Value::string("a".into()), Value::string("b".into())]
        );
    }

    #[test]
    fn capture_reads_are_order_independent_writes_are_enumeration_local() {
        // Capture is lexical at LOWER time: a free name captures when it
        // already resolves in the enclosing scope at the clause's lowering
        // (a name that first occurs inside the clause is clause-local — the
        // Prolog rule). READS alias: y is mentioned first, the collect runs
        // before y = binds, and the capture still reaches the body (the
        // binding lands outside the enumeration, so it survives)
        let steps = run("y, l = [x for ok(), x = y], y = 5, y");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "y"), 5);
        // WRITES are enumeration-local: the collect family restores the
        // subst after each solution (collection is a side-effect-free fold
        // into a value), so a body binding of a captured var does not
        // survive the collect — the caller's y stays an aliased trail
        let steps = run("y, l = [x for ok(), y = 42], y");
        assert_eq!(steps.len(), 1);
        let y = &steps[0]
            .as_ref()
            .unwrap()
            .iter()
            .find(|(n, _)| n == "y")
            .unwrap()
            .1;
        assert!(
            matches!(&*y.0, crate::value::ValueData::Var { .. }),
            "y = _"
        );
        // writes DO survive direct calls (no restore): the apply'd clause
        // value's capture aliases r, and the body's r = v lands live
        let steps = run("r, c = [v]:: r = v end, apply([7], c), r");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "r"), 7);
    }

    #[test]
    fn stored_definitions_carry_comprehensions_over_their_params() {
        // the stdlib-vocabulary payoff: a stored (glossary-style) definition
        // whose comprehension iterates the definition's own argument — the
        // capture rides the DB round trip (the value form records the pairs)
        let steps = run(concat!(
            "values.of(mm, out):: out = [v for map.item(k, v, mm)] end, ",
            "values.of({1 => 10, 2 => 20}, out)"
        ));
        assert_eq!(steps.len(), 1);
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "out"),
            vec![Value::int(10), Value::int(20)]
        );
        // and again with a different map — the capture re-binds per call
        let steps = run(concat!(
            "values.of(mm, out):: out = [v for map.item(k, v, mm)] end, ",
            "values.of({5 => 50}, out)"
        ));
        assert_eq!(steps.len(), 1);
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "out"),
            vec![Value::int(50)]
        );
    }

    #[test]
    fn named_definitions_capture_nothing() {
        // definitions are global and environment-free: a free name in a
        // named definition's body stays a fresh local, even when the same
        // name exists at the lowering site
        let steps = run("ys = 5, dub(out):: out = ys end, dub(out)");
        assert_eq!(steps.len(), 1);
        let out = &steps[0]
            .as_ref()
            .unwrap()
            .iter()
            .find(|(n, _)| n == "out")
            .unwrap()
            .1;
        // out = the local ys (unbound), NOT 5
        assert!(
            matches!(&*out.0, crate::value::ValueData::Var { .. }),
            "out = _"
        );
    }

    #[test]
    fn inline_literals_inside_definitions_stop_at_the_boundary() {
        // an anonymous literal inside a definition captures the definition's
        // locals (mm below), never the lowering context outside it (ys):
        // the capture walk stops at the named_boundary
        let steps = run(concat!(
            "ys = 5, first.item(mm, out):: out = [v for ok(), v = ys2, v = mm] end, ",
            "first.item(9, out)"
        ));
        assert_eq!(steps.len(), 1);
        // mm (the param, 9) reaches the body through capture; ys2 (outside
        // the boundary) does not — it is a fresh local, so the equality
        // v = ys2 aliases two unbound vars and the collect yields one trail
        let out = &steps[0]
            .as_ref()
            .unwrap()
            .iter()
            .find(|(n, _)| n == "out")
            .unwrap()
            .1;
        let (_, items) = out.resolve_box().unwrap();
        assert_eq!(items.len(), 1, "one solution of the collect clause");
    }

    #[test]
    fn apply_calls_clause_values_through_params_only() {
        // a var bound to a clause VALUE applies (ADR-0033's apply upgrade):
        // bindings flow through the params — v unifies with 7, the body's
        // r CAPTURES the caller's r (mentioned first, so the capture fires;
        // the value form froze the pair; the reconstruction re-links it),
        // and the direct call writes through
        let steps = run("r, c = [v]:: r = v end, apply([7], c), r");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "r"), 7);
        // arity mismatch fails (the list-unification reading)
        let steps = run("c = [v]:: ok() end, apply([], c)");
        assert!(steps.is_empty());
    }

    #[test]
    fn arithmetic_modes() {
        // int stays int, output binding
        let steps = run("x = 6 * 7");
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "x"), 42);
        // subtraction
        let steps = run("x = 10 - 4");
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "x"), 6);
        // output-first explicit form checks a bound output
        let steps = run("42 = 6 * 7");
        assert_eq!(steps.len(), 1);
        let steps = run("41 = 6 * 7");
        assert!(steps.is_empty());
        // overflow throws (operands must parse: 3037000500² > i64::MAX)
        let steps = run("x = 3037000500 * 3037000500");
        let err = steps[0].as_ref().unwrap_err();
        assert_eq!(thrown_string(err), "integer overflow in *");
        let steps = run("x = 9223372036854775807 + 1");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "integer overflow in +"
        );
        // non-int operand throws the ADR-0016 type-mismatch box
        let steps = run("x = [1] + 2");
        let (head, items) = steps[0]
            .as_ref()
            .unwrap_err()
            .resolve_box()
            .expect("error box");
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("number".into()));
        assert_eq!(items[1], Value::string("box".into()));
    }

    #[test]
    fn comparisons_and_their_mismatch_throw() {
        let steps = run("3 <= 3, 3 >= 3, 2 < 3, 3 > 2");
        assert_eq!(steps.len(), 1);
        let steps = run("4 <= 3");
        assert!(steps.is_empty());
        // non-int operand throws
        let steps = run(r#"1 < "one""#);
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[1], Value::string("string".into()));
        // unbound operand: materializes to an unresolved var → not an int → throw
        let steps = run("x < 1");
        let (head, _) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
    }

    #[test]
    fn map_key_groundness_fails_the_predicate() {
        // a map with a `_` key cannot materialize (ADR-0004) → unify fails
        let steps = run("m = {_, 1}");
        assert!(steps.is_empty());
        // log of the same fails rather than printing
        let mut machine = Machine::new();
        let items = parse_top("log({_, 1})").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let steps: Vec<_> = machine.ask(predicate, named).collect();
        assert!(steps.is_empty());
        // a ground map key unifies fine (pair syntax is `=>`; bare idents
        // are variables, so a bare `a` key would be non-ground and fail —
        // that case is covered by the `{_, 1}` assertions above)
        let steps = run("m = {1 => 2}");
        assert_eq!(steps.len(), 1);
    }

    #[test]
    fn log_emits_rendered_lines_in_order() {
        let mut machine = Machine::new();
        let items = parse_top("log([1, 2, 3]), log(\"hi\"), x = 1").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        assert!(sols.next().unwrap().is_ok());
        assert_eq!(sols.take_emitted(), vec!["[1, 2, 3]\n", "hi\n"]);
    }

    #[test]
    fn resuming_exposes_the_cont_hook_for_phase_two() {
        // direct registration of the generator via the registered table:
        // the kernel hands the private Cont back on revisit
        let mut machine = Machine::new();
        let items = parse_top("__test.gen(x)").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let sols = machine.ask(predicate, named);
        let values: Vec<i64> = sols
            .filter_map(|s| s.ok())
            .map(|s| int_binding(&s.bindings, "x"))
            .collect();
        assert_eq!(values, vec![1, 2]);
    }

    // ---- Phase ②: the session clause store (ADR-0022(e) as amended) ----

    #[test]
    fn clause_define_and_call_both_directions() {
        // output binding flows through the renamed param
        let steps = run("double(x, y):: y = x + x end\ndouble(3, y)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "y"), 6);
        // ground args: the body recomputes and checks
        let steps = run("double(x, y):: y = x + x end\ndouble(3, 6)");
        assert_eq!(steps.len(), 1);
        // a clause that doesn't accept its arguments fails — control flow,
        // not an error (fail/throw split)
        let steps = run("double(x, y):: y = x + x end\ndouble(3, 7)");
        assert!(steps.is_empty());
    }

    #[test]
    fn clause_store_survives_ask() {
        // like the ident table, the store is session state: a definition in
        // one entry is callable from a later ask
        let mut machine = Machine::new();
        let items = parse_top("double(x, y):: y = x + x end").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let sols: Vec<_> = machine.ask(predicate, named).collect();
        assert_eq!(sols.len(), 1); // the definition entry: ok(), no named vars
        assert!(sols[0].as_ref().unwrap().bindings.is_empty());
        let items = parse_top("double(3, y)").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let sols: Vec<_> = machine.ask(predicate, named).collect();
        assert_eq!(int_binding(&sols[0].as_ref().unwrap().bindings, "y"), 6);
    }

    #[test]
    fn clause_dispatch_miss_throws_does_not_exist() {
        // unknown name
        let steps = run("nope(1)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "nope/1 does not exist"
        );
        // arity miss on a defined name: the same throw (no clause at that
        // arity — identical to the builtin arity miss, ADR-0022(d) as amended)
        let steps = run("double(x, y):: y = x + x end\ndouble(3)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "double/1 does not exist"
        );
    }

    #[test]
    fn redefinition_replaces_the_prior_clause() {
        // replace semantics (REPL reconsult reading, ADR-0048 stage 3): the
        // definition transaction retracts the arity family it replaces; a
        // call sees only the latest body
        let mut machine = Machine::new();
        for src in ["d(x, y):: y = x + x end", "d(x, y):: y = x * x end"] {
            let items = parse_top(src).expect("parse");
            let (predicate, named) =
                crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
            let sols: Vec<_> = machine.ask(predicate, named).collect();
            assert_eq!(sols.len(), 1);
        }
        // exactly one stored clause for d/2 — replace, not accumulate
        let entity = machine
            .idents
            .resolve("d")
            .expect("ident recorded by the define");
        let stored = machine
            .checkout
            .attr_values(entity, crate::idents::PREDICATE);
        assert_eq!(stored.len(), 1);
        let items = crate::parser::parse_top("d(3, y)").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let sols: Vec<_> = machine.ask(predicate, named).collect();
        assert_eq!(int_binding(&sols[0].as_ref().unwrap().bindings, "y"), 9);
    }

    #[test]
    fn nested_definition_registers_when_the_outer_clause_runs() {
        // a Define spliced from a clause body registers the (renamed) clause
        // when the outer clause is called...
        let src = "outer(x):: inner(x, y):: y = x end ok() end\nouter(5)\ninner(5, z)";
        let steps = run(src);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "z"), 5);
        // ...and again on each call — idempotent under replace semantics
        let src = "outer(x):: inner(x, y):: y = x end ok() end\nouter(5)\nouter(6)\ninner(6, w)";
        let steps = run(src);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "w"), 6);
    }

    #[test]
    fn backtracking_crosses_the_clause_call_boundary() {
        // the phase's load-bearing test: the generator inside the clause body
        // enumerates across the splice; the caller's remaining predicates re-enter
        // with the restored subst — zero kernel changes. (upto(2, x) covers
        // [0, 2) = {0, 1} — half-open, ADR-0017 §1.)
        let steps = run("upto(n, out):: range.to(out, 0, n) end, upto(2, x)");
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, vec![0, 1]);
    }

    #[test]
    fn terminating_recursion_unwinds_cleanly() {
        // single-clause recursion can never ground out (no base clause this
        // phase — Pinned decisions), but alpha-renamed calls at depth must
        // unwind cleanly: count(0)'s guard fails, the three nested splices
        // pop, the stream ends with zero solutions — the logs still ran
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "down(n, m):: m = n - 1 end\n",
            "count(n):: n > 0, log(n), down(n, m), count(m) end\n",
            "count(2)\n",
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert!(steps.is_empty());
        assert_eq!(sols.take_emitted(), vec!["2\n", "1\n"]);
    }

    #[test]
    fn recursive_generators_re_enter_at_depth_and_unwind() {
        // the guard preceded by range.to(k, 0, 1): the generator re-enters
        // at two recursion depths (count(2) and count(1) both resume); still
        // zero solutions — the point is clean unwinding, no throw
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "down(n, m):: m = n - 1 end\n",
            "count(n):: range.to(k, 0, 2), n > 0, log(n), down(n, m), count(m) end\n",
            "count(2)\n",
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert!(steps.is_empty());
        // DFS explores the same tree; the LOG SEQUENCE follows the pinned
        // effect-boundary schedule (ADR-0045 decisions 2/5): count(2)'s k=0
        // branch logs 2, its parked k=1 sibling steps at the boundary (the
        // second 2) — each branch's count(1) then logs its two candidates
        // depth-first. Deterministic, but non-contractual: only the
        // solution set (empty — count(0) always fails) is language
        // contract.
        assert_eq!(
            sols.take_emitted(),
            vec!["2\n", "2\n", "1\n", "1\n", "1\n", "1\n"]
        );
    }

    #[test]
    fn throw_inside_a_clause_body_unwinds_and_skips_later_definitions() {
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "boom(x):: oops(x) end\n",
            "boom(1)\n",
            "helper(y):: ok() end\n",
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let steps: Vec<_> = machine.ask(predicate, named).collect();
        assert_eq!(steps.len(), 1);
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "oops/1 does not exist"
        );
        // definitions transact left-to-right as predicates evaluate (effects,
        // ADR-0048 stage 3): the one after the throw is never reached — no
        // stored clause on helper's entity (the lowerer registers the name,
        // so resolution alone proves nothing)
        let boom = machine.idents.resolve("boom").expect("boom defined");
        assert!(
            !machine
                .checkout
                .attr_values(boom, crate::idents::PREDICATE)
                .is_empty()
        );
        let helper = machine
            .idents
            .resolve("helper")
            .expect("name registered at lowering");
        assert!(
            machine
                .checkout
                .attr_values(helper, crate::idents::PREDICATE)
                .is_empty()
        );
    }

    #[test]
    fn param_hoists_run_at_call_time_after_unification() {
        // `x + 1` in the head: the hoist +(t, x, 1) is fused to the END of
        // the body (phase ③'s supersession of the phase-② front pin) and
        // still runs after the param unify — x and t are bound by the
        // unification (p(1, 2, y)), so the hoist verifies 2 = 1 + 1 and the
        // helper consumes x. (At definition time the hoist runs nothing;
        // before unification it would throw on unbound operands.) This test
        // passes under BOTH placements — analysis in the phase-③ plan: the
        // caller-bound case computes identically, and the wrong-argument
        // case below fails at the end-of-body hoist instead of the
        // front-of-body hoist, same observable outcome.
        let steps = run("q(z, out):: out = z + z end\np(x, x + 1, y):: q(x, y) end\np(1, 2, y)");
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "y"), 2);
        // a wrong second argument fails at the hoist: control flow
        let steps = run("q(z, out):: out = z + z end\np(x, x + 1, y):: q(x, y) end\np(1, 3, y)");
        assert!(steps.is_empty());
    }

    #[test]
    fn empty_body_param_hoist_does_not_throw_at_definition_time() {
        // the phase-1 leak: `p(x + 1):: end` alone ran +(t, x, 1) on an
        // unbound x at definition time and threw type_mismatch; the hoist now
        // belongs to the clause body and registration binds nothing
        let steps = run("p(x + 1):: end");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].as_ref().unwrap().is_empty());
        // a non-empty body also absorbs the hoist (passed before and after)
        let steps = run("p(x + 1):: q(x) end");
        assert_eq!(steps.len(), 1);
    }

    // ---- Phase ②: range builtins (ADR-0017) ----

    #[test]
    fn range_to_enumerates_half_open() {
        let steps = run("range.to(x, 1, 3)");
        assert_eq!(
            steps.len(),
            2,
            "exactly 1, 2 — [1, 3) is half-open (ADR-0017 §1); a resume-exhaustion\n         Proceed would duplicate the last candidate"
        );
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, vec![1, 2]);
        let steps = run("range.through(x, 1, 3)");
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, vec![1, 2, 3]);
        // an empty range fails (control flow)
        assert!(run("range.to(x, 3, 1)").is_empty());
        // half-open: 3 ∉ [1, 3)
        assert!(run("range.to(3, 1, 3)").is_empty());
        // inclusive: 3 ∈ [1, 3]
        assert_eq!(run("range.through(3, 1, 3)").len(), 1);
    }

    #[test]
    fn ground_out_tests_by_membership() {
        assert_eq!(run("range.to(2, 1, 3)").len(), 1);
        assert!(run("range.to(5, 1, 3)").is_empty());
    }

    #[test]
    fn generator_reenters_after_outer_failure() {
        // real-builtin replay of the __test.gen3 snapshot regression: the
        // generator re-enters after fail() and still yields 1, then 2
        let mut machine = Machine::new();
        let items = parse_top("range.to(x, 1, 3), log(x), fail()").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert!(steps.is_empty());
        assert_eq!(sols.take_emitted(), vec!["1\n", "2\n"]); // [1, 3) = {1, 2}
    }

    #[test]
    fn unbounded_ceiling_enumerates_until_bounded() {
        // ADR-0017 §5's interpreter-phase confirmation: an unbound ceiling
        // enumerates forever; the caller (here: take) bounds it
        let mut machine = Machine::new();
        let items = parse_top("range.to(x, 0, _)").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let taken: Vec<i64> = sols
            .by_ref()
            .take(3)
            .filter_map(|s| s.ok())
            .map(|s| int_binding(&s.bindings, "x"))
            .collect();
        assert_eq!(taken, vec![0, 1, 2]);
        drop(sols); // dropping the unfinished stream is clean
        // a ground non-member fails fast (would advance forever without the
        // membership path)
        assert!(run("range.to(-5, 0, _)").is_empty());
    }

    #[test]
    fn overflow_ends_even_the_edge_cases() {
        // half-open: [MAX-1, MAX) holds only MAX-1 — the final candidate
        // proceeds with no choicepoint
        let src = "range.to(x, 9223372036854775806, 9223372036854775807)";
        let steps = run(src);
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "x"), i64::MAX - 1);
        // inclusive: both members; yielding MAX then ends via checked_add →
        // None → final-candidate Proceed
        let src = "range.through(x, 9223372036854775806, 9223372036854775807)";
        let steps = run(src);
        assert_eq!(steps.len(), 2);
    }

    #[test]
    fn range_bound_mismatches_throw() {
        let mismatch = |src: &str, expected: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string(expected.into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        // unbound min: no enumeration start exists
        mismatch("range.to(x, _, 3)", "number", "var");
        // non-int min
        mismatch("range.to(x, \"a\", 3)", "number", "string");
        // non-int max
        mismatch("range.to(x, 0, [1])", "number", "box");
        // an unbound max is legal (infinite) — but a non-int max throws
        mismatch("range.through(x, 0, \"s\")", "number", "string");
    }

    #[test]
    fn predicate_position_with_the_value_arity_is_a_dispatch_miss() {
        // neither reading: not a 3-arg predicate, not an inert data item — a
        // 2-arg call → does-not-exist (ADR-0022(d) as amended)
        let steps = run("range.to(0, 10)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "range.to/2 does not exist"
        );
    }

    #[test]
    fn range_member_enumerates_a_carried_range_value() {
        // range/2 is a DB-resident glossary clause (ADR-0198): run it over
        // the loaded glossary.
        // full enumeration of a range carried as a value
        let (steps, _) = run_loaded("r = range.to(0, 10), range(n, r)");
        let ns: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "n"))
            .collect();
        assert_eq!(ns, (0..10).collect::<Vec<_>>());
        // ground member tests by membership
        assert_eq!(run_loaded("r = range.to(0, 10), range(5, r)").0.len(), 1);
        // half-open at the value level: 10 ∉ [0, 10)
        assert!(run_loaded("r = range.to(0, 10), range(10, r)").0.is_empty());
        // a caller predicate filters the enumeration (the range's own max bounds it)
        let (steps, _) = run_loaded("r = range.to(0, 11), range(n, r), n > 8");
        let ns: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "n"))
            .collect();
        assert_eq!(ns, vec![9, 10]);
        // and strictly: [0, 10) holds only 9 above 8
        let (steps, _) = run_loaded("r = range.to(0, 10), range(n, r), n > 8");
        let ns: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "n"))
            .collect();
        assert_eq!(ns, vec![9]);
    }

    #[test]
    fn range_member_mismatches_throw() {
        let mismatch = |src: &str, received: &str| {
            let (steps, _) = run_loaded(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string("range".into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        // a list is a box, but not a range value
        mismatch("range(x, [1])", "box");
        // an unbound value
        mismatch("range(x, y)", "var");
        // a range.through-headed value: predicate-level only (§4) — a dispatch
        // miss on the value form, not a reinterpretation
        mismatch("r = range.through(0, 10), range(x, r)", "box");
    }

    #[test]
    fn range_value_item_bounds_follow_the_value_stance() {
        // unbound max item = infinite (ADR-0017 §5's partially-ground value):
        // take-bounded enumeration
        let glossary = crate::validator::read_stdlib_text().unwrap();
        let mut machine = crate::glossary::load_machine_with(&[&glossary]);
        let items = parse_top("r = range.to(0, _), range(x, r)").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let taken: Vec<i64> = sols
            .by_ref()
            .take(3)
            .filter_map(|s| s.ok())
            .map(|s| int_binding(&s.bindings, "x"))
            .collect();
        assert_eq!(taken, vec![0, 1, 2]);
        // unbound min item: no enumeration start — the same pinned stance as
        // the predicate form
        let (steps, _) = run_loaded("r = range.to(_, 10), range(x, r)");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("number".into()));
        assert_eq!(items[1], Value::string("var".into()));
    }

    // ---- Phase ③: comprehensions + collections (ADR-0014/0015) ----

    fn str_binding(bindings: &[(String, Value)], name: &str) -> String {
        bindings
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| match &*v.0 {
                crate::value::ValueData::String(s) => s.clone(),
                other => panic!("expected a string for {name}, got {other:?}"),
            })
            .unwrap_or_else(|| panic!("no binding for {name}"))
    }

    fn list_binding(bindings: &[(String, Value)], name: &str) -> Vec<Value> {
        bindings
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| {
                let (head, items) = v.resolve_box().expect("list box");
                assert_eq!(head, crate::idents::LIST, "{name} is not a list");
                items.iter().cloned().collect()
            })
            .unwrap_or_else(|| panic!("no binding for {name}"))
    }

    /// Every soft-cut / comprehension / apply test needs bindings by
    /// name; this keeps the assertions readable.
    fn get(bindings: &[(String, Value)], name: &str) -> Value {
        bindings
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("no binding for {name}"))
    }

    fn int_map(entries: &[(i64, Option<i64>)]) -> Value {
        let mut m = im::OrdMap::new();
        for (k, v) in entries {
            m.insert(Value::int(*k), v.map(Value::int));
        }
        Value::map(m)
    }

    #[test]
    fn comprehensions_end_to_end() {
        // The transcript's entries — the ADR-0014 semantic oracle
        // (`n * n` ≡ @*(n, n) observed in results; range.to bounds are
        // half-open, ADR-0017 §1).
        let steps = run("squares = [n * n for range.to(n, 1, 4)]");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "squares"),
            vec![Value::int(1), Value::int(4), Value::int(9)]
        );
        // a body filter
        let steps = run("big = [x for range.to(x, 1, 10), x > 7]");
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "big"),
            vec![Value::int(8), Value::int(9)]
        );
        // zero solutions → [] (ADR-0014: list.collect always succeeds)
        let steps = run("none = [x for fail()]");
        assert!(list_binding(steps[0].as_ref().unwrap(), "none").is_empty());
        // two generators: DFS order
        let steps = run("sums = [a + b for range.to(a, 1, 3), range.to(b, 1, 3)]");
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "sums"),
            vec![Value::int(2), Value::int(3), Value::int(3), Value::int(4)]
        );
        // map pair form
        let steps = run("m = {x => x * x for range.to(x, 1, 4)}");
        assert_eq!(
            get(steps[0].as_ref().unwrap(), "m"),
            int_map(&[(1, Some(1)), (2, Some(4)), (3, Some(9))])
        );
        // bare map (set) form
        let steps = run("s = {x for range.to(x, 1, 4)}");
        assert_eq!(
            get(steps[0].as_ref().unwrap(), "s"),
            int_map(&[(1, None), (2, None), (3, None)])
        );
    }

    #[test]
    fn list_collect_explicit_forms() {
        // direct call with an inline clause (the transcript's entry)
        let mut machine = Machine::new();
        let items = parse_top("list.collect(l, [x]:: range.through(x, 1, 3), log(x) end), log(l)")
            .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 1);
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap().bindings.as_slice(), "l"),
            vec![Value::int(1), Value::int(2), Value::int(3)]
        );
        // input order = DFS order; body logs keep global evaluation order
        // (emitted is not checkpointed): 1, 2 from the body, then the
        // outer log(l) — all before the single solution line
        assert_eq!(
            sols.take_emitted(),
            vec!["1\n", "2\n", "3\n", "[1, 2, 3]\n"]
        );
        // zero solutions → []
        let steps = run("list.collect(l, [x]:: fail() end)");
        assert!(list_binding(steps[0].as_ref().unwrap(), "l").is_empty());
        // no filter on lists: an unbound head element contributes an
        // unbound element (a var trail in the list)
        let steps = run("list.collect(l, [x]:: ok() end)");
        let l = list_binding(steps[0].as_ref().unwrap(), "l");
        assert_eq!(l.len(), 1);
        assert!(matches!(&*l[0].0, crate::value::ValueData::Var { .. }));
        // wrong head arity → Fail (a one-slot fresh call against a 2-slot
        // head fails to unify — control flow, not an error)
        let steps = run("list.collect(l, [x, y]:: ok() end)");
        assert!(steps.is_empty());
        // body throw propagates out of for_each_solution
        let steps = run("list.collect(l, [x]:: oops(x) end)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "oops/1 does not exist"
        );
        // collect-predicate-shape error: a non-clause predicate throws (the
        // transcript's pinned last line)
        let steps = run("list.collect(l, range.to(x, 1, 3))");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("predicate".into()));
        assert_eq!(items[1], Value::string("box".into()));
    }

    #[test]
    fn collect_accepts_a_clause_value() {
        // the stored-predicate form: a clause VALUE as the predicate argument — here a
        // var carrying an expression-position clause literal (which
        // materializes to the loader's box(clause, [params, predicates]) shape);
        // reconstructs via stored_clause_body and enumerates. This is the
        // path the glossary runner exercises: the comprehension desugaring
        // stores `list.collect(out, clause_value)` as a plain call box.
        let steps = run("c = [x]:: range.to(x, 0, 3) end, list.collect(l, c)");
        assert_eq!(steps.len(), 1);
        let l = list_binding(steps[0].as_ref().unwrap(), "l");
        assert_eq!(l, vec![Value::int(0), Value::int(1), Value::int(2)]);
        // map.collect takes the same forms (pair clause, two params)
        let steps = run("c = [k, v]:: range.to(k, 0, 2), v = k + 10 end, map.collect(m, c)");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        let (_, m) = b.iter().find(|(n, _)| n == "m").unwrap();
        let map_str = crate::interp::printer::render(m, &Idents::new());
        assert!(
            map_str.contains("10") && map_str.contains("11"),
            "{map_str}"
        );
    }

    #[test]
    fn map_collect_forms_and_filters() {
        // pair form: keys ground-checked, values carried
        let steps = run("map.collect(m, [k, v]:: range.to(k, 1, 4), v = k * k end)");
        assert_eq!(
            get(steps[0].as_ref().unwrap(), "m"),
            int_map(&[(1, Some(1)), (2, Some(4)), (3, Some(9))])
        );
        // set form: one head param, key-only entries
        let steps = run("map.collect(m, [k]:: range.through(k, 1, 3) end)");
        assert_eq!(
            get(steps[0].as_ref().unwrap(), "m"),
            int_map(&[(1, None), (2, None), (3, None)])
        );
        // duplicate keys: the LAST solution wins (map semantics; n ∈ {1, 2})
        let steps = run("map.collect(m, [k, v]:: range.to(n, 1, 3), k = 1, v = n end)");
        assert_eq!(
            get(steps[0].as_ref().unwrap(), "m"),
            int_map(&[(1, Some(2))])
        );
        // wrong head arity → Fail (0 and 3 params)
        assert!(run("map.collect(m, []:: ok() end)").is_empty());
        assert!(run("map.collect(m, [a, b, c]:: ok() end)").is_empty());
        // predicate-slot shape error
        let steps = run("map.collect(m, 42)");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("predicate".into()));
        assert_eq!(items[1], Value::string("int".into()));
    }

    #[test]
    fn map_collect_non_ground_keys_are_skipped_observably() {
        // the ADR-0015(b) filter reading, realized by map-key insertion
        // failure: n = 1's solution leaves x unbound and contributes
        // NOTHING; n = 2 inserts. If the skip misbehaved into a
        // whole-collect failure this would be {}.
        let steps = run(concat!(
            "map.collect(m, [x]:: range.to(n, 1, 3)\n",
            "try n > 1 then x = n end end)"
        ));
        assert_eq!(get(steps[0].as_ref().unwrap(), "m"), int_map(&[(2, None)]));
        // the degenerate form: zero try solutions, the empty else leaves x
        // unbound → {}
        let steps = run("map.collect(m, [x]:: try fail() then x = 1 end end)");
        assert_eq!(get(steps[0].as_ref().unwrap(), "m"), int_map(&[]));
        // a non-ground key (a box containing an unbound var) is skipped too
        let steps = run("map.collect(m, [k]:: k = foo(never) end)");
        assert_eq!(get(steps[0].as_ref().unwrap(), "m"), int_map(&[]));
        // values may carry var trails (glossary `map`)
        let steps = run("map.collect(m, [k, v]:: k = 1 end)");
        let m = get(steps[0].as_ref().unwrap(), "m");
        let mv = m.resolve_map().unwrap();
        assert_eq!(mv.len(), 1);
        let v = mv.get(&Value::int(1)).unwrap().clone().unwrap();
        assert!(matches!(&*v.0, crate::value::ValueData::Var { .. }));
    }

    #[test]
    fn collect_recollects_under_backtracking() {
        // the collect call sits in the outer deque; for_each_solution
        // restores everything, so each solution carries a fully
        // re-collected l (the transcript's y/l entry)
        let steps = run("range.to(y, 1, 3), l = [x for range.to(x, 1, 3)]");
        assert_eq!(steps.len(), 2);
        for (step, y) in steps.iter().zip([1, 2]) {
            let b = step.as_ref().unwrap();
            assert_eq!(int_binding(b, "y"), y);
            assert_eq!(list_binding(b, "l"), vec![Value::int(1), Value::int(2)]);
        }
    }

    #[test]
    fn nested_collect_restores_outer_state() {
        // an inner comprehension in an outer clause head: two outer
        // solutions, each carrying a fully re-collected inner list — the
        // inner for_each_solution's checkpoint/restore leaves the outer
        // enumeration intact
        let steps = run("l = [[y for range.to(y, 1, 3)] for range.to(i, 1, 3)]");
        assert_eq!(steps.len(), 1);
        let l = list_binding(steps[0].as_ref().unwrap(), "l");
        assert_eq!(l.len(), 2);
        for inner in &l {
            assert_eq!(inner, &Value::list(vec![Value::int(1), Value::int(2)]));
        }
        // the explicit spelling: the inner collect runs INSIDE the outer
        // for_each_solution (native recursion — the documented prototype
        // limit)
        let steps = run(concat!(
            "list.collect(outer, [row]:: range.to(k, 1, 3), ",
            "list.collect(row, [x]:: range.to(x, 1, 3) end) end)"
        ));
        assert_eq!(steps.len(), 1);
        let outer = list_binding(steps[0].as_ref().unwrap(), "outer");
        assert_eq!(outer.len(), 2);
        for inner in &outer {
            assert_eq!(inner, &Value::list(vec![Value::int(1), Value::int(2)]));
        }
    }

    #[test]
    fn embedded_collect_cannot_pollute_an_outer_else_guard() {
        // the pollution regression: the inner collect's WITNESSES must not
        // convince the outer guard that its try produced candidates —
        // for_each_solution checkpoints the counter, so r = 2
        let steps = run(concat!(
            "q(out):: list.collect(out, [x]:: range.to(x, 1, 2) end) end\n",
            "try q(l), fail() then r = 1 else r = 2 end"
        ));
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "r"), 2);
    }

    // ---- Phase ③: the soft cut (try/then/else, ADR-0030(6)) ----

    #[test]
    fn soft_cut_classify_then_and_else_fallthrough() {
        let src = concat!(
            "classify(x, out):: try x > 0 then out = \"pos\"\n",
            "else out = \"nonpos\" end end\n",
        );
        let steps = run(&format!("{src}classify(5, r)"));
        assert_eq!(str_binding(steps[0].as_ref().unwrap(), "r"), "pos");
        let steps = run(&format!("{src}classify(-3, r)"));
        assert_eq!(str_binding(steps[0].as_ref().unwrap(), "r"), "nonpos");
        let steps = run(&format!("{src}classify(0, r)"));
        assert_eq!(str_binding(steps[0].as_ref().unwrap(), "r"), "nonpos");
    }

    #[test]
    fn soft_cut_every_try_solution_flows_through_then() {
        // each try candidate drives the then block with that candidate's
        // bindings; the else never runs (then succeeded, and even if it
        // hadn't the witnesses would suppress it)
        let steps = run(concat!(
            "both(x, y):: try range.to(x, 1, 3) then y = x * 10\n",
            "else y = 0 end end\n",
            "both(x, y)"
        ));
        assert_eq!(steps.len(), 2);
        for (step, (x, y)) in steps.iter().zip([(1, 10), (2, 20)]) {
            let b = step.as_ref().unwrap();
            assert_eq!((int_binding(b, "x"), int_binding(b, "y")), (x, y));
        }
    }

    #[test]
    fn then_block_generators_enumerate_under_each_try_solution() {
        // x ∈ {1, 2} (half-open): x=1 → range.to(y, 1, 1) is empty → that
        // try candidate contributes nothing; x=2 → y=1 — exactly [(2, 1)]
        let steps = run("try range.to(x, 1, 3) then range.to(y, 1, x) end");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!((int_binding(b, "x"), int_binding(b, "y")), (2, 1));
    }

    #[test]
    fn else_reruns_per_outer_solution_when_try_is_empty() {
        // the transcript's z/q entry: the guard re-pushes on every pass
        let steps = run("range.to(z, 1, 3), try fail() then q = 1 else q = z end");
        assert_eq!(steps.len(), 2);
        for (step, (z, q)) in steps.iter().zip([(1, 1), (2, 2)]) {
            let b = step.as_ref().unwrap();
            assert_eq!((int_binding(b, "z"), int_binding(b, "q")), (z, q));
        }
    }

    #[test]
    fn try_solutions_suppress_else_even_when_then_fails() {
        // the language.md sharp edge: the witness bumps at the try/then
        // boundary, BEFORE the then block runs — so a try that yields
        // candidates whose then always fails produces no top-level
        // solution yet still suppresses else (x = 99 never binds)
        let steps = run("try range.to(x, 1, 3) then fail() else x = 99 end");
        assert!(steps.is_empty());
    }

    #[test]
    fn empty_try_block_is_one_trivial_candidate() {
        // an empty conjunction is one trivial candidate (Conj([])
        // precedent): the witness runs immediately, then runs once, else
        // suppressed
        let steps = run("try then e = 1 else e = 2 end");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "e"), 1);
    }

    #[test]
    fn throw_in_try_unwinds() {
        let steps = run("try oops(1) then x = 1 else x = 2 end");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "oops/1 does not exist"
        );
    }

    #[test]
    fn nested_if_else_composes() {
        // inner IfElse in the then block: inner witnesses count toward the
        // outer try/then segment (the inner IfElse IS an outer try-block
        // predicate); both guards suppress their else
        let steps = run("try ok() then try ok() then a = 1 else a = 2 end else a = 3 end");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "a"), 1);
        // inner IfElse in the try block
        let steps = run(concat!(
            "try try ok() then x = 1 end, x = 1\n",
            "then y = 1 else y = 2 end"
        ));
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!((int_binding(b, "x"), int_binding(b, "y")), (1, 1));
    }

    #[test]
    fn failing_nested_if_else_does_not_leak_its_witness_to_the_outer_guard() {
        // the witness-leak regression: the inner IfElse's try succeeds (its
        // witness marks its owner serial) but its then+else fail, so the
        // inner IfElse — the whole outer try block — has zero solutions.
        // The outer else MUST run (language.md: else runs when the try
        // block has no solutions); a shared counter would read the inner
        // mark and wrongly suppress it. Owner scoping fixes this: the
        // outer guard only ever sees its own serial.
        let steps = run("try try x = 1 then fail() end then y = 1 else y = 2 end");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "y"), 2);
        // same shape with the failing inner IfElse as a non-final try predicate
        let steps = run("try try x = 1 then fail() end, y = 1 then z = 1 else z = 2 end");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "z"), 2);
        // the succeeding sibling is unchanged: an inner IfElse that succeeds
        // inside the outer try block still suppresses the outer else — via
        // the OUTER witness (it runs once the inner predicate succeeded), not
        // the inner one
        let steps = run("try try ok() then a = 1 else a = 2 end then b = 1 else b = 2 end");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "b"), 1);
    }

    // ---- Phase ③: try/and ≡ sequential conjunction (ADR-0022(b)) ----

    #[test]
    fn try_and_block_is_ordinary_conjunction() {
        // solution set AND order match the direct spelling
        let lifted = run("try range.to(a, 1, 3) and b = a * a end");
        let direct = run("range.to(a, 1, 3), b = a * a");
        assert_eq!(lifted.len(), direct.len());
        for (l, d) in lifted.iter().zip(direct.iter()) {
            assert_eq!(l, d);
        }
        assert_eq!(lifted.len(), 2);
    }

    // ---- Phase ③: apply ----

    #[test]
    fn apply_box_form_enumerates() {
        // syntactic box: the transcript's first apply entry
        let steps = run("apply([n], range.to(0, 3))");
        let ns: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "n"))
            .collect();
        assert_eq!(ns, vec![0, 1, 2]);
        // generators compose through apply: the pushed call re-dispatches
        // through the normal path, so caller predicates filter the enumeration
        let steps = run("apply([n], range.to(0, 3)), n > 1");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "n"), 2);
    }

    #[test]
    fn apply_dynamic_goal_over_a_carried_range_value() {
        // the transcript's second apply entry: the predicate is a variable
        // bound at run time — the reason apply is a runtime builtin
        let steps = run("r = range.to(0, 3), apply([n], r)");
        assert_eq!(steps.len(), 3);
        for (step, n) in steps.iter().zip([0, 1, 2]) {
            let b = step.as_ref().unwrap();
            assert_eq!(int_binding(b, "n"), n);
            assert_eq!(
                get(b, "r"),
                Value::box_(
                    crate::idents::id("range.to"),
                    vec![Value::int(0), Value::int(3)]
                )
            );
        }
        // and over a var-carried SYNTACTIC list (args list re-embedded via
        // value_to_term, box form)
        let steps = run("l = [n], apply(l, range.to(0, 3))");
        let ns: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "n"))
            .collect();
        assert_eq!(ns, vec![0, 1, 2]);
        // clause form with a var-carried args list
        let steps = run("l = [choice, 1, 2], apply(l, [x, y, z]:: x = z end)");
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "choice"), 2);
    }

    #[test]
    fn apply_clause_form_unifies_the_parameter_list() {
        // the language.md example: choice = 2 and ONLY choice is named
        // (clause-scoped x, y, z are not top-level vars)
        let steps = run("apply([choice, 1, 2], [x, y, z]:: x = z end)");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(int_binding(b, "choice"), 2);
        assert_eq!(b.len(), 1, "only choice is named: {:?}", b);
    }

    #[test]
    fn apply_length_mismatch_fails_without_running_the_body() {
        // the explicit length check: call_clause's zip truncates silently,
        // and this is the only path that can hit a mismatch. Without the
        // check the body would run with y unbound and succeed. Fail, not
        // throw (the list-unification reading).
        let steps = run("apply([1], double(x, y):: y = x + x end)");
        assert!(steps.is_empty());
    }

    #[test]
    fn apply_type_errors() {
        let mismatch = |src: &str, expected: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string(expected.into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        // non-list first arg (term shape + deref'd var cases)
        mismatch("apply(1, ok())", "list", "int");
        mismatch("apply(foo(1), ok())", "list", "box");
        mismatch("apply(unbound, ok())", "list", "var");
        // predicate arg: term shapes
        mismatch("apply([], 42)", "predicate", "int");
        mismatch(r#"apply([], "s")"#, "predicate", "str");
        mismatch("apply([], unbound)", "predicate", "var");
        // predicate arg: a var bound to a non-box value
        mismatch("s = \"str\", apply([], s)", "predicate", "string");
        // predicate arg: a var bound to a clause VALUE box now CALLS
        // (ADR-0033) — [x]:: with one slot vs. zero args fails the length
        // check (the list-unification reading)
        let steps = run("c = [x]:: ok() end, apply([], c)");
        assert!(steps.is_empty(), "arity mismatch fails, not throws");
        // @apply in expression position hoists a 3-arg call → dispatch miss
        let steps = run("x = @apply([1], ok())");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "apply/3 does not exist"
        );
    }

    // ---- The test surface (stdlib.md "Runtime vs. test assertions") ----
    //
    // Since ADR-0025's Tier-M migration the test.ok/test.fail/test.eq
    // assertions are DB-resident glossary clauses (over list.count,
    // string.display, string.concat, and native throw), so their semantics
    // tests ask against a machine whose basis holds the loaded glossary.

    /// The `run` harness over the real glossary: load (the `:load` path),
    /// sync the ident table, lower, ask. Returns the steps and the machine —
    /// the report/span entities resolve by name through the loaded ident
    /// table, because clause-constructed values carry the glossary's minted
    /// v7 ids rather than uuid5 derivations.
    fn run_loaded(src: &str) -> (Vec<Result<Vec<(String, Value)>, Value>>, Machine) {
        run_loaded_with(src, "")
    }

    /// [`run_loaded`], with an appendix of DB-notation entries loaded after
    /// the glossary — the stored-clause fixtures the effect-binding tests
    /// dispatch against.
    fn run_loaded_with(
        src: &str,
        appendix: &str,
    ) -> (Vec<Result<Vec<(String, Value)>, Value>>, Machine) {
        let glossary = crate::validator::read_stdlib_text().unwrap();
        let mut machine = crate::glossary::load_machine_with(&[&glossary, appendix]);
        let items = parse_top(src).expect("parse failed");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        let steps = machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        (steps, machine)
    }

    /// The message slot of a thrown report value (the test surface's
    /// failure diagnostic), matched by name through the loaded ident table.
    fn report_message(m: &Machine, v: &Value) -> String {
        let (head, items) = v.resolve_box().unwrap();
        assert_eq!(
            m.idents.name(&head),
            Some("report"),
            "expected a report: {v:?}"
        );
        items[0].resolve_string().unwrap().to_string()
    }

    #[test]
    fn test_ok_enumerates_the_wrapped_predicate() {
        // call form: exactly one solution of test.ok itself, no bindings leak
        let (steps, _) = run_loaded("test.ok(range.to(2, 0, 10))");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].as_ref().unwrap().is_empty());
        // multi-solution wrapped predicate: solutions beyond the first are
        // consumed (__test.gen yields two) — test.ok succeeds exactly once
        let (steps, _) = run_loaded("test.ok(__test.gen(x))");
        assert_eq!(steps.len(), 1);
        // clause form: free parameter slots enumerate as fresh variables
        let (steps, _) = run_loaded("test.ok([x]:: range.to(x, 0, 3) end)");
        assert_eq!(steps.len(), 1);
        // dynamic form: a call box carried in a variable
        let (steps, _) = run_loaded("g = range.to(2, 0, 3), test.ok(g)");
        assert_eq!(steps.len(), 1);
        // dynamic form: an anonymous clause literal materializes to the
        // loader's stored shape and reconstructs (the value→IR read path)
        let (steps, _) = run_loaded("c = [x]:: range.to(x, 0, 3) end, test.ok(c)");
        assert_eq!(steps.len(), 1);
    }

    #[test]
    fn test_ok_throws_the_report_on_zero_solutions() {
        let (steps, m) = run_loaded("test.ok(fail())");
        assert_eq!(steps.len(), 1);
        let v = steps[0].as_ref().unwrap_err();
        let (head, items) = v.resolve_box().unwrap();
        assert_eq!(m.idents.name(&head), Some("report"));
        assert_eq!(
            items[0],
            Value::string("test.ok: fail() had no solutions".into())
        );
        // the span slot is the zero span (offset, line, column)
        let (span_head, span_items) = items[1].resolve_box().unwrap();
        assert_eq!(m.idents.name(&span_head), Some("span"));
        assert_eq!(span_items.len(), 3);
        for s in span_items.iter() {
            assert_eq!(s.resolve_int().unwrap(), 0);
        }
    }

    #[test]
    fn test_ok_propagates_a_wrapped_throw_as_is() {
        // an error inside the wrapped predicate is an error, not an assertion
        // failure: the dispatch-miss throw surfaces unchanged
        let (steps, _) = run_loaded("test.ok(foo.bar(1))");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "foo.bar/1 does not exist"
        );
    }

    #[test]
    fn test_fail_is_the_zero_solutions_mirror() {
        let (steps, _) = run_loaded("test.fail(fail())");
        assert_eq!(steps.len(), 1);
        let (steps, m) = run_loaded("test.fail(ok())");
        assert_eq!(
            report_message(&m, steps[0].as_ref().unwrap_err()),
            "test.fail: ok() had 1 solution"
        );
        let (steps, m) = run_loaded("test.fail(__test.gen(x))");
        assert_eq!(
            report_message(&m, steps[0].as_ref().unwrap_err()),
            "test.fail: __test.gen(x) had 2 solutions"
        );
    }

    #[test]
    fn test_eq_unifies_or_throws_the_report() {
        // unification binds expected-side variables as any predicate would
        let (steps, _) = run_loaded("test.eq(x, 42), x = 42");
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "x"), 42);
        let (steps, m) = run_loaded("test.eq(1, 2)");
        assert_eq!(
            report_message(&m, steps[0].as_ref().unwrap_err()),
            "test.eq: expected 1, received 2"
        );
    }

    #[test]
    fn test_heads_reject_wrong_arities() {
        // the migrated clauses dispatch at their predicate() arity; other arities
        // miss like any (name, arity) with no clause
        let (steps, _) = run_loaded("test.ok(1, 2)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "test.ok/2 does not exist"
        );
        let (steps, _) = run_loaded("test.eq(1)");
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "test.eq/1 does not exist"
        );
    }

    #[test]
    fn stored_control_flow_reconstructs_from_materialized_values() {
        // the machine's own materialization of control flow round-trips
        // through the stored-predicate reader: a clause literal whose body lowers
        // to IfElse/Catch materializes to the documented boxes
        // (try_then_else(3 predicate lists) — the IfElse serialization box,
        // ADR-0030(6) — catch(handlerClause, [body])), and
        // stored_predicates rebuilds runnable IR from them — the same shapes the
        // glossary loader compiles. Both control-flow provenances (loader-
        // minted v7 heads, machine-materialized UUIDv5 heads) resolve by
        // name and run identically.
        let (steps, _) =
            run_loaded("c = [x]:: try x = 1 then test.eq(x, 1) else fail() end end, test.ok(c)");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        let (steps, _) =
            run_loaded("c = [e]:: catch(err:: test.eq(err, 1) end, [throw(1)]) end, test.ok(c)");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
    }

    // ---- The lift converters (stdlib.md "Booleans, options, and results") ----
    //
    // boolean/option/result are DB-resident glossary clauses (the Tier-M
    // shape over list.count + the soft cut; option/result additionally
    // apply the predicate with a prepended value slot and result wraps the
    // whole structure in a catch-all), so their semantics tests ask against
    // a machine whose basis holds the loaded glossary — same harness as the
    // test.* surface above. The positive paths also self-host in the
    // entries' test() attrs; these tests pin the negative paths and the
    // thrown/reified value shapes.

    /// The head name of a thrown or bound error-shaped box, resolved by name
    /// through the loaded ident table (clause-constructed values carry the
    /// glossary's minted v7 ids; engine-constructed ones the uuid5
    /// derivations — only the NAME is comparable across provenances).
    fn box_head_name(m: &Machine, v: &Value) -> String {
        let (head, _) = v.resolve_box().unwrap();
        m.idents.name(&head).unwrap().to_string()
    }

    #[test]
    fn boolean_lifts_success_and_failure() {
        // call forms (the test.ok wrapped-predicate convention) — the test.eq
        // conjunction yields the SOLUTION (a mismatch would throw the
        // report, also one step, so is_ok is the load-bearing half)
        let (steps, _) = run_loaded("boolean(b, ok()), test.eq(b, ok())");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        let (steps, _) = run_loaded("boolean(b, fail()), test.eq(b, fail())");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        // zero solutions of the wrapped predicate → fail(); exactly one → ok()
        let (steps, _) = run_loaded("boolean(b, int(\"no\")), test.eq(b, fail())");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        // clause-form and dynamic wrapped predicates work (no value slot needed)
        let (steps, _) = run_loaded("boolean(b, [v]:: v = 5 end), test.eq(b, ok())");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        let (steps, _) = run_loaded("c = [v]:: v = 5 end, boolean(b, c), test.eq(b, ok())");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        // multi-solution wrapped predicate throws the determinism assertion
        let (steps, m) = run_loaded("boolean(b, range.to(x, 1, 3))");
        assert_eq!(steps.len(), 1);
        let v = steps[0].as_ref().unwrap_err();
        assert_eq!(box_head_name(&m, v), "db.error.multiple_solutions");
        let (_, items) = v.resolve_box().unwrap();
        assert_eq!(items[0], Value::int(2), "half-open range: 1, 2");
        // a throw inside the wrapped predicate propagates (lifting throws is
        // result's job, not boolean's)
        let (steps, _) = run_loaded("boolean(b, foo.bar(1))");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            thrown_message(steps[0].as_ref().unwrap_err()),
            "foo.bar/1 does not exist"
        );
    }

    #[test]
    fn option_binds_the_value_slot() {
        // partial calls under apply's prepend convention (out-first, so the
        // prepended slot IS the predicate's output slot) — is_ok guards against
        // the vacuous one-step report throw (see boolean above)
        let (steps, _) = run_loaded("option(o, list.first([10, 20])), test.eq(o, ok(10))");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        // zero-solution predicates yield fail() with no error component
        let (steps, _) = run_loaded("option(o, list.first([])), test.eq(o, fail())");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        // a named clause called with the BARE box (zero items) takes the
        // slot as its parameter — five() reads five(value) (the code-in-DB
        // route for arbitrary bodies); arity must stay at the clause's
        let (steps, _) = run_loaded(concat!(
            "five(v):: v = 5 end, ",
            "option(o, five()), test.eq(o, ok(5))"
        ));
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        // multi-solution predicates throw the determinism assertion
        let (steps, m) = run_loaded("two(v):: range.to(v, 0, 2) end, option(o, two())");
        assert_eq!(steps.len(), 1);
        let v = steps[0].as_ref().unwrap_err();
        assert_eq!(box_head_name(&m, v), "db.error.multiple_solutions");
        let (_, items) = v.resolve_box().unwrap();
        assert_eq!(items[0], Value::int(2), "half-open range: 0, 1");
        // clause VALUES apply too (ADR-0033): the lift converter's
        // apply([value], c) calls the value — bindings through the params
        // only, no environment (named clauses and stored values are the
        // environment-free callable forms)
        let (steps, _) = run_loaded("c = [v]:: v = 5 end, option(o, c)");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        let (_, items) = steps[0]
            .as_ref()
            .unwrap()
            .iter()
            .find(|(n, _)| n == "o")
            .unwrap();
        let (head, _) = items.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("ok"));
    }

    #[test]
    fn result_reifies_throws_and_yields_exactly_one_solution() {
        // success and zero-solution paths mirror option (is_ok guards the
        // test.eq conjunctions — see boolean above)
        let (steps, _) = run_loaded("result(r, list.first([7])), test.eq(r, ok(7))");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        let (steps, _) = run_loaded("result(r, list.first([])), test.eq(r, fail())");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        // a thrown value reifies as fail(error) — any value, via the
        // catch-all handler. The session-defined thrower is called with the
        // BARE box (thrower() reads thrower(value) under the prepend
        // convention — a partial call would miss at the shifted arity) and
        // BINDS its param before throwing (the param aliases the slot var;
        // throwing an unbound var would throw the var itself, materialize's
        // one-level resolution). The binding is captured through list.collect
        // (deep-resolved at solution time): a plain test.eq against an
        // unbound out would unify and pass vacuously, and post-backtracking
        // subst state no longer reflects the solution — the collected list
        // is the ground truth for the handler binding the clause's out, i.e.
        // the loader's handler-scope property this pins
        let (steps, _) = run_loaded(concat!(
            "thrower(v):: v = \"boom\", throw(v) end, ",
            "list.collect(rs, [x]:: result(x, thrower()) end), ",
            "test.eq(rs, [fail(\"boom\")])"
        ));
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_ok());
        // the multi-solution assertion reifies too — result always yields
        // exactly one solution
        let (steps, m) = run_loaded("two(v):: range.to(v, 0, 2) end, result(r, two())");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        let r = b.iter().find(|(n, _)| n == "r").unwrap().1.clone();
        let (head, items) = r.resolve_box().unwrap();
        assert_eq!(m.idents.name(&head), Some("fail"), "r is a fail box: {r:?}");
        let (err_head, err_items) = items[0].resolve_box().unwrap();
        assert_eq!(
            m.idents.name(&err_head),
            Some("db.error.multiple_solutions")
        );
        assert_eq!(err_items[0], Value::int(2), "half-open range: 0, 1");
        // engine throws reify with their payload intact (the arithmetic
        // family's type_mismatch, thrown from inside the applied call)
        let (steps, m) = run_loaded("result(r, +(1, \"x\"))");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        let r = b.iter().find(|(n, _)| n == "r").unwrap().1.clone();
        let (head, items) = r.resolve_box().unwrap();
        assert_eq!(m.idents.name(&head), Some("fail"));
        assert_eq!(box_head_name(&m, &items[0]), "db.error.type_mismatch");
        let (_, err_items) = items[0].resolve_box().unwrap();
        assert_eq!(
            err_items,
            im::Vector::from(vec![
                Value::string("number".into()),
                Value::string("string".into())
            ])
        );
        // the predicate slot missing entirely (an unbound var) throws apply's
        // type_mismatch — reified like any throw
        let (steps, m) = run_loaded("result(r, g)");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        let r = b.iter().find(|(n, _)| n == "r").unwrap().1.clone();
        let (head, items) = r.resolve_box().unwrap();
        assert_eq!(m.idents.name(&head), Some("fail"));
        assert_eq!(box_head_name(&m, &items[0]), "db.error.type_mismatch");
    }

    // ---- Phase ③: clause-head expressions in reverse (item 1) ----

    #[test]
    fn clause_head_expressions_run_in_reverse() {
        // end placement's new capability: the head expression computes per
        // solution, after the body binds x
        let steps = run("p(x, x + 1):: range.to(x, 1, 4) end, p(n, m)");
        assert_eq!(steps.len(), 3);
        for (step, (n, m)) in steps.iter().zip([(1, 2), (2, 3), (3, 4)]) {
            let b = step.as_ref().unwrap();
            assert_eq!((int_binding(b, "n"), int_binding(b, "m")), (n, m));
        }
    }

    #[test]
    fn head_hoist_effect_order_edge_is_accepted() {
        // with caller-unbound args, body effects run BEFORE a
        // head-expression hoist throws — the relational reading ADR-0015(b)
        // already takes for comprehension heads, asserted deliberately
        let mut machine = Machine::new();
        let items = parse_top("p(x + 1):: log(\"side\") end, p(n)").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 1);
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("number".into()));
        assert_eq!(items[1], Value::string("var".into()));
        assert_eq!(sols.take_emitted(), vec!["side\n"]);
    }

    // ---- Phase ④: catch/throw + the handler choicepoint ----

    fn str_of(v: &Value) -> String {
        match &*v.0 {
            crate::value::ValueData::String(s) => s.clone(),
            other => panic!("expected a string, got {other:?}"),
        }
    }

    /// The machine-level rendering of a thrown value at the root boundary
    /// (the REPL wraps; the kernel returns the raw payload).
    fn err_of(steps: &[Result<Vec<(String, Value)>, Value>]) -> &Value {
        steps[0].as_ref().expect_err("expected a throw")
    }

    #[test]
    fn catch_runs_the_handler_and_resumes_after_the_catch_block() {
        // language.md's A, B, C example: the thrown bindings arrive through
        // the pattern; predicates after the throw are unreachable; control
        // resumes AFTER the catch block
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "catch(bar(message):: log(\"B\") end, ",
            "[log(\"A\"), throw(bar(\"error\")), log(\"unreachable\")]), log(\"C\")"
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 1);
        let b = &steps[0].as_ref().unwrap().bindings;
        assert_eq!(str_binding(b, "message"), "error");
        assert_eq!(b.len(), 1, "only the pattern var is named");
        assert_eq!(sols.take_emitted(), vec!["A\n", "B\n", "C\n"]);
    }

    #[test]
    fn catch_all_binds_any_payload() {
        // ADR-0016's bare-variable catch-all: `err = 42`
        let steps = run("catch(err:: log(err) end, [throw(42)])");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(int_binding(b, "err"), 42);
    }

    #[test]
    fn bubbling_skips_mismatched_handlers_and_their_continuations() {
        // bar(1, 2) fails to unify with the inner bar(m) (arity mismatch),
        // pops past it, and is caught by the outer bar(a, b) handler; each
        // pop restores its own catch-entry state, so the inner catch's
        // trailing log(\"mid\") is DISCARDED (the ISO continuation reading)
        // and the inner pattern m stays unbound
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "catch(bar(a, b):: log([a, b]) end, ",
            "[catch(bar(m):: log(m) end, [throw(bar(1, 2)), log(\"no\")]), log(\"mid\")]), ",
            "log(\"outer\")"
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 1);
        let b = &steps[0].as_ref().unwrap().bindings;
        assert_eq!(int_binding(b, "a"), 1);
        assert_eq!(int_binding(b, "b"), 2);
        // the inner pattern never bound: m renders as an unbound var leaf
        let m = &b.iter().find(|(n, _)| n == "m").unwrap().1;
        assert!(
            matches!(&*m.0, crate::value::ValueData::Var { .. }),
            "m = _"
        );
        // mid and no never ran; the outer handler and outer continuation did
        assert_eq!(sols.take_emitted(), vec!["[1, 2]\n", "outer\n"]);
        // display order: first occurrence (a, b from the outer head, m inner)
        let names: Vec<&str> = b.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["a", "b", "m"]);
    }

    #[test]
    fn non_matching_handler_bubbles_to_the_root() {
        // no enclosing handler matches bar("error"): the stream ends and the
        // RAW payload is returned — the unhandled wrap is the REPL's, not the
        // kernel's
        let steps = run("catch(foo(x):: ok() end, [throw(bar(\"error\"))])");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            err_of(&steps),
            &Value::box_(
                crate::idents::id("bar"),
                vec![Value::string("error".into())]
            )
        );
    }

    #[test]
    fn handler_failure_fails_the_whole_catch() {
        // ADR-0034's commitment rule (resolving open question #21): the head
        // alone selects; a committed receiver's body is an ordinary body —
        // its failure is ordinary failure, never a retry elsewhere. The
        // catch contributes zero solutions; predicates after it do not run
        let mut machine = Machine::new();
        let items = parse_top("catch(bar(m):: fail() end, [throw(bar(1))]), log(\"after\")")
            .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let steps: Vec<_> = machine.ask(predicate, named).collect();
        assert!(steps.is_empty(), "a failed catch leaves no solution line");
    }

    #[test]
    fn enum_wide_head_catches_every_standard_case() {
        // ADR-0034's type-member matching (resolving open question #50): a
        // head naming the db.error schema catches any case box, seeded
        // core-side so a bare session has the whole enum
        for (src, expected_head) in [
            ("throw(db.error.not_found(v))", "db.error.not_found"),
            (
                "throw(db.error.type_mismatch(\"list\", \"map\"))",
                "db.error.type_mismatch",
            ),
            ("throw(db.error.unhandled(1))", "db.error.unhandled"),
            ("throw(db.error.wrapped(\"ctx\", 7))", "db.error.wrapped"),
            (
                "throw(db.error.does_not_exist(\"foo\", 2))",
                "db.error.does_not_exist",
            ),
        ] {
            let steps = run(&format!("catch(db.error(err):: ok() end, [{src}])"));
            assert_eq!(steps.len(), 1, "{src}: caught, one solution");
            assert!(
                steps[0].is_ok(),
                "{src}: the enum-wide head catches the case"
            );
            let _ = expected_head; // head asserted by the binding test below
        }
    }

    #[test]
    fn enum_wide_head_binds_the_whole_error_box() {
        // the single slot unifies with the WHOLE thrown value — the case
        // split then happens by ordinary box unification in the handler
        let steps = run(concat!(
            "catch(db.error(err):: err = db.error.type_mismatch(exp, got) end, ",
            "[throw(db.error.type_mismatch(\"list\", \"map\"))])"
        ));
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(str_binding(b, "exp"), "list");
        assert_eq!(str_binding(b, "got"), "map");
    }

    #[test]
    fn zero_slot_schema_head_filters_without_binding() {
        let steps = run("catch(db.error():: log(\"err\") end, [throw(db.error.not_found(1))])");
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].as_ref().unwrap().len(), 0, "no bindings");
    }

    #[test]
    fn two_slot_schema_head_never_matches() {
        // a schema is not a constructor: `db.error(a, b)` has no item-level
        // reading, so it matches nothing (documented degenerate form)
        let steps = run("catch(db.error(a, b):: ok() end, [throw(db.error.not_found(1))])");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_err(), "the degenerate head declines");
    }

    #[test]
    fn non_box_throws_pass_schema_heads() {
        // only boxes have head entities; strings, ints, lists alike bubble
        // past a schema head to the catch-all or the root
        let steps = run("catch(db.error(err):: ok() end, [throw(\"boom\")])");
        assert_eq!(steps.len(), 1);
        assert_eq!(err_of(&steps), &Value::string("boom".into()));
    }

    #[test]
    fn exact_case_head_still_requires_the_exact_case() {
        // exact-case heads are unchanged: a different case of the same enum
        // is NOT caught by naming one case (unification stays case-exact)
        let steps = run(concat!(
            "catch(db.error.not_found(x):: ok() end, ",
            "[throw(db.error.type_mismatch(\"list\", \"map\"))])"
        ));
        assert_eq!(steps.len(), 1);
        assert!(steps[0].is_err(), "a sibling case is not an exact match");
    }

    #[test]
    fn schema_head_slot_is_a_pattern_against_the_whole_value() {
        // the slot is an ordinary unification position against the whole
        // thrown value — family filter at the head, exact shape-match in the
        // slot (the two mechanisms compose)
        let steps = run(concat!(
            "catch(db.error(db.error.wrapped(ctx, cause)):: ok() end, ",
            "[throw(db.error.wrapped(\"ctx\", 7))])"
        ));
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(str_binding(b, "ctx"), "ctx");
        assert_eq!(int_binding(b, "cause"), 7);
    }

    #[test]
    fn committed_receiver_is_not_retried_by_an_outer_schema_head() {
        // ADR-0034's commitment rule with two family heads: the inner head
        // MATCHES, so the inner receiver is committed — its handler's
        // failure is ordinary failure and the outer db.error head is never
        // consulted (no bubble-up); the whole computation has zero solutions
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "catch(db.error(o):: log(\"outer\") end, ",
            "[catch(db.error(i):: fail() end, [throw(db.error.not_found(1))])])"
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert!(steps.is_empty(), "commitment: no retry, no solutions");
        assert!(sols.take_emitted().is_empty(), "outer handler never ran");
    }

    #[test]
    fn transitive_subenum_matches_the_root_enum_head() {
        // membership is transitive through extends edges: a case of a
        // user-declared sub-enum is caught by the root enum's head — types
        // are data, so the edges are ordinary datoms (an open family)
        let mut machine = Machine::new();
        let datoms = vec![
            Datom {
                entity: crate::idents::id("toy.case"),
                attribute: crate::idents::DB_SCHEMA,
                op: Op::Assert,
                value: Value::box_(crate::idents::id("toy.enum"), Vec::new()),
                tx: uuid::Uuid::nil(),
            },
            Datom {
                entity: crate::idents::id("toy.enum"),
                attribute: crate::idents::DB_SCHEMA,
                op: Op::Assert,
                value: Value::box_(crate::idents::DB_SCHEMA, Vec::new()),
                tx: uuid::Uuid::nil(),
            },
            Datom {
                entity: crate::idents::id("toy.enum"),
                attribute: crate::idents::DB_SCHEMA_EXTENDS,
                op: Op::Assert,
                value: Value::box_(crate::idents::id("db.error"), Vec::new()),
                tx: uuid::Uuid::nil(),
            },
        ];
        machine
            .db
            .transact(&mut machine.checkout, None, datoms)
            .expect("sub-enum edges transact");
        let items =
            parse_top("catch(db.error(err):: log(err) end, [throw(toy.case(7))])").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 1, "the sub-enum case is caught family-wide");
        assert_eq!(sols.take_emitted(), vec!["toy.case(7)\n"]);
    }

    #[test]
    fn handler_backtracks_and_post_catch_goals_rerun_per_solution() {
        // two handler solutions (range.to(k, 1, 3) is half-open: 1, 2), each
        // flowing into the predicates after the catch; the pattern binding m = 3
        // is visible in every solution (first fix, then the re-run)
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "catch(bar(m):: range.to(k, 1, m), log(k) end, [throw(bar(3))]), ",
            "log(\"after\")"
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 2);
        for (step, (m, k)) in steps.iter().zip([(3, 1), (3, 2)]) {
            let b = &step.as_ref().unwrap().bindings;
            assert_eq!((int_binding(b, "m"), int_binding(b, "k")), (m, k));
        }
        // The schedule is the pinned base policy (ADR-0045 decisions 2/5):
        // the handler's k=1 branch logs, then its parked k=2 sibling steps
        // at the boundary (logs 2), then the sender's continuation (after)
        // and the sibling's continuation (after). Deterministic, but
        // non-contractual — only the solution set and slot order are.
        assert_eq!(
            sols.take_emitted(),
            vec!["1\n", "2\n", "after\n", "after\n"]
        );
    }

    #[test]
    fn throw_over_an_if_else_suppresses_else() {
        // a throw is abortive, not a failure: unwinding discards the
        // IfElseGuard — else never runs; the handler body's x = m writes the
        // ENCLOSING x, which the predicate after the catch reads (the
        // handler-scope pin's discriminating behavior); witness leftovers
        // are harmless
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "catch(bar(m):: x = m end, ",
            "[try throw(bar(9)) then x = 1 else x = 2 end, log(\"never\")]), ",
            "log(x)"
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 1);
        let b = &steps[0].as_ref().unwrap().bindings;
        assert_eq!((int_binding(b, "m"), int_binding(b, "x")), (9, 9));
        assert_eq!(sols.take_emitted(), vec!["9\n"]);
    }

    #[test]
    fn throw_with_a_computed_payload() {
        // the payload may be bound at run time (ADR-0011 decision 6 — the
        // reason throw is a runtime builtin)
        let steps = run("x = 5, throw(bar(x))");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            err_of(&steps),
            &Value::box_(crate::idents::id("bar"), vec![Value::int(5)])
        );
    }

    #[test]
    fn handler_body_writes_are_visible_after_the_catch() {
        // the stdlib.md result/2 sketch's handler shape — out = fail(err)
        // must bind the CALLER's out (the only reading under which the
        // sketch works; the handler-scope pin)
        let steps = run(concat!(
            "catch(error(err):: out = fail(err) end, [throw(error(7))]), ",
            "log(out)"
        ));
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(int_binding(b, "err"), 7);
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").unwrap().1,
            Value::box_(crate::idents::id("fail"), vec![Value::int(7)]),
            "fail(err) in expression position is the fail VALUE carrying err"
        );
    }

    #[test]
    fn handler_rerun_under_an_outer_generator_rebinds_cleanly() {
        // the no-rename soundness argument, exercised: an outer generator
        // re-runs the catch body, which re-establishes a FRESH Catch CP whose
        // entry subst has the pattern vars unbound again — the second event
        // re-binds m cleanly (no stale binding from the first event)
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "range.to(i, 1, 4), catch(bar(m):: log(m) end, [throw(bar(i))])"
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 3);
        for (step, (i, m)) in steps.iter().zip([(1, 1), (2, 2), (3, 3)]) {
            let b = &step.as_ref().unwrap().bindings;
            assert_eq!((int_binding(b, "i"), int_binding(b, "m")), (i, m));
        }
        assert_eq!(sols.take_emitted(), vec!["1\n", "2\n", "3\n"]);
    }

    #[test]
    fn catch_inside_a_collect_body_feeds_the_head_slot() {
        // the phase-③ hand-off item, inward direction: the handler CP is
        // pushed inside the enumeration and pops inside it; the handler
        // body's x IS the comprehension's head slot (only possible because
        // the handler lowers in the enclosing scope) — collects [99]
        let steps = run("l = [x for catch(err:: x = 99 end, [throw(\"no\")])]");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            list_binding(steps[0].as_ref().unwrap(), "l"),
            vec![Value::int(99)]
        );
    }

    #[test]
    fn throw_crosses_the_collect_boundary_outward() {
        // the outward direction: the body's throw restores the enumeration's
        // state, then unwinds OUTSIDE the collect to the enclosing catch
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "q(l):: l = [x for range.to(x, 1, 3), throw(bar(x))] end\n",
            "catch(bar(m):: log(m) end, [q(l)])"
        ))
        .expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 1);
        let b = &steps[0].as_ref().unwrap().bindings;
        assert_eq!(int_binding(b, "m"), 1);
        let l = &b.iter().find(|(n, _)| n == "l").unwrap().1;
        assert!(
            matches!(&*l.0, crate::value::ValueData::Var { .. }),
            "l = _"
        );
        assert_eq!(sols.take_emitted(), vec!["1\n"]);
    }

    #[test]
    fn collect_inside_catch_inside_collect_nests() {
        // the catch CP pushed BELOW the outer enumeration's checkpoint
        // (enclosing the collect call) survives the restore intact — the
        // unwind from the inner collect's body reaches it normally. Only
        // `outer` is named (the comprehension's m is its binding slot; the
        // catch body's m2 and the inner collect's x first occur inside
        // clauses, so they are clause-local — the Prolog rule, ADR-0033).
        let steps = run(concat!(
            "outer = [m for catch(bar(m):: ok() end, ",
            "[list.collect(m2, [x]:: range.to(x, 1, 2), throw(bar(x)) end)])]"
        ));
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            list_binding(b, "outer"),
            vec![Value::int(1)],
            "one catch event: the throw popped the outer collect's enumeration too"
        );
    }

    #[test]
    fn standard_error_throws_match_by_exact_case() {
        // entry 10: exact-case matching on a standard error value; y() in
        // argument position is inert box DATA, so the throw is
        // type_mismatch("number", "box") and the handler matches; z is left
        // unbound (the hoisted +(t, 1, y()) threw before z = ran)
        let steps = run(concat!(
            "catch(db.error.type_mismatch(e, r):: log(r) end, ",
            "[z = 1 + y(), fail()])"
        ));
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            str_of(&b.iter().find(|(n, _)| n == "e").unwrap().1),
            "number"
        );
        assert_eq!(str_of(&b.iter().find(|(n, _)| n == "r").unwrap().1), "box");
        let z = &b.iter().find(|(n, _)| n == "z").unwrap().1;
        assert!(
            matches!(&*z.0, crate::value::ValueData::Var { .. }),
            "z = _"
        );
        // a standard error crossing the root comes back raw (the REPL wraps)
        let steps = run("throw(db.error.not_found(foo()))");
        let (head, items) = err_of(&steps).resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.not_found"));
        assert_eq!(items[0], Value::box_(crate::idents::id("foo"), vec![]));
    }

    #[test]
    fn unbound_payload_throws_and_aliases_the_catch_all() {
        // pinned: an unbound argument materializes to a trail var and is
        // thrown; the catch-all pattern var unifies with it by ALIASING —
        // one variable, no rename, no copy. The solution carries the shared
        // unbound slot (rendering `_`), exactly the Prolog ball reading.
        let steps = run("catch(err:: ok() end, [throw(what)])");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        let err = &b.iter().find(|(n, _)| n == "err").unwrap().1;
        assert!(
            matches!(&*err.0, crate::value::ValueData::Var { .. }),
            "err = _ — the aliased unbound slot"
        );
        // and the alias is live: with a handler body predicate binding through
        // the pattern, the thrown var's binding shows through
        let steps = run("catch(err:: x = err end, [throw(what), what = 41])");
        assert_eq!(steps.len(), 1);
        // predicates after the throw are unreachable (what = 41 never runs); the
        // handler binds x = err (still unbound). Assert all three stay _:
        let b = steps[0].as_ref().unwrap();
        for name in ["err", "x", "what"] {
            let v = &b.iter().find(|(n, _)| n == name).unwrap().1;
            assert!(
                matches!(&*v.0, crate::value::ValueData::Var { .. }),
                "{name} = _"
            );
        }
    }

    #[test]
    fn non_ground_map_payload_fails_the_throw() {
        // the None-payload pin: a map-shaped payload with a non-ground key
        // cannot be produced — the throw fails (ADR-0004's dynamic rule),
        // so the catch body contributes nothing and the entry fails
        let steps = run("catch(err:: ok() end, [throw({_, 1})])");
        assert!(steps.is_empty());
    }

    #[test]
    fn splat_hoisted_catch_dispatch_misses() {
        // `@catch(h, [g])` hoists catch(out, h, [g]) — control constructs
        // are not value-producing; the pinned outcome is a does-not-exist
        // throw at run time (the @apply → apply/3 precedent)
        let steps = run("x = @catch(err:: ok() end, [ok()])");
        assert_eq!(thrown_message(err_of(&steps)), "catch/3 does not exist");
    }

    // ---- Phase ⑤: the session database (ADR-0022(g) as amended) ----

    /// Lower + run one top-level entry against ONE machine — the session:
    /// db, checkout, ident table, and clause store persist across entries;
    /// transactions are effects and are never rolled back.
    fn run_entry(machine: &mut Machine, src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect()
    }

    /// Run a sequence of entries against one machine (the session).
    fn run_entries(srcs: &[&str]) -> Vec<Vec<Result<Vec<(String, Value)>, Value>>> {
        let mut machine = Machine::new();
        srcs.iter()
            .map(|src| run_entry(&mut machine, src))
            .collect()
    }

    /// All solutions' binding for `name`, sorted (for set/multiset asserts
    /// that must not predict uuid order).
    fn sorted_values(runs: &[Result<Vec<(String, Value)>, Value>], name: &str) -> Vec<Value> {
        let mut vs: Vec<Value> = runs
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .map(|b| get(b, name))
            .collect();
        vs.sort();
        vs
    }

    /// One `out` map entry: the value bound to variable `var_name` inside
    /// the out map of binding `out_name`.
    fn out_field(b: &[(String, Value)], out_name: &str, var_name: &str) -> Value {
        let out = get(b, out_name);
        let m = out.resolve_map().expect("out is a map");
        for (k, v) in m.iter() {
            let (name, id) = k.resolve_var().expect("varref key");
            assert!(id.is_some(), "out keys are id-carrying varrefs");
            if name == var_name {
                return v.clone().expect("bound");
            }
        }
        panic!("no {var_name} key in out");
    }

    fn err_box_of(r: &Result<Vec<(String, Value)>, Value>) -> (uuid::Uuid, im::Vector<Value>) {
        r.as_ref()
            .expect_err("expected a throw")
            .resolve_box()
            .unwrap()
    }

    #[test]
    fn writes_round_trip_and_probes_match() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.one(), attr.color(), 1], [thing.two(), attr.color(), 2]])",
            // all-bound probe (EavtProbe): ground slots test membership
            "db.datom(thing.one(), attr.color(), 1)",
            "db.datom(thing.one(), attr.color(), 2)",
            // (attr, value) before any AVET declaration: AEVT range + filter
            "db.datom(e, attr.color(), 1)",
        ]);
        assert_eq!(runs[0].len(), 1);
        assert!(
            runs[0][0].as_ref().unwrap().is_empty(),
            "ok(): no named vars"
        );
        assert_eq!(runs[1].len(), 1, "probe hit");
        assert!(runs[2].is_empty(), "probe miss: fail-never-error");
        let b = runs[3][0].as_ref().unwrap();
        assert_eq!(
            get(b, "e"),
            Value::box_(crate::idents::id("thing.one"), vec![])
        );
    }

    #[test]
    fn datom_shapes_end_to_end() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.a(), attr.x(), 1], [thing.b(), attr.x(), 2], [thing.a(), attr.y(), 3]])",
            // entity+attr (EAVT range on the (e,a) prefix)
            "db.datom(thing.a(), at, v)",
            // attr-only (AEVT range)
            "db.datom(e, attr.x(), v)",
            // entity-only (EAVT range on the entity prefix)
            "db.datom(thing.a(), a, v)",
            // value-only (scan + value filter)
            "db.datom(e, a, 2)",
            // scan (nothing bound): every datom — 14 seed idents + 3 data +
            // this tx's command datom (the boot/seed transactions carry
            // none — ADR-0049's genesis exemption)
            "n = [1 for db.datom(e, a, v)]",
        ]);
        // entity+attr: thing.a's datoms (attr.x@1, attr.y@3) in attr-uuid
        // order — assert the multiset, not the sequence
        let ats: Vec<Value> = runs[1]
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .map(|b| get(b, "at"))
            .collect();
        assert_eq!(ats.len(), 2);
        assert!(ats.contains(&Value::box_(crate::idents::id("attr.x"), vec![])));
        assert!(ats.contains(&Value::box_(crate::idents::id("attr.y"), vec![])));
        assert_eq!(
            sorted_values(&runs[1], "v"),
            vec![Value::int(1), Value::int(3)]
        );
        // attr-only over attr.x: both entities, values 1 and 2
        assert_eq!(runs[2].len(), 2);
        assert_eq!(
            sorted_values(&runs[2], "v"),
            vec![Value::int(1), Value::int(2)]
        );
        // entity-only on thing.a: 2 datoms
        assert_eq!(runs[3].len(), 2);
        // value-only: value 2 lives on thing.b/attr.x
        assert_eq!(runs[4].len(), 1);
        let b = runs[4][0].as_ref().unwrap();
        assert_eq!(
            get(b, "e"),
            Value::box_(crate::idents::id("thing.b"), vec![])
        );
        // scan: 18 (core idents — predicate joined at ADR-0048 stage 3's
        // defines-transact seeding, db.error.message at the message-table
        // migration; ok/fail included) + the core schema-graph seeds
        // (ADR-0034's receiver-head matching reads them) + 3 data + 1
        // data-tx command (the db.transact stamp — the submitted triples
        // list, ADR-0049) + 16 message-table seeds (the 8 case names'
        // db.ident registrations, the 8 message clauses — db.error.storage
        // joined at ADR-0050's durable write path); the boot/seed/load
        // transactions carry NO command datom (the genesis exemption,
        // ADR-0049 decision 3 — their nil stamps retired at the migration)
        let n = list_binding(runs[5][0].as_ref().unwrap(), "n");
        // ADR-0206 adds the core `db.tx.at` ident (+1) and the stamped
        // commit-time metadata datom on every non-replay transaction: the
        // two boot transactions, the message-table seed transaction, and
        // the data transaction (+4).
        assert_eq!(
            n.len(),
            crate::idents::ALL.len()
                + crate::idents::SCHEMA_MEMBERSHIP_SEEDS.len()
                + crate::idents::SCHEMA_EXTENDS_SEEDS.len()
                + 3
                + 1
                + 4
                + 16
        );
    }

    #[test]
    fn datom_non_ref_slots_fail_never_error() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.e(), attr.k(), 1]])",
            // entity/attr slots hold uuid values: a ground non-ref slot can
            // never match — fail, never an error (pinned decision 4)
            "db.datom(5, attr.k(), v)",
            "db.datom(\"e\", attr.k(), v)",
            "db.datom(foo(1), attr.k(), v)",
            // a partially-ground entity slot: also never-match (unification
            // against a stored 0-item box cannot succeed — id or arity)
            "db.datom(foo(u), attr.k(), v)",
            // ground non-ref attr slot
            "db.datom(thing.e(), 7, v)",
            // an unknown attr (a ref naming no datoms): plain miss
            "db.datom(thing.e(), attr.nope(), v)",
        ]);
        for (i, r) in runs[1..].iter().enumerate() {
            assert!(r.is_empty(), "entry {} must fail", i + 1);
        }
    }

    #[test]
    fn index_order_composes_and_duplicates_match_twice() {
        let runs = run_entries(&[
            // one entity, values asserted in separate txs: the AEVT order
            // within (attr, entity) is value-ascending — deterministic
            // without predicting uuid order
            "db.transact(_, [[thing.e(), attr.k(), 3]])",
            "db.transact(_, [[thing.e(), attr.k(), 1]])",
            "db.transact(_, [[thing.e(), attr.k(), 2]])",
            // db.datom feeding list.collect preserves index order
            "l = [v for db.datom(thing.e(), attr.k(), v)]",
            // duplicate assert (same value, new tx, no retract): matches
            // twice, adjacent (tx is the final key component)
            "db.transact(_, [[thing.e(), attr.k(), 2]])",
            "l2 = [v for db.datom(thing.e(), attr.k(), v)]",
        ]);
        let l = list_binding(runs[3][0].as_ref().unwrap(), "l");
        assert_eq!(l, vec![Value::int(1), Value::int(2), Value::int(3)]);
        let l2 = list_binding(runs[5][0].as_ref().unwrap(), "l2");
        assert_eq!(
            l2,
            vec![Value::int(1), Value::int(2), Value::int(2), Value::int(3)]
        );
    }

    #[test]
    fn retracted_datoms_absent_from_every_shape() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.e(), attr.k(), 7]])",
            "db.datom(thing.e(), attr.k(), 7)",
            "db.retract(_, [[thing.e(), attr.k(), 7]])",
            "db.datom(thing.e(), attr.k(), 7)",
            "db.datom(e, attr.k(), v)",
            // re-assert visible again
            "db.transact(_, [[thing.e(), attr.k(), 7]])",
            "db.datom(thing.e(), attr.k(), 7)",
        ]);
        assert_eq!(runs[1].len(), 1);
        assert!(runs[3].is_empty());
        assert!(runs[4].is_empty(), "absent from the attr-only shape too");
        assert_eq!(runs[6].len(), 1);
    }

    #[test]
    fn snapshot_at_call_holds_across_a_transact() {
        // Pin 2's discriminating test: the choicepoint-holding clause's
        // db.datom enumerated its rows BEFORE any write; each candidate
        // drives a transact, then fails. With live reads the resumed
        // enumeration would see the new rows and loop forever; with
        // snapshot-at-call it exhausts.
        let runs = run_entries(&[
            "db.transact(_, [[thing.one(), attr.s(), 1], [thing.two(), attr.s(), 2]])",
            "snap(x):: db.datom(e, attr.s(), x), db.transact(_, [[thing.extra(), attr.s(), 99]]), fail() end",
            "snap(x)",
            // a FRESH enumeration sees the writes made while the
            // choicepoint was live: one 99 per held candidate (2)
            "l = [v for db.datom(e, attr.s(), v)]",
        ]);
        assert!(runs[2].is_empty(), "the held enumeration exhausts");
        let mut l = list_binding(runs[3][0].as_ref().unwrap(), "l");
        l.sort();
        assert_eq!(
            l,
            vec![Value::int(1), Value::int(2), Value::int(99), Value::int(99)]
        );
    }

    #[test]
    fn avet_gating_and_retro_indexing() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.one(), attr.u(), 1], [thing.two(), attr.u(), 2]])",
            // (attr, value) before declaration: AEVT range + value filter
            "db.datom(e, attr.u(), 1)",
            // declare AVET (metadata datoms take effect before data datoms
            // within a tx — here there are none)
            "db.transact(_, [[attr.u(), db.index(), db.index.avet()]])",
            // ADR-0039: declaration backfills the pre-declaration datoms, so
            // the (attr, value) shape now sees them through AVET
            "db.datom(e, attr.u(), 1)",
            // attr-only still sees both rows (AEVT is unconditional)
            "l = [v for db.datom(e, attr.u(), v)]",
            // metadata-then-data in ONE tx: the data datom lands in AVET
            "db.transact(_, [[thing.three(), attr.v(), 9], [attr.v(), db.index(), db.index.avet()]])",
            "db.datom(e, attr.v(), 9)",
        ]);
        assert_eq!(runs[1].len(), 1, "pre-declaration: visible via AEVT filter");
        assert_eq!(
            runs[3].len(),
            1,
            "ADR-0039: declaration backfilled the pre-declaration datom into AVET"
        );
        let mut l = list_binding(runs[4][0].as_ref().unwrap(), "l");
        l.sort();
        assert_eq!(l, vec![Value::int(1), Value::int(2)]);
        assert_eq!(
            runs[6].len(),
            1,
            "asserted after the in-tx declaration: AVET finds it"
        );
    }

    #[test]
    fn unique_constraint_throw_with_retro_indexed_lookup() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.holder(), attr.un(), 7]])",
            // declare unique: the declaration-time state has holder@7
            "db.transact(_, [[attr.un(), db.constraint(), db.constraint.unique()]])",
            // a NEW entity claiming 7: rejected via AVET, which the
            // declaration backfilled (ADR-0039), so the pre-declaration
            // holder is still seen
            "db.transact(_, [[other.claimant(), attr.un(), 7]])",
            // and the rejection is the standard error value, catchable as data
            "catch(db.error.constraint(en, at, c):: log(c) end, [db.transact(_, [[other.claimant(), attr.un(), 7]])])",
        ]);
        let (head, items) = err_box_of(&runs[2][0]);
        assert_eq!(head, crate::idents::id("db.error.constraint"));
        assert_eq!(
            items[0],
            Value::box_(crate::idents::id("other.claimant"), vec![])
        );
        assert_eq!(items[1], Value::box_(crate::idents::id("attr.un"), vec![]));
        assert_eq!(
            items[2],
            Value::box_(crate::idents::DB_CONSTRAINT_UNIQUE, vec![])
        );
        assert_eq!(runs[3].len(), 1, "caught as data");
        let b = runs[3][0].as_ref().unwrap();
        assert_eq!(
            get(b, "c"),
            Value::box_(crate::idents::DB_CONSTRAINT_UNIQUE, vec![])
        );
        assert_eq!(
            get(b, "at"),
            Value::box_(crate::idents::id("attr.un"), vec![])
        );
        assert_eq!(
            get(b, "en"),
            Value::box_(crate::idents::id("other.claimant"), vec![])
        );
        // the pre-declaration holder re-asserting its own value is NOT a
        // collision (db.rs's pinned unique semantics — TxError doc: the pair
        // must go unclaimed by any OTHER entity post-tx)
        let runs = run_entries(&[
            "db.transact(_, [[thing.holder(), attr.un(), 7]])",
            "db.transact(_, [[attr.un(), db.constraint(), db.constraint.unique()]])",
            "db.transact(_, [[thing.holder(), attr.un(), 7]])",
        ]);
        assert_eq!(runs[2].len(), 1, "same-entity re-assert succeeds");
    }

    #[test]
    fn one_constraint_rejects_retraction_of_an_unasserted_value() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.e(), attr.one(), 1], [attr.one(), db.constraint(), db.constraint.one()]])",
            // one: enforced by explicit retraction (ADR-0009) — a retract of
            // a never-asserted value is rejected at commit
            "db.retract(_, [[thing.e(), attr.one(), 99]])",
        ]);
        let (head, items) = err_box_of(&runs[1][0]);
        assert_eq!(head, crate::idents::id("db.error.constraint"));
        assert_eq!(
            items[2],
            Value::box_(crate::idents::DB_CONSTRAINT_ONE, vec![])
        );
    }

    #[test]
    fn required_declaration_stranding_surfaces_through_the_throw() {
        let runs = run_entries(&[
            // member belongs to schema sch and carries no value of attr.rr
            "db.transact(_, [[thing.member(), db.schema(), thing.sch()]])",
            // declaring the requirement scans every current member: the
            // stranded member fails the declaration at commit
            "db.transact(_, [[thing.sch(), db.schema.attr_required(), attr.rr()]])",
        ]);
        let (head, items) = err_box_of(&runs[1][0]);
        assert_eq!(head, crate::idents::id("db.error.constraint"));
        assert_eq!(
            items[0],
            Value::box_(crate::idents::id("thing.member"), vec![])
        );
        assert_eq!(items[1], Value::box_(crate::idents::id("attr.rr"), vec![]));
        // Required maps to the declaring attr's ident: requiredness rides
        // the schema machinery — there is no db.constraint.required value
        // (and note: it CAN surface through db.transact — db.rs runs the
        // requiredness check inside Db::transact's check_constraints)
        assert_eq!(
            items[2],
            Value::box_(crate::idents::DB_SCHEMA_ATTR_REQUIRED, vec![])
        );
    }

    #[test]
    fn write_decode_errors_and_the_non_ground_throw() {
        let mismatch = |src: &str, expected: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string(expected.into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        // assert never binds: the unbound value slot is the NonGroundValue
        // rejection, thrown as the stand-in type mismatch
        mismatch(
            "x = 5, db.transact(_, [[thing.e(), attr.k(), y]])",
            "ground",
            "var",
        );
        // decode errors (wrong shapes are type mismatches, not misses)
        mismatch("db.transact(_, 42)", "[entity, attr, value]", "int");
        mismatch("db.transact(_, \"no\")", "[entity, attr, value]", "string");
        mismatch("db.transact(_, unbound)", "[entity, attr, value]", "var");
        mismatch("db.transact(_, {1 => 2})", "[entity, attr, value]", "map");
        mismatch(
            "db.transact(_, [thing.e()])",
            "[entity, attr, value]",
            "box",
        );
        mismatch(
            "db.transact(_, [[thing.e(), attr.k()]])",
            "[entity, attr, value]",
            "box",
        );
        mismatch(
            "db.transact(_, [[thing.e(), attr.k(), 1, 2]])",
            "[entity, attr, value]",
            "box",
        );
        mismatch(
            "db.transact(_, [[5, attr.k(), 1]])",
            "[entity, attr, value]",
            "int",
        );
        mismatch(
            "db.transact(_, [[thing.e(), \"str\", 1]])",
            "[entity, attr, value]",
            "string",
        );
        // an unbound entity slot is not a ref value either (its trail var is
        // not a 0-item box)
        mismatch(
            "db.transact(_, [[e, attr.k(), 1]])",
            "[entity, attr, value]",
            "var",
        );
        // retract decodes identically
        mismatch("db.retract(_, 42)", "[entity, attr, value]", "int");
    }

    #[test]
    fn the_write_command_rides_the_channel_and_names_its_transaction() {
        // T4.2 (ADR-0049): the write is a send; the base handler — the
        // default approver — commits and the committing solution binds the
        // committed transaction's id (decision 6, outputs-first); the
        // transaction records the command — the submitted triples list,
        // stamped verbatim (decision 3) — readable back through the
        // ordinary read path.
        let runs = run_entries(&[
            "db.transact(tx, [[thing.e(), attr.k(), 1]])",
            "db.datom(tx, db.tx.command(), [[thing.e(), attr.k(), 1]])",
        ]);
        assert_eq!(runs[0].len(), 1);
        let tx = get(runs[0][0].as_ref().unwrap(), "tx");
        // the output slot binds a uuid value (a 0-item box, ADR-0019)
        let (tag, items) = tx.resolve_box().expect("tx is a box");
        assert!(items.is_empty() && tag != uuid::Uuid::nil());
        // the stamp round-trips: the command value IS the submitted batch
        // (and the read names the same transaction — exactly one match)
        assert_eq!(runs[1].len(), 1);
        assert_eq!(get(runs[1][0].as_ref().unwrap(), "tx"), tx);
    }

    #[test]
    fn db_retract_stamps_its_batch_too() {
        // the retraction half of the vocabulary mirrors the write: the
        // committed retraction transaction records the retraction batch —
        // read back through the tx slot the committing solution bound
        let runs = run_entries(&[
            "db.transact(_, [[thing.e(), attr.k(), 1]])",
            concat!(
                "db.retract(tx, [[thing.e(), attr.k(), 1]]), ",
                "db.datom(tx, db.tx.command(), [[thing.e(), attr.k(), 1]]), ",
                "n = [1 for db.datom(thing.e(), attr.k(), v)]"
            ),
        ]);
        // the retraction committed, its own transaction carries the batch,
        // and the datom is gone
        assert_eq!(runs[1].len(), 1);
        let n = list_binding(runs[1][0].as_ref().unwrap(), "n");
        assert!(n.is_empty());
    }

    #[test]
    fn a_policy_scope_vetoes_by_failure_and_nothing_commits() {
        // ADR-0049 decision 1's silent veto: by head-match commitment a
        // failed interposed handler gives the send zero solutions and never
        // falls through to the base handler — the write never happens.
        let items = parse_top(concat!(
            "provide(db.transact(tx, ts):: fail() end, [",
            "  db.transact(tx, [[thing.e(), attr.k(), 1]])])"
        ))
        .expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        let mut sols = machine.ask(predicate, named);
        assert!(
            sols.by_ref().next().is_none(),
            "the vetoed send has no solutions"
        );
        // and the session basis is untouched — a later ask (the provide's
        // extent gone) reads no datom
        let steps = ask_on(&mut machine, "n = [1 for db.datom(e, attr.k(), v)]");
        let n = list_binding(steps[0].as_ref().unwrap(), "n");
        assert!(n.is_empty());
    }

    #[test]
    fn a_policy_scope_throws_a_loud_decline_and_nothing_commits() {
        // ADR-0049 decision 1's loud decline: the abortive escape unwinds
        // from the send site, catchable per the splice; the transaction
        // never happens.
        let items = parse_top(concat!(
            "provide(db.transact(tx, ts):: throw(declined(1)) end, [",
            "  catch(E:: ok() end, [db.transact(tx, [[thing.e(), attr.k(), 1]])])])"
        ))
        .expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols
            .by_ref()
            .map(|sol| sol.map(|sol| sol.bindings))
            .collect();
        assert_eq!(steps.len(), 1);
        assert_eq!(
            get(steps[0].as_ref().unwrap(), "E"),
            Value::box_(crate::idents::id("declined"), vec![Value::int(1)])
        );
        let steps = ask_on(&mut machine, "n = [1 for db.datom(e, attr.k(), v)]");
        let n = list_binding(steps[0].as_ref().unwrap(), "n");
        assert!(n.is_empty());
    }

    #[test]
    fn delegation_by_re_send_reaches_the_base_handler_and_commits() {
        // ADR-0049 decision 1's delegation: the handler re-sends the command
        // — skip-self (a running receiver is not its own receiver) makes it
        // serviceable at the base handler; the commit binds the handler's
        // own tx param, and the send's solution carries it out.
        let items = parse_top(concat!(
            "provide(db.transact(tx, ts):: db.transact(tx, ts) end, [",
            "  db.transact(tx, [[thing.e(), attr.k(), 1]])])"
        ))
        .expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols
            .by_ref()
            .map(|sol| sol.map(|sol| sol.bindings))
            .collect();
        assert_eq!(steps.len(), 1);
        let tx = get(steps[0].as_ref().unwrap(), "tx");
        assert!(tx.ref_id().is_some());
        // the delegated command committed — the datom is live and the
        // transaction records the batch
        let steps = ask_on(
            &mut machine,
            concat!(
                "n = [1 for db.datom(e, attr.k(), v)], db.datom(tx, db.tx.command(),",
                "    [[thing.e(), attr.k(), 1]])"
            ),
        );
        assert_eq!(steps.len(), 1);
    }

    #[test]
    fn define_transactions_stamp_the_clause_value_as_their_command() {
        // ADR-0049 decisions 3/5: the boundary-internal write path stamps its
        // subject — a definition's clause value — so the record stays
        // universal even though defines never ride the channel.
        let mut m = Machine::new();
        let steps = ask_on(&mut m, "double.it(n, out):: out = n end");
        assert_eq!(steps.len(), 1);
        let entity = m.idents.resolve("double.it").unwrap();
        let stored = m
            .checkout
            .attr_values(entity, crate::idents::PREDICATE)
            .pop()
            .expect("the clause is stored");
        let stamped: Vec<&Datom> =
            m.db.datoms()
                .filter(|d| d.attribute == crate::idents::DB_TX_COMMAND)
                .collect();
        assert_eq!(
            stamped.len(),
            1,
            "the define is the session's one stamped tx"
        );
        assert_eq!(stamped[0].value, stored);
    }

    #[test]
    fn boot_transactions_carry_no_command_datom() {
        // ADR-0049 decision 3: boot/seed transactions carry no command —
        // absence is the conventional marker (the nil-uuid convention
        // retired). A fresh machine's only stamped transaction is none:
        // seeding wrote no db.tx.command datom.
        let m = Machine::new();
        let stamped =
            m.db.datoms()
                .any(|d| d.attribute == crate::idents::DB_TX_COMMAND);
        assert!(!stamped);
    }

    #[test]
    fn transact_in_a_loop_mutates_per_iteration() {
        let runs = run_entries(&[
            "range.to(x, 1, 4), db.transact(_, [[thing.t(), attr.k(), x]])",
            "l = [v for db.datom(thing.t(), attr.k(), v)]",
        ]);
        // one solution per iteration; the effects persist (never rolled back)
        assert_eq!(runs[0].len(), 3);
        let l = list_binding(runs[1][0].as_ref().unwrap(), "l");
        assert_eq!(l, vec![Value::int(1), Value::int(2), Value::int(3)]);
    }

    #[test]
    fn datom_partially_ground_value_slot_unifies_per_solution() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.one(), attr.k(), wrapper(9)], [thing.two(), attr.k(), wrapper(11)]])",
            // plans as a free slot, unifies per solution (database.md)
            "vs = [w for db.datom(thing.one(), attr.k(), wrapper(w))]",
            "ws = [w for db.datom(e, attr.k(), wrapper(w))]",
        ]);
        let vs = list_binding(runs[1][0].as_ref().unwrap(), "vs");
        assert_eq!(vs, vec![Value::int(9)]);
        let mut ws = list_binding(runs[2][0].as_ref().unwrap(), "ws");
        ws.sort();
        assert_eq!(ws, vec![Value::int(9), Value::int(11)]);
    }

    #[test]
    fn query_join_permutation_and_the_out_map() {
        let runs = run_entries(&[
            "db.transact(_, [[thing.one(), attr.bg(), 1], [thing.two(), attr.bg(), 2], [thing.one(), attr.fg(), 10], [thing.two(), attr.fg(), 20]])",
            // the transcript's entry 6: the (attr, value) pattern plans
            // ahead of the attr-only pattern; the literal 10 enters as a
            // bound constant
            "db.query(out, [db.datom(e, attr.bg(), v), db.datom(e, attr.fg(), 10)])",
            // the join with three pattern-local variables
            "db.query(out, [db.datom(e, attr.bg(), v), db.datom(e, attr.fg(), f)])",
            // placeholder exclusion from out
            "db.query(out, [db.datom(_, attr.bg(), v)])",
            // empty pattern list: one solution, out = {}
            "db.query(out, [])",
            // constants entering from the enclosing scope
            "x = 20, db.query(out, [db.datom(e, attr.fg(), x)])",
            // out is unified, not assigned: a non-map out fails the predicate
            "db.query(5, [db.datom(e, attr.bg(), v)])",
        ]);
        // entry 2: one solution
        assert_eq!(runs[1].len(), 1);
        let b = runs[1][0].as_ref().unwrap();
        let out = get(b, "out");
        let m = out.resolve_map().unwrap();
        assert_eq!(m.len(), 2, "exactly the named pattern variables");
        assert_eq!(
            out_field(b, "out", "e"),
            Value::box_(crate::idents::id("thing.one"), vec![])
        );
        assert_eq!(out_field(b, "out", "v"), Value::int(1));
        // entry 3: the two join solutions in planner order (attr.bg's AEVT
        // rows stream in entity order — thing.two's uuid sorts before
        // thing.one's)
        assert_eq!(runs[2].len(), 2);
        let b0 = runs[2][0].as_ref().unwrap();
        let m0 = get(b0, "out").resolve_map().unwrap();
        assert_eq!(m0.len(), 3, "one key per distinct variable (e is shared)");
        assert_eq!(
            out_field(b0, "out", "e"),
            Value::box_(crate::idents::id("thing.two"), vec![])
        );
        assert_eq!(out_field(b0, "out", "v"), Value::int(2));
        assert_eq!(out_field(b0, "out", "f"), Value::int(20));
        let b1 = runs[2][1].as_ref().unwrap();
        assert_eq!(
            out_field(b1, "out", "e"),
            Value::box_(crate::idents::id("thing.one"), vec![])
        );
        assert_eq!(out_field(b1, "out", "v"), Value::int(1));
        assert_eq!(out_field(b1, "out", "f"), Value::int(10));
        // entry 4: placeholders excluded (same entity order)
        assert_eq!(runs[3].len(), 2);
        for r in &runs[3] {
            let m = get(r.as_ref().unwrap(), "out").resolve_map().unwrap();
            assert_eq!(m.len(), 1);
        }
        assert_eq!(
            out_field(runs[3][0].as_ref().unwrap(), "out", "v"),
            Value::int(2)
        );
        assert_eq!(
            out_field(runs[3][1].as_ref().unwrap(), "out", "v"),
            Value::int(1)
        );
        // entry 5: out = {}
        assert_eq!(runs[4].len(), 1);
        assert!(
            get(runs[4][0].as_ref().unwrap(), "out")
                .resolve_map()
                .unwrap()
                .is_empty()
        );
        // entry 6: the enclosing constant filtered to thing.two
        assert_eq!(runs[5].len(), 1);
        assert_eq!(
            out_field(runs[5][0].as_ref().unwrap(), "out", "e"),
            Value::box_(crate::idents::id("thing.two"), vec![])
        );
        // entry 7: zero solutions
        assert!(runs[6].is_empty());
    }

    #[test]
    fn query_join_pops_rewind_the_outer_scan() {
        // regression: when the inner pattern exhausts and the join pops, the
        // outer level's next candidate row must be tried against the OUTER
        // level's entry state (the popped level's bindings discarded) — the
        // outer pattern is multi-row, and only its second row's entity has
        // the inner pattern's datom
        let runs = run_entries(&[
            "db.transact(_, [[thing.mx(), attr.p(), 1], [thing.my(), attr.p(), 2], [thing.my(), attr.q(), 5]])",
            "db.query(out, [db.datom(e, attr.p(), v), db.datom(e, attr.q(), w)])",
        ]);
        assert_eq!(runs[1].len(), 1, "exactly the (my, 2, 5) combination");
        let b = runs[1][0].as_ref().unwrap();
        assert_eq!(
            out_field(b, "out", "e"),
            Value::box_(crate::idents::id("thing.my"), vec![])
        );
        assert_eq!(out_field(b, "out", "v"), Value::int(2));
        assert_eq!(out_field(b, "out", "w"), Value::int(5));
    }

    #[test]
    fn query_permutation_safety_and_planner_determinism() {
        let seed = "db.transact(_, [[thing.one(), attr.k(), 1], [thing.two(), attr.k(), 1], [thing.three(), attr.k(), 2]])";
        // a query whose written order is pessimal (the selective pattern
        // written last) yields the same solution set as its hand-ordered
        // equivalent (the planner permutes within the unit)
        let runs = run_entries(&[
            seed,
            "db.query(out, [db.datom(e, attr.k(), v), db.datom(e, attr.k(), 1)])",
            "db.query(out, [db.datom(e, attr.k(), 1), db.datom(e, attr.k(), v)])",
            // determinism: the identical entry twice → identical sequences
            "db.query(out, [db.datom(e, attr.k(), v), db.datom(e, attr.k(), 2)])",
            "db.query(out, [db.datom(e, attr.k(), v), db.datom(e, attr.k(), 2)])",
        ]);
        let pessimal: Vec<Value> = runs[1]
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .map(|b| out_field(b, "out", "e"))
            .collect();
        let ordered: Vec<Value> = runs[2]
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .map(|b| out_field(b, "out", "e"))
            .collect();
        assert_eq!(pessimal, ordered);
        assert_eq!(pessimal.len(), 2); // both 1-holders
        // determinism: identical entries → identical output. Compare the
        // resolved field values (each entry's lowering allocates fresh
        // VarIds, so the maps' varref keys differ in id, not in content).
        let fields = |runs: &Vec<Result<Vec<(String, Value)>, Value>>| -> Vec<(Value, Value)> {
            runs.iter()
                .filter_map(|r| r.as_ref().ok())
                .map(|b| (out_field(b, "out", "e"), out_field(b, "out", "v")))
                .collect()
        };
        assert_eq!(fields(&runs[3]), fields(&runs[4]));
        assert_eq!(fields(&runs[4]).len(), 1); // value 2's single holder
    }

    #[test]
    fn query_pattern_validation_errors() {
        let throws = |src: &str| -> (uuid::Uuid, im::Vector<Value>) {
            let steps = run(src);
            let v = steps[0].as_ref().expect_err("expected a throw");
            v.resolve_box().unwrap()
        };
        // a foreign pattern head: the pattern IS the call — a dispatch miss
        let (head, items) = throws("db.query(out, [foo(x)])");
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items[0], Value::string("foo".into()));
        assert_eq!(items[1], Value::int(1));
        // wrong arity on the known head
        let (head, items) = throws("db.query(out, [db.datom(e, attr.k())])");
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items[0], Value::string("db.datom".into()));
        assert_eq!(items[1], Value::int(2));
        // a non-box item
        let (head, items) = throws("db.query(out, [42])");
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("pattern box".into()));
        assert_eq!(items[1], Value::string("int".into()));
        // a non-list pattern argument
        let (_, items) = throws("db.query(out, foo(1))");
        assert_eq!(items[0], Value::string("list".into()));
        assert_eq!(items[1], Value::string("box".into()));
        let (_, items) = throws("db.query(out, p)");
        assert_eq!(items[0], Value::string("list".into()));
        assert_eq!(items[1], Value::string("var".into()));
    }

    #[test]
    fn log_interleaves_with_datom_solutions() {
        // the phase-⑤ REPL verification: log output keeps global evaluation
        // order against multi-solution db.datom entries
        let mut machine = Machine::new();
        run_entry(
            &mut machine,
            "db.transact(_, [[thing.e(), attr.k(), 1], [thing.e(), attr.k(), 2]])",
        );
        let items = parse_top("db.datom(thing.e(), attr.k(), v), log(v)").expect("parse");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(predicate, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert_eq!(steps.len(), 2);
        assert_eq!(sols.take_emitted(), vec!["1\n", "2\n"]);
    }

    #[test]
    fn ident_sync_and_boot_seeding_render_by_name() {
        let mut machine = Machine::new();
        // a committed user ident whose name NEVER appears as a box literal:
        // rendering it by name is possible only through the sync
        run_entry(
            &mut machine,
            "db.transact(_, [[thing.e(), db.ident(), \"fresh.name\"]])",
        );
        // resolution-as-predicate: a user clause over the pattern predicate — there is
        // no db.ident builtin (the high layer is user space, ADR-0021)
        run_entry(
            &mut machine,
            "ident(out, name):: db.datom(id, db.ident(), name), out = id end",
        );
        let sols = run_entry(&mut machine, "ident(e, \"fresh.name\")");
        assert_eq!(sols.len(), 1);
        let b = sols[0].as_ref().unwrap();
        assert_eq!(
            crate::interp::printer::render(&get(b, "e"), &machine.idents),
            "fresh.name()"
        );
        // boot seeding: core idents render by name
        let sols = run_entry(&mut machine, "db.datom(e, db.ident(), \"db.ident\")");
        let b = sols[0].as_ref().unwrap();
        assert_eq!(
            crate::interp::printer::render(&get(b, "e"), &machine.idents),
            "db.ident()"
        );
        assert_eq!(
            crate::interp::printer::render(
                &Value::box_(crate::idents::DB_CONSTRAINT_UNIQUE, vec![]),
                &machine.idents
            ),
            "db.constraint.unique()"
        );
        // the session database persists across entries (the ident datom
        // written in entry 1 is still readable through the session basis)
        let sols = run_entry(&mut machine, "db.datom(e, db.ident(), \"fresh.name\")");
        assert_eq!(sols.len(), 1);
    }

    // ===== T1.3: cancellation + collect_while (ADR-0011 decision 7,
    // ADR-0044 decisions 5–7, ADR-0045 decisions 2/7) =====

    fn int_list(bindings: &[(String, Value)], name: &str) -> Vec<i64> {
        list_binding(bindings, name)
            .into_iter()
            .map(|v| v.resolve_int().expect("int item"))
            .collect()
    }

    /// Exhaustion completes the collection (ADR-0044 decision 6's shape): a
    /// finite counting producer yields every solution; final_state is the
    /// last carried state; the item depends on the threaded state.
    #[test]
    fn collect_while_exhaustion_completes_with_the_carried_state() {
        let results =
            run("collect_while(result, final, 0, [s0, x, s]:: s0 < 3, x = s0, s = s0 + 1 end)");
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("one solution");
        assert_eq!(int_list(b, "result"), vec![0, 1, 2]);
        assert_eq!(int_binding(b, "final"), 3);
    }

    /// Production order across calls: each call is driven to quiescence (a
    /// multi-solution call appends all its solutions in DFS order) before
    /// the next call runs with the carried state — deliberately unlike
    /// list.collect's input order (ADR-0011 decision 7).
    #[test]
    fn collect_while_appends_in_production_order_across_calls() {
        let results = run(
            "collect_while(result, final, 0, [s0, x, s]:: s0 < 2, range.to(x, 0, 2), s = s0 + 1 end)",
        );
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("one solution");
        assert_eq!(int_list(b, "result"), vec![0, 1, 0, 1]);
        assert_eq!(int_binding(b, "final"), 2);
    }

    /// fail() in the producer skips a candidate and keeps going — stop is
    /// control flow, failure is skipping (ADR-0011 decision 7).
    #[test]
    fn collect_while_fail_skips_a_candidate_and_continues() {
        let results = run(
            "collect_while(result, final, 0, [s0, x, s]:: s0 < 2, range.to(x, 0, 3), x != s0, s = s0 + 1 end)",
        );
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("one solution");
        // call 1 (s0=0): x=0 skipped, 1 and 2 appended; call 2 (s0=1): x=1
        // skipped, 0 and 2 appended; call 3 fails the guard → complete.
        assert_eq!(int_list(b, "result"), vec![1, 2, 0, 2]);
        assert_eq!(int_binding(b, "final"), 2);
    }

    /// collect.stop(final) completes early: the stop payload is the final
    /// state, the collection so far is the result, and the interrupted
    /// call's in-progress solution is not appended (ADR-0011 decision 7).
    #[test]
    fn collect_while_stops_early_via_the_reserved_escape() {
        let results = run(
            "collect_while(result, final, 0, [s0, x, s]:: x = s0, s = s0 + 1, try s >= 3 then collect.stop(s) else ok() end end)",
        );
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("one solution");
        assert_eq!(int_list(b, "result"), vec![0, 1]);
        assert_eq!(int_binding(b, "final"), 3);
    }

    /// One solution, re-collected under backtracking (ADR-0044 decision 6,
    /// the comprehension precedent): an outer generator replays the
    /// collection whole, with captures re-read per replay (ADR-0033).
    #[test]
    fn collect_while_is_one_solution_and_recollects_under_backtracking() {
        let results = run(
            "range.to(k, 1, 3), collect_while(result, final, 0, [s0, x, s]:: s0 < 1, x = s0 + k, s = s0 + 1 end)",
        );
        assert_eq!(results.len(), 2);
        assert_eq!(int_list(results[0].as_ref().unwrap(), "result"), vec![1]);
        assert_eq!(int_list(results[1].as_ref().unwrap(), "result"), vec![2]);
    }

    /// Take-first-n is a counting wrapper clause over collect_while
    /// (ADR-0011 decision 7's derived primitive): the state counts, and
    /// collect.stop fires at n — which is also the infinite-producer
    /// termination story (the generator never fails; the wrapper stops it,
    /// and the machinery never makes the next call).
    #[test]
    fn take_first_n_is_a_counting_wrapper_clause() {
        let results = run(
            "gen(prev, item, next):: item = prev, next = prev + 1 end\n            collect_while(result, final, 0, [c0, x, c]:: gen(c0, x, c), try c > 3 then collect.stop(c0) else ok() end end)",
        );
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("one solution");
        assert_eq!(int_list(b, "result"), vec![0, 1, 2]);
        assert_eq!(int_binding(b, "final"), 3);
    }

    /// Any other throw abandons the collection and propagates — the
    /// machinery is not a catch-all (the fail/throw split, ADR-0011).
    #[test]
    fn collect_while_propagates_a_non_stop_throw() {
        let results = run(
            "catch(err:: payload = err end, [collect_while(result, final, 0, [s0, x, s]:: throw(\"boom\"), x = s0, s = s0 + 1 end)])",
        );
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("caught, one solution");
        assert_eq!(thrown_string(&get(b, "payload")), "boom");
    }

    /// Timeout = scheduled cancellation (ADR-0045 decision 7): an
    /// already-past deadline cancels the producer at the drive's first
    /// yield — the collection returns what it has (nothing), silently (no
    /// throw), and the collector completes. Deterministic: no wall-clock
    /// race.
    #[test]
    fn deadline_cancels_the_producer_silently_and_returns_partial() {
        let items =
            parse_top("collect_while(result, final, 0, [s0, x, s]:: x = s0, s = s0 + 1 end)")
                .expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine.arm_deadline(Some(std::time::Instant::now()));
        let results: Vec<_> = machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("collector completes");
        assert!(int_list(b, "result").is_empty());
        assert_eq!(int_binding(b, "final"), 0);
    }

    /// A cancelled send is not serviced (ADR-0011 decision 2): with the
    /// deadline past, the producer's `log` effect terminates the task at
    /// the boundary — nothing is emitted, nothing thrown.
    #[test]
    fn cancelled_send_is_not_serviced() {
        let items = parse_top(
            "collect_while(result, final, 0, [s0, x, s]:: x = s0, log(x), s = s0 + 1 end)",
        )
        .expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine.arm_deadline(Some(std::time::Instant::now()));
        let results: Vec<_> = machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("collector completes");
        assert!(int_list(b, "result").is_empty());
        assert!(machine.emitted.is_empty());
    }

    /// A far-future deadline never fires: the full collection (the
    /// deadline mechanism's other deterministic pole).
    #[test]
    fn far_future_deadline_does_not_fire() {
        let items = parse_top(
            "collect_while(result, final, 0, [s0, x, s]:: s0 < 3, x = s0, s = s0 + 1 end)",
        )
        .expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine.arm_deadline(Some(
            std::time::Instant::now() + std::time::Duration::from_secs(3600),
        ));
        let results: Vec<_> = machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        assert_eq!(results.len(), 1);
        let b = results[0].as_ref().expect("one solution");
        assert_eq!(int_list(b, "result"), vec![0, 1, 2]);
        assert_eq!(int_binding(b, "final"), 3);
    }

    /// The write stand-ins observe cancellation (ADR-0044 decision 7): a
    /// cancelled task commits no transaction — the checkout is unchanged
    /// and the evaluation is silent (zero solutions, no error).
    #[test]
    fn write_stand_ins_observe_cancellation() {
        let items = parse_top("db.transact(_, [[thing.e(), attr.k(), 1]])").expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine.arm_deadline(Some(std::time::Instant::now()));
        let results: Vec<_> = machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        // Silent termination: no solutions, no throw — and no datom.
        assert!(results.is_empty());
        assert!(
            machine
                .checkout
                .datoms(None, None, None)
                .find(|d| d.attribute == crate::idents::id("attr.k"))
                .is_none()
        );
    }

    // ===== T1.5: the entropy/clock base handlers (ADR-0018, ADR-0019,
    // ADR-0044 decision 3) =====

    fn float_binding(bindings: &[(String, Value)], name: &str) -> f64 {
        let v = &bindings.iter().find(|(n, _)| n == name).expect("binding").1;
        match &*v.0 {
            crate::value::ValueData::Float(f) => *f,
            other => panic!("expected float for {name}, got {other:?}"),
        }
    }

    /// ADR-0018 decision 2: `random(out)` binds a uniform float in [0, 1).
    /// Both spellings ride the same send — the bare call dispatches to a
    /// builtin that forwards through the channel, `log`'s mechanic
    /// (ADR-0044 decision 3's "programs cannot tell" ruling).
    #[test]
    fn random_binds_a_unit_float_through_either_spelling() {
        for src in ["random(x)", "use(random(x))"] {
            let (results, _emitted) = run_with_log(src);
            assert_eq!(solution_count(&results), 1, "src: {src}");
            let f = float_binding(results[0].as_ref().unwrap(), "x");
            assert!((0.0..1.0).contains(&f), "draw out of [0, 1): {f}");
        }
    }

    /// ADR-0018 decisions 2–3: the draw is an int over the range value's
    /// members, boundaries inherited from the value (stored ranges are
    /// half-open `range.to` boxes) — `range.to(0, 6)` is a 0..5 die roll;
    /// the inclusive 0..6 draw is the widened half-open value. A ground
    /// out slot tests by unification.
    #[test]
    fn random_in_range_draws_over_the_range_members() {
        let (results, _emitted) = run_with_log(concat!(
            "use(random.in_range(d, range.to(0, 6)))\n",
            "int(d)\n",
            "d >= 0, d < 6"
        ));
        assert_eq!(
            solution_count(&results),
            1,
            "die roll draws an int in [0, 6)"
        );
        let (results, _emitted) = run_with_log(concat!(
            "use(random.in_range(d, range.to(0, 7)))\n",
            "int(d)\n",
            "d >= 0, d <= 6"
        ));
        assert_eq!(
            solution_count(&results),
            1,
            "widened value is the inclusive 0..6 draw"
        );
        // Ground out: unification against the draw — an impossible member
        // fails the send, a possible one succeeds.
        let (results, _emitted) = run_with_log("use(random.in_range(0, range.to(0, 1)))");
        assert_eq!(solution_count(&results), 1, "0 is a member of [0, 1)");
        let (results, _emitted) = run_with_log("use(random.in_range(1, range.to(0, 1)))");
        assert_eq!(solution_count(&results), 0, "1 is not a member of [0, 1)");
    }

    /// ADR-0044 decision 3's pinned contract: an empty range fails — no
    /// member to draw, absence is failure under the fail/throw split. The
    /// unpinned companion (pinned here and in the ADR's since-note): an
    /// infinite range throws — no uniform draw exists over unbounded
    /// members, and a domain error is louder than a silent empty result.
    #[test]
    fn random_in_range_empty_fails_and_infinite_throws() {
        let (results, _emitted) = run_with_log("use(random.in_range(d, range.to(5, 5)))");
        assert_eq!(solution_count(&results), 0, "empty range: zero solutions");
        let items = parse_top("use(random.in_range(d, range.to(0, _)))").expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        let results: Vec<_> = machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        assert_eq!(results.len(), 1, "one thrown step");
        let Err(v) = &results[0] else {
            panic!("expected the infinite-range throw")
        };
        assert!(
            matches!(&*v.0, crate::value::ValueData::Box { id, .. }
                if *id == crate::idents::id("db.error.type_mismatch")),
            "expected type_mismatch, got {v:?}"
        );
    }

    /// A non-range second argument throws (the `range/2` discipline the
    /// base handler follows) — and the throw unwinds from the send site,
    /// so an enclosing catch services it.
    #[test]
    fn random_in_range_non_range_throws_from_the_send_site() {
        let (results, _emitted) = run_with_log(concat!(
            "catch(db.error(e):: ok() end, [use(random.in_range(d, 5))])"
        ));
        assert_eq!(
            solution_count(&results),
            1,
            "the enum-wide boundary catches it"
        );
    }

    /// ADR-0174: `sound.play` is a send-through effect whose native base
    /// handler enqueues one play (the worker's out-of-band drain), and a
    /// cancelled task performs no effect at all — the send is not serviced,
    /// so the queue stays empty (ADR-0011 decision 2). The queued entry
    /// carries the sound's entity id and the play-time gain.
    #[test]
    fn a_play_is_queued_and_a_cancelled_task_plays_nothing() {
        let src = "sound.play(sound.encoding.pcm8u())";
        let mut m = crate::glossary::fixture_machine();
        let lower_once = |m: &mut Machine| {
            let items = parse_top(src).expect("parse failed");
            crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed")
        };
        let (predicate, named) = lower_once(&mut m);
        {
            let sols: Vec<_> = m.ask(predicate, named).collect();
            assert_eq!(sols.iter().filter(|s| s.is_ok()).count(), 1);
        }
        assert_eq!(m.audio_sends.len(), 1, "the base handler enqueued a play");
        assert_eq!(m.audio_sends[0].gain, 1.0);
        m.audio_sends.clear();

        // A deadline in the past cancels the task at its first effect
        // boundary: no send, no play.
        let (predicate, named) = lower_once(&mut m);
        m.arm_deadline(Some(
            std::time::Instant::now() - std::time::Duration::from_millis(1),
        ));
        {
            let sols: Vec<_> = m.ask(predicate, named).collect();
            assert_eq!(
                sols.iter().filter(|s| s.is_ok()).count(),
                0,
                "the task was cancelled silently"
            );
        }
        assert!(
            m.audio_sends.is_empty(),
            "a cancelled task's pending play plays nothing"
        );
    }

    /// ADR-0183: the tracked effect heads. `sound.schedule` mints a fresh
    /// voice through the machine's one source, binds it into the out slot, and
    /// enqueues the absolute frame; two schedules mint distinct voices; a
    /// `sound.stop` enqueues the cancel for the named voice.
    #[test]
    fn a_scheduled_play_mints_a_voice_and_a_stop_queues_it() {
        let mut m = crate::glossary::fixture_machine();
        let run = |m: &mut Machine, src: &str| {
            let items = parse_top(src).expect("parse failed");
            let (predicate, named) =
                crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed");
            m.ask(predicate, named).collect::<Vec<_>>()
        };
        let sols = run(&mut m, "sound.schedule(v, sound.encoding.pcm8u(), 120)");
        assert_eq!(sols.iter().filter(|s| s.is_ok()).count(), 1);
        assert_eq!(m.audio_sends.len(), 1);
        let first = m.audio_sends[0].clone();
        assert_eq!(first.at, Some(120));
        assert_eq!(first.gain, 1.0);
        let voice = first.voice.expect("a scheduled play is tracked");
        let bound = sols[0]
            .as_ref()
            .unwrap()
            .bindings
            .iter()
            .find(|(n, _)| n == "v")
            .expect("v bound")
            .1
            .clone();
        assert_eq!(
            bound,
            Value::box_(voice, Vec::new()),
            "out binds the voice box"
        );

        // a second schedule mints a distinct voice (never reused)
        m.audio_sends.clear();
        let _ = run(
            &mut m,
            "sound.schedule(v2, sound.encoding.pcm8u(), 240, 0.5)",
        );
        assert_eq!(m.audio_sends.len(), 1);
        let second = m.audio_sends[0].clone();
        assert_eq!(second.gain, 0.5);
        assert!(second.voice.is_some_and(|v| v != voice));

        // the stop names a voice box (any 0-item box is one) and enqueues it
        m.audio_sends.clear();
        let _ = run(&mut m, "sound.stop(sound.encoding.pcm8u())");
        assert_eq!(m.audio_stops.len(), 1);
        let pcm8u = crate::emit::ident_of(&m, "sound.encoding.pcm8u").expect("pcm8u ident");
        assert_eq!(m.audio_stops[0], pcm8u);
    }

    /// ADR-0019: `uuid.now(out)` binds a fresh UUIDv7 as a 0-item box; two
    /// draws differ (freshness), the box is ground and ordered like any
    /// box (id-first).
    #[test]
    fn uuid_now_binds_fresh_distinct_zero_item_boxes() {
        let (results, _emitted) = run_with_log("use(uuid.now(a)) use(uuid.now(b)) a != b");
        assert_eq!(solution_count(&results), 1);
        let b = results[0].as_ref().unwrap();
        for name in ["a", "b"] {
            let v = &b.iter().find(|(n, _)| n == name).expect("binding").1;
            let crate::value::ValueData::Box { items, .. } = &*v.0 else {
                panic!("expected a box for {name}, got {v:?}")
            };
            assert!(items.is_empty(), "{name} is a 0-item box");
        }
    }

    /// ADR-0231: `env.unix` is constant within a query, pinned by the
    /// render pass's seed when one is installed, and unavailable to handler
    /// deliveries (the blocked context fails the read).
    #[test]
    fn env_unix_is_constant_within_a_query_and_pass_pinned() {
        let (results, _emitted) = run_with_log("env.unix(a) env.unix(b) a = b");
        assert_eq!(solution_count(&results), 1, "two reads in one query agree");
        let b = results[0].as_ref().unwrap();
        assert!(int_binding(b, "a") > 0, "unix seconds are a positive int");

        let items = parse_top("env.unix(t)").expect("parse failed");
        let mut m = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed");
        m.set_env_pass(Some(1_700_000_000));
        let sols: Vec<_> = m
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        assert_eq!(int_binding(sols[0].as_ref().unwrap(), "t"), 1_700_000_000);
        m.set_env_pass(None);

        let items = parse_top("env.unix(t)").expect("parse failed");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed");
        m.set_env_blocked(true);
        let sols: Vec<_> = m.ask(predicate, named).collect();
        assert!(sols.is_empty(), "handler contexts cannot read the env");
        m.set_env_blocked(false);
    }

    /// ADR-0018 decision 4's mechanism: a provided handler shadows the
    /// base handler innermost-first — the deterministic-test story needs
    /// nothing new. The handler head unifies with the whole sent value,
    /// so a generator handler makes the send a generator (ADR-0044
    /// decision 1).
    #[test]
    fn provided_random_shadows_the_base_handler() {
        let (results, _emitted) = run_with_log(concat!(
            "provide(random(x):: x = 0.42 end, [random(a), use(random(b))])"
        ));
        assert_eq!(
            solution_count(&results),
            1,
            "both spellings hit the provide"
        );
        let b = results[0].as_ref().unwrap();
        assert_eq!(float_binding(b, "a"), 0.42);
        assert_eq!(float_binding(b, "b"), 0.42);
    }

    /// ADR-0019 decision 3's mechanism: a provided `uuid.now/1` shadows
    /// the clock — the deterministic stamp is an ordinary source-box value
    /// (box-literal syntax cannot denote a uuid box, so tests stamp with a
    /// named 0-item box instead).
    #[test]
    fn provided_uuid_now_shadows_the_clock() {
        let (results, _emitted) =
            run_with_log("provide(uuid.now(id):: id = stamp() end, [use(uuid.now(x))])");
        assert_eq!(solution_count(&results), 1);
        let b = results[0].as_ref().unwrap();
        let expected = Value::box_(crate::idents::id("stamp"), Vec::new());
        assert_eq!(b.iter().find(|(n, _)| n == "x").unwrap().1, expected);
    }

    /// Cancellation is observed at the effect boundary before any draw
    /// (ADR-0011 decision 2): with the deadline past, `random` draws
    /// nothing and the task terminates silently.
    #[test]
    fn cancelled_send_draws_nothing() {
        let items = parse_top("use(random(x))").expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine.arm_deadline(Some(std::time::Instant::now()));
        let results: Vec<_> = machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        assert!(
            results.is_empty(),
            "silent termination: no solutions, no throw"
        );
    }

    /// ---- string.parse (ADR-0063) and uuid.derive ----

    /// Drive `string.parse` directly: build the call terms, invoke the
    /// builtin, and return the ok/fail result value (or the throw).
    fn string_parse_on(m: &mut Machine, src: &str) -> Result<Value, Value> {
        let out = VarId::fresh();
        let args = vec![
            Term::Var {
                name: Some("r".into()),
                id: out.clone(),
            },
            Term::Str(src.to_string()),
        ];
        match builtins::string_parse(m, &args, None) {
            Flow::Proceed => m
                .subst
                .get(&out)
                .cloned()
                .ok_or_else(|| Value::string("unbound result".into())),
            Flow::Fail => Err(Value::string("predicate failed".into())),
            Flow::Throw(v) => Err(v),
            Flow::Cancelled => Err(Value::string("cancelled".into())),
            Flow::Choice(_) => panic!("string.parse is deterministic"),
        }
    }

    /// Unwrap `ok(form)` — a non-ok result fails the test.
    fn ok_form(r: Result<Value, Value>) -> Value {
        let v = r.expect("one solution");
        let ValueData::Box { id: head, items } = &*v.0 else {
            panic!("expected a box result, got {v:?}")
        };
        assert_eq!(*head, crate::idents::id("ok"), "ok(...) result: {v:?}");
        items[0].clone()
    }

    /// Unwrap `fail(case)` — a non-fail result fails the test.
    fn fail_case(r: Result<Value, Value>) -> Value {
        let v = r.expect("one solution");
        let ValueData::Box { id: head, items } = &*v.0 else {
            panic!("expected a box result, got {v:?}")
        };
        assert_eq!(*head, crate::idents::id("fail"), "fail(...) result: {v:?}");
        items[0].clone()
    }

    /// The scoped-varref assertion: a parsed form's variables are
    /// `ValueData::Var` refs in the stored id space (the high bit set,
    /// ADR-0059 decision 5) — the value is storable.
    fn assert_scoped_var(v: &Value, name: &str) {
        let ValueData::Var {
            name: var_name,
            id: Some(var_id),
        } = &*v.0
        else {
            panic!("expected a stored varref, got {v:?}")
        };
        assert_eq!(var_name.as_str(), name);
        assert!(
            var_id.as_u64() & 0x8000_0000_0000_0000 != 0,
            "the stored id space: {var_id:?}"
        );
    }

    #[test]
    fn string_parse_goal_form_is_a_named_var_clause() {
        let mut m = Machine::new();
        let form = ok_form(string_parse_on(&mut m, "x = 1 + 2"));
        // ok(string.parse.goal(clause, names)) — the goal form.
        let ValueData::Box { id: head, items } = &*form.0 else {
            panic!("expected the goal form, got {form:?}")
        };
        assert_eq!(*head, crate::idents::id("string.parse.goal"));
        assert_eq!(items.len(), 2, "goal form carries (clause, names)");
        let clause = &items[0];
        let names = &items[1];
        // The names list is the named top-level variables, in order.
        let ValueData::Box {
            id: list_head,
            items: ns,
        } = &*names.0
        else {
            panic!("names is a list box")
        };
        assert_eq!(*list_head, crate::idents::LIST);
        assert_eq!(ns.len(), 1);
        assert_eq!(ns[0], Value::string("x".into()));
        // The clause is the anonymous stored shape: clause(params, body,
        // captures); its params are the named variables as scoped varrefs.
        let ValueData::Box {
            id: clause_head,
            items: citems,
        } = &*clause.0
        else {
            panic!("the form's clause is a box")
        };
        assert_eq!(*clause_head, crate::idents::CLAUSE);
        assert_eq!(citems.len(), 3, "params, predicates, capture pairs");
        let ValueData::Box {
            id: params_head,
            items: params,
        } = &*citems[0].0
        else {
            panic!("params is a list box")
        };
        assert_eq!(*params_head, crate::idents::LIST);
        assert_eq!(params.len(), 1);
        assert_scoped_var(&params[0], "x");
    }

    #[test]
    fn string_parse_goal_applies_with_seeding_and_bindings() {
        // The execution interface (ADR-0063 decision 2): apply's argument
        // list seeds the named variables; a solution's bindings read back in
        // the same args; a conflicting seed fails the call (SWI semantics).
        let steps = run("string.parse(r, \"x = 1 + 2\")
             ok(string.parse.goal(c, _)) = r
             apply([X], c)
             X = 3");
        assert_eq!(steps.len(), 1, "the seeded goal solves once");
        // The conflicting seed fails: apply([7], c) has no solution.
        let steps = run("string.parse(r, \"x = 1 + 2\")
             ok(string.parse.goal(c, _)) = r
             apply([7], c)");
        assert_eq!(steps.len(), 0, "a conflicting seed fails the call");
    }

    #[test]
    fn string_parse_definition_form_round_trips_through_dispatch() {
        // The definition form is the loader's headless stored shape: an
        // ident record + the clause on predicate() dispatches like any
        // :load'ed define (ADR-0048's datoms, the repl.session.define
        // batch's payload).
        let mut m = Machine::new();
        let form = ok_form(string_parse_on(
            &mut m,
            "double.me(n, out):: out = n * 2 end",
        ));
        let ValueData::Box { id: head, items } = &*form.0 else {
            panic!("expected the definition form")
        };
        assert_eq!(*head, crate::idents::id("string.parse.definition"));
        assert_eq!(items.len(), 2, "definition form carries (name, clause)");
        let name = &items[0];
        let clause = &items[1];
        assert_eq!(name, &Value::string("double.me".into()));
        // Store it the way the define command's batch will: the ident record
        // and the clause on predicate(), one transaction — then call it.
        let entity = crate::ids::now_v7();
        let triples = vec![
            (
                crate::db::Op::Assert,
                entity,
                crate::idents::DB_IDENT,
                Value::string("double.me".into()),
            ),
            (
                crate::db::Op::Assert,
                entity,
                crate::idents::PREDICATE,
                clause.clone(),
            ),
        ];
        m.transact(
            triples,
            Value::string("string.parse definition-form dispatch round trip".into()),
        )
        .expect("the define commits");

        // The sync registers the name; the stored clause dispatches.
        let steps = run_on(&mut m, "double.me(3, out)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(&steps[0].as_ref().unwrap(), "out"), 6);
    }

    /// Lower + ask on a caller-built machine (the ident sync matters here).
    fn run_on(m: &mut Machine, src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed");
        m.ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect()
    }

    #[test]
    fn string_parse_classifies_incomplete_and_invalid() {
        let mut m = Machine::new();
        // Exhaustion: more input could fix it.
        let case = fail_case(string_parse_on(&mut m, "foo("));
        let ValueData::Box { id: head, items } = &*case.0 else {
            panic!("expected the parse error case")
        };
        assert_eq!(*head, crate::idents::id("db.error.parse.incomplete"));
        assert_eq!(items.len(), 2, "the case carries (message, span)");
        assert_eq!(
            items[0],
            Value::string("expected ')', found end of input".into())
        );
        let ValueData::Box {
            id: span_head,
            items: span_items,
        } = &*items[1].0
        else {
            panic!("span is a list box")
        };
        assert_eq!(*span_head, crate::idents::LIST);
        assert_eq!(span_items.len(), 2);
        // Invalid: no continuation can fix it.
        let case = fail_case(string_parse_on(&mut m, "foo(1))"));
        let ValueData::Box { id: head, .. } = &*case.0 else {
            panic!("expected the parse error case")
        };
        assert_eq!(*head, crate::idents::id("db.error.parse.invalid"));
        // One form per buffer: a mixed buffer is invalid.
        let case = fail_case(string_parse_on(&mut m, "p(x):: x = 1 end bar(2)"));
        let ValueData::Box { id: _, items } = &*case.0 else {
            panic!("expected the parse error case")
        };
        let rendered = format!("{:?}", items[0]);
        assert!(
            rendered.contains("one form"),
            "the one-form message: {rendered}"
        );
    }

    #[test]
    fn string_parse_is_deterministic_and_pure() {
        // Identical source against identical state parses to an identical
        // result (the loader's reproducible-serialization property), and
        // parsing records nothing — an unrecorded name stays unrecorded
        // (ADR-0063's purity-includes-resolution pin; the derivation is
        // deterministic, so the clause VALUES agree either way).
        let mut a = Machine::new();
        let mut b = Machine::new();
        let va = ok_form(string_parse_on(&mut a, "q(X):: p(X) end"));
        let vb = ok_form(string_parse_on(&mut b, "q(X):: p(X) end"));
        assert_eq!(va, vb);
        assert_eq!(a.idents.resolve("q"), None);
        // An unknown name in a goal parses fine (the v5 derivation resolves
        // it; dispatch would throw does-not-exist at run time).
        let _ = ok_form(string_parse_on(&mut a, "never.defined(1)"));
    }

    /// Drive `string.parse.value` directly: build the call terms, invoke the
    /// builtin, return the ok/fail result value (or the throw).
    fn string_parse_value_on(m: &mut Machine, src: &str) -> Result<Value, Value> {
        let out = VarId::fresh();
        let args = vec![
            Term::Var {
                name: Some("r".into()),
                id: out.clone(),
            },
            Term::Str(src.to_string()),
        ];
        match builtins::string_parse_value(m, &args, None) {
            Flow::Proceed => m
                .subst
                .get(&out)
                .cloned()
                .ok_or_else(|| Value::string("unbound result".into())),
            Flow::Fail => Err(Value::string("predicate failed".into())),
            Flow::Throw(v) => Err(v),
            Flow::Cancelled => Err(Value::string("cancelled".into())),
            Flow::Choice(_) => panic!("string.parse.value is deterministic"),
        }
    }

    /// Render a value through `string.render` on the machine (the value term
    /// bound into the substitution).
    fn render_src(m: &mut Machine, v: &Value) -> String {
        let out = VarId::fresh();
        let src_var = VarId::fresh();
        m.subst.insert(out.clone(), v.clone());
        let args = vec![
            Term::Var {
                name: Some("s".into()),
                id: src_var.clone(),
            },
            Term::Var {
                name: Some("v".into()),
                id: out,
            },
        ];
        match builtins::string_render(m, &args, None) {
            Flow::Proceed => {}
            _ => panic!("string.render failed for {v:?}"),
        }
        let ValueData::String(s) = &*m.subst[&src_var].0 else {
            panic!("string.render bound a non-string")
        };
        s.clone()
    }

    #[test]
    fn string_parse_value_denotes_data() {
        // ADR-0082 decision 1: the buffer is one ground expression in data
        // position — boxes, lists, maps, operator boxes in the prefix
        // box-head form, clause literals (their internals are their own),
        // and comparisons (inert operator boxes in expression position,
        // ADR-0012). Nothing executes.
        let mut m = Machine::new();
        let v = ok_form(string_parse_value_on(&mut m, "foo(1, \"a\")"));
        assert_eq!(
            v,
            Value::box_(
                crate::idents::id("foo"),
                vec![Value::int(1), Value::string("a".into())]
            )
        );
        let v = ok_form(string_parse_value_on(&mut m, "[1, [2, 3], \"x\"]"));
        assert_eq!(
            v,
            Value::list(vec![
                Value::int(1),
                Value::list(vec![Value::int(2), Value::int(3)]),
                Value::string("x".into()),
            ])
        );
        let v = ok_form(string_parse_value_on(&mut m, "+(1, 2)"));
        assert_eq!(
            v,
            Value::box_(crate::idents::id("+"), vec![Value::int(1), Value::int(2)])
        );
        // Comparisons are inert boxes in expression position (ADR-0012) —
        // and unlike infix arithmetic they hoist nothing, so the buffer is
        // a value: the operator box as data.
        let v = ok_form(string_parse_value_on(&mut m, "1 = 2"));
        assert_eq!(
            v,
            Value::box_(crate::idents::id("="), vec![Value::int(1), Value::int(2)])
        );
        // A clause literal is a value (code is data); its internal variables
        // are the clause's own — the walk stops at the clause head.
        let v = ok_form(string_parse_value_on(&mut m, "[x]:: x = 1 end"));
        let ValueData::Box { id, .. } = &*v.0 else {
            panic!("expected the clause box, got {v:?}")
        };
        assert_eq!(*id, crate::idents::CLAUSE);
        // The editors' workflow buffer: the command box — the head resolves
        // through the ident table's derivation (ADR-0023's v5 fallback; the
        // machine's own table stays unrecorded — purity — so the name
        // comparison is against the derivation constant), params an empty
        // map.
        let v = ok_form(string_parse_value_on(
            &mut m,
            "ui.screen.navigate(demo.board(), {})",
        ));
        assert_eq!(
            v,
            Value::box_(
                crate::idents::id("ui.screen.navigate"),
                vec![
                    Value::box_(crate::idents::id("demo.board"), Vec::new()),
                    Value::map(im::OrdMap::new())
                ]
            )
        );
    }

    #[test]
    fn string_parse_value_rejects_computing_and_unground_buffers() {
        // Infix arithmetic hoists and computes (the ADR-0013 sugar) — not a
        // value; the data spelling is +(1, 2). Free names and _ have no
        // denotation to save. One expression per buffer. The classification
        // rides string.parse's: incomplete stays incomplete.
        let mut m = Machine::new();
        let case = fail_case(string_parse_value_on(&mut m, "1 + 2"));
        let ValueData::Box { id, items } = &*case.0 else {
            panic!("expected the error case, got {case:?}")
        };
        assert_eq!(*id, crate::idents::id("db.error.parse.invalid"));
        let ValueData::String(msg) = &*items[0].0 else {
            panic!("expected the message slot")
        };
        assert!(msg.contains("computes rather than denotes"), "{msg}");
        // A small unwrapper: the fail value's error case head.
        let case_head = |r: Result<Value, Value>| -> uuid::Uuid {
            let v = fail_case(r);
            let ValueData::Box { id, .. } = &*v.0 else {
                panic!("expected the error case box, got {v:?}")
            };
            *id
        };
        let case = string_parse_value_on(&mut m, "@string.concat(s, \"a\")");
        assert_eq!(case_head(case), crate::idents::id("db.error.parse.invalid"));
        for src in ["foo", "_", "[x for range.to(x, 1, 3)]"] {
            let head = case_head(string_parse_value_on(&mut m, src));
            assert_eq!(
                head,
                crate::idents::id("db.error.parse.invalid"),
                "unground buffer {src:?}"
            );
        }
        // One value per buffer; the empty buffer has none.
        for src in ["1 2", ""] {
            let head = case_head(string_parse_value_on(&mut m, src));
            assert_eq!(
                head,
                crate::idents::id("db.error.parse.invalid"),
                "buffer {src:?}"
            );
        }
        // The classification is shared with string.parse.
        let head = case_head(string_parse_value_on(&mut m, "foo("));
        assert_eq!(head, crate::idents::id("db.error.parse.incomplete"));
        let head = case_head(string_parse_value_on(&mut m, "foo(1))"));
        assert_eq!(head, crate::idents::id("db.error.parse.invalid"));
        // Non-string input throws (string.parse's discipline).
        let out = VarId::fresh();
        let args = vec![
            Term::Var {
                name: Some("r".into()),
                id: out,
            },
            Term::Int(7),
        ];
        assert!(matches!(
            builtins::string_parse_value(&mut m, &args, None),
            Flow::Throw(_)
        ));
    }

    #[test]
    fn string_parse_value_is_deterministic_and_pure() {
        // The string.parse pin, restated: identical source parses to an
        // identical value, and parsing records nothing — the ident snapshot
        // absorbs the derivation.
        let mut a = Machine::new();
        let mut b = Machine::new();
        let va = ok_form(string_parse_value_on(&mut a, "never.defined(1, [])"));
        let vb = ok_form(string_parse_value_on(&mut b, "never.defined(1, [])"));
        assert_eq!(va, vb);
        assert_eq!(a.idents.resolve("never.defined"), None);
    }

    #[test]
    fn string_render_round_trips_through_string_parse_value() {
        // The value-read half closes the round trip in-language (ADR-0082
        // decision 1): string.render's canonical form re-parses to the same
        // value — every ground value kind. Clause values stay the standing
        // render exemption (their internal varrefs are not source-writable,
        // ADR-0030); the id-carrying-varref and <box:id> exemptions apply
        // as everywhere.
        let mut m = Machine::new();
        let mut map = im::OrdMap::new();
        map.insert(Value::int(1), Some(Value::string("one".into())));
        map.insert(Value::string("k".into()), None);
        let cases: Vec<Value> = vec![
            Value::int(-7),
            Value::float(2.5),
            Value::string("say \"hi\"".into()),
            Value::bytes([0x00, 0xff]),
            Value::list(vec![
                Value::int(1),
                Value::list(vec![Value::string("a b".into())]),
            ]),
            Value::map(map),
            Value::box_(
                crate::idents::id("string.concat"),
                vec![
                    Value::box_(crate::idents::id("ok"), vec![]),
                    Value::string("x".into()),
                ],
            ),
            // The operator box's data spelling is the prefix box-head form
            // — the printer's canonical rendering, which re-parses as data.
            Value::box_(
                crate::idents::id("+"),
                vec![Value::float(1.0), Value::float(2.0)],
            ),
            {
                let id = m.idents.register("foo-bar");
                Value::box_(id, vec![Value::int(1)])
            },
        ];
        for v in &cases {
            let src = render_src(&mut m, v);
            let parsed = ok_form(string_parse_value_on(&mut m, &src));
            assert_eq!(&parsed, v, "round trip drifted for {src:?}");
        }
    }

    #[test]
    fn uuid_derive_binds_the_v5_derivation() {
        // The 0-item box whose tag is the derivation — identical to the box
        // literal's resolution (register's fallback) and to what the engine's
        // define transaction records for an unrecorded name.
        let steps = run("uuid.derive(x, \"derive.me\"), box(x, head, items), items = []");
        assert_eq!(steps.len(), 1);
        let bindings = steps[0].as_ref().unwrap();
        let v = bindings
            .iter()
            .find(|(n, _)| n == "head")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert_eq!(v, Value::box_(crate::idents::id("derive.me"), Vec::new()));
        // Non-string input throws.
        let steps = run("uuid.derive(x, 7)");
        assert!(steps[0].is_err());
    }

    #[test]
    fn typed_commands_carry_code_the_storable_gate_admits_varrefs() {
        // ADR-0063 decision 5's migration made varrefs-as-data have a
        // producer: a typed command whose expansion carries a parsed clause
        // value commits — the write gates discriminate by the scoped/live id
        // space (ADR-0059 decision 5), not by any-var-leaf. The regression:
        // the db.transact of a clause value (the define command's payload
        // shape) must not throw ground/var, and an unmaterialized live
        // variable still does.
        let mut m = Machine::new();
        let form = {
            let out = VarId::fresh();
            let args = vec![
                Term::Var {
                    name: Some("r".into()),
                    id: out.clone(),
                },
                Term::Str("carry.me(n):: ok(n) end".into()),
            ];
            match builtins::string_parse(&mut m, &args, None) {
                Flow::Proceed => m.subst.get(&out).cloned().expect("bound"),
                other => panic!("parse flowed: {other:?}"),
            }
        };
        let ValueData::Box { items, .. } = &*form.0 else {
            panic!("expected the ok wrapper")
        };
        let clause = items[0].clone();
        let entity = crate::ids::now_v7();
        let triples = vec![
            (
                crate::db::Op::Assert,
                entity,
                crate::idents::DB_IDENT,
                Value::string("carry.me".into()),
            ),
            (
                crate::db::Op::Assert,
                entity,
                crate::idents::PREDICATE,
                clause,
            ),
        ];
        m.transact(
            triples,
            Value::string("varrefs-as-data commit through the generic write".into()),
        )
        .expect("the varref-carrying value commits");
        // An unmaterialized live variable in a value slot throws at the
        // predicate layer (assert never binds) — the store's own ground()
        // would admit the trail, so the decode is the gate.
        let live = VarId::fresh();
        let bad_triple = Value::list(vec![
            Value::box_(crate::ids::now_v7(), Vec::new()),
            Value::box_(crate::idents::DB_IDENT, Vec::new()),
            Value::var_trail("live".into(), live),
        ]);
        let decoded = builtins::decode_write_triples(&m.subst, &Value::list(vec![bad_triple]));
        assert!(decoded.is_err(), "a live trail is not storable");
    }

    #[test]
    fn effect_binding_reaches_the_store_through_a_trail_chain() {
        // ADR-0066's regression (the sharp edge the test.screen fixture
        // found): an effect targeting a stored clause's head slot binds the
        // unification root — the caller's variable — leaving the clause's
        // own slot a trail link to it. Consumers that deref resolve the
        // chain; the store's transact decode used to read the slot raw and
        // misreport it as an unbound var (db.error.type_mismatch "var").
        let appendix = "fx(db.id(\"a1400066-0000-4000-8000-0000000000a0\") db.doc(\"fx family\") db.schema(db.namespace()))\n\
fx.mint(db.id(\"a1400066-0000-4000-8000-0000000000a1\") db.doc(\"m\") \
[screen]::\n uuid.now(screen)\n db.transact(_, [[screen, ui.screen.size(), size(1.0, 1.0)]])\nend)\n";
        let (steps, _m) = run_loaded_with(
            "fx.mint(s), test.ok(db.datom(s, ui.screen.size(), size(1.0, 1.0)))",
            appendix,
        );
        assert_eq!(steps.len(), 1, "the mint commits; the datom read sees it");
        steps[0].as_ref().expect("no throw");
    }

    #[test]
    fn log_renders_the_chain_bound_value() {
        // The log mechanic's display-style render derefs before printing
        // (ADR-0066): a payload bound only through a trail chain renders as
        // its value, not the variable's name.
        let appendix = "fx(db.id(\"a1400066-0000-4000-8000-0000000000a3\") db.doc(\"fx family\") db.schema(db.namespace()))\n\
fx.echo(db.id(\"a1400066-0000-4000-8000-0000000000a2\") db.doc(\"e\") \
[out]:: uuid.now(out) log(out) end)\n";
        let (steps, mut m) = run_loaded_with("fx.echo(X)", appendix);
        assert_eq!(steps.len(), 1);
        steps[0].as_ref().expect("no throw");
        let lines = m.drain_emitted();
        assert_eq!(lines.len(), 1, "the body's log(out) emitted once");
        assert!(
            lines[0].starts_with("<box:"),
            "the render shows the drawn uuid, not the variable name: {:?}",
            lines[0]
        );
    }

    #[test]
    fn decode_gates_deref_chain_bound_slots() {
        // The store's decode gates (both decoders) deref before the shape
        // checks (ADR-0066): a var whose subst entry points at another var
        // that is bound decodes as that value; a chain bottoming out unbound
        // still rejects — assert never binds. The op leg loads the glossary:
        // the op box name-matches through the ident table.
        let glossary = crate::validator::read_stdlib_text().unwrap();
        let mut m = crate::glossary::load_machine_with(&[&glossary]);
        let v1 = VarId::fresh();
        let v2 = VarId::fresh();
        let entity = crate::ids::now_v7();
        assert!(unify_values(
            &mut m.subst,
            &Value::var_trail("a".into(), v1.clone()),
            &Value::var_trail("b".into(), v2.clone())
        ));
        assert!(unify_values(
            &mut m.subst,
            &Value::var_trail("b".into(), v2),
            &Value::box_(entity, Vec::new())
        ));
        let db_ident = Value::box_(crate::idents::DB_IDENT, Vec::new());
        let triple = Value::list(vec![
            Value::var_trail("a".into(), v1),
            db_ident.clone(),
            Value::int(1),
        ]);
        let decoded = builtins::decode_write_triples(&m.subst, &Value::list(vec![triple]))
            .expect("the chain-bound entity slot decodes");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].0, entity);

        // the op batch's entity/attr slots hold the same discipline
        let op_assert = m
            .checkout
            .entities_by_value(
                crate::idents::DB_IDENT,
                &Value::string("db.op.assert".into()),
            )
            .first()
            .copied()
            .expect("db.op.assert seeded");
        let v3 = VarId::fresh();
        let v4 = VarId::fresh();
        assert!(unify_values(
            &mut m.subst,
            &Value::var_trail("c".into(), v3.clone()),
            &Value::var_trail("d".into(), v4.clone())
        ));
        assert!(unify_values(
            &mut m.subst,
            &Value::var_trail("d".into(), v4),
            &Value::box_(entity, Vec::new())
        ));
        let quad = Value::list(vec![
            Value::box_(op_assert, Vec::new()),
            Value::var_trail("c".into(), v3),
            db_ident,
            Value::int(2),
        ]);
        let batch = builtins::decode_op_batch(&m.subst, &m.idents, &Value::list(vec![quad]))
            .expect("the chain-bound entity slot decodes");
        assert_eq!(batch[0].1, entity);

        // a chain that bottoms out unbound still rejects — the gate holds
        let unbound = VarId::fresh();
        let bad = Value::list(vec![Value::list(vec![
            Value::var_trail("x".into(), unbound),
            Value::box_(crate::idents::DB_IDENT, Vec::new()),
            Value::int(1),
        ])]);
        assert!(builtins::decode_write_triples(&m.subst, &bad).is_err());
    }
}
