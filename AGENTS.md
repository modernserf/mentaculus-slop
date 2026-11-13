# AGENTS.md

## Project

Mentaculus is a retrofantastical virtual computing environment: a Prolog-inspired language, an EAVT-transaction-log database holding all mutable state (including source code), and a web-based UI influenced by Smalltalk, Oberon, and Lisp machines. Start at [docs/DESIGN.md](docs/DESIGN.md) for the overview, concept map, glossary, and open-question agenda.

## Documentation Conventions

- Subsystem docs live in `docs/`: `DESIGN.md` (overview hub), `language.md`, `database.md`, `browser.md`. Cross-cutting docs also live in `docs/` and follow the same conventions; currently: `stdlib.md` (the standard library value types).
- The glossary is a data file, not a doc: `docs/glossary.mnt` holds the authoritative DB-notation entry definitions (`cargo test` validates it). When a definition changes, edit `glossary.mnt` first; `DESIGN.md`'s table is only a summary gloss.
- Each subsystem and cross-cutting doc has four sections: **Purpose**, **Core Concepts**, **Invariants**, **Open Questions**.
- **Open questions** stay in the owning doc's Open Questions section until resolved. When resolved, either answer them in place or promote them to an ADR, and update the summary table in `DESIGN.md`.
- The consolidated open-questions table in `DESIGN.md` must stay in sync with the subsystem and cross-cutting docs — every open question appears in both.
- Markdown is soft-wrapped (paragraphs are single logical lines) and formatted with prettier; see `.editorconfig` and `.prettierrc.json`.

## ADR Process

When a design fork is decided, record it as an architecture decision record at `docs/adr/NNNN-slug.md` (zero-padded, sequential), using `docs/adr/0000-adr-template.md` as the template: status/date, context, decision, consequences. Keep the ADR index in `DESIGN.md` current.

## Build & Test

- `cargo +nightly fmt`
- `cargo build`
- `cargo test`
- `npx prettier --check "**/*.md"` — verify markdown formatting (`--write` to fix)

(The crate depends on `im` (persistent collections) and `uuid`. `cargo test` runs the Mentaculus concrete-syntax front end — lexer, recursive-descent parser, and the glossary DB-notation validator in `src/` — including doc-example drift tests, plus unit tests for the value model (`src/value.rs`) and the in-memory database slice (`src/db.rs`). This section grows as code lands.)

## Working Conventions

- Rust edition 2024.
- When writing or editing Mentaculus code — `.mnt` files, `docs/glossary.mnt` entries, or code examples in docs and ADRs — load and follow the `mentaculus-code` skill (`.agents/skills/mentaculus-code/SKILL.md`).
- This repository uses **`jj` (jujutsu)**, **not git** — do not assume git-specific workflows, flags, or hooks.
- **Design before code**: during the current documentation phase, substantive subsystem work begins with the corresponding doc deep-dived and its open questions resolved or ADR'd.
