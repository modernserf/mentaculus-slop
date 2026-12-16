# #3a4195f91b4b — Read-then-retract-or-assert batch helper

- **Kind**: undecided
- **Status**: open
- **Origin**: Triage for the `undo` workstream; #ea277d449b20 residual; ADR-0009, ADR-0205
- **Depends on**: —
- **Blocks**: nothing; would remove repeated boilerplate in command batch clauses

## Question

ADR-0009 makes every `db.constraint.one` write carry the retract of the superseded value, verified at commit. Engine strictness is settled — always reject a missing or mismatched retract, never infer; no engine assisted mode. What remains is writer-side sugar: command batch clauses (`ui.screen.set_volume`, `song.seek`, `ui.view.param.set`, `ui.screen.move`, and the undo clause's own diff) hand-roll the same read/compare/branch to emit `[]` or the retract-carry pair. Is a pure batch-builder vocabulary warranted — a clause like `db.batch.set(out, entity, attr, value)` (or a general current-set-versus-desired-set diff helper) emitting op-tagged datoms with no-op suppression — and where does it live?

Forces:

- the undo computation (`db.tx.undo`) is a read-and-diff of the same family; its helper may be the first consumer and could seed or absorb this;
- a helper must be pure (reads the checkout, emits a batch list) so it composes inside `db.command.batch` clauses, and must handle card-one versus card-many (retract the one current value versus all current values) without guessing the writer's intent;
- an engine-side inference mode stays rejected (ADR-0009).

Reopen when the undo diff clause lands or a second command writer repeats the pattern enough to measure.
