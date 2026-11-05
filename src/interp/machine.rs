//! The DFS solver kernel (ADR-0022(b)): a depth-first backtracking enumerator
//! with sequential conjunction, over an explicit choicepoint stack.
//!
//! State shape: `subst` is a persistent `im::HashMap` (O(1) snapshots for
//! choicepoints and for `!=`'s throwaway probe); each choicepoint records the
//! pending goals, a subst snapshot, and a `Resume` that re-enters the
//! generator builtin with its private [`Cont`] on revisit. Phase-1 builtins
//! are deterministic, so the resume hook is exercised only by the test-only
//! generator — phase ②'s `range.to` slots in as the first real resume without
//! a kernel rewrite (no eager `Vec<Solution>` collection).
//!
//! Behavior contract: first failure backtracks to the most recent choicepoint
//! (restoring subst + pending goals); exhaustion of all choicepoints ends the
//! stream; a dispatch miss throws does-not-exist (ADR-0022(d) as amended
//! 2026-11-05); a throw unwinds the entire stream (no catch in phase 1 — the
//! root boundary is the REPL's job, ADR-0022(h)).

#[cfg(test)]
use crate::interp::builtins::BuiltinFn;
use crate::interp::builtins::{self, Cont, Flow};
use crate::interp::ir::{Goal, Term};
use crate::interp::printer::Idents;
use crate::interp::unify::{Subst, resolve_value};
use crate::value::{Value, VarId};
use std::collections::VecDeque;

/// One enumeration step of the solution stream.
#[derive(Debug)]
pub enum Step {
    Solution(Solution),
    Fail,
    Thrown(Value),
}

/// One solution: the named top-level variables, deref'd, in display
/// (first-occurrence) order. Still-unbound vars carry an id-less
/// `Value::var`, which renders `name = _`.
#[derive(Debug)]
pub struct Solution {
    pub bindings: Vec<(String, Value)>,
}

/// How to re-enter a generator builtin when its choicepoint is revisited.
#[derive(Debug)]
enum Resume {
    Builtin {
        head: String,
        args: Vec<Term>,
        cont: Cont,
    },
}

/// A suspended alternative: the goals still to prove, the subst as of the
/// choice, and the generator re-entry.
struct ChoicePoint {
    goals: VecDeque<Goal>,
    subst: Subst,
    resume: Resume,
}

pub struct Machine {
    pub(crate) subst: Subst,
    pub(crate) idents: Idents,
    goals: VecDeque<Goal>,
    choicepoints: Vec<ChoicePoint>,
    named: Vec<(String, VarId)>,
    /// True once a step has begun: the next step must *backtrack* (not
    /// re-run the exhausted goal deque, which would spuriously re-solve).
    /// Reset by `ask`.
    resuming: bool,
    /// `log/1` output pending drain. The machine buffers instead of writing
    /// straight to stdout so `run_session` can keep every byte going through
    /// one writer (tests capture it); the REPL drains at each yield point,
    /// which preserves ordering against solution lines.
    emitted: VecDeque<String>,
    /// Dynamically-registered builtins — test-only in phase 1 (the static
    /// table dispatches by match; a generator builtin needs registration).
    #[cfg(test)]
    registered: std::collections::HashMap<(String, usize), BuiltinFn>,
}

/// Outcome of rewinding to the most recent choicepoint.
enum Backtrack {
    Resumed,
    Exhausted,
    Thrown(Value),
}

impl Machine {
    /// A fresh machine: empty subst, builtin heads seeded into the session
    /// reverse-ident table (ADR-0022(e)).
    pub fn new() -> Self {
        let mut idents = Idents::new();
        for name in builtins::HEAD_NAMES {
            idents.register(name);
        }
        for name in builtins::VALUE_HEAD_NAMES {
            idents.register(name);
        }
        // `mut` only matters for the test-only registration below.
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut machine = Self {
            subst: Subst::default(),
            idents,
            goals: VecDeque::new(),
            choicepoints: Vec::new(),
            named: Vec::new(),
            resuming: false,
            emitted: VecDeque::new(),
            #[cfg(test)]
            registered: std::collections::HashMap::new(),
        };
        #[cfg(test)]
        machine.register_builtin("__test.gen", 1, builtins::test_gen);
        #[cfg(test)]
        machine.register_builtin("__test.gen3", 1, builtins::test_gen3);
        machine
    }

    /// Register a builtin under `(head, arity)` (test-only in phase 1).
    #[cfg(test)]
    pub fn register_builtin(&mut self, head: &str, arity: usize, f: BuiltinFn) {
        self.registered.insert((head.to_string(), arity), f);
    }

    pub(crate) fn emit(&mut self, line: String) {
        self.emitted.push_back(line);
    }

    /// Begin enumerating solutions of `goal`, reporting `named` variables
    /// (display order) per solution. Resets all machine state: top-level
    /// entries are independent — nothing persists between asks.
    pub fn ask(&mut self, goal: Goal, named: Vec<(String, VarId)>) -> Solutions<'_> {
        self.subst = Subst::default();
        self.goals = VecDeque::from([goal]);
        self.choicepoints.clear();
        self.emitted.clear();
        self.named = named;
        self.resuming = false;
        Solutions {
            machine: self,
            done: false,
        }
    }

    /// Dispatch one call. Unknown head or arity → the does-not-exist throw
    /// (ADR-0022(d) as amended 2026-11-05). `cont` is `Some` only on
    /// choicepoint revisit.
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
            ("ok", 0) => builtins::ok0(self, args, cont),
            ("fail", 0) => builtins::fail0(self, args, cont),
            ("log", 1) => builtins::log1(self, args, cont),
            _ => {
                #[cfg(test)]
                if let Some(&f) = self.registered.get(&(head.to_string(), args.len())) {
                    return f(self, args, cont);
                }
                Flow::Throw(builtins::does_not_exist(head, args.len()))
            }
        }
    }

    /// Advance the stream by one step: run goals until a solution, a failure
    /// that exhausts all choicepoints, or a throw. On re-entry after a
    /// solution, resume by *backtracking* — re-running the exhausted goal
    /// deque would spuriously re-solve.
    fn step(&mut self) -> Step {
        if self.resuming {
            match self.backtrack() {
                Backtrack::Exhausted => return Step::Fail,
                Backtrack::Thrown(v) => return Step::Thrown(v),
                Backtrack::Resumed => {}
            }
        }
        self.resuming = true;
        loop {
            // Run phase: consume pending goals in order.
            let mut failed = false;
            'run: while let Some(goal) = self.goals.pop_front() {
                match goal {
                    Goal::Conj(gs) => {
                        // splice: flat conjunction, sequential order
                        for g in gs.into_iter().rev() {
                            self.goals.push_front(g);
                        }
                    }
                    Goal::Call { head, args } => {
                        // Snapshot before the call (O(1) im clone): a
                        // choicepoint must rewind to the state as it was
                        // BEFORE the builtin bound anything, or the resumed
                        // generator would re-unify against its own first
                        // solution. Non-choice calls just drop the snapshot.
                        let before = self.subst.clone();
                        match self.dispatch(&head, &args, None) {
                            Flow::Proceed => {}
                            Flow::Fail => {
                                failed = true;
                                break 'run;
                            }
                            Flow::Choice(cont) => {
                                self.choicepoints.push(ChoicePoint {
                                    goals: self.goals.clone(),
                                    subst: before,
                                    resume: Resume::Builtin { head, args, cont },
                                });
                            }
                            Flow::Throw(v) => return Step::Thrown(v),
                        }
                    }
                }
            }
            if !failed {
                return Step::Solution(self.collect_solution());
            }
            // Backtrack: most recent choicepoint first (restore subst +
            // pending goals), re-entering its generator.
            match self.backtrack() {
                Backtrack::Exhausted => return Step::Fail,
                Backtrack::Thrown(v) => return Step::Thrown(v),
                Backtrack::Resumed => continue,
            }
        }
    }

    /// Pop choicepoints until a generator resumes, the stack empties, or a
    /// throw surfaces. Restores subst + pending goals per choicepoint.
    fn backtrack(&mut self) -> Backtrack {
        loop {
            let Some(cp) = self.choicepoints.pop() else {
                return Backtrack::Exhausted;
            };
            self.goals = cp.goals;
            self.subst = cp.subst;
            let Resume::Builtin { head, args, cont } = cp.resume;
            // Snapshot BEFORE the resume dispatch binds — the same invariant
            // the run loop enforces with its `before` clone. A choicepoint
            // recorded after the resume bound its Nth solution would make the
            // N+1th revisit re-unify against the still-bound output var and
            // silently drop every later solution.
            let before = self.subst.clone();
            match self.dispatch(&head, &args, Some(&cont)) {
                Flow::Proceed => return Backtrack::Resumed, // exhausted cleanly
                Flow::Fail => continue,                     // backtrack further out
                Flow::Choice(next) => {
                    self.choicepoints.push(ChoicePoint {
                        goals: self.goals.clone(),
                        subst: before,
                        resume: Resume::Builtin {
                            head,
                            args,
                            cont: next,
                        },
                    });
                    return Backtrack::Resumed;
                }
                Flow::Throw(v) => return Backtrack::Thrown(v),
            }
        }
    }

    fn collect_solution(&self) -> Solution {
        let mut bindings = Vec::with_capacity(self.named.len());
        for (name, id) in &self.named {
            let v = match self.subst.get(id) {
                // deep resolve: structures may hold vars bound by later
                // goals in the conjunction (`a = foo(b, b), b = 2` must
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

/// The solution stream returned by [`Machine::ask`]: an iterator over
/// solutions, ending after a `Thrown` is yielded once (throw unwinds the
/// stream; no catch in phase 1).
pub struct Solutions<'m> {
    machine: &'m mut Machine,
    done: bool,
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
}

impl Iterator for Solutions<'_> {
    type Item = Result<Solution, Value>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.machine.step() {
            Step::Solution(s) => Some(Ok(s)),
            Step::Fail => {
                self.done = true;
                None
            }
            Step::Thrown(v) => {
                self.done = true;
                Some(Err(v))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_top;

    /// Lower + run a source snippet, collecting (bindings | throw) per step.
    fn run(src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let mut machine = Machine::new();
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine
            .ask(goal, named)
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
        // downstream goal re-runs with restored subst per solution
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
        // dropped the rest of the stream (a downstream goal also proves the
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
            thrown_string(steps[0].as_ref().unwrap_err()),
            "oops/1 does not exist"
        );
    }

    #[test]
    fn dispatch_miss_throws_does_not_exist() {
        let steps = run("oops(1)");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "oops/1 does not exist"
        );
        // arity miss on a known head is the same throw
        let steps = run("log(1, 2)");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "log/2 does not exist"
        );
        // division: head / arity 3 renders as //3
        let steps = run("x = 1 / 2");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "//3 does not exist"
        );
        // unary minus at goal position: -/1 has no builtin
        let steps = run("-y");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "-/1 does not exist"
        );
        // the @(x) box form likewise
        let steps = run("@(x)");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "@/1 does not exist"
        );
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
    fn map_key_groundness_fails_the_goal() {
        // a map with a `_` key cannot materialize (ADR-0004) → unify fails
        let steps = run("m = {_, 1}");
        assert!(steps.is_empty());
        // log of the same fails rather than printing
        let mut machine = Machine::new();
        let items = parse_top("log({_, 1})").expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let steps: Vec<_> = machine.ask(goal, named).collect();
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
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(goal, named);
        assert!(sols.next().unwrap().is_ok());
        assert_eq!(sols.take_emitted(), vec!["[1, 2, 3]\n", "hi\n"]);
    }

    #[test]
    fn resuming_exposes_the_cont_hook_for_phase_two() {
        // direct registration of the generator via the registered table:
        // the kernel hands the private Cont back on revisit
        let mut machine = Machine::new();
        let items = parse_top("__test.gen(x)").expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let sols = machine.ask(goal, named);
        let values: Vec<i64> = sols
            .filter_map(|s| s.ok())
            .map(|s| int_binding(&s.bindings, "x"))
            .collect();
        assert_eq!(values, vec![1, 2]);
    }
}
