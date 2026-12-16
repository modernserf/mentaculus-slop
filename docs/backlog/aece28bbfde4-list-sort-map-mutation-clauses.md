# #aece28bbfde4 — List sort and map mutation as glossary clauses

- **Kind**: undecided
- **Status**: open
- **Origin**: docs/stdlib.md § Lists, § Maps; ADR-0004, ADR-0025; triage 2026-12-15
- **Depends on**: derived-vocab workstream (ground/type-name enablers and the quick list/map roster)
- **Blocks**: —

## Question

Should `list.sort` and `map.put`/`map.remove` follow the quick roster into glossary clauses?

`list.sort` is expressible over `ord.cmp` with a recursive sort clause (stable standard ordering), but it is an algorithm over a hot operation and would pay clause reconstruction/scheduling cost on every sort. Decide whether to migrate or keep native with an updated Tier-K rationale.

`map.put` and `map.remove` are blocked by map construction, not by key checking: the workstream's ground/type-name enablers cover `ground_probe` and the `type_mismatch` slots, but `map.collect` can emit either key-only set members or `(key, value)` pairs, never a mixed map. Rebuilding an arbitrary map therefore needs a small builder primitive (or a `map.collect` extension that can emit set-member entries). Decide whether that construction gap is worth closing; if it is, migrate `map.put`/`map.remove` beside it.

The current boundary already settles that `list.member`/`map.item` (choicepoint generators) and `map.keys`/`list.cons`/`list.at` (structural/traversal primitives) stay native. The lean: keep `list.sort` native unless a consumer needs in-language sorting; add a map builder and migrate `map.put`/`map.remove` only when another consumer needs mixed set/pair map construction.
