# #986c9d4ac6ca — The opt-in .mnt spelling normalizer

- **Kind**: undecided
- **Status**: open
- **Origin**: [ADR-0235](../adr/0235-source-formatter.md) decision 9; the formatter workstream's non-goals
- **Depends on**: the formatter (landed) and a decision on which spellings are canonical
- **Blocks**: —

## Question

ADR-0235's formatter preserves source spelling: infix sugar versus box form (`a + b` versus `+(sum, a, b)`), numeric `_` separators, bytes literal case/separators, and stropping all stay as written. Should there be a separate opt-in pass that canonicalizes any of them, or is each spelling meaningful enough to leave alone?

Forces: the round-trip printer already has canonical spellings (ADR-0030(7), ADR-0026(10), ADR-0027), so a normalizer could reuse them, but doing so by default would rewrite comments-adjacent source syntax and could erase the box-vs-infix distinction authors sometimes use to show an operator as data; any pass must be opt-in and idempotent, run after the formatter's layout, and never edit comment contents or reorder. The lean, if a consumer appears, is a separate normalizer flag/pass with the syntax classes opted in individually — not a formatter extension.
