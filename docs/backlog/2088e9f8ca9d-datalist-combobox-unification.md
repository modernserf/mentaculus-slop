# #2088e9f8ca9d — Datalist/combobox unification for the attr picker

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0285; `docs/workstreams/editable-entity-table.md`
- **Depends on**: —
- **Blocks**: —

## Question

Phase 1 renders attr cells as selects opening the standard `ui.picker` over a roster query, and value cells as typed inputs. The triage noted a future unification onto a datalist/combobox morph: an input plus a suggestion list filtered by the input, with values narrowed by the attr's type. Should attr selection grow an editable filtered combo instead of the standalone picker, how would its suggestion roster relate to `demo.db.entity.table.attr.list`, and how would type-narrowing interact with Commit-time `type.check` and the write-path enforcement ([ADR-0295](../adr/0295-declared-attr-type-enforcement.md), landed)? Deferred until the phase-1 table review and a second combo consumer make the contract worth deciding.
