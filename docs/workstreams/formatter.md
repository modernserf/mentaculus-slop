# Workstream: formatter

Charter (seeded from triage in the primary workspace): **the `.mnt` source formatter** — implement [ADR-0235](../adr/0235-source-formatter.md): structured separator trivia in the lexer, forward comment attachment with the same-line trailing exception, the insertion-plus-cap blank-line policy, and the column-100 flat-first layout walk with newline as the separator in all broken groups. The correctness contract is the ADR's decision 8: `parse(format(src))` equals `parse(src)` as values, and formatting is idempotent. Three slices — the **trivia** (lexer only), the **formatter + gate** (the walk and its oracle), and the **reformat** (the one-time corpus rewrite and gate adoption) — with a human review gate between the formatter working and the corpus being rewritten.

## Problem

Every artifact in this repository is machine-formatted except the language itself. Rust has rustfmt and markdown has prettier; the ~51k lines of `.mnt` sources — including the exemplars that define the notation's house style — are formatted by hand and policed only by reviewers. The design is done and recorded: [ADR-0235](../adr/0235-source-formatter.md) decided the trivia model, the attachment rules, the line policy, the width model, and the scope boundaries, grounded in corpus measurement (own-line comments only; 610 blank-before-clause sites with zero exceptions; p95 = 96 columns; 4.5% over-limit lines that are 91% strings and comments). What remains is execution, in slices small enough to review honestly.

## Decisions already made at triage (do not relitigate)

ADR-0235 is the record; its decisions bind this workstream. The load-bearing ones:

- **Structured trivia, parser untouched.** The lexer's separator run records comments (`Span` + verbatim text) and newline/comma counts; the parser still sees exactly one `Separator` per gap. Parse behavior, the drift tests, and the round-trip contract are untouched by construction.
- **Forward attachment, same-line exception.** Own-line comment runs attach forward to the item that follows; a comment sharing a line with preceding code attaches backward as a trailing comment, preserved verbatim and anchored to the token it follows; a run before `)` or `end` attaches to the enclosing block, printed above the closer.
- **Comment runs are opaque blobs.** Never re-flowed; continuation indent verbatim; first line re-indented to the attachment level; overflow past the column limit tolerated; nothing ever dropped.
- **Blank lines: insertion plus cap.** Capped at one everywhere. Inserted between entries (the `// Refs:` band lives in the gap) and before/between clause attrs; preserved between data attrs and inside clause bodies; none after the last `end`; exactly one LF at EOF.
- **Column 100, ADR-0077's walk.** Flat-first, one item per line when broken, minimal per node, the hug, dangling closers; corpus indents (4-space attrs, one-level bodies); keyword-anchored blocks; leading-operator breaks; atomic tokens overflow.
- **Newline is the separator in broken groups.** Commas go at every broken boundary — including `db.doc` string runs. Flat groups keep commas. (The corpus's split habit — commas in broken calls/lists, none in broken maps — was considered and declined.)
- **The gate is value equality.** `parse(format(src)) = parse(src)` through the canonical render, plus idempotence, over the whole corpus and fixtures — the acceptance criterion for every slice that touches the walk.
- **Scope boundaries.** The formatter never reorders (entry sort and attr order are lint surface), never normalizes spelling, never edits comment content; `string.render` and `string.render.pretty` are untouched.

**Non-goals (this workstream):** the lint companion (entry sorting, attr ordering, splat-idiom and fail-vs-throw checks — a future workstream that inherits the diagnostics surface), a spelling normalizer (infix ↔ box form, `_` separators — at most a later opt-in pass), DB-resident code formatting and editor format commands, comment reflow or wrapping, and any gate wiring that edits `bin/` (see Shared-file sync).

## ADR questions

No new ADRs are planned — ADR-0235 decided the design. The reserved range exists for **amendments only**: if the corpus reformat or the gate surfaces a case the ADR's rules genuinely do not resolve (an attachment ambiguity, a width interaction), record the contradiction in an amendment ADR from the range and re-run the gates; resolve within the ADR's stated rules everywhere they apply. A silent divergence between the code and ADR-0235 is a bug.

## Phases

### Slice 1 — structured trivia

1. **Trivia in the lexer** — `src/lexer.rs`: the separator-collapse loop records the gap structure (comments with spans and verbatim text, newline count, comma count) instead of collapsing to raw `Separator` text; the parser-facing `Separator` stream is unchanged. Update the separator-collapse test; add lexer tests for the edge cases: `//` inside strings and stropped names is content, a comment run at EOF without a trailing newline, blank-line counting across multi-line gaps, comma counting.
2. **Gates** — `cargo fmt`/`build`/`test`; prettier. No doc changes (ADR-0235 already records the contract).

Commit: `formatter: structured separator trivia in the lexer`

### Slice 2 — the formatter and its gate

3. **The walk** — a formatter module consuming AST + trivia: attachment (forward, same-line trailing, dangling), the line policy, the column-100 flat-first walk with keyword anchors and leading-operator breaks, comma-free broken groups. A `--check` mode on the CLI surface that exits nonzero on a diff.
4. **The gate** — value equality (canonical-render comparison of `parse(format(src))` against `parse(src)`) and idempotence over `mnt/stdlib/*.mnt`, `mnt/demo.mnt`, `src/test_fixtures.mnt`, plus a synthetic fixture set covering: comments in every attachment position, blank-line caps, dangling closers, operator-chain breaks, overflow classes (strings, bytes, stropped names), map pairs, `db.doc` runs, and entry heads.
5. **STOP. Human review** — sample formatted output (a stdlib file section, a demo test body, the synthetic fixtures) reviewed in place before the corpus is rewritten. The reformat is the disruptive step; it does not run on approval-by-default.

Commit: `formatter: the column-100 formatter with the value-equality gate`

### Slice 3 — the reformat and adoption (post-approval)

6. **The corpus reformat** — reformat `mnt/stdlib/*.mnt` and `mnt/demo.mnt`: broken groups go comma-free (the `db.doc` runs are the visible class), the ~145 over-limit code lines re-break, `demo.mnt`'s EOF drift fixes, comment first-lines re-indent. All 737 tests must stay green; every screenshot golden byte-identical (rendered output cannot change — the gate proves the reformat is semantics-preserving).
7. **Adoption + drain** — AGENTS.md's Build & Test list gains the formatter `--check` row; the `bin/submit-workstream` gate row is recorded in Shared-file sync below (the workstream branch must not edit `bin/`); close backlog item #e60d3e6e0c44; mint any remaining-scope item the slices discovered (e.g., the lint companion) with `bin/new-backlog-item`; any ADR-0235 amendment from the reserved range lands here with its DESIGN.md index row.

Commit: `formatter: corpus reformat and gate adoption`

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus the formatter's own gate at every slice that touches the walk: value equality and idempotence over the corpus and fixtures. Plus `render-demo` drift implicitly: screenshot goldens byte-identical throughout — the reformat changes source bytes, never rendered output.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — nothing new planned (ADR-0235 is already indexed); an index row only if an amendment ADR lands from the reserved range. Backlog item #e60d3e6e0c44 closed at merge.
- `AGENTS.md` — the Build & Test list gains the formatter `--check` row (slice 3).
- `bin/submit-workstream` — gains the formatter `--check` gate beside `cargo fmt --check` and prettier; **applied at merge integration in the primary workspace**, not on the workstream branch (`bin/` is shared and untouchable from workstreams).
- `mnt/stdlib/*.mnt`, `mnt/demo.mnt` — the one-time reformat (slice 3). This touches most lines of the corpus: land this workstream when no other workstream is mid-flight on `mnt/` edits, or expect the rebase to redo the reformat mechanically.
- `src/lexer.rs` (trivia), the new formatter module, the CLI surface, `src/test_fixtures.mnt` (if fixtures are added).
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- No hard merge-order dependency on other open workstreams; the `mnt/` caveat above is the only ordering consideration.

Status: merged into main on 2026-12-18.
