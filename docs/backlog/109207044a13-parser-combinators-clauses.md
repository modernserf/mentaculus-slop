# #109207044a13 — Parser combinators as glossary clauses

- **Kind**: undecided
- **Status**: open
- **Origin**: docs/stdlib.md § Parsing; ADR-0033(6); ADR-0063; triage 2026-12-15
- **Depends on**: derived-vocab workstream (byte-exact string search/slice enablers); parser serialization carrying capture pairs
- **Blocks**: —

## Question

Can `parser.succeed`, `parser.fail`, `parser.literal`, `parser.map`, `parser.seq`, `parser.alt`, and `parser.many` move from native builtins to glossary clauses, leaving only `parse.run` as the engine invocation?

The native combinators construct parser boxes wrapping engine-materialized clauses. ADR-0033(6) records the blocker: parser serialization carries no capture pairs, and `parser.map` and friends reject capturing clause literals. The derived-vocab workstream's string slice/find primitives cover the input-slicing half; the parser serialization change remains.

Decide whether to lift capture pairs through the parser serialization (the ADR-0033(6) deferral), whether the combinators then become readable clauses without hidden engine helpers, and how `parser.literal`'s byte-exact matching and `span.of`-based failure spans are expressed. `parse.run` and the parser value shape stay native unless the same ADR shows otherwise. The lean: lift capture serialization only if parser combinator self-hosting is worth the representation work; keep the combinators native until then.
