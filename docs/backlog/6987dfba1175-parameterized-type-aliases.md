# #6987dfba1175 — Parameterized type aliases

- **Kind**: decided, dormant
- **Status**: reopen when a parameterized alias has a concrete consumer
- **Origin**: `docs/database.md` § Types; ADR-0298
- **Depends on**: —
- **Blocks**: —

## Question

ADR-0298 makes aliases non-parameterized: `name()` resolves transparently to one fixed target expression, and alias refs with arguments are malformed. Parameterized aliases (a type constructor with parameters, resolved per use like a parameterized schema's `db.shape`) were deliberately deferred rather than designed against a hypothetical use. Reopen when a repeated compound expression needs a parameter (for example `list.of(t)` where `t` varies at each use and no schema ref expresses it), and then record the resolution, argument-binding, cycle, and validator decisions in an ADR plus an amendment to ADR-0298.
