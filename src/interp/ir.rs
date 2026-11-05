//! Desugared IR for the tree-walking interpreter (ADR-0022(i)).
//!
//! Terms are not `Value`s: variables are IR-level ([`VarId`] slots resolved
//! against the machine's substitution map), box heads are already uuids
//! (resolved at lowering through `idents::id`), and clause bodies are IR
//! goals. `Term → Value` materialization happens in the machine (see
//! `unify::materialize`) — a `Term::Var` that is bound materializes its
//! binding; an unbound one stays `Value::var_trail`.

use crate::value::VarId;

/// An IR data term (expression position). Operator boxes lower to ordinary
/// [`Term::Box`] data here — the splat (`@`, ADR-0013) is the only route from
/// expression position back to goal position, and it is applied during
/// lowering, never at run time.
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    Int(i64),
    /// Phase 1 has no float literals: `Ast::Float` is rejected at lowering
    /// (ADR-0022(c) amendment — int arithmetic only, no phase scheduled).
    Str(String),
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
    /// materialization, where keys must be ground (ADR-0004) or the goal
    /// fails.
    Map {
        entries: Vec<(Term, Option<Term>)>,
    },
    /// A clause literal (`[p, q]:: body end` / `h(p):: body end`). Anonymous
    /// clause literals are inert data — never called; they materialize to the
    /// documented `clause(params, body)` box for data purposes (language.md
    /// § Clause). A *named* clause literal in goal position lowers to
    /// [`Goal::Define`] instead; only expression-position named clauses keep
    /// this inert data form.
    Clause {
        params: Vec<Term>,
        body: Vec<Goal>,
    },
}

/// An IR goal. `Call` includes operator boxes (`=`, `+`, ...) — the box-head
/// form and the infix sugar lower to the same call.
#[derive(Debug, Clone, PartialEq)]
pub enum Goal {
    Call {
        head: String,
        args: Vec<Term>,
    },
    /// Flat conjunction (top-level items, clause bodies). An empty `Conj` is
    /// trivially true (a lone data term at the top level contributes no
    /// goals but still registers its variables).
    Conj(Vec<Goal>),
    /// A named clause literal (`name(params):: body end`): registers `name`
    /// in the session clause store when evaluated, then succeeds (one
    /// solution). Anonymous clause literals stay inert [`Term::Clause`]
    /// data. Registration is a *goal*, not a lowering output, so definitions
    /// register left-to-right with the goals around them (ADR-0022(e) as
    /// amended): a definition textually after a throw is never reached, and
    /// one spliced from a clause body re-registers on each enclosing call —
    /// idempotent under replace semantics (one clause per (name, arity)).
    Define {
        name: String,
        clause: Term,
    },
    /// The soft-cut conditional (`try_then_else`, language.md): every try
    /// solution flows through the then block with that solution's bindings;
    /// zero try solutions run the else block once. Lowering produces this
    /// from the `try_then_else([...], [...], [...])` goal form; the blocks
    /// lower in the enclosing scope (their variables co-refer with
    /// surrounding goals — unlike clause bodies).
    IfElse {
        try_goals: Vec<Goal>,
        then_goals: Vec<Goal>,
        else_goals: Vec<Goal>,
    },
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
    Witness {
        owner: u32,
    },
}
