# Workstream: goto-definition

Charter (seeded from triage in the primary workspace): make "go to definition" work for Mentaculus source in files, via the VSCode plugin — an LSP built on the engine's own front end. Single-user tooling for the project's one developer; the Mentaculus UI is explicitly out of scope (there, the definition of `foo.bar()` is already a view of `foo.bar()`).

## Problem

`editors/vscode` is a TextMate grammar only: token-level highlighting, no language server, no semantic knowledge. Reading and navigating the repo's own `.mnt` files (`docs/glossary.mnt` above all) means grep. The engine already has everything navigation needs — spans on every token, dotted idents lexing as one token, the parser/lowering resolving names — but none of it is exposed to an editor.

The conceptual anchor: Mentaculus code lives in the DB, so "definition" has three tiers — file-resident entry heads, DB-resident clauses (whose honest presentation is the in-language `db.entity` view), and builtins (which have `db.doc` but no source). This workstream serves tier 1 only, from files, and builds the index so the other tiers remain open questions rather than blocked ones.

## Decisions already made at triage (do not relitigate)

- **Scope is files-only, tier 1.** Go-to-definition resolves ident occurrences to top-level entry heads across the workspace's `.mnt` files. DB-resident definitions, builtin navigation, virtual entity documents, and any session booting are deferred — the ADR names them as open follow-ups, and the index's answer type keeps the door open (an occurrence resolves to a target; today the target is always a file location).
- **The LSP is a native Rust binary in the existing crate** (`mentaculus-ls`, stdio, using the sync `lsp-server` crate + serde). No TypeScript reimplementation of parsing or resolution — two parsers are drift by construction. Rationale for native over the wasm core: the audience is exactly one developer running `cargo build` locally; no vsix platform packaging, no node/wasm plumbing. If the server ever needs the live DB (tier 2), that decision gets its own record.
- **The index is two lexer/parser passes, no DB.** Occurrence index: every ident token with its span (the lexer already emits these; the name/variable lexical rule plus stropped-ident handling apply as in the front end). Head index: every top-level entry head with its span, from the parser's top-level items. Resolution is the accepted approximation: an occurrence navigates to the head whose name matches anywhere in the workspace, with core/reserved vocabulary recognized through the engine's own tables (so a call to a builtin resolves to nothing rather than to a wrong local match — the ADR records the builtins-have-no-source stance). The variable-vs-name exactness question (resolution against a real ident table) stays with tier 2.
- **Hover and diagnostics ride along.** The same index makes hover (an entry's `db.doc` paragraphs rendered as markdown — docs are already data) and publish-diagnostics (parse errors already carry spans) nearly free, and both are high-value for the one user. They are in scope; completion and references are not.
- **Position mapping is byte offsets → LSP UTF-16 line/character**, one conversion point in the server, UTF-16-correct over astral characters in string literals.
- **Protocol shape is minimal**: full-text sync (`didOpen`/`didChange` full re-parse; files are small and the front end is fast), one workspace root, no incremental indexing. Practicality for one developer beats generality.

## Slices

1. **ADR-xxxx: go-to-definition for file-resident Mentaculus** — the decision record for everything in the list above: the three-tier framing (file/DB/builtin), the native-server architecture, the index model, the resolution approximation and its accepted holes, hover/diagnostics as riders, and the deferred follow-ups (tier 2 session-backed resolution, references, rename — rename touches ADR-0048's accepted rename-orphaning semantics and deserves its own record).
2. **Engine index module** — a new module exposing: parse a `.mnt` file → heads (name, span, doc paras) and occurrences (name, span); the reserved/core name set from `idents.rs`; a workspace scan over them. Drift-tested against the parser the glossary loader uses (same `parse_top` path, not a fork). Unit tests on synthetic fixtures plus a smoke test indexing `docs/glossary.mnt` itself.
3. **`mentaculus-ls`** — stdio LSP server: `initialize` (scan the workspace), full-text sync, `textDocument/definition`, `textDocument/hover`, `publishDiagnostics`. Handled-error posture: a file that fails to parse still yields its other files' index entries and its parse errors as diagnostics.
4. **Extension wiring** — `vscode-languageclient` added to `editors/vscode`; the binary's path read from a `mentaculus.serverPath` setting (no auto-download; the developer builds it). Grammar, tests, and packaging otherwise untouched; README gains install/run instructions.
5. **Dogfood pass** — use the plugin against the repo's own `docs/glossary.mnt` and demo files as the acceptance test: jump from a call site to its entry head, hover the doc, see parse diagnostics land in the Problems panel. No golden files — manual acceptance by the one user, recorded in the merge summary.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `npm test` in `editors/vscode` (grammar untouched, but the drift test must stay green).

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index line for ADR-xxxx.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slice (the 8.9 pattern).
- `editors/vscode/README.md` — the LSP section (this file is not shared; it rides the workstream, listed here so the merge summary remembers it).
