# ADR-0066: Effect binding derefs — store-side reads resolve trail chains

- **Status**: Accepted
- **Date**: 2026-12-02

## Context

The `test.screen` fixture (ADR-0064's interaction-test vocabulary) hit a sharp edge: a send inside a stored-clause body targeting a **head slot** — `uuid.now(screen)` — appeared not to bind. A later goal in the same body reading `screen` saw an unbound variable, and a `db.transact` whose triples embedded the slot threw `db.error.type_mismatch("[entity, attr, value]", "var")`. The workaround — mint onto a fresh body variable, alias the head slot at the end (`uuid.now(fresh_screen) … screen = fresh_screen`) — worked, and the sharp edge was documented as "effects bind body vars, never head-aliased slots" in [language.md](../language.md) and the `mentaculus-code` cheat-sheet.

The diagnosis was wrong; the reproduction (pinned in `src/interp/machine.rs`) shows the mechanics:

1. The send **does bind**. The native handlers deref the payload var to its chain root and unify there — correct unification mechanics ([ADR-0011](0011-effects-and-cancellation.md)'s model, the same discipline as every `=`). When a stored clause dispatches, head-slot unification with the caller's arguments leaves the clause's slot a trail link pointing at the caller's variable; the drawn value lands on that root, so **the caller sees the binding** — the caller-side read was never broken.
2. The clause's own slot carries a trail _link_ (its subst entry points at another var). `materialize` resolves one subst hop, so an argument materialized through that slot arrives as an **intermediate varref carrier** — the chain root's variable, not the bound value.
3. Consumers that read materialized arguments **without derefing** then misreport the slot as unbound. Three did: `decode_write_triples` read the entity/attr slots raw (`db.transact`/`db.retract`'s decode gate — the very gate whose documented job is to reject genuinely unbound slots), `decode_op_batch` read its entity/attr slots raw while its op slot deref'd (the two decoders were inconsistent), and `log`'s display-style render printed the payload's variable _name_ instead of its value. Everything that derefs — `db.datom`'s slot classification, `test.eq`, plain unification — already resolved chains correctly.

The alias workaround worked by accident of the same mechanics: it unified a _bound_ variable with the root, collapsing the chain, so the store's raw reads never saw an intermediate link.

## Decision

Consumers deref; the materializer and the unifier stay untouched:

1. **The store's decode gates deref before the shape checks.** `decode_write_triples` and `decode_op_batch` run `deref_value` over the entity and attr slots before the ref checks. A slot that derefs to a ref is taken — through any number of trail links; a slot that bottoms out unbound still rejects, so the gate keeps its documented contract ("assert never binds" — the varref-as-data carve-out for parsed code, [ADR-0063](0063-string-parse.md) decision 5's scoped/live id-space discriminator, is unchanged).
2. **`log`'s render derefs the payload** — the display-style render owes the value, not the variable's name.
3. **The standing consumer pattern is `classify_slot`'s**: `deref_value(&subst, &materialize(&subst, term))` — materialize hands back whatever the subst holds, the deref chases the chain. New builtins that decode values from materialized arguments follow it.
4. **Effects may target head slots directly.** `test.screen` mints onto its head slots (`uuid.now(screen)`, `uuid.now(board)`) and transacts them straight; the fresh-body-var aliasing retires from the fixture, and the "effects bind body vars, never head-aliased slots" wording retires from [language.md](../language.md) and the cheat-sheet in favor of the binding-through-unification contract.

## Consequences

**Easier**: the fixture idiom reads the way the language always claimed to work — mint on the slot you mean, store through it, read it back; the glossary's interaction tests lose their aliasing preamble; `log` inside stored clauses shows values. The `test.screen` workaround's documentation debt (language.md, cheat-sheet, the fixture's own `db.doc`) is paid down to a single contract sentence with the ADR as the record.

**Harder**: none mechanical — the deref is the gate's own documented intent, and [ADR-0059](0059-typed-commands.md)'s op-batch decoder now agrees with `decode_write_triples` instead of diverging. The residual risk is the one the reproduction surfaced: **raw reads of materialized values are a footgun class**, and other consumers may lurk that only misbehave on chain-bound slots no current program produces. The pinned regression (`effect_binding_reaches_the_store_through_a_trail_chain`, `log_renders_the_chain_bound_value`, `decode_gates_deref_chain_bound_slots`) covers the store gate for both decoders, the unbound-chain rejection, and the render; new value-decoding builtins take the `classify_slot` pattern as review guidance rather than an enforced invariant.

**Follow-up**: none blocking. If a second raw-read consumer surfaces, the escalation is an invariant (a lint or a deref-by-construction type on decoded slots) — decided then, on evidence.
