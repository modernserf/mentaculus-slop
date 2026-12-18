# Workstream: hug

Charter (seeded from triage in the primary workspace): **K&R hugging for all-composite call arguments** — implement [ADR-0241](../adr/0241-kr-hugging.md): extend the formatter's hug from sole-argument calls to breaking calls whose arguments are all delimited composites, restate the comma policy as line-sharing, and re-churn the corpus once under the amended walk. One slice.

## Problem

[ADR-0236](../adr/0236-source-formatter-implementation-clarifications.md) decision 4 scoped the hug to sole-argument calls, so the reformatted corpus renders the dominant UI constructor shape — `ui.section(props, kids)`, the composite the browser subsystem is built from — as a vertical stack: three lines of punctuation around one gesture. ADR-0241 extends the hug to the all-composite multi-argument form and restates the comma regime that makes it parseable punctuation-wise (`}, [` needs its comma back, because indentation no longer marks a shared-line boundary).

## Decisions already made at triage (do not relitigate)

ADR-0241 is the record. The load-bearing ones:

- **All-composite only.** Every argument a `Box`/`List`/`Map` literal, else the call falls back to one-per-line. Clause/try literals never hug; an attached comment on any argument disables the hug call-wide.
- **Line-sharing commas.** Flat all-commas, one-per-line comma-free, hugged boundaries comma'd; [ADR-0236](../adr/0236-source-formatter-implementation-clarifications.md) decision 1's hard-separator safety carve-out stands.
- **Children stay flat-first.** A child that fits its remaining width renders inline; the hug changes where delimiters sit, never how a child breaks internally.
- **Gates unchanged and load-bearing.** Value equality + idempotence re-prove the walk; screenshot goldens byte-identical; `format --check` enforces the new style after the one-time churn.

**Non-goals (this workstream):** hugging list/map _items_ (call arguments only — nested item hugging is a future amendment if the corpus asks), hug-for-atoms or prettier-style last-arg expansion, any gate or vocabulary change, and any lint surface (the lint only reports; the formatter is the only writer).

## ADR questions

None — ADR-0241 decided the design at triage. If landing surfaces a case the rules genuinely do not resolve, stop and amend by ADR before touching the walk.

## Phases

### Slice 1 — the amended walk and the corpus

1. **The walk** — `src/formatter.rs`: the all-composite hug, the shared-line comma regime, the fallbacks; `src/formatter_fixtures.mnt` gains the hugged shapes (mixed flat/broken children, nested constructor trees, the three fallbacks, the `}, [` boundary, comment-disabled calls).
2. **The gates** — value equality + idempotence over the corpus and fixtures; then the one-time re-churn of `mnt/stdlib/*.mnt` and `mnt/demo.mnt` under the amended walk.
3. **Gates + sync** — `cargo fmt`/`build`/`test`; `format --check` green post-churn; prettier; screenshot goldens byte-identical; #aa9813ff1ecf closes at merge.

Commit: `hug: K&R hugging for all-composite call arguments`

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, the formatter's value-equality and idempotence gates over corpus + fixtures, `mentaculus lint --deny all` (the churn must not introduce lint findings — it is layout-only), and screenshot goldens byte-identical.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — nothing beyond the triage edits (ADR-0241 indexed, item minted); #aa9813ff1ecf closes at merge.
- `src/formatter.rs`, `src/formatter_fixtures.mnt`, `mnt/stdlib/*.mnt`, `mnt/demo.mnt` — the amended walk and the churn.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- The usual `mnt/` caveat: land when no other workstream is mid-flight on `mnt/` edits.

Status: merged into main on 2026-12-18.
