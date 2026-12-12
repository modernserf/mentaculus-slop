# The Mentaculus Language

## Purpose

The Mentaculus language is the medium in which all code in the environment is written. It is inspired by Prolog (unification, predicates, backtracking), with strong Clojure and Erlang influences (immutable collections, concurrency model). It is mostly functional with dynamic type checking, pervasive pattern matching, and unification. A working concrete-syntax front end now exists and is enforced by tests (see [Concrete Syntax](#concrete-syntax-sketch)); the notation is decided ([ADR-0030](adr/0030-notation-remainder.md), question #2 resolved); this doc describes semantics.

## Core Concepts

### Values

- All values are **immutable**. State and mutability are handled via the database, never in-language.
- Primitive types: **int**, **float**, **string**, **bytes**.
- **Total ordering**: all values are comparable and follow a standard (consistent) ordering across types. This standard order is what sorts map keys, indexes, and collections; the infix comparison operators are deliberately a _different_, **numeric** ordering ([ADR-0024](adr/0024-operator-entities.md)).
- **Uuid values are 0-item boxes** ([ADR-0019](adr/0019-uuid-values.md)): there is no `uuid` primitive — a uuid value is a box whose tag is the uuid itself. Box-literal syntax cannot denote one (a box head comes from `db.ident`, an existing entity); uuid boxes are built by the stdlib generation predicates `uuid.of`/`uuid.parse`/`uuid.now` (`uuid.format` only renders the canonical string form of an existing uuid — see [stdlib.md](stdlib.md) "Uuids").

### Box

- The basic compound data structure is called a **box**.
- A box has an **id** and a **list of values**.
- A box serves both as a data structure and as a call form — much like compound terms in Prolog, or lists in Lisp.
- The id of a box corresponds to an id in the database (see [database.md](database.md)).
- Id indirection: when writing a box in a code editor, you write the `db.ident` (human-readable name), but it is stored as the database id.

### Clause

- A clause has a **head** (a list of parameters) and a **body** (a list of predicates).
- A clause is represented as a "clause" box containing two "list" boxes (the serialization value adds a third list of capture pairs — ADR-0033).
- Evaluation: unify the parameters with the arguments, then evaluate the clause's predicates.
- **Anonymous clause literals capture lexically** ([ADR-0033](adr/0033-inline-clause-capture.md)): a free name that resolves in the enclosing scope at lowering is captured — the body reads the enclosing binding, and a direct call's write to it lands in the enclosing scope (collection bodies are enumeration-local: the collect family restores the subst per solution, so writes inside a comprehension do not survive it). Capture is lexical at lowering time — a name that first occurs inside the clause is clause-local (the Prolog rule); mention the variable first. Named definitions are global and capture nothing; the capture walk inside a definition stops at the definition's boundary. Clause values (materialized data) are environment-free — `apply` calls them, bindings through the params only.
- **Effects bind through unification** ([ADR-0066](adr/0066-effect-binding-derefs.md)): a send's drawn value unifies onto the binding root — the caller's variable when the target is a head slot — so a stored clause may target a head slot directly (`uuid.now(screen)` minting a fixture), the caller sees the binding, and every deref-respecting read resolves the clause's own slot through the trail link it carries. The store's decode gates and `log`'s render deref before reading; the decode gates still reject a slot that bottoms out unbound — assert never binds.

### Patterns

- A **pattern** is an ordinary expression in a position where it is unified against a value — there is no separate pattern grammar ([ADR-0031](adr/0031-pattern-matching-grammar.md)). The pattern positions: clause-head parameter slots (named, anonymous, and comprehension heads alike), the handler head of `catch`/`provide`, and `=` itself.
- **Structure matching** is term nesting: box, list, and map literals nest arbitrarily, and a nested literal matches the corresponding structure — head id equal, items unified pairwise, arity/length mismatch fails.
- **Name matching is identity, never strings**: written idents resolve to entity ids at lowering (ADR-0023) and matching compares ids. Aliases (two names, one id) match identically; a name pattern never matches a string that spells the name.
- **Variables in patterns** bind by unification; repeated free names co-refer — `same.pair(x, x)` is an equality constraint. Bindings land in the position's scope regime: clause-local for clause heads (question #57 owns capture), enclosing scope for handler heads. `_` is the anonymous wildcard, fresh per occurrence.
- **Map patterns** match exact key sets with pairwise value unification (map unification, [ADR-0032](adr/0032-map-unification.md)); keys must be ground (ADR-0004) — a bindable key parses but fails the match dynamically; `_` in key position is fresh per occurrence.
- **Literals are exact**: strings byte-exact; numerics strict (`1` never matches `1.0`); float patterns follow `=` (a `nan` pattern matches any NaN — the NaN test, ADR-0026); `inf` and bytes exact.
- **Box-pattern heads are idents**: a variable head is not a wildcard (it resolves as an ordinary ident); head wildcards and id literals have no syntax.
- **No type annotations or schema-membership patterns**: types are data checked by `type.check` (ADR-0003); matching is case-exact on head ids. Schema-membership matching exists in exactly one position — receiver heads, where a head naming a schema matches its member cases family-wide ([ADR-0034](adr/0034-receiver-heads.md), resolving question #50) — and nowhere else.
- **Pattern failure is failure**: a non-matching pattern yields zero solutions, consumed by control flow — never a throw.
- **Head patterns bind, not dispatch**: with one clause per (name, arity) (ADR-0022(e)), head unification binds; multi-clause selection arrives with code-in-DB (ADR-0025 stage 2), which owns the ordering questions.

### Argument order

- Clause arguments run **output/primary subject first, inputs after**: `add(sum, a, b)` mirrors `sum = a + b`; input-only clauses read subject-first (`range.through(5, 1, 10)` tests `5`). Clause-valued arguments go in **tail position**: `list.collect(list, predicate)`, `apply([args], predicate)`. This deliberately departs from Prolog's inputs-first convention (see [ADR-0006](adr/0006-argument-order.md)).
- **Partial application applies to the left** — a consequence of the layout.
- Multi-mode clauses put the **most-constructed value first**: `box(constructed, foo(), [1, 2, 3])` builds, `box(foo(1, 2, 3), tag, list)` destructures.

### List & Map

- **List** is a widely-used box: `[a, b]` is sugar for `list(a, b)` — a box whose head ident is `list`. (There is no separate list data structure; list values are boxes and follow the box rules.)
- Brace collections are a single sorted structure that doubles as map and set (representation: `BTreeMap<Value, Option<Value>>` — key plus optional value; the implementation uses the persistent `im::OrdMap`, the equivalent of the documented `BTreeMap`). A **key-only** item is a set member; an item written with `=>` is a key-value pair; mixed forms are allowed: `{width() => 10, class("foo")}` is an EAV-like bag.
- **Keys are ground at insertion** (see [ADR-0004](adr/0004-map-keys.md)): a key may contain no _bindable_ (unbound) variables; inserting a term with a bindable variable in key position fails the insertion (predicate failure — the fail/throw split is decided in [ADR-0011](adr/0011-effects-and-cancellation.md); the standard error-value schemas are decided in [ADR-0016](adr/0016-error-value-model.md), though the key-insertion failure is not yet a standard error value). Values may freely contain variables.
- The `_` placeholder is allowed in key position; each occurrence is fresh and distinct, so `{_, _}` has two items.
- Box keys compare by database-entity identity: box literals reference existing entities (via `db.ident`) and do not create them, so structurally identical box literals denote the same key — `{foo(1), foo(1)}` is a one-item set.
- **Maps unify** ([ADR-0032](adr/0032-map-unification.md)): exact key sets, values unifying pairwise — no subset matching. Keys never bind: a bindable key on either side fails the match (`{X => 1} = {a => Y}` fails), extending ADR-0004's ground-at-insertion rule to unification. Key-only set members unify only with key-only items (`{a} = {a}` succeeds, `{a} = {a => 1}` fails); a map against a non-map fails (a bare variable aside, which binds). Key equality is the standard value ordering — box keys by entity id, `nan` keys matching `nan` keys.

### Control Flow

- Control flow is Prolog-like: predicates may have multiple solutions, with **backtracking**.
- There is no direct equivalent to Prolog's "cut". **Soft-cut** is used for if-then-else-style constructs (see the try/then/else block below — ADR-0030(6) block syntax).
- When a predicate has multiple solutions, those solutions are **computed concurrently**.
- Goals with multiple solutions can be **collected into lists or maps**; collecting solutions also serves to **join** the tasks spawned for them. Stopping a collection early is both the **join point and the cancellation point**: remaining producers are cancelled and joined to quiescence before the collector returns.
- You can take only the **first n solutions** from a predicate and **cancel** the rest — or **race** a predicate against a timeout.
- **Cancellation semantics are decided** (see [ADR-0011](adr/0011-effects-and-cancellation.md)): cancelling a task sets a flag; the task may run pure computation arbitrarily further, but terminates without performing the next `use` effect it reaches. Cancellation is silent — cancelled branches are simply absent from results. A `throw` also propagates as cancellation: it cancels sibling tasks while bubbling to the nearest matching `catch`.

The success/failure, application, conditional, and collection primitives below are the language's control-flow vocabulary. Semantics described here are the working specification; where noted, details remain open.

**Success and failure.** `ok()` is a predicate that always succeeds with exactly one solution. `fail()` is a predicate that always fails (zero solutions). The same names exist as ordinary values, overloaded by arity (boolean, option, result readings) — see [Values as control](#values-as-control) below and the [standard library](stdlib.md) for the value-type details.

**Application.** `apply([args...], predicate)` calls a predicate with additional arguments:

- When `predicate` is a clause, the arguments are unified with the clause's parameter list:

  ```
  apply([choice, 1, 2], [x, y, z]:: x = z end)
  // choice = 2
  ```

- When `predicate` is another box (a call form), the arguments are **prepended** to the box's existing items:

  ```
  apply([n], range.to(0, 10))
  // ≡ range.to(n, 0, 10)
  ```

**Soft-cut conditional.** The try/then/else block (ADR-0030(6) block syntax) evaluates the try block; for **every** try solution, the then block proceeds (with that solution's bindings). If the try block has **no** solutions, the else block runs; the else-less form (`try B1 then B2 end`) yields zero solutions in that case. This is the language's soft-cut: it subsumes if-then-else. It is modelled on Prolog's soft-cut if-then-else (`*->`), with the difference that here every try solution flows through to the then block rather than committing to the first.

```
try
    try_one()
then
    then_two()
else
    else_three()
end
```

The blocks are predicate sequences sharing the enclosing scope; the retired `try_then_else([...], [...], [...])` call form is ordinary data now (ADR-0030(6) — the head survives only as the stored-clause serialization shape).

**Concurrent conjunction.** The try/and block evaluates both blocks **concurrently**, allowing multiple solutions — a parallel conjunction. Both sides' solution streams are joined at collection.

```
try
    producer_a(x)
and
    producer_b(y)
end
```

In the prototype this is sequential conjunction (ADR-0022(b)); ADR-0011's concurrent reading lands over the same node.

**Collection.** `list.collect(list, predicate)` collects all solutions to `predicate` into `list`, **in input order** (deterministically), not completion order; collection is also the join point for the predicate's concurrent tasks. `map.collect(map, predicate)` does the same for maps; because maps are **sorted**, not ordered, input-order preservation does not apply to them.

The comprehension syntax `[x for ...predicates...]` is collection written in expression position — pure desugaring ([ADR-0014](adr/0014-comprehension-desugaring.md)): `[x for ...]` ≡ `@list.collect([x]:: ... end)`, and the map forms over `map.collect` — see [Concrete Syntax (sketch)](#concrete-syntax-sketch).

Order preservation example:

```
list = [x for try sleep(1000), x = 1 and x = 2 end]
// list = [1, 2]
```

Solutions are collected in input order (`1` from the first block, `2` from the second), not completion order, even though the second block finishes first.

**Bounded collection.** `collect_while(result, final_state, init_state, predicate)` (ADR-0044's refinement of ADR-0011's three-argument spelling — the final state is a named output slot, per ADR-0006's outputs-first order) collects solutions **in production order** — deliberately different from `list.collect`'s input order, since it is for streams where production order is the meaningful order — carrying state between solutions, and stopping when the caller has enough, cancelling and joining remaining producers (see [ADR-0011](adr/0011-effects-and-cancellation.md)). The producer clause takes exactly three parameters `[state0, item, state]` (ADR-0044's pinned shape): `state0` receives the accumulated state at each call, `item`'s final materialization is appended per falling-through solution, and `state`'s final materialization carries as the next call's state. The clause continues by falling through and completes either by exhaustion — a call yielding zero solutions ends the collection, with `final_state` the carried state — or by calling `collect.stop(final_state)`, an abortive escape caught by the collection machinery (the interrupted call contributes nothing — its item is never appended); stop is control flow, not failure (`fail()` there would mean "skip this solution"). A collection has exactly one solution and **re-collects under backtracking**, restarting from `init_state` (ADR-0044; the comprehension precedent) — an effectful producer performs its effects again per iteration, so producers that must not re-effect structure their bodies accordingly. Take-first-n is `collect.take`, a derived glossary clause over the same shape (ADR-0046: the producer convention — the language's stream story, no first-class stream value); a timeout is external cancellation of the producer tree rather than a clause-level signal.

### Dynamic Scope & Nonlocal Flow

Two primitive pairs implement dynamically-scoped communication between a sender deep in the call stack and a receiver established further up: **`provide`/`use`** for context ("dynamic scope") and **`catch`/`throw`** for nonlocal control flow.

**The effects model.** `provide`/`use` is the language's effect boundary (see [ADR-0011](adr/0011-effects-and-cancellation.md)): all effectful operations — randomness, current time, and ultimately database writes via commands — are handlers provided by an enclosing scope and invoked with `use`; the top level provides the base handlers — in the engine, root-provided natives (`log`, `random`, `random.in_range`, `uuid.now`) that a user `provide` shadows innermost-first (ADR-0044); the approval flow for writes is decided ([ADR-0049](adr/0049-command-approval-flow.md)) — the servicing handler's performance of the transaction is the approval, and the root-provided base command handlers are the environment's default approver. Database _reads_ are not effects: a task holds a basis checkout (ADR-0008) as a fixed snapshot, and reading against it — including every predicate, since a predicate is a DB lookup — is pure.

**`provide(clause, [body...])` / `use(predicate)`.** `provide` defines a dynamically-scoped predicate, accessible via `use` in predicates executing in the scope of the body:

```
// the parent provides; the child — code executing in the provide
// body's scope — uses:
provide(foo(result, input)::
    log("B")
    check(input) // a failure here is ordinary failure (ADR-0034): the `use` of foo
                 // below has zero solutions, and the provide body prunes — D never logs
    result = "result"
end, [
    // code in this scope (the child) can `use(foo(result, input))`:
    log("A")
    use(foo(result, "input"))
    log("C")
])
log("D")
```

When `use` sends a predicate, it is matched against the clauses of enclosing `provide` forms by unification. When one matches, the handler's body runs with the use site's bindings, and control **resumes at the use site** — the log order above is A, B, C, D.

**Receiver commitment and selection.** Decided ([ADR-0034](adr/0034-receiver-heads.md), resolving question 21): receivers are consulted **innermost-first**, and selection is by head match alone. A non-matching head declines the receiver and the search continues outward; a **matching head commits the receiver** — it services exactly that one event, and its body is an ordinary body whose failure is ordinary failure, never a retry elsewhere. For `catch`, a failed handler backtracks from the catch entry (the thrown context is gone); for `provide`, a failed handler gives the `use` **zero solutions**, consumed by control flow at the use site — the handler body runs as-if-spliced at the use site, so a throw from it unwinds from the use site, and receivers between the `use` and the `provide` can catch it. A handler that wants the _next_ receiver spells it: a catch handler re-`throw`s; a provide handler delegates by `use`ing the same predicate again (receivers beyond its own provide are consulted — a running receiver is not its own receiver). There is no `then`-block form: the two-signal taxonomy (ADR-0011 decision 6) stands, and decline is spelled with the signals that exist. **Receiver bodies are searched** (ADR-0044): the splice is literal — each solution of the committed handler body is one solution of the send (or, for `catch`, one solution flowing into the catch's remainder), backtracking re-enters the committed body, and exhaustion is ordinary failure at the resume point; selection never re-opens on exhaustion, and delegation stays spelled. Receivers have the **dynamic extent** of their receiver form: visible only to sends occurring within the body's execution, deregistered by completion, failure, a throw past the form, backtracking past it, or cancellation teardown.

**Type-member matching in receiver heads.** Decided ([ADR-0034](adr/0034-receiver-heads.md), resolving question 50): a receiver head whose box-head ident names a **schema** — an entity carrying the metaclass witness `db.schema(entity, db.schema())` — matches by family membership instead of exact unification. The sent/thrown value must be a box whose head entity reaches that schema through `db.schema`/`db.schema.extends` edges (transitive through extends, cycle-safe), and the head's single slot — `catch(db.error(err):: ...)` — unifies with the **whole** thrown value; the case split then happens by ordinary box unification in the handler (`err = db.error.wrapped(ctx, cause)`). Zero slots (`db.error()`) is a pure filter; two or more slots never match — a schema is not a constructor. Head matching tests **provenance, not conformance**: a shape-violating case box is still caught, and strict conformance is `type.check`'s question, spelled in the handler body. The membership reads are snapshot-pure, so the family is open — a case (or a whole user enum) transacted at runtime is catchable the moment its edges land. The exception is scoped to receiver heads: `=`, clause heads, and comprehension slots keep the exact patterns of the pattern grammar (ADR-0031).

**`catch(clause, [body...])` / `throw(predicate)`.** `catch` defines a dynamically scoped handler for values produced by `throw` in predicates executing in the scope of the body:

```
// throw an exit in child
catch(bar(message)::
    log("B")
end, [
    // code in this scope can `throw(bar(error))`
    log("A")
    throw(bar("error"))
    // code after this point is unreachable
])
// predicates following this run whether or not bar(_) is thrown
log("C")
```

`throw` sends a predicate up the dynamic scope to a matching `catch`; predicates after the throw in the sending context are **unreachable**. The handler runs with the thrown predicate's bindings, and control **resumes after the catch block** — the log order above is A, B, C. (The throw is shown inside the catch's body scope; a throw thrown where no matching catch encloses it is an unhandled throw — see below.)

**Catch pattern slots are the enclosing scope's own variables** (no fresh rename — the soundness assumption is that they are unbound again at each catch's entry). A repeated free name across two catch literals in one clause therefore co-refers: once the first handler binds it, the second catch's head unifies against the already-bound slots and can no longer match a throw carrying different values — the throw escapes as unhandled. Number the slots per catch when one clause catches several cases (`catch(db.error.type_mismatch(exp1, got1):: … end, […]), catch(db.error.type_mismatch(exp2, got2):: … end, […])` — the `db.error` entry's test is the exemplar); body variables are not affected, since the unwind restores each catch's entry state.

**Key difference — resume point.** With `provide`, control resumes from the handler back to the **use site**; with `catch`, control resumes from the handler to **after the catch block**. The log orderings in the examples above demonstrate this.

**Sender/receiver matching.** The receiver is matched with the sender via unification — or, when the head names a schema, by family membership (ADR-0034, above). Nesting implies sent predicates "bubble up" the chain of receivers; the innermost receiver whose head matches handles the predicate, and its commitment rules are fixed ([ADR-0034](adr/0034-receiver-heads.md): question 21 is resolved — a committed receiver's body failure is ordinary failure, and decline is spelled with rethrow/delegation, not a then-block form).

**Unhandled context.** Decided (see [ADR-0011](adr/0011-effects-and-cancellation.md)): a `throw` bubbles toward a matching `catch` — innermost-first, the nearest receiver whose head matches ([ADR-0034](adr/0034-receiver-heads.md)) — **cancelling sibling tasks as it goes**; a throw that reaches the root is unhandled — the whole computation fails and all tasks are torn down. Unmatched `use` behaves symmetrically: it bubbles the same way, services no `catch` on the way out, and at the root boundary renders `db.error.unhandled` with the sent predicate in slot 0 (ADR-0044). In practice programs establish catch-all error boundaries at the top. These primitives remain distinct from the error-taxonomy question (question 4, now minimally decided): `catch`/`throw` here are a control-flow mechanism, not an error-representation scheme.

### Values as control

`fail`/`throw` are the language's two control signals (the ADR-0011 taxonomy), and `ok`/`fail` reify them as ordinary values so combinators and data structures can carry them. `ok()`/`fail()` exist both as predicates — always succeed / always fail — and as values at three arities (boolean, option, result readings). Idiomatically, prefer control flow — plain failure for absence, thrown errors for abnormal conditions; the value forms exist for when failure must be a first-class value. The full design — the value triple, `expect.eq`, and the `boolean`/`option`/`result` lift converters — is specified in [stdlib.md](stdlib.md).

## Concrete Syntax (sketch)

> **Status.** The **Decided and enforced** subset below is implemented by the concrete-syntax front end (`src/lexer.rs`, `src/parser.rs`); `cargo test` runs doc-example drift tests against it (`parses_language_doc_examples`, `parses_db_notation_examples`). The notation remainder is decided in [ADR-0030](adr/0030-notation-remainder.md) — question #2 is resolved. The enforced subset: identifiers are a letter or `_` followed by letters, digits, `_`, or `.` (snake_case, dotted namespaces — as a consequence, `a-b` lexes as subtraction); `_` placeholder; `//` line comments (the only comment form); commas and newlines as interchangeable separators — with one precedence rule: operator lookahead crosses newlines (soft — `a = 1\n+ 2` is one predicate) but never a comma (hard — a comma always ends the item, so `foo(1, -2)` is two arguments and `test.eq(a, -b)` is a unary minus on the second argument); `[a, b]` list sugar; `::` + `end` clause literals (anonymous and named); operators as ordinary boxes in prefix position (`a = b` ≡ `=(a, b)`); brace maps with `=>` key-value pairs (bare items are key-only; mixed forms allowed; pairs exist only inside braces); list/map/set comprehensions whose binding slots are clause-head parameter slots — full expressions exactly as clause heads allow, in the pre-`for` slot, the bare map form, and both `k => v` pair sides (ADR-0015); precedence — comparisons are mutually non-associative and bind below `+`/`-`, which bind below `*`/`/`; unary `-` folds into numeric literals; the grouped operand `(e)` in any expression position — exactly one expression per paren, `(a, b)` and `()` errors — with the box-head carve-out after a complete expression decided by line and paren shape (ADR-0154); string escapes — the closed set `\"`, `\\`, `\n`, `\t`, and `\u{...}` (a braced Unicode scalar; raw UTF-8 including CR and raw newlines is legal content — reading is byte-exact, no normalization), with the printer rendering remaining control characters as `\u{...}` and everything else raw; numeric `_` separators between two digits, ints and floats alike (`1_000`, `1_000.000_1` — the bytes rule of ADR-0027 applied to numerics; the printer's canonical form has no separators); the **stropped identifier** — backtick-quoted, wide grammar (a non-empty run of any characters except backtick and newline), legal anywhere an ident is, the canonical form for names the bare charset cannot write (keywords, `foo-bar`, operator symbols); and `$`-prefixed hex bytes literals — case-insensitive, `_` separators between digits only, even digit count required, `$` alone the empty bytes value, the printer's canonical form lowercase without separators (ADR-0027). The operator set is **fixed** (see [ADR-0012](adr/0012-fixed-operator-set.md), extended by [ADR-0026](adr/0026-float-semantics.md)): `=` `==` `!=` `<` `>` `<=` `>=`, `+` `-`, `*` `/`, unary `-`; each infix form is sugar over the corresponding box (`a + b` ≡ `+(a, b)`). The **hard-keyword set is closed at six** — `end`, `for`, `try`, `then`, `else`, `and` — no new hard keyword without a notation ADR; the control-construct call heads (`try_and`, `try_then_else`) are retired — the constructs are the keyword blocks below, and the retired heads survive only as the stored-clause serialization shapes (ordinary calls spelled `try_and(...)` dispatch-miss). The **try blocks** are predicate-position constructs: `try B1 and B2 end` (conjunction — sequential in the prototype, ADR-0022(b)), `try B1 then B2 [else B3] end` (the soft cut; else-less means try failure yields zero solutions); blocks share the enclosing scope; the mid-keywords are hard separators. **Source conventions**: UTF-8 source; spans are byte offsets (mirroring the #43 span values); LF is the line convention — CR is ordinary inter-token whitespace (CRLF-edited sources parse) but raw CR inside a string literal is content; `//` comments end at LF; unknown escapes are parse errors. **Stored source is DB notation**: a program file is a sequence of glossary-style entries (glossary.mnt is the exemplar) — the REPL is the interactive surface, not the file format. **Printer contracts**: the round-trip guarantee (`parse_top(render(v))`) has exactly three standing exemptions — the `<box:id>` placeholder (an entity with no name in the rendering context's reverse-ident table), id-carrying variable references (rendered by name, presentation only), and names with no renderable form (containing a backtick or newline — placeholder fallback).

**Literals.** Integers, floats, and strings (double-quoted, with the closed escape set `\"`, `\\`, `\n`, `\t`, and `\u{...}` — a braced Unicode scalar; raw UTF-8 including CR and raw newlines is legal content, byte-exact, no normalization; the printer renders remaining control characters as `\u{...}`). Ints and floats take `_` separators between two digits (`1_000`, `1_000.000_1` — the bytes rule; the printer's canonical form has no separators). Float literals are `digits.digits` — no exponent notation — plus the **reserved literals `inf` and `nan`** (ADR-0026(2)); they are `Float` tokens, so unary minus folds (`-inf`, `-nan` — which canonicalizes to `nan`), and they are not usable as identifiers (`infinity` and `nan.foo` are ordinary idents). Plain identifiers name variables and are **snake_case**; an identifier is a letter or `_` followed by letters, digits, `_`, or `.` — so namespaces are dotted (`foo.bar`). `_` is an unbound placeholder. `//` starts a line comment. (Enforced by `src/lexer.rs`'s ident-character rule, tested by `hyphen_is_an_operator_not_an_ident_char`.)

**Box literals.** A box is written as an identifier (which may be namespaced with dots) followed by values in parentheses:

```
foo.bar(123, "hello", baz.quux())
```

> **Where type notation appears**: type expressions — `int()`, `color()`, `db.attr.type(...)`, `db.shape(...)`, `list.of(t)` — use the same box syntax. They are data, defined as a closed grammar with matching rules in the [Types section of database.md](database.md#types) (ADR-0003).

- The parentheses are what mark a box literal: an identifier followed by `()` is a box (a bare id), not a variable. The identifier may be bare (`baz()`) or dotted (`baz.quux()`).
- Dotted identifiers are namespaces: a naming convention with one existence constraint (a dotted ident record requires every proper prefix recorded — `db.constraint.namespace()`, batch-local at commit), structured by the `db.namespace` attr ([ADR-0047](adr/0047-namespaces.md)).
- Newlines and commas are interchangeable separators.

**List sugar.** Square brackets are sugar for a `list` box: `[123, "hello"]` ≡ `list(123, "hello")`.

**Operators as boxes.** Operators are ordinary boxes in prefix position: `a = b` ≡ `=(a, b)`. The set is **fixed and enumerated** ([ADR-0012](adr/0012-fixed-operator-set.md)); authors cannot define infix operators.

Comparison (mutually non-associative, lowest precedence): `=` (unification), `==` (numeric equality — ADR-0026(7)), `!=`, `<`, `>`, `<=`, `>=`. Additive (left-associative): `+`, `-`. Multiplicative (left-associative): `*`, `/`. Unary `-` folds into numeric literals and otherwise parses as a prefix operator. Operands may be parenthesized: `(a + b) * c` groups — exactly one expression per paren (ADR-0154), so a parenthesized comparison is an operand (`a == (b == c)` is one comparison), never a box head. Comparison forms are two-argument predicates: `=` is unification (exact value equality — the value ordering, ADR-0026(6)); the rest are **numeric** predicates (`x < y` ≡ `<(x, y)` — ints and floats compared numerically; `a == b` ≡ `==(a, b)` — IEEE value equality, zeros collapse, NaN unequal; a non-numeric operand throws); the additive and multiplicative boxes compute, taking an output argument first (ADR-0006) — `+(sum, a, b)` — so infix arithmetic in expression position is sugar for a splat-hoisted predicate call (`a + b` ≡ `@+(a, b)`; splat-before is pure desugaring per [ADR-0013](adr/0013-splat-desugaring.md)), and so is unary minus over a non-literal (`-x` hoists `-(out, x)` — ADR-0026(9)). Precedence, from loosest to tightest: comparisons below additive below multiplicative:

```
a = b + c * d    // ≡ =(a, @+(b, @*(c, d)))
x < y            // ≡ <(x, y)
(a + b) * c      // the grouped operand (ADR-0154)
+(sum, 1, 2)     // the box-head form; infix is sugar for it
```

**Operators are entities** ([ADR-0024](adr/0024-operator-entities.md)). Each fixed operator is a database entity whose `db.ident` is its symbol — the glossary carries the entries (plus `@`), each with a `db.doc` and executable `test()` assertions written in infix form, and the glossary's drift checks resolve every operator occurrence against them. Symbols are valid `db.ident` values but are **not writable as bare source identifiers** — an operator token outside box-head position is an operator, so using an operator and referring to one never collide. The bare-id box is the operator-as-value: `+()` is the `+` entity as a value, so `apply([sum, 2, 3], +())` ≡ `+(sum, 2, 3)`, and database lookup by the symbol string works too. Comparisons being numeric is deliberate: the standard value ordering (type-tag-first) sorts maps and indexes, and gets its own predicate family — `ord.cmp`, `ord.min`, … ([ADR-0037](adr/0037-ordering-vocabulary.md)); string collation would be a different ordering entirely, a separate family under its own decision. Equality is two-predicate by design ([ADR-0026](adr/0026-float-semantics.md)): `=` is exact (the value ordering — `nan = nan` succeeds, `-0.0 = 0.0` fails, `x = nan` is the NaN test), `==` is IEEE-strict (`-0.0 == 0.0` succeeds, `nan == nan` fails).

Arithmetic is numeric with promotion (ADR-0026(4)): int op int stays int — checked, integer overflow throws — and any float operand promotes the computation to f64 and the result to a float; `/` always yields float (IEEE division: `1 / 2` is `0.5`, `6 / 2` is `3.0`; zero divisor yields ±inf, `0 / 0` yields `nan` — ADR-0026(1), no error case). Exact integer division, if wanted, is future stdlib vocabulary.

Comparisons being mutually non-associative means a chain like `a = b = c` is a parse error — write it as a conjunction of predicates instead. `+` is int/float only; string concatenation is a stdlib predicate ([ADR-0012](adr/0012-fixed-operator-set.md)):

```
string.concat(greeting, "hello, ", name)
```

The front end stays permissive in prefix position: any operator before an operand parses (as `PrefixOp` for infix-only symbols), and the evaluator rejects operator boxes that don't exist. The box-head carve-out is decided by line and paren shape ([ADR-0154](adr/0154-the-grouping-paren.md)). At item and operand start — where nothing precedes — an operator followed (across separators) by `(` is unconditionally the box-head form (`=(a, b)`, the data spellings `+(1, 2)` and `-(x)`, `@ (x)` a box not a splat). After a complete expression, a newline before the operator is the item signal: the box-head form, parens' contents aside (`x = 1` then `+(sum, 2, 3)` is two predicates; the operator-entry sequence `<(db.doc("lt"))` then `>=(db.doc("ge"))` stays two entries — [ADR-0024](adr/0024-operator-entities.md) makes this load-bearing, since operator-headed entries and predicate calls are ordinary sequence items, often single-argument, so a paren-shape test alone cannot carry it). On the same line the paren's shape decides: an argument list — a top-level comma, an empty body, a non-expression, an unclosed paren — ends the item (the juxtaposed `x = 1 +(sum, 2, 3)` spelling), while a single closing expression is a grouped operand and infix continues (`a + (b * c)` is one predicate). `=>` is map-pair syntax (ADR-0005), not an operator; `@` is the splat prefix ([ADR-0013](adr/0013-splat-desugaring.md)), not part of this set.

**Splat operator.** `@` parses as a prefix operator over a predicate call (`@bar(3, 4)`). It is pure desugaring ([ADR-0013](adr/0013-splat-desugaring.md)): `foo(1, 2, @bar(3, 4))` is exactly `bar(out, 3, 4)` — with `out` a compiler-fresh variable, distinct per hoist site — then `foo(1, 2, out)`. The rewrite is freely backtracking (multiple solutions of the lifted predicate yield multiple solutions of the enclosing call); failure propagation is identical to the desugared form; sibling splats hoist left-to-right, nested splats innermost-first. Whitespace does not disambiguate at operand start: an operator followed (across separators) by `(` is the operator-as-box-head form there — the line-and-shape rule (ADR-0154) governs only after a complete expression — so `@ (x)` is a box, not a splat.

**Try blocks.** The control constructs are keyword blocks in predicate position (ADR-0030(6)) — the retired `try_and`/`try_then_else` call forms are ordinary data now:

```
try
    producer_a(x)
and
    producer_b(y)
end
```

```
try
    try_one()
then
    then_two()
else
    else_three()
end
```

`try B1 and B2 end` is the conjunction construct (sequential in the prototype, ADR-0022(b)); `try B1 then B2 [else B3] end` is the soft cut, else-less meaning try failure yields zero solutions. Blocks are predicate sequences sharing the enclosing scope; the mid-keywords and `end` are hard separators (operator lookahead never crosses them); a bare `try B1 end` is a parse error; a try block in expression position is a lowering error. The heads `try_and`/`try_then_else` survive only as the stored-clause serialization shapes — engine-reserved, not callable.

**Stropping.** A backtick-quoted identifier (`` `try` ``, `` `foo-bar` ``) is legal anywhere an ident is: the stropped text is the name — a non-empty run of any characters except backtick and newline (wide grammar, ADR-0030(7)). It reaches keywords, operator symbols, and names outside the bare charset, and is the printer's canonical form for any name that is not bare-eligible (the reverse-ident table's output must re-parse). The hard-keyword set is closed at six — `end`, `for`, `try`, `then`, `else`, `and` — no new hard keyword without a notation ADR.

**Clause literals.** The anonymous form

```
[arg1, arg2]::
    some_goal(arg3, arg2)
    another_goal(arg1, arg3)
end
```

desugars to `clause([arg1, arg2], [some_goal(arg3, arg2), another_goal(arg1, arg3)])`. The named form

```
some.clause(arg1, arg2):: ... end
```

desugars to `clause(some.clause(arg1, arg2), [...predicates...])`.

**Maps.** Written with braces, and enforced by the front end (see [ADR-0005](adr/0005-map-pair-syntax.md)). A brace collection doubles as map and set: a **bare** item is a key-only entry (a set member); an item written with **`=>`** is a key-value pair. Mixed forms are allowed — `{width() => 10, height() => 20, class("foo"), class("bar")}` — and both sides of a pair are full expressions: `{a + b => c * d}` is one pair item whose key and value are the sum and the product. Separators cut between items, and `=>` is not an operator: outside a brace literal (`a => b`) or nested in a value position (`{a => b => c}`) it is a parse error. Keys are ground at insertion (no bindable variables; `_` placeholders allowed, fresh per occurrence) and box keys compare by entity-id identity — see [ADR-0004](adr/0004-map-keys.md). The parser accepts variables in key position (`{x => 1}` parses); a bindable key is rejected dynamically, when the insertion fails — never at parse time.

**Comprehensions.** List and map comprehensions are collection in expression position — pure desugaring ([ADR-0014](adr/0014-comprehension-desugaring.md)):

```
list = [x for predicate(y), another_goal(x, y)]
```

is exactly

```
list = @list.collect([x]::
    predicate(y)
    another_goal(x, y)
end)
```

The comprehension body is a comma/newline-separated sequence of predicates; it is wrapped in an inline clause whose head is the binding slot. The splat ([ADR-0013](adr/0013-splat-desugaring.md)) hoists the collect call immediately before the enclosing predicate, with a fresh variable in the output slot (ADR-0006) and the clause in tail position; `list.collect` always succeeds, so the comprehension has exactly one solution, re-collected under backtracking. Map comprehensions additionally accept a **pair binding**, written with `=>` (ADR-0005):

```
m = {k => v for predicate(y), another_goal(x, y)}
```

is exactly

```
m = @map.collect([k, v]::
    predicate(y)
    another_goal(x, y)
end)
```

The inline clause takes a two-parameter list — the pair sides, which are full expressions exactly as clause heads allow. **Every comprehension binding slot — the list pre-`for` slot, the bare map form `{x for ...}`, and both sides of the pair form — is exactly a clause-head parameter slot** ([ADR-0015](adr/0015-comprehension-binding-slots.md)): binding grammar, fresh-variable rules, and pattern forms are inherited from clause heads, not redefined. **Free names capture lexically** ([ADR-0033](adr/0033-inline-clause-capture.md)): the desugared collect clause is anonymous, so a body name that resolves in the enclosing scope captures it — `y = 5, l = [x for ok(), x = y]` collects `[5]`, and `[x for list.member(x, ys)]` iterates an enclosing `ys`. So the head may be a general expression:

```
list = [n * n for range.to(n, 1, 3)]
// ≡ @list.collect([n * n]:: range.to(n, 1, 3) end)
```

Comprehensions compose with the control-flow primitives — e.g. order-preserving collection over a concurrent conjunction:

```
list = [x for try sleep(1000), x = 1 and x = 2 end]
// list = [1, 2]
```

### DB notation

DB notation is a text format for initializing a database, using boxes for syntax. A top-level bare map/set literal is also an entry — the anonymous entry (ADR-0109), below.

DB notation is used for the glossary entries (`docs/glossary.mnt`, the authoritative definitions data file).

### Glossary entry format

Each glossary entry is an entity in DB notation. The entry's head is the entity's identity (its `db.ident`); each item is an attribute: a human-readable `db.doc` definition and any number of `db.schema` values:

```
entity_name(
    db.doc("human-readable definition")
    db.schema(schema_name())
)
```

Every glossary entity carries `db.doc`. The `db.doc` value is `union(string(), list.of(text.block()))` (ADR-0035): a bare string is a one-paragraph document, and entries needing sections, lists, or links use the block form — a list of `text.para`/`text.heading`/`text.items` blocks whose inline content mixes plain strings with markup boxes (`text.em`, `text.strong`, `text.code`, `text.link` — the label-less one-slot form being the entity mention, ADR-0036). The glossary data file itself uses the block form throughout (every entry migrated, ADR-0035's follow-up), including parenthesized cross-references linkified into `text.link` runs; `cargo test` validates the structured form.

Schema parents follow a convention: an entity whose instances are primitive datums declares `db.schema(value())`. An entity whose instances are structured box values declares the `db.shape` attr — one value per arity, a list of type expressions positionally describing the box's items, the list's length selecting the arity it governs (ADR-0036); carrying `db.shape` is what makes an entity's instances boxes, and no separate schema is needed.

Type expressions are data: a schema may extend another via `db.schema.extends` — members of the extending schema are thereby members of the extended one, transitively. `value()` and `db.schema()` extend `db.type()`, so every value entity and every schema ref is a type expression without individual markers; `union`, `list.of`, and `map.of` declare `db.schema(db.type())` directly. The grammar and matching rules are defined in the [Types section of database.md](database.md#types).

A top-level box describes an entity. The box's id (as represented in text) is the entity's `db.ident`. The box's items are the entity's attrs. Attribute heads may be bare or dotted — the parentheses are what make them boxes. For example:

```
foo(
    db.doc("a foo entity")
)
```

Produces the `(entity, attr, value)` database items:

```
(id, db.ident(), "foo")
(id, db.doc(), "a foo entity")
```

When an entity has multiple values for one attr, each value is its own repeated field occurrence — not multiple values packed into one field:

```
some_entity(
    some_attr("first value")
    some_attr("second value")
)
```

Produces:

```
(id, db.ident(), "some_entity")
(id, some_attr(), "first value")
(id, some_attr(), "second value")
```

A clause item inside an entity becomes an attr whose value is the clause:

```
range.to(
    db.doc("half-open range: range.to(min, max) is [min, max); range.to(out, min, max) holds for out in it")
    [out, min, max]::
        out >= min
        out < max
    end

    test()::
        test.ok(range.to(5, 0, 10))
        test.fail(range.to(20, 0, 10))
    end
)
```

Produces

```
(id, db.ident(), "range.to")
(id, db.doc(), "half-open range: range.to(min, max) is [min, max); range.to(out, min, max) holds for out in it")
(id, predicate(), clause([out, min, max], [>=(out, min), <(out, max)]))
(id, test(), clause([], [test.ok(range.to(5, 0, 10)), test.fail(range.to(20, 0, 10))]))
```

(The clause-valued attr is the point of the example — an attr whose value is a clause. Here the clause body _is_ the enumeration primitive: with `out` unbound, `range.to` enumerates; with `out` ground, it tests. See [ADR-0017](adr/0017-range-values-and-goals.md). Note that the real `range.to` is a native builtin — the entry documents it; it does not define it. For a _defining_ example see [ADR-0025](adr/0025-db-resident-clauses.md) and the glossary's `example.double`.)

A test attr may carry a **description** ([ADR-0072](adr/0072-test-description.md)): the paren items are still the clause's params, and the runner-and-view contract gives the one-ground-string-parameter shape its meaning — `test("two by three is six"):: … end` stores `clause(["two by three is six"], …)`, and the string renders in place of the clause in `test.view`'s rows and the cargo gate's report lines. The description is rendering metadata, never part of a failure detail; the zero-parameter form is unchanged, and any other parameter shape (a variable, a non-string, two or more items) is not runnable as written — there are no call arguments to unify.

**DB-resident clauses dispatch** ([ADR-0025](adr/0025-db-resident-clauses.md)). A loaded entity's `predicate()` attr is executable: when a call's head resolves to an entity carrying a `predicate()` clause whose parameter count matches the call arity, the stored clause value reconstructs to runnable IR and runs through the ordinary predicate machinery — rename, unify, splice — so loaded predicates recurse and compose with builtins like any session-defined one. Dispatch order is static builtins, then the REPL session's own definitions, then DB-resident clauses, then the does-not-exist throw; a loaded clause is shadowed by a same-named session definition and never shadows a builtin. More than one arity-matching `predicate()` clause on one entity is the **ordered multi-clause search** ([ADR-0048](adr/0048-code-in-db-landing.md), stage 2, landed): the first matching clause splices and the rest ride out as the fork machinery's parked alternatives — clause-index order the outermost ordering key — and the stage-1 `db.error.ambiguous_clause` throw retired with its thrower. `:load` is idempotent — re-loading an edited file replaces the entity's attrs (the retract carried in the same transaction, ADR-0009's discipline) — so the edit-reload-call loop works against the loaded glossary.

**Defines transact; the store retired** ([ADR-0048](adr/0048-code-in-db-landing.md), stage 3, landed): a REPL definition is one transaction — the `db.ident` record for an unrecorded head, ident records for any missing dotted prefixes ([ADR-0047](adr/0047-namespaces.md)'s existence constraint satisfied batch-locally), the `predicate()` clause value, and the retracts of the entity's arity-matching clauses (define replaces the arity family; multi-clause predicates are file-authored or `db.retract`-edited live; an identical re-definition is a no-op). The session store is gone — dispatch reads static builtins → DB clauses → does-not-exist — and the clause value is the source of record: the [bytecode cache](adr/0007-ids-and-index-model.md)'s key hashes its canonical serialization. Definitions whose serialization exceeds the stored form's grammar — a map pattern with a bindable key — reject with the groundness throw.

Comprehensions inside clause items compile per their desugaring ([ADR-0014](adr/0014-comprehension-desugaring.md)): the collected call hoists as a stored predicate immediately before the enclosing predicate, with a fresh unnamed output var spliced into the argument slot — `test.eq([0, 1, 2], [x for range.to(x, 0, 3)])` stores as the body `list.collect(_, [x]:: range.to(x, 0, 3) end)` then `test.eq([0, 1, 2], _)`, the inline clause a `clause` value and `_` a fresh var shared by both slots. Binding slots are comprehension-local (their own clause scope), so a comprehension's `x` never co-refers with an outer `x`.

Splats inside clause items compile per their desugaring ([ADR-0013](adr/0013-splat-desugaring.md)), mirroring the interpreter's lowering shape-for-shape: `test.eq(5, @+(2, 3))` stores as the body `+(out, 2, 3)` then `test.eq(5, out)`, `out` a fresh unnamed var in the clause's scope shared by both slots. The splatted call is written without its output slot — `@predicate(args...)` supplies it as the first argument — and the hoist splices immediately before the enclosing predicate, sibling splats left-to-right and nested splats innermost-first; a splat in a parameter slot (`[out, @dbl(x)]:: … end`) fuses to the end of the stored body, the lowering's clause-head placement. A splat over a non-call fails the load (the lowering's `SplatNotACall`), so a splatted non-call never stores as silently-wrong data; failure and backtracking behavior of the stored form are by construction those of the desugared predicate sequence.

### Anonymous entries

Not every entry needs a name. Seed data whose ident nobody consumes — transcript entries read back by query over their attrs, glyph entities addressed by lookup — is spelled as the **anonymous entry** ([ADR-0109](adr/0109-anonymous-entries.md)): the top-level bare map/set literal, one entry per brace, each key-only item one attr datom:

```
{
    db.id("01a23790-0000-7000-8000-0000000000b1")
    db.schema(repl.entry())
    repl.entry.session(live.session())
    repl.entry.seq(1)
    repl.entry.kind(repl.entry.input())
    repl.entry.value("x = 1, y = x + 2")
}
```

Produces the same `(entity, attr, value)` items a named entry would, minus the `db.ident` record:

```
(id, db.schema(), repl.entry())
(id, repl.entry.session(), <live.session()>)
(id, repl.entry.seq(), 1)
(id, repl.entry.kind(), repl.entry.input())
(id, repl.entry.value(), "x = 1, y = x + 2")
```

The rules, the named entry's carried over unchanged in kind:

- **`db.id` is required** — the same reader-consumed pseudo-attr as on a named entry ([ADR-0050](adr/0050-storage-engine.md) decision 5): the source is the authoritative record of the id, consumed never stored, forbidden to collide. A brace without one has no reload identity and fails the load (`mentaculus mint <file>` assigns ids, inserting the `db.id` line just inside the `{`).
- **No `db.ident` datom is emitted.** The entity is pinned by its id and referenced by lookup — query over its attrs, or reverse enumeration of ref values pointing at it — and never by name. Naming an anonymous entry is unspellable by construction: that is the feature. The `db.doc` attr stays optional (anonymous entries are instance data), and `db.schema` is an ordinary optional attr.
- **Key-only items only.** A `=>` pair inside an anonymous entry is a load error, not datoms-of-something-else — an entry is a set of attrs, and mixed forms would make the brace's reading ambiguous. The same item grammar as the named box applies otherwise, clause literals included: an anonymous clause (`[out, n]:: … end`) is the `predicate` attr of the anonymous entity, a named one (`test():: … end`) its head's attr — the item compiler never consults the entry head.
- **Reload is idempotent.** Re-loading keys on the pinned id and replaces the entity's attrs in one transaction (the `:load` discipline of [ADR-0048](adr/0048-code-in-db-landing.md) verbatim); an anonymous entry never mints at load.
- **Loader notation, not value notation.** The form appears in files, `--mint`, and `:load` — never in `string.render` output: an unnamed entity still prints through the `<box:id>` placeholder (the round-trip contract's standing exemptions unchanged).
- **The REPL boundary stands.** Top-level `{…}` in REPL input evaluates as a map/set value expression, as it always has; live writes go through `db.transact` (whether REPL input ever admits the entry form is [DESIGN.md](DESIGN.md) question #68).

## Invariants

- Values never mutate; all observable state change goes through the database.
- Boxes always carry database ids; source text references names, storage holds ids.
- A clause is itself data (a box), so clauses can be built, inspected, and stored like any value.
- A map is a sorted map/set; keys are ground at insertion (no bindable variables; `_` placeholders allowed, fresh per occurrence); box keys compare by entity id (ADR-0004).
- All values admit a total ordering.
- Collection of a predicate's solutions is a join point for the concurrency it spawned.

## Open Questions

- **Name for "box"**: **Resolved** ([ADR-0029](adr/0029-goal-renames-to-predicate.md), tracked in [DESIGN.md](DESIGN.md) as question 1) — "box" stays; the data/call duality it carries is documented and stable, and every alternative examined either collides with an existing use, misses one of the two roles, or drags unwanted connotations.
- **Concrete syntax/notation**: **Resolved** ([ADR-0030](adr/0030-notation-remainder.md), tracked in [DESIGN.md](DESIGN.md) as question 2). The enforced subset is documented in [Concrete Syntax](#concrete-syntax-sketch) (see the status blockquote there for the full contract): the closed escape set (`\"`, `\\`, `\n`, `\t`, `\u{...}`, raw UTF-8 legal content), numeric `_` separators, pinned source conventions, the hard-keyword set closed at six, the try-block constructs (the `try_and`/`try_then_else` call forms retired — the heads survive as engine-reserved serialization shapes), wide backtick stropping, DB notation as the stored-source format, and the printer's round-trip exemptions. The operator set was decided earlier ([ADR-0012](adr/0012-fixed-operator-set.md), [ADR-0024](adr/0024-operator-entities.md)); pattern-form syntax questions are owned by the pattern-matching grammar question (#5).
- **`bytes` literal syntax**: **Resolved** ([ADR-0027](adr/0027-bytes-literal.md), tracked in [DESIGN.md](DESIGN.md) as question 29) and enforced: a `$` prefix followed by an even number of case-insensitive hex digits (`$A9F4_F00F`; `$6869`; `$0100` not `$100`), `_` a visual separator between digits only, and `$` alone the empty bytes value — the zero-digit case, required for printer round-trip (ADR-0022(f)). The printer's canonical form is lowercase hex without separators. `bytes/1` is in the runtime type-check family; the syntax does not decide `pattern.data` byte packing (ADR-0002's separate deferral); the bytes operation family is decided separately ([ADR-0028](adr/0028-bytes-operations.md), stdlib.md "Bytes").
- **Module/namespace story**: **Resolved** ([ADR-0047](adr/0047-namespaces.md), tracked in [DESIGN.md](DESIGN.md) as question 3) — namespaces are a naming convention: a dotted name is one flat ident string resolved exactly per [ADR-0023](adr/0023-ident-resolution.md) (no module entity, no visibility or import machinery, and dispatch never scopes by namespace); one existence constraint — asserting or re-pointing a `db.ident` record for a dotted name requires every proper dotted prefix to be a recorded ident, checked batch-local at commit (`db.constraint.namespace()`, decided on the ADR-0007 constraint shape; loader/validator-enforced until the constraint machinery lands); structure is data — members carry `db.namespace(parent)`, a ref value reverse-enumerable through VAET and coherence-checked against the ident string; files stay uninterpreted transport (multi-file legal, no namespace↔file binding).
- **Error taxonomy**: minimally decided in [ADR-0011](adr/0011-effects-and-cancellation.md): **fail** (zero solutions, consumed by control flow) vs. **throw** (abortive escape carrying an arbitrary predicate value, dispatched by `catch`). The standard error-value schemas are decided in [ADR-0016](adr/0016-error-value-model.md); classes and stack traces remain deferred to the prototype (tracked in [DESIGN.md](DESIGN.md) as question 4).
- **Pattern-matching grammar vs. db.idents**: **Resolved** ([ADR-0031](adr/0031-pattern-matching-grammar.md)). There is no separate pattern grammar — a pattern is an ordinary expression in a unification position (clause-head parameter slots, `catch`/`provide` handler heads, `=`); structure matching is term nesting; name matching is entity-id identity (never strings, via the ADR-0023 indirection); repeated free names co-refer (equality constraints); map patterns match exact key sets with ground keys (ADR-0004, ADR-0022(c) ratified); literals are exact (strict numerics, byte-exact strings, the NaN test); box-pattern heads are idents (no head wildcards, no id literals); no type annotations or schema-membership patterns — the latter since resolved as a receiver-head-only rule ([ADR-0034](adr/0034-receiver-heads.md): schema heads in catch/provide match by family membership; general patterns stay exact); pattern failure is failure (zero solutions, never a throw); head patterns bind but do not dispatch (multi-clause selection is owned by the code-in-DB work, ADR-0025 stage 2) — tracked in [DESIGN.md](DESIGN.md) as question 5.
- **Cancellation semantics**: decided in [ADR-0011](adr/0011-effects-and-cancellation.md) — cooperative, observed at effect boundaries ("no further effects after cancellation," no wall-clock bound on pure computation); silent; collectors join after signalling cancellation. Take-first-n and timeouts are defined in terms of `collect_while`/cancellation (tracked in [DESIGN.md](DESIGN.md) as question 6; see also question 19 on `collect_while`).
- **Name for "predicate"**: **Resolved** ([ADR-0029](adr/0029-goal-renames-to-predicate.md), tracked in [DESIGN.md](DESIGN.md) as question 18) — renamed from "goal": one family word covering definition, call site, and closure value (the way "function" does in JavaScript); code-as-data collapses Prolog's reason for the predicate/goal split. The sweep renamed the surface (`predicate()` attr, `predicate.builtin`, `apply`'s type-mismatch strings), glossary, docs, ADRs, and engine internals.
- **`collect_while` semantics**: decided in [ADR-0011](adr/0011-effects-and-cancellation.md), refined by [ADR-0044](adr/0044-effect-handler-machinery.md) and landed (T1.3): `collect_while(result, final_state, init_state, predicate)` (ADR-0006 argument order) collects in production order over a `[state0, item, state]` producer clause, stops via the `collect.stop(final_state)` escape (or producer exhaustion), and cancels-and-joins remaining producers; take-first-n is a counting wrapper clause, timeouts are external cancellation (tracked in [DESIGN.md](DESIGN.md) as question 19).
- **Comprehension grammar**: decided in [ADR-0015](adr/0015-comprehension-binding-slots.md): binding slots are clause-head slots — expressions allowed exactly as clause heads allow, in the pre-`for` slot, the bare map form, and both pair sides (amending [ADR-0005](adr/0005-map-pair-syntax.md)'s bare-identifier restriction); collected value is the head unified with the collect call's fresh argument (desugaring in [ADR-0014](adr/0014-comprehension-desugaring.md), splat in [ADR-0013](adr/0013-splat-desugaring.md)) — question 20 fully resolved (tracked in [DESIGN.md](DESIGN.md) as question 20). Pattern-form questions (nested patterns, structure vs. names) were owned by the separate pattern-matching grammar open question — now resolved ([ADR-0031](adr/0031-pattern-matching-grammar.md)); comprehension slots inherit the full pattern grammar.
- **Enumeration primitive**: decided in [ADR-0017](adr/0017-range-values-and-goals.md): `range.to`/`range.through` _are_ the enumeration primitive — one entity, two readings (predicate in call position, value in box position, disambiguated by arity); the retired arithmetic range clauses are superseded (see the ADR); conformance needs no new rules (existing schema-membership + `db.shape` composition); infinite ranges iterate only under bounded collection — question 51 resolved (tracked in [DESIGN.md](DESIGN.md) as question 51).
- **Handler-failure propagation for `provide`/`catch`**: **Resolved** ([ADR-0034](adr/0034-receiver-heads.md), tracked in [DESIGN.md](DESIGN.md) as question 21). Receivers are consulted innermost-first by head match alone; a matching head **commits** the receiver — one event, one receiver — and the body's failure is ordinary failure at the resume point (a failed catch handler backtracks from the catch entry; a failed provide handler gives the `use` zero solutions, the handler running as-if-spliced at the use site). Decline is spelled with the existing signals — rethrow for catch, delegation via re-`use` for provide (a running receiver is not its own receiver) — and the then-block design is rejected: it would be a third signal in disguise against the ADR-0011 taxonomy.
- **Catch matching for schema heads**: **Resolved** ([ADR-0034](adr/0034-receiver-heads.md), tracked in [DESIGN.md](DESIGN.md) as question 50). Receiver heads naming a schema — an entity carrying `db.schema(entity, db.schema())` — match by family membership: the thrown value must be a box whose head entity reaches the schema through `db.schema`/`db.schema.extends` edges (transitive through extends), and the head's single slot unifies with the whole thrown value. `catch(db.error(err):: ...)` is the enum-wide error boundary; exact-case and bare-variable catches are unchanged; the exception is scoped to receiver heads — general patterns stay exact (ADR-0031).
- **Map unification**: **Resolved** ([ADR-0032](adr/0032-map-unification.md)). Maps unify — the ADR-0022(c) placeholder ratified as the rule: exact key sets (no subset matching — it would break symmetry and the relational reading), pairwise value unification, and keys that never bind — a bindable key on either side fails the match, extending ADR-0004's ground-at-insertion rationale (ordering stability, immutable key sets) to unification. Set members unify only with set members; a map against a non-map fails (a bare variable aside); key equality is the standard value ordering. Map patterns (ADR-0031) ride on this rule — tracked in [DESIGN.md](DESIGN.md) as question 31.
- **Inline-clause free-variable capture**: **Resolved** ([ADR-0033](adr/0033-inline-clause-capture.md)). Anonymous clause literals capture lexically: a free name that resolves in the enclosing scope at lowering is captured as a (slot, caller term) pair — call time aliases slot and caller through ordinary call mechanics, so the collect/call alpha-renames need no skip set. Reads see the enclosing binding; writes are enumeration-local for the collect family (the subst restores per solution) and write through on direct calls. Named definitions and clause values are environment-free — the capture walk stops at a definition's boundary, and `apply` now calls clause values with bindings through the params only. The clause value serialization records the capture pairs (a third list item), so the DB round trip re-links them — the stdlib's derived list/map vocabulary can migrate into glossary clauses (follow-on work; the blocker is lifted) — tracked in [DESIGN.md](DESIGN.md) as question 57.
- **Unhandled context**: decided in [ADR-0011](adr/0011-effects-and-cancellation.md): an uncaught `throw` or unmatched `use` bubbles to the root, failing the whole computation and tearing down all tasks; programs establish catch-all error boundaries at the top (tracked in [DESIGN.md](DESIGN.md) as question 22).
- **Anonymous entries in the REPL**: **partially decided** ([ADR-0109](adr/0109-anonymous-entries.md), tracked in [DESIGN.md](DESIGN.md) as question 68) — the anonymous entry is file/`--mint`/`--load` notation; REPL input evaluates a top-level `{…}` as a map/set value expression (as it always has) and live writes stay `db.transact`, because retyping the literal as a define would silently change existing REPL semantics. Whether REPL input ever admits the entry form — and whether an anonymous entry could ever be minted at a live gesture (every entry needs a pinned id, so the gesture would mint-and-write one) — is decided with the first consumer that wants it.
- **Splat predicate-lift operators**: decided in [ADR-0013](adr/0013-splat-desugaring.md): pure desugaring — `foo(1, 2, @bar(3, 4))` is exactly:

  ```
  foo(1, 2, @bar(3, 4))    // ≡ bar(out, 3, 4), then foo(1, 2, out)
  ```

with `out` a compiler-fresh variable (distinct per hoist site; nested splats each get their own). Sibling splats hoist in left-to-right textual order; nested splats hoist innermost-first. The rewrite is freely backtracking — multiple solutions of the lifted predicate yield multiple solutions of the enclosing call — and failure propagation is identical to the desugared form. Splat-after is dropped: nothing needed it, and its after-hoisting semantics strained the relational reading; reintroduction would be a new ADR (tracked in [DESIGN.md](DESIGN.md) as question 32).
