# #9a46bfeacfcd — Enforce declared `db.attr.type` on writes

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0003, ADR-0131
- **Depends on**: —
- **Blocks**: typed attrs that actually reject bad writes

## Task

`db.attr.type` is declared throughout the glossary but not enforced by the write path. Add the deferred attr-type enforcement pass. The type-position ruling stays as recorded (point/size and `bitmap.size` ride the doc-only status; the validator's type-capable closure does not police expression heads), and value conformity rides `type.check`. The static analysis relation (#369147761c97) is a separate question.
