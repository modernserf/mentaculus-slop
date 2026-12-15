# #0121594caf87 — Collision-aware label display and generic label editing

- **Kind**: decided, dormant
- **Status**: reopen when a list surface needs to disambiguate colliding labels or a surface needs to edit a non-command entity's label
- **Origin**: ADR-0189 (`db.label`)
- **Depends on**: —
- **Blocks**: —

## Question

ADR-0189 lands `db.label`, the display walk `db.label_of`, the code-facing `db.ident_of`, and the opt-in `db.qualified_label` (`"<label> - <ident>"`), but deliberately stops short of two follow-ons. **Collision-aware display**: no surface appends the ident automatically when a list's labels collide; the qualified helper is explicit and test-only until a real list needs it. **Generic label editing**: the `db.command` editor writes `db.label` on command morphs, but there is no generic label field for arbitrary labeled entities and no new edit command. Reopen either when a concrete surface needs collision-aware rows or a general label editor; the qualified helper is already the building block for the former.
