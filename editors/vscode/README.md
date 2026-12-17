# Mentaculus for VSCode

Mentaculus (`.mnt`) support: a TextMate grammar for token-level highlighting (ADR-0042) plus a language server — go to definition, hover docs, parse diagnostics (ADR-0099). The server is the repo's own `mentaculus-ls` binary, built from the engine's front end: there is no second parser to drift.

## Install (local VSIX)

```bash
cd editors/vscode
npm install
npx vsce package
code --install-extension mentaculus-0.0.1.vsix
```

## Language server

The extension activates on `.mnt` files and starts `mentaculus-ls` over stdio. Build the binary from the repo root and tell the extension where it is:

```bash
cargo build                # produces target/debug/mentaculus-ls
```

then either put `target/debug` on your `PATH`, or set `mentaculus.serverPath` (settings UI or `settings.json`) to the binary's absolute path. The binary is never downloaded; `cargo build` is the install step.

What it does (ADR-0099, tier 1 — files only):

- **Go to definition** — an ident resolves to the top-level entry head of the same name anywhere in the workspace's `.mnt` files. Builtins (the reserved vocabulary, ADR-0023(c)) resolve to their glossary documentation entry — the `db.schema(predicate.builtin())` entry whose head is the builtin's own name; a reserved name with no workspace entry resolves to nothing. A file that fails to parse still yields its other files' entries.
- **Hover** — an entry's `db.doc` paragraphs rendered as markdown (structured text as markdown: `text.code` to backticks, the entity mention to inline code). Hovering a builtin name shows its documenting glossary entry's doc when one exists.
- **Diagnostics** — parse errors land in the Problems panel with spans; full-text sync re-parses on every change.

Open the repo root (or any folder of `.mnt` files) as the workspace; the server scans it at startup and re-reads files changed on disk. One workspace root, one server.

## Test

Inline scope assertions live in `tests/grammar.test.mnt`; whole-file snapshots in `tests/snap/` (a synthetic all-token fixture and an excerpt of `mnt/stdlib/core.mnt`).

```bash
npm install
npm test                     # assertions + snapshot compare
npm run test:snapshots:update # regenerate snapshots after a deliberate grammar change
```

The grammar's keyword and reserved-literal patterns are additionally drift-checked against `src/lexer.rs` by the Rust test suite (`cargo test` — `src/editor_grammar.rs`), so the closed keyword set and `inf`/`nan` cannot drift between the two sides unnoticed.

## Layout

- `extension.js` — the language-server client (`vscode-languageclient`); starts `mentaculus-ls` per the `mentaculus.serverPath` setting
- `syntaxes/mentaculus.tmLanguage.json` — the grammar (`scopeName: source.mentaculus`)
- `language-configuration.json` — `//` comment toggling, bracket pairs, auto-close for `"` and backtick
- `tests/` — `vscode-tmgrammar-test` assertions and snapshots
