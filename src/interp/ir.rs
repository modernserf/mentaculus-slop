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
    /// A clause literal (`[p, q]:: body end` / `h(p):: body end`). Inert in
    /// phase 1 — never called; materializes to the documented
    /// `clause(params, body)` box for data purposes (language.md § Clause).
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
}
