# #b1aec23e5e85 — The splat-slot and splat-idiom lint rules

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: [ADR-0243](../adr/0243-splat-lint-rules.md), claiming the tooling invitation of [ADR-0117](../adr/0117-splat-and-pattern-output-idioms.md)'s consequences; deferred from [ADR-0238](../adr/0238-diagnostics-and-lint.md)'s inventory pending the wave-2 binding walk
- **Depends on**: the landed lint (registry, directives, binding-walk side-channel)
- **Blocks**: —

## Task

Implement ADR-0243 in `src/lint.rs`: **`splat-slot`** — a splat whose producer head is not a known output-first head (a deny-list registry of multi-mode builtins kept beside the builtin head tables; user clauses pass by default); **`splat-idiom`** — the census as a checker over the binding walk (bind once by a call output, read exactly once more, argument/operand/element position, shared conditionality, no comparison pairs, no option unwraps, head-param and tree-item exemptions). Both deny-all in the gates. The corpus conforms once: census-shaped sites convert, the readability keep-class takes `// lint:allow splat-idiom` directives, `mentaculus lint --deny all` green.
