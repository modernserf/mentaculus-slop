# Workstream: lint

Charter (seeded from triage in the primary workspace): **the diagnostics model and the static `.mnt` lint** — implement [ADR-0238](../adr/0238-diagnostics-and-lint.md): one spanned-diagnostic currency for validator, lint, lowering, and the language server; a warning pass over a registry of named rules; `// lint:allow` suppression scoped by forward attachment; `--deny all` in the build gates. Three slices — the **diagnostics model** (validator refactored onto spans, behavior-preserving), **wave 1** (syntactic rules, the CLI, gate adoption), and **wave 2 + LSP tier 2** (the binding-walk rules and the editor rider) — with a human review gate between wave 1 and wave 2: the rule set's actual noise on the corpus is the judgment call that should not default its way to the editor.

## Problem

The repository polices its `.mnt` sources through three ad-hoc channels, none a lint: the validator accumulates `Vec<String>` — findings no editor can locate and no gate can promote — the drift tests are documentation sync, and the language server ([ADR-0099](../adr/0099-goto-definition.md)) publishes parse diagnostics only. The formatter workstream landed the missing substrate (structured trivia, forward attachment, the `--check` gate pattern) and minted the companion item; [ADR-0238](../adr/0238-diagnostics-and-lint.md) decided the design and pruned the rule inventory on soundness. What remains is execution.

## Decisions already made at triage (do not relitigate)

ADR-0238 is the record; its decisions bind this workstream. The load-bearing ones:

- **One currency.** `Diagnostic { span, rule, severity, message }` in `src/diag.rs`; the validator and lint emit it; lowering gains it as a _side-channel_ off the existing resolution walk (lowering semantics untouched); the LSP consumes it; the formatter is deliberately not migrated (`format --check` is a layout-diff report, not a rule violation).
- **Named rules, forever.** Kebab-case identifiers registered as data in `lint.rs` (`sort-order`, `refs-block`, `doc-bare-string`, `splat-in-test`, `singleton-var`, `unused-param`, `reserved-shadow`, plus the meta-rule `unknown-rule`); names are frozen API because directives embed them.
- **Warnings by default, denied in the gates.** `mentaculus lint [--deny <rule>|all] [files…]`, defaulting to the stdlib corpus and demo; build gates and `bin/submit-workstream` run `--deny all` (the `bin/` edit is merge integration, never the workstream branch); no per-rule configuration file.
- **Suppression scoped by attachment.** `// lint:allow <rule>[,<rule>…]` is an ordinary comment; its forward attachment _is_ its scope (entry-level or attr-level); multiple directives union; no file-scope form until a real file needs one; directive placement is load-bearing by design.
- **The boundary.** Validator = wrong (Error, load-blocking); lint = unidiomatic (Warning, deniable); drift tests = documentation sync, untouched. The module split: `diag.rs` / `validator.rs` (the [#ef65b52d7bf8](../backlog/ef65b52d7bf8-validator-depth.md) growth path) / `lint.rs`.
- **The exclusions.** Attr order dropped entirely (schema grouping is signal); under-arity unsound (partial application is idiomatic; the sound over-arity subset moved to #ef65b52d7bf8); fail-vs-throw, output-first, and splat preference deferred until slot roles are declarable or checks prove quiet; no auto-fix — the formatter is the only writer of `.mnt` bytes.

**Non-goals (this workstream):** the deeper-validation machinery itself (#ef65b52d7bf8 — shape conformance, live schemas, over-arity; this workstream only unblocks its landing surface), any DB-resident or in-environment linting (the ADR-0235/0238 seam stays open), spelling normalization (#986c9d4ac6ca), auto-fixes, and per-rule configuration files.

## ADR questions

No new ADRs are planned — ADR-0238 decided the design. The reserved range exists for **amendments only**: if a rule proves noisy or unsound in practice on the corpus, record the amendment (narrow the rule, re-tier the severity, or retire it with reasons) from the range and re-run the gates; a silent divergence between the rules and ADR-0238 is a bug. New rules are _not_ amendments — a rule outside the ADR's inventory needs its own ADR wherever it lands.

## Phases

### Slice 1 — the diagnostics model

1. **`src/diag.rs`** — the `Diagnostic` type and severity enum.
2. **Validator refactor** — `src/validator.rs`'s checks emit spanned diagnostics; `Vec<String>` accumulation replaced; behavior-preserving: every existing check fires on the same inputs (the synthetic bad-entry fixtures already exercised by the validator's tests must produce the same set of checks, now located). `lint_glossary`/`lint_demo` render diagnostics; cargo-test output stays green.
3. **Gates** — `cargo fmt`/`build`/`test`; prettier.

Commit: `lint: the diagnostics model and validator spans`

### Slice 2 — wave 1, the CLI, and the gates

4. **`src/lint.rs`** — the registry, directive interpretation (`// lint:allow`, attachment scope via the formatter's trivia model), and the syntactic rules: `sort-order`, `refs-block`, `doc-bare-string`, `splat-in-test`, `unknown-rule`.
5. **The CLI** — the `lint` subcommand in `src/main.rs` (`[--deny <rule>|all]`, `--list`, files or the corpus default); diagnostics rendered with spans (`file:line:col`).
6. **Gate adoption + conformance** — the gates gain `mentaculus lint --deny all`; AGENTS.md's Build & Test list gains the row; any corpus drift the gate finds is fixed in the same slice (expected to be small — the corpus is curated — but the gate is what makes it true).
7. **STOP. Human review** — the rule set's findings on the whole corpus reviewed in place (noise level, message quality, directive ergonomics) before wave 2 ships diagnostics into the lowerer and the editor.

Commit: `lint: wave 1 — the static lint, the CLI, and the gates`

### Slice 3 — wave 2 and the LSP rider (post-approval)

8. **The binding-walk rules** — `singleton-var`, `unused-param`, `reserved-shadow` as a diagnostics side-channel off the lowerer's resolution walk (`src/interp/lower.rs`; `LowerError` untouched, lowering semantics untouched); wave-2 rules added to the gate once quiet on the corpus.
9. **LSP tier 2** — `src/bin/mentaculus-ls.rs`: `publishDiagnostics` grows from parse-only to parse + lower + lint, over the engine's own front end per ADR-0099 (the ls binary renders, never reimplements).
10. **Drain** — close #0bff540a5ac4 at merge; any amendment ADR from the reserved range lands with its DESIGN.md index row; the `bin/submit-workstream` gate row recorded in Shared-file sync below.

Commit: `lint: wave 2 and the LSP tier-2 diagnostics`

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus the slice-1 behavior-preservation evidence (the validator's existing tests pass unmodified in their check-set) and, from slice 2 on, `mentaculus lint --deny all` over the corpus green. Screenshot goldens: byte-identical throughout unless slice 2's conformance pass legitimately touches `mnt/` (rendering cannot change — the corpus edits are style-conformance only, and the formatter's value-equality gate still applies to any reformatting).

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows only if amendment ADRs land from the reserved range; #0bff540a5ac4 closed at merge.
- `AGENTS.md` — the Build & Test list gains the `mentaculus lint --deny all` row (slice 2).
- `bin/submit-workstream` — gains the lint gate beside `cargo fmt --check`, the formatter check, and prettier; **applied at merge integration in the primary workspace**, not on the workstream branch (`bin/` is shared and untouchable from workstreams).
- `src/diag.rs`, `src/lint.rs` (new); `src/validator.rs`, `src/main.rs`, `src/interp/lower.rs`, `src/bin/mentaculus-ls.rs` (modified); `mnt/` only if slice 2 finds conformance drift.
- `docs/backlog/#ef65b52d7bf8` — untouched by slices, but the diagnostics model is its landing surface; noted here so the merge doesn't surprise anyone.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- No hard merge-order dependency on other open workstreams; the same `mnt/` caveat as the formatter applies only if slice 2 finds drift.

Status: merged into main on 2026-12-18.
