# #fa727d658503 — Stdlib derived-vocabulary migration into glossary clauses

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0033, ADR-0025, ADR-0047
- **Depends on**: —
- **Blocks**: #c820602c9404, #451b93c51f44

## Task

Migrate a meaningful stdlib slice into glossary clauses — the dogfood milestone for the landed dispatch path. Acceptance is a meaningful slice plus the remaining Tier-M candidates (`range/2` over `range.min`/`range.max` projections) off builtins. Hot vocabulary stays native regardless (the Tier-K audit, ADR-0025). This boundary also sanctions relocating the glossary to `stdlib/` with a family-per-file split (ADR-0047).
