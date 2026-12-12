---
name: mentaculus-code
description: Write and edit Mentaculus language code correctly. Use when writing or editing any .mnt file (DB notation), docs/glossary.mnt entries, Mentaculus code examples in docs/ or ADRs, or anything involving the language syntax — boxes, clauses, predicates, comprehensions, try blocks, maps, operators.
---

# Writing Mentaculus code

Mentaculus is a Prolog-inspired language: immutable values, unification, predicates with backtracking, and code-as-data. All code is written in DB notation (`.mnt` files) — a program file is a sequence of glossary-style entity boxes; `docs/glossary.mnt` is the exemplar.

## Workflow

1. **Read `references/syntax-cheatsheet.md` before writing any `.mnt` or code example.** It distills the syntax and the glossary's house style. The authoritative sources are `docs/language.md` (language + DB notation + entry format), `docs/database.md` (types, entities, transactions), and `docs/stdlib.md` (the standard-library vocabulary) — consult them when the cheat-sheet's summary is not enough. If the cheat-sheet and the docs disagree, the docs win.
2. **Never invent vocabulary.** Before using or defining a predicate, entity, or error case, grep `docs/glossary.mnt` for it (and `docs/stdlib.md` for the stdlib families). Idents in `.mnt` files must resolve to defined entities — an unknown ident fails the load (`undefined ident`). If you need a new entity, define it following the entry format and give it a `db.doc`.
3. **Mirror the existing entries.** New glossary entries follow `docs/language.md` § Glossary entry format and the house style of `docs/glossary.mnt`: `db.doc` in block form (`text.para` per paragraph, cross-references as `text.link` runs), 4-space indentation, blank lines between attrs, a `test()` attr when the entry is executable.
4. **Validate with `cargo test` after every edit to `.mnt` or doc examples.** The drift tests police this repo: `parses_db_notation_examples` (DB-notation examples in the docs must parse), `parses_language_doc_examples` (language.md code examples must parse), `glossary_test_attrs_pass` (every `test()` attr in `docs/glossary.mnt` runs and passes), plus terminology/question-number sync tests. `cargo +nightly fmt` and `npx prettier --check "**/*.md"` apply to Rust and Markdown respectively; `.mnt` files are not auto-formatted — match the file's existing style by hand.

## Conventions that trip up newcomers

- **Argument order is output/subject first, inputs after** (`add(sum, a, b)` mirrors `sum = a + b`); clause-valued arguments go in tail position (ADR-0006).
- **Prefer the splat for bind-once-read-once outputs** — `test.eq(3, @list.length(derived))` — but only output-first producers, and never inside `test.ok`/`test.fail` (ADR-0117).
- **Fail vs throw**: absence and ordinary non-match are failure (zero solutions, consumed by control flow — never a throw); throws are for abnormal conditions and propagate as cancellation.
- **`=` is unification** (exact value equality), `==` is IEEE numeric equality; comparisons are mutually non-associative — `a = b = c` is a parse error.
- **Parens make the box**: `foo` is a variable, `foo()` is a box. `a-b` lexes as subtraction — stropping (backticks) reaches names outside the bare charset.
- **Keys are ground at insertion** in maps/sets; `=>` pairs exist only inside braces.
- Values never mutate; all state change goes through the database.
