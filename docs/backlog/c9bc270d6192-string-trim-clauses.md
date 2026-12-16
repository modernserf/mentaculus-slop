# #c9bc270d6192 — String trim family as glossary clauses

- **Kind**: undecided
- **Status**: open
- **Origin**: docs/stdlib.md § Strings; triage 2026-12-15
- **Depends on**: exposing the pinned `White_Space` property to the language
- **Blocks**: —

## Question

Should `string.trim`, `string.trim_start`, and `string.trim_end` migrate to glossary clauses?

They are currently native because the whitespace definition is the engine-side `White_Space` table pinned to Unicode 17.0.0 (the same contract pin as segmentation), and no language predicate exposes that codepoint property. The trim rule is grapheme-wise: a boundary cluster is dropped only when it is entirely `White_Space` codepoints, so a space carrying a combining mark stays. With a `White_Space` property predicate (and `string.graphemes`/`string.split` primitives already present), the three trims become small clauses. The tradeoff is exposing one narrow Unicode table as language vocabulary for no other consumer yet.

The lean: keep them native unless another consumer needs a whitespace-property predicate; do not widen this into general Unicode-property exposure.
