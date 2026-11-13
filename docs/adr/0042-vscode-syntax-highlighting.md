# ADR-0042: VSCode token-level syntax highlighting — TextMate grammar over `.mnt`, the head-position heuristic, both-sides drift discipline

- **Status**: Accepted
- **Date**: 2026-11-13

## Context

Mentaculus sources are `.mnt` files — DB notation, a sequence of top-level boxes (`docs/glossary.mnt` is the exemplar) — and editors currently render them as plain text. The concrete-syntax front end (`src/lexer.rs`) enforces an unusually stable token vocabulary for a grammar to target: the six hard keywords (ADR-0030(5)), the fixed operator set (ADR-0012, ADR-0024), `$`-prefixed bytes literals (ADR-0027), numeric `_` separators (ADR-0030(3)), wide backtick stropping (ADR-0030(7)), the closed string-escape set, and the reserved float literals `inf`/`nan` (ADR-0026(2)). Forces:

- **This iteration is token-level only** — no checking, no language server. The distinctions that actually carry meaning (box head vs. attr head vs. variable, entity mentions inside `db.doc` strings, unresolved idents) need the parser or the ident table (ADR-0023), so they are out of reach; the design question is how far token-level presentation can go honestly.
- **One token of lookahead buys real structure.** The parentheses are what mark a box literal, and separators are interchangeable — an identifier followed (across separators) by `(` is always a head. So a `(?=\s*\()` lookahead distinguishes head position from variable position without parsing anything.
- **Technology fork**: a TextMate grammar (declarative JSON, no build step, themed by every stock theme) vs. tree-sitter (context-sensitive, but a wasm/C toolchain for what is still token-level information) vs. the semantic-tokens API (the right long-term home, but it needs a provider — a wasm build of the real lexer or the eventual language server).
- **Namespaces are a convention, not language** (open question #3): hardcoding known namespaces (`db.`, `text.`, `test.`, …) in the grammar would drift with the stdlib and presume #3's answer.
- **The docs embed ~50 untagged fenced Mentaculus examples.** A markdown injection grammar would highlight them, but only if the fences are retagged — churn across prettier-checked docs, and untagged fences can't be keyed on at all.
- **The repo culture is drift-tested** (`parses_language_doc_examples`, the glossary lint). A hand-written grammar next to an ADR-governed lexer invites silent divergence unless the two sides are tied together by tests.

## Decision

A VSCode extension at `editors/vscode/`: a TextMate grammar (`scopeName: source.mentaculus`), a language (`id: mentaculus`) claiming the `.mnt` extension, and a language configuration (`//` comment toggling, bracket pairs, auto-close for `"` and backtick, a word pattern covering dotted idents and bytes literals). Distributed as a local VSIX — private and unpublished for now.

- **Scope scheme**, all conventional scopes so stock themes render them distinctly:
  - The six hard keywords → `keyword.control.mentaculus`.
  - The whole operator set under one scope, no precedence split → `keyword.operator.mentaculus`. Precedence is parser knowledge, not presentation; `@` joins the set; an operator in box-head position (`+(sum, 1, 2)`) colors the same — the symbol is always operator-colored.
  - `=>` → `punctuation.separator.key-value.mentaculus` (map-pair syntax, not an operator — ADR-0005). `::` → `punctuation.separator.clause.mentaculus`.
  - **The head-position heuristic**: an identifier or stropped name followed by separators then `(` → `entity.name.function.mentaculus`; every other bare ident → `variable.other.mentaculus`. Presentation-only lookahead, never resolution — ADR-0023 still owns what a name denotes.
  - Stropping: the backticks → `punctuation.definition.identifier.mentaculus`; the name takes the scope its position dictates.
  - `inf`/`nan` → `constant.numeric.float.mentaculus` (they are `Float` tokens, ADR-0026(2)); digit literals → `constant.numeric.integer/float.mentaculus`; bytes → `constant.numeric.hex.mentaculus`; `_` → `variable.language.mentaculus`.
  - Strings → `string.quoted.double.mentaculus` with the closed escape set as `constant.character.escape.mentaculus`; comments → `comment.line.double-slash.mentaculus`; brackets and commas → `punctuation.section.*` / `punctuation.separator.sequence.mentaculus` (bracket colorization itself is driven by the language configuration, not scopes).
- **No namespace hardcoding**: `db.doc` colors as one head ident. Known-namespace coloring would drift with the stdlib.
- **Permissive where the lexer errors**: the grammar highlights plausible shapes (misplaced `_` separators, odd-length byte runs) rather than detecting errors — coloring is never a validity judgment. Degenerate cases follow the lexer's behavior: an unterminated string consumes the rest of the file.
- **Drift discipline in both directions.** npm-side, `vscode-tmgrammar-test` runs inline scope assertions over a synthetic every-token fixture and whole-file snapshots (the synthetic fixture plus a `docs/glossary.mnt` excerpt); a deliberate grammar change regenerates snapshots via an explicit update script whose diff gets reviewed. Rust-side, `src/editor_grammar.rs` parses the grammar and manifest JSON and asserts the keyword alternation equals `lexer::KEYWORDS`, the reserved-float alternation equals `inf`/`nan`, and the manifest wires the grammar to `.mnt`. The keyword set is closed by ADR — no new hard keyword without a notation ADR — so "both sides move together" is the contract the two test suites enforce.

## Consequences

- Head-vs-variable coloring works today, in one token of lookahead. Deeper distinctions — box head vs. attr head, entity mentions, unresolved idents — wait for a semantic-tokens layer, whose right home is a wasm build of the real lexer or the eventual language server (which owns checking too); this grammar's scope scheme doubles as that layer's scope map.
- Markdown injection is deferred, not decided away: the docs fences are untagged, so an injection grammar has nothing to key on; retagging the ~50 fences is a separate docs change that reopens this cheaply.
- Snapshot updates are golden-file discipline: `npm run test:snapshots:update`, then review the `.snap` diff as part of the change.
- The toolchain cost is contained: node/npm live under `editors/vscode/` only; the Rust crate gains a single dev-dependency (`serde_json`) for the drift guard.
- Claiming `.mnt` globally means any machine file with that extension opens as Mentaculus. Accepted for now; the language id remains manually selectable, and a collision complaint can revisit the claim.
