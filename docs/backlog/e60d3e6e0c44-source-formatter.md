# #e60d3e6e0c44 — The source formatter

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: [ADR-0235](../adr/0235-source-formatter.md); this discussion's corpus measurements
- **Depends on**: nothing — slice one (trivia) touches only `src/lexer.rs`
- **Blocks**: a `--check` gate in the build gates; the goimports-style lint (entry sort, attr order) inherits the diagnostics surface

## Task

Implement ADR-0235 in three slices:

1. **Structured trivia** — the lexer's separator run records comments (`Span` + verbatim text) and newline/comma counts instead of collapsing them into raw `Separator` text; the parser still sees one `Separator` per gap, so parse behavior and the drift tests are untouched. Update the separator-collapse test.
2. **The formatter** — forward comment attachment with the same-line trailing exception and the dangling-closer rule; opaque comment blobs (first-line re-indent only); the insertion-plus-cap blank-line policy; the column-100 flat-first walk with keyword anchors and leading-operator breaks; newline as the separator in all broken groups. The gate: `parse(format(src))` equals `parse(src)` as values and `format(format(src))` equals `format(src)` over the corpus and fixtures.
3. **The gate and the reformat** — a `--check` mode wired beside `cargo fmt --check` and `prettier --check`, then the one-time reformat of `mnt/stdlib/*.mnt` and `mnt/demo.mnt` (broken groups go comma-free, ~145 over-limit code lines re-break, `demo.mnt`'s EOF drift fixes).

Out of scope by ADR-0235 decision 9: entry sorting, attr ordering, and spelling normalization — future lint/normalizer surface, not the formatter.
