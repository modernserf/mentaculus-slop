//! The DFS solver kernel (ADR-0022(b)): a depth-first backtracking enumerator
//! with sequential conjunction, over an explicit choicepoint stack.
//!
//! State shape: `subst` is a persistent `im::HashMap` (O(1) snapshots for
//! choicepoints and for `!=`'s throwaway probe); each choicepoint records the
//! pending goals, a subst snapshot, and a `Resume` that re-enters the
//! generator builtin with its private [`Cont`] on revisit. `range.to` /
//! `range.through` / `range` are the real resumable builtins (ADR-0017);
//! the test-only generators keep proving the snapshot/restore machinery
//! (no eager `Vec<Solution>` collection).
//!
//! Session store (ADR-0022(e) as amended): `clauses` maps `(name, arity)` to
//! the registered `Term::Clause` — one clause per (name, arity), a definition
//! replacing any prior one. Clause calls are *deterministic in position*:
//! rename, unify params, splice the body onto the pending-goal deque — no
//! choicepoint at the call. Backtracking into a clause body needs zero kernel
//! changes: a generator inside the body records its choicepoint with the
//! pending goals *as of the choice*, which already include the remaining
//! renamed body goals and the caller's remaining goals (they were spliced
//! onto the same deque), so DFS resumes inside the clause and re-enters the
//! caller naturally. The store is session state: it survives `ask` (like the
//! ident table) and is not rolled back by backtracking (like `log`'s
//! stdout).
//!
//! Behavior contract: first failure backtracks to the most recent choicepoint
//! (restoring subst + pending goals); exhaustion of all choicepoints ends the
//! stream; a dispatch miss throws does-not-exist (ADR-0022(d) as amended
//! 2026-11-05); a throw unwinds the entire stream (no `catch` yet — the
//! root boundary is the REPL's job, ADR-0022(h)).

#[cfg(test)]
use crate::interp::builtins::BuiltinFn;
use crate::interp::builtins::{self, Cont, Flow};
use crate::interp::ir::{Goal, Term};
use crate::interp::printer::Idents;
use crate::interp::unify::{Subst, materialize, resolve_value, unify_values};
use crate::value::{Value, VarId};
use std::collections::{HashMap, VecDeque};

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
    /// The session clause store (ADR-0022(e) as amended): one clause per
    /// (name, arity); a definition replaces any prior one. Values are always
    /// `Term::Clause`. Session state — survives `ask`, not rolled back by
    /// backtracking; migrates into the database with the ident table when
    /// code-in-DB wires in.
    clauses: std::collections::HashMap<(String, usize), Term>,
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
            clauses: std::collections::HashMap::new(),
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

    /// Register a named clause into the session store (ADR-0022(e) as
    /// amended): replace semantics — one clause per (name, arity); a
    /// redefinition of the same (name, arity) discards the prior body.
    /// `clause` must be a `Term::Clause`.
    pub fn define(&mut self, name: &str, arity: usize, clause: Term) {
        debug_assert!(
            matches!(clause, Term::Clause { .. }),
            "Define carries Term::Clause"
        );
        self.clauses.insert((name.to_string(), arity), clause);
    }

    pub(crate) fn emit(&mut self, line: String) {
        self.emitted.push_back(line);
    }

    /// Begin enumerating solutions of `goal`, reporting `named` variables
    /// (display order) per solution. Resets the per-entry state: subst,
    /// pending goals, choicepoints, `log` output, named variables — top-level
    /// entries are independent. The *session* state persists across asks: the
    /// reverse-ident table (lowering registers into it) and the clause store
    /// (`Goal::Define` registers into it) — both are the seeds of `db.idents`
    /// and DB-resident code (ADR-0022(e) as amended).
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

    /// Dispatch one call. Static builtin table first, then the session
    /// clause store by `(head, arity)`, then the test-registered builtins;
    /// anything else is the does-not-exist throw (ADR-0022(d) as amended
    /// 2026-11-05) — an arity miss on a defined name is the same throw (no
    /// clause at that arity), identical to the builtin arity miss. `cont` is
    /// `Some` only on choicepoint revisit; a clause call never carries one
    /// (the call is deterministic in position and creates no choicepoint).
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
            ("range.to", 3) => builtins::range_to(self, args, cont),
            ("range.through", 3) => builtins::range_through(self, args, cont),
            ("range", 2) => builtins::range_member(self, args, cont),
            _ => {
                // Session clause store before the test-registered builtins
                // (a clause can shadow a registered test builtin; it can
                // never shadow a static one — lowering rejects the head).
                if let Some(clause) = self.clauses.get(&(head.to_string(), args.len())).cloned() {
                    return self.call_clause(&clause, args);
                }
                #[cfg(test)]
                if let Some(&f) = self.registered.get(&(head.to_string(), args.len())) {
                    return f(self, args, cont);
                }
                Flow::Throw(builtins::does_not_exist(head, args.len()))
            }
        }
    }

    /// Call a clause from the session store: **rename, unify, splice — no
    /// choicepoint.** This is the phase-② load-bearing mechanism:
    ///
    /// 1. Alpha-rename the clause — one map covering every `VarId` in the
    ///    clause IR tree (params and body goals, which share the clause
    ///    scope; nested `Goal::Define` clauses; nested anonymous
    ///    `Term::Clause` data anywhere) — to fresh ids, keeping var names for
    ///    display. Recursion and repeated calls are therefore sound with the
    ///    flat subst: caller and callee can never collide, and per-invocation
    ///    locals are fresh.
    /// 2. Unify the renamed params against the materialized call args (the
    ///    `unify2` discipline: a non-ground map key fails the goal).
    ///    Unification failure fails the call — a clause that doesn't accept
    ///    its arguments is control flow, not an error (fail/throw split).
    /// 3. Splice the renamed body (param hoists already fused at the front by
    ///    lowering) onto the **front** of the pending-goal deque and proceed.
    ///
    /// Because the body lands on the same deque, backtracking into a clause
    /// body works through the existing choicepoint machinery with zero
    /// kernel changes: a generator inside the body records a choicepoint
    /// whose pending goals are the remaining renamed body goals *and* the
    /// caller's remaining goals; DFS resumes inside the clause and re-enters
    /// the caller naturally. The call itself is deterministic in position
    /// (≤ 1 clause per (name, arity)), so no `Resume` variant is needed.
    /// `Proceed` out of this function means only "params unified, body
    /// queued" — never "a candidate was just bound" (that contract belongs
    /// to generator builtins).
    fn call_clause(&mut self, clause: &Term, args: &[Term]) -> Flow {
        let Term::Clause { params, body } = clause else {
            // Unreachable: the store only holds `Term::Clause` (debug-
            // asserted at `define`). Fail keeps the dispatch total.
            return Flow::Fail;
        };
        // 1. Alpha-rename the whole clause tree with one map.
        let mut renamed = HashMap::new();
        let params: Vec<Term> = params
            .iter()
            .map(|p| rename_term(&mut renamed, p))
            .collect();
        let body: Vec<Goal> = body.iter().map(|g| rename_goal(&mut renamed, g)).collect();
        // 2. Unify params against the materialized call args.
        for (p, a) in params.iter().zip(args.iter()) {
            let (Some(pv), Some(av)) = (materialize(&self.subst, p), materialize(&self.subst, a))
            else {
                return Flow::Fail; // non-ground map key: goal failure (ADR-0004)
            };
            if !unify_values(&mut self.subst, &pv, &av) {
                return Flow::Fail;
            }
        }
        // 3. Splice the renamed body onto the front of the pending deque.
        for g in body.into_iter().rev() {
            self.goals.push_front(g);
        }
        Flow::Proceed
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
                    Goal::Define { name, clause } => {
                        // A definition registers into the session store and
                        // succeeds with exactly one solution. Deterministic,
                        // so no choicepoint — and not rolled back by
                        // backtracking: the store is session state, like
                        // `log`'s stdout (ADR-0022(e) as amended). Replace
                        // semantics make nested/repeated registration
                        // idempotent. No subst snapshot either: registration
                        // binds no variables (the clause carries its own
                        // scope; calls alpha-rename it fresh).
                        let Term::Clause { params, .. } = &clause else {
                            // Unreachable via lowering (`define` debug-
                            // asserts the same invariant); release skips
                            // the registration rather than panicking.
                            debug_assert!(false, "Define carries a non-clause term: {clause:?}");
                            continue;
                        };
                        self.define(&name, params.len(), clause);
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

/// Alpha-rename an IR term for a clause call: every `VarId` in the tree maps
/// to a fresh id via the shared `map` (so co-references stay co-referential),
/// names kept for display. Covers clause data nested anywhere — box items,
/// map entries, nested `Term::Clause` literals.
fn rename_term(map: &mut HashMap<VarId, VarId>, t: &Term) -> Term {
    match t {
        Term::Int(i) => Term::Int(*i),
        Term::Str(s) => Term::Str(s.clone()),
        Term::Var { name, id } => Term::Var {
            name: name.clone(),
            id: map.entry(id.clone()).or_insert_with(VarId::fresh).clone(),
        },
        Term::Box { head, items } => Term::Box {
            head: *head,
            items: items.iter().map(|i| rename_term(map, i)).collect(),
        },
        Term::Map { entries } => Term::Map {
            entries: entries
                .iter()
                .map(|(k, v)| (rename_term(map, k), v.as_ref().map(|v| rename_term(map, v))))
                .collect(),
        },
        Term::Clause { params, body } => Term::Clause {
            params: params.iter().map(|p| rename_term(map, p)).collect(),
            body: body.iter().map(|g| rename_goal(map, g)).collect(),
        },
    }
}

/// Alpha-rename an IR goal; nested `Goal::Define` clauses rename their
/// clause term too, so a definition registered from inside a called clause
/// carries only fresh per-call ids (idempotent under replace semantics).
fn rename_goal(map: &mut HashMap<VarId, VarId>, g: &Goal) -> Goal {
    match g {
        Goal::Call { head, args } => Goal::Call {
            head: head.clone(),
            args: args.iter().map(|a| rename_term(map, a)).collect(),
        },
        Goal::Conj(gs) => Goal::Conj(gs.iter().map(|g| rename_goal(map, g)).collect()),
        Goal::Define { name, clause } => Goal::Define {
            name: name.clone(),
            clause: rename_term(map, clause),
        },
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

    // ---- Phase ②: the session clause store (ADR-0022(e) as amended) ----

    #[test]
    fn clause_define_and_call_both_directions() {
        // output binding flows through the renamed param
        let steps = run("double(x, y):: y = x + x end\ndouble(3, y)");
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "y"), 6);
        // ground args: the body recomputes and checks
        let steps = run("double(x, y):: y = x + x end\ndouble(3, 6)");
        assert_eq!(steps.len(), 1);
        // a clause that doesn't accept its arguments fails — control flow,
        // not an error (fail/throw split)
        let steps = run("double(x, y):: y = x + x end\ndouble(3, 7)");
        assert!(steps.is_empty());
    }

    #[test]
    fn clause_store_survives_ask() {
        // like the ident table, the store is session state: a definition in
        // one entry is callable from a later ask
        let mut machine = Machine::new();
        let items = parse_top("double(x, y):: y = x + x end").expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let sols: Vec<_> = machine.ask(goal, named).collect();
        assert_eq!(sols.len(), 1); // the definition entry: ok(), no named vars
        assert!(sols[0].as_ref().unwrap().bindings.is_empty());
        let items = parse_top("double(3, y)").expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let sols: Vec<_> = machine.ask(goal, named).collect();
        assert_eq!(int_binding(&sols[0].as_ref().unwrap().bindings, "y"), 6);
    }

    #[test]
    fn clause_dispatch_miss_throws_does_not_exist() {
        // unknown name
        let steps = run("nope(1)");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "nope/1 does not exist"
        );
        // arity miss on a defined name: the same throw (no clause at that
        // arity — identical to the builtin arity miss, ADR-0022(d) as amended)
        let steps = run("double(x, y):: y = x + x end\ndouble(3)");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "double/1 does not exist"
        );
    }

    #[test]
    fn redefinition_replaces_the_prior_clause() {
        // replace semantics (REPL reconsult reading): the store holds one
        // clause per (name, arity); a call sees only the latest body
        let mut machine = Machine::new();
        for src in ["d(x, y):: y = x + x end", "d(x, y):: y = x * x end"] {
            let items = parse_top(src).expect("parse");
            let (goal, named) =
                crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
            let sols: Vec<_> = machine.ask(goal, named).collect();
            assert_eq!(sols.len(), 1);
        }
        assert_eq!(machine.clauses.len(), 1, "replace, not accumulate");
        let items = parse_top("d(3, y)").expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let sols: Vec<_> = machine.ask(goal, named).collect();
        assert_eq!(int_binding(&sols[0].as_ref().unwrap().bindings, "y"), 9);
    }

    #[test]
    fn nested_definition_registers_when_the_outer_clause_runs() {
        // a Define spliced from a clause body registers the (renamed) clause
        // when the outer clause is called...
        let src = "outer(x):: inner(x, y):: y = x end ok() end\nouter(5)\ninner(5, z)";
        let steps = run(src);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "z"), 5);
        // ...and again on each call — idempotent under replace semantics
        let src = "outer(x):: inner(x, y):: y = x end ok() end\nouter(5)\nouter(6)\ninner(6, w)";
        let steps = run(src);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "w"), 6);
    }

    #[test]
    fn backtracking_crosses_the_clause_call_boundary() {
        // the phase's load-bearing test: the generator inside the clause body
        // enumerates across the splice; the caller's remaining goals re-enter
        // with the restored subst — zero kernel changes. (upto(2, x) covers
        // [0, 2) = {0, 1} — half-open, ADR-0017 §1.)
        let steps = run("upto(n, out):: range.to(out, 0, n) end, upto(2, x)");
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, vec![0, 1]);
    }

    #[test]
    fn terminating_recursion_unwinds_cleanly() {
        // single-clause recursion can never ground out (no base clause this
        // phase — Pinned decisions), but alpha-renamed calls at depth must
        // unwind cleanly: count(0)'s guard fails, the three nested splices
        // pop, the stream ends with zero solutions — the logs still ran
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "down(n, m):: m = n - 1 end\n",
            "count(n):: n > 0, log(n), down(n, m), count(m) end\n",
            "count(2)\n",
        ))
        .expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(goal, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert!(steps.is_empty());
        assert_eq!(sols.take_emitted(), vec!["2\n", "1\n"]);
    }

    #[test]
    fn recursive_generators_re_enter_at_depth_and_unwind() {
        // the guard preceded by range.to(k, 0, 1): the generator re-enters
        // at two recursion depths (count(2) and count(1) both resume); still
        // zero solutions — the point is clean unwinding, no throw
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "down(n, m):: m = n - 1 end\n",
            "count(n):: range.to(k, 0, 2), n > 0, log(n), down(n, m), count(m) end\n",
            "count(2)\n",
        ))
        .expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(goal, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert!(steps.is_empty());
        // DFS: count(2) explores k = 0, 1; each k re-runs count(1) with its
        // own k = 0, 1 — count(2) AND count(1) generators both re-enter
        assert_eq!(
            sols.take_emitted(),
            vec!["2\n", "1\n", "1\n", "2\n", "1\n", "1\n"]
        );
    }

    #[test]
    fn throw_inside_a_clause_body_unwinds_and_skips_later_definitions() {
        let mut machine = Machine::new();
        let items = parse_top(concat!(
            "boom(x):: oops(x) end\n",
            "boom(1)\n",
            "helper(y):: ok() end\n",
        ))
        .expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let steps: Vec<_> = machine.ask(goal, named).collect();
        assert_eq!(steps.len(), 1);
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "oops/1 does not exist"
        );
        // definitions register left-to-right as goals evaluate: the one
        // after the throw is never reached
        assert!(machine.clauses.contains_key(&("boom".to_string(), 1)));
        assert!(!machine.clauses.contains_key(&("helper".to_string(), 1)));
    }

    #[test]
    fn param_hoists_run_at_call_time_after_unification() {
        // `x + 1` in the head: the hoist +(t, x, 1) is fused to the front of
        // the body and runs after the param unify — x and t are bound by the
        // unification (p(1, 2, y)), so the hoist verifies 2 = 1 + 1 and the
        // helper consumes x. (At definition time the hoist runs nothing;
        // before unification it would throw on unbound operands; and phase-1
        // arithmetic has no reverse mode — see the hand-off's head-expression
        // limitation.)
        let steps = run("q(z, out):: out = z + z end\np(x, x + 1, y):: q(x, y) end\np(1, 2, y)");
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "y"), 2);
        // a wrong second argument fails at the hoist: control flow
        let steps = run("q(z, out):: out = z + z end\np(x, x + 1, y):: q(x, y) end\np(1, 3, y)");
        assert!(steps.is_empty());
    }

    #[test]
    fn empty_body_param_hoist_does_not_throw_at_definition_time() {
        // the phase-1 leak: `p(x + 1):: end` alone ran +(t, x, 1) on an
        // unbound x at definition time and threw type_mismatch; the hoist now
        // belongs to the clause body and registration binds nothing
        let steps = run("p(x + 1):: end");
        assert_eq!(steps.len(), 1);
        assert!(steps[0].as_ref().unwrap().is_empty());
        // a non-empty body also absorbs the hoist (passed before and after)
        let steps = run("p(x + 1):: q(x) end");
        assert_eq!(steps.len(), 1);
    }

    // ---- Phase ②: range builtins (ADR-0017) ----

    #[test]
    fn range_to_enumerates_half_open() {
        let steps = run("range.to(x, 1, 3)");
        assert_eq!(
            steps.len(),
            2,
            "exactly 1, 2 — [1, 3) is half-open (ADR-0017 §1); a resume-exhaustion\n         Proceed would duplicate the last candidate"
        );
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, vec![1, 2]);
        let steps = run("range.through(x, 1, 3)");
        let xs: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "x"))
            .collect();
        assert_eq!(xs, vec![1, 2, 3]);
        // an empty range fails (control flow)
        assert!(run("range.to(x, 3, 1)").is_empty());
        // half-open: 3 ∉ [1, 3)
        assert!(run("range.to(3, 1, 3)").is_empty());
        // inclusive: 3 ∈ [1, 3]
        assert_eq!(run("range.through(3, 1, 3)").len(), 1);
    }

    #[test]
    fn ground_out_tests_by_membership() {
        assert_eq!(run("range.to(2, 1, 3)").len(), 1);
        assert!(run("range.to(5, 1, 3)").is_empty());
    }

    #[test]
    fn generator_reenters_after_outer_failure() {
        // real-builtin replay of the __test.gen3 snapshot regression: the
        // generator re-enters after fail() and still yields 1, then 2
        let mut machine = Machine::new();
        let items = parse_top("range.to(x, 1, 3), log(x), fail()").expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(goal, named);
        let steps: Vec<_> = sols.by_ref().collect();
        assert!(steps.is_empty());
        assert_eq!(sols.take_emitted(), vec!["1\n", "2\n"]); // [1, 3) = {1, 2}
    }

    #[test]
    fn unbounded_ceiling_enumerates_until_bounded() {
        // ADR-0017 §5's interpreter-phase confirmation: an unbound ceiling
        // enumerates forever; the caller (here: take) bounds it
        let mut machine = Machine::new();
        let items = parse_top("range.to(x, 0, _)").expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(goal, named);
        let taken: Vec<i64> = sols
            .by_ref()
            .take(3)
            .filter_map(|s| s.ok())
            .map(|s| int_binding(&s.bindings, "x"))
            .collect();
        assert_eq!(taken, vec![0, 1, 2]);
        drop(sols); // dropping the unfinished stream is clean
        // a ground non-member fails fast (would advance forever without the
        // membership path)
        assert!(run("range.to(-5, 0, _)").is_empty());
    }

    #[test]
    fn overflow_ends_even_the_edge_cases() {
        // half-open: [MAX-1, MAX) holds only MAX-1 — the final candidate
        // proceeds with no choicepoint
        let src = "range.to(x, 9223372036854775806, 9223372036854775807)";
        let steps = run(src);
        assert_eq!(steps.len(), 1);
        assert_eq!(int_binding(steps[0].as_ref().unwrap(), "x"), i64::MAX - 1);
        // inclusive: both members; yielding MAX then ends via checked_add →
        // None → final-candidate Proceed
        let src = "range.through(x, 9223372036854775806, 9223372036854775807)";
        let steps = run(src);
        assert_eq!(steps.len(), 2);
    }

    #[test]
    fn range_bound_mismatches_throw() {
        let mismatch = |src: &str, expected: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string(expected.into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        // unbound min: no enumeration start exists
        mismatch("range.to(x, _, 3)", "number", "var");
        // non-int min
        mismatch("range.to(x, \"a\", 3)", "number", "string");
        // non-int max
        mismatch("range.to(x, 0, [1])", "number", "box");
        // an unbound max is legal (infinite) — but a non-int max throws
        mismatch("range.through(x, 0, \"s\")", "number", "string");
    }

    #[test]
    fn goal_position_with_the_value_arity_is_a_dispatch_miss() {
        // neither reading: not a 3-arg goal, not an inert data item — a
        // 2-arg call → does-not-exist (ADR-0022(d) as amended)
        let steps = run("range.to(0, 10)");
        assert_eq!(
            thrown_string(steps[0].as_ref().unwrap_err()),
            "range.to/2 does not exist"
        );
    }

    #[test]
    fn range_member_enumerates_a_carried_range_value() {
        // full enumeration of a range carried as a value
        let steps = run("r = range.to(0, 10), range(n, r)");
        let ns: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "n"))
            .collect();
        assert_eq!(ns, (0..10).collect::<Vec<_>>());
        // ground member tests by membership
        assert_eq!(run("r = range.to(0, 10), range(5, r)").len(), 1);
        // half-open at the value level: 10 ∉ [0, 10)
        assert!(run("r = range.to(0, 10), range(10, r)").is_empty());
        // a caller goal filters the enumeration (the range's own max bounds it)
        let steps = run("r = range.to(0, 11), range(n, r), n > 8");
        let ns: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "n"))
            .collect();
        assert_eq!(ns, vec![9, 10]);
        // and strictly: [0, 10) holds only 9 above 8
        let steps = run("r = range.to(0, 10), range(n, r), n > 8");
        let ns: Vec<i64> = steps
            .iter()
            .map(|s| int_binding(s.as_ref().unwrap(), "n"))
            .collect();
        assert_eq!(ns, vec![9]);
    }

    #[test]
    fn range_member_mismatches_throw() {
        let mismatch = |src: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string("range".into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        // a list is a box, but not a range value
        mismatch("range(x, [1])", "box");
        // an unbound value
        mismatch("range(x, y)", "var");
        // a range.through-headed value: goal-level only (§4) — a dispatch
        // miss on the value form, not a reinterpretation
        mismatch("r = range.through(0, 10), range(x, r)", "box");
    }

    #[test]
    fn range_value_item_bounds_follow_the_value_stance() {
        // unbound max item = infinite (ADR-0017 §5's partially-ground value):
        // take-bounded enumeration
        let mut machine = Machine::new();
        let items = parse_top("r = range.to(0, _), range(x, r)").expect("parse");
        let (goal, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower");
        let mut sols = machine.ask(goal, named);
        let taken: Vec<i64> = sols
            .by_ref()
            .take(3)
            .filter_map(|s| s.ok())
            .map(|s| int_binding(&s.bindings, "x"))
            .collect();
        assert_eq!(taken, vec![0, 1, 2]);
        // unbound min item: no enumeration start — the same pinned stance as
        // the goal form
        let steps = run("r = range.to(_, 10), range(x, r)");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("number".into()));
        assert_eq!(items[1], Value::string("var".into()));
    }
}
