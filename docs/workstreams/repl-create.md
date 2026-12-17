# Workstream: repl-create

Charter (seeded from triage in the primary workspace): register a **new REPL session** constructor — `demo.morph.new.repl.session`, `db.create.type(repl.session())` — the degenerate no-form flow minting a bare session entity and mounting its punned view, on the create-and-mount skeleton the `color-create` workstream promotes.

## Problem

The inspector inventory's smallest remaining gap: the REPL session is fully viewable and fully interactive — the punned `repl.session` view renders the transcript and edits the input line (`repl.session.deliver`'s dispatch, the ADR-0062 REPL), and the machinery is already multi-instance (`repl.entry` entities key on `repl.entry.session`, and the demo carries two sessions, `demo.repl.session` and `demo.repl.session.live`) — but no path creates one. Every session is a pinned definition; the home board's repl link opens the one demo session, and the gallery's fresh/live pair are boot data. The registry (ADR-0135) has no `repl.session()` member.

A session is also the _cheapest possible_ constructor product: the schema's five required attrs (`repl.session.input`, `.caret`, `.anchor`, `.env`, `.seq`) all have trivial blanks, and `demo.repl.session` already spells them — `input("")`, `caret(0)`, `anchor(0)`, `env({})`, `seq(0)`. No form, no derived reads, no new predicates, no Rust machinery: the whole workstream is one command entry, the registration, and the verification that the created session behaves like the demo one.

## Decisions already made at triage (do not relitigate)

- **Degenerate no-form flow.** One command, `demo.morph.new.repl.session`, carrying `db.schema(db.command())`, `db.schema(db.create())`, and `db.create.type(repl.session())`. The batch mints the session entity and applies the standard `ui.morph.create` writer (ADR-0180) presenting the punned `repl.session` view; selection + mode retraction ride the writer. No form — nothing to ask before existence.
- **The fresh session is exactly the `demo.repl.session` blank.** `input("")`, `caret(0)`, `anchor(0)`, `env({})`, `seq(0)` — five datoms, no transcript entries (the transcript is separate `repl.entry` entities keyed by `repl.entry.session`, so a new session starts with zero). Inline in the batch; no shared "blank session" predicate for one caller.
- **Naming follows the registry's product-path convention**: `demo.morph.new.repl.session` (the `demo.morph.new.color.theme` pattern); the row label is the type head (`repl.session`) — no label attr (ADR-0135).
- **The skeleton is a dependency, not new work.** The constructor consumes the create-and-mount skeleton predicate from `color-create` phase 1 (#a690af7f3e20's trigger). Merge order: after `color-create` lands. If that workstream is dropped, this workstream takes over the promotion — a constructor copy is the same recorded trigger, whichever lands first.
- **The demo sessions and the home link are untouched.** The home board's repl link keeps opening `demo.repl.session`; created sessions are reachable where they are mounted, like every morph. A session roster/picker ("reopen a session") is deferred with the trigger "a consumer holding several sessions" — not built here.
- **The unlogged-session overlay stays dormant.** #7e2c3f7c8e7c reopens on per-keystroke undo pain; this workstream neither worsens nor relieves it (per-keystroke `repl.session.edit` commits stay logged), so the item is not touched.
- **No Rust machinery work is expected.** Vocabulary, demo data, and tests; the wasm rebuild at the end is hygiene.

## ADR questions (decide in the ADR, don't relitigate the lean)

- The batch's exact datom list and the blank-shape pin (the ADR cites `demo.repl.session` as the normative blank and notes the two would drift together if the schema grows a required attr — the glossary's `db.schema.attr_required` probe is the guard).
- The undo/audit expectations: undo of the create removes the mounted morph and the bare session; undo of a _submit inside the created session_ steps the entry + env per the existing `repl.session.eval`/`repl.session.submit` compensation — verify, don't build.
- The create-menu geometry check: the row count grows again (five after `color-create`, six if `pattern` slice 3 has landed — state the check against whichever merge order holds; same number, different neighbors).
- The review surface: the create flow itself plus the multi-session verification (two session morphs on one screen, each editing its own session's line independently — the shared-state rule binds morphs presenting the _same_ session, not the family). No gallery board change (lean).

## Slices

1. **ADR + vocabulary + registration.** The ADR (the blank pin, the undo expectations, the geometry check); the `demo.morph.new.repl.session` entry (command, batch, `db.create` registration, `db.create.type`, tests — the registry enumeration test's new member count, the blank-shape test).
2. **Browser verification + doc sync.** Driver tests through the delivery path (create in browse; create in select with the mode handoff; type a goal in the fresh session, submit, an entry accrues with `repl.entry.session` naming the new session; undo of the create); two-session independence check; wasm rebuild; `browser.md`'s create-tier paragraph; WORKPLAN row.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus `cargo run -- render-demo` drift: the only changed golden is the create menu's (one more row) — every other golden byte-identical.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index row; no concept-map changes expected.
- `docs/browser.md` — the create-tier paragraph (member count, the new constructor).
- `docs/glossary.mnt` / `docs/demo.mnt` — the constructor entry and tests.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- **Merge-order note**: consumes the skeleton from `color-create` phase 1 — land that first if both are open; if dropped, take over the promotion.

Status: triaged; awaiting sandbox handoff.
