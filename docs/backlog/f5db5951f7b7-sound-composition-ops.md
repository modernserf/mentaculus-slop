# #f5db5951f7b7 — Sound composition vocabulary

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/stdlib.md`; ADR-0173, ADR-0028
- **Depends on**: the first composing consumer
- **Blocks**: sound editing and mixing above the sample

## Task

The sound family is deliberately sample-level. Deferred with the first composing consumer: `slice`, `concat`, `mix`, and `gain` (arity pressure), plus sample get/set and codec support. `bytes.repeat` stays deferred too — the bitmap fill builtin needs it not. Transport and sequencing are #17407c76748d; composition is the value's own next layer. The sound view's zoom/column param and the pressed-state depiction are separate small follow-ups (#9fa660eba64e covers display state).
