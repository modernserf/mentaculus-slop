# Workstream: tear-off-landing

Charter (seeded from triage in the primary workspace — backlog #e7bcceeafbdd's refinements with the placement policy settled in the triage pass): land tear-offs where the gesture points — the screen layer as the default landing, board landings only through explicit targets — and give the ghost and spawn a source-sized sizing policy.

## Problem

A tear-off drag today lands by ADR-0142's release rule: the deepest containing morph frame wins, embed windows without a drop clause structurally mount one level down, every other frame declines — and a release over no frame spawns on the presented board. Two deferred refinements remain from the doc-browser charter. First, the ghost and spawn take the stamped section's bounds, so a doc link tears off as a line-height sliver rather than a readable card. Second, the drag path has no screen-layer landing (ADR-0202 gave the _click_ path screen placement; the drag never got it) — so torn content seeds the presented board by default, a surface whose items are authored board content, while the natural lift-out gesture cannot land where the pointer is.

## Decisions already made at triage (do not relitigate)

- **Boards are no longer a tear-off landing surface.** The no-frame release spawns screen-parented at the ghost's released top-left; root coordinates are already screen coordinates, so no position conversion exists. A tear-off is the lift-out gesture; getting torn content onto a board is put's job (ADR-0134) — the flow is tear, then put, two gestures, each telling the user where things land. ADR-0142's "a release over no frame spawns on the presented board" is amended.
- **Decline falls through to the screen spawn (amended post-triage by review).** A release over a declining frame — chrome, a plain morph without a clause, a clause that declines — now falls through to the screen-parented spawn at the ghost's released top-left, exactly like the no-frame case, so a tear-off never dead-ends; ADR-0277's amendment records it. Embed structural mounts and accepting drop clauses — the board targets — are untouched, as is the cycle-degraded embed's structural no-spawn rule (it lands on the screen layer).
- **`ui.morph.spawn`'s parent slot widens to `union(ui.board(), ui.screen(), ui.morph())`** — `ui.morph.parent`'s own declared union, matching `ui.morph.create`'s widening (ADR-0180). Not a `db.schema.extends` container family: a new `ui.parent()` schema with extends edges from the three families is global graph state (receiver-head matching, `type.check` call sites, the requiredness and conflict scans all traverse it) justified by one slot, and forks the vocabulary's existing name for the set; parked as backlog #30e845d3b2a4 (reopens when the set wants to be open or a second any-parent consumer appears). The "keeps neither" prose in spawn's doc is amended; a screen-parented spawn keeps spawn's no-selection posture — content, not a subject.
- **The ghost grows to the spawn rect at grab.** ADR-0142 decision 6's honesty line — the ghost's size is the written size, so spawn truthfully lands what the drag showed — survives: the drag previews the landing. The grown ghost re-anchors around the pointer, and the spawned morph lands at the ghost's released top-left; the ADR records the exact anchor arithmetic.
- **The spawn size is policy data with a fallback chain**: a view-declared natural tear-off size (a new optional view attr — the per-(value, view) default, so every stamp site need not repeat the same number), overridable per stamp (an optional size on the `ui.section.drag` bundle), falling back to the stamped section bounds (today's behavior). ADR-0141's render-declares-what-tearing-produces survives — the size is render data, computed in the pure render like the value and view already are.
- **Adoption**: the machinery and policy land for every stamp; doc links adopt the view-declared size first (the motivating case — a line-height sliver becomes a reading-sized `db.doc.view` card); the palette/theme swatches, the color editor swatch, and `demo.db.entity.table` cells adopt a declared size or keep bounds opportunistically in the demo slice.
- **Out of scope**: accept/decline cues (the gesture-feedback line, per ADR-0142's recorded v1 honesty), move semantics (copy semantics continues; option-drag source retraction waits for a consumer), zero-delta release suppression (unchanged), put's resolution (ADR-0134 untouched), the inspector-cell gestures (#d384d594a0c4) and the editable entity table (#789314146e4e) — downstream consumers of the landing rule, not built here.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **ADR: the landing policy** — the release-rule amendment's exact statement (screen default, board targets only, decline-stays-decline), the spawn parent-union widening (shape, doc, and test changes), the screen-spawn position rule, the no-selection posture confirmation, and the honesty line's amended wording.
- **ADR: the sizing policy** — the view-declared size attr's name, type, and placement beside the view clauses; the per-stamp override's shape in the `ui.section.drag` bundle; the fallback chain's precedence; the ghost-grow anchor arithmetic; the consumer adoption table.

## Slices

1. **ADR + vocabulary + machinery: the landing policy** — spawn's slot widened to the union; the release rule amended (no-frame screen spawn at the ghost's released top-left); the driver release-path change; driver tests through the real delivery path: the presented board unreachable by tear-off, screen spawn lands and renders, embed mounts and clause acceptances unchanged, decline-stays-decline over chrome and plain morphs.
2. **ADR + vocabulary + machinery: the sizing policy** — the view-declared size attr, the stamp override, the fallback chain, the ghost-grow machinery and anchor rule; tests (ghost grows at grab, spawn writes the policy size, bounds fallback where nothing is declared).
3. **Consumers** — doc links adopt the reading-sized card; the demo's other tear stamps reviewed (adopt or keep); goldens re-blessed where ghosts or spawned sizes changed.
4. **Docs + drain** — `docs/browser.md`'s tear-off prose (the landing policy, the sizing chain, the ghost-grow); ADR-0141/0142 amendment notes; backlog drain: #e7bcceeafbdd closed or its remainder recorded, #d384d594a0c4's dependency note updated, #30e845d3b2a4 confirmed dormant.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines for the ADRs landed from the reserved range; backlog index sync.
- `docs/browser.md` — the tear-off paragraph's landing and sizing prose.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or other workstreams' charters.

Status: merged into main on 2026-12-20.
