//! Lowering: AST → IR desugaring (ADR-0022(i)), implementing the ADR-0012
//! operator semantics and the ADR-0013 splat rewrite exactly.
//!
//! Operators: comparisons lower to 2-arg goal calls; additive/multiplicative
//! operators lower to splat-hoisted 3-arg calls with a compiler-fresh output
//! var (`a + b` ≡ `@+(a, b)` ≡ hoist `+(t, a, b)`, substitute `t`). Splat
//! hoisting is textual: a splat hoists immediately before its innermost
//! enclosing goal, sibling splats left-to-right, nested splats
//! innermost-first (ADR-0013 decision (a)).
//!
//! Deferred features raise [`LowerError::NotYetImplemented`] at lowering —
//! reported as REPL errors, never silent failures (ADR-0022(c) amendment:
//! floats and `//3` are cut from phase 1; comprehensions are phase 3).

use crate::ast::{Ast, MapItem, Spanned};
use crate::interp::builtins;
use crate::interp::ir::{Goal, Term};
use crate::interp::printer::Idents;
use crate::value::VarId;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowerError {
    /// The feature parses but is not evaluated yet (ADR-0022(c) amendment:
    /// float literals; comprehensions are phase 3, ADR-0014/0015).
    NotYetImplemented(&'static str),
    /// `@` wrapped around something that is not a goal call. ADR-0013
    /// defines splat only over goal calls; the phase-1 plan does not specify
    /// this case, so it errors at lowering (minimal ADR-consistent choice —
    /// reported, never silent).
    SplatNotACall,
    /// A named clause definition whose head collides with a builtin head
    /// (ADR-0022(e) as amended: rejected at lowering — dispatch checks the
    /// builtin table first, so a registered clause under a builtin head would
    /// be unreachable). Rendered as `log/1 is a builtin`. Collisions with
    /// `VALUE_HEAD_NAMES` (`clause`, error heads) are allowed: those names
    /// are value-box heads, not callables.
    BuiltinHeadCollision { head: String, arity: usize },
}

impl std::fmt::Display for LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotYetImplemented(what) => write!(f, "not yet implemented: {what}"),
            Self::SplatNotACall => write!(f, "splat (@) must wrap a goal call"),
            Self::BuiltinHeadCollision { head, arity } => write!(f, "{head}/{arity} is a builtin"),
        }
    }
}

/// Lower a top-level entry (one REPL input, one clause body's worth of
/// items) to a flat conjunction goal, plus the **named top-level variables
/// in first-occurrence order** (display order for REPL solutions; `_`
/// placeholders excluded, repeated names deduplicated to their first
/// occurrence — one top-level entry is one scope).
///
/// Every lowered box head is registered in the session reverse-ident table
/// so the printer can render heads back to names. A named clause literal in
/// goal position lowers to a [`Goal::Define`]; the definition registers into
/// the session clause store when the machine *runs* that goal, and `Define`
/// goals carry their own scopes — clause variables never appear in the
/// top-level named list (each clause literal is its own scope).
pub fn lower(
    items: &[Spanned<Ast>],
    idents: &mut Idents,
) -> Result<(Goal, Vec<(String, VarId)>), LowerError> {
    let mut lw = Lowerer::new(idents);
    let mut goals = Vec::new();
    for item in items {
        goals.extend(lw.lower_goal_item(item)?);
    }
    Ok((Goal::Conj(goals), lw.named))
}

/// Lower a single item in *expression position* to its IR term. Public so
/// the printer round-trip tests can compare structures term-for-term (the
/// goal-level entry discards lone data terms, which contribute no goal).
#[cfg_attr(not(test), allow(dead_code))]
pub fn lower_term(item: &Spanned<Ast>, idents: &mut Idents) -> Result<Term, LowerError> {
    let mut lw = Lowerer::new(idents);
    lw.lower_expr(item)
}

struct Lowerer<'t> {
    idents: &'t mut Idents,
    /// Ident scopes. Scope 0 is the top-level entry (its variables are the
    /// named solution variables); each clause literal pushes a fresh scope so
    /// its parameters bind independently (phase 2 will consume them).
    scopes: Vec<HashMap<String, VarId>>,
    named: Vec<(String, VarId)>,
    /// Splat hoists pending for the innermost enclosing goal (ADR-0013).
    hoisted: Vec<Goal>,
}

impl<'t> Lowerer<'t> {
    fn new(idents: &'t mut Idents) -> Self {
        Self {
            idents,
            scopes: vec![HashMap::new()],
            named: Vec::new(),
            hoisted: Vec::new(),
        }
    }

    fn register(&mut self, name: &str) -> uuid::Uuid {
        self.idents.register(name)
    }

    /// Resolve (or introduce) the variable for a named ident. Repeated names
    /// in the same scope share one `VarId`.
    fn named_var(&mut self, name: &str) -> Term {
        let scope = self.scopes.last_mut().expect("at least one scope");
        let id = match scope.get(name) {
            Some(id) => id.clone(),
            None => {
                let id = VarId::fresh();
                scope.insert(name.to_string(), id.clone());
                if self.scopes.len() == 1 {
                    self.named.push((name.to_string(), id.clone()));
                }
                id
            }
        };
        Term::Var {
            name: Some(name.to_string()),
            id,
        }
    }

    fn fresh_unnamed(&mut self) -> Term {
        Term::Var {
            name: None,
            id: VarId::fresh(),
        }
    }

    /// The ADR-0013 rewrite: hoist `head(out, ...items)` before the innermost
    /// enclosing goal, return `out`. Operands lower first, so sibling splats
    /// accumulate left-to-right and nested splats innermost-first.
    fn splat(&mut self, head: &str, items: &[Spanned<Ast>]) -> Result<Term, LowerError> {
        let out = self.fresh_unnamed();
        let mut args = Vec::with_capacity(items.len() + 1);
        args.push(out.clone());
        for item in items {
            args.push(self.lower_expr(item)?);
        }
        let head_id = self.register(head);
        debug_assert_eq!(head_id, crate::idents::id(head));
        self.hoisted.push(Goal::Call {
            head: head.to_string(),
            args,
        });
        Ok(out)
    }

    /// Expression position: produces a [`Term`]; splat hoists accumulate in
    /// `self.hoisted` for the enclosing goal to flush just before itself.
    fn lower_expr(&mut self, e: &Spanned<Ast>) -> Result<Term, LowerError> {
        match &e.node {
            Ast::Int(i) => Ok(Term::Int(*i)),
            Ast::Str(s) => Ok(Term::Str(s.clone())),
            // ADR-0022(c) amendment: floats deferred, no phase scheduled.
            Ast::Float(_) => Err(LowerError::NotYetImplemented("float literals")),
            Ast::Ident(name) if name == "_" => Ok(self.fresh_unnamed()),
            // Bare idents are always variables — `ok` is a var; the goal is
            // spelled `ok()`.
            Ast::Ident(name) => Ok(self.named_var(name)),
            Ast::List(items) => {
                let mut terms = Vec::with_capacity(items.len());
                for item in items {
                    terms.push(self.lower_expr(item)?);
                }
                Ok(Term::Box {
                    head: crate::idents::LIST,
                    items: terms,
                })
            }
            Ast::Map(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                for entry in entries {
                    match &entry.node {
                        MapItem::Bare(k) => out.push((self.lower_expr(k)?, None)),
                        MapItem::Pair { key, value } => {
                            let k = self.lower_expr(key)?;
                            let v = self.lower_expr(value)?;
                            out.push((k, Some(v)));
                        }
                    }
                }
                Ok(Term::Map { entries: out })
            }
            Ast::Box { head, items } => {
                let mut terms = Vec::with_capacity(items.len());
                for item in items {
                    terms.push(self.lower_expr(item)?);
                }
                let head_id = self.register(head);
                debug_assert_eq!(head_id, crate::idents::id(head));
                Ok(Term::Box {
                    head: head_id,
                    items: terms,
                })
            }
            // Clause literals stay inert `Term::Clause` data in expression
            // position (a named clause passed as a value — e.g. toward
            // phase ③'s `list.collect` — registers nothing and gets no
            // builtin-collision check: a `log`-headed clause *value* is
            // legal data).
            Ast::ListClause(params, body) => self.lower_clause(params, body),
            Ast::BoxClause(_, params, body) => self.lower_clause(params, body),
            // Phase 3 (ADR-0014/0015): comprehensions are `list.collect` /
            // `map.collect` splat-desugarings; no builtin exists yet.
            Ast::ListComp { .. } | Ast::SetComp { .. } | Ast::MapComp { .. } => {
                Err(LowerError::NotYetImplemented("comprehensions (phase 3)"))
            }
            // Comparisons are 2-arg goals with no splat form; in *expression*
            // position the operator is an ordinary box (ADR-0012): inert data.
            Ast::BinaryOp { op, lhs, rhs } if is_comparison(op) => {
                let l = self.lower_expr(lhs)?;
                let r = self.lower_expr(rhs)?;
                let head_id = self.register(op);
                Ok(Term::Box {
                    head: head_id,
                    items: vec![l, r],
                })
            }
            // Additive/multiplicative: splat-hoist `op(t, lhs, rhs)` (ADR-0012
            // sugar over ADR-0013). `/` splat-lowers too; `//3` has no builtin
            // in phase 1, so it dispatch-misses at runtime (division deferred).
            Ast::BinaryOp { op, lhs, rhs } => {
                let l = self.lower_expr(lhs)?;
                let r = self.lower_expr(rhs)?;
                let out = self.fresh_unnamed();
                let head_id = self.register(op);
                debug_assert_eq!(head_id, crate::idents::id(op));
                self.hoisted.push(Goal::Call {
                    head: op.to_string(),
                    args: vec![out.clone(), l, r],
                });
                Ok(out)
            }
            // General splat over a goal call (ADR-0013).
            Ast::PrefixOp { op, operand } if op == "@" => match &operand.node {
                Ast::Box { head, items } => self.splat(head, items),
                // Nested `@@...` collapses per the front end; lower the
                // operand expression first so its own splats hoist first,
                // then reject: ADR-0013 defines splat only over goal calls.
                _ => {
                    self.lower_expr(operand)?;
                    Err(LowerError::SplatNotACall)
                }
            },
            // Other prefix operators are ordinary boxes; in expression
            // position they are inert data (`foo(-y)` holds the box `-(y)`).
            // The evaluator rejects operator boxes only when *called* — the
            // phase-1 plan pins the goal-position form to `Call{op, [operand]}`
            // (which dispatch-misses at runtime for `-`/1).
            Ast::PrefixOp { op, operand } => {
                let t = self.lower_expr(operand)?;
                let head_id = self.register(op);
                debug_assert_eq!(head_id, crate::idents::id(op));
                Ok(Term::Box {
                    head: head_id,
                    items: vec![t],
                })
            }
        }
    }

    /// Goal position (a top-level item or a clause-body item): returns the
    /// goals the item contributes, hoists flushed immediately before the
    /// item's own call. A bare data term contributes no goal but still
    /// registers its variables (and its lowering errors still surface).
    fn lower_goal_item(&mut self, item: &Spanned<Ast>) -> Result<Vec<Goal>, LowerError> {
        match &item.node {
            // Named clause literal in goal position: a *definition*
            // (ADR-0022(e) as amended). It lowers to `Goal::Define` — the
            // session clause store registers it when the machine runs the
            // goal. A builtin-headed definition is rejected here (dispatch
            // checks builtins first, so it could never be reached);
            // `VALUE_HEAD_NAMES` collisions stay legal (those are value-box
            // heads, not callables). Expression-position named clauses keep
            // the inert data path in `lower_expr` — no registration, no
            // collision check there.
            Ast::BoxClause(head, params, body) => {
                if builtins::HEAD_NAMES.contains(&head.as_str()) {
                    return Err(LowerError::BuiltinHeadCollision {
                        head: head.clone(),
                        arity: params.len(),
                    });
                }
                let clause = self.lower_clause(params, body)?;
                self.register(head);
                let mut out: Vec<Goal> = self.hoisted.drain(..).collect();
                out.push(Goal::Define {
                    name: head.clone(),
                    clause,
                });
                Ok(out)
            }
            Ast::Box { head, items } => {
                let mut args = Vec::with_capacity(items.len());
                for arg in items {
                    args.push(self.lower_expr(arg)?);
                }
                let head_id = self.register(head);
                debug_assert_eq!(head_id, crate::idents::id(head));
                let mut out: Vec<Goal> = self.hoisted.drain(..).collect();
                out.push(Goal::Call {
                    head: head.to_string(),
                    args,
                });
                Ok(out)
            }
            Ast::BinaryOp { op, lhs, rhs } if is_comparison(op) => {
                let l = self.lower_expr(lhs)?;
                let r = self.lower_expr(rhs)?;
                let head_id = self.register(op);
                debug_assert_eq!(head_id, crate::idents::id(op));
                let mut out: Vec<Goal> = self.hoisted.drain(..).collect();
                out.push(Goal::Call {
                    head: op.to_string(),
                    args: vec![l, r],
                });
                Ok(out)
            }
            // Arithmetic as a whole item: the splat lift *is* the goal (the
            // fresh output var is discarded).
            Ast::BinaryOp { .. } => {
                self.lower_expr(item)?;
                Ok(self.hoisted.drain(..).collect())
            }
            // Same for a goal-position `@` (which errors if not over a call).
            Ast::PrefixOp { op, .. } if op == "@" => {
                self.lower_expr(item)?;
                Ok(self.hoisted.drain(..).collect())
            }
            // Any other prefix operator is a 1-arg call; the evaluator
            // rejects operator boxes that don't exist (language.md).
            Ast::PrefixOp { op, operand } => {
                let t = self.lower_expr(operand)?;
                let head_id = self.register(op);
                debug_assert_eq!(head_id, crate::idents::id(op));
                let mut out: Vec<Goal> = self.hoisted.drain(..).collect();
                out.push(Goal::Call {
                    head: op.to_string(),
                    args: vec![t],
                });
                Ok(out)
            }
            // Bare data term (literal, list, map, clause literal, bare var):
            // succeeds trivially (ADR-0022 top-level item semantics).
            _ => {
                self.lower_expr(item)?;
                Ok(self.hoisted.drain(..).collect())
            }
        }
    }

    /// Clause literal: parameters and body lower in a fresh scope (the
    /// clause's own variable namespace); the result is the [`Term::Clause`]
    /// data form (for a goal-position *named* clause the caller wraps it in
    /// a [`Goal::Define`]).
    ///
    /// Splat hoists from parameter expressions belong to the clause
    /// (ADR-0013's innermost-enclosing-goal rule applied to clause heads):
    /// they are captured locally — without disturbing hoists pending for the
    /// enclosing goal — and fused to the **front of the stored body**, so the
    /// machine runs them at call time, after parameter/argument unification.
    /// This replaces the phase-1 behavior where placement depended on the
    /// body's first item draining the pending hoists: an empty body drained
    /// nothing and the hoists escaped to the definition site (`p(x + 1)::
    /// end` alone ran `+(t, x, 1)` on an unbound `x` and threw at definition
    /// time). Known limitation, handed to phase ③ with the comprehension
    /// work: a head expression cannot run in reverse (`[n * n]::`-style
    /// slots need `n` before the hoist) — ADR-0014/0015 desugaring must
    /// account for it when `list.collect` lands.
    fn lower_clause(
        &mut self,
        params: &[Spanned<Ast>],
        body: &[Spanned<Ast>],
    ) -> Result<Term, LowerError> {
        self.scopes.push(HashMap::new());
        let hoist_base = self.hoisted.len();
        let mut pt = Vec::with_capacity(params.len());
        for p in params {
            pt.push(self.lower_expr(p)?);
        }
        // Capture exactly the hoists the parameters produced; anything
        // pending below `hoist_base` belongs to an enclosing goal and stays
        // pending.
        let mut fused: Vec<Goal> = self.hoisted.drain(hoist_base..).collect();
        for item in body {
            fused.extend(self.lower_goal_item(item)?);
        }
        self.scopes.pop();
        Ok(Term::Clause {
            params: pt,
            body: fused,
        })
    }
}

fn is_comparison(op: &str) -> bool {
    matches!(op, "=" | "!=" | "<" | ">" | "<=" | ">=")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_top;

    fn lower_src(src: &str) -> Result<(Goal, Vec<(String, VarId)>), LowerError> {
        let items = parse_top(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e:?}"));
        let mut idents = Idents::new();
        lower(&items, &mut idents)
    }

    fn flat(goals: &[Goal]) -> Vec<Goal> {
        // unfold the top-level Conj for positional assertions
        let mut out = Vec::new();
        for g in goals {
            match g {
                Goal::Conj(gs) => out.extend(gs.clone()),
                other => out.push(other.clone()),
            }
        }
        out
    }

    #[test]
    fn arith_splat_hoists_output_first() {
        // `a + b` ≡ @+(a, b): hoist +(t, a, b); no enclosing goal, so the
        // hoist is the whole goal (ADR-0013 / ADR-0012)
        let goals = flat(&[lower_src("a + b").unwrap().0]);
        assert_eq!(goals.len(), 1);
        match &goals[0] {
            Goal::Call { head, args } => {
                assert_eq!(head, "+");
                assert_eq!(args.len(), 3);
                assert!(matches!(&args[0], Term::Var { name: None, .. }));
                assert!(matches!(&args[1], Term::Var { name: Some(n), .. } if n == "a"));
                assert!(matches!(&args[2], Term::Var { name: Some(n), .. } if n == "b"));
            }
            other => panic!("expected a call, got {other:?}"),
        }
    }

    #[test]
    fn nested_arith_splats_hoist_innermost_first() {
        // a + b * c → *(t1, b, c) then +(t2, a, t1) (ADR-0013)
        let goals = flat(&[lower_src("a + b * c").unwrap().0]);
        let heads: Vec<&str> = goals
            .iter()
            .map(|g| match g {
                Goal::Call { head, .. } => head.as_str(),
                other => panic!("unexpected goal {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["*", "+"]);
        match &goals[1] {
            Goal::Call { args, .. } => {
                // +(t2, a, t1): rhs is the multiplication's fresh output
                assert!(matches!(&args[2], Term::Var { name: None, .. }));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn general_splat_hoists_before_enclosing_call() {
        // foo(1, @bar(2)) → bar(t, 2), foo(1, t)
        let goals = flat(&[lower_src("foo(1, @bar(2))").unwrap().0]);
        let heads: Vec<&str> = goals
            .iter()
            .map(|g| match g {
                Goal::Call { head, .. } => head.as_str(),
                other => panic!("unexpected goal {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["bar", "foo"]);
        match &goals[1] {
            Goal::Call { args, .. } => {
                assert!(matches!(&args[1], Term::Var { name: None, .. }));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn comparisons_lower_to_two_arg_calls() {
        let goals = flat(&[lower_src("x < y").unwrap().0]);
        match &goals[0] {
            Goal::Call { head, args } => {
                assert_eq!(head, "<");
                assert_eq!(args.len(), 2);
            }
            other => panic!("unexpected goal {other:?}"),
        }
        // `=` is the unification goal, no output var
        let (goal, named) = lower_src("x = 1 + 2").unwrap();
        let goals = flat(&[goal]);
        let heads: Vec<&str> = goals
            .iter()
            .map(|g| match g {
                Goal::Call { head, .. } => head.as_str(),
                other => panic!("unexpected goal {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["+", "="]);
        assert_eq!(
            named.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            vec!["x"]
        );
    }

    #[test]
    fn named_vars_collect_in_first_occurrence_order() {
        let (_, named) = lower_src("x = 1, y = x + 2").unwrap();
        assert_eq!(
            named.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            vec!["x", "y"]
        );
        // repeated names dedupe to the first occurrence and share a VarId
        let (_, named) = lower_src("x = 3, x < 5").unwrap();
        assert_eq!(named.len(), 1);
        // `_` placeholders are never named
        let (_, named) = lower_src("foo(_, _)").unwrap();
        assert!(named.is_empty());
    }

    #[test]
    fn comprehension_lowering_is_rejected() {
        let err = lower_src("list = [x for goal(y)]").unwrap_err();
        assert_eq!(
            err,
            LowerError::NotYetImplemented("comprehensions (phase 3)")
        );
        let err = lower_src("{x for goal(x)}").unwrap_err();
        assert!(matches!(err, LowerError::NotYetImplemented(_)));
        let err = lower_src("{k => v for goal(x)}").unwrap_err();
        assert!(matches!(err, LowerError::NotYetImplemented(_)));
        // nested inside anything, too
        let err = lower_src("foo([x for goal(x)])").unwrap_err();
        assert!(matches!(err, LowerError::NotYetImplemented(_)));
    }

    #[test]
    fn float_literal_lowering_is_rejected() {
        let err = lower_src("x = 1.5").unwrap_err();
        assert_eq!(err, LowerError::NotYetImplemented("float literals"));
        // negative floats fold at parse; same rejection
        let err = lower_src("x = -1.5").unwrap_err();
        assert!(matches!(err, LowerError::NotYetImplemented(_)));
        let err = lower_src("foo(1.5)").unwrap_err();
        assert!(matches!(err, LowerError::NotYetImplemented(_)));
    }

    #[test]
    fn splat_over_a_non_call_is_a_lowering_error() {
        let err = lower_src("foo(@x)").unwrap_err();
        assert_eq!(err, LowerError::SplatNotACall);
    }

    #[test]
    fn clause_literals_lower_inert_with_fresh_scope() {
        let (goal, named) = lower_src("[out, min, max]:: out >= min end").unwrap();
        let goals = flat(&[goal]);
        // the clause is data: no goal, no named top-level vars
        assert!(goals.is_empty());
        assert!(named.is_empty());
        // the term itself is a Clause with the body goal
        let items = parse_top("[out, min, max]:: out >= min end").unwrap();
        let mut idents = Idents::new();
        let t = lower_term(&items[0], &mut idents).unwrap();
        let Term::Clause { params, body } = t else {
            panic!("expected a clause term")
        };
        assert_eq!(params.len(), 3);
        assert_eq!(body.len(), 1);
        match &body[0] {
            Goal::Call { head, args } => {
                assert_eq!(head, ">=");
                assert_eq!(args.len(), 2);
            }
            other => panic!("unexpected goal {other:?}"),
        }
    }

    #[test]
    fn maps_lower_in_source_order_with_bare_and_pair() {
        let items = parse_top("{a => 1, b}").unwrap();
        let mut idents = Idents::new();
        let t = lower_term(&items[0], &mut idents).unwrap();
        let Term::Map { entries } = t else {
            panic!("expected a map term")
        };
        assert_eq!(entries.len(), 2);
        assert!(matches!(&entries[0].1, Some(Term::Int(1))));
        assert!(entries[1].1.is_none());
        assert!(matches!(&entries[0].0, Term::Var { name: Some(n), .. } if n == "a"));
    }

    #[test]
    fn lists_and_box_sugar_share_the_list_ident() {
        let items = parse_top("[1, 2]").unwrap();
        let mut idents = Idents::new();
        let t = lower_term(&items[0], &mut idents).unwrap();
        let Term::Box { head, items } = t else {
            panic!("expected a box term")
        };
        assert_eq!(head, crate::idents::LIST);
        assert_eq!(items.len(), 2);
    }

    // ---- Phase ②: named clause definitions (ADR-0022(e) as amended) ----

    #[test]
    fn named_clause_lowers_to_define_in_goal_position() {
        let (goal, named) = lower_src("double(x, y):: y = x + x end").unwrap();
        // the definition contributes no named top-level vars (clause scope)
        assert!(named.is_empty());
        let goals = flat(&[goal]);
        assert_eq!(goals.len(), 1);
        let Goal::Define { name, clause } = &goals[0] else {
            panic!("expected Define, got {:?}", goals[0])
        };
        assert_eq!(name, "double");
        let Term::Clause { params, body } = clause else {
            panic!("Define carries Term::Clause")
        };
        assert_eq!(params.len(), 2);
        // `y = x + x` lowers with its splat hoist inside the body: +(t, x, x)
        // then =(y, t)
        assert_eq!(body.len(), 2);
        assert!(matches!(&body[0], Goal::Call { head, args } if head == "+" && args.len() == 3));
        assert!(matches!(&body[1], Goal::Call { head, args } if head == "=" && args.len() == 2));
    }

    #[test]
    fn expression_position_named_clause_stays_inert_data() {
        // `apply([1], double(x, y):: y = x + x end)`: the clause arg is a
        // clause box — no Define in the goals, no registration, no collision
        // check (a `log`-headed clause *value* stays legal data)
        let (goal, named) = lower_src("apply([1], double(x, y):: y = x + x end)").unwrap();
        assert!(named.is_empty());
        let goals = flat(&[goal]);
        assert_eq!(goals.len(), 1);
        let Goal::Call { head, args } = &goals[0] else {
            panic!("expected Call, got {:?}", goals[0])
        };
        assert_eq!(head, "apply");
        assert_eq!(args.len(), 2);
        assert!(matches!(&args[0], Term::Box { .. }));
        assert!(matches!(&args[1], Term::Clause { .. }));
    }

    #[test]
    fn builtin_head_definition_is_rejected() {
        let err = lower_src("log(x):: ok() end").unwrap_err();
        assert_eq!(
            err,
            LowerError::BuiltinHeadCollision {
                head: "log".into(),
                arity: 1
            }
        );
        assert_eq!(err.to_string(), "log/1 is a builtin");
        // the range heads are builtin heads too (they dispatch as goals)
        let err = lower_src("range.to(x):: ok() end").unwrap_err();
        assert!(matches!(err, LowerError::BuiltinHeadCollision { .. }));
    }

    #[test]
    fn value_head_definition_is_allowed() {
        // `VALUE_HEAD_NAMES` are value-box heads, not callables: no builtin
        // dispatches them, so a definition there can't be shadowed
        let (goal, _) = lower_src("clause(x):: ok() end").unwrap();
        let goals = flat(&[goal]);
        assert!(matches!(&goals[0], Goal::Define { name, .. } if name == "clause"));
    }

    #[test]
    fn clause_head_registers_in_the_reverse_ident_table() {
        // `clause(some.clause(...), ...)` values and error messages render
        // by name
        let mut idents = Idents::new();
        let items = parse_top("some.clause(x):: ok() end").unwrap();
        lower(&items, &mut idents).unwrap();
        assert_eq!(
            idents.name(&crate::idents::id("some.clause")),
            Some("some.clause")
        );
    }

    #[test]
    fn param_hoists_fuse_into_the_stored_body() {
        // empty body: the hoist belongs to the clause (the phase-1 leak ran
        // it at definition time and threw on unbound x)
        let (goal, named) = lower_src("p(x + 1):: end").unwrap();
        assert!(named.is_empty());
        let goals = flat(&[goal]);
        let Goal::Define { clause, .. } = &goals[0] else {
            panic!("expected Define, got {:?}", goals[0])
        };
        let Term::Clause { body, .. } = clause else {
            panic!("Define carries Term::Clause")
        };
        assert_eq!(body.len(), 1);
        assert!(matches!(&body[0], Goal::Call { head, args } if head == "+" && args.len() == 3));
        // non-empty body: the hoist is fused at the FRONT, before the body
        // items (placement no longer depends on the first item's drain)
        let (goal, _) = lower_src("p(x + 1):: q(x) end").unwrap();
        let goals = flat(&[goal]);
        let Goal::Define { clause, .. } = &goals[0] else {
            panic!("expected Define, got {:?}", goals[0])
        };
        let Term::Clause { body, .. } = clause else {
            panic!("Define carries Term::Clause")
        };
        let heads: Vec<&str> = body
            .iter()
            .map(|g| match g {
                Goal::Call { head, .. } => head.as_str(),
                other => panic!("unexpected goal {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["+", "q"]);
    }

    #[test]
    fn param_hoists_do_not_capture_pending_enclosing_hoists() {
        // the index-based capture: a splat hoist pending for the ENCLOSING
        // goal stays pending (it hoists before foo's call, per ADR-0013);
        // only the clause's own param hoist moves into the clause
        let (goal, _) = lower_src("foo(1 + 2, p(x + 1):: end)").unwrap();
        let goals = flat(&[goal]);
        assert_eq!(goals.len(), 2);
        assert!(matches!(&goals[0], Goal::Call { head, .. } if head == "+"));
        let Goal::Call { head, args } = &goals[1] else {
            panic!("expected the foo call")
        };
        assert_eq!(head, "foo");
        assert!(matches!(
            &args[1],
            Term::Clause { body, .. } if body.len() == 1
        ));
    }

    #[test]
    fn top_level_named_vars_exclude_definitions() {
        let (_, named) = lower_src("p(x):: end, y = 1").unwrap();
        assert_eq!(
            named.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            vec!["y"]
        );
    }
}
