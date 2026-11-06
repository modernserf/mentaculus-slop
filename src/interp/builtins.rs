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

use crate::interp::ir::{Goal, Term};
use crate::interp::machine::{Machine, rename_goal, rename_term};
use crate::interp::printer;
use crate::interp::unify::{deref_value, materialize, resolve_value, resolved, unify_values};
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
    "map.collect",
    "apply",
    "try_then_else",
    "try_and",
    "string.concat",
    "catch",
    "throw",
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
    // Strict numerics: both operands must be ints (phase 1); anything else
    // throws the ADR-0016 type-mismatch box naming the offending type.
    let ValueData::Int(x) = &*a.0 else {
        return Flow::Throw(type_mismatch("number", a.type_name()));
    };
    let ValueData::Int(y) = &*b.0 else {
        return Flow::Throw(type_mismatch("number", b.type_name()));
    };
    if holds(x.cmp(y)) {
        Flow::Proceed
    } else {
        Flow::Fail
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
    // Match the box head **by uuid** (`idents::id("range.to")`), not by
    // round-tripping through the session name table.
    let range_to_head = crate::idents::id("range.to");
    let (min, max) = match &*rv.0 {
        ValueData::Box { id, items } if *id == range_to_head && items.len() == 2 => {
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
fn collect_clause<'a>(m: &'a Machine, args: &'a [Term]) -> Result<(&'a [Term], &'a [Goal]), Value> {
    match &args[1] {
        Term::Clause { params, body, .. } => Ok((params, body)),
        t => Err(type_mismatch("goal", &term_shape_name(m, t))),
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
}
