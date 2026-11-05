# Phase 1: Interpreter kernel — plan for execution

**Status**: ready to execute. **Scope owner**: ADR-0022 (read it first). This
file is an execution plan, not a subsystem doc — it is exempt from the
four-section doc convention and can be deleted or archived once phase 1 lands.
Do not edit ADRs or the open-questions table while executing; if you hit an
underspecified point, choose the minimal ADR-consistent option, note it in a
code doc comment, and list it in your hand-off report.

## Goal

A tree-walking interpreter kernel plus a CLI REPL. When done, this transcript
works (user input after `>`):

```
> log("Hello, world!")
Hello, world!
ok()
> x = 1 + 2
x = 3
> x = 3, x < 5
x = 3
> x = 3, x > 5
fail()
> x = 1, y = x + 2
x = 1
y = 3
> oops(1)
Error: oops/1 does not exist
> log([1, 2, 3])
[1, 2, 3]
ok()
```

REPL reporting rules (SWI-flavored; the tokens are the language's own control
values — language.md "Values as control"): success prints one `name = value`
line per named top-level var — `ok()` only when there are no named vars;
failure prints `fail()` alone (bindings from a failed conjunction are
discarded); a dispatch miss (unknown head or arity) throws and prints
`Error: <head>/<arity> does not exist` (ADR-0022(d) as amended 2026-11-05).

Phase 1 has no user-facing multi-solution source (ranges are phase 2), so the
backtracking machinery is exercised by unit tests with an injected
multi-solution test builtin — see "Solver shape".

## Read first

1. `docs/adr/0022-prototype-interpreter-scope.md` — decisions (a)–(i), phase plan.
2. `docs/language.md` — "Concrete Syntax (sketch)" (enforced subset, operator
   semantics, splat, clause literals, maps).
3. `docs/adr/0012`, `adr/0013` — operator set and splat desugaring (lowering
   must implement these exactly).
4. `AGENTS.md` (repo root) — build commands, jj-not-git convention.

## Existing substrate (do not re-create)

- `src/lexer.rs`, `src/parser.rs`, `src/ast.rs` — front end. Entry:
  `parser::parse_top(src) -> Result<Vec<Spanned<Ast>>, Vec<ParseError>>`
  (Separator-delimited sequence, error recovery at separators). `ParseError`
  has `span: Span` (byte offsets) + `message`. AST variants: `Int`, `Float`,
  `Str`, `Ident` (vars and `_`), `List`, `Map(Vec<Spanned<MapItem>>)` (bare or
  `key => value`), `Box { head, items }` (head may be an operator string),
  `ListClause`/`BoxClause` (clause literals), `BinaryOp`, `PrefixOp` (`"@"`
  splat, `"-"` unary), `ListComp`/`SetComp`/`MapComp`.
- `src/value.rs` — `Value(Arc<ValueData>)`, variants Int/Float/String/Bytes/
  Box{id, items: im::Vector}/Map(im::OrdMap<Value, Option<Value>>)/Var{name,
  id: Option<VarId>}; total ordering implemented; constructors `box_`, `list`,
  `map`, `var`, `var_trail`; `VarId::fresh()`; `ground()`, `type_name()`,
  `resolve_*` accessors.
- `src/idents.rs` — `id(name) -> Uuid` (UUIDv5 from fixed namespace;
  deterministic, stable across processes). `id("list") == idents::LIST` is
  already tested. Core vocabulary constants exist (`LIST`, `CLAUSE`, ...).
- `src/db.rs` — in-memory DB slice. **Not touched in phase 1.**

## Module layout

New tree `src/interp/`: `mod.rs`, `ir.rs`, `lower.rs`, `unify.rs`,
`machine.rs`, `builtins.rs`, `printer.rs`, `repl.rs`. `main.rs` gains
`mod interp;` and launches `repl::main_loop` (drop the
`#![cfg_attr(not(test), allow(dead_code))]` once the pipeline is wired; keep
the doc-tests module working). Match house style: doc comments citing the
governing ADR sections on every non-obvious decision.

## Work items

### 1. IR (`ir.rs`)

```rust
pub enum Term {
    Int(i64), Str(String),   // floats deferred — see "Pinned decisions"
    Var { name: Option<String>, id: VarId },   // `_` → name: None, fresh id
    Box  { head: uuid::Uuid, items: Vec<Term> }, // head resolved at lowering
    Map  { entries: Vec<(Term, Option<Term>)> }, // source order; ground at materialization
    Clause { params: Vec<Term>, body: Vec<Goal> }, // clause literal, inert in phase 1
}
pub enum Goal {
    Call { head: String, args: Vec<Term> }, // includes operator boxes: "=", "+", ...
    Conj(Vec<Goal>),                        // flat conjunction (clause bodies, top level)
}
```

Terms are not `Value`s: vars are IR-level, box heads are already uuids, clause
bodies are IR goals. `Term → Value` materialization happens in the machine
(deref) — a `Term::Var` that is bound materializes its binding; unbound stays
`Value::var_trail`.

### 2. Lowering (`lower.rs`)

`lower(items: &[Spanned<Ast>]) -> Result<(Goal, Vec<(String, VarId)>), LowerError>`
— returns the top-level goal (Conj of per-item goals) and the **named top-level
vars in first-occurrence order** (walk IR; `name: Some` vars only; `_`
placeholders excluded). Lowering errors (this phase: comprehensions and float
literals) are reported as REPL errors, never silent failures.

Rules (ADR-0012/0013/0014/0015 — implement exactly):

- `BinaryOp "="|"!="|"<"|">"|"<="|">="` → `Call{head: op, args: [lhs, rhs]}` (2-arg goals, no splat).
- `BinaryOp "+""-""*""/"` → splat: fresh unnamed var `t`; emit hoisted
  `Call{op, [t, lhs, rhs]}` into the current conjunction, substitute `t` in the
  operand position. Lower operands **before** emitting the outer hoist, so
  `a + b * c` lowers to `*(t1, b, c)` then `+(t2, a, t1)` — nested splats
  innermost-first, siblings left-to-right (ADR-0013). `/` splat-lowers too,
  but `//3` has no builtin in phase 1, so any lowered `/` dispatch-misses at
  runtime (division deferred).
- `PrefixOp "@"` over a box → the same splat mechanism (general splat).
  `PrefixOp "-"` over an expression → `Call{"-", [operand]}` — arity-1 has no
  builtin, so it throws does-not-exist at runtime (language.md: the evaluator
  rejects operator boxes that don't exist). `-` on numeric literals is already
  folded by the parser.
- `Ast::Float` → `LowerError::NotYetImplemented` (floats deferred; no phase
  scheduled — see "Pinned decisions"). Same for float literals nested anywhere.
- `Box` → `Term::Box{head: idents::id(head), items}`. This makes `list(...)`
  and the list sugar share `idents::LIST` automatically. A box whose head is
  `"@"` (the `@(x)` form) lowers like any box and throws does-not-exist at
  runtime (no builtin).
- `List` → `Term::Box` with `idents::LIST`.
- `Map` → `Term::Map` (both `Bare` and `Pair` items; value `None` for bare).
- `Ident` → `Var{name: Some, fresh}`. Bare idents are **always variables** —
  `ok` is a var; the goal is `ok()`.
- `ListClause`/`BoxClause` → `Term::Clause{params, body}` (inert; consumed in phase 2+).
- `ListComp`/`SetComp`/`MapComp` → `LowerError::NotYetImplemented` (phase 3).
- Register every lowered head name in the **reverse ident table** (see item 6).

### 3. Unification (`unify.rs`)

Operates on `(Term | Value)` pairs against the substitution map, mutating it on
success. On any failure, no partial bindings may persist (the machine wraps
calls with an `im` snapshot — `im::HashMap` clone is O(1)).

- `walk`/deref: chase `Var` bindings.
- var–var: bind one to the other. var–value: **occurs check** (walk all vars
  inside the candidate; on occurrence → fail), then bind.
- Box–Box: ids must be equal (`idents::id` makes this name equality), then
  unify items pairwise (same length required).
- Map–Map (ADR-0022(c) **placeholder** for question #31): equal key sets;
  pairwise value unification; **any non-ground key on either side fails**;
  map vs non-map fails.
- Ints unify by value equality (floats don't exist in phase-1 IR — deferred).
  Strings: byte equality. No bytes in phase 1 (no literal syntax, open
  question #29).
- Materializing a `Term::Map` whose keys are non-ground → goal failure
  (ADR-0004: keys ground at insertion; `_` keys are fresh but still
  non-ground → fail).

### 4. Machine (`machine.rs`)

State: `subst: im::HashMap<VarId, Value>` (persistent — snapshots for
choicepoints and unify rollback are cheap clones). Public surface:

```rust
pub struct Machine { /* subst, builtins */ }
pub enum Step { Solution(Solution), Fail, Thrown(Value) }
pub struct Solution { pub bindings: Vec<(String, Value)> } // deref'd, display order
impl Machine {
    pub fn new() -> Self;
    pub fn ask(&mut self, goal: Goal, named: Vec<(String, VarId)>) -> Solutions<'_>;
}
pub struct Solutions<'m> { /* Iterator<Item = Result<Solution, Thrown>> */ }
```

`Solutions` enumerates by DFS with sequential conjunction; `Thrown` is yielded
once, then the stream ends. Behavior contract:

- Conjunction: goals in order; first failure backtracks to the most recent
  choicepoint (restore subst + pending goals); exhaustion of all choicepoints
  ends the stream.
- `Call` dispatch: builtin lookup by `(head, arity)`; **no match → Throw**
  `Value::string("<head>/<arity> does not exist")` — unknown head and arity
  miss are the same dispatch-miss throw (ADR-0022(d) as amended 2026-11-05).
- `Throw` unwinds the entire stream (no catch in phase 1; root boundary is the
  REPL's job).
- Control::Fail from a builtin backtracks normally.

Solver shape is your call within this contract; the recommended shape is an
explicit choicepoint stack `{ pending goals, subst snapshot, resume: Resume }`
where `Resume` lets a builtin yield further solutions on revisit. Phase 1
builtins are deterministic (≤ 1 solution), so the resume hook is exercised
only by tests: under `#[cfg(test)]`, register a builtin (e.g. `"..."/1` or any
private name) that yields two solutions on successive resumes, and assert DFS
order and snapshot/restore correctness. Phase 2's `range.to` will slot in as a
real resume — don't build eager `Vec<Solution>` collection.

### 5. Builtins (`builtins.rs`) — phase 1 table

| head/arity | behavior |
|---|---|
| `=/2` | unify args; proceed on success |
| `!=/2` | attempt unify with a throwaway snapshot; succeed iff it **fails** (Prolog `\=`; unbound `X`: `!=(X, 1)` fails) |
| `</2` `>/2` `<=/2` `>=/2` | deref both; both int → proceed iff holds; else `Throw(db.error.type_mismatch("number", received_type))` |
| `+/3` `-/3` `*/3` | deref operands; int+int → checked int op (**overflow → `Throw(Value::string("integer overflow in +"))`** — a proper error case awaits ADR-0016 extension); non-int → `Throw(type_mismatch("number", received))` |
| `ok/0` | proceed |
| `fail/0` | fail |
| `log/1` | deref arg → printer → one line to stdout; proceed |

Dispatch-miss throw: `Value::string(format!("{head}/{arity} does not exist"))`
— the REPL renders it verbatim as the `Error:` line. Division (`//3`) has no
builtin: any lowered `/` dispatch-misses this way (deferred).
Error values: `db.error.type_mismatch` box = `Term::Box{head: idents::id("db.error.type_mismatch"), items: [Str(expected), Str(received)]}` (ADR-0016 shape;
built as a `Value::box_` in builtins). New head names flow through the
reverse ident table like any other.

### 6. Printer (`printer.rs`) and ident table

- Session **reverse ident table**: `HashMap<Uuid, String>`, populated when
  lowering registers head names (and builtins register theirs at startup).
  Printer needs it for box heads; unknown uuid → `<box:id>` placeholder
  (should not happen in phase 1).
- Rules: Int decimal; Str quoted with exactly the lexer's four
  escapes (`\"`, `\\`, `\n`, `\t`); Box as `name(item, ...)`; Map as
  `{k => v, bare}` in sorted (OrdMap) order — printed order is sorted, not
  source order; unbound Var as `_`.
- **Round-trip requirement**: for any ground value whose form has syntax,
  `parse_top(print(v))` must re-lower to the same structure. Bytes have no
  syntax (#29), and `Value::Float` is unreachable in phase 1 (deferred) —
  neither needs a renderer beyond a placeholder arm if the compiler demands
  one.

### 7. REPL (`repl.rs`) + `main.rs`

Factor as `run_session(input: impl BufRead, out: &mut dyn Write) -> ...` so
tests drive it; `main_loop` wires stdin/stdout.

- Prompt `> `; multi-line continuation prompt `| ` when the accumulated buffer
  is heuristically incomplete: unbalanced `(`/`[`/`{`, unterminated string
  (odd unescaped `"` count), buffer ends with `::`, or the buffer contains a
  `::` with no `end` after it (unterminated clause literal — without this
  condition the first body line parse-fails before `end` is typed). Re-parse
  the whole buffer per new line (`parse_top` handles Separator-delimited
  sequences).
- `:quit` / `:q` / EOF exit. Blank line → re-prompt. Parse/lex errors: print
  first error as `Error: <message> (line L, col C)` computed from the span's
  byte offset over the accumulated buffer. Lowering error:
  `Error: not yet implemented: comprehensions (phase 3)`.
- **Per solution**: print `name = value` lines for the named top-level vars in
  display order (deref'd; still-unbound vars render `name = _`); if there are
  no named vars, print `ok()`. `log` output interleaves above it naturally.
- Then prompt ` ? ` and read a line: starting with `;` → next solution;
  anything else or EOF → stop. Print `fail()` when the stream yields nothing
  at all, and also when `;` exhausts it.
- A yielded `Thrown(v)`: print `Error: <rendered v>` and nothing else — no
  wrapper in phase 1; the `db.error.unhandled` boundary wrap lands with
  standard error rendering (phase ④, ADR-0011/0016).
- Top-level item semantics: a lowered item that is a bare data term (literal,
  list, map, clause literal) succeeds trivially; `Box`/ident-derived calls are
  goals (so `oops(1)` at the top level is a call → dispatch miss →
  `Error: oops/1 does not exist`).

## Pinned decisions — do not re-litigate

All from ADR-0022 unless noted: tree-walking over IR (i); DFS kernel, sequential
conjunction, `try_and` deferred (b); occurs check **on**; map-unification
placeholder (c); `!=` = not-unifiable; unknown goal/arity → **Throw
does-not-exist** (d, amended 2026-11-05 — the ADR is updated, don't re-derive);
REPL tokens are `ok()`/`fail()` (the language's control values — language.md
"Values as control"), printed per the Goal section's reporting rules; no
`catch` builtin yet, but throw plumbing lands now (h) — the
`db.error.unhandled` root wrap is deferred to phase ④; comprehensions rejected
at lowering (phase 3). Phase-1 numeric scope: **int arithmetic only** — floats
and `//3` are deferred (front end untouched; `Ast::Float` → lowering error, `/`
lowering dispatch-misses at runtime); ADR-0022(c)'s float pins apply unchanged
when floats land.
Refinements this plan pins: ident ids come from `idents::id(name)` (UUIDv5,
deterministic) — this refines ADR-0022(e)'s "mint UUIDv7" wording;
`idents.rs` precedent already does this for core idents, and stability across
sessions is exactly what the `db.ident` seeding comment wants. Mention this
refinement in your hand-off; ADR-0022 gets a one-line amendment in phase ②
when the session store is formalized. Choicepoint/resume machinery lands now
(test-only multi-solution builtin proves it) — phase 2's `range.to` must not
require a rewrite.

## Testing

- `unify.rs`: occurs check; var chains; box id mismatch; map placeholder cases
  (equal keys, differing keys, non-ground key); strict numerics.
- `lower.rs`: `a + b` ≡ `+(t, a, b)` hoist; `a + b * c` innermost-first order;
  `foo(1, @bar(2))` hoist + substitution; comparison 2-arg lowering; named-var
  collection order; comprehension rejection; float-literal rejection.
- `machine.rs`: conjunction order; fail/backtrack + snapshot restore via the
  injected multi-solution test builtin; throw unwinds; `!=` on bound/unbound;
  arithmetic modes (int stays int, overflow throw, non-int type-mismatch
  throw, `/` dispatch-miss throw); comparisons incl. type-mismatch throw;
  dispatch miss throws does-not-exist; map key groundness failure.
- `printer.rs`: round-trip corpus over ground values (ints, strings with all
  four escapes, boxes incl. the zero-item `ok()`/`fail()` forms, lists, maps).
- `repl.rs`: `run_session` integration tests — the acceptance transcript
  above (as literal input/output), plus multi-line clause-literal input via
  the continuation heuristic, the `Error:` line for a thrown type-mismatch,
  and `x = 1 / 2` → `Error: //3 does not exist`.
- Existing 98 tests must stay green (you are adding, not editing, front-end code).

## Workflow

- Repo uses **jj, not git** — no VCS commands; leave changes in the working copy.
- Gates, in order: `cargo +nightly fmt` → `cargo build` → `cargo test`.
- Rust edition 2024; new deps are not expected (im + uuid suffice).

## Out of scope (later phases, unchanged)

Phase ② session store (named clauses) + `range.to`/`range.through`; ③
collections + comprehensions (+ `try_then_else`/`try_and`/`apply`);
④ `catch`/`throw` builtins + standard error rendering (incl. the
`db.error.unhandled` root wrap); ⑤ `db.datom`/`db.query` wiring. No UI, no
bytecode, no `provide`/`use`, no DB writes. No phase scheduled: floats and
`//3` (ADR-0022(c) pins apply when they land; the phase-① ADR amendment
records the cut).

## Hand-off report

When done, report: what landed (files + LOC), the acceptance transcript as
actually run, any place you had to choose an unspecified behavior (with the
choice), test counts, and anything that should feed the phase-② plan (esp.
the solver's resume hook shape, the ADR-0022(e) amendment, and phase ②
giving unknown named clauses the same does-not-exist throw as builtins).
