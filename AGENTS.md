# AGENTS.md

## Project

Mentaculus is a retrofantastical virtual computing environment: a Prolog-inspired language, an EAVT-transaction-log database holding all mutable state (including source code), and a web-based UI influenced by Smalltalk, Oberon, and Lisp machines. Start at [docs/DESIGN.md](docs/DESIGN.md) for the overview, concept map, glossary, ADR index, and backlog index.

## Documentation Conventions

- Subsystem docs live in `docs/`: `DESIGN.md` (overview hub), `language.md`, `database.md`, `browser.md`. Cross-cutting docs also live in `docs/` and follow the same conventions; currently: `stdlib.md` (the standard library value types).
- The standard library lives as source data under `mnt/stdlib/` (`core.mnt`, `db.mnt`, `ui.mnt`, `media.mnt`, `repl.mnt`), with demo data at `mnt/demo.mnt`. It holds the authoritative DB-notation entry definitions (`cargo test` validates them); entries are sorted by ident within each file. When a definition changes, edit the owning `mnt/stdlib/*.mnt` file first; `DESIGN.md`'s list is only a summary gloss.
- Each subsystem and cross-cutting doc has three content sections — **Purpose**, **Core Concepts**, **Invariants** — and ends with a pointer to the backlog.
- **Work not yet done lives in the backlog**, not in the subsystem docs and not in a plan file: `docs/backlog/` holds one file per item, and `DESIGN.md`'s [Backlog Index](docs/DESIGN.md#backlog-index) lists them. The backlog contains both **undecided** questions and **decided-but-unbuilt** work; each item's file states its kind, origin, dependencies, and detail.
- **Backlog hashes are permanent.** Each item's ID is a random 12-character lowercase hex hash, minted when the item is created (for example `openssl rand -hex 6`). The file is `docs/backlog/<hash>-<slug>.md` and its heading is `# #<hash> — Title`. Hashes are random rather than content-derived so they stay stable across edits; never reuse one. When a question is resolved, record the ADR and either close the item (delete its file) or keep it as a decided-but-unbuilt item describing only what remains. The old numeric question numbers survive as legacy aliases in [`docs/backlog/LEGACY.md`](docs/backlog/LEGACY.md): closed numbers resolve to ADRs, open ones to hashes. Create an item with `bin/new-backlog-item SLUG "Title" [--kind undecided|decided|dormant]`; it mints the hash, writes the stub, and inserts the index line.
- **Drain remainders on merge.** When a workstream lands, promote its remaining-scope list and named reopen conditions into backlog items, or record that none remain. An ADR whose consequences create work does the same. A backlog item that exists only in a merged charter or an ADR's prose is a bug.
- Keep the DESIGN index and the item files in sync in the same edit.
- **Markdown tables are not for prose.** Never put sentence-length content in table cells — use a definition list instead (`- **term** — definition`); prose-in-cells tables force prettier to re-pad every line on any edit, which manufactures merge conflicts, and the wide cells are unreadable in plain text. Tables that remain (short, genuinely tabular, stable — e.g. `docs/adr/RESERVED.md`) carry a `<!-- prettier-ignore -->` comment directly above and are written unaligned, so prettier never re-pads them and a new row touches only its own line. This applies to new ADRs; already-landed ADRs keep their tables as written.
- Markdown is soft-wrapped (paragraphs are single logical lines) and formatted with prettier; see `.editorconfig` and `.prettierrc.json`.

## ADR Process

When a design fork is decided, record it as an architecture decision record at `docs/adr/NNNN-slug.md` (zero-padded, sequential), using `docs/adr/0000-adr-template.md` as the template: status/date, context, decision, consequences. Keep the ADR index in `DESIGN.md` current. If the decision leaves work unbuilt, add or update the matching backlog item in the same pass.

## Workstreams

Parallel lines of work run in jj workspaces at `<repo>-ws/NAME` — a sibling of the repo directory, outside it (`MENTACULUS_WS_BASE` overrides the base) — created with `bin/new-workstream NAME` from the primary workspace after triage. Each workstream's charter is `docs/workstreams/NAME.md` (authored during triage); its ADR range is reserved in `docs/adr/RESERVED.md` at creation and burned even if unused. A workstream's status lives in its charter (`docs/workstreams/NAME.md`); there is no separate index — `jj workspace list` names the active workstreams.

- **Creating a workstream advances `main` to its triage seed.** `bin/new-workstream` rebases the primary's unlanded triage commits onto `main`, appends the reservation, describes that commit as the seed, and moves `main` to it before branching the workstream from `main`. The reservation and charter therefore live on `main` from the start — they are never a floating chain behind another workstream's seed — so allocation is serialized by main's tip and dropping a workstream can't free (or reallocate) a burned range.
- Work happens in the workstream's sandbox (its workspace checkout lives at `<repo>-ws/NAME`, outside the repo); the primary workspace's `@` is left as an empty commit on `main`. A landed workstream leaves it behind; the next `bin/new-workstream` rebases it onto `main` before seeding.
- **Triage and execution are separate sessions.** The triage session (primary workspace) authors the charter, runs `bin/new-workstream`, and stops — the script's printed `sbx run` command is the handoff: the workstream's slices are executed by a fresh session in the workstream's own sandbox, not by the triage session in place. Running slices on the primary thread blocks the parallelism workstreams exist for; hand off even when the work looks small.
- Workstreams must not edit shared files — `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter — so rebases at merge time stay conflict-free. Backlog items are hash-addressed, so a workstream can mint a new item freely without an allocation pass; update the items your charter owns and add the follow-ups you discovered.
- Finished workstreams are submitted to main with `bin/submit-workstream main` (run in the workstream's sandbox, after the human has reviewed the work: rebases the work onto main, runs the gates, moves main, marks the charter merged); abandon dead ones with `bin/drop-workstream NAME`, which abandons only the work commits — the triage seed and its reservation are already on main. Workstreams branch from main, so submissions are independent; order matters only where a charter depends on another workstream's landed code. Pushing to GitHub is the human's job alone — no workstream script runs `jj git push` or tells the user to.

## Build & Test

- `cargo fmt`
- `cargo build`
- `cargo test`
- `npx prettier --check "**/*.md"` — verify markdown formatting (`--write` to fix)
- `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt` — verify `.mnt` source formatting; drop `--check` to rewrite in place
- `cargo run --quiet -- lint --deny all` — lint the `.mnt` corpus (stdlib + demo); rule warnings are promotable with `--deny <rule>|all`, `--list` enumerates the registry

(The crate depends on `im` (persistent collections) and `uuid`. `cargo test` runs the Mentaculus concrete-syntax front end — lexer, recursive-descent parser, and the glossary DB-notation validator in `src/` — including doc-example drift tests, plus unit tests for the value model (`src/value.rs`) and the in-memory database slice (`src/db.rs`). This section grows as code lands.)

## Working Conventions

- Rust edition 2024.
- The toolchain is pinned by `rust-toolchain.toml` (nightly-2026-10-27, matching the sandbox kit in `sbx/mentaculus-toolchain`). Run `cargo fmt` — never `cargo +nightly fmt`, which floats to the newest nightly and can make the fmt gate fail on untouched code.
- When writing or editing Mentaculus code — `.mnt` files, `mnt/stdlib/` entries, or code examples in docs and ADRs — load and follow the `mentaculus-code` skill (`.agents/skills/mentaculus-code/SKILL.md`).
- This repository uses **`jj` (jujutsu)**, **not git** — do not assume git-specific workflows, flags, or hooks.
- **Commit descriptions** are `<name>: <summary>`, one commit per workstream slice (`<workstream>: <slice description>`; the seed `<workstream>: triage + reserve ADRs <range>` is written by `bin/new-workstream`). One-off commits outside any workstream are tagged `misc: <summary>`; `misc` is a reserved workstream name (refused by `bin/new-workstream`) so the two prefix namespaces stay disjoint.
- **Design before code**: during the current documentation phase, substantive subsystem work begins with the corresponding doc deep-dived and its backlog questions resolved or ADR'd.
