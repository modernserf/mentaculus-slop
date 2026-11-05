//! Phase-1 builtin table (ADR-0022(g), restricted to the phase-① numeric
//! subset per the ADR-0022(c) amendment): the operator boxes, `ok`/`fail`,
//! and `log` — the one effect, shipped as a native builtin marked for later
//! migration onto the ADR-0011 handler machinery.
//!
//! Division (`//3` — head `/`, arity 3) has no builtin: any lowered `/`
//! dispatch-misses into the does-not-exist throw. Unary `-` likewise
//! (`-/1`), as does the `@(x)` box form (`@/1`).
//!
//! Error values keep their ADR-0016 shape: `db.error.type_mismatch` is a box
//! `db.error.type_mismatch(expected, received)`. Phase 1 throws plain
//! strings only for overflow and does-not-exist; standard error rendering
//! (`db.error.unhandled` root wrap) is phase ④ (ADR-0022(h)).

use crate::interp::ir::Term;
use crate::interp::machine::Machine;
use crate::interp::printer;
use crate::interp::unify::{materialize, unify_values};
use crate::value::{Value, ValueData};

/// Result of dispatching one builtin call. Phase-1 builtins are
/// deterministic (≤ 1 solution): [`Flow::Choice`] exists for the DFS kernel's
/// resume hook (ADR-0022(b)) and is produced only by the test-only generator;
/// phase ②'s `range.to` slots in as the first real resume.
#[derive(Debug)]
pub enum Flow {
    /// One solution, none further — proceed with the pending goals.
    Proceed,
    /// One solution now; `Cont` says how to re-enter the builtin on revisit.
    /// Phase-1 builtins never produce it — the hook lands now (ADR-0022(b))
    /// so phase ②'s `range.to` needs no kernel rewrite, and is exercised
    /// by the test-only generator.
    #[cfg_attr(not(test), allow(dead_code))]
    Choice(Cont),
    /// Zero solutions — backtrack normally (the fail/throw split, ADR-0011).
    Fail,
    /// Abortive escape; unwinds the entire stream in phase 1 (no `catch`).
    Throw(Value),
}

/// Builtin-private state carried across a choicepoint's resumes.
#[derive(Debug, Clone)]
pub enum Cont {
    /// Test-only generator state: the next integer to yield. Phase 2 will
    /// replace this payload with per-builtin continuation data.
    #[cfg_attr(not(test), allow(dead_code))]
    TestGen(i64),
    /// Same, for the three-solution generator (`__test.gen3`) — two solutions
    /// are not enough to catch a resume-path snapshot bug, since solutions 1
    /// and 2 pass through even a choicepoint recorded post-binding.
    #[cfg_attr(not(test), allow(dead_code))]
    TestGen3(i64),
}

/// Signature of a dynamically-registered builtin (test-only in phase 1;
/// the static table dispatches by `match` and may call the free fns here
/// directly with any signature).
#[cfg_attr(not(test), allow(dead_code))]
pub type BuiltinFn = fn(&mut Machine, &[Term], Option<&Cont>) -> Flow;

/// Head names the machine seeds into the session reverse-ident table at
/// startup ("builtins register theirs at startup", ADR-0022(e)) — the printer
/// needs them to render operator and error boxes.
pub const HEAD_NAMES: &[&str] = &[
    "=", "!=", "<", ">", "<=", ">=", "+", "-", "*", "ok", "fail", "log",
];

/// Extra head names constructed by the engine as values (not callables):
/// the standard error box, and the clause box clause literals materialize to.
pub const VALUE_HEAD_NAMES: &[&str] = &["db.error.type_mismatch", "clause"];

/// The dispatch-miss throw: `"<head>/<arity> does not exist"` (ADR-0022(d) as
/// amended 2026-11-05 — unknown head and arity miss are the same error). For
/// division this renders as `//3 does not exist`: the head is `/` and the
/// arity separator adds the second slash.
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
/// `Machine::new`; it is the proof that the DFS kernel's snapshot/restore and
/// resume machinery work before phase ②'s `range.to` becomes the first real
/// resumable builtin.
#[cfg_attr(not(test), allow(dead_code))]
pub fn test_gen(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let next = match cont {
        None => 1,
        Some(Cont::TestGen(n)) => *n,
        // a gen choicepoint can never carry a gen3 continuation
        Some(Cont::TestGen3(_)) => return Flow::Fail,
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
#[cfg_attr(not(test), allow(dead_code))]
pub fn test_gen3(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let next = match cont {
        None => 1,
        Some(Cont::TestGen3(n)) => *n,
        // a gen3 choicepoint can never carry a gen continuation
        Some(Cont::TestGen(_)) => return Flow::Fail,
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
