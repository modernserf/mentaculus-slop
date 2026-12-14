# #611137e47346 — Runtime fixtures: the table view and the route corpus

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/testing.md`; ADR-0170, ADR-0171
- **Depends on**: —
- **Blocks**: the fixture/demo boundary's completion

## Task

The runtime-fixtures split recorded two follow-ups: a fixture table view for the tear/drop-clause machinery (the remaining demo-tree walkthrough in that area), and migrating `src/render/mod.rs`'s route corpus off the demo tree so the driver suite is fixture-only. The demo boundary invariant (demo content is not a test fixture) is the target.
