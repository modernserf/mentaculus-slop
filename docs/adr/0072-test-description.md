# ADR-0072: The test description — the `test` attr's one-string-parameter shape as rendering metadata

- **Status**: Accepted
- **Date**: 2026-12-03

## Context

A `.mnt` test attr identifies itself only structurally: a failing test reports the entity name and the rendered clause (the harness's `TestOutcome`, the gate's assert message), and `test.view` renders the clause in canonical source form beside its verdict swatch. That is enough while the suite is small and degrades as it grows — a long clause renders as its own source text, and a reader must parse the body to recover the test's intent. [testing.md](../testing.md)'s open question ("Test identifiability") deferred the naming question; [ADR-0071](adr/0071-ui-test-runner.md)'s consequences explicitly left it deferred. It is now revisited: the demo gallery and the growing glossary make intent-carrying labels worth their own decision.

The fork: where does a description live, given the contracts already pinned?

1. **Attr instances carry no attrs.** `db.doc` is per entity; the unit of metadata below the entity does not exist. A sibling attr (`test.desc("…")`) would pair to its test attr only by EAVT datom order — fragile across edits, and two attrs to keep in sync.
2. **The paren items are the clause's params** (language.md § Glossary entry format; the loader's `compile_clause`). A description written into the attr's paren list therefore already compiles into the stored value: `test("two by three is six"):: … end` stores as `clause(["two by three is six"], …)` — the string is ground in the stored clause value, which is exactly what a static renderer needs.
3. **The parameter list is dead weight for `test` attrs.** The runner's contract ([ADR-0071](adr/0071-ui-test-runner.md)) rejects any parameterized stored clause as not runnable — there are no call arguments to unify. The slot costs nothing and has a settled meaning to override.
4. **The consumers already read the clause value.** `test.run`, the cargo harness, and `test.view.row_sections` each peel the clause box today (for the parameter check, the verdict, and the row text). Adding a description is a shape convention at that one seam — no new vocabulary, no new attr, no loader change.
5. **Only a ground string can render statically.** The variable spelling (`test(desc):: desc = "…" end`) binds the string at run time; the stored value carries a variable, so no view can display it without running. Descriptions must be data.

## Decision

**A `test` attr whose clause carries exactly one parameter, a ground string, is a described test — the parameter is the description, and it is rendering metadata, not verdict text.**

1. **The shape.** Zero parameters = unnamed (every existing test attr, unchanged). One ground string parameter = the description: `test("two by three is six"):: prod = 2 * 3 test.eq(prod, 6) end` reads as its own label. No loader change — the paren items stay clause params universally; the convention lives where the runner's contract already lives, and it is enforced by the same verdict machinery that enforces the zero-parameter shape today. Any other parameter shape (a variable, a non-string, two or more items) stays **not runnable as written**, under the same verdict with the message generalized: `test clause has N parameters (expected none, or one description string)`.

2. **The description is presentation, not the verdict.** `test.run`'s `fail(detail)` keeps the raw verdict reason (`test.eq: expected 3, received 4`), exactly as an unnamed test produces it — the description never prefixes or replaces the detail. Consumers render description and detail adjacently: the harness's `TestOutcome` carries `desc` alongside `clause`, the gate prints it, and `test.view`'s failing row shows the description in the first band and the detail in the second. This keeps `fail(detail)` composable, keeps the detail strings stable for named and unnamed tests alike, and keeps the pinned verdicts honest (the gallery specimen's detail string is unchanged by naming its test).

3. **The runners peel by shape.** `test.run` and the cargo harness run a described clause's body like a zero-parameter clause's — the parameter is not a call argument, it is the label — and share the peel (`stored_test_description`, beside the shared verdict logic ADR-0071 moved into the builtin's module). `test.view.row_sections` peels in-language: a row whose clause value is `clause([desc], _, _)` with `desc` a ground string renders the description string in the clause slot; anything else renders the clause in canonical source form as before. Failing rows keep the second band and the `string.display` detail.

4. **The demo gallery depicts it.** `demo.test.specimen`'s three tests carry descriptions (`"two by three is six"`, `"concatenation joins words"`, `"the deliberate fail"`), so the test gallery board shows described rows — passing and failing — from one fixture; the golden re-blesses and `glossary_test_attrs_pass` pins the descriptions verbatim beside the verdicts.

## Consequences

A test can say what it proves in one line at the attr head: the gate's failure line, the `test.view` row, and the gallery all show intent first and code on demand. The identifiability question resolves with no new vocabulary — the description is an ordinary string parameter of an ordinary clause value, transactional, diffed by the idempotent load like any stored value.

The costs: `test` is now a special reader of clause shapes (defensible — the runner already was), and a description can lie (it is unverified prose; the body remains the truth, and the row still clips). The variable spelling fails at run as not-runnable rather than at load — a load-time check would special-case the loader by attr name for one convention's error message; the runner's verdict is the one enforcement point that already exists. What this does not do: it is not test filtering or selection by description (a stored-query listing remains the future surface), and descriptions do not appear in `db.entity.view` or the compiled clause's other consumers — there the clause is code, and the description rides along as its parameter.

This amends [ADR-0071](adr/0071-ui-test-runner.md)'s "stays deferred" stance on test identifiability and resolves [testing.md](../testing.md)'s open question (question #65). Doc updates ride the landing: language.md's entry format, the `test` and `test.run` glossary entries, stdlib.md's runner contract, browser.md's `test.view` bullet, testing.md's resolved question.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
