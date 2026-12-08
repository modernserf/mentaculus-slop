# ADR-0099: Go to definition for file-resident Mentaculus — the native LSP over the engine's front end

- **Status**: Accepted
- **Date**: 2026-12-07

## Context

Reading and navigating this repo's own `.mnt` files — `docs/glossary.mnt` above all — means grep. The VSCode extension (ADR-0042) is a TextMate grammar only: token-level highlighting with no semantic knowledge, and its head-position heuristic is presentation-only lookahead. Yet the engine already carries everything navigation needs: spans on every token (byte offsets, language.md's source conventions), dotted idents lexing as one token, stropping in the lexer, and `parse_top` — the exact path the glossary loader consumes. None of it is exposed to an editor.

The conceptual anchor is that Mentaculus code lives in the DB, so "definition" has three tiers:

- **File-resident entry heads** — a top-level box in a `.mnt` file (`example.double(db.doc("…") …)`); the head names the entity, the items are its attrs. This is what a source file honestly contains, and the glossary file is the exemplar.
- **DB-resident clauses** — definitions that transact; their honest presentation is the in-language `db.entity` view, not an editor jumping to a span.
- **Builtins** — the native vocabulary: `db.doc` documentation but no source anywhere in the workspace.

This workstream serves tier 1, from files, for the project's one developer. The forces that shaped the decision:

- **Two parsers are drift by construction.** A TypeScript (or any second) implementation of parsing or resolution would fork the front end; the repo's culture is drift-tested exactly against that failure mode.
- **Native vs. wasm core**: the audience is one developer running `cargo build` locally. No VSIX platform packaging, no node/wasm plumbing, no vsix-repackaged binary. The wasm core's binding discipline (ADR-0051) is for the browser shell, not for editor tooling.
- **The DB is not needed for tier 1.** Booting a session to index files would tie the tool to the storage engine and the seed path for information the front end already yields.
- **Hover and diagnostics fall out of the same index.** An entry's `db.doc` is data (ADR-0035's block form), and parse errors already carry spans — both riders are nearly free and high-value for the one user.
- **Editors measure in UTF-16 code units; the engine measures in bytes.** String literals may hold astral characters (𝕏, emoji), where byte offset and UTF-16 column disagree — the mapping must be correct, not approximate.

## Decision

**Go to definition resolves ident occurrences to top-level entry heads across the workspace's `.mnt` files, served by a native language server built on the engine's own front end.**

- **The three tiers are served unequally, on purpose.** Tier 1 (file-resident heads) resolves. Tier 2 (DB-resident clauses) is out — its honest presentation is `db.entity`, and the ADR-0048 clause story does not need a second UI; a file's glossary-style entry for a DB-resident predicate still resolves (its head is file-resident, whatever its clause attrs do). Tier 3 (builtins), amended 2026-12-08: a builtin call resolves to its workspace's **documenting entry** — glossary.mnt's `db.schema(predicate.builtin())` entry whose head is the builtin's own name. The original stance was resolve-to-nothing: builtins have no source, and a wrong local match was feared. But the documenting entries are exactly the navigation target a builtin wants, by tier 1's own machinery — no new resolution rule, because the entry's head is a file-resident head the index already carries; the jump lands on the entry's `db.doc`, the same entry hover reads, and the ADR-0023(c) pin (the reserved vocabulary recognized through the engine's own tables, `interp::builtins::is_reserved` — the core idents, the fixed operators, the engine value heads, and the native builtin surface) keeps its meaning: the entry is documentation the engine never consults as a definition. A reserved name with **no** workspace entry still navigates nowhere.

- **The server is a native Rust binary in the existing crate** — `mentaculus-ls`, stdio, over the sync `lsp-server` crate with this repo's own serde shapes for the handful of protocol messages it speaks (no lsp-types dependency). It lives behind the wasm gate (a `cfg(not(target_arch = "wasm32"))` dependency and a stub `main` on wasm32): the WASM core is the browser binding, the LSP is the editor binding, the two never share a build. The VSCode extension grows a `vscode-languageclient` client started per a `mentaculus.serverPath` setting — no auto-download; the developer builds the binary (`cargo build`) and points the setting at it. Grammar, tests, and packaging are otherwise untouched.

- **The index is two lexer/parser passes, no DB.** The occurrence index is every `Ident` token with its span — straight from `lex`, so dotted idents are single occurrences and stropped idents keep their backticks in the hit-test span (the name range a jump lands on insets them). The head index is every top-level box with its name span and doc — straight from `parse_top`, the glossary loader's own entry classification, not a fork. Both live in one engine module (`src/index.rs`) with unit tests on synthetic fixtures and a smoke test indexing `docs/glossary.mnt` itself, whose heads must equal `validator::parse_entries`' entries — the drift guard is that the index _is_ the loader's parse.

- **Resolution is the accepted approximation**: an occurrence navigates to the head whose name matches anywhere in the workspace; ties break by scan order (sorted paths, one deterministic order). The accepted holes, named so tier 2 can close them: variables are indistinguishable from names at this layer (an occurrence is any ident token — the variable-vs-name exactness question is tier 2's, riding a real ident table); duplicate names across files pick the first match (the DB's one-name-one-entity discipline lives in the loader, not the file scan); operator occurrences are not indexed at all (operators are `Operator` tokens, so `1 + 2` cannot jump to `+`'s entry — head-position operator boxes still land in the head index); and every top-level box is a head, so instance-data entries are definition targets too — in DB notation that is what they are.

- **Hover and diagnostics ride the index.** Hover renders the matched head's `db.doc` paragraphs as markdown — the ADR-0035 block form maps structurally (headings, bullets, `text.code` to backticks, the label-less `text.link` mention to inline code of the mentioned head, labeled links to their labels). Hover is a doc _read_, not a resolution: a builtin name with a documenting workspace entry hovers its doc — the same entry definition jumps to (see the amended tier 3) — and a reserved name with no entry hovers a "builtin, no source" note. Diagnostics are the file's parse errors published with spans on every change; a file that fails to parse yields its errors and nothing else — its neighbors' entries are untouched.

- **Position mapping is one conversion point in the server** (`LineIndex`): byte offsets to LSP UTF-16 line/character and back, UTF-16-correct over astral characters in string literals, clamping past-the-end lines and columns and snapping non-boundary offsets left. The engine keeps its byte-offset spans; the wire never sees them raw.

- **The protocol shape is minimal**: full-text sync (`didOpen`/`didChange` carry whole files — files are small and the front end is fast), one workspace root scanned at `initialize` (sorted recursive `.mnt` walk), re-index of the whole file on every change, and `workspace/didChangeWatchedFiles` re-reading files the editor does not own (branch switches, pulls) while editor-owned buffers stay authoritative until close. No incremental indexing, no cross-root workspaces, no session state.

Implementation is the landed stack: `src/index.rs` (the index module), `src/bin/mentaculus-ls.rs` (the server), `editors/vscode/extension.js` + manifest wiring (the client), and the in-process end-to-end test that drives initialize → didOpen → definition → hover → diagnostics over an in-memory connection.

## Consequences

**Easier**: navigating the repo's own sources stops being grep — a call site jumps to its entry head, the glossary's docs surface on hover, and parse errors reach the Problems panel with spans. The engine's front end gains its first non-engine consumer without forking anything: the drift guard is structural (the index _is_ the loader's parse), not a test that must be kept in sync. Extension tooling stays native and cheap: no second grammar, no second parser, no packaging pipeline.

**Harder**: resolution is name-match, so it is wrong in exactly the ways listed above — a variable that shares a name with a head jumps to that head, a duplicated name picks scan order, and a reserved name whose workspace carries no documenting entry navigates nowhere (the empty-workspace case; a workspace without glossary.mnt has no builtin targets at all). Files that fail to parse go dark for navigation until they parse again — the honest cost of the loader-classification stance. The lsp-server dependency is one more thing the wasm gate must keep out of the browser build.

**Follow-up work**: tier 2 — session-backed resolution against a real ident table (variables vs. names, duplicate disambiguation, DB-resident definitions presented as `db.entity` views rather than file spans), which is also where booting a live machine would be decided on its own record. References and rename are deliberately out: rename in particular touches ADR-0048's accepted rename-orphaning semantics (a head name change is a new entity; the old one lingers in the append-only log) and deserves its own ADR. Virtual entity documents (opening a DB entity as a read-only buffer) and deep-linking `db.doc` views for reserved names without workspace entries stay open with the doc-browser work.
