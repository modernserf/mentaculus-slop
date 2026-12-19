# Mentaculus syntax cheat-sheet

Distilled from `docs/language.md` (authoritative), `docs/database.md`, `docs/stdlib.md`, and the exemplar sources under `mnt/stdlib/`. When in doubt, check the docs — doc examples are drift-tested by `cargo test`, so the docs stay honest.

## Lexical rules

- Identifiers: a letter or `_` first, then letters, digits, `_`, or `.` — snake_case, dots name namespaces (`list.collect`, `string.concat`). `a-b` lexes as subtraction, never a name.
- Seven hard keywords, closed set: `end`, `for`, `try`, `then`, `else`, `and`, `or`. Mid-keywords and `end` are hard separators — operator lookahead never crosses them. `and` is try's mid-keyword only — `try B1 and B2 end` is the try/and conjunction block, never an infix connective; a try body's conjunction is a predicate sequence (`try p1 p2 then … end`) or one structural unification (`try [dx, dy] = [0.0, 0.0] then … end`). `or` is the try/then guard-chain arm keyword only — legal after a then-block in a chain, never after `try … and … end` and never a general disjunction connective (ADR-0245); bare `or` is reserved (strop `` `or` `` for a name named `or`; dotted names like `int.or` are unaffected).
- Stropping: a backtick-quoted name (`` `foo-bar` ``, `` `=` ``, `` `end` ``) is legal anywhere an ident is — the canonical form for names the bare charset cannot write.
- `_` is the anonymous placeholder, fresh per occurrence.
- Comments: `//` line comments only.
- Separators: commas and newlines are interchangeable. One precedence rule: operator lookahead crosses newlines (soft — `a = 1` newline `+ 2` is one predicate) but never a comma (hard — `foo(1, -2)` is two arguments, the second a unary minus).
- Source is UTF-8, LF convention.

## Literals

- Ints: `42`, `1_000` — `_` separators between two digits only.
- Floats: `digits.digits` — no exponent notation. Reserved literals `inf` and `nan` (unary minus folds: `-inf`; `-nan` canonicalizes to `nan`).
- Strings: double-quoted; closed escape set `\"`, `\\`, `\n`, `\t`, `\u{...}`; raw UTF-8 including newlines is legal content; byte-exact, no normalization.
- Bytes: `$` + an even count of hex digits, `_` separators between digits (`$68_69`, `$A9F4_F00F`); `$` alone is the empty bytes value. Printer canonical form: lowercase, no separators.

## Values, boxes, lists, maps

- All values are immutable; observable state change goes only through the database.
- **Box literal**: `head(arg, ...)` — the parentheses make it a box; a bare ident is a variable. `foo()` is the 0-item box. Box heads resolve to database entities by `db.ident`. A box is both data structure and call form.
- **Calls are statements; boxes are expressions**: `name(args)` in predicate position dispatches a call; anywhere an _expression_ is expected — an argument, the right-hand side of `=` — the same text is a **box literal**. `x = foo(y)` unifies `x` with the box, it does not call; write `foo(x, y)` with the output slot first.
- **List**: `[a, b]` is sugar for the n-ary box `list(a, b)` — lists are boxes, no separate structure. **No cons syntax**: `list(h, t)` is the two-item list `[h, t]`, not a cons cell; build lists with `list.append(out, front, [item])`.
- **Map/set**: braces. `{k => v}` is a pair; a bare item is a key-only set member; mixed forms allowed — `{width() => 10, class("foo")}`. `=>` is legal only inside braces (`a => b` outside is a parse error; no `{a => b => c}`).
- Keys are **ground at insertion**: a bindable (unbound) variable in key position fails the insertion dynamically (it parses fine); `_` is allowed in key position, fresh per occurrence. Values may contain variables.
- Box keys compare by entity id — structurally identical box literals denote the same key: `{foo(1), foo(1)}` is a one-item set.
- Maps unify exactly: same key sets, values pairwise; `{a} = {a => 1}` fails; `{X => 1} = {a => Y}` fails (keys never bind).
- **Type expressions are data** in the same box syntax: `int()`, `float()`, `string()`, `bytes()`, `box()`, `list()`, `map()`, `clause()`, `value()` (the top type), `union(a, b)`, `list.of(t)`, `map.of(k, v)`, plus schema refs by entity name.

## Operators — fixed set, infix is sugar over boxes

- Precedence, loosest to tightest: comparisons, then `+` `-`, then `*` `/` (each group left-associative except comparisons).
- Comparisons — **mutually non-associative**: `a = b = c` is a parse error; write a conjunction instead.
- `=` is **unification** — exact value equality (`nan = nan` succeeds — this is the NaN test; `-0.0 = 0.0` fails). `==` is IEEE numeric equality (`-0.0 == 0.0` succeeds, `nan == nan` fails); `!=`, `<`, `>`, `<=`, `>=` are numeric — a non-numeric operand throws.
- Arithmetic: `a + b` ≡ `@+(a, b)` ≡ splat-hoisted `+(out, a, b)` — the box form puts the output first: `+(sum, 1, 2)`. Any float operand promotes to float; int overflow throws; `/` always yields float (`1 / 2` is `0.5`, `6 / 2` is `3.0`; `0 / 0` is `nan`).
- No string `+`: concatenation is `string.concat(out, a, b)`.
- Unary `-` folds into numeric literals; over a non-literal it hoists `-(out, x)`.
- Operator-as-value: `+()` is the `+` entity as a value — `apply([sum, 2, 3], +())`.
- An operator followed (across separators) by `(` is always the box-head form — `x = 1` then `+(sum, 2, 3)` is two predicates, not one.
- **Splat** `@`: `foo(1, @bar(3, 4))` is exactly `bar(out, 3, 4)` then `foo(1, 2, out)` with a fresh var. Freely backtracking; a splat over a non-call fails the load. Whitespace never disambiguates — `@ (x)` is a box. When to splat is house style — see Splat idiom below.

## Clauses and patterns

- Anonymous literal: `[p1, p2]:: body end` — body is a predicate sequence (newline/comma separated). Named: `some.name(args):: body end`. Effects (`uuid.now`, `random`) bind through unification (ADR-0066): the drawn value lands on the binding root, so a head slot can be an effect's target directly (`uuid.now(s)` for a head param `s`) — the caller sees the value and store-side reads deref the clause slot's trail link. A slot that bottoms out unbound still fails the send or throws at the store's decode (assert never binds).
- Repeated free names co-refer: `same.pair(x, x)` is an equality constraint. `_` is fresh per occurrence.
- Anonymous literals **capture lexically** (a free name that resolves in the enclosing scope at lowering is captured); a name first occurring inside the clause is clause-local. Named definitions are global and capture nothing. Clause values are environment-free.
- Patterns are ordinary expressions — no separate pattern grammar. Structure matching is term nesting (box/list/map literals, arity must match); name matching is entity-id identity, never strings; literals are exact (`1` never matches `1.0`; strings byte-exact); box-pattern heads are idents — no head wildcards; map patterns match exact key sets with ground keys.
- **Attr-headed datom patterns** (ADR-0120): `db.datom(ui.morph.size(m, size(w, h)))` ≡ `db.datom(m, ui.morph.size(), size(w, h))` — entity-first, value-last, slot count 0–2 (`db.datom(width())` enumerates everything carrying the attr). The head must resolve to a recorded attr at load; head wildcards stay on `db.datom/3`. `db.query` pattern lists admit the same shape as members; the sugar never reaches storage.
- **The row read** (ADR-0123, as DB-resident clauses per ADR-0125): `db.pull(state, [ui.morph.value(s), demo.editor.caret(c)])` reads one entity's attrs as a struct — the members are attr-headed patterns with the entity slot elided, read as the conjoined `db.datom/1` calls in written order. The list is an ordinary value — computed lists admitted; members are 0–1 slot (a two-slot member matches no clause and fails the pull — the shared entity is the point); member heads ride `db.datom/3`'s fail-never reading, so an unknown or non-attr head yields zero solutions silently (loud validation deferred); absence of any member fails the whole predicate, so optional reads stay on `try` + `db.datom/1`; a multi-valued member is a generator, one solution per datom in index order; a variable entity unifies across the members. One position only — never a `db.query` member. House spelling: attr-headed when the attr is bound and the read is one fact; the pull when one entity's attrs cluster.
- **Pattern failure is failure** — zero solutions, consumed by control flow, never a throw.

## Control flow

- Predicates may have multiple solutions; backtracking; solutions are computed concurrently; collecting them joins the spawned tasks.
- `try B1 and B2 end` — conjunction (sequential in the prototype). `try B1 then B2 [else B3] end` — the soft cut: every try solution flows through then; else runs only on zero solutions; else-less try failure yields zero solutions. `try B1 then B2 (or B3 then B4)* [else B5] end` — the flat guard chain (ADR-0245), exactly right-nested `try B1 then B2 else try B3 then B4 else B5 end end`; one `end` closes the chain, `or` announces each fallback arm, `else` stays the terminal fallback. The parser desugars chains into nested `TryThenElse` nodes; the nested `else try` spelling remains legal input but the flat chain is canonical (the formatter flattens single-`TryThenElse` else branches into `or` arms). A bare `try B1 end` is a parse error; try blocks are predicate-position constructs only.
- The retired call heads `try_and`/`try_then_else` survive only as stored-clause serialization shapes — never call them.
- **Comprehensions** (expression position, pure desugaring): `[x for preds]` ≡ `@list.collect([x]:: preds end)`; map forms `{k => v for preds}` and bare `{x for preds}`. Every binding slot is exactly a clause-head parameter slot (full expressions allowed, e.g. `[n * n for range.to(n, 1, 3)]`). Free names capture lexically: `[x for list.member(x, ys)]` iterates an enclosing `ys`. A comprehension has exactly one solution.
- **Collection**: `list.collect(out, pred)` collects in input order (deterministic); `map.collect` likewise (maps are sorted, so order does not apply); `collect_while(result, final_state, init_state, pred)` collects in production order over a `[state0, item, state]` producer clause (state0 receives the accumulated state, item is appended, state carries), and stops via `collect.stop(final_state)` — an abortive escape, not failure; producer exhaustion also completes. `collect.take(result, final_state, init_state, n, pred)` takes the first n items and binds final_state to the rest (ADR-0046: producers are the stream story — no first-class stream value). Collection is the join and cancellation point.
- **`provide(handler_clause, [body...])` / `use(pred)`** — dynamic scope: control resumes at the use site. **`catch(handler_clause, [body...])` / `throw(value)`** — nonlocal exit: control resumes after the catch block. Receivers are consulted innermost-first; a matching head commits. A receiver head naming a **schema** matches family-wide with one slot unifying the whole value — `catch(db.error(err):: ... end, [...])` catches any standard error. A catch pattern's slots are the enclosing scope's own variables — number them per catch (`exp1`, `exp2`) when one clause catches several cases, or the first handler's bindings break the later head matches.
- Two signals only: `fail()` (zero solutions — ordinary control flow, use it for absence) and `throw` (abortive escape, for abnormal conditions). `ok()`/`fail()` also exist as values at three arities (boolean / option / result readings) for when failure must be a first-class value.

## Argument order (ADR-0006)

- **Output / primary subject first, inputs after**: `add(sum, a, b)` mirrors `sum = a + b`. Input-only predicates read subject-first: `range.through(5, 1, 10)` tests whether 5 is in range.
- Clause-valued arguments in **tail position**: `list.collect(list, predicate)`, `apply([args], predicate)`.
- Partial application applies to the left.
- Multi-mode clauses put the most-constructed value first: `box(constructed, foo(), [1, 2, 3])` builds, `box(foo(1, 2, 3), tag, list)` destructures.

## Splat idiom (ADR-0117)

- Default to splatting a bind-once-read-once output that only renames its value: `list.length(n, xs)` … `h = 8.0 + 14.0 * n` → `h = 8.0 + 14.0 * @list.length(xs)`. The test is the name: a name that only renames the value (`snap`, `nv1`, `vstr`) is plumbing — the splat reads as the dataflow it is.
- String/render chains collapse into their consumer's arguments: `string.concat(msg, "not found: ", @string.display(v))`.
- Assert values with the splat, not a named intermediate: `test.eq(3, @list.length(derived))` — `test.eq`'s slots are value slots, so the hoist is exact.
- Assert possibly-failing producers with the pattern in the output slot instead: `test.ok(bitmap.get(1, bmp, 2, 1))` — the pattern unifies the read against the expected value inside the wrapped predicate, so absence surfaces as the wrapper's report, not a silent clause failure.
- **Splat only output-first producers** — the fresh var lands in the head slot. Value-last / multi-mode predicates splat wrong: `@db.datom(m, a)` desugars to `db.datom(out, m, a)` with the fresh var in the entity slot; the engine throws, the read is silently lost, and the text looks plausible. Same for `box` in reading mode and every pattern-ordered producer.
- **Never splat inside `test.ok`/`test.fail`** — the wrappers take the wrapped call form; a splat hands them a non-clause value and demotes the assertion report to a silent clause failure.
- Keep the named binding when the name carries meaning (readability beats the census), when producer and read sit under different conditionality (a `try` branch guards the producer — the splat hoists it out of the branch that guards it), when two counts or measures are compared (`nh = nv`), for option-unwrap two-steps (the splat lifts the whole option value; the unwrap is a second step no syntax removes), and for clause-head slots and render-tree items.
- Multi-solution producers splat identically — the rewrite is freely backtracking, semantics-preserving by construction (ADR-0013).
- This is house style going forward: new corpus code arrives in the converted shapes; the kept classes are recorded exceptions, not debts.

## DB notation and glossary entries

A `.mnt` file is a sequence of top-level boxes, one per entity. The box head is the entity's `db.ident`; each item is an attr; parens make the attr a box. Every entry carries `db.doc`. Repeated attrs are separate occurrences, never packed into one:

```
some_entity(
    some_attr("first value")
    some_attr("second value")
)
```

Schema attrs:

- `db.schema(parent())` — the entity's instances are members of parent; `db.schema.extends(parent())` — transitive extension.
- `db.shape([t1, t2, ...])` — the positional type shape for box-valued entities; one `db.shape` per arity (carrying it is what makes the entity's instances box values).
- Primitives declare `db.schema(value())`; builtin predicates declare `db.schema(predicate.builtin())`; DB-resident (defining) predicates declare `db.schema(predicate())`.

A clause item inside an entity becomes the entity's `predicate()` attr — executable via DB dispatch (static builtins first, then session definitions, then DB-resident clauses). A `test()` attr is the entry's unit test, run by the glossary test runner; a test attr may carry a **description** (ADR-0072) — `test("a description"):: … end`, the paren items being the clause's params, and the one-ground-string-parameter shape rendering the string in place of the clause in the view and gate reports:

```
example.double(
    db.doc([
        text.para([
            "Working example of DB-resident code: ",
            text.code("example.double(doubled, original)"),
            " holds when doubled = original + original."
        ])
    ])
    [doubled, original]::
        doubled = original + original
    end

    test()::
        example.double(d, 21)
        test.eq(42, d)
    end
)
```

House style in `mnt/stdlib/*.mnt`: 4-space indentation for items; blank lines between attrs; `db.doc` in block form with one `text.para` per paragraph (first paragraph defines, later paragraphs add detail and links); cross-references linkified with the parentheses as separate string runs around the `text.link`:

```
",
    "(",
    text.link("adr/0013-splat-desugaring.md", ["ADR-0013"]),
    ")",
    "
```

### `db.doc` text blocks

- Block form (a list): `text.para([runs])` is the default paragraph block; `text.heading([runs])` starts a section (one level, flat sequence — no section tree); `text.items([[runs], [runs]])` is a bullet list — one inline-content list per item.
- Inline **runs** (inside the brackets): plain strings, `text.em([runs])` (stress), `text.strong([runs])` (weight above em), `text.code("verbatim")` — takes a string, not runs, so markup inside code is impossible — and `text.link(target)` / `text.link(target, [runs])`.
- `text.link` targets: a 0-item box names an entity — the label-less one-slot form (`text.link(int())`) is the entity mention, label synthesized from its `db.ident`; a string targets a doc in file-plus-section spelling — `text.link("stdlib.md § Lists", ["Lists in stdlib.md"])` or `text.link("adr/0027-bytes-literal.md", ["ADR-0027"])`.

## Testing and validation

- Assertions (DB-resident clauses in the glossary):
  - `test.ok(pred)` — succeeds iff the wrapped predicate has at least one solution.
  - `test.fail(pred)` — succeeds iff it has zero solutions (reports the count otherwise).
  - `test.eq(expected, received)` — unification.
  - Possibly-failing producers assert with the pattern in the output slot — `test.ok(bitmap.get(1, bmp, 2, 1))`, `test.ok(db.datom(m, attr, lit))`, `test.fail(db.datom(m, attr, _))` — never a splat (see Splat idiom).
- All three throw a `report` value on assertion failure; a throw **inside** the wrapped predicate propagates as-is — an error, not an assertion failure. The wrapped predicate may be a call form, an inline clause literal, or a variable carrying either.
- Runtime counterpart: `expect.eq` (see `docs/stdlib.md`). Input slots of stdlib predicates are strict — a wrong-type operand throws `db.error.type_mismatch`; absence, emptiness, and out-of-bounds **fail** (zero solutions), never throw.
- `cargo test` is the gate: `parses_db_notation_examples` and `parses_language_doc_examples` keep doc examples parsing; `glossary_test_attrs_pass` runs every glossary `test()` attr; terminology and open-question sync tests keep the docs coherent. Unknown idents in a `.mnt` file fail the load — define entities before referencing them.

## Common pitfalls

- `foo` is a variable; `foo()` is a box. `a-b` is subtraction — stropt for hyphenated names.
- `=>` only inside braces; a comma always ends an item; `a = b = c` is a parse error.
- `nan = nan` succeeds but `nan == nan` fails; `1` never matches `1.0` in a pattern.
- Map keys must be ground at insertion; box keys compare by entity id, not structure.
- No cut exists — the soft cut is `try/then/else` (or its flat `or` guard chain `try … then … or … then … else … end`); every try solution flows through then.
- An operator followed by `(` is the box-head form, even after a complete expression.
- A splat over a non-call fails the load; a bare `try B1 end` is a parse error.
- A splat's producer must bind through its head slot — `@db.datom(m, a)` puts the fresh var in the entity slot (value-last producer), throwing confusingly while the text looks plausible.
- Never splat inside `test.ok`/`test.fail` — a splat demotes the assertion report to a silent clause failure; use the pattern-in-output form.
- Comprehension binding slots are clause-local — a comprehension's `x` never co-refers with an outer `x` (but other free names capture lexically).
- `test.ok`/`test.fail` render the wrapped predicate into their failure report — a predicate failing unproducibly (a non-ground map payload) makes the report itself fail silently; pin those with a try/then/else over the goal instead.
