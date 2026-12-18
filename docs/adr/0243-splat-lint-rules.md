# ADR-0243: The splat lint rules — `splat-slot` and `splat-idiom`

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

[ADR-0117](adr/0117-splat-and-pattern-output-idioms.md) adopted the splat by class with a mechanical census as the shortlist — roughly 240 sites converted across the corpus — and recorded the boundary rules: a splat's producer must bind through its head slot (output-first per [ADR-0006](adr/0006-argument-order.md)), and a splat never sits inside `test.ok`/`test.fail`. Its consequences invite tooling outright: "a lint or a deeper validator can check both syntactically." Half of that invitation is claimed: `splat-in-test` landed in the lint's wave 1 ([ADR-0238](adr/0238-diagnostics-and-lint.md)), and wave 2's binding walk landed the machinery the rest needs. The two surfaces still unchecked:

- **The hazard.** A splat on a producer that does not bind through its head slot desugars with the fresh variable in the wrong position: `test.eq(@db.datom(m, a), x)` lifts to `db.datom(out, m, a)` with `out` in the _entity_ slot — plausible text, a runtime throw, a silently lost read. The census's guards encoded this check ad hoc; it has never been a rule.
- **The preference.** The census's signature — a name bound once by a call output and read exactly once more, splat-able into the read — is how new corpus code is _supposed_ to arrive ("new corpus code should simply arrive in the converted shapes"), but nothing enforces that sentence; only a census rerun would find the drift.

[ADR-0238](adr/0238-diagnostics-and-lint.md) deferred the preference half pending proof of quiet, and its charter's rule stands: a rule outside the inventory needs its own ADR. This is that ADR.

Forces bearing on the decision:

- **The keep-classes are documented.** [ADR-0117](adr/0117-splat-and-pattern-output-idioms.md) kept, deliberately: names kept for the doc's readability (`c1`…`c4`, `texts1`, `subject`), binds and reads at different conditionality, equality/comparison between two named measures, option-unwrap two-steps, clause-head parameters, and tree-item positions. All but the readability class are encodable as checker guards — the census encoded them.
- **The gating is one sentence.** Registry rules are deny-all in the gates ([ADR-0238](adr/0238-diagnostics-and-lint.md) decision 3); an advisory tier outside `--deny all` would need configuration the model deliberately has no place for.
- **Output-first is convention, not declaration.** User clauses are output-first by [ADR-0006](adr/0006-argument-order.md); the builtin exceptions (`db.datom`'s value-last pattern order, `box`'s reading mode) are documented — a small, known deny-list, not an open inference problem.

## Decision

**Two rules join the registry, both deny-all: `splat-slot`, the hazard — a splat whose producer does not bind through its head slot; and `splat-idiom`, the preference — the census as a checker. The readability keep-class, the one thing the checker cannot encode, becomes `// lint:allow splat-idiom` directives at the kept sites, turning ADR-0117's recorded-not-owed list into machine-checked annotations.**

1. **`splat-slot`** — warning, deny-all tier. A splat-hoisted call whose producer head is not a known output-first head. Builtins resolve through a registry: the builtin set is output-first by [ADR-0006](adr/0006-argument-order.md) convention except the documented exceptions, so the registry is a _deny-list_ of multi-mode and pattern-ordered heads (`db.datom`, `box` in its reading mode, and additions as they arise), kept in data beside the builtin head tables so the two edit together. User-defined clauses pass by default — output-first is their convention; a clause head that violates it is a definition-site problem, a different check, not this one. Fires on hazards only; expected to be quiet.

2. **`splat-idiom`** — warning, deny-all tier. The census as a checker, riding the wave-2 binding walk: flag `v = head(…)` where `v` is read exactly once more in the same clause body, the read sits in argument/operand/element position, the producer is output-first (`splat-slot`-clean), both statements share conditionality depth (no hoisting a producer out of the branch that guards it), and the pair is not a comparison or equality between two such bindings nor an option-unwrap two-step. Clause-head parameter slots and tree-item positions are exempt. These are [ADR-0117](adr/0117-splat-and-pattern-output-idioms.md)'s own guards, restated as rule semantics.

3. **The readability keep-class becomes directives.** The one keep-class no guard can see — a name kept because it reads better than the splat would — is handled by `// lint:allow splat-idiom` at each kept site, a one-time pass across the corpus. The alternative, shipping the rule advisory outside `--deny all`, was rejected: it breaks the one-sentence gating of [ADR-0238](adr/0238-diagnostics-and-lint.md) decision 3, and an advisory rule is a rule nobody tunes. With directives, the exceptions are explicit, greppable, and survive every future census-style review; a future reader adding a readability-named intermediate reaches for the directive the way a Rust programmer reaches for `#[allow]`.

4. **Registration and the corpus.** Both rules register in `lint.rs` and join the gates' `--deny all`. The corpus conforms once: sites the census would still convert are converted (expected small — the corpus was converted at [ADR-0117](adr/0117-splat-and-pattern-output-idioms.md) and new code has arrived in converted shapes), and the kept sites take their directives. `mentaculus lint --deny all` green thereafter.

## Consequences

**Easier:** the hazard class dies at review time instead of runtime — `@db.datom(…)`-shaped mistakes become warnings with spans instead of plausible text and a thrown engine error; the census becomes a rule, so "new corpus code arrives in converted shapes" is enforced rather than hoped; and the keep-list is executable, so a future conversion pass re-finds only what the corpus deliberately kept, by reading directives instead of re-running a script.

**Costs accepted:** directive density at the kept sites — roughly a one-time few dozen annotations, each one a sentence of documentation about intent; the output-first deny-list is curated state that must track builtin additions (a new multi-mode builtin without a registry row yields false `splat-slot` warnings — the registry's placement beside the builtin tables is the mitigation); and the preference rule's guard edges are judgment calls at the boundary, where the directive is the designed escape hatch.

The vocabulary ledger: no language vocabulary and no lowering change — the rules read the AST, the binding walk's side-channel diagnostics, and the builtin registry; the splat's desugaring semantics are untouched. Backlog: the item minted alongside this ADR closes at the workstream's merge.
