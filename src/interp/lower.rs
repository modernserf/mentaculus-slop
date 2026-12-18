//! Lowering: AST → IR desugaring (ADR-0022(i)), implementing the ADR-0012
//! operator semantics, the ADR-0013 splat rewrite, the ADR-0014/0015
//! comprehension desugaring, the phase-③ control constructs (ADR-0022(b)/(g)),
//! and — phase ④ — the `catch` handler construct and the headful clause
//! literal value shapes exactly.
//!
//! Operators: comparisons lower to 2-arg predicate calls; additive/multiplicative
//! operators lower to splat-hoisted 3-arg calls with a compiler-fresh output
//! var (`a + b` ≡ `@+(a, b)` ≡ hoist `+(t, a, b)`, substitute `t`). Splat
//! hoisting is textual: a splat hoists immediately before its innermost
//! enclosing predicate, sibling splats left-to-right, nested splats
//! innermost-first (ADR-0013 decision (a)).
//!
//! Phase ③ rewrites: comprehensions are pure sugar — `[x for predicates]` ≡
//! `@list.collect([x]:: predicates end)`, the map forms over `map.collect` — a
//! fresh output var, an inline clause whose parameter list IS the binding
//! slot (ADR-0015), and a splat-hoisted collect call; no evaluation-time
//! comprehension node exists. `try_then_else` lowers to `Predicate::IfElse`;
//! `try_and` lowers to plain sequential conjunction (the ADR-0022(b)
//! documented simplification). `apply` is NOT lowered — it is a runtime
//! builtin, because its predicate argument may be a variable bound at run time.
//!
//! Phase ④ rewrites: predicate-position `catch(handler, [body...])` lowers to
//! `Predicate::Catch` — handler head pattern, handler body, and catch body all in
//! the **current scope** (the pinned v1 handler-scope stance: pattern
//! variables are ordinary enclosing-scope variables). Clause literals carry
//! their heads: named forms lower to `head: Some(box(name, params))` (predicate
//! position's `Predicate::Define` included), bare-variable forms (`err:: body
//! end`) to `head: Some(var)`, anonymous forms stay `head: None` — the
//! language.md-documented value shapes. Predicate-position `err::` is rejected
//! (no (name, arity) store key). `throw` is NOT lowered — a runtime builtin
//! (its payload may be bound at run time).
//!
//! Comprehensions and the control constructs landed in phase ③, catch in
//! phase ④; the float deferral (ADR-0022(c) amendment) retired with
//! ADR-0026 and the bytes deferral with ADR-0027 — lowering no longer
//! rejects any parsed literal.
//!
//! The attr-headed datom pattern (ADR-0120, mechanism ADR-0121) is a
//! lowering rewrite too: `db.datom(p)` with `p` a box whose head ident
//! resolves to a **recorded attr** reads entity-first, value-last and
//! lowers to the identical three-arg call, and the same shape is admitted
//! as a `db.query` pattern-list member. The runtime sees only `db.datom/3`
//! — the desugaring never reaches dispatch, storage, or the printer. The
//! head table (the recorded attr ids) is threaded into lowering from the
//! caller's read snapshot (`lower_with_attrs`); the bare [`lower`] entry
//! lowers with an empty table, so a caller that cannot see the database
//! rejects the sugar rather than silently passing it through (errors are
//! loud at load/define, ADR-0120's semantics).
//!
//! The row read (ADR-0123, as DB-resident clauses per ADR-0125) is NOT a
//! lowering: `db.pull(e, [p1, …, pN])` compiles as an ordinary call through
//! the generic arm below and dispatches at runtime to the entry's own
//! DB-resident clauses, which recurse over the member list into successive
//! `db.datom/3` calls. The runtime sees the `db.pull` box itself — the
//! sugar-never-reaches-storage discipline is inverted for this form: the
//! box IS the stored shape.

use crate::ast::{Ast, MapItem, Spanned};
use crate::diag::Diagnostic;
use crate::interp::builtins;
use crate::interp::ir::{Predicate, Term};
use crate::interp::printer::Idents;
use crate::lexer::Span;
use crate::value::VarId;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowerError {
    /// `@` wrapped around something that is not a predicate call. ADR-0013
    /// defines splat only over predicate calls; the phase-1 plan does not specify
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
    /// A try block construct (`try ... and/then/else ... end`, ADR-0030(6))
    /// in expression position — arguments, map keys, comprehension bindings.
    /// The constructs are predicate-position only; the retired call forms'
    /// inert-box expression reading is gone with the forms themselves.
    ControlConstructPosition,
    /// A malformed `catch(handler, [body...])` predicate (phase ④): the wrong
    /// argument count, a body that is not a list literal, a handler that is
    /// not a clause literal, or a headless (anonymous `[params]::`) handler —
    /// matching is unification on the thrown value, and a param list is not
    /// a pattern. Rendered like [`LowerError::ControlConstructPosition`].
    CatchShape(&'static str),
    /// A malformed `provide(handler, [body...])` predicate (T1.2, ADR-0034/0044):
    /// the same shape rules as [`LowerError::CatchShape`] — wrong argument
    /// count, a body that is not a list literal, a handler that is not a
    /// clause literal, or a headless (anonymous `[params]::`) handler.
    /// Rendered like [`LowerError::ControlConstructPosition`].
    ProvideShape(&'static str),
    /// A predicate-position bare-head clause literal (`err:: body end`): a bare
    /// head has no (name, arity) store key (ADR-0022(e)), so it cannot
    /// define. Expression position is fine (inert headful data).
    BareHeadDefinition,
    /// A value-position buffer that computes rather than denotes (ADR-0082
    /// decision 1): infix arithmetic, comprehensions, and splats hoist
    /// predicates (ADR-0013's sugar) — they evaluate, so they are not
    /// values. The operator box's data spelling is the prefix box-head form
    /// (`+(1, 2)` — the printer's canonical rendering), not the infix one.
    ComputingTerm,
    /// A `db.datom/1` pattern head (or a `db.query` pattern-list member head
    /// taken as one, ADR-0120) that is unknown to the session ident table.
    /// Strict at lowering: the sugar's only reading is the datom pattern, so
    /// a head that resolves to nothing is a load/define error — the
    /// typo-becomes-empty-query failure mode stays out (ADR-0120).
    AttrPatternUnknown { head: String },
    /// A `db.datom/1` pattern head that resolves to a recorded ident whose
    /// entity is not a recorded attr (`db.schema(db.attr())`). Same strict
    /// reading as [`LowerError::AttrPatternUnknown`].
    AttrPatternNotAttr { head: String },
    /// A `db.datom/1` argument that is not a box at all (a variable, a
    /// literal — box-pattern heads are idents, ADR-0031: no head wildcards),
    /// or an attr pattern with more than the two slots (entity, value).
    AttrPatternShape(&'static str),
}

impl std::fmt::Display for LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SplatNotACall => write!(f, "splat (@) must wrap a predicate call"),
            Self::BuiltinHeadCollision { head, arity } => write!(f, "{head}/{arity} is a builtin"),
            Self::ControlConstructPosition => {
                write!(f, "try block constructs are predicate-position only")
            }
            Self::CatchShape(reason) => write!(f, "malformed catch: {reason}"),
            Self::ProvideShape(reason) => write!(f, "malformed provide: {reason}"),
            Self::BareHeadDefinition => {
                write!(f, "bare-headed clause literal cannot be defined")
            }
            Self::ComputingTerm => {
                write!(
                    f,
                    "the expression computes rather than denotes: operator arithmetic, comprehensions, and splats are not values"
                )
            }
            Self::AttrPatternUnknown { head } => write!(
                f,
                "datom pattern head `{head}` does not resolve to a recorded ident"
            ),
            Self::AttrPatternNotAttr { head } => write!(
                f,
                "datom pattern head `{head}` resolves but is not a recorded attr"
            ),
            Self::AttrPatternShape(reason) => write!(f, "malformed datom pattern: {reason}"),
        }
    }
}

/// Lower a top-level entry (one REPL input, one clause body's worth of
/// items) to a flat conjunction predicate, plus the **named top-level variables
/// in first-occurrence order** (display order for REPL solutions; `_`
/// placeholders excluded, repeated names deduplicated to their first
/// occurrence — one top-level entry is one scope).
///
/// Every lowered box head is resolved through the session ident table
/// (forward hit, else UUIDv5 derivation — ADR-0023); the same records render
/// heads back to names. A named clause literal in
/// predicate position lowers to a [`Predicate::Define`]; the definition registers into
/// the session clause store when the machine *runs* that predicate, and `Define`
/// predicates carry their own scopes — clause variables never appear in the
/// top-level named list (each clause literal is its own scope).
pub fn lower(
    items: &[Spanned<Ast>],
    idents: &mut Idents,
) -> Result<(Predicate, Vec<(String, VarId)>), LowerError> {
    // The empty attr table: every attr-headed head is then not a recorded
    // attr, so the sugar is rejected loudly. Callers that read a database
    // snapshot thread their table through [`lower_with_attrs`] — the real
    // seams (REPL evaluate, the runtime submit path, string.parse's
    // definition form, the glossary loader's compile) all do.
    let attrs = std::collections::HashSet::new();
    lower_with_attrs(items, idents, &attrs)
}

/// [`lower`] against a **recorded-attr table** — the attr-pattern head
/// validation's mechanism (ADR-0121): the caller snapshots the attr ids its
/// read view knows (`Checkout::recorded_attr_ids` — entities carrying
/// `db.schema(db.attr())`) and lowering resolves pattern heads against that
/// snapshot. Errors stay loud at load/define, ADR-0120's semantics as
/// written.
pub fn lower_with_attrs(
    items: &[Spanned<Ast>],
    idents: &mut Idents,
    attrs: &std::collections::HashSet<uuid::Uuid>,
) -> Result<(Predicate, Vec<(String, VarId)>), LowerError> {
    let mut lw = Lowerer::new(idents, attrs);
    let mut predicates = Vec::new();
    for item in items {
        predicates.extend(lw.lower_goal_item(item)?);
    }
    Ok((Predicate::Conj(predicates), lw.named))
}

/// [`lower_with_attrs`] plus the wave-2 lint diagnostics collected on the
/// lowering side-channel (ADR-0238): `singleton-var`, `unused-param`, and
/// `reserved-shadow`. Lowering semantics are untouched — the diagnostics are
/// emitted from the resolution walk and never change what is lowered or
/// errored.
pub fn lower_with_attrs_and_diagnostics(
    items: &[Spanned<Ast>],
    idents: &mut Idents,
    attrs: &std::collections::HashSet<uuid::Uuid>,
) -> Result<(Predicate, Vec<(String, VarId)>, Vec<Diagnostic>), LowerError> {
    let mut lw = Lowerer::new(idents, attrs);
    lw.collect_lint = true;
    let mut predicates = Vec::new();
    for item in items {
        predicates.extend(lw.lower_goal_item(item)?);
    }
    let mut diagnostics = lw.diagnostics;
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end, d.rule.clone()));
    Ok((Predicate::Conj(predicates), lw.named, diagnostics))
}

/// [`lower_with_diagnostics`] — the bare [`lower`] entry with an empty attr
/// table plus the diagnostics side-channel.
pub fn lower_with_diagnostics(
    items: &[Spanned<Ast>],
    idents: &mut Idents,
) -> Result<(Predicate, Vec<(String, VarId)>, Vec<Diagnostic>), LowerError> {
    let attrs = std::collections::HashSet::new();
    lower_with_attrs_and_diagnostics(items, idents, &attrs)
}

/// Collect the wave-2 diagnostics for one entry's items without caring about
/// the lowered result: the lint pass's side-channel entry point. A lowering
/// error stops the walk but keeps the diagnostics already emitted.
pub fn collect_lint_diagnostics(
    items: &[Spanned<Ast>],
    idents: &mut Idents,
    attrs: &std::collections::HashSet<uuid::Uuid>,
) -> Vec<Diagnostic> {
    let mut lw = Lowerer::new(idents, attrs);
    lw.collect_lint = true;
    lw.lint_mode = true;
    for item in items {
        if lw.lower_goal_item(item).is_err() {
            break;
        }
    }
    let mut diagnostics = lw.diagnostics;
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end, d.rule.clone()));
    diagnostics
}

/// Lower a single item in *expression position* to its IR term. Public so
/// the printer round-trip tests can compare structures term-for-term (the
/// predicate-level entry discards lone data terms, which contribute no predicate).
#[cfg_attr(not(test), allow(dead_code))]
pub fn lower_term(item: &Spanned<Ast>, idents: &mut Idents) -> Result<Term, LowerError> {
    // Expression position: the attr reading applies to goal position only —
    // no attr table here (an inert `db.datom(box)` *value* stays a box
    // value; only goal calls and pattern-list members desugar).
    let attrs = std::collections::HashSet::new();
    let mut lw = Lowerer::new(idents, &attrs);
    lw.lower_expr(item)
}

/// Lower a single item in **value position** — the value-read parse's
/// lowering (ADR-0082 decision 1): expression lowering with the sugar
/// tightened. The value read admits no computing terms — a buffer whose
/// lowering hoists a predicate (infix arithmetic, comprehension collect,
/// splat) evaluates rather than denotes, so it errors
/// [`LowerError::ComputingTerm`] instead of lowering to a fresh variable.
/// The operator box's data spelling is the prefix box-head form (`+(1, 2)`,
/// the printer's canonical rendering); infix `1 + 2` is the splat sugar and
/// computes. Groundness is the caller's check (materialize + the walk over
/// the materialized value — a clause literal's internal variables are its
/// own, the clause value itself ground).
pub fn lower_value_term(item: &Spanned<Ast>, idents: &mut Idents) -> Result<Term, LowerError> {
    let attrs = std::collections::HashSet::new();
    let mut lw = Lowerer::new(idents, &attrs);
    let term = lw.lower_expr(item)?;
    if !lw.hoisted.is_empty() {
        return Err(LowerError::ComputingTerm);
    }
    Ok(term)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OccRole {
    Head,
    Body,
}

#[derive(Debug, Clone, Copy)]
struct VarOcc {
    span: Span,
    role: OccRole,
}

#[derive(Debug, Default)]
struct LocalVar {
    occs: Vec<VarOcc>,
}

/// Per-scope occurrence bookkeeping for the wave-2 binding-walk rules. One
/// entry per `Lowerer::scopes` level; only clause scopes are diagnosed.
#[derive(Debug, Default)]
struct ScopeStats {
    clause: bool,
    locals: HashMap<String, LocalVar>,
    /// Names resolved by lexical capture from an enclosing clause — these are
    /// uses of the outer binding, not locals of this clause.
    externals: std::collections::HashSet<String>,
}

struct Lowerer<'a, 't> {
    idents: &'t mut Idents,
    /// The recorded attr ids this lowering validates datom-pattern heads
    /// against (ADR-0121): the caller's read snapshot — the session basis at
    /// REPL define time, the task's read view inside a running machine, the
    /// load target's basis plus the file's own declarations in the glossary
    /// loader.
    attrs: &'a std::collections::HashSet<uuid::Uuid>,
    /// Ident scopes. Scope 0 is the top-level entry (its variables are the
    /// named solution variables); each clause literal pushes a fresh scope so
    /// its parameters bind independently (phase 2 will consume them).
    scopes: Vec<HashMap<String, VarId>>,
    named: Vec<(String, VarId)>,
    /// Splat hoists pending for the innermost enclosing predicate (ADR-0013).
    hoisted: Vec<Predicate>,
    /// Lexical capture (ADR-0033), anonymous clause literals only: parallel
    /// vectors of (capture slot, caller term). The slot is a clause-owned
    /// variable minted under the captured name (later occurrences of the name
    /// resolve to it, so co-references share one slot); the caller term is
    /// the enclosing scope's variable. `lower_clause` drains both from the
    /// base index — entries pushed while lowering an enclosing clause belong
    /// to that clause, not this one.
    capture_slots: Vec<Term>,
    captures: Vec<Term>,
    /// Capture-mode flag (anonymous clause literals only) and the scope
    /// depth at which the capture walk stops — the innermost enclosing
    /// NAMED definition's scope (definitions are environment-free; an
    /// inline literal inside a definition captures the definition's locals,
    /// never the lowering context outside it).
    capture: bool,
    named_boundary: usize,
    /// Wave-2 lint diagnostics emitted off the resolution walk.
    diagnostics: Vec<Diagnostic>,
    /// Whether to collect wave-2 diagnostics (off for normal lowering).
    collect_lint: bool,
    /// Lenient mode for the lint pass: attr-pattern and head-collision errors
    /// are not meaningful to a lint walk, so the walk keeps going.
    lint_mode: bool,
    /// Parallel to `scopes`: occurrence records per variable scope.
    stats: Vec<ScopeStats>,
    /// Whether current identifier occurrences are clause-head parameters or
    /// body uses (None outside a clause scope).
    role: Option<OccRole>,
}

/// The head shape of a clause literal being lowered (phase ④).
enum ClauseHead {
    /// Anonymous `[params]:: body end` — value form `clause(params,
    /// predicates)` (unchanged).
    Anonymous,
    /// Named `name(params):: body end` — value form `clause(name(params),
    /// predicates)` (language.md § Clause's documented named desugaring);
    /// predicate position defines under (name, arity).
    Named(String),
    /// Bare-variable head `err:: body end` — value form `clause(err,
    /// predicates)`. Predicate position is rejected (no store key); the catch
    /// handler consumes the same source form as its pattern.
    Var(String),
}

impl<'a, 't> Lowerer<'a, 't> {
    fn new(idents: &'t mut Idents, attrs: &'a std::collections::HashSet<uuid::Uuid>) -> Self {
        Self {
            idents,
            attrs,
            scopes: vec![HashMap::new()],
            named: Vec::new(),
            hoisted: Vec::new(),
            capture_slots: Vec::new(),
            captures: Vec::new(),
            capture: false,
            named_boundary: 0,
            diagnostics: Vec::new(),
            collect_lint: false,
            lint_mode: false,
            stats: vec![ScopeStats::default()],
            role: None,
        }
    }

    fn record_occ(&mut self, name: &str, span: Option<Span>, role: Option<OccRole>) {
        if !self.collect_lint {
            return;
        }
        let Some(span) = span else { return };
        let Some(role) = role.or(self.role) else {
            return;
        };
        let Some(scope) = self.stats.last_mut() else {
            return;
        };
        if scope.externals.contains(name) {
            return;
        }
        scope
            .locals
            .entry(name.to_string())
            .or_default()
            .occs
            .push(VarOcc { span, role });
    }

    fn record_outer_use(&mut self, scope_idx: usize, name: &str, span: Option<Span>) {
        if !self.collect_lint {
            return;
        }
        let Some(span) = span else { return };
        if let Some(scope) = self.stats.get_mut(scope_idx) {
            if scope.externals.contains(name) {
                return;
            }
            scope
                .locals
                .entry(name.to_string())
                .or_default()
                .occs
                .push(VarOcc {
                    span,
                    role: OccRole::Body,
                });
        }
    }

    fn diagnose_scope(&mut self, stats: &ScopeStats) {
        if !stats.clause {
            return;
        }
        let mut locals: Vec<(&String, &LocalVar)> = stats.locals.iter().collect();
        locals.sort_by_key(|(name, _)| name.as_str());
        for (name, var) in locals {
            if name == "_" || name.starts_with('_') {
                continue;
            }
            let head_occs: Vec<&VarOcc> = var
                .occs
                .iter()
                .filter(|o| o.role == OccRole::Head)
                .collect();
            let body_occs: Vec<&VarOcc> = var
                .occs
                .iter()
                .filter(|o| o.role == OccRole::Body)
                .collect();
            if body_occs.is_empty() && !head_occs.is_empty() {
                let span = head_occs[0].span;
                self.diagnostics.push(Diagnostic::warning(
                    span,
                    "unused-param",
                    format!("parameter {name} is never used in the clause body"),
                ));
            } else if var.occs.len() == 1 && head_occs.is_empty() {
                let span = body_occs[0].span;
                self.diagnostics.push(Diagnostic::warning(
                    span,
                    "singleton-var",
                    format!("variable {name} occurs only once in this clause"),
                ));
            }
        }
    }

    fn register(&mut self, name: &str) -> uuid::Uuid {
        self.idents.register(name)
    }

    /// Resolve (or introduce) the variable for a named ident. Repeated names
    /// in the same scope share one `VarId`. In capture mode (anonymous clause
    /// literals, ADR-0033) a top-scope miss walks the enclosing scopes down
    /// to `named_boundary`: a hit there CAPTURES — the lowerer mints a fresh
    /// slot into the clause scope under the name (later occurrences resolve
    /// to the slot, so co-references share it), records the caller term, and
    /// returns the slot; call time unifies slot ↔ caller term, which is the
    /// sharing. A full miss mints clause-locally, as before. `_` never
    /// reaches here (fresh unnamed at the expression arm).
    fn named_var(&mut self, name: &str) -> Term {
        self.named_var_at(name, None)
    }

    /// Resolve (or introduce) the variable for a named ident, optionally
    /// recording the occurrence for the wave-2 diagnostics. Repeated names
    /// in the same scope share one `VarId`. In capture mode (anonymous clause
    /// literals, ADR-0033) a top-scope miss walks the enclosing scopes down
    /// to `named_boundary`: a hit there CAPTURES — the lowerer mints a fresh
    /// slot into the clause scope under the name (later occurrences resolve
    /// to the slot, so co-references share it), records the caller term, and
    /// returns the slot; call time unifies slot ↔ caller term, which is the
    /// sharing. A full miss mints clause-locally, as before. `_` never
    /// reaches here (fresh unnamed at the expression arm).
    fn named_var_at(&mut self, name: &str, span: Option<Span>) -> Term {
        if let Some(id) = self.scopes.last().expect("at least one scope").get(name) {
            let id = id.clone();
            self.record_occ(name, span, None);
            return Term::Var {
                name: Some(name.to_string()),
                id,
            };
        }
        if self.capture && self.scopes.len() - 1 > self.named_boundary {
            let mut found: Option<(usize, VarId)> = None;
            for idx in (self.named_boundary..self.scopes.len() - 1).rev() {
                if let Some(id) = self.scopes[idx].get(name) {
                    found = Some((idx, id.clone()));
                    break;
                }
            }
            if let Some((source_idx, id)) = found {
                let slot = VarId::fresh();
                self.scopes
                    .last_mut()
                    .expect("at least one scope")
                    .insert(name.to_string(), slot.clone());
                if let Some(scope) = self.stats.last_mut() {
                    scope.externals.insert(name.to_string());
                }
                self.capture_slots.push(Term::Var {
                    name: Some(name.to_string()),
                    id: slot.clone(),
                });
                self.captures.push(Term::Var {
                    name: Some(name.to_string()),
                    id,
                });
                self.record_outer_use(source_idx, name, span);
                return Term::Var {
                    name: Some(name.to_string()),
                    id: slot,
                };
            }
        }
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
        self.record_occ(name, span, None);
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
    /// enclosing predicate, return `out`. Operands lower first, so sibling splats
    /// accumulate left-to-right and nested splats innermost-first.
    fn splat(&mut self, head: &str, items: &[Spanned<Ast>]) -> Result<Term, LowerError> {
        let out = self.fresh_unnamed();
        let mut args = Vec::with_capacity(items.len() + 1);
        args.push(out.clone());
        for item in items {
            args.push(self.lower_expr(item)?);
        }
        self.register(head);
        self.hoisted.push(Predicate::Call {
            head: head.to_string(),
            args,
        });
        Ok(out)
    }

    /// Expression position: produces a [`Term`]; splat hoists accumulate in
    /// `self.hoisted` for the enclosing predicate to flush just before itself.
    fn lower_expr(&mut self, e: &Spanned<Ast>) -> Result<Term, LowerError> {
        match &e.node {
            // Try blocks are predicate-position constructs (ADR-0030(6));
            // expression position (arguments, map keys, comprehension
            // bindings) is a lowering error, not silent data.
            Ast::TryAnd { .. } | Ast::TryThenElse { .. } => {
                Err(LowerError::ControlConstructPosition)
            }
            Ast::Int(i) => Ok(Term::Int(*i)),
            Ast::Float(f) => Ok(Term::Float(*f)),
            Ast::Bytes(b) => Ok(Term::Bytes(b.clone())),
            Ast::Str(s) => Ok(Term::Str(s.clone())),
            Ast::Ident(name) if name == "_" => Ok(self.fresh_unnamed()),
            // Bare idents are always variables — `ok` is a var; the predicate is
            // spelled `ok()`.
            Ast::Ident(name) => Ok(self.named_var_at(name, Some(e.span))),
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
                Ok(Term::Box {
                    head: head_id,
                    items: terms,
                })
            }
            // Clause literals stay inert `Term::Clause` data in expression
            // position (a named clause passed as a value — e.g. toward
            // phase ③'s `list.collect` — registers nothing and gets no
            // builtin-collision check: a `log`-headed clause *value* is
            // legal data). Named forms keep their heads (the documented
            // `clause(name(params), predicates)` value shape, phase ④).
            Ast::ListClause(params, body) => self.lower_clause(ClauseHead::Anonymous, params, body),
            Ast::BoxClause(head, params, body) => {
                self.lower_clause(ClauseHead::Named(head.clone()), params, body)
            }
            Ast::VarClause(name, body) => {
                self.lower_clause(ClauseHead::Var(name.clone()), &[], body)
            }
            // Phase ③ (ADR-0014/0015): comprehensions are exact sugar — a
            // fresh output var, an inline clause whose parameter list IS the
            // binding slot, and a splat-hoisted collect call. Free variables
            // are clause-local (see `lower_comprehension`).
            Ast::ListComp {
                binding,
                predicates,
            } => {
                self.lower_comprehension(std::slice::from_ref(binding), predicates, "list.collect")
            }
            Ast::SetComp {
                binding,
                predicates,
            } => self.lower_comprehension(std::slice::from_ref(binding), predicates, "map.collect"),
            Ast::MapComp {
                key,
                value,
                predicates,
            } => {
                let params = [(**key).clone(), (**value).clone()];
                self.lower_comprehension(&params, predicates, "map.collect")
            }
            // Comparisons are 2-arg predicates with no splat form; in *expression*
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
            // sugar over ADR-0013). `/` splat-lowers too; `//3` dispatches
            // the IEEE division builtin (ADR-0026(3) — always float).
            Ast::BinaryOp { op, lhs, rhs } => {
                let l = self.lower_expr(lhs)?;
                let r = self.lower_expr(rhs)?;
                let out = self.fresh_unnamed();
                self.register(op);
                self.hoisted.push(Predicate::Call {
                    head: op.to_string(),
                    args: vec![out.clone(), l, r],
                });
                Ok(out)
            }
            // General splat over a predicate call (ADR-0013).
            Ast::PrefixOp { op, operand } if op == "@" => match &operand.node {
                Ast::Box { head, items } => self.splat(head, items),
                // Nested `@@...` collapses per the front end; lower the
                // operand expression first so its own splats hoist first,
                // then reject: ADR-0013 defines splat only over predicate calls.
                _ => {
                    self.lower_expr(operand)?;
                    Err(LowerError::SplatNotACall)
                }
            },
            // Unary minus in expression position splat-hoists `-(out, x)`
            // (ADR-0026(9): negation is the output-first predicate, the infix
            // ADR-0013 sugar extended to prefix) — `foo(-y)` and `z = -y`
            // compute, they do not hold box data. Other prefix operators
            // are ordinary boxes; in expression position they are inert
            // data. The evaluator rejects operator boxes only when *called*
            // — the phase-1 plan pins the predicate-position form to
            // `Call{op, [operand]}` (which dispatch-misses at runtime for
            // `-`/1: no one-argument arm — negation needs an output slot).
            Ast::PrefixOp { op, operand } if op == "-" => {
                self.splat(op, std::slice::from_ref(operand))
            }
            Ast::PrefixOp { op, operand } => {
                let t = self.lower_expr(operand)?;
                let head_id = self.register(op);
                Ok(Term::Box {
                    head: head_id,
                    items: vec![t],
                })
            }
        }
    }

    /// Predicate position (a top-level item or a clause-body item): returns the
    /// predicates the item contributes, hoists flushed immediately before the
    /// item's own call. A bare data term contributes no predicate but still
    /// registers its variables (and its lowering errors still surface).
    fn lower_goal_item(&mut self, item: &Spanned<Ast>) -> Result<Vec<Predicate>, LowerError> {
        match &item.node {
            // Predicate-position control constructs. `catch` keeps its call
            // form (head-name claim — ADR-0030(6) retires only the
            // try_and/try_then_else call heads, which become ordinary
            // nameable idents); the try blocks arrive as dedicated AST
            // variants (the keyword syntax, ADR-0030(6)).
            Ast::Box { head, items } if head == "catch" || head == "provide" => {
                self.lower_control_construct(head, items)
            }
            Ast::TryAnd { blocks } => self.lower_try_and(blocks),
            Ast::TryThenElse {
                try_block,
                then_block,
                else_block,
            } => self.lower_try_then_else(try_block, then_block, else_block.as_deref()),
            // Named clause literal in predicate position: a *definition*
            // (ADR-0022(e) as amended). It lowers to `Predicate::Define` — the
            // session clause store registers it when the machine runs the
            // predicate. A builtin-headed definition is rejected here (dispatch
            // checks builtins first, so it could never be reached);
            // `VALUE_HEAD_NAMES` collisions stay legal (those are value-box
            // heads, not callables). Expression-position named clauses keep
            // the inert data path in `lower_expr` — no registration, no
            // collision check there. The stored clause carries its head
            // (`head: Some(box(name, params))`, phase ④) so the store's
            // clause, its materialized value, and `predicate_value`'s Define arm
            // agree on the documented named shape.
            Ast::BoxClause(head, params, body) => {
                if builtins::HEAD_NAMES.contains(&head.as_str()) && !self.lint_mode {
                    return Err(LowerError::BuiltinHeadCollision {
                        head: head.clone(),
                        arity: params.len(),
                    });
                }
                let clause = self.lower_clause(ClauseHead::Named(head.clone()), params, body)?;
                self.register(head);
                let mut out: Vec<Predicate> = self.hoisted.drain(..).collect();
                out.push(Predicate::Define {
                    name: head.clone(),
                    clause,
                });
                Ok(out)
            }
            // Bare-head clause literal in predicate position: rejected — a bare
            // head has no (name, arity) store key (ADR-0022(e)); only the
            // catch handler consumes `err::` (as `Predicate::Catch`'s pattern).
            Ast::VarClause(_, _) => Err(LowerError::BareHeadDefinition),
            Ast::Box { head, items } => {
                if self.lint_mode
                    && head == "db.ident"
                    && let [arg] = items.as_slice()
                    && let Ast::Str(name) = &arg.node
                    && builtins::is_reserved(name)
                {
                    self.diagnostics.push(Diagnostic::warning(
                        item.span,
                        "reserved-shadow",
                        format!(
                            "db.ident claim {name:?} names the reserved vocabulary (ADR-0023(c))"
                        ),
                    ));
                }
                // The attr-headed datom pattern (ADR-0120, mechanism
                // ADR-0121): `db.datom(p)` with `p` an attr-headed box — and
                // `db.query` pattern lists with attr-headed members — lower
                // to the identical `db.datom/3` forms here; the runtime sees
                // only the three-arg call. Everything else is the generic
                // goal call below.
                if head == "db.datom" && items.len() == 1 {
                    let args = self.datom_pattern_args(
                        &items[0],
                        // Strict: the one-argument position has no other
                        // reading, so unknown and non-attr heads are load
                        // errors (ADR-0120).
                        true,
                    )?;
                    self.register(head);
                    let mut out: Vec<Predicate> = self.hoisted.drain(..).collect();
                    out.push(Predicate::Call {
                        head: head.to_string(),
                        args,
                    });
                    return Ok(out);
                }
                if head == "db.query" && items.len() == 2 {
                    if let Ast::List(members) = &items[1].node {
                        let out_term = self.lower_expr(&items[0])?;
                        let mut member_terms = Vec::with_capacity(members.len());
                        for member in members {
                            member_terms.push(self.lower_query_pattern_member(member)?);
                        }
                        self.register(head);
                        let mut out: Vec<Predicate> = self.hoisted.drain(..).collect();
                        out.push(Predicate::Call {
                            head: head.to_string(),
                            args: vec![
                                out_term,
                                Term::Box {
                                    head: crate::idents::LIST,
                                    items: member_terms,
                                },
                            ],
                        });
                        return Ok(out);
                    }
                    // A pattern list that is not a literal (a variable bound
                    // later) has nothing to classify statically — the generic
                    // arm lowers it as data and the unit-entry validation
                    // stays the strict gate (ADR-0041's "wrong heads throw").
                }
                let mut args = Vec::with_capacity(items.len());
                for arg in items {
                    args.push(self.lower_expr(arg)?);
                }
                self.register(head);
                let mut out: Vec<Predicate> = self.hoisted.drain(..).collect();
                out.push(Predicate::Call {
                    head: head.to_string(),
                    args,
                });
                Ok(out)
            }
            Ast::BinaryOp { op, lhs, rhs } if is_comparison(op) => {
                let l = self.lower_expr(lhs)?;
                let r = self.lower_expr(rhs)?;
                self.register(op);
                let mut out: Vec<Predicate> = self.hoisted.drain(..).collect();
                out.push(Predicate::Call {
                    head: op.to_string(),
                    args: vec![l, r],
                });
                Ok(out)
            }
            // Arithmetic as a whole item: the splat lift *is* the predicate (the
            // fresh output var is discarded).
            Ast::BinaryOp { .. } => {
                self.lower_expr(item)?;
                Ok(self.hoisted.drain(..).collect())
            }
            // Same for a predicate-position `@` (which errors if not over a call).
            Ast::PrefixOp { op, .. } if op == "@" => {
                self.lower_expr(item)?;
                Ok(self.hoisted.drain(..).collect())
            }
            // Any other prefix operator is a 1-arg call; the evaluator
            // rejects operator boxes that don't exist (language.md).
            Ast::PrefixOp { op, operand } => {
                let t = self.lower_expr(operand)?;
                self.register(op);
                let mut out: Vec<Predicate> = self.hoisted.drain(..).collect();
                out.push(Predicate::Call {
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

    /// ADR-0121's attr resolution — the single classification mechanism
    /// behind both admitted positions (ADR-0120). `head` is a datom-pattern
    /// candidate: `Some(id)` when the name resolves (ADR-0023, forward hit
    /// only — derivation is not recordedness) to a recorded ident whose
    /// entity is a recorded attr (`db.schema(db.attr())`); `None` when it is
    /// anything else. `strict` picks the failure surface: the `db.datom/1`
    /// argument has no other reading, so unknown and non-attr heads are
    /// load/define errors (ADR-0120's semantics as written); a `db.query`
    /// pattern-list member that is not a datom pattern stays data for the
    /// unit-entry validation (ADR-0041's "wrong heads throw", which filter
    /// patterns will extend — the disambiguation stays static at lowering,
    /// attr resolution wins).
    fn resolve_attr_head(
        &mut self,
        head: &str,
        strict: bool,
    ) -> Result<Option<uuid::Uuid>, LowerError> {
        let Some(id) = self.idents.resolve(head) else {
            if strict {
                if self.lint_mode {
                    let synthetic = self.register(head);
                    return Ok(Some(synthetic));
                }
                return Err(LowerError::AttrPatternUnknown {
                    head: head.to_string(),
                });
            }
            return Ok(None);
        };
        if self.attrs.contains(&id) {
            return Ok(Some(id));
        }
        if strict {
            if self.lint_mode {
                return Ok(Some(id));
            }
            return Err(LowerError::AttrPatternNotAttr {
                head: head.to_string(),
            });
        }
        Ok(None)
    }

    /// The attr-headed pattern's slots, entity-first value-last (ADR-0120's
    /// stated ADR-0006 exception): slot count 0–2, an absent slot a fresh
    /// unnamed variable (`db.datom(width())` ≡ `db.datom(_, width(), _)`),
    /// the slots ordinary patterns — the attr reading applies to the
    /// outermost head only, never recursively; a box-valued match sits in
    /// the value slot as today. Returns the three `db.datom/3` argument
    /// terms; the 0-item attr box rides in the middle exactly as the
    /// three-arg spelling writes it.
    fn datom_pattern_args(
        &mut self,
        pattern: &Spanned<Ast>,
        strict: bool,
    ) -> Result<Vec<Term>, LowerError> {
        let Ast::Box { head, items } = &pattern.node else {
            // Box-pattern heads are idents (ADR-0031): a variable or literal
            // argument is not a pattern — the head-wildcard shapes stay on
            // `db.datom/3`.
            return Err(LowerError::AttrPatternShape(
                "the pattern must be an attr-headed box (no head wildcards — those stay on db.datom/3)",
            ));
        };
        if items.len() > 2 {
            return Err(LowerError::AttrPatternShape(
                "an attr pattern has at most two slots: entity, then value",
            ));
        }
        let Some(attr_id) = self.resolve_attr_head(head, strict)? else {
            // Unreachable from both callers: strict resolution already
            // errored above; lenient callers route only resolved attrs here.
            return Err(LowerError::AttrPatternNotAttr {
                head: head.to_string(),
            });
        };
        self.register(head);
        let entity = match items.first() {
            Some(e) => self.lower_expr(e)?,
            None => self.fresh_unnamed(),
        };
        let value = match items.get(1) {
            Some(v) => self.lower_expr(v)?,
            None => self.fresh_unnamed(),
        };
        Ok(vec![
            entity,
            Term::Box {
                head: attr_id,
                items: Vec::new(),
            },
            value,
        ])
    }

    /// One `db.query` pattern-list member (ADR-0120): an attr-headed box
    /// reads as the datom pattern — the same lowering as `db.datom/1`'s
    /// argument, one mechanism in two positions (ADR-0121). A `db.datom`
    /// box is already canonical; anything else lowers as data and the
    /// unit-entry validation keeps its existing strictness (ADR-0041's
    /// "wrong heads and arities throw" — filter patterns extend that
    /// vocabulary, not this rewrite).
    fn lower_query_pattern_member(&mut self, member: &Spanned<Ast>) -> Result<Term, LowerError> {
        if let Ast::Box { head, .. } = &member.node {
            if head != "db.datom" && self.resolve_attr_head(head, false)?.is_some() {
                let args = self.datom_pattern_args(member, false)?;
                return Ok(Term::Box {
                    head: crate::idents::id("db.datom"),
                    items: args,
                });
            }
        }
        self.lower_expr(member)
    }

    /// Clause literal: parameters and body lower in a fresh scope (the
    /// clause's own variable namespace); the result is the [`Term::Clause`]
    /// data form with the head shape `head` asks for (for a predicate-position
    /// *named* clause the caller wraps it in a [`Predicate::Define`]).
    ///
    /// Splat hoists from parameter expressions belong to the clause
    /// (ADR-0013's innermost-enclosing-predicate rule applied to clause heads):
    /// they are captured locally — without disturbing hoists pending for the
    /// enclosing predicate — and fused to the **END of the stored body**, after
    /// all body predicates. Phase ③ supersedes the phase-② plan pin ("param-
    /// hoists run at call time, at the front of the body") with this
    /// placement; rationale:
    ///
    /// - **Subsumption.** For a normal call, params unify against
    ///   caller-bound args before the body runs; if the body doesn't rebind
    ///   the head-expression variables, the hoist computes the same thing at
    ///   the end. Ordering relative to the body only matters when the body
    ///   binds those variables (reverse mode) — and end placement is what
    ///   makes that work.
    /// - **New capability, relational reading.** `p(x + 1, y):: range.to(x,
    ///   1, 4) end, p(n, m)` now enumerates `(1, 2), (2, 3), (3, 4)` — the
    ///   head expression computes per solution after the body binds `x`.
    ///   Under front placement this threw `type_mismatch` on every
    ///   expression-head comprehension and every reverse-mode head.
    /// - **Effect-order edge, accepted.** With caller-unbound args, body
    ///   effects (logs, spliced definitions) now run *before* a head-
    ///   expression hoist throws, and `p(x + 1):: fail() end` with unbound
    ///   `x` now fails cleanly instead of throwing — the relational reading
    ///   (the clause's solutions are what fail or succeed; a head that never
    ///   computes throws only for solutions that reach it). This is the
    ///   reading ADR-0015(b) already takes for comprehension heads.
    ///
    /// (ADR-0013's clause-head application was never ADR-pinned — the front
    /// placement was a phase-② plan pin — so no ADR edit; this comment is
    /// the supersession record.)
    fn lower_clause(
        &mut self,
        head: ClauseHead,
        params: &[Spanned<Ast>],
        body: &[Spanned<Ast>],
    ) -> Result<Term, LowerError> {
        self.scopes.push(HashMap::new());
        self.stats.push(ScopeStats {
            clause: true,
            ..ScopeStats::default()
        });
        let saved_role = self.role;
        self.role = Some(OccRole::Head);
        // Lexical capture (ADR-0033): anonymous clause literals capture —
        // free names that resolve in the enclosing scopes alias them. The
        // capture walk stops at `named_boundary`, the scope depth of the
        // innermost enclosing NAMED definition (definitions are global and
        // environment-free: an inline literal inside a definition captures
        // the definition's locals, never the context the definition was
        // lowered in). Named and bare-head forms are definition-like and
        // never capture.
        let saved_boundary = self.named_boundary;
        let saved_capture = self.capture;
        let captures_base = self.captures.len();
        match head {
            ClauseHead::Anonymous => self.capture = true,
            ClauseHead::Named(_) | ClauseHead::Var(_) => {
                self.capture = false;
                // The pushed scope's index (len is already post-push).
                self.named_boundary = self.scopes.len() - 1;
            }
        }
        let hoist_base = self.hoisted.len();
        let mut pt = Vec::with_capacity(params.len());
        for p in params {
            pt.push(self.lower_expr(p)?);
        }
        // Capture exactly the hoists the parameters produced; anything
        // pending below `hoist_base` belongs to an enclosing predicate and stays
        // pending. The captured hoists fuse AFTER the body predicates (end
        // placement — see the doc comment above).
        let param_hoists: Vec<Predicate> = self.hoisted.drain(hoist_base..).collect();
        self.role = Some(OccRole::Body);
        let mut fused: Vec<Predicate> = Vec::new();
        for item in body {
            fused.extend(self.lower_goal_item(item)?);
        }
        fused.extend(param_hoists);
        self.scopes.pop();
        let stats = self.stats.pop().unwrap_or_default();
        self.role = saved_role;
        self.named_boundary = saved_boundary;
        self.capture = saved_capture;
        let capture_slots: Vec<Term> = self.capture_slots.drain(captures_base..).collect();
        let captures: Vec<Term> = self.captures.drain(captures_base..).collect();
        // The head term: `Some(box(name, params))` for named forms (the
        // documented `clause(name(params), predicates)` value shape), `Some(var)`
        // for bare-variable heads, `None` for anonymous forms.
        let head_term = match &head {
            ClauseHead::Named(name) => Some(Term::Box {
                head: self.register(name),
                items: pt.clone(),
            }),
            ClauseHead::Var(name) => Some(if name == "_" {
                self.fresh_unnamed()
            } else {
                self.named_var(name)
            }),
            ClauseHead::Anonymous => None,
        };
        self.diagnose_scope(&stats);
        Ok(Term::Clause {
            head: head_term.map(Box::new),
            params: pt,
            body: fused,
            capture_slots,
            captures,
        })
    }

    /// ADR-0014/0015: comprehensions are exact sugar — `[x for predicates]` ≡
    /// `@list.collect([x]:: predicates end)`: a fresh output var, an inline
    /// clause whose parameter list IS the binding slot(s) (ADR-0015 —
    /// clause-head slots, so expression heads work via `lower_clause`'s
    /// end-placed param hoists), and a splat-hoisted collect call. The hoist
    /// lands in `self.hoisted`, so the existing flush machinery gives the
    /// ADR-0014 rewrite for free: the collect call hoists immediately before
    /// the innermost enclosing predicate, sibling splats left-to-right, nested
    /// splats innermost-first, and a comprehension nested inside another
    /// splat composes without new rules.
    ///
    /// **Free variables capture** (ADR-0033): the desugared clause literal
    /// is anonymous, so its free names resolve through the enclosing scopes
    /// (down to `named_boundary`) and record (slot, caller term) pairs —
    /// `y = 5, l = [x for ok(), x = y]` collects `[5]`. This is exactly
    /// ADR-0014's original prose ("the body predicates see exactly the
    /// enclosing scope at the point of use"), which the interim plan pin
    /// (clause-local bodies) superseded and this ADR restores. Call time
    /// aliases slot ↔ caller term, so the collect/call alpha-renames need
    /// no skip set: the clause stays self-contained (slots rename with the
    /// tree; caller terms never rename).
    fn lower_comprehension(
        &mut self,
        bindings: &[Spanned<Ast>],
        predicates: &[Spanned<Ast>],
        collect_head: &'static str,
    ) -> Result<Term, LowerError> {
        let out = self.fresh_unnamed();
        let clause = self.lower_clause(ClauseHead::Anonymous, bindings, predicates)?;
        self.register(collect_head);
        self.hoisted.push(Predicate::Call {
            head: collect_head.to_string(),
            args: vec![out.clone(), clause],
        });
        Ok(out)
    }

    /// Predicate-position control-construct dispatch: `catch(handler,
    /// [body...])` and `provide(handler, [body...])` (language.md § Dynamic
    /// Scope). The try blocks arrive as AST variants via
    /// [`Lowerer::lower_try_and`] / [`Lowerer::lower_try_then_else`].
    fn lower_control_construct(
        &mut self,
        head: &str,
        items: &[Spanned<Ast>],
    ) -> Result<Vec<Predicate>, LowerError> {
        if head == "catch" {
            return self.lower_catch(items);
        }
        if head == "provide" {
            return self.lower_provide(items);
        }
        unreachable!("only catch/provide reach lower_control_construct")
    }

    /// Lower a set of block bodies (each a list of predicate items) in the
    /// CURRENT scope — blocks share the enclosing scope (their variables
    /// co-refer with surrounding predicates, unlike clause bodies).
    fn lower_blocks(
        &mut self,
        blocks: &[Vec<Spanned<Ast>>],
    ) -> Result<Vec<Vec<Predicate>>, LowerError> {
        blocks
            .iter()
            .map(|block| {
                let mut predicates = Vec::with_capacity(block.len());
                for item in block {
                    predicates.extend(self.lower_goal_item(item)?);
                }
                Ok(predicates)
            })
            .collect()
    }

    /// `try B1 and B2 end` (ADR-0030(6)) — sequential conjunction (the
    /// ADR-0022(b) documented simplification — the ADR-0011 concurrent
    /// version lands over the same kernel later): concatenate in order (the
    /// machine's Conj arm splices elementwise; a flat vector is the same
    /// predicate sequence a clause body would carry).
    fn lower_try_and(
        &mut self,
        blocks: &[Vec<Spanned<Ast>>],
    ) -> Result<Vec<Predicate>, LowerError> {
        let lowered = self.lower_blocks(blocks)?;
        Ok(lowered.into_iter().flatten().collect())
    }

    /// `try B1 then B2 [else B3] end` (ADR-0030(6)) — the soft-cut
    /// conditional producing [`Predicate::IfElse`]. The else-less form
    /// lowers to an empty else block: try failure yields zero solutions.
    fn lower_try_then_else(
        &mut self,
        try_block: &[Spanned<Ast>],
        then_block: &[Spanned<Ast>],
        else_block: Option<&[Spanned<Ast>]>,
    ) -> Result<Vec<Predicate>, LowerError> {
        let blocks = vec![try_block.to_vec(), then_block.to_vec()];
        let mut lowered = self.lower_blocks(&blocks)?;
        let else_predicates = match else_block {
            Some(else_items) => {
                let mut predicates = Vec::with_capacity(else_items.len());
                for item in else_items {
                    predicates.extend(self.lower_goal_item(item)?);
                }
                predicates
            }
            None => Vec::new(),
        };
        let then_predicates = lowered.pop().expect("2 blocks");
        let try_predicates = lowered.pop().expect("2 blocks");
        Ok(vec![Predicate::IfElse {
            try_predicates,
            then_predicates,
            else_predicates,
        }])
    }

    /// Predicate-position `catch(handler, [body...])` (language.md § Dynamic
    /// Scope & Nonlocal Flow, ADR-0022(g)/(h)): the handler is a headful
    /// clause literal (`bar(message):: ... end`) or a bare variable (`err::
    /// ... end` — the ADR-0016 catch-all); the body is a list literal.
    /// **Nothing pushes a scope**: the head pattern, the handler body, and
    /// the catch body all lower in the CURRENT scope (the IfElse-blocks
    /// precedent, not the clause-body precedent — the pinned v1
    /// handler-scope stance). One scope across handler head, handler body,
    /// catch body, and the enclosing predicates: pattern variables are ordinary
    /// enclosing-scope variables, visible to the handler body, to the predicates
    /// after the catch block, and to the REPL solution line. A headless
    /// (anonymous `[params]::`) handler is a [`LowerError::CatchShape`] —
    /// there is no head pattern to unify against (matching is unification
    /// on the thrown value, ADR-0016 §7; a param list is not a pattern).
    /// Malformed forms (wrong arity, non-list body, non-clause handler) are
    /// likewise [`LowerError::CatchShape`]. A splat hoist raised while
    /// lowering the head pattern flushes before the catch predicate (the
    /// ordinary predicate-item flush).
    fn lower_catch(&mut self, items: &[Spanned<Ast>]) -> Result<Vec<Predicate>, LowerError> {
        let malformed = || LowerError::CatchShape("catch expects catch(handler, [body...])");
        if items.len() != 2 {
            return Err(malformed());
        }
        // Item 0: the handler — head pattern + handler body, current scope.
        let (pattern, handler_body) = match &items[0].node {
            Ast::BoxClause(head, params, body) => {
                let head_id = self.register(head);
                let mut pat_items = Vec::with_capacity(params.len());
                for p in params {
                    pat_items.push(self.lower_expr(p)?);
                }
                let mut hb = Vec::new();
                for item in body {
                    hb.extend(self.lower_goal_item(item)?);
                }
                (
                    Term::Box {
                        head: head_id,
                        items: pat_items,
                    },
                    hb,
                )
            }
            Ast::VarClause(name, body) => {
                let pattern = if name == "_" {
                    self.fresh_unnamed()
                } else {
                    let head_span = Span {
                        start: items[0].span.start,
                        end: items[0].span.start + name.len(),
                    };
                    self.named_var_at(name, Some(head_span))
                };
                let mut hb = Vec::new();
                for item in body {
                    hb.extend(self.lower_goal_item(item)?);
                }
                (pattern, hb)
            }
            Ast::ListClause(_, _) => {
                return Err(LowerError::CatchShape(
                    "catch handler needs a head pattern (headful clause or bare variable)",
                ));
            }
            _ => return Err(malformed()),
        };
        // Item 1: the catch body — a list literal, elements lower as predicate
        // items in the current scope.
        let Ast::List(body_items) = &items[1].node else {
            return Err(LowerError::CatchShape("catch body must be a list literal"));
        };
        let mut body = Vec::with_capacity(body_items.len());
        for g in body_items {
            body.extend(self.lower_goal_item(g)?);
        }
        // Flush any hoists the head pattern raised before the catch predicate
        // (lower_goal_item drains per item everywhere else; the pattern is
        // the one term-shaped lowering here).
        let mut out: Vec<Predicate> = self.hoisted.drain(..).collect();
        out.push(Predicate::Catch {
            pattern,
            handler_body,
            body,
        });
        Ok(out)
    }

    /// Predicate-position `provide(handler, [body...])` (language.md § Dynamic
    /// Scope, ADR-0034/0044) — the send-side mirror of [`Self::lower_catch`]:
    /// the handler is a headful clause literal (`foo(result, input):: ... end`)
    /// or a bare variable (`h:: ... end` — the catch-all provide); the body is
    /// a list literal. **Nothing pushes a scope** (the catch handler-scope
    /// pin): the head pattern, the handler body, and the provide body all
    /// lower in the CURRENT scope, so pattern variables co-refer with the
    /// provide body's and the enclosing predicates' variables. A headless
    /// (anonymous `[params]::`) handler is a [`LowerError::ProvideShape`] —
    /// there is no head pattern to unify against. Malformed forms (wrong
    /// arity, non-list body, non-clause handler) are likewise
    /// [`LowerError::ProvideShape`]. A splat hoist raised while lowering the
    /// head pattern flushes before the provide predicate (the catch
    /// precedent).
    fn lower_provide(&mut self, items: &[Spanned<Ast>]) -> Result<Vec<Predicate>, LowerError> {
        let malformed = || LowerError::ProvideShape("provide expects provide(handler, [body...])");
        if items.len() != 2 {
            return Err(malformed());
        }
        // Item 0: the handler — head pattern + handler body, current scope.
        let (pattern, handler_body) = match &items[0].node {
            Ast::BoxClause(head, params, body) => {
                let head_id = self.register(head);
                let mut pat_items = Vec::with_capacity(params.len());
                for p in params {
                    pat_items.push(self.lower_expr(p)?);
                }
                let mut hb = Vec::new();
                for item in body {
                    hb.extend(self.lower_goal_item(item)?);
                }
                (
                    Term::Box {
                        head: head_id,
                        items: pat_items,
                    },
                    hb,
                )
            }
            Ast::VarClause(name, body) => {
                let pattern = if name == "_" {
                    self.fresh_unnamed()
                } else {
                    let head_span = Span {
                        start: items[0].span.start,
                        end: items[0].span.start + name.len(),
                    };
                    self.named_var_at(name, Some(head_span))
                };
                let mut hb = Vec::new();
                for item in body {
                    hb.extend(self.lower_goal_item(item)?);
                }
                (pattern, hb)
            }
            Ast::ListClause(_, _) => {
                return Err(LowerError::ProvideShape(
                    "provide handler needs a head pattern (headful clause or bare variable)",
                ));
            }
            _ => return Err(malformed()),
        };
        // Item 1: the provide body — a list literal, elements lower as
        // predicate items in the current scope. This body's execution IS the
        // receiver's dynamic extent (ADR-0044 decision 2).
        let Ast::List(body_items) = &items[1].node else {
            return Err(LowerError::ProvideShape(
                "provide body must be a list literal",
            ));
        };
        let mut body = Vec::with_capacity(body_items.len());
        for g in body_items {
            body.extend(self.lower_goal_item(g)?);
        }
        // Flush any hoists the head pattern raised before the provide
        // predicate (the catch arm's flush).
        let mut out: Vec<Predicate> = self.hoisted.drain(..).collect();
        out.push(Predicate::Provide {
            pattern,
            handler_body,
            body,
        });
        Ok(out)
    }
}

fn is_comparison(op: &str) -> bool {
    matches!(op, "=" | "==" | "!=" | "<" | ">" | "<=" | ">=")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_top;

    fn lower_src(src: &str) -> Result<(Predicate, Vec<(String, VarId)>), LowerError> {
        let items = parse_top(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e:?}"));
        let mut idents = Idents::new();
        lower(&items, &mut idents)
    }

    fn flat(predicates: &[Predicate]) -> Vec<Predicate> {
        // unfold the top-level Conj for positional assertions
        let mut out = Vec::new();
        for g in predicates {
            match g {
                Predicate::Conj(gs) => out.extend(gs.clone()),
                other => out.push(other.clone()),
            }
        }
        out
    }

    #[test]
    fn arith_splat_hoists_output_first() {
        // `a + b` ≡ @+(a, b): hoist +(t, a, b); no enclosing predicate, so the
        // hoist is the whole predicate (ADR-0013 / ADR-0012)
        let predicates = flat(&[lower_src("a + b").unwrap().0]);
        assert_eq!(predicates.len(), 1);
        match &predicates[0] {
            Predicate::Call { head, args } => {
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
        let predicates = flat(&[lower_src("a + b * c").unwrap().0]);
        let heads: Vec<&str> = predicates
            .iter()
            .map(|g| match g {
                Predicate::Call { head, .. } => head.as_str(),
                other => panic!("unexpected predicate {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["*", "+"]);
        match &predicates[1] {
            Predicate::Call { args, .. } => {
                // +(t2, a, t1): rhs is the multiplication's fresh output
                assert!(matches!(&args[2], Term::Var { name: None, .. }));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn general_splat_hoists_before_enclosing_call() {
        // foo(1, @bar(2)) → bar(t, 2), foo(1, t)
        let predicates = flat(&[lower_src("foo(1, @bar(2))").unwrap().0]);
        let heads: Vec<&str> = predicates
            .iter()
            .map(|g| match g {
                Predicate::Call { head, .. } => head.as_str(),
                other => panic!("unexpected predicate {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["bar", "foo"]);
        match &predicates[1] {
            Predicate::Call { args, .. } => {
                assert!(matches!(&args[1], Term::Var { name: None, .. }));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn comparisons_lower_to_two_arg_calls() {
        let predicates = flat(&[lower_src("x < y").unwrap().0]);
        match &predicates[0] {
            Predicate::Call { head, args } => {
                assert_eq!(head, "<");
                assert_eq!(args.len(), 2);
            }
            other => panic!("unexpected predicate {other:?}"),
        }
        // `=` is the unification predicate, no output var
        let (predicate, named) = lower_src("x = 1 + 2").unwrap();
        let predicates = flat(&[predicate]);
        let heads: Vec<&str> = predicates
            .iter()
            .map(|g| match g {
                Predicate::Call { head, .. } => head.as_str(),
                other => panic!("unexpected predicate {other:?}"),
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
    fn comprehension_lowers_to_the_collect_desugaring() {
        // ADR-0014: `[x for predicates]` ≡ @list.collect([x]:: predicates end) — a
        // fresh output var, the hoisted collect call, the binding as the
        // clause's single param
        let (predicate, named) = lower_src("list = [x for predicate(y), another(x, y)]").unwrap();
        assert_eq!(
            named.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            vec!["list"],
            "the comprehension's fresh output var is unnamed"
        );
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 2);
        let Predicate::Call { head, args } = &predicates[0] else {
            panic!("expected the collect hoist, got {:?}", predicates[0])
        };
        assert_eq!(head, "list.collect");
        assert_eq!(args.len(), 2);
        assert!(matches!(&args[0], Term::Var { name: None, .. }));
        let Term::Clause { params, body, .. } = &args[1] else {
            panic!("expected the inline clause")
        };
        assert_eq!(params.len(), 1, "the binding IS the head slot (ADR-0015)");
        assert!(matches!(&params[0], Term::Var { name: Some(n), .. } if n == "x"));
        assert_eq!(body.len(), 2);
        assert!(matches!(&body[0], Predicate::Call { head, .. } if head == "predicate"));
        assert!(matches!(&body[1], Predicate::Call { head, .. } if head == "another"));
        assert!(
            matches!(&predicates[1], Predicate::Call { head, args } if head == "=" && args.len() == 2)
        );
        // set form: map.collect with a 1-param clause
        let (predicate, _) = lower_src("s = {x for predicate(x)}").unwrap();
        let predicates = flat(&[predicate]);
        let Predicate::Call { head, args } = &predicates[0] else {
            panic!("expected the collect hoist")
        };
        assert_eq!(head, "map.collect");
        let Term::Clause { params, .. } = &args[1] else {
            panic!("expected the inline clause")
        };
        assert_eq!(params.len(), 1);
        // pair form: map.collect with a 2-param clause (ADR-0005's pair
        // binding = the two-parameter inline clause)
        let (predicate, _) = lower_src("m = {k => v for predicate(k)}").unwrap();
        let predicates = flat(&[predicate]);
        let Predicate::Call { head, args } = &predicates[0] else {
            panic!("expected the collect hoist")
        };
        assert_eq!(head, "map.collect");
        let Term::Clause { params, .. } = &args[1] else {
            panic!("expected the inline clause")
        };
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn comprehension_free_variables_capture_the_enclosing_scope() {
        // ADR-0033: a free name in an anonymous clause body that resolves in
        // the enclosing scope captures it — the lowered clause records a
        // (slot, caller term) pair, and the body co-refers with the caller's
        // variable through the slot. `y = 5, l = [x for ok(), x = y]`
        // collects [5], not [_].
        let (predicate, named) = lower_src("y = 5, l = [x for ok(), x = y]").unwrap();
        let top_y = &named.iter().find(|(n, _)| n == "y").expect("top-level y").1;
        let predicates = flat(&[predicate]);
        let Predicate::Call { args, .. } = &predicates[1] else {
            panic!("expected the collect hoist")
        };
        let Term::Clause {
            body,
            capture_slots,
            captures,
            ..
        } = &args[1]
        else {
            panic!("expected the inline clause")
        };
        // The capture pair: slot (clause-owned, named y) + caller term (the
        // top-level y's VarId).
        assert_eq!(capture_slots.len(), 1, "one capture: y");
        let Term::Var {
            id: slot_y,
            name: slot_name,
        } = &capture_slots[0]
        else {
            panic!("expected a slot var")
        };
        assert_eq!(slot_name.as_deref(), Some("y"));
        let Term::Var { id: caller_y, .. } = &captures[0] else {
            panic!("expected a caller term")
        };
        assert_eq!(caller_y, top_y, "the caller term is the enclosing y");
        // The body co-refers with the SLOT (the collect renames slots with
        // the tree; the caller terms never rename).
        let Predicate::Call { args, .. } = &body[1] else {
            panic!("expected =(x, y)")
        };
        let Term::Var { id: body_y, .. } = &args[1] else {
            panic!("expected a var")
        };
        assert_eq!(body_y, slot_y, "the body's y is the capture slot");
    }

    #[test]
    fn head_expression_comprehension_has_the_range_goal_before_the_hoist() {
        // `[n * n for range.to(n, 1, 4)]`: the binding is a clause-head
        // slot; the head expression's splat hoist *(t, n, n) fuses AFTER
        // the body predicates (end placement) — the item-1 regression that makes
        // expression heads computable in reverse
        let (predicate, _) = lower_src("l = [n * n for range.to(n, 1, 4)]").unwrap();
        let predicates = flat(&[predicate]);
        let Predicate::Call { args, .. } = &predicates[0] else {
            panic!("expected the collect hoist")
        };
        let Term::Clause { params, body, .. } = &args[1] else {
            panic!("expected the inline clause")
        };
        assert_eq!(params.len(), 1);
        let heads: Vec<&str> = body
            .iter()
            .map(|g| match g {
                Predicate::Call { head, .. } => head.as_str(),
                other => panic!("unexpected predicate {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["range.to", "*"]);
    }

    #[test]
    fn clause_head_reverse_mode_stores_body_before_hoist() {
        // item 1: `p(x + 1, y):: range.to(x, 1, 3) end` stores range.to
        // AHEAD of the head-expression hoist +(t, x, 1)
        let (predicate, _) = lower_src("p(x + 1, y):: range.to(x, 1, 3) end").unwrap();
        let predicates = flat(&[predicate]);
        let Predicate::Define { clause, .. } = &predicates[0] else {
            panic!("expected Define")
        };
        let Term::Clause { body, .. } = clause else {
            panic!("Define carries Term::Clause")
        };
        let heads: Vec<&str> = body
            .iter()
            .map(|g| match g {
                Predicate::Call { head, .. } => head.as_str(),
                other => panic!("unexpected predicate {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["range.to", "+"]);
    }

    #[test]
    fn control_constructs_lower_in_the_current_scope() {
        // try/and ≡ sequential conjunction: the blocks' predicates concatenate
        // in order
        let (predicate, _) = lower_src("try a = 1 and b = 2 end").unwrap();
        let predicates = flat(&[predicate]);
        let heads: Vec<&str> = predicates
            .iter()
            .map(|g| match g {
                Predicate::Call { head, .. } => head.as_str(),
                other => panic!("unexpected predicate {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["=", "="]);
        // blocks share the enclosing scope: the x in the second block is
        // the TOP-LEVEL x (one VarId across blocks and the enclosing predicate)
        let (predicate, named) = lower_src("x = 0, try x = 1 and y = x end").unwrap();
        let top_x = &named.iter().find(|(n, _)| n == "x").expect("top x").1;
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 3);
        let Predicate::Call { args, .. } = &predicates[2] else {
            panic!("expected =(y, x)")
        };
        let Term::Var { id: block_x, .. } = &args[1] else {
            panic!("expected a var")
        };
        assert_eq!(block_x, top_x);
        // try/then/else → Predicate::IfElse with three lowered blocks
        let (predicate, _) = lower_src("try a = 1 then b = 2 else c = 3 end").unwrap();
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 1);
        let Predicate::IfElse {
            try_predicates,
            then_predicates,
            else_predicates,
        } = &predicates[0]
        else {
            panic!("expected IfElse, got {:?}", predicates[0])
        };
        assert_eq!(try_predicates.len(), 1);
        assert_eq!(then_predicates.len(), 1);
        assert_eq!(else_predicates.len(), 1);
    }

    #[test]
    fn try_blocks_lower_and_expression_position_is_rejected() {
        // ADR-0030(6): the keyword blocks replace the retired call forms.
        let (predicate, _) = lower_src("try ok() then b = 2 else c = 3 end").unwrap();
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 1);
        let Predicate::IfElse {
            try_predicates,
            then_predicates,
            else_predicates,
        } = &predicates[0]
        else {
            panic!("expected IfElse, got {:?}", predicates[0])
        };
        assert_eq!(try_predicates.len(), 1);
        assert_eq!(then_predicates.len(), 1);
        assert_eq!(else_predicates.len(), 1);
        // else-less form: empty else block — try failure yields zero solutions
        let (predicate, _) = lower_src("try ok() then b = 2 end").unwrap();
        let predicates = flat(&[predicate]);
        let Predicate::IfElse {
            else_predicates, ..
        } = &predicates[0]
        else {
            panic!("expected IfElse, got {:?}", predicates[0])
        };
        assert!(else_predicates.is_empty());
        // try/and: flat sequential conjunction
        let (predicate, _) = lower_src("try a = 1 and b = 2 end").unwrap();
        assert_eq!(flat(&[predicate]).len(), 2);
        // expression position is a lowering error
        assert_eq!(
            lower_src("foo(try a and b end)").unwrap_err(),
            LowerError::ControlConstructPosition
        );
        // the retired call heads are ordinary idents now: no claim, no shape check
        assert!(lower_src("try_and(ok(), [b = 2])").is_ok());
    }

    #[test]
    fn comprehension_nested_in_a_splat_hoists_before_the_enclosing_call() {
        // ADR-0014 composition: foo([x for ok()]) → the collect hoists
        // before foo's call (ADR-0013's textual, innermost-first order —
        // no new lowering rules)
        let (predicate, _) = lower_src("foo([x for ok()])").unwrap();
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 2);
        assert!(matches!(&predicates[0], Predicate::Call { head, .. } if head == "list.collect"));
        assert!(matches!(&predicates[1], Predicate::Call { head, .. } if head == "foo"));
    }

    #[test]
    fn expression_position_control_constructs_stay_inert_boxes() {
        // apply, try_and, try_then_else in expression position are ordinary
        // boxes (legal data, never dispatched — apply is a runtime builtin,
        // so ITS expression-position form must stay a box too). ADR-0030(6)
        // retired the try call forms as SYNTAX: these spellings are ordinary
        // boxes now (the serialization shapes), inert in expression position
        // and ordinary unresolvable calls in predicate position; the keyword
        // blocks are the constructs and reject expression position at
        // lowering (see try_blocks_lower_and_expression_position_is_rejected)
        for src in [
            "x = apply([1], ok())",
            "x = try_and([ok()], [ok()])",
            "x = try_then_else([ok()], [ok()], [ok()])",
        ] {
            let items = parse_top(src).unwrap();
            let mut idents = Idents::new();
            // the predicate-position lowering of `x = ...` — the rhs goes through
            // lower_expr; assert it produces an = call over a Box term
            let (predicate, _) = lower(&items, &mut idents).unwrap();
            let predicates = flat(&[predicate]);
            let Predicate::Call { head, args } = &predicates[predicates.len() - 1] else {
                panic!("expected = call")
            };
            assert_eq!(head, "=");
            assert!(
                matches!(&args[1], Term::Box { .. }),
                "{src}: rhs must stay a Box term, got {:?}",
                args[1]
            );
        }
    }

    #[test]
    fn new_builtin_heads_reject_definitions() {
        // every builtin head is in HEAD_NAMES → the collision check fires
        for (src, head, arity) in [
            ("try_and(x, y):: ok() end", "try_and", 2),
            ("try_then_else(x, y, z):: ok() end", "try_then_else", 3),
            ("apply(x, y):: ok() end", "apply", 2),
            ("list.collect(x, y):: ok() end", "list.collect", 2),
            ("list.count(x, y):: ok() end", "list.count", 2),
            ("map.collect(x, y):: ok() end", "map.collect", 2),
            ("string.concat(x, y, z):: ok() end", "string.concat", 3),
            ("string.display(x, y):: ok() end", "string.display", 2),
            (
                "string.utf8.encode(x, y):: ok() end",
                "string.utf8.encode",
                2,
            ),
            (
                "string.utf8.decode(x, y):: ok() end",
                "string.utf8.decode",
                2,
            ),
            // the command vocabulary's generic write (T4.2, ADR-0049): a
            // user clause on a command head could split-brain the effect —
            // policy interposition is a provide's job, never a definition's
            ("db.transact(tx, ts):: fail() end", "db.transact", 2),
            ("db.retract(tx, ts):: fail() end", "db.retract", 2),
        ] {
            let err = lower_src(src).unwrap_err();
            assert_eq!(
                err,
                LowerError::BuiltinHeadCollision {
                    head: head.into(),
                    arity
                },
                "{src}"
            );
        }
        // the migrated test.* heads are un-reserved (ADR-0025's Tier-M
        // migration): a session definition lowers to Predicate::Define and
        // shadows the glossary clause per the dispatch precedence
        let (predicate, _) = lower_src("test.ok(x):: ok() end").unwrap();
        assert!(matches!(predicate, Predicate::Conj(_)));
    }

    #[test]
    fn float_literals_lower() {
        // ADR-0026: the phase-① deferral is retired — `Ast::Float` lowers to
        // `Term::Float` (NaN canonicalizes at construction, so `-nan` in
        // source and `nan` carry the same value once materialized)
        let (predicate, _) = lower_src("x = 1.5").unwrap();
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 1);
        assert!(matches!(
            &predicates[0],
            Predicate::Call { head, args }
                if head == "=" && matches!(args[1], Term::Float(f) if f == 1.5)
        ));
        // negative floats fold at parse; lowering is uniform
        let (predicate, _) = lower_src("x = -1.5").unwrap();
        assert!(matches!(
            &flat(&[predicate])[0],
            Predicate::Call { args, .. } if matches!(args[1], Term::Float(_))
        ));
        // expression position (a call argument)
        let (predicate, _) = lower_src("foo(1.5)").unwrap();
        assert!(matches!(
            &flat(&[predicate])[0],
            Predicate::Call { args, .. } if matches!(args[0], Term::Float(_))
        ));
    }

    #[test]
    fn bytes_literals_lower() {
        // ADR-0027: `Ast::Bytes` lowers to `Term::Bytes` — every parsed
        // literal now reaches the machine (the deferral variant is gone)
        let (predicate, _) = lower_src("x = $A9F4_F00F").unwrap();
        assert!(matches!(
            &flat(&[predicate])[0],
            Predicate::Call { head, args }
                if head == "=" && matches!(&args[1], Term::Bytes(b) if *b == [0xA9, 0xF4, 0xF0, 0x0F])
        ));
        // empty bytes: `$` alone
        let (predicate, _) = lower_src("x = $").unwrap();
        assert!(matches!(
            &flat(&[predicate])[0],
            Predicate::Call { args, .. } if matches!(&args[1], Term::Bytes(b) if b.is_empty())
        ));
    }

    #[test]
    fn wave2_diagnostics_ride_the_lowerer_side_channel() {
        let items = parse_top("[out, unused]:: out = 1, helper(single) end").unwrap();
        let mut idents = Idents::new();
        let (_, _, diags) = lower_with_diagnostics(&items, &mut idents).unwrap();
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "singleton-var" && d.message.contains("single")),
            "{diags:?}"
        );
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "unused-param" && d.message.contains("unused")),
            "{diags:?}"
        );
        // the side-channel never replaces the lowered result
        let (_, _, d2) = lower_with_diagnostics(&items, &mut Idents::new()).unwrap();
        assert_eq!(diags, d2);
    }

    #[test]
    fn unary_minus_splat_hoists_negation() {
        // ADR-0026(9): prefix `-` over a non-literal is the output-first
        // negation call, splat-hoisted ahead of the enclosing predicate (the
        // infix ADR-0013 sugar extended to prefix; the inert `-(y)` box
        // stance is retired)
        let (predicate, _) = lower_src("z = -y").unwrap();
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 2);
        assert!(matches!(
            &predicates[0],
            Predicate::Call { head, args }
                if head == "-" && args.len() == 2 && matches!(args[1], Term::Var { .. })
        ));
        assert!(matches!(&predicates[1], Predicate::Call { head, .. } if head == "="));
        // literals fold instead — no hoist
        let (predicate, _) = lower_src("z = -1.5").unwrap();
        assert_eq!(flat(&[predicate]).len(), 1);
    }

    #[test]
    fn splat_over_a_non_call_is_a_lowering_error() {
        let err = lower_src("foo(@x)").unwrap_err();
        assert_eq!(err, LowerError::SplatNotACall);
    }

    #[test]
    fn clause_literals_lower_inert_with_fresh_scope() {
        let (predicate, named) = lower_src("[out, min, max]:: out >= min end").unwrap();
        let predicates = flat(&[predicate]);
        // the clause is data: no predicate, no named top-level vars
        assert!(predicates.is_empty());
        assert!(named.is_empty());
        // the term itself is a Clause with the body predicate
        let items = parse_top("[out, min, max]:: out >= min end").unwrap();
        let mut idents = Idents::new();
        let t = lower_term(&items[0], &mut idents).unwrap();
        let Term::Clause {
            head, params, body, ..
        } = t
        else {
            panic!("expected a clause term")
        };
        assert_eq!(head, None, "anonymous clause literals stay headless");
        assert_eq!(params.len(), 3);
        assert_eq!(body.len(), 1);
        match &body[0] {
            Predicate::Call { head, args } => {
                assert_eq!(head, ">=");
                assert_eq!(args.len(), 2);
            }
            other => panic!("unexpected predicate {other:?}"),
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
        let (predicate, named) = lower_src("double(x, y):: y = x + x end").unwrap();
        // the definition contributes no named top-level vars (clause scope)
        assert!(named.is_empty());
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 1);
        let Predicate::Define { name, clause } = &predicates[0] else {
            panic!("expected Define, got {:?}", predicates[0])
        };
        assert_eq!(name, "double");
        let Term::Clause {
            head, params, body, ..
        } = clause
        else {
            panic!("Define carries Term::Clause")
        };
        // phase ④: the stored definition carries its head
        // (Some(box(double, [x, y]))) — the documented named value shape.
        let Some(h) = head else {
            panic!("Define clause carries a head")
        };
        assert_eq!(
            *h,
            Box::new(Term::Box {
                head: crate::idents::id("double"),
                items: params.clone(),
            })
        );
        assert_eq!(params.len(), 2);
        // `y = x + x` lowers with its splat hoist inside the body: +(t, x, x)
        // then =(y, t)
        assert_eq!(body.len(), 2);
        assert!(
            matches!(&body[0], Predicate::Call { head, args } if head == "+" && args.len() == 3)
        );
        assert!(
            matches!(&body[1], Predicate::Call { head, args } if head == "=" && args.len() == 2)
        );
    }

    #[test]
    fn expression_position_named_clause_stays_inert_data() {
        // `apply([1], double(x, y):: y = x + x end)`: the clause arg is a
        // clause box — no Define in the predicates, no registration, no collision
        // check (a `log`-headed clause *value* stays legal data)
        let (predicate, named) = lower_src("apply([1], double(x, y):: y = x + x end)").unwrap();
        assert!(named.is_empty());
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 1);
        let Predicate::Call { head, args } = &predicates[0] else {
            panic!("expected Call, got {:?}", predicates[0])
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
        // the range heads are builtin heads too (they dispatch as predicates)
        let err = lower_src("range.to(x):: ok() end").unwrap_err();
        assert!(matches!(err, LowerError::BuiltinHeadCollision { .. }));
    }

    #[test]
    fn value_head_definition_is_allowed() {
        // `VALUE_HEAD_NAMES` are value-box heads, not callables: no builtin
        // dispatches them, so a definition there can't be shadowed
        let (predicate, _) = lower_src("clause(x):: ok() end").unwrap();
        let predicates = flat(&[predicate]);
        assert!(matches!(&predicates[0], Predicate::Define { name, .. } if name == "clause"));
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
        let (predicate, named) = lower_src("p(x + 1):: end").unwrap();
        assert!(named.is_empty());
        let predicates = flat(&[predicate]);
        let Predicate::Define { clause, .. } = &predicates[0] else {
            panic!("expected Define, got {:?}", predicates[0])
        };
        let Term::Clause { body, .. } = clause else {
            panic!("Define carries Term::Clause")
        };
        assert_eq!(body.len(), 1);
        assert!(
            matches!(&body[0], Predicate::Call { head, args } if head == "+" && args.len() == 3)
        );
        // non-empty body: the hoist is fused at the END, after the body
        // items (phase ③'s supersession of the phase-② front placement —
        // this is what lets head expressions run in reverse; the machine
        // tests prove the observable behavior is unchanged for normal
        // calls, since params unify before the body either way)
        let (predicate, _) = lower_src("p(x + 1):: q(x) end").unwrap();
        let predicates = flat(&[predicate]);
        let Predicate::Define { clause, .. } = &predicates[0] else {
            panic!("expected Define, got {:?}", predicates[0])
        };
        let Term::Clause { body, .. } = clause else {
            panic!("Define carries Term::Clause")
        };
        let heads: Vec<&str> = body
            .iter()
            .map(|g| match g {
                Predicate::Call { head, .. } => head.as_str(),
                other => panic!("unexpected predicate {other:?}"),
            })
            .collect();
        assert_eq!(heads, vec!["q", "+"]);
    }

    #[test]
    fn param_hoists_do_not_capture_pending_enclosing_hoists() {
        // the index-based capture: a splat hoist pending for the ENCLOSING
        // predicate stays pending (it hoists before foo's call, per ADR-0013);
        // only the clause's own param hoist moves into the clause
        let (predicate, _) = lower_src("foo(1 + 2, p(x + 1):: end)").unwrap();
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 2);
        assert!(matches!(&predicates[0], Predicate::Call { head, .. } if head == "+"));
        let Predicate::Call { head, args } = &predicates[1] else {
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

    // ---- Phase ④: catch lowering + headful clause values ----

    #[test]
    fn catch_lowers_to_the_catch_goal_in_the_current_scope() {
        // the handler head pattern is the folded box; handler body + catch
        // body + enclosing predicate share the enclosing scope (the pinned
        // handler-scope stance — a shared var has ONE VarId across all of
        // them)
        let (predicate, named) = lower_src("catch(bar(m):: y = m end, [x = m, log(m)])").unwrap();
        let top_m = &named
            .iter()
            .find(|(n, _)| n == "m")
            .expect("m is named (top-level scope)")
            .1;
        let predicates = flat(&[predicate]);
        assert_eq!(predicates.len(), 1);
        let Predicate::Catch {
            pattern,
            handler_body,
            body,
        } = &predicates[0]
        else {
            panic!("expected Predicate::Catch, got {:?}", predicates[0])
        };
        assert_eq!(
            pattern,
            &Term::Box {
                head: crate::idents::id("bar"),
                items: vec![Term::Var {
                    name: Some("m".into()),
                    id: top_m.clone()
                }]
            },
            "the head pattern is box(bar, [m]) with the TOP-LEVEL m"
        );
        // handler body: the y = m call's m is the same var
        let Predicate::Call { args, .. } = &handler_body[0] else {
            panic!("expected the = call")
        };
        assert!(matches!(&args[1], Term::Var { id, .. } if id == top_m));
        // catch body likewise
        let Predicate::Call { args, .. } = &body[0] else {
            panic!("expected the = call")
        };
        assert!(matches!(&args[1], Term::Var { id, .. } if id == top_m));
    }

    #[test]
    fn catch_all_lowers_to_a_bare_variable_pattern() {
        let (predicate, named) = lower_src("catch(err:: log(err) end, [throw(42)])").unwrap();
        let top_err = &named
            .iter()
            .find(|(n, _)| n == "err")
            .expect("err is named")
            .1;
        let predicates = flat(&[predicate]);
        let Predicate::Catch { pattern, .. } = &predicates[0] else {
            panic!("expected Predicate::Catch")
        };
        assert_eq!(
            pattern,
            &Term::Var {
                name: Some("err".into()),
                id: top_err.clone()
            }
        );
        // `_::` lowers a fresh unnamed pattern var
        let (predicate, named) = lower_src("catch(_:: ok() end, [ok()])").unwrap();
        assert!(named.is_empty(), "a `_` pattern is never a named var");
        let predicates = flat(&[predicate]);
        let Predicate::Catch { pattern, .. } = &predicates[0] else {
            panic!("expected Predicate::Catch")
        };
        assert!(matches!(pattern, Term::Var { name: None, .. }));
    }

    #[test]
    fn malformed_catch_is_a_lowering_error() {
        // headless handler: a param list is not a pattern
        let err = lower_src("catch([x]:: ok() end, [ok()])").unwrap_err();
        assert!(matches!(err, LowerError::CatchShape(_)));
        assert_eq!(
            err.to_string(),
            "malformed catch: catch handler needs a head pattern (headful clause or bare variable)"
        );
        // wrong arity
        assert!(matches!(
            lower_src("catch(bar(m):: ok() end)").unwrap_err(),
            LowerError::CatchShape(_)
        ));
        assert!(matches!(
            lower_src("catch(bar(m):: ok() end, [ok()], [ok()])").unwrap_err(),
            LowerError::CatchShape(_)
        ));
        // non-list body
        assert!(matches!(
            lower_src("catch(bar(m):: ok() end, ok())").unwrap_err(),
            LowerError::CatchShape(_)
        ));
        // non-clause handler
        assert!(matches!(
            lower_src("catch(bar(m), [ok()])").unwrap_err(),
            LowerError::CatchShape(_)
        ));
        // predicate-position bare-head clause literal: no (name, arity) store key
        let err = lower_src("err:: ok() end").unwrap_err();
        assert_eq!(err, LowerError::BareHeadDefinition);
        assert_eq!(
            err.to_string(),
            "bare-headed clause literal cannot be defined"
        );
    }

    #[test]
    fn expression_position_clauses_keep_their_heads() {
        // headful: head Some(box(bar, [m])), params retained (the documented
        // `clause(bar(m), [predicates])` value shape)
        let items = parse_top("x = bar(m):: ok() end").unwrap();
        let mut idents = Idents::new();
        let (predicate, _) = lower(&items, &mut idents).unwrap();
        let predicates = flat(&[predicate]);
        let Predicate::Call { args, .. } = &predicates[predicates.len() - 1] else {
            panic!("expected the = call")
        };
        let Term::Clause { head, params, .. } = &args[1] else {
            panic!("expected the clause term")
        };
        let Some(h) = head else {
            panic!("headful clause literals keep their heads")
        };
        assert_eq!(
            **h,
            Term::Box {
                head: crate::idents::id("bar"),
                items: params.clone(),
            }
        );
        assert_eq!(params.len(), 1);
        // anonymous stays headless (backward compatible)
        let t = lower_term(&parse_top("[x]:: ok() end").unwrap()[0], &mut Idents::new()).unwrap();
        let Term::Clause { head, .. } = t else {
            panic!("expected a clause term")
        };
        assert_eq!(head, None);
        // bare-head as data: head Some(var(err)), no params
        let t = lower_term(&parse_top("err:: ok() end").unwrap()[0], &mut Idents::new()).unwrap();
        let Term::Clause { head, params, .. } = t else {
            panic!("expected a clause term")
        };
        assert!(matches!(head.as_deref(), Some(Term::Var { name: Some(n), .. }) if n == "err"));
        assert!(params.is_empty());
    }

    #[test]
    fn catch_and_throw_heads_reject_definitions() {
        for (src, head, arity) in [
            ("catch(x, y):: ok() end", "catch", 2),
            ("throw(x):: ok() end", "throw", 1),
        ] {
            let err = lower_src(src).unwrap_err();
            assert_eq!(
                err,
                LowerError::BuiltinHeadCollision {
                    head: head.into(),
                    arity
                },
                "{src}"
            );
            assert_eq!(err.to_string(), format!("{head}/{arity} is a builtin"));
        }
    }

    #[test]
    fn expression_position_catch_and_throw_stay_inert_boxes() {
        // recognition is predicate-position-only (the try_then_else precedent)
        for src in ["x = catch(ok(), [ok()])", "x = throw(1)"] {
            let items = parse_top(src).unwrap();
            let mut idents = Idents::new();
            let (predicate, _) = lower(&items, &mut idents).unwrap();
            let predicates = flat(&[predicate]);
            let Predicate::Call { head, args } = &predicates[predicates.len() - 1] else {
                panic!("expected = call")
            };
            assert_eq!(head, "=");
            assert!(
                matches!(&args[1], Term::Box { .. }),
                "{src}: rhs must stay a Box term"
            );
        }
    }
}
