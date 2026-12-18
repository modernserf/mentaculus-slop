# #0bff540a5ac4 — The goimports-style .mnt lint companion

- **Kind**: undecided
- **Status**: open
- **Origin**: [ADR-0235](../adr/0235-source-formatter.md) decision 9; the formatter workstream's non-goals; the closed source-formatter item #e60d3e6e0c44 named this as the work that inherits the diagnostics surface
- **Depends on**: the formatter's diagnostics/CLI surface (landed); no language or loader change
- **Blocks**: —

## Question

The formatter separates and lays out `.mnt` source; it deliberately never reorders or rewrites. What should the companion lint pass check, and how should it report fixes?

The surface named at triage: entry sorting by ident (the stdlib files' header says entries are sorted), the data-before-clause attr order, splat idiom (`@head(...)` versus the box form), and fail-vs-throw checks (use `fail()` where failure is meant, `throw` for the standard error cases). Likely forces: the checks must share the formatter's lexer/AST/trivia and never duplicate parser logic; `--check` diagnostics should be stable and actionable; fixes that reorder entries must preserve comments attached to those entries; the lint must not silently normalize spelling (that is a separate opt-in pass, #986c9d4ac6ca); and any in-language or editor-facing lint surface is downstream of this CLI pass. The lean is a separate CLI subcommand/binary over the same formatter module, with each check independently selectable and no auto-fix in the first slice beyond entry/attr reordering.
