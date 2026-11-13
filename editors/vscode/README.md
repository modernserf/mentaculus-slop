# Mentaculus for VSCode

Token-level syntax highlighting for Mentaculus (`.mnt`) files — a TextMate grammar, no language server, no checking.

## Install (local VSIX)

```bash
cd editors/vscode
npm install
npx vsce package
code --install-extension mentaculus-0.0.1.vsix
```

## Test

Inline scope assertions live in `tests/grammar.test.mnt`; whole-file snapshots in `tests/snap/` (a synthetic all-token fixture and an excerpt of `docs/glossary.mnt`).

```bash
npm install
npm test                     # assertions + snapshot compare
npm run test:snapshots:update # regenerate snapshots after a deliberate grammar change
```

The grammar's keyword and reserved-literal patterns are additionally drift-checked against `src/lexer.rs` by the Rust test suite (`cargo test` — `src/editor_grammar.rs`), so the closed keyword set and `inf`/`nan` cannot drift between the two sides unnoticed.

## Layout

- `syntaxes/mentaculus.tmLanguage.json` — the grammar (`scopeName: source.mentaculus`)
- `language-configuration.json` — `//` comment toggling, bracket pairs, auto-close for `"` and backtick
- `tests/` — `vscode-tmgrammar-test` assertions and snapshots
