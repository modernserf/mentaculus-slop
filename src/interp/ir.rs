//! Desugared IR for the tree-walking interpreter (ADR-0022(i)).
//!
//! Terms are not `Value`s: variables are IR-level ([`VarId`] slots resolved
//! against the machine's substitution map), box heads are already uuids
//! (resolved at lowering through `idents::id`), and clause bodies are IR
//! predicates. `Term → Value` materialization happens in the machine (see
//! `unify::materialize`) — a `Term::Var` that is bound materializes its
//! binding; an unbound one stays `Value::var_trail`.

use crate::value::VarId;

/// An IR data term (expression position). Operator boxes lower to ordinary
/// [`Term::Box`] data here — the splat (`@`, ADR-0013) is the only route from
/// expression position back to predicate position, and it is applied during
/// lowering, never at run time.
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    Int(i64),
    /// A float literal (ADR-0026): `Ast::Float` lowers here — NaN is
    /// canonical at construction ([`crate::value::Value::float`]), so the
    /// IR carries no payload-sensitive values.
    Float(f64),
    /// Phase 1's float deferral (ADR-0022(c) amendment) is retired by
    /// ADR-0026; the comment's replacement lives on the [`Term::Float`]
    /// arm above.
    Str(String),
    /// A bytes literal (ADR-0027): `Ast::Bytes` lowers here — case-folding
    /// happened at parse, so the IR carries canonical bytes.
    Bytes(Vec<u8>),
    /// `_` lowers to `name: None` with a fresh id; every named ident in a
    /// top-level entry shares one `VarId` per name (scope = one entry).
    Var {
        name: Option<String>,
        id: VarId,
    },
    /// `foo.bar(...)` / `[...]` (list sugar shares `idents::LIST`) / the
    /// prefix form of an operator box (`=(a, b)`). The head is resolved at
    /// lowering — box identity is name identity (ADR-0004 box keys).
    Box {
        head: uuid::Uuid,
        items: Vec<Term>,
    },
    /// `{...}` — entries in source order; the sorted `im::OrdMap` is built at
    /// materialization, where keys must be ground (ADR-0004) or the predicate
    /// fails.
    Map {
        entries: Vec<(Term, Option<Term>)>,
    },
    /// A clause literal (`[p, q]:: body end` / `h(p):: body end` / `err::
    /// body end`). Anonymous clause literals are inert data — never called;
    /// they materialize to the documented `clause(params, body)` box for
    /// data purposes (language.md § Clause). A *named* clause literal in
    /// predicate position lowers to [`Predicate::Define`] instead; only
    /// expression-position named clauses keep this inert data form.
    Clause {
        /// The head *pattern* for headful data forms: `Some` for
        /// expression-position `name(params):: body end` — the documented
        /// value shape `clause(head, predicates)` (language.md § Clause) — and
        /// for bare variable heads (`err::` → `Some(var(err))`). `None` for
        /// anonymous `[params]:: body end` clause literals, whose value form
        /// stays `clause([params], [predicates])`. Predicate-position named definitions
        /// ([`Predicate::Define`]) also carry `head: Some(box(name, params))`, so
        /// the store's clause, its materialized value, and `predicate_value`'s
        /// Define arm all agree on the documented shape. `params` is kept
        /// alongside the head box because clause *calls* unify against it
        /// (the store contract, ADR-0022(e)) — the head is inert for
        /// dispatch. The `catch` handler lowers as [`Predicate::Catch`]'s
        /// pattern + handler body in the enclosing scope, never as this
        /// data form. (Boxed for indirection: `Option<Term>` inline would
        /// make `Term` infinitely sized.)
        head: Option<Box<Term>>,
        params: Vec<Term>,
        body: Vec<Predicate>,
        /// Lexical capture (ADR-0033), anonymous clause literals only —
        /// named/bare-head forms are definition-like and capture nothing.
        /// A free name in the literal that resolves in the enclosing scope
        /// captures it: the lowerer mints a fresh **slot** variable (kept
        /// in the clause's own scope under the captured name, so later
        /// occurrences co-refer) and records the pair
        /// `(slot, caller_term)` — the slot is clause-owned and renames
        /// with the tree; the caller term is the enclosing scope's live
        /// variable and NEVER renames. Call time appends the caller terms
        /// as extra arguments: unifying slot ↔ caller term aliases them,
        /// so reads see the enclosing binding and writes go through
        /// (relational sharing via ordinary call mechanics — the clause
        /// stays self-contained, and the collect/call alpha-renames need
        /// no skip set). Materialization drops `captures` and freezes the
        /// slots (bound → values, unbound → detached trails): the value
        /// form records the pairs as the clause box's third item, so the
        /// DB round trip re-links them — `value_to_term`'s id-preserving
        /// conversion plus `stored_clause_body`'s one-map rename (which
        /// deliberately includes the caller terms) reconnects captures to
        /// the consuming clause call's fresh ids.
        capture_slots: Vec<Term>,
        captures: Vec<Term>,
    },
}

/// An IR predicate. `Call` includes operator boxes (`=`, `+`, ...) — the box-head
/// form and the infix sugar lower to the same call.
#[derive(Debug, Clone, PartialEq)]
pub enum Predicate {
    Call {
        head: String,
        args: Vec<Term>,
    },
    /// Flat conjunction (top-level items, clause bodies). An empty `Conj` is
    /// trivially true (a lone data term at the top level contributes no
    /// predicates but still registers its variables).
    Conj(Vec<Predicate>),
    /// A named clause literal (`name(params):: body end`): registers `name`
    /// in the session clause store when evaluated, then succeeds (one
    /// solution). Anonymous clause literals stay inert [`Term::Clause`]
    /// data. Registration is a *predicate*, not a lowering output, so definitions
    /// register left-to-right with the predicates around them (ADR-0022(e) as
    /// amended): a definition textually after a throw is never reached, and
    /// one spliced from a clause body re-registers on each enclosing call —
    /// idempotent under replace semantics (one clause per (name, arity)).
    Define {
        name: String,
        clause: Term,
    },
    /// The soft-cut conditional (try/then/else, language.md): every try
    /// solution flows through the then block with that solution's bindings;
    /// zero try solutions run the else block once. Lowering produces this
    /// from the block syntax (ADR-0030(6)); the blocks
    /// lower in the enclosing scope (their variables co-refer with
    /// surrounding predicates — unlike clause bodies).
    IfElse {
        try_predicates: Vec<Predicate>,
        then_predicates: Vec<Predicate>,
        else_predicates: Vec<Predicate>,
    },
    /// Internal only: synthesized by `step()`'s IfElse arm when it splices
    /// `try ++ [Witness] ++ then`. Never appears in stored IR (lowering
    /// never produces it; `rename_predicate`/`predicate_value` carry trivial
    /// unreachable arms). The owner serial is allocated per IfElse
    /// execution; running the marker records it in the machine's witness
    /// set — once per try candidate, at the try/then boundary — and the
    /// matching guard consults ONLY its own serial on pop, so nested
    /// constructs' witnesses can never reach each other's else decision.
    /// It sits after the try predicates on the deque, so it runs iff the try
    /// conjunction succeeded for that candidate.
    Witness {
        owner: u32,
    },
    /// The dynamic-scope handler (`catch(handler, [body])`, language.md §
    /// Dynamic Scope & Nonlocal Flow): `pattern` is the handler's head
    /// pattern — a head box folding its params (`bar(m)` → `box(bar, [m])`)
    /// or a bare variable (`err::` → `var(err)`, the ADR-0016 catch-all).
    /// `handler_body` and `body` lower in the **enclosing scope** (they
    /// co-refer with surrounding predicates — the IfElse-blocks precedent, not
    /// the clause-body precedent; the phase-④ handler-scope pin). Running
    /// it pushes a `Resume::Catch` choicepoint snapshot of the catch-entry
    /// state, then executes `body`; a throw unwinds to the nearest handler
    /// whose pattern unifies with the thrown value, restores that snapshot,
    /// unifies — the bindings land in the live subst, so the handler body
    /// *and* the predicates after the catch block see them — and splices the
    /// handler body; control resumes after the catch block. No fresh
    /// rename at unwind: pattern vars are the enclosing scope's own ids
    /// (per-call-renamed when the enclosing clause was called), and the
    /// restore + one-event-per-catch make freshness unnecessary.
    Catch {
        pattern: Term,
        handler_body: Vec<Predicate>,
        body: Vec<Predicate>,
    },
    /// The dynamic-scope effect handler (`provide(handler, [body])`, language.md
    /// § Dynamic Scope, ADR-0034/0044) — the send-side mirror of
    /// [`Predicate::Catch`]. `pattern` is the handler's head pattern;
    /// `handler_body` and `body` lower in the **enclosing scope** (the Catch
    /// precedent — they co-refer with surrounding predicates). Running it
    /// registers a provide receiver — visible to sends (`use`, effectful
    /// builtins) occurring within the body's dynamic extent — pushes the
    /// extent choicepoint (its pop deregisters the receiver: ADR-0044
    /// decision 2's extent rule rides the machine's frames), then executes
    /// `body`. Unlike the consumed Catch, the receiver stays registered
    /// across events; a committed handler body is spliced at the SEND site
    /// (the splice is literal — no state restore, ADR-0044 decision 1), so
    /// its solutions are the send's solutions and its bindings are visible
    /// after the resume point. Skip-self while a handler body runs is the
    /// machine's servicing exclusion, not a pop (a running receiver is not
    /// its own receiver — ADR-0034 rule 2).
    Provide {
        pattern: Term,
        handler_body: Vec<Predicate>,
        body: Vec<Predicate>,
    },
    /// Internal only (the [`Predicate::Witness`] precedent): spliced by the
    /// send path after a committed handler body; running it ends that body
    /// execution's servicing exclusion, so the continuation after the resume
    /// point — the provide body's own code — finds the receiver again.
    /// Backtracking into the handler body re-enters through choicepoints
    /// whose servicing snapshots re-carry the exclusion (restored on pop),
    /// so delegation inside re-entered solutions still skips self. Never
    /// appears in stored IR (lowering never produces it).
    HandlerExit {
        receiver: u64,
    },
    /// Internal only (the [`Predicate::HandlerExit`] precedent): spliced by
    /// the Provide arm after the provide body; running it deregisters the
    /// body's receiver — forward completion ends the extent (ADR-0044
    /// decision 2), so a send later in the same conjunction is out of scope.
    /// The backward direction (backtrack/unwind past the form) is the
    /// choicepoints' receiver snapshots; re-entry through body choicepoints
    /// re-carries the registration. Never appears in stored IR.
    ProvideExit {
        receiver: u64,
    },
    /// Internal only (the [`Predicate::Witness`] precedent): spliced by the
    /// send path after a serviced send — immediately for the native base
    /// handlers, behind the spliced handler body's [`Predicate::HandlerExit`]
    /// for a provided handler. Running it is the task's yield at the effect
    /// boundary (ADR-0045 decision 2): the task parks and the scheduler may
    /// step other ready tasks before resuming it — the one switching point.
    /// A task that performs no serviced send never yields here, so pure
    /// programs are execution-identical to the DFS kernel (ADR-0045
    /// decision 5's observational equivalence). Re-entering a handler body
    /// through backtracking re-runs the marker per handler solution (the
    /// choicepoints' deque snapshots carry it). Never appears in stored IR.
    Yield,
}
