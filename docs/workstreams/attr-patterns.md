# Workstream: attr-patterns

Charter (seeded from triage in the primary workspace): implement [ADR-0120](../adr/0120-attr-headed-datom-patterns.md) in the engine — the attr-headed datom pattern `db.datom(p)` lowering to the identical `db.datom/3` call, and the same shape admitted as `db.query` pattern-list members — then pin it with executable tests and migrate the densest read sites. ADR-0120 itself is in the seed commit; this workstream makes it true in code.

## Problem

Database reads spell the attribute positionally: `db.datom(morph, ui.morph.size(), size(w, h))` — a 0-item entity-ref box wedged into the middle of the call, at every read site. The glossary's executable clauses (render clauses, handlers, tests) are dominated by these calls, and nearly every one binds the attr; the interesting variation is in the entity and value slots. The entry notation is attr-headed, writes are attr-headed, and the Datalog fact form is `attr(entity, value)` — reads alone drop back to raw EAV order. ADR-0120 decided the fix: an attr-headed form lowering at compile time to the identical three-arg call, admitted at exactly two positions (the `db.datom/1` argument and the `db.query` pattern list), with the head-wildcard shapes staying on `db.datom/3` and writes staying explicit.

## Decisions already made at triage (do not relitigate — ADR-0120, in the seed)

- **Desugaring rule**: `db.datom(p)` with `p` attr-headed reads entity-first, value-last; slot count 0–2 (absent value slot = free value; absent entity slot = free entity, the AEVT enumeration shape). `db.datom(ui.morph.size(m, size(w, h)))` ≡ `db.datom(m, ui.morph.size(), size(w, h))`.
- **Two positions only**: the `db.datom/1` argument and `db.query` pattern-list members. No general predicate-position sugar (rejected on the ambiguity tax — dispatch precedence, dual-role entities, typo-becomes-empty-query, lost purity marker). The extension path stays open but the burden of proof sits with it.
- **Strict heads**: unknown, non-attr, or variable heads never read as attr patterns; the head-wildcard shapes (`(e,·,v)` and friends) stay on `db.datom/3`.
- **No list form, no out slot on `db.datom/1`** — conjunction is successive predicates (ordered) or a `db.query` unit (planner-permutable). One pattern per call.
- **Storage discipline**: the sugar never reaches storage — clause values and `db.tx.command` stamps carry only canonical `db.datom/3` calls and `[e, a, v]` / `[op, e, a, v]` lists (the splat/comprehension desugaring discipline).
- **Filter disambiguation is static** — a head resolving to a recorded attr is a datom pattern, a pointwise-builtin head a filter; attr resolution wins in the (theoretical) collision.
- **Writes stay explicit** — `db.transact` triples and typed-command batches do not admit the attr-headed shape.
- **Argument order** is entity-first, value-last — the stated ADR-0006 exception; not re-litigated per feature.
- **Migration is optional and unforced** — the two spellings are permanently legal; migrate only where the reading genuinely improves.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Head-validation mechanism**: ADR-0120 pins load-error semantics ("must resolve to a recorded attr entity at lowering"), but `Idents` derives v5 ids for _unrecorded_ names (resolution ≠ recordedness) and `lower()` takes no machine/view — so the mechanism is a real fork: threading an attr set (from the glossary loader's declared-attr closure, and the live view at REPL define time) into lowering, versus runtime head validation at dispatch (the `db_query` pattern-validation precedent — ADR-0041's "wrong heads and arities throw"). Either is conformant if errors are loud at load/define; pick one, and if runtime validation wins, amend ADR-0120's wording in the reserved range (the decision, not the lean, changes).
- **`db.query` member validation timing**: whether attr-headed pattern-list members validate at the same seam as `db.datom/1` (they should — one mechanism, two positions) or ride the existing unit-entry validation; record the choice with the mechanism decision.

## Slices

1. **Engine lowering** — `src/interp/lower.rs`: the attr-headed reading for `db.datom/1` goal calls and `db.query` pattern-list members, lowering to the identical three-arg predicate terms (the runtime sees only `db.datom/3` — builtin-table arity dispatch unchanged); the head-validation mechanism decided per the ADR question above; `src/interp/builtins.rs` unit tests pinning all the equivalences (0-, 1-, and 2-slot forms, `_` in either slot, box-valued matches in the value slot, the head-wildcard shapes still `db.datom/3`-only) and the error cases (unknown/non-attr/variable heads — loud, per ADR-0120).
2. **Glossary executable pin + migration pass** — a `test()` attr on the `db.datom` entry exercising the attr-headed form and an attr-headed `db.query` pattern list (the glossary test runner is the gate); then the judgment migration: `db.datom(morph, ui.morph.size(), size(w, h))`-shaped call sites in `docs/glossary.mnt` and `docs/demo.mnt` where the attr is bound become `db.datom(ui.morph.size(morph, size(w, h)))` — mechanical, high-density sites only; head-wildcard shapes, `db.datom(tx, db.tx.command(), batch)`-style id-punning reads, and anything subtle stay put. Drift tests and glossary `test()` attrs pass unchanged in meaning.
3. **Docs close-out** — ADR(s) for the mechanism decision (reserved range); cross-reference pass so the `db.datom`, `db.query`, `db.transact`, and `db.command.batch` entries agree on which shapes appear where (seed already updated `db.datom`, `db.query`, database.md, and the cheat-sheet — this slice is coherence, not new prose); DESIGN.md ADR index lines for any new ADRs are merge-time shared-file sync, not workstream edits.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index lines for any ADRs landed from the reserved range.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.
