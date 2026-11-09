//! The builtin table (ADR-0022(g)): the operator boxes, `ok`/`fail`, `log`
//! — the one effect, shipped as a native builtin marked for later migration
//! onto the ADR-0011 handler machinery — the range goals
//! `range.to`/`range.through` (ADR-0017) and the membership/iteration form
//! `range` (phase ②), the collection mechanism `list.collect`/`map.collect`
//! (ADR-0014), the runtime application head `apply`, and `string.concat`
//! (phase ③), and — phase ④ — `throw/1` (ADR-0011 decision 6: the payload
//! may be computed or variable-bound at run time, so this is a runtime
//! builtin, not a lowering rewrite; `catch` has NO arm here — lowering
//! rewrites its goal-position calls first, and a splat-hoisted `@catch(...)`
//! dispatch-misses, pinned acceptable: control constructs are not
//! value-producing).
//!
//! Division (`//3` — head `/`, arity 3) has no builtin: any lowered `/`
//! dispatch-misses into the does-not-exist throw. Unary `-` likewise
//! (`-/1`), as does the `@(x)` box form (`@/1`). `try_then_else`/`try_and`
//! also have no arms: lowering rewrites their goal-position calls first, so
//! a splat-hoisted call dispatch-misses (pinned acceptable — splat over a
//! control construct is meaningless).
//!
//! Error values keep their ADR-0016 shape: `db.error.type_mismatch` is a box
//! `db.error.type_mismatch(expected, received)`, and as of phase ④ the
//! dispatch miss throws the standard `db.error.does_not_exist(name, arity)`
//! box. Only overflow remains a plain-string throw (no arithmetic case in
//! the ADR-0016 enum — need-driven extension); the REPL's `db.error.unhandled`
//! root wrap renders it bare (ADR-0022(h), phase ④).
//!
//! Phase ⑤ wires the database (ADR-0021's middle layer, ADR-0022(g) as
//! amended): `db.datom/3` — the pattern goal, a row-walking generator shaped
//! like `range.to` whose rows are the **snapshot-at-call** materialization of
//! `Checkout::datoms` (pin 2: reads are pure; a transaction committed later in
//! the same entry never affects an in-flight enumeration); `db.query/2` — the
//! planned unit, data-in/data-out, evaluated as one nested-loop join over
//! entry-time row snapshots with the v1 shape-class planner (the placeholder
//! stance for #52); and the **write stand-ins** `db.transact/1`/`db.retract/1`
//! — native builtins, one transaction per call, auto-minted UUIDv7 command id
//! (the stand-in approves itself; #9 open). Like `log`, they ride no handler
//! machinery and migrate onto ADR-0011 / the command ADR with the real
//! transaction surface. `db.error.constraint` joins the ADR-0016 enum for the
//! constraint rejection throw (ADR-0022(g) as amended: the fourth prototype
//! stand-in).
//!
//! The test surface (stdlib.md "Runtime vs. test assertions") is DB-resident
//! since ADR-0025's Tier-M migration: `test.ok`/`test.fail`/`test.eq` are
//! glossary clauses over the primitives that live here — `list.count` (the
//! wrapped-goal enumerate-and-count core the assertions were), `string.display`
//! (the label/message rendering), `string.concat`, and native `throw`. The
//! glossary test runner (`test_runner` in `src/glossary.rs`) loads the
//! clauses like any entry and dispatches them through the DB-resident path.

use crate::db::{ConstraintKind, Datom, Op, TxError};
use crate::interp::ir::{Goal, Term};
use crate::interp::machine::{Machine, rename_goal, rename_term};
use crate::interp::printer;
use crate::interp::unify::{
    Subst, deref_value, materialize, resolve_value, resolved, unify_term_value, unify_values,
};
use crate::value::{Value, ValueData, VarId};
use std::collections::HashMap;

/// Result of dispatching one builtin call.
#[derive(Debug)]
pub enum Flow {
    /// One solution, none further — proceed with the pending goals. For a
    /// generator builtin this means *a candidate was just bound*; for a
    /// deterministic builtin (or a clause call) it just means "succeeded".
    Proceed,
    /// One solution now; `Cont` says how to re-enter the builtin on revisit.
    /// Produced by the range generators (ADR-0017) and the test-only
    /// generators, which exercise the resume hook's snapshot/restore path.
    Choice(Cont),
    /// Zero solutions — backtrack normally (the fail/throw split, ADR-0011).
    Fail,
    /// Abortive escape; unwinds choicepoint-by-choicepoint to the nearest
    /// matching `catch` handler (phase ④), or surfaces at the root if no
    /// handler matches.
    Throw(Value),
}

/// Builtin-private state carried across a choicepoint's resumes.
#[derive(Debug, Clone)]
pub enum Cont {
    /// Range enumeration state (ADR-0017 §6): `next` is the next *unyielded*
    /// candidate (always a representable `i64`; advance with `checked_add`,
    /// `None` = no further candidate); `max: None` = infinite (unbound
    /// ceiling); `inclusive` selects `..=max` vs `..<max`.
    Range {
        next: i64,
        max: Option<i64>,
        inclusive: bool,
    },
    /// Test-only generator state: the next integer to yield. Kept as the
    /// snapshot-regression proof for the resume path alongside the real
    /// range generators.
    #[cfg(test)]
    TestGen(i64),
    /// Same, for the three-solution generator (`__test.gen3`) — two solutions
    /// are not enough to catch a resume-path snapshot bug, since solutions 1
    /// and 2 pass through even a choicepoint recorded post-binding.
    #[cfg(test)]
    TestGen3(i64),
    /// `db.datom/3` row-walking state (phase ⑤): the **snapshot-at-call** row
    /// materialization plus the index of the next unyielded row. The slot
    /// terms ride along so each resume re-binds against the restored subst
    /// without re-deriving anything from the dispatch args. Note: rows are a
    /// fixed snapshot by the pin — a transaction committed while this
    /// choicepoint is live never contributes rows to it (the discriminating
    /// behavior is pinned by test).
    DatomRows {
        rows: Vec<Datom>,
        next: usize,
        e: Term,
        a: Term,
        v: Term,
    },
    /// `db.query/2` join state (phase ⑤): the planned patterns (each with its
    /// entry-time row snapshot), the odometer position per pattern (each
    /// level's index is the next untried row there), the entry subst the join
    /// restarts from, the `out` term, and the named pattern variables in
    /// written-order first occurrence (placeholders excluded) — the `out`
    /// map's keys. The join is pure: pattern bindings live in a scratch subst
    /// and flow out only through `out`'s unification in the machine subst.
    QueryJoin {
        patterns: Vec<PatternPlan>,
        indices: Vec<usize>,
        base: Subst,
        out: Term,
        vars: Vec<(String, VarId)>,
    },
}

/// One planned `db.datom` pattern inside a `db.query` unit (phase ⑤): the
/// three slot terms plus the pattern's **entry-time row snapshot**. Rows are
/// materialized when the unit first executes (pin 2 — the unit is pure, no
/// write goal can run inside it, so entry-time snapshots are the one-checkout
/// contract); slot dereference at row-evaluation time is dynamic against the
/// join scratch, so an outer pattern's bindings tighten an inner pattern's
/// filtering automatically.
#[derive(Debug, Clone)]
pub struct PatternPlan {
    pub rows: Vec<Datom>,
    pub slots: [Term; 3],
}

/// Signature of a dynamically-registered builtin (test-only in phase 1;
/// the static table dispatches by `match` and may call the free fns here
/// directly with any signature).
#[cfg_attr(not(test), allow(dead_code))]
pub type BuiltinFn = fn(&mut Machine, &[Term], Option<&Cont>) -> Flow;

/// Head names the machine seeds into the session reverse-ident table at
/// startup ("builtins register theirs at startup", ADR-0022(e)) — the printer
/// needs them to render operator, error, and range boxes; lowering consults
/// the list to reject builtin-headed clause definitions.
pub const HEAD_NAMES: &[&str] = &[
    "=",
    "!=",
    "<",
    ">",
    "<=",
    ">=",
    "+",
    "-",
    "*",
    "ok",
    "fail",
    "log",
    "range.to",
    "range.through",
    "range",
    // Phase ③ (ADR-0022(g)): the v1 builtin surface completes here. All
    // six feed the lowering collision check (a user clause may not define
    // these heads) and seed the printer. `try_then_else`/`try_and` never
    // dispatch (lowering rewrites their goal-position calls first — see the
    // module comment). Phase ④ joins `catch`/`throw`: `throw` dispatches
    // (a runtime builtin — the payload may be bound at run time); `catch`
    // never does (lowering rewrites its goal-position calls first — the
    // try_then_else precedent). Both feed the collision check and seed the
    // printer (`catch` heads the clause-viewed-as-data box, `goal_value`'s
    // Catch arm).
    "list.collect",
    "list.count",
    "map.collect",
    "apply",
    "try_then_else",
    "try_and",
    "string.concat",
    "string.display",
    "catch",
    "throw",
    // Phase ⑤ (ADR-0022(g) as amended): the database surface. `db.datom`
    // dispatches as a row-walking generator (the Cont::DatomRows state);
    // `db.query` as the planned unit (Cont::QueryJoin); `db.transact`/
    // `db.retract` as the write stand-ins (deterministic, one transaction per
    // call, self-approved). All four feed the lowering collision check and
    // seed the printer.
    "db.datom",
    "db.query",
    "db.transact",
    "db.retract",
];

/// Extra head names constructed by the engine as values (not callables):
/// the clause box clause literals materialize to, and the standard error
/// cases (ADR-0016) — seeded so error *values* render by name (the printer's
/// message table dispatches on these head ids; the REPL boundary constructs
/// `db.error.unhandled` over any uncaught throw).
pub const VALUE_HEAD_NAMES: &[&str] = &[
    "clause",
    "db.error.type_mismatch",
    "db.error.does_not_exist",
    "db.error.not_found",
    "db.error.unhandled",
    "db.error.wrapped",
    "db.error.parse",
    // Phase ⑤: the constraint-rejection case (an error *value*, never
    // callable — thrown by the write stand-ins over `TxError::ConstraintViolation`).
    "db.error.constraint",
    // ADR-0025 (stage 1): the DB-resident-clause dispatch fallback resolved a
    // (name, arity) to more than one stored `goal()` clause — an error *value*,
    // never callable (stage 2's clause choicepoints replace the throw with
    // ordered multi-clause semantics; until then there is no silent pick).
    "db.error.ambiguous_clause",
    // The test surface's diagnostic value, constructed by the test builtins
    // (never callable): `report(message, span())` — glossary `report`,
    // `db.shape([string(), span()])`. `span` rides along because the test
    // builtins construct one (the zero span) as the report's second slot;
    // both seeded so a thrown report renders by name at the REPL boundary too.
    "report",
    "span",
];

/// The dispatch-miss throw: the standard `db.error.does_not_exist(name,
/// arity)` box (ADR-0022(d) as amended 2026-11-05 — unknown head and arity
/// miss are the same error, for builtins and session-store clauses alike: an
/// arity miss on a defined name has no clause at that arity and throws
/// identically; phase ④ joins the ADR-0016 enum case — "more join when
/// concrete need appears", and the need was this throw). For division this
/// is `db.error.does_not_exist("/", 3)`, rendering as `//3 does not exist`:
/// the head is `/` and the arity separator adds the second slash.
pub fn does_not_exist(head: &str, arity: usize) -> Value {
    Value::box_(
        crate::idents::id("db.error.does_not_exist"),
        vec![Value::string(head.to_string()), Value::int(arity as i64)],
    )
}

/// ADR-0025 (stage 1): the dispatch fallback to DB-resident clauses found
/// more than one `goal()` attr whose param count matches the call — thrown
/// rather than silently picking one. Same slot shape as
/// [`does_not_exist`]: `db.error.ambiguous_clause(name, arity)`.
pub fn ambiguous_clause(head: &str, arity: usize) -> Value {
    Value::box_(
        crate::idents::id("db.error.ambiguous_clause"),
        vec![Value::string(head.to_string()), Value::int(arity as i64)],
    )
}

/// ADR-0016 shape: `db.error.type_mismatch(expected, received)` — expected
/// and received type names as strings.
pub fn type_mismatch(expected: &str, received: &str) -> Value {
    Value::box_(
        crate::idents::id("db.error.type_mismatch"),
        vec![
            Value::string(expected.to_string()),
            Value::string(received.to_string()),
        ],
    )
}

/// ADR-0016 shape (phase ⑤): `db.error.constraint(entity, attr, constraint)`
/// — three `value()` slots (uuid values all) mirroring
/// `TxError::ConstraintViolation`'s fields. Thrown by the write stand-ins
/// (`db.transact`/`db.retract`) when a constraint carried on the attribute
/// rejects the transaction; the message table renders the constraint and
/// attr slots as values (`constraint violation: db.constraint.unique() on
/// color.background()`).
pub fn constraint_violation(
    entity: uuid::Uuid,
    attribute: uuid::Uuid,
    constraint: uuid::Uuid,
) -> Value {
    Value::box_(
        crate::idents::id("db.error.constraint"),
        vec![
            Value::box_(entity, Vec::new()),
            Value::box_(attribute, Vec::new()),
            Value::box_(constraint, Vec::new()),
        ],
    )
}

/// `=/2` — unify the arguments; proceed on success, fail on failure. Never
/// throws (unification failure is control flow, ADR-0011).
pub fn unify2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (Some(a), Some(b)) = (
        materialize(&m.subst, &args[0]),
        materialize(&m.subst, &args[1]),
    ) else {
        return Flow::Fail; // non-ground map key: goal failure (ADR-0004)
    };
    if unify_values(&mut m.subst, &a, &b) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `!=/2` — succeed iff the arguments fail to unify (Prolog `\=`, the
/// ADR-0022(c) placeholder stance). The attempt runs against a throwaway
/// snapshot, so a successful probe binds nothing: `!=(X, 1)` with unbound `X`
/// fails.
pub fn not_unify2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let snapshot = m.subst.clone();
    let a = match materialize(&snapshot, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let b = match materialize(&snapshot, &args[1]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let unified = unify_values(&mut m.subst, &a, &b);
    m.subst = snapshot;
    if unified { Flow::Fail } else { Flow::Proceed }
}

fn compare(m: &mut Machine, args: &[Term], holds: impl FnOnce(std::cmp::Ordering) -> bool) -> Flow {
    let a = match materialize(&m.subst, &args[0]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    // Numeric comparison (ADR-0024): ints compare exactly; any float in the
    // mix compares as f64 (IEEE partial ordering — a NaN operand fails the
    // goal; the mixed paths are unexercisable until float literals lower,
    // ADR-0022). A non-numeric operand throws the ADR-0016 type-mismatch box
    // naming the offending type. Deliberately not ValueData::cmp's standard
    // ordering (type-tag-first) — question 56 tracks the standard-order goal
    // family (ord.*).
    let ord = match (&*a.0, &*b.0) {
        (ValueData::Int(x), ValueData::Int(y)) => Some(x.cmp(y)),
        (ValueData::Int(x), ValueData::Float(y)) => (*x as f64).partial_cmp(y),
        (ValueData::Float(x), ValueData::Int(y)) => x.partial_cmp(&(*y as f64)),
        (ValueData::Float(x), ValueData::Float(y)) => x.partial_cmp(y),
        // Left-to-right discipline (int_op's): name the first non-numeric
        // operand's received type.
        (ValueData::Int(_) | ValueData::Float(_), _) => {
            return Flow::Throw(type_mismatch("number", b.type_name()));
        }
        _ => return Flow::Throw(type_mismatch("number", a.type_name())),
    };
    match ord {
        Some(o) if holds(o) => Flow::Proceed,
        // A NaN operand gives no ordering (partial_cmp None) — the goal fails
        None => Flow::Fail,
        Some(_) => Flow::Fail,
    }
}

pub fn lt(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    compare(m, args, |o| o == std::cmp::Ordering::Less)
}

pub fn gt(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    compare(m, args, |o| o == std::cmp::Ordering::Greater)
}

pub fn le(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    compare(m, args, |o| o != std::cmp::Ordering::Greater)
}

pub fn ge(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    compare(m, args, |o| o != std::cmp::Ordering::Less)
}

/// The additive/multiplicative computation boxes: `op(out, a, b)` (output
/// first, ADR-0006). Operands must be ints (ADR-0022(c) amendment — int
/// arithmetic only); overflow throws a plain string until ADR-0016 grows a
/// case for it. The output argument is unified with the result — binding it
/// when unbound, checking it when bound.
fn int_op(m: &mut Machine, args: &[Term], name: &str, op: fn(i64, i64) -> Option<i64>) -> Flow {
    // deref after materialize (range_goal's discipline): a clause call
    // aliases its renamed params to the caller's args, so an operand can be
    // a var CHAIN (param var → caller var) — materialize stops at the first
    // binding, which may still be an unbound var leaf. Phase ③'s
    // reverse-mode head hoists run arithmetic on exactly such chains.
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Int(x) = &*a.0 else {
        return Flow::Throw(type_mismatch("number", a.type_name()));
    };
    let ValueData::Int(y) = &*b.0 else {
        return Flow::Throw(type_mismatch("number", b.type_name()));
    };
    let Some(result) = op(*x, *y) else {
        // A proper error case awaits an ADR-0016 extension; a plain string
        // for now, per the phase-1 plan.
        return Flow::Throw(Value::string(format!("integer overflow in {name}")));
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if unify_values(&mut m.subst, &out, &Value::int(result)) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

pub fn add(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    int_op(m, args, "+", i64::checked_add)
}

pub fn sub(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    int_op(m, args, "-", i64::checked_sub)
}

pub fn mul(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    int_op(m, args, "*", i64::checked_mul)
}

/// `ok/0` — always succeeds with exactly one solution (language.md "Values
/// as control").
pub fn ok0(_m: &mut Machine, _args: &[Term], _cont: Option<&Cont>) -> Flow {
    Flow::Proceed
}

/// `fail/0` — always fails (zero solutions).
pub fn fail0(_m: &mut Machine, _args: &[Term], _cont: Option<&Cont>) -> Flow {
    Flow::Fail
}

/// `log/1` — the one effect: deref the argument, render it display-style,
/// one line to the machine's output sink; proceed. Materialization failure
/// (non-ground map key) is goal failure.
pub fn log1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let line = printer::render_display(&v, &m.idents);
    m.emit(format!("{line}\n"));
    Flow::Proceed
}

/// `throw/1` — `throw(value)` (ADR-0011 decision 6: the payload is an
/// arbitrary value; phase ④). A runtime builtin, not a lowering rewrite —
/// the payload may be computed or variable-bound at run time. Deref +
/// materialize the argument against `subst`:
///
/// - `Some(v)` → `Flow::Throw(v)` — done. The value may be anything: a box
///   (the `bar("error")` idiom — goal-shaped *data*, never dispatched), a
///   string, an int, a standard error box, or a value carrying trail vars
///   (pinned: legal; trail-var identity is preserved across the throw — an
///   unbound argument materializes to a trail var, and a catch-all pattern
///   var later unifies with it by aliasing, so binding one binds the other).
/// - `None` (a map-shaped payload with a non-ground key — the only
///   materialization failure) → `Flow::Fail`. ADR-0004's dynamic rule: the
///   value cannot be produced, and a failing throw is the minimal
///   ADR-consistent reading (the same stance `unify2` takes). Pinned
///   acceptable oddity — flagged in the phase-④ hand-off.
pub fn throw1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    match materialize(&m.subst, &args[0]) {
        Some(v) => Flow::Throw(v),
        None => Flow::Fail, // non-ground map key: goal failure (ADR-0004)
    }
}

/// The test-only two-solution generator (`__test.gen/1`): yields 1 then 2 on
/// its argument across successive resumes. Registered under `#[cfg(test)]` in
/// `Machine::new`; it keeps proving that the DFS kernel's snapshot/restore and
/// resume machinery work alongside the real range generators.
#[cfg(test)]
pub fn test_gen(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let next = match cont {
        None => 1,
        Some(Cont::TestGen(n)) => *n,
        // a gen choicepoint can never carry a gen3 or range continuation
        Some(Cont::TestGen3(_)) | Some(Cont::Range { .. }) => return Flow::Fail,
        // Conts never cross builtins; the database generators' conts are
        // unreachable here (kept total).
        Some(Cont::DatomRows { .. }) | Some(Cont::QueryJoin { .. }) => return Flow::Fail,
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if !unify_values(&mut m.subst, &out, &Value::int(next)) {
        return Flow::Fail;
    }
    match next {
        1 => Flow::Choice(Cont::TestGen(2)),
        _ => Flow::Proceed,
    }
}

/// The test-only *three*-solution generator (`__test.gen3/1`): yields 1, 2,
/// then 3 across successive resumes. Regression proof for the backtrack path:
/// with only two solutions, a choicepoint whose subst snapshot was taken after
/// the resume bound its output still lets both solutions through, so the bug
/// stayed invisible. Three solutions force at least one `backtrack`-path
/// re-entry where the pre-binding snapshot matters.
#[cfg(test)]
pub fn test_gen3(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let next = match cont {
        None => 1,
        Some(Cont::TestGen3(n)) => *n,
        // a gen3 choicepoint can never carry a gen or range continuation
        Some(Cont::TestGen(_)) | Some(Cont::Range { .. }) => return Flow::Fail,
        Some(Cont::DatomRows { .. }) | Some(Cont::QueryJoin { .. }) => return Flow::Fail,
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if !unify_values(&mut m.subst, &out, &Value::int(next)) {
        return Flow::Fail;
    }
    match next {
        3 => Flow::Proceed,
        n => Flow::Choice(Cont::TestGen3(n + 1)),
    }
}

/// `range.to/3` — `range.to(out, min, max)`: `out ∈ [min, max)`, half-open
/// (ADR-0017 §1). Empty range → fail (control flow); ground `out` tests by
/// membership; unbound ceiling enumerates forever (ADR-0017 §5). The `;`
/// protocol bounds it; a later caller goal only *filters* — it sees one
/// binding per candidate and can prune, but cannot stop the enumeration
/// (`range.to(x, 0, _), x = 2` re-enumerates forever after its one
/// solution). Real bounding arrives with later phases'
/// `collect_while`/cancellation.
pub fn range_to(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    range_goal(m, args, cont, false)
}

/// `range.through/3` — `out ∈ [min, max]`, inclusive: goal-level convenience
/// only (ADR-0017 §4 — never a value form). Empty when `min > max`.
pub fn range_through(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    range_goal(m, args, cont, true)
}

/// Shared goal-form skeleton: classify the bounds, then the shared
/// out/enumeration logic. Follows `int_op`'s materialize/throw/unify
/// discipline.
fn range_goal(m: &mut Machine, args: &[Term], cont: Option<&Cont>, inclusive: bool) -> Flow {
    // `min`: ground int required — an unbound min has no enumeration start
    // (the pinned minimal ADR-0017 §5-consistent stance: §5 cites only
    // unbound ceilings); non-int throws.
    let min_v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail, // non-ground map key: goal failure
    };
    let ValueData::Int(min) = &*min_v.0 else {
        return Flow::Throw(type_mismatch("number", min_v.type_name()));
    };
    let min = *min;
    // `max`: ground int → bounded; unbound → infinite (ADR-0017 §5: `_`
    // bounds are valid in goal position — a named unbound var is
    // indistinguishable from `_` at run time, so it enumerates forever too);
    // non-int → the same throw.
    let max_v = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let max = match &*max_v.0 {
        ValueData::Int(x) => Some(*x),
        ValueData::Var { .. } => None,
        _ => return Flow::Throw(type_mismatch("number", max_v.type_name())),
    };
    range_yield(m, &args[0], min, max, inclusive, cont)
}

/// `range/2` — `range(out, range_value)`: membership/iteration over a range
/// carried as a value (ADR-0017 §3 usage sketch). The value must be a
/// `range.to`-headed two-item box (§4: `range.through` is goal-level only —
/// a `range/2` hit on one is a dispatch miss on the value form, not a
/// reinterpretation); anything else throws `type_mismatch("range",
/// received)`. Item bounds follow the value stance (§5): unbound max item =
/// infinite; unbound min item has no enumeration start → the same throw as
/// the goal form.
pub fn range_member(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let rv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    // Match the box head **by name** through the session ident table. Both
    // range-value provenances resolve: machine-materialized values bake the
    // UUIDv5 derivation (goal_value, interp/unify.rs) while glossary-stored
    // values carry the loader's minted v7 id (`range.to` is a recorded
    // entry) — both sync to the same name, so both are range values. A pure
    // uuid match would silently reject every stored one.
    let (min, max) = match &*rv.0 {
        ValueData::Box { id, items }
            if m.idents.name(id) == Some("range.to") && items.len() == 2 =>
        {
            let min_v = deref_value(&m.subst, &items[0]);
            let min = match &*min_v.0 {
                ValueData::Int(x) => *x,
                // Partially-ground value (ADR-0017 §5) with no enumeration
                // start — the same pinned stance as the goal form.
                ValueData::Var { .. } => {
                    return Flow::Throw(type_mismatch("number", "var"));
                }
                _ => return Flow::Throw(type_mismatch("range", rv.type_name())),
            };
            let max_v = deref_value(&m.subst, &items[1]);
            let max = match &*max_v.0 {
                ValueData::Int(x) => Some(*x),
                ValueData::Var { .. } => None, // infinite ceiling (§5)
                _ => return Flow::Throw(type_mismatch("range", rv.type_name())),
            };
            (min, max)
        }
        // Wrong head, wrong item count, non-box, unbound value: not a
        // well-formed range value.
        _ => return Flow::Throw(type_mismatch("range", rv.type_name())),
    };
    range_yield(m, &args[0], min, max, false, cont)
}

/// The shared out/enumeration logic (ADR-0017 §6). Ground `out` **tests by
/// membership, not enumeration** — required, not optional: it is also the
/// termination guard for unbounded max (`range.to(-5, 0, _)` must fail
/// cleanly instead of advancing forever). An unbound `out` enumerates; the
/// builtin consumes its own failing candidates internally rather than
/// hopping choicepoints.
///
/// Resume contract (kernel, load-bearing): `Proceed` out of here ⇔ a
/// candidate was just bound (the final one — no choicepoint follows); a
/// dispatch with nothing left — at entry (empty range) or on resume
/// (exhausted) — returns `Fail`. A resume-`Proceed` with nothing bound would
/// fall back into the run phase, re-solve the restored deque, and duplicate
/// the last solution.
fn range_yield(
    m: &mut Machine,
    out: &Term,
    min: i64,
    max: Option<i64>,
    inclusive: bool,
    cont: Option<&Cont>,
) -> Flow {
    let out_v = match materialize(&m.subst, out) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    match &*out_v.0 {
        // Ground int: membership test — Proceed/Fail, no choicepoint.
        ValueData::Int(i) => {
            return if member(*i, min, max, inclusive) {
                Flow::Proceed
            } else {
                Flow::Fail
            };
        }
        // Non-int: unify-consistent fast fail — no non-int value can ever
        // unify with an int candidate, ground or not (a box/map holding
        // free vars lands here too, still correctly: unification compares
        // head-first, so its vars could only bind *under* the box, never
        // turn it into a bare int). Bounded enumeration would fail the
        // same way, only slower.
        ValueData::Float(_)
        | ValueData::String(_)
        | ValueData::Bytes(_)
        | ValueData::Box { .. }
        | ValueData::Map(_) => return Flow::Fail,
        // Unbound var: enumerate.
        ValueData::Var { .. } => {}
    }
    // Start candidate: `min` at entry, the continuation's next unyielded
    // candidate on resume. The carried bounds must agree with the freshly
    // derived ones — a resume dispatches with the same args and a restored
    // subst — asserted to catch any future drift between the two paths.
    let mut c = match cont {
        Some(Cont::Range {
            next,
            max: cont_max,
            inclusive: cont_inclusive,
        }) => {
            debug_assert_eq!(cont_max, &max, "resume bound drift");
            debug_assert_eq!(cont_inclusive, &inclusive, "resume bound drift");
            *next
        }
        _ => min,
    };
    loop {
        if past_bound(c, max, inclusive) {
            // The call-time empty check too: range.to(x, 3, 1) fails here.
            return Flow::Fail;
        }
        if unify_values(&mut m.subst, &out_v, &Value::int(c)) {
            // Candidate bound. A further candidate exists iff the next is
            // representable AND within the bound; otherwise this was the
            // final candidate — proceed without a choicepoint.
            return match next_candidate(c, max, inclusive) {
                Some(next) => Flow::Choice(Cont::Range {
                    next,
                    max,
                    inclusive,
                }),
                None => Flow::Proceed,
            };
        }
        // Failing candidate: advance internally (`checked_add`; overflow
        // past i64::MAX ends even the infinite case).
        c = match c.checked_add(1) {
            Some(n) => n,
            None => return Flow::Fail,
        };
    }
}

/// Membership test for a ground candidate.
fn member(i: i64, min: i64, max: Option<i64>, inclusive: bool) -> bool {
    i >= min
        && match max {
            None => true,
            Some(max) if inclusive => i <= max,
            Some(max) => i < max,
        }
}

/// Is candidate `c` past the (exclusive or inclusive) ceiling?
fn past_bound(c: i64, max: Option<i64>, inclusive: bool) -> bool {
    match max {
        None => false,
        Some(max) if inclusive => c > max,
        Some(max) => c >= max,
    }
}

/// The next unyielded candidate after `c`: representable (`checked_add`) and
/// within the bound; `None` = no further candidate.
fn next_candidate(c: i64, max: Option<i64>, inclusive: bool) -> Option<i64> {
    let n = c.checked_add(1)?;
    match max {
        None => Some(n),
        Some(max) if inclusive => (n <= max).then_some(n),
        Some(max) => (n < max).then_some(n),
    }
}

// ---- Phase ③: the collection mechanism, apply, string.concat ----

/// The ADR-0016 `received` name for a *term's* shape, for goal-slot type
/// checks: terms report `int`/`str`/`box`/`map`; a var is deref'd one level
/// — bound to a value, it reports that value's type name (a clause *value*
/// box reports `box`), unbound it reports `var`.
fn term_shape_name(m: &Machine, t: &Term) -> String {
    match t {
        Term::Int(_) => "int".to_string(),
        Term::Str(_) => "str".to_string(),
        Term::Var { .. } => match materialize(&m.subst, t) {
            Some(v) => deref_value(&m.subst, &v).type_name().to_string(),
            // Unreachable in the goal-slot checks (a non-ground map key
            // inside the checked term would have failed materialize of the
            // WHOLE term only if the term were itself a map); honest fallback.
            None => "map".to_string(),
        },
        Term::Box { .. } => "box".to_string(),
        Term::Map { .. } => "map".to_string(),
        // Never thrown: the clause form is the success path.
        Term::Clause { .. } => "clause".to_string(),
    }
}

/// The shared goal-slot check for the collect builtins: `args[1]` must be a
/// `Term::Clause` — the only callable *value* whose IR survives
/// materialization (a clause value box cannot round-trip to goals; callable
/// clause values wait for the future code-in-DB ADR). Anything else throws
/// `type_mismatch("goal", received)`, which makes the comprehension
/// desugaring (which always synthesizes a clause) the idiomatic form and
/// keeps `list.collect(l, [x]:: ... end)` direct.
/// The goal argument of the collect builtins, as `(params, body)` — owned,
/// since the dynamic path reconstructs. Two accepted forms:
///
/// - a lowered inline clause (`Term::Clause`) — the source-syntax form;
/// - a **clause value** (`box(clause, [params, goals])`, possibly var-
///   carried) — the stored-goal form: the glossary loader's comprehension
///   desugaring compiles an inline clause to a value, and a stored goal's
///   arguments are values, so stored collects carry the clause as data.
///   Reconstructed via [`stored_clause_body`]; its var ids are allocator-
///   fresh (loader-minted, alpha-renamed per write), and the collect
///   renames the result anyway (the call_clause discipline).
fn collect_clause(m: &Machine, args: &[Term]) -> Result<(Vec<Term>, Vec<Goal>), Value> {
    match &args[1] {
        Term::Clause { params, body, .. } => Ok((params.clone(), body.clone())),
        _ => {
            let Some(v) = materialize(&m.subst, &args[1]) else {
                // the only None route: a map-shaped arg with a non-ground
                // inner key cannot be produced — goal failure
                return Err(type_mismatch("goal", "var"));
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, .. } if *id == crate::idents::CLAUSE => {
                    stored_clause_body(m, &d)
                }
                _ => Err(type_mismatch("goal", d.type_name())),
            }
        }
    }
}

/// `list.collect/2` — `list.collect(list, goal)` (ADR-0014's collection
/// mechanism, callable directly): enumerate the goal clause to exhaustion
/// (input order = DFS order, language.md), collecting each solution's head
/// materialization; unify the list into `out`. Always succeeds — zero
/// solutions collect to `[]` — and re-collects under backtracking (the
/// collect call sits in the outer deque; `for_each_solution` restores
/// everything, so a choicepoint recorded before the collect re-runs it
/// whole).
///
/// Per solution: the fresh elem var aliases the renamed head slot
/// (ADR-0015(b)'s "the collect call's fresh argument unified against the
/// head slot" — both fresh, so the unify always succeeds). The head
/// materialization is SHALLOW: unbound heads stay var trails (a list may
/// carry variables; there is **no filter on lists** — a solution whose head
/// slot stays unbound contributes an unbound element). The one filter: a
/// materialization returning `None` — the only route is a map-shaped head
/// with a non-ground inner key (ADR-0004) — means the head cannot be
/// produced: that solution contributes nothing (the ADR-0015(b) filter
/// reading), never a whole-collect failure. A body throw propagates out of
/// `for_each_solution` (the machine's throw-unwinds-the-stream contract);
/// body `log` output keeps global evaluation order (`emitted` is not
/// checkpointed). A clause head with any other arity than one parameter
/// fails (`Flow::Fail` — unification-consistent: a one-slot fresh call
/// against a k-slot head fails to unify).
pub fn list_collect(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (params, body) = match collect_clause(m, args) {
        Ok(ok) => ok,
        Err(v) => return Flow::Throw(v),
    };
    if params.len() != 1 {
        return Flow::Fail;
    }
    // Alpha-rename the whole clause tree with one map (call_clause's
    // discipline): the elem alias and the enumerated body share fresh ids.
    let mut renamed = HashMap::new();
    let params: Vec<Term> = params
        .iter()
        .map(|p| rename_term(&mut renamed, p))
        .collect();
    let body: Vec<Goal> = body.iter().map(|g| rename_goal(&mut renamed, g)).collect();
    let elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    {
        // Establish the alias: fresh elem ↔ renamed head slot.
        let (Some(ev), Some(hv)) = (
            materialize(&m.subst, &elem),
            materialize(&m.subst, &params[0]),
        ) else {
            // Only route: a map-shaped head whose materialization failed
            // (non-ground inner key) — the head cannot be produced at all.
            return Flow::Fail;
        };
        if !unify_values(&mut m.subst, &ev, &hv) {
            return Flow::Fail; // unreachable (both fresh), kept total
        }
    }
    let mut items = im::Vector::new();
    let enumerated = m.for_each_solution(body, |mch| {
        // Shallow materialize, deep-resolved: unbound heads stay var trails
        // (no filter on lists); interiors bound after the head aliased show
        // their final bindings (the solution-display semantics). None
        // contributes nothing (the filter above).
        if let Some(v) = materialize(&mch.subst, &elem) {
            items.push_back(resolve_value(&mch.subst, &v));
        }
    });
    if let Err(v) = enumerated {
        return Flow::Throw(v);
    }
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail, // non-ground map key: goal failure
    };
    if unify_values(&mut m.subst, &out, &Value::list(items)) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `map.collect/2` — `map.collect(map, goal)` (ADR-0014's mechanism over
/// ADR-0005's pair binding): same skeleton as `list.collect`, with one or
/// two head parameters — one → key-only entries (the bare map / set form),
/// two → `params[0]`/`params[1]` unify with fresh key/value elems (the pair
/// form). Other arities → `Flow::Fail`. Per solution: the key
/// materializes (`None` → skip), is ground (else the solution contributes
/// nothing — ADR-0004's dynamic insertion failure, a realization of
/// ADR-0015(b)'s filter reading), and the value materializes (`None` →
/// skip; otherwise it may carry var trails — glossary `map`: values may
/// contain variables); `OrdMap::insert` — duplicate keys: the LAST solution
/// wins (map semantics; input order is meaningless for maps). Always
/// succeeds, `{}` on zero solutions.
pub fn map_collect(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (params, body) = match collect_clause(m, args) {
        Ok(ok) => ok,
        Err(v) => return Flow::Throw(v),
    };
    if params.len() != 1 && params.len() != 2 {
        return Flow::Fail;
    }
    let pair_form = params.len() == 2;
    let mut renamed = HashMap::new();
    let params: Vec<Term> = params
        .iter()
        .map(|p| rename_term(&mut renamed, p))
        .collect();
    let body: Vec<Goal> = body.iter().map(|g| rename_goal(&mut renamed, g)).collect();
    let key_elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    let value_elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    {
        // Establish the aliases (both fresh → the unifies always succeed).
        let (Some(kv), Some(khv)) = (
            materialize(&m.subst, &key_elem),
            materialize(&m.subst, &params[0]),
        ) else {
            return Flow::Fail; // map-shaped key head that cannot materialize
        };
        if !unify_values(&mut m.subst, &kv, &khv) {
            return Flow::Fail;
        }
        if pair_form {
            let (Some(vv), Some(vhv)) = (
                materialize(&m.subst, &value_elem),
                materialize(&m.subst, &params[1]),
            ) else {
                return Flow::Fail;
            };
            if !unify_values(&mut m.subst, &vv, &vhv) {
                return Flow::Fail;
            }
        }
    }
    let mut map = im::OrdMap::new();
    let enumerated = m.for_each_solution(body, |mch| {
        // Key: materialize, deep-resolve (a var-bound key chases to its
        // binding), then ground-check (non-ground → skip — ADR-0004; the
        // skip is observable, not a whole-collect failure).
        let Some(kv) = materialize(&mch.subst, &key_elem) else {
            return;
        };
        let kv = resolve_value(&mch.subst, &kv);
        if !resolved(&mch.subst, &kv) {
            return;
        }
        // Value: materialize (None → skip); may carry var trails.
        let vv = if pair_form {
            match materialize(&mch.subst, &value_elem) {
                Some(v) => Some(resolve_value(&mch.subst, &v)),
                None => return,
            }
        } else {
            None
        };
        // Duplicate keys: the last solution wins.
        map.insert(kv, vv);
    });
    if let Err(v) = enumerated {
        return Flow::Throw(v);
    }
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if unify_values(&mut m.subst, &out, &Value::map(map)) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// Re-embed a materialized `Value` as an IR `Term` — shared by `apply`'s
/// dynamic paths (an args list carried in a var; a goal box carried in a
/// var). Int/Str/Box/Map round-trip (box head uuids pass through; map
/// entries keep their `Option` value shape); a var leaf carrying an id
/// re-embeds as `Term::Var { id }` and stays LIVE against `subst` —
/// materialize resolves it when the pushed call runs. `Bytes`/`Float`/
/// id-less vars are unreachable in phase-1 IR — `debug_assert` plus the
/// honest throw (`type_mismatch("term", received)`) instead of a panic.
fn value_to_term(v: &Value) -> Result<Term, Value> {
    match &*v.0 {
        ValueData::Int(i) => Ok(Term::Int(*i)),
        ValueData::String(s) => Ok(Term::Str(s.clone())),
        ValueData::Box { id, items } => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(value_to_term(item)?);
            }
            Ok(Term::Box {
                head: *id,
                items: out,
            })
        }
        ValueData::Map(m) => {
            let mut entries = Vec::with_capacity(m.len());
            for (k, val) in m.iter() {
                let kt = value_to_term(k)?;
                let vt = match val {
                    Some(v) => Some(value_to_term(v)?),
                    None => None,
                };
                entries.push((kt, vt));
            }
            Ok(Term::Map { entries })
        }
        ValueData::Var { name, id: Some(id) } => Ok(Term::Var {
            name: Some(name.clone()),
            id: id.clone(),
        }),
        ValueData::Float(_) | ValueData::Bytes(_) | ValueData::Var { id: None, .. } => {
            debug_assert!(false, "value_to_term over unreachable phase-1 IR: {v:?}");
            Err(type_mismatch("term", v.type_name()))
        }
    }
}

/// `apply/2` — `apply(args_list, goal)` (language.md § Application): the
/// runtime dispatch — the goal argument may be a variable bound at run
/// time, so this cannot be a lowering rewrite.
///
/// - **Clause form**: `goal` is a clause literal → the arguments are unified
///   with the clause's parameter list (via `call_clause`: rename → unify →
///   splice). The length check is EXPLICIT: `call_clause`'s zip truncates
///   silently, and this is the only path that can hit a mismatch (store
///   dispatch is keyed by (name, arity)) — without it, `apply([1],
///   double(x, y):: y = x + x end)` would run the body with `y` unbound and
///   succeed with `y = 2` instead of failing. Mismatch → `Flow::Fail` (the
///   list-unification reading: `[a, b]` does not unify with a 3-slot
///   parameter list), not a throw.
/// - **Box form**: `goal` is another box (a call form) → the arguments are
///   PREPENDED to the box's existing items and the rebuilt `Goal::Call` is
///   pushed onto the front of the pending deque; it re-dispatches through
///   the normal path, so generators compose (`apply([n], range.to(0, 3))`
///   enumerates through apply). Operator heads compose per ADR-0006 with no
///   special case.
/// - A goal carried in a var derefs to a box *value* → box form over that
///   value (items re-embedded with `value_to_term`, head recovered through
///   the reverse-ident table — the reason apply needs it at all); a clause
///   *value* box throws `type_mismatch("goal", "clause")` (a materialized
///   clause value has no IR goals to call — callable clause values are the
///   code-in-DB ADR's problem); unbound → `type_mismatch("goal", "var")`.
///
/// The args list dispatches at the term level too: a syntactic list's items
/// are the arg `Term`s (a blanket materialize would strand them as values);
/// a var deref'd to a list *value* re-embeds its items; anything else →
/// `type_mismatch("list", received)`. In expression position `apply` stays
/// an inert box; `@apply(...)` hoists a 3-arg call that throws `apply/3
/// does not exist` at run time (pinned acceptable).
pub fn apply2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    // 1. The args list → Vec<Term>.
    let list_items: Vec<Term> = match &args[0] {
        Term::Box { head, items } if *head == crate::idents::LIST => items.clone(),
        Term::Var { .. } => {
            let v = match materialize(&m.subst, &args[0]) {
                Some(v) => v,
                None => return Flow::Fail, // non-ground map key: goal failure
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, items } if *id == crate::idents::LIST => {
                    let mut out = Vec::with_capacity(items.len());
                    for item in items {
                        match value_to_term(item) {
                            Ok(t) => out.push(t),
                            Err(e) => return Flow::Throw(e),
                        }
                    }
                    out
                }
                _ => return Flow::Throw(type_mismatch("list", d.type_name())),
            }
        }
        t => return Flow::Throw(type_mismatch("list", &term_shape_name(m, t))),
    };
    // 2. The goal argument → clause form | box form.
    match &args[1] {
        Term::Clause { head, params, body } => {
            // Clause form: explicit length check, THEN call_clause (its zip
            // truncates silently — see the doc comment).
            if list_items.len() != params.len() {
                return Flow::Fail;
            }
            let clause = Term::Clause {
                head: head.clone(),
                params: params.clone(),
                body: body.clone(),
            };
            m.call_clause(&clause, &list_items)
        }
        Term::Box { head, items } => {
            // Box form over the syntactic box: prepend the args, push the
            // rebuilt call.
            match m.idents.name(head) {
                Some(name) => {
                    let mut call_args = list_items;
                    call_args.extend(items.iter().cloned());
                    m.push_goal_front(Goal::Call {
                        head: name.to_string(),
                        args: call_args,
                    });
                    Flow::Proceed
                }
                None => {
                    // Unreachable for every lowered head (lowering registers
                    // them all; builtins seed theirs) — graceful fallback.
                    debug_assert!(false, "apply box form: unnamed head {head}");
                    Flow::Throw(does_not_exist(
                        &format!("<box:{head}>"),
                        list_items.len() + items.len(),
                    ))
                }
            }
        }
        Term::Var { .. } => {
            // Dynamic goal: deref one level; box value → box form, clause
            // value → throw, unbound → throw.
            let v = match materialize(&m.subst, &args[1]) {
                Some(v) => v,
                None => return Flow::Fail,
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, items } => {
                    if *id == crate::idents::CLAUSE {
                        // A materialized clause value has no IR goals to
                        // call (its IR is gone at materialization).
                        return Flow::Throw(type_mismatch("goal", "clause"));
                    }
                    let name = match m.idents.name(id) {
                        Some(n) => n.to_string(),
                        None => {
                            debug_assert!(false, "apply dynamic form: unnamed head {id}");
                            return Flow::Throw(does_not_exist(
                                &format!("<box:{id}>"),
                                list_items.len() + items.len(),
                            ));
                        }
                    };
                    let mut call_args = list_items;
                    for item in items {
                        match value_to_term(item) {
                            Ok(t) => call_args.push(t),
                            Err(e) => return Flow::Throw(e),
                        }
                    }
                    m.push_goal_front(Goal::Call {
                        head: name,
                        args: call_args,
                    });
                    Flow::Proceed
                }
                ValueData::Var { .. } => Flow::Throw(type_mismatch("goal", "var")),
                _ => Flow::Throw(type_mismatch("goal", d.type_name())),
            }
        }
        t => Flow::Throw(type_mismatch("goal", &term_shape_name(m, t))),
    }
}

// ---- The test surface (stdlib.md "Runtime vs. test assertions") ----

/// The stored clause value's param count, or `None` if it is not a
/// well-formed clause box — the cheap peek that lets the DB-resident
/// dispatch fallback (ADR-0025) filter candidate clauses by call arity
/// before paying for the full [`stored_clause_body`] reconstruction.
pub(crate) fn stored_clause_arity(v: &Value) -> Option<usize> {
    let (_, items) = v.resolve_box().ok()?;
    if items.len() != 2 {
        return None;
    }
    match &*items[0].0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => Some(items.len()),
        _ => None,
    }
}

/// Reconstruct runnable IR from a *stored clause value* — the loader's
/// `box(clause, [params-list, goals-list])` shape (language.md § Glossary
/// entry format) — as `(params, body)`. This is the read side of the
/// loader's compile: each body goal reconstructs through [`stored_goal`];
/// params re-embed via `value_to_term`. Head ids resolve by name through
/// the session ident table — a machine that has synced the loaded
/// `db.ident` datoms (the `:load` walk) resolves glossary-minted v7 heads;
/// builtin-registered heads resolve through the startup seeds.
///
/// The reconstruction **alpha-renames params and body to fresh ids with one
/// map** (call_clause's discipline). Stored ids are loader-scoped per clause
/// (ADR-0025's idempotent load: identical clause text compiles to identical
/// stored values), so they routinely collide with the consuming goal's live
/// variables — every re-embed renames, which makes the stored ids safe to
/// store *and* to splice. Consumers splice the body directly into a running
/// goal (`list.count`'s wrapped-goal enumeration, the glossary test runner)
/// or hand it to `call_clause` (which renames again — harmless).
///
/// v1 limit, honest throw: a clause value in *goal* position (registration —
/// `Goal::Define`) stays unsupported; goal-position `clause` boxes throw
/// `type_mismatch` rather than reconstruct half-understood IR.
pub(crate) fn stored_clause_body(m: &Machine, v: &Value) -> Result<(Vec<Term>, Vec<Goal>), Value> {
    let (id, items) = v
        .resolve_box()
        .map_err(|_| type_mismatch("clause", v.type_name()))?;
    if id != crate::idents::CLAUSE || items.len() != 2 {
        return Err(type_mismatch("clause", v.type_name()));
    }
    let params = match &*items[0].0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => items,
        _ => return Err(type_mismatch("list", items[0].type_name())),
    };
    let goals = match &*items[1].0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => items,
        _ => return Err(type_mismatch("list", items[1].type_name())),
    };
    let mut params_t = Vec::with_capacity(params.len());
    for p in params {
        params_t.push(value_to_term(p)?);
    }
    let mut body = Vec::with_capacity(goals.len());
    for g in goals {
        body.extend(stored_goals(m, g)?);
    }
    // Alpha-rename to fresh ids with one map — params and body share the
    // clause scope, so one map preserves every internal co-reference (the
    // call_clause discipline; see the doc comment above).
    let mut renamed = HashMap::new();
    let params_t: Vec<Term> = params_t
        .iter()
        .map(|p| rename_term(&mut renamed, p))
        .collect();
    let body: Vec<Goal> = body.iter().map(|g| rename_goal(&mut renamed, g)).collect();
    Ok((params_t, body))
}

/// The items of a stored list value, or an honest type_mismatch.
fn stored_list(v: &Value) -> Result<&im::Vector<Value>, Value> {
    match &*v.0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => Ok(items),
        _ => Err(type_mismatch("list", v.type_name())),
    }
}

/// Reconstruct the runnable IR for one stored *goal value* — the materialized
/// form of a goal (goal_value, interp/unify.rs), which is what the loader
/// compiles clause bodies to. Returns a goal SEQUENCE (the
/// `lower_goal_item` contract): plain call boxes become one `Goal::Call`;
/// the control constructs reconstruct to their IR shapes, matched **by
/// name** (both value provenances resolve through the session ident table:
/// machine-materialized control boxes bake the UUIDv5 derivation, loader-
/// stored ones carry the glossary entry's minted v7 id — without the
/// reconstruction they would dispatch-miss, since `try_then_else`/`try_and`/
/// `catch` have no builtin arms — lowering rewrites their goal-position
/// calls). Materialized shapes, per goal_value:
///
/// - `try_then_else(tryBlock, thenBlock, elseBlock)` — three goal lists →
///   `Goal::IfElse`;
/// - `try_and(aBlock, bBlock)` — two goal lists → their FLAT concatenation
///   (exactly what lowering produces — the machine's Conj arm splices
///   elementwise, so a flat vector is the same goal sequence);
/// - `catch(handlerClause, [body...])` — the handler a clause value whose
///   head slot is the pattern (a bare var for the catch-all `err::` form, a
///   head box folding its params otherwise) → `Goal::Catch`.
fn stored_goals(m: &Machine, v: &Value) -> Result<Vec<Goal>, Value> {
    if let ValueData::Box { id, .. } = &*v.0 {
        if *id == crate::idents::CLAUSE {
            // A clause value in goal position would be a registration
            // (`Goal::Define`) — out of scope for stored goals.
            return Err(type_mismatch("goal value", "clause"));
        }
    }
    let (head_id, items) = v
        .resolve_box()
        .map_err(|_| type_mismatch("goal value", v.type_name()))?;
    let name = match m.idents.name(&head_id) {
        Some(n) => n.to_string(),
        None => return Err(does_not_exist(&format!("<box:{head_id}>"), items.len())),
    };
    let block = |i: usize| -> Result<Vec<Goal>, Value> {
        let list = stored_list(&items[i])?;
        let mut out = Vec::with_capacity(list.len());
        for g in list.iter() {
            out.extend(stored_goals(m, g)?);
        }
        Ok(out)
    };
    match name.as_str() {
        "try_then_else" => {
            if items.len() != 3 {
                return Err(type_mismatch(
                    "try_then_else blocks",
                    &items.len().to_string(),
                ));
            }
            Ok(vec![Goal::IfElse {
                try_goals: block(0)?,
                then_goals: block(1)?,
                else_goals: block(2)?,
            }])
        }
        "try_and" => {
            if items.len() != 2 {
                return Err(type_mismatch("try_and blocks", &items.len().to_string()));
            }
            let mut out = block(0)?;
            out.extend(block(1)?);
            Ok(out)
        }
        "catch" => {
            if items.len() != 2 {
                return Err(type_mismatch(
                    "catch handler and body",
                    &items.len().to_string(),
                ));
            }
            // the handler is a clause value: box(clause, [pattern, goals])
            let (cid, citems) = items[0]
                .resolve_box()
                .map_err(|_| type_mismatch("clause", items[0].type_name()))?;
            if cid != crate::idents::CLAUSE || citems.len() != 2 {
                return Err(type_mismatch("clause", items[0].type_name()));
            }
            let list = stored_list(&citems[1])?;
            let mut handler_body = Vec::with_capacity(list.len());
            for g in list.iter() {
                handler_body.extend(stored_goals(m, g)?);
            }
            Ok(vec![Goal::Catch {
                pattern: value_to_term(&citems[0])?,
                handler_body,
                body: block(1)?,
            }])
        }
        _ => {
            let mut args = Vec::with_capacity(items.len());
            for item in items.iter() {
                args.push(value_to_term(item)?);
            }
            Ok(vec![Goal::Call { head: name, args }])
        }
    }
}

/// A `test.*` wrapped-goal argument → the body goals to enumerate, over the
/// three goal forms `apply` accepts:
///
/// - **Call form** (the glossary examples: `test.ok(range.to(5, 0, 10))`):
///   the argument box reconstructs through [`stored_goal`] — a plain call
///   box's items ARE the call arguments (the caller's variables inside stay
///   live; `for_each_solution` restores the subst afterwards, so a
///   successful `test.ok` leaves no bindings behind), and a control
///   construct's box reconstructs to its IR shape.
/// - **Clause form** (an inline `[x]:: … end`): the body enumerates with
///   the clause's own variables — fresh at lowering (each clause literal
///   scopes its own), so no alpha-rename is needed here; free parameter
///   slots enumerate as fresh variables.
/// - **Dynamic form** (a variable): dereferences to a call box →
///   [`stored_goal`], or to a stored clause value → [`stored_clause_body`]
///   (where `apply` throws, the test surface can run the loaded shape).
///   Unbound → the `apply` precedent's throw.
fn wrapped_goal_body(m: &mut Machine, arg: &Term) -> Result<Vec<Goal>, Value> {
    match arg {
        Term::Box { .. } => {
            let v = match materialize(&m.subst, arg) {
                Some(v) => v,
                None => {
                    // the only None route: a map-shaped item with a
                    // non-ground inner key cannot be produced (ADR-0004)
                    return Err(type_mismatch("goal", "unproducible map key"));
                }
            };
            // A clause value re-embedded from a stored body arrives as a
            // plain box (head = the clause ident) — value_to_term has no
            // Term::Clause arm — so route it to the clause reader like the
            // dynamic arm does; only non-clause boxes are goal-value
            // reconstructions.
            if let ValueData::Box { id, .. } = &*v.0 {
                if *id == crate::idents::CLAUSE {
                    return Ok(stored_clause_body(m, &v)?.1);
                }
            }
            Ok(stored_goals(m, &v)?)
        }
        Term::Clause { body, .. } => {
            // Fresh-at-lowering scope: enumerate the body as-is. Parameter
            // slots are not unified against anything (no call arguments) —
            // free slots behave as fresh variables.
            Ok(body.clone())
        }
        Term::Var { .. } => {
            let v = match materialize(&m.subst, arg) {
                Some(v) => v,
                None => return Err(type_mismatch("goal", "var")),
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, .. } if *id == crate::idents::CLAUSE => {
                    Ok(stored_clause_body(m, &d)?.1)
                }
                ValueData::Box { .. } => stored_goals(m, &d),
                _ => Err(type_mismatch("goal", d.type_name())),
            }
        }
        t => Err(type_mismatch("goal", &term_shape_name(m, t))),
    }
}

/// `list.count/2` — `list.count(count, goal)`: enumerate the wrapped goal to
/// quiescence (the collect mechanism's `for_each_solution`), unify `count`
/// with the number of solutions. The counting sibling of `list.collect` —
/// same enumeration, no materialized list. The wrapped goal may be a call
/// form, an inline clause literal (free parameter slots enumerate as fresh
/// variables), or a variable carrying either (the `wrapped_goal_body`
/// contract, stdlib.md "Runtime vs. test assertions"); a throw inside the
/// wrapped goal propagates as-is. Deterministic: one solution, and it
/// re-runs whole under backtracking (the collect precedent). This is the
/// primitive the glossary's `test.ok`/`test.fail` clauses assert over
/// (ADR-0025 Tier-M migration): succeed-iff-≥1 and the zero-solutions mirror
/// are `try_then_else` over the count.
pub fn list_count(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let body = match wrapped_goal_body(m, &args[1]) {
        Ok(body) => body,
        Err(v) => return Flow::Throw(v),
    };
    let mut solutions = 0usize;
    match m.for_each_solution(body, |_| solutions += 1) {
        Err(v) => Flow::Throw(v),
        Ok(()) => {
            let out = match materialize(&m.subst, &args[0]) {
                Some(v) => v,
                None => return Flow::Fail,
            };
            if unify_term_value(&mut m.subst, &args[0], &Value::int(solutions as i64)) {
                Flow::Proceed
            } else {
                let _ = out;
                Flow::Fail
            }
        }
    }
}

/// `string.display/2` — `string.display(out, value)`: render `value`
/// display-style (the `log` precedent — names over ids, `_` for unnamed
/// vars) and unify the string into `out`. Always succeeds: any value renders,
/// including unbound variables (their display form). This is the clause-side
/// message builder the test assertions label their reports with
/// (`string.display(goal)` is exactly the old `wrapped_goal_label`).
pub fn string_display(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[1]) {
        Some(v) => v,
        None => return Flow::Fail, // non-ground map key: goal failure
    };
    let rendered = Value::string(printer::render_display(&v, &m.idents));
    if unify_term_value(&mut m.subst, &args[0], &rendered) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `string.concat/3` — `string.concat(out, a, b)`: concatenation (stdlib.md
/// Strings: `+` is int/float only, so concatenation is a stdlib predicate).
/// Pure `int_op` discipline: deref `a`, `b`; both must be ground strings,
/// else `type_mismatch("string", received)`; unify `out` with the
/// concatenation (binding it when unbound, checking it when bound). UTF-8
/// closedness is free (Rust strings are UTF-8).
pub fn string_concat(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(sa) = &*a.0 else {
        return Flow::Throw(type_mismatch("string", a.type_name()));
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(sb) = &*b.0 else {
        return Flow::Throw(type_mismatch("string", b.type_name()));
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if unify_values(&mut m.subst, &out, &Value::string(format!("{sa}{sb}"))) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

// ---- Phase ⑤: the database surface (ADR-0021's middle layer + the write
//      stand-ins; ADR-0022(g) as amended) ----

/// One `db.datom` slot's binding shape (the classifier shared by `db.datom`
/// and `db.query`'s planner). Slot readings are fail-never-error: a bound
/// entity/attr slot that is not a ref value can never match a stored uuid
/// value and fails the goal; an unknown attr and a plain miss fail; only the
/// write stand-ins' decode errors and `TxError`s throw.
#[derive(Debug, Clone)]
enum SlotClass {
    /// An id-less var or unbound after deref: probe `None`, unify per row.
    Free,
    /// A ref value (0-item box — the ADR-0019 uuid-value convention): probe
    /// by uuid.
    Ref(uuid::Uuid),
    /// A ground non-ref value: a filter probe in the value slot; in the
    /// entity/attr slots it can never match a stored uuid value (int,
    /// string, non-empty box, map — database.md's fully-ground-or-free
    /// reading).
    Ground(Value),
    /// A value containing id-less vars (only reachable in the value slot):
    /// database.md — "plans as a free slot and unifies per solution". The
    /// value itself is not carried — per-row unification re-materializes the
    /// slot term, so only the classification matters here.
    Partial,
}

/// Classify one slot term: materialize + deref against the machine subst
/// (the `int_op` discipline — a clause call aliases its renamed params to
/// the caller's args, so a slot can be a var chain). `None` = the term cannot
/// materialize (a map-shaped slot with a non-ground inner key) — goal
/// failure, the standard ADR-0004 reading. A value with any unresolved var
/// leaf classifies as `Partial` — an id-carrying trail is NOT a filter (it
/// is an unmaterialized goal variable here, not a storable varref datum),
/// so it plans free and unifies per solution.
fn classify_slot(m: &Machine, t: &Term) -> Option<SlotClass> {
    let v = deref_value(&m.subst, &materialize(&m.subst, t)?);
    match &*v.0 {
        ValueData::Var { .. } => Some(SlotClass::Free),
        _ => {
            let rv = resolve_value(&m.subst, &v);
            if !resolved(&m.subst, &rv) {
                return Some(SlotClass::Partial);
            }
            if rv.is_ref() {
                Some(SlotClass::Ref(rv.ref_id()?))
            } else {
                Some(SlotClass::Ground(rv))
            }
        }
    }
}

/// Probe for an entity/attr slot: `Err(())` = the slot can never match a
/// stored uuid value (the goal fails — never an error); `Ok(None)` = free;
/// `Ok(Some(u))` = the uuid probe.
fn ea_probe(c: SlotClass) -> Result<Option<uuid::Uuid>, ()> {
    match c {
        SlotClass::Free => Ok(None),
        SlotClass::Ref(u) => Ok(Some(u)),
        SlotClass::Ground(_) | SlotClass::Partial => Err(()),
    }
}

/// Probe for the value slot: a ground value (refs included) filters; free
/// and partially-ground slots plan free and unify per row.
fn v_probe(c: SlotClass) -> Option<Value> {
    match c {
        SlotClass::Free | SlotClass::Partial => None,
        SlotClass::Ref(u) => Some(Value::box_(u, Vec::new())),
        SlotClass::Ground(v) => Some(v),
    }
}

/// Unify one pattern's three slot terms against a datom's components (entity
/// and attribute as ref values, the stored value as-is). A bound slot's
/// materialization is its bound value, so the unify is a check (skip the row
/// on failure); a free or partially-ground slot binds per row — the dynamic
/// dereference that lets an outer join level tighten an inner one.
fn unify_slots(subst: &mut Subst, slots: [&Term; 3], row: &Datom) -> bool {
    let comps = [
        Value::box_(row.entity, Vec::new()),
        Value::box_(row.attribute, Vec::new()),
        row.value.clone(),
    ];
    for (slot, comp) in slots.into_iter().zip(comps.iter()) {
        if !unify_term_value(subst, slot, comp) {
            return false;
        }
    }
    true
}

/// `db.datom/3` — the ADR-0021 pattern goal. Binding-shape dispatch through
/// `Checkout::datoms` (all eight shapes, AVET gating included — the engine's
/// `plan_datom` owns index choice); solutions stream in the serving index's
/// order, one per stored datom (duplicate asserts match twice, adjacent;
/// retracted datoms absent; unknown attrs and plain misses fail — never an
/// error). Attribute and entity slots are attr/entity uuids: box literals
/// resolve at the caller through the ident table (database.md's "idents
/// resolve at the caller" — there is no `db.ident` builtin; resolution is a
/// user clause over this goal).
///
/// A row-walking generator shaped like `range_to`: rows are the
/// **snapshot-at-call** materialization (pin 2 — reads are pure; a
/// transaction committed later in the same entry never affects an in-flight
/// enumeration, and a choicepoint held across a `db.transact` never sees the
/// new rows on resume). Per row, the three slots bind via
/// `unify_term_value`; a later row whose partially-ground value slot fails
/// to unify is skipped (continue advancing), not the whole goal. The final
/// candidate proceeds without a choicepoint (the `range_yield` resume
/// contract: `Proceed` ⇔ a candidate was just bound, no further candidate).
pub fn db_datom(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let (rows, next, e, a, v) = match cont {
        None => {
            let (Some(ec), Some(ac), Some(vc)) = (
                classify_slot(m, &args[0]),
                classify_slot(m, &args[1]),
                classify_slot(m, &args[2]),
            ) else {
                return Flow::Fail; // non-ground map key in a slot: goal failure
            };
            let (Ok(ep), Ok(ap)) = (ea_probe(ec), ea_probe(ac)) else {
                // An entity/attr slot holding a non-ref value can never match
                // a stored uuid value: fail-never-error (pinned decision 4).
                return Flow::Fail;
            };
            let vp = v_probe(vc);
            let rows: Vec<Datom> = m.checkout.datoms(ep, ap, vp.as_ref()).collect();
            (
                rows,
                0usize,
                args[0].clone(),
                args[1].clone(),
                args[2].clone(),
            )
        }
        Some(Cont::DatomRows {
            rows,
            next,
            e,
            a,
            v,
        }) => (rows.clone(), *next, e.clone(), a.clone(), v.clone()),
        // Conts never cross builtins (Resume::Builtin re-dispatches the same
        // head); kept total like the test generators' arms.
        Some(_) => return Flow::Fail,
    };
    for k in next..rows.len() {
        let snapshot = m.subst.clone();
        if unify_slots(&mut m.subst, [&e, &a, &v], &rows[k]) {
            return if k + 1 < rows.len() {
                Flow::Choice(Cont::DatomRows {
                    rows,
                    next: k + 1,
                    e,
                    a,
                    v,
                })
            } else {
                Flow::Proceed // final candidate: no choicepoint follows
            };
        }
        m.subst = snapshot;
    }
    Flow::Fail
}

/// The named pattern variables of a `db.query` unit, written-order first
/// occurrence, deduplicated by `VarId` — the `out` map's keys. Placeholders
/// (`name: None`) are excluded; a materialized placeholder re-embeds with the
/// display name `"_"`, and `_` cannot be written as a variable name in source
/// (it lowers to a fresh unnamed var), so skipping that name excludes exactly
/// the placeholders.
fn collect_pattern_vars(plans: &[PatternPlan]) -> Vec<(String, VarId)> {
    fn walk(t: &Term, out: &mut Vec<(String, VarId)>, seen: &mut std::collections::HashSet<VarId>) {
        match t {
            Term::Var { name: Some(n), id } if n != "_" => {
                if seen.insert(id.clone()) {
                    out.push((n.clone(), id.clone()));
                }
            }
            Term::Box { items, .. } => items.iter().for_each(|i| walk(i, out, seen)),
            Term::Map { entries } => entries.iter().for_each(|(k, v)| {
                walk(k, out, seen);
                if let Some(v) = v {
                    walk(v, out, seen);
                }
            }),
            // Int/Str/Clause: no variable leaves (and value_to_term never
            // produces a Clause term — clause values are plain boxes).
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for p in plans {
        for s in &p.slots {
            walk(s, &mut out, &mut seen);
        }
    }
    out
}

/// Advance the `db.query` join odometer to the next full combination.
/// `indices[level]` is the next untried row at that level; `bases[level]`
/// is the scratch subst as of entering the level (restored when a deeper
/// level pops). Per row, each slot derefs against the scratch (outer levels'
/// bindings tighten inner filtering); a row whose bound slots don't match is
/// skipped. `None` = exhausted everywhere. Same plans + same indices + same
/// base ⇒ the same sequence of combinations (planner-determinism holds by
/// construction).
///
/// Resume contract: the first call enters at level 0 (indices all zero —
/// no solution yet). A resume re-enters at the DEEPEST level, whose scan
/// position persisted past the last solution's row, after replaying the
/// prefix — each ancestor level re-unifies its matched row (`indices[j] -
/// 1`) to rebuild the per-level entry states; the prefix is deterministic,
/// so the replay cannot fail. Resuming at the top instead would declare
/// exhaustion as soon as level 0's rows ran out, dropping every deeper
/// combination after the first solution. Pops walk the same contract: an
/// exhausted level rewinds to its entry state and the parent continues
/// from its own persisted position; a fresh descent (a parent matched a
/// NEW row) resets the child's scan.
fn join_next_solution(plans: &[PatternPlan], indices: &mut [usize], base: &Subst) -> Option<Subst> {
    let mut scratch = base.clone();
    let mut bases: Vec<Subst> = Vec::new();
    let first_call = indices.iter().all(|&i| i == 0);
    let mut level = if first_call { 0 } else { plans.len() - 1 };
    if !first_call {
        for j in 0..plans.len() - 1 {
            bases.push(scratch.clone());
            let k = indices[j] - 1; // the row that produced the last solution
            if !unify_slots(
                &mut scratch,
                [&plans[j].slots[0], &plans[j].slots[1], &plans[j].slots[2]],
                &plans[j].rows[k],
            ) {
                // Unreachable: the prefix replays deterministically.
                return None;
            }
        }
        bases.push(scratch.clone()); // the deepest level's entry state
    }
    loop {
        if level == plans.len() {
            return Some(scratch); // full combination bound; indices hold the resume points
        }
        if bases.len() <= level {
            // Fresh descent: remember the level's entry state; deeper levels
            // restart their scan. Level 0's scan position persists across
            // CALLS (it rides in the Cont's indices — a fresh call continues
            // where the last solution left off); its entry state is exactly
            // base, pushed here from the untouched call-start scratch.
            bases.push(scratch.clone());
            if level != 0 {
                indices[level] = 0;
            }
        } else {
            // Re-entry after a pop (deeper level exhausted): rewind to this
            // level's entry state — discarding the popped level's bindings —
            // and continue from where the scan left off.
            scratch = bases[level].clone();
        }
        let mut matched = false;
        while indices[level] < plans[level].rows.len() {
            let k = indices[level];
            indices[level] += 1;
            let row_base = scratch.clone();
            if unify_slots(
                &mut scratch,
                [
                    &plans[level].slots[0],
                    &plans[level].slots[1],
                    &plans[level].slots[2],
                ],
                &plans[level].rows[k],
            ) {
                matched = true;
                break;
            }
            scratch = row_base;
        }
        if matched {
            bases.truncate(level + 1); // deeper bases are stale
            level += 1;
        } else if level == 0 {
            return None;
        } else {
            level -= 1; // exhausted here; pop and continue the outer scan
        }
    }
}

/// `db.query/2` — the planned unit (ADR-0021), data-in/data-out. Patterns
/// are ordinary `db.datom(e, a, v)` boxes in a list. The unit is evaluated
/// against one checkout: the pattern list materializes at call time
/// (enclosing bindings enter as constants), each pattern's rows are
/// materialized at entry (the unit is pure — no write goal can run inside it
/// — so entry-time snapshots are the one-checkout contract), the planner
/// permutes patterns for selectivity (the only reordering anywhere), and the
/// join runs over a scratch subst.
///
/// `out` binds to the variable bindings: a map with one item per *named*
/// pattern variable (placeholders excluded; distinct `VarId`s deduped;
/// written-order first occurrence), keyed by the id-carrying variable
/// reference (ground by definition — database.md "an id-carrying variable
/// reference is a ground, storable value") and mapped to the variable's
/// scratch-resolved value. Patterns are pattern-local: free variables bind
/// inside the unit and flow out only through `out`; the machine subst only
/// ever sees `out`'s unification. `out` is unified, not assigned — an `out`
/// term that fails to unify with the bindings map fails the goal (ordinary
/// unification).
///
/// The v1 planner is a fixed shape-class ranking with no statistics — the
/// placeholder stance for #52: rank + stable sort at unit entry, fixed plan,
/// dynamic slot deref at row-evaluation time. Planner-determinism holds by
/// construction: same query + same checkout ⇒ same plan ⇒ same order.
/// Wrong pattern heads and arities throw `db.error.does_not_exist` (the
/// pattern *is* the call — a dispatch miss); a non-box item throws
/// `db.error.type_mismatch("pattern box", received)`; a non-list pattern
/// argument throws `db.error.type_mismatch("list", received)`; an empty
/// pattern list yields one solution, `out` = the empty map.
pub fn db_query(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let (patterns, mut indices, base, vars, out) = match cont {
        None => {
            // 1. Evaluate the pattern list (data-in).
            let Some(v) = materialize(&m.subst, &args[1]) else {
                return Flow::Fail; // non-ground map key: goal failure
            };
            let d = deref_value(&m.subst, &v);
            let ValueData::Box { id: list_id, items } = &*d.0 else {
                return Flow::Throw(type_mismatch("list", d.type_name()));
            };
            if *list_id != crate::idents::LIST {
                return Flow::Throw(type_mismatch("list", d.type_name()));
            }
            // 2. Validate patterns: each a `db.datom`-headed 3-item box (the
            //    pattern IS the call — a wrong head or arity is a dispatch
            //    miss, rendered by ident name when the session table knows
            //    it, `<box:…>` otherwise, matching the does-not-exist
            //    convention).
            let mut written: Vec<PatternPlan> = Vec::with_capacity(items.len());
            for item in items {
                let ValueData::Box {
                    id: head,
                    items: slots,
                } = &*item.0
                else {
                    return Flow::Throw(type_mismatch("pattern box", item.type_name()));
                };
                if *head != crate::idents::id("db.datom") {
                    let name = m
                        .idents
                        .name(head)
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("<box:{head}>"));
                    return Flow::Throw(does_not_exist(&name, slots.len()));
                }
                if slots.len() != 3 {
                    return Flow::Throw(does_not_exist("db.datom", slots.len()));
                }
                // Re-embed the slot values as live terms: enclosing bindings
                // entered as constants above; free slots keep their variable
                // identity and stay live against the subst.
                let mut st = Vec::with_capacity(3);
                for s in slots {
                    match value_to_term(s) {
                        Ok(t) => st.push(t),
                        Err(e) => return Flow::Throw(e),
                    }
                }
                written.push(PatternPlan {
                    rows: Vec::new(),
                    slots: [st.remove(0), st.remove(0), st.remove(0)],
                });
            }
            if written.is_empty() {
                // One solution, out = the empty map; nothing to plan.
                if unify_term_value(&mut m.subst, &args[0], &Value::map(im::OrdMap::new())) {
                    return Flow::Proceed;
                }
                return Flow::Fail;
            }
            // 3. Plan (v1 placeholder for #52): classify each pattern's
            //    three slots at unit entry, rank by shape class, stable-sort
            //    (written order preserved within a class). Shape classes:
            //    3 bound = 0; attr+value = 1; entity+attr = 2; attr only = 3;
            //    entity only = 4 (the entity+value shape ranks here too —
            //    db.rs serves both as an EAVT range on the entity prefix);
            //    value-only/nothing = 5.
            let mut ranked: Vec<(usize, PatternPlan)> = Vec::with_capacity(written.len());
            for plan in written {
                let (Some(ec), Some(ac), Some(vc)) = (
                    classify_slot(m, &plan.slots[0]),
                    classify_slot(m, &plan.slots[1]),
                    classify_slot(m, &plan.slots[2]),
                ) else {
                    return Flow::Fail;
                };
                let e_bound = matches!(ec, SlotClass::Ref(_));
                let a_bound = matches!(ac, SlotClass::Ref(_));
                let v_bound = matches!(vc, SlotClass::Ref(_) | SlotClass::Ground(_));
                // Rows: the entry-time snapshot. Entity/attr slots holding
                // non-ref values can never match a stored uuid value — empty
                // rows, fail-never-error.
                let rows: Vec<Datom> = match (ea_probe(ec), ea_probe(ac)) {
                    (Ok(ep), Ok(ap)) => {
                        let vp = v_probe(vc);
                        m.checkout.datoms(ep, ap, vp.as_ref()).collect()
                    }
                    _ => Vec::new(),
                };
                let rank = match (e_bound, a_bound, v_bound) {
                    (true, true, true) => 0,
                    (false, true, true) => 1,
                    (true, true, false) => 2,
                    (false, true, false) => 3,
                    (true, false, _) => 4,
                    _ => 5,
                };
                ranked.push((
                    rank,
                    PatternPlan {
                        rows,
                        slots: plan.slots,
                    },
                ));
            }
            ranked.sort_by_key(|(r, _)| *r);
            // 4. Vars in written order — collected before the sort.
            let patterns: Vec<PatternPlan> = ranked.into_iter().map(|(_, p)| p).collect();
            let vars = collect_pattern_vars(&patterns);
            let indices = vec![0; patterns.len()];
            (patterns, indices, m.subst.clone(), vars, args[0].clone())
        }
        Some(Cont::QueryJoin {
            patterns,
            indices,
            base,
            out,
            vars,
        }) => (
            patterns.clone(),
            indices.clone(),
            base.clone(),
            vars.clone(),
            out.clone(),
        ),
        Some(_) => return Flow::Fail, // conts never cross builtins
    };
    match join_next_solution(&patterns, &mut indices, &base) {
        None => Flow::Fail,
        Some(scratch) => {
            // `out`: one item per named pattern variable, keyed by the
            // id-carrying varref (the first real consumer of the decided
            // groundness machinery), mapped to its scratch-resolved value.
            let mut map = im::OrdMap::new();
            for (name, id) in &vars {
                let key = Value::var_trail(name.clone(), id.clone());
                let val = resolve_value(&scratch, &key);
                map.insert(key, Some(val));
            }
            if unify_term_value(&mut m.subst, &out, &Value::map(map)) {
                Flow::Choice(Cont::QueryJoin {
                    patterns,
                    indices,
                    base,
                    out,
                    vars,
                })
            } else {
                Flow::Fail // out is unified, not assigned
            }
        }
    }
}

/// `ConstraintKind` → its ident value, for the `db.error.constraint` slot.
/// `Required` maps to `db.schema.attr_required()` for totality: requiredness
/// rides the schema machinery (there is no `db.constraint.required` value).
/// Note the phase-⑤ plan expected `Required` to be unreachable through the
/// write stand-ins, but `db.rs` runs the requiredness check inside
/// `Db::transact`'s `check_constraints` — a declaration that strands an
/// existing member surfaces here (exercised by test).
fn constraint_ident(kind: ConstraintKind) -> uuid::Uuid {
    match kind {
        ConstraintKind::One => crate::idents::DB_CONSTRAINT_ONE,
        ConstraintKind::Unique => crate::idents::DB_CONSTRAINT_UNIQUE,
        ConstraintKind::Required => crate::idents::DB_SCHEMA_ATTR_REQUIRED,
    }
}

/// `db.transact/1` / `db.retract/1` — the write stand-ins (ADR-0022(g) as
/// amended, the fourth prototype stand-in): each call is one transaction —
/// a list of `[entity, attr, value]` triples (3-item list boxes; the
/// DB-notation triples of database.md have no concrete-syntax reading yet —
/// #2 territory — so the list form is the v1 stand-in notation) — asserted
/// or retracted against the session basis, stamped with an auto-minted
/// UUIDv7 command id (the approval flow, #9, is open — the stand-in approves
/// itself). Like `log`, this rides no handler machinery; it migrates onto
/// ADR-0011 / the command ADR with the real transaction surface.
///
/// Deterministic, single-solution: `Flow::Proceed` on success. Entity and
/// attr slots must be ref values (`ref_id()`); the value slot is any value
/// (groundness is `Db::transact`'s check — assert never binds). Wrong shapes
/// anywhere throw `db.error.type_mismatch("[entity, attr, value]", received)`
/// (a decode problem, not a miss — pinned decision 4); the received name is
/// the offending value's type (a k-item list is a box: the arity detail
/// lives in the expected notation). `TxError`s surface as standard throws:
/// `NonGroundValue` → `db.error.type_mismatch("ground", "var")` ("ground" is
/// the expected store-shape name — a stand-in choice, revisited with the
/// transaction ADR); `ConstraintViolation` → the new
/// `db.error.constraint(entity, attr, constraint)`. A rejected transaction
/// writes nothing; transactions are effects and are never rolled back by
/// backtracking.
pub fn db_write(m: &mut Machine, args: &[Term], _cont: Option<&Cont>, op: Op) -> Flow {
    let Some(v) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: goal failure (ADR-0004)
    };
    let d = deref_value(&m.subst, &v);
    let bad = |received: &str| type_mismatch("[entity, attr, value]", received);
    let ValueData::Box { id: list_id, items } = &*d.0 else {
        return Flow::Throw(bad(d.type_name()));
    };
    if *list_id != crate::idents::LIST {
        return Flow::Throw(bad(d.type_name()));
    }
    let mut triples = Vec::with_capacity(items.len());
    for item in items {
        let ValueData::Box {
            id: t_id,
            items: triple_items,
        } = &*item.0
        else {
            return Flow::Throw(bad(item.type_name()));
        };
        if *t_id != crate::idents::LIST || triple_items.len() != 3 {
            return Flow::Throw(bad(item.type_name()));
        }
        let (Some(e), Some(a)) = (triple_items[0].ref_id(), triple_items[1].ref_id()) else {
            let offending = if triple_items[0].ref_id().is_none() {
                &triple_items[0]
            } else {
                &triple_items[1]
            };
            return Flow::Throw(bad(offending.type_name()));
        };
        // Ground-before-assert at the goal layer (database.md: "a transaction
        // never contains an unbound var; every variable must materialize
        // before assert"): fully resolve the value slot and reject any
        // remaining var leaf. `Value::ground()` alone cannot do this — an
        // unbound goal variable materializes to an id-carrying trail, which
        // the value model counts as ground (a storable varref) — but in v1
        // varrefs-as-data have no producer, so any surviving leaf is an
        // unmaterialized variable and the write is rejected (assert never
        // binds). The stored value is the fully resolved one.
        let rv = resolve_value(&m.subst, &triple_items[2]);
        if !resolved(&m.subst, &rv) {
            return Flow::Throw(type_mismatch("ground", "var"));
        }
        triples.push((e, a, rv));
    }
    match m.transact(op, triples) {
        Ok(_) => Flow::Proceed,
        Err(TxError::NonGroundValue { .. }) => Flow::Throw(type_mismatch("ground", "var")),
        Err(TxError::ConstraintViolation {
            entity,
            attribute,
            constraint,
        }) => Flow::Throw(constraint_violation(
            entity,
            attribute,
            constraint_ident(constraint),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::lower::lower;
    use crate::parser::parse_top;

    /// Lower + run a source snippet, collecting (bindings | throw) per step.
    fn run(src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let mut machine = Machine::new();
        let (goal, named) = lower(&items, &mut machine.idents).expect("lower failed");
        machine
            .ask(goal, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect()
    }

    #[test]
    fn string_concat_binds_and_checks() {
        // happy path (the transcript's entry)
        let steps = run(r#"string.concat(out, "foo", "bar"), log(out)"#);
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(Value::string("foobar".into()))
        );
        // bound-out check: ground out unifies or fails
        assert_eq!(run(r#"string.concat("foobar", "foo", "bar")"#).len(), 1);
        assert!(run(r#"string.concat("nope", "foo", "bar")"#).is_empty());
        // non-string operand throws (deref'd var operand reports its binding)
        let mismatch = |src: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string("string".into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        mismatch("string.concat(out, 1, \"b\")", "int");
        mismatch(r#"string.concat(out, "a", [1])"#, "box");
        mismatch("string.concat(out, u, \"b\")", "var");
        // strictness is reached after deref: a var chain to a string works
        let steps = run(r#"a = "x", b = a, string.concat(out, b, "y")"#);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(Value::string("xy".into()))
        );
    }

    // ---- Phase ④: throw/1 + the does_not_exist box ----

    #[test]
    fn throw_carries_any_value() {
        // a box (the bar("error") idiom — goal-shaped data, never dispatched)
        let steps = run("throw(bar(\"error\"))");
        assert_eq!(
            steps[0].as_ref().unwrap_err(),
            &Value::box_(
                crate::idents::id("bar"),
                vec![Value::string("error".into())]
            )
        );
        // a plain int
        let steps = run("throw(42)");
        assert_eq!(steps[0].as_ref().unwrap_err(), &Value::int(42));
        // a standard error box
        let steps = run("throw(db.error.type_mismatch(\"int\", \"string\"))");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("int".into()));
        // computed payload: a var bound at run time (ADR-0011 decision 6)
        let steps = run("p = \"boom\", throw(p)");
        assert_eq!(
            steps[0].as_ref().unwrap_err(),
            &Value::string("boom".into())
        );
    }

    #[test]
    fn non_ground_map_payload_fails_the_throw() {
        // the None-materialization pin: a map-shaped payload with a
        // non-ground key cannot be produced — the throw FAILS (ADR-0004's
        // dynamic rule), it does not throw
        assert!(run("throw({_, 1})").is_empty());
    }

    #[test]
    fn does_not_exist_builds_the_standard_box() {
        // phase ④: the dispatch-miss throw joins the ADR-0016 enum —
        // db.error.does_not_exist(name, arity), db.shape([string(), int()])
        let v = does_not_exist("oops", 1);
        let (head, items) = v.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items[0], Value::string("oops".into()));
        assert_eq!(items[1], Value::int(1));
        // division keeps its doubled-slash name as the slot
        let v = does_not_exist("/", 3);
        let (_, items) = v.resolve_box().unwrap();
        assert_eq!(items[0], Value::string("/".into()));
        assert_eq!(items[1], Value::int(3));
    }

    #[test]
    fn stored_clause_body_reconstructs_the_loader_shape() {
        // the loader's compile output: box(clause, [params-list, goals-list])
        // — the read side rebuilds Goal::Call forms; builtin heads resolve
        // through Machine::new's seeds, and the whole clause alpha-renames to
        // fresh ids with one map (stored ids are loader-scoped per clause —
        // ADR-0025's idempotent load — so they routinely collide with the
        // consuming goal's live variables; re-embed renames)
        let m = Machine::new();
        let x = VarId::scoped(0);
        let min = VarId::scoped(1);
        let v = Value::box_(
            crate::idents::CLAUSE,
            vec![
                Value::list(vec![
                    Value::var_trail("x".into(), x.clone()),
                    Value::var_trail("min".into(), min.clone()),
                ]),
                Value::list(vec![
                    Value::box_(
                        crate::idents::id(">="),
                        vec![
                            Value::var_trail("x".into(), x.clone()),
                            Value::var_trail("min".into(), min.clone()),
                        ],
                    ),
                    Value::box_(
                        crate::idents::id("range.to"),
                        vec![Value::int(2), Value::int(0), Value::int(3)],
                    ),
                ]),
            ],
        );
        let (params, body) = stored_clause_body(&m, &v).unwrap();
        assert_eq!(params.len(), 2);
        assert_eq!(body.len(), 2);
        let Goal::Call { head, args } = &body[0] else {
            panic!("expected a call, got {:?}", body[0])
        };
        assert_eq!(head, ">=");
        // the rename preserves co-references with ONE fresh id per stored id:
        // the body's x is the params' x, and both are fresh (distinct from the
        // stored 0/1 and from each other)
        let Term::Var { id: renamed_x, .. } = &args[0] else {
            panic!("expected a var, got {:?}", args[0])
        };
        assert_ne!(*renamed_x, x);
        assert_ne!(*renamed_x, min);
        let Term::Var {
            id: renamed_min, ..
        } = &args[1]
        else {
            panic!("expected a var, got {:?}", args[1])
        };
        assert_ne!(renamed_min, renamed_x);
        let Term::Var { id: param_x, .. } = &params[0] else {
            panic!("expected a var, got {:?}", params[0])
        };
        assert_eq!(param_x, renamed_x, "params and body share one scope");
        let Goal::Call { head, args } = &body[1] else {
            panic!("expected a call, got {:?}", body[1])
        };
        assert_eq!(head, "range.to");
        assert_eq!(args[0], Term::Int(2));

        // unknown head id → the does_not_exist throw (the apply precedent)
        let ghost = uuid::Uuid::now_v7();
        let v = Value::box_(
            crate::idents::CLAUSE,
            vec![
                Value::list(vec![]),
                Value::list(vec![Value::box_(ghost, vec![])]),
            ],
        );
        let (head, _) = stored_clause_body(&m, &v)
            .unwrap_err()
            .resolve_box()
            .unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));

        // a non-call goal value (the loader produces only call boxes) —
        // honest type_mismatch, not half-understood IR
        let v = Value::box_(
            crate::idents::CLAUSE,
            vec![Value::list(vec![]), Value::list(vec![Value::int(42)])],
        );
        let err = stored_clause_body(&m, &v).unwrap_err();
        let (head, items) = err.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("goal value".into()));

        // not a clause box at all
        let err = stored_clause_body(&m, &Value::int(1)).unwrap_err();
        let (head, _) = err.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
    }
}
