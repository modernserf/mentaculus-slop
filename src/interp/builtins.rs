//! The builtin table (ADR-0022(g)): the operator boxes, `ok`/`fail`, `log`
//! — the one effect, shipped as a native builtin marked for later migration
//! onto the ADR-0011 handler machinery — and, as of phase ②, the range
//! goals `range.to`/`range.through` (ADR-0017) and the membership/iteration
//! form `range`, the first real `Flow::Choice` users.
//!
//! Division (`//3` — head `/`, arity 3) has no builtin: any lowered `/`
//! dispatch-misses into the does-not-exist throw. Unary `-` likewise
//! (`-/1`), as does the `@(x)` box form (`@/1`).
//!
//! Error values keep their ADR-0016 shape: `db.error.type_mismatch` is a box
//! `db.error.type_mismatch(expected, received)`. Throws are plain strings
//! only for overflow and does-not-exist; standard error rendering
//! (`db.error.unhandled` root wrap) is phase ④ (ADR-0022(h)).

use crate::interp::ir::Term;
use crate::interp::machine::Machine;
use crate::interp::printer;
use crate::interp::unify::{deref_value, materialize, unify_values};
use crate::value::{Value, ValueData};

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
    /// Abortive escape; unwinds the entire stream (no `catch` yet).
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
];

/// Extra head names constructed by the engine as values (not callables):
/// the standard error box, and the clause box clause literals materialize to.
pub const VALUE_HEAD_NAMES: &[&str] = &["db.error.type_mismatch", "clause"];

/// The dispatch-miss throw: `"<head>/<arity> does not exist"` (ADR-0022(d) as
/// amended 2026-11-05 — unknown head and arity miss are the same error, for
/// builtins and session-store clauses alike: an arity miss on a defined name
/// has no clause at that arity and throws identically). For division this
/// renders as `//3 does not exist`: the head is `/` and the arity separator
/// adds the second slash.
pub fn does_not_exist(head: &str, arity: usize) -> Value {
    Value::string(format!("{head}/{arity} does not exist"))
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
        Some(v) => v,
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[1]) {
        Some(v) => v,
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
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => v,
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
