# #b01d8d281334 — Bytes hex and base64 codecs as glossary clauses

- **Kind**: undecided
- **Status**: open
- **Origin**: docs/stdlib.md § Bytes; ADR-0028; triage 2026-12-15
- **Depends on**: derived-vocab workstream (bytes construction and bitwise enabler primitives)
- **Blocks**: —

## Question

Should `bytes.hex.encode`/`bytes.hex.decode` and `bytes.base64.encode`/`bytes.base64.decode` migrate from native builtins to DB-resident glossary clauses once the derived-vocab workstream lands `bytes.of` and bitwise operations?

Today the codecs are native because bytes are an opaque primitive with no in-language way to construct them from ints or do bitwise arithmetic. With `bytes.of`, `bytes.at`, `bytes.slice`, `bytes.concat`, and bitwise ops, the encoders/decoders become expressible as multi-clause recursive predicates. The tradeoff: they are mechanical arithmetic rather than small one-clause policies, and the checked decodes carry `ok`/`fail` value semantics plus malformed-input validation that must match today's contracts exactly.

The lean: migrate after the enablers if the resulting clauses stay readable and the suite cost is negligible; keep the primitive accessors `bytes.length`/`bytes.at`/`bytes.slice`/`bytes.concat` and the `bytes.utf8` boundary native regardless. `bytes.repeat` remains deferred per ADR-0028 and is not part of this question.
