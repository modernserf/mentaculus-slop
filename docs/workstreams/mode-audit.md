# Workstream: mode-audit

Charter (seeded from triage in the primary workspace): audit every interaction that changes the board tool mode (`ui.screen.mode`, ADR-0070) as a side effect, eliminate the incidental ones, and leave only deliberate writers standing — the inspector's toggle row and the typed `ui.screen.mode.set` command (backlog #35a5c45e9cac).

## Problem

The board tool is modal state, and for most of the project's life flipping it was a prerequisite for ordinary flows: delivery was masked by mode (ADR-0070), chrome windowing was select-only, and constructors retracted the mode to open editors. ADR-0251 (screen chrome always windowed and interactive) and ADR-0252 (delivery unmasked — buttons fire, fields take keys, sliders arm in both modes) removed those reasons one by one, and the constructor/opener retracts are gone ("no constructor or opener retracts `ui.screen.mode` any longer"). What remains is a short inventory, verified by grep across vocabulary, machinery, and shell at triage:

- **Deliberate writers** — the inspector toggle row's two dispatch clauses (`browse`/`select` → `ui.screen.mode.set`, `mnt/demo.mnt`) and the typed command itself, used by goals, buttons, and tests.
- **The incidental writer** — the spring-loaded select (ADR-0084): holding Control machinery-executes `ui.screen.spring.hold`, releasing runs `ui.screen.spring.release` — a mode flip per keystroke, owned via the `ui.screen.spring` marker so a hand-set mode survives the chord. Its wiring spans `spring_select` in `src/runtime.rs`, the `ment_spring_select` ABI export in `src/web.rs`, the worker's `{type:'spring'}` message, the client's `springHeld` chord state (keydown/keyup/blur in `web/client.js`), and the canvas `contextmenu` suppression added for the chord's macOS ctrl-click.

The owner's triage stance: with delivery and posture no longer mode-gated, few interactions should still change the tool, and the survivors that do it as a side effect should be eliminated — not audited into legitimacy.

## Decisions already made at triage (do not relitigate)

- **The end state is two deliberate writers.** At close, the only code paths that write `ui.screen.mode` are the palette toggle and the typed command. Each elimination is argued once, in the reserved range's record, and lands as an amendment to the ADR that introduced it.
- **The audit is the record.** The ADR enumerates every writer and interaction path (vocabulary commands, the machinery seam, shell chords, driver paths, opener/constructor flows), classifies each deliberate or incidental, and states the disposition. The triage grep is the starting inventory, not the evidence: the workstream re-derives it and pins it with a test where cheap.
- **The spring is the test case, and elimination is the lean.** A held modifier renting select mode is the one writer left that changes the tool without the user naming the tool. The ADR weighs the cost of losing it — after elimination, select gestures (board bars/rings, press-select, move/resize, tearing) require the palette's toggle row until another affordance lands — and decides with that cost named. The owner's lean is eliminate; if the ADR argues the cost is unacceptable, the spring stays with its ownership-marker contract intact and the item closes as "audit complete, no elimination".
- **The mode datum's own retirement is out of scope.** Deleting the modes entirely is #f36b34a6b9c6, decided after #1014f622dab4's multi-select is shaped. This workstream changes who writes the mode, never whether the mode exists.
- **Stale prose is amended, not silently left.** ADR-0084's consequence bullet describing the ADR-0082 create handoff retracting the mode mid-hold describes a behavior ADR-0252 retired ("creates no longer retract the mode, so a held spring survives a create"); the record annotates it.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The writer inventory and its evidence.** The complete list of `ui.screen.mode` writes: the toggle clauses, `ui.screen.mode.set`'s batch, `ui.screen.spring.hold`/`release`'s batches, and the confirmation that no constructor, opener, driver, or demo flow writes the attr (the ADR-0252 claim verified in code, not cited). Test fixtures' setup transacts are excluded as test scaffolding.
- **The spring's disposition and mechanics.** If eliminated: the vocabulary entries (`ui.screen.spring`, `.hold`, `.release`) and their tests leave `mnt/stdlib/ui.mnt`; `spring_select` and its runtime tests leave `src/runtime.rs`; the ABI export leaves `src/web.rs`; the worker message leaves `web/worker.js`; the chord state, the keydown/keyup/blur wiring, and the `contextmenu` suppression (spring-only rationale — decide whether canvas context-menu suppression stays for its own sake or reverts) leave `web/client.js`; the spring coverage in `web/e2e/boot-input.cjs` re-points. **The removal policy needs its own decision**: the boot freshness probe requires `ui.screen.spring.hold` to resolve (`src/runtime.rs`), so entry removal forces a probe edit, and — more sharply — what an existing session whose log carries stamped spring commands does once the entries no longer resolve (a version-gated re-land, the ADR-0078 pattern, or another answer). If the spring stays, the ADR records the reclassification and the item closes with no code change beyond prose.
- **Amendment surface.** ADR-0084's status (Superseded by the new record if eliminated; an amended annotation if kept); the ADR-0070 relationship (none expected — the mode's contract is untouched); `docs/browser.md`'s spring paragraph and shell-chords row; DESIGN.md's ADR index.
- **What arms select gestures afterward.** If the spring goes, the answer recorded is "the palette toggle, for now", with the named future home (#f36b34a6b9c6's chord escape and #1014f622dab4's multi-select) — not a replacement affordance built here.

## Slices

1. **ADR: the audit record** — the re-derived writer inventory and classification; the spring's disposition with the select-gesture cost named; the removal policy (probe, stamps-in-logs, re-land gate) or the keep rationale; the stale ADR-0084 consequence annotation; the amendments directed.
2. **Landing** — per the record: vocabulary, seam, ABI, worker, client, e2e, and probe changes with tests (the runtime `spring_select` test suite goes with it; a probe/re-land test if the version gate lands); `bin/build-dist` + `node web/smoke-node.cjs` from this slice on (`src/runtime.rs` and `web/` both change).
3. **Docs + closeout** — ADR-0084 status/amendment, `docs/browser.md`'s spring paragraph and shell-chords row, DESIGN.md's index rows, backlog drain (#35a5c45e9cac closes if the elimination landed, carries remainders otherwise; #f36b34a6b9c6's premise updated — the spring it escapes via is gone or reclassified); full gates; golden drift check (expected byte-identical — the spring paints nothing of its own; verify).

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Slice 2 touches `src/runtime.rs` and `web/`, so `bin/build-dist` + `node web/smoke-node.cjs` apply from slice 2 on, and the touched e2e probe (`node web/e2e/boot-input.cjs`) re-runs because the client chord changed. Golden drift is expected to be none; reconcile at closeout.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for the reserved range; backlog drain recorded (#35a5c45e9cac, #f36b34a6b9c6).
- `docs/browser.md` — the spring-loaded select paragraph and the shell-chords row.
- `docs/adr/0084-spring-select.md` — status/amendment per the record.
- `mnt/stdlib/ui.mnt` — the spring entries removed (or kept, per the record). `src/runtime.rs` — `spring_select`, its tests, the probe line. `src/web.rs` — the ABI export. `web/client.js`, `web/worker.js`, `web/e2e/boot-input.cjs` — chord wiring per the record.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/mode-audit.md` is this charter (status recorded at merge).
