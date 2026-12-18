# Workstream: splat-lint

Charter (seeded from triage in the primary workspace): **the splat lint rules** — implement [ADR-0243](../adr/0243-splat-lint-rules.md): `splat-slot` (the hazard — a splat on a producer that does not bind through its head slot) and `splat-idiom` (the preference — ADR-0117's census as a checker), both deny-all in the gates, with the one-time corpus conformance that turns the readability keep-class into directives. One slice.

## Problem

[ADR-0117](../adr/0117-splat-and-pattern-output-idioms.md) converted ~240 corpus sites to the splat idioms, recorded the boundary rules, and invited tooling to check "both syntactically." Half the invitation landed: `splat-in-test` came across in the lint's wave 1. The other half is still open — the hazard (`@db.datom(m, a)` desugars with the fresh variable in the entity slot: plausible text, runtime throw) has never been a rule, and the census's preference signature exists only as a rerunnable script, so nothing enforces ADR-0117's closing sentence that new corpus code arrives in the converted shapes. Wave 2's binding walk landed the machinery; [ADR-0243](../adr/0243-splat-lint-rules.md) decided the rules.

## Decisions already made at triage (do not relitigate)

ADR-0243 is the record. The load-bearing ones:

- **Two rules, not one.** `splat-slot` is the hazard check (quiet by construction — it fires only on wrong-slot producers); `splat-idiom` is the census as a checker, with ADR-0117's own guards as rule semantics (bind-once/read-once, argument/operand/element position, shared conditionality depth, no comparison pairs, no option unwraps, head-param and tree-item exemptions).
- **The output-first registry is a deny-list.** Builtins are output-first by ADR-0006 convention except the documented multi-mode heads (`db.datom`, `box` reading mode, additions as they arise); the registry lives in data beside the builtin head tables so the two edit together. User clauses pass by default.
- **Directives over advisory.** The readability keep-class — the one guard no checker can encode — takes `// lint:allow splat-idiom` at each kept site; no advisory tier outside `--deny all` (ADR-0238's gating has no configuration surface and should not grow one).
- **Both rules deny-all from the start.** The corpus conforms once: census-shaped sites convert, kept sites annotate, the gates go green and stay green.

**Non-goals (this workstream):** changing splat desugaring semantics or lowering (the rules are side-channel readers), a definition-site output-first check for user clauses (a different, future rule), census tooling as a shipped script (the rule subsumes it), and any formatter interaction beyond preserving directives (comments are already opaque blobs).

## ADR questions

None — ADR-0243 decided the design at triage. If a guard proves unsound or noisy in practice, stop and amend by ADR before tuning the rule; new splat-adjacent rules are not amendments.

## Phases

### Slice 1 — the rules and the corpus

1. **`splat-slot`** — the deny-list registry beside the builtin head tables; the rule off the existing splat collector plus head resolution; fixtures: the `@db.datom`-shaped hazard, the `box` reading mode, user-clause producers (pass), directive suppression.
2. **`splat-idiom`** — the census guards over the wave-2 binding walk; fixtures: the signature conversion, every keep-class (comparison pair, option unwrap, conditionality mismatch, head param, tree item), the readability-directive path.
3. **Corpus conformance** — convert census-shaped sites (expected small), directives at the kept sites; `mentaculus lint --deny all` green; `cargo test` green; `format --check` green (directives are comments — the formatter preserves them verbatim; idempotence with directives present is part of the fixture set).
4. **Gates + sync** — `cargo fmt`/`build`/`test`; prettier; #b1aec23e5e85 closes at merge.

Commit: `splat-lint: the splat-slot and splat-idiom rules`

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `mentaculus lint --deny all` over the corpus, `mentaculus format --check` over the corpus (directive preservation), and screenshot goldens byte-identical (the conformance edits are semantics-preserving idiom rewrites and comments — but verify: a conversion changes a clause body, so the corpus gates must all attest).

## Shared-file sync (at merge)

- `docs/DESIGN.md` — nothing beyond the triage edits (ADR-0243 indexed, item minted); #b1aec23e5e85 closes at merge.
- `src/lint.rs` (registry + rules + fixtures), the builtin-head table's registry rider, `mnt/` conformance edits.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- Merge-order note: the corpus edits here are clause-body rewrites; they rebase cleanly against the hug workstream's layout-only churn (different hunks), but if both are in flight, land hug first and re-run this slice's gates on the rebased result.

Status: merged into main on 2026-12-19.
