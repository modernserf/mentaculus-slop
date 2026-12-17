# #45a7b437cf9d — Promote the morph close command to standard vocabulary

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0211
- **Depends on**: —
- **Blocks**: —

## Task

ADR-0211 standardized the close walk as the pure predicate `ui.morph.close_batch(batch, morph)` — retract every datom on the morph plus the screen selection when the morph was selected — and both `ui.picker.run` and the demo command `demo.morph.close` apply it. The command itself (`demo.morph.close`, `db.shape([ui.morph()])`) stays demo-level: promotion to a standard typed command (`ui.morph.close` or the chosen name) waits until a standard consumer or an audit/undo standardization earns it. When promoted, keep the demo command's shape/stamp contract or decide the migration, and have both apply `ui.morph.close_batch` so the walk remains one statement.
