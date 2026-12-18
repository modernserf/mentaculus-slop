# #0bff540a5ac4 — The static .mnt lint — diagnostics, rules, and suppression

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: [ADR-0235](../adr/0235-source-formatter.md) decision 9; resolved by [ADR-0238](../adr/0238-diagnostics-and-lint.md); the closed source-formatter item #e60d3e6e0c44 named this as the work that inherits the diagnostics surface
- **Depends on**: the formatter's trivia model and CLI surface (landed); no language or loader change
- **Blocks**: —

## Task

Implement ADR-0238 in three slices:

1. **The diagnostics model** — `src/diag.rs` (`Diagnostic { span, rule, severity, message }`); `validator.rs` refactored onto spans, same checks, locatable messages — the [#ef65b52d7bf8](ef65b52d7bf8-validator-depth.md) landing surface. Lowering gains the model as a side-channel in slice 3.
2. **Lint wave 1 + the CLI** — `src/lint.rs` (registry, directive interpretation), the syntactic rules `sort-order`, `refs-block`, `doc-bare-string`, `splat-in-test` (plus the meta-rule `unknown-rule`), `mentaculus lint [--deny <rule>|all]`, and `--deny all` wired into the build gates (the `bin/submit-workstream` gate row at merge integration). One-time corpus conformance pass if the gate finds drift.
3. **Wave 2 + LSP tier 2** — `singleton-var`, `unused-param`, `reserved-shadow` riding the lowerer's resolution walk as a side-channel; `publishDiagnostics` grows from parse-only to parse + lower + lint ([ADR-0099](../adr/0099-goto-definition.md)).

Dropped by decision: attr order entirely (schema grouping is signal); under-arity checks (unsound — partial application is idiomatic; the sound over-arity subset moved to #ef65b52d7bf8); fail-vs-throw, output-first argument order, and splat preference (deferred until slot roles are declarable or the checks prove quiet). No auto-fix: the formatter is the only writer of `.mnt` bytes.
