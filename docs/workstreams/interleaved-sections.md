# Workstream: interleaved-sections

Charter (seeded from triage in the primary workspace): implement [#9b28019e3007](../backlog/9b28019e3007-interleaved-sections.md) — lift the "primitives precede child sections" authoring constraint so a section's `children` list is exact painter's order, and close the "7.9 paint-order refinement" that [ADR-0051](../adr/0051-deployment-browser-hosted-core.md) delegates to the reconciler diff-half. The goal is decided; the protocol, delta, and routing mechanism is not, so ADRs 0310–0312 settle that before code. The named consumers — [#9ea9e3f075cb](../backlog/9ea9e3f075cb-slideshow-polish.md)'s deck row list and [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md)'s slideshow follow-up — stay open and unstarted here.

## Problem

The authoring value already carries the order: `ui.section(props, children)` is one ordered child list of primitives and sections. Both static emitters reject a primitive after a section ([src/emit.rs](../../src/emit.rs), [src/reconcile.rs](../../src/reconcile.rs)), and two "primitives must precede" tests pin the rejection. The reason is the seam, not the tree: the compositor paints a section's own draw-op list first and then `Section.children` in list order ([src/render/mod.rs](../../src/render/mod.rs)), while `Message::Draw` replaces the whole op list, `UpsertSection` carries only section children, and `ReorderChildren` reorders sections ([src/render/scene.rs](../../src/render/scene.rs), [src/wire.rs](../../src/wire.rs)). The reconciler's shadow already stores both node kinds in one `Vec<ShadowNode>` in tree order, but emits them on separate paths and counts section ids by a section-only counter.

[ADR-0010](../adr/0010-ui-protocol.md) decision 2 pins painter's order and topmost-first routing; [ADR-0051](../adr/0051-deployment-browser-hosted-core.md) names 7.9's paint-order refinement as work owned by the reconciler diff-half; [ADR-0097](../adr/0097-incremental-client-paint.md) lists the current message ingresses for dirty-rect repaint. No ADR chooses how interleaved order crosses the wire, so implementing by simply deleting the checks would fork the compositor, the delta log, and the browser replay.

Interleaving also makes section paths load-bearing. The compositor's `Section.children` vector and the reconciler's `sec_i` count sections only, while the published clauses walk the raw children list: `ui.route.at`, `ui.route.hit.children`/`.walk`, `ui.route.origin.at`, and `ui.route.bar_for_frame`'s `idx + 1` pairing ([mnt/stdlib/ui.mnt](../../mnt/stdlib/ui.mnt)). Today's constraint keeps most trees unambiguous; a later primitive shifts every raw index after it, so [ADR-0067](../adr/0067-routing-publication.md)'s differential claim must be re-proven over interleaved trees.

## Decisions already made at triage (do not relitigate)

- **The goal is exact painter's order within a section.** A primitive after a child section paints over that section's subtree; a primitive before it paints under. No z-index, no new `ui.section` prop, no new view or gesture vocabulary. Primitives remain anonymous, capture nothing, and stay invisible to routing and focus ([ADR-0010](../adr/0010-ui-protocol.md), [ADR-0052](../adr/0052-capture-set-event-vocabulary.md)).
- **The tree spelling does not change.** `ui.section(props, children)` already expresses the order; this workstream changes emission, reconciliation, the message/wire shape, the compositor walk, and routing-path alignment — not the language syntax or the value shape.
- **Well-ordered trees keep their meaning.** Existing emissions, section ids, paths, and goldens must stay equivalent; interleaving is additive. Any golden drift is a defect to investigate, not a re-bless (the ADRs pin the exact compatibility claim).
- **The route corpus is fixture-only.** ADR-0309 closed the demo-tree exception and gave `src/test_fixtures.mnt` a route board and roster; new interleaved differential cases go there, not in demo content. ADR-0170/ADR-0171's layer policy stands.
- **No consumer UI lands here.** The slideshow row list and picker/scroll follow-ups keep their own items; this workstream delivers the seam they need. No demo view is converted to interleaving.
- **Accepted ADRs stay append-only.** Amend ADR-0010, ADR-0051, ADR-0054, ADR-0067, and ADR-0097 with pointers from the reserved-range ADRs; do not rewrite their prose.
- **Close the item only at the end.** [#9b28019e3007](../backlog/9b28019e3007-interleaved-sections.md) stays open through the workstream; its file and DESIGN index row go away in the closeout slice.

## ADR questions (decide in ADRs 0310–0312, don't relitigate the lean)

- **The paint-order protocol (0310).** Decide how mixed draw/section order crosses the seam: a child-referencing draw op, an ordered paint-list message, or another shape — and what happens to `Draw`'s replace-whole semantics, `UpsertSection`, and `ReorderChildren` on well-ordered emissions. Pin the compositor's single ordered walk against every paint-time override in play (scrolled translation, step-phase child selection, press chrome, caret hoist after the subtree, cycle/stencil draw substitutions), the ADR-0097 dirty-rect ingresses and native/browser replay equivalence, and the append-only amendment text for ADR-0010/0051/0097.
- **Section identity and routing (0311).** Decide the path contract: section-only indices (matching the compositor and the reconciler's `sec_i`) versus all-child indices, and align every clause that descends or pairs by index — `ui.route.at`, `ui.route.hit.children`/`.walk`, `ui.route.origin.at`, `ui.route.bar_for_frame` — plus the driver owner tables from ADR-0057/ADR-0260. Decide mixed-child delta shapes: how a primitive crossing a section is emitted, what counts as a pure permutation now, and how first-emission ids stay identical to the static emitter. Pin the interleaved additions to ADR-0067's differential corpus and the ADR-0194 counter budget.
- **Tests, docs, and closeout (0312).** Decide where the rejection disappears and the acceptance tests land (both `src/emit.rs` and `src/reconcile.rs`, with delta-vs-fresh paint equivalence for a primitive moved across a section). Pin the exact `docs/browser.md` edits to the authoring-constraint sentence in the Composition and Ids/deltas paragraphs, the amendment pointers on ADR-0054/0067, the browser verification level (wasm rebuild, `web/smoke-node.cjs`, any e2e row), and the notes left on the two downstream backlog items. Record the rule that interleaving is exercised in fixture/driver tests only in this workstream.

## Slices

1. **ADRs 0310–0312** — land the reserved-range ADRs resolving the three question groups above, including their DESIGN.md index rows in the same edits. No code, stdlib, fixture, or test changes in this slice.
2. **Protocol and compositor seam** — implement the ADR-decided ordered paint representation in `src/render/scene.rs`, `src/render/mod.rs`, and `src/wire.rs`; keep well-ordered logs and goldens equivalent; rebuild the wasm core and run the browser smoke path. The authoring rejection stays until slice 3.
3. **Reconciler, routing, and corpus** — remove the rejection in both emitters, implement mixed-child delta emission with the ADR-0311 permutation/id rules, align the route clauses' path indices, and add interleaved fixture trees to the route-publication corpus with ADR-0194 counters intact. Prove delta-vs-fresh paint equivalence and clause-vs-compositor agreement on every interleaved case.
4. **Docs and closeout** — apply the ADR amendments, update `docs/browser.md`, run all gates, confirm goldens byte-identical, close [#9b28019e3007](../backlog/9b28019e3007-interleaved-sections.md) (file and index row), leave the downstream items open with landing notes, mint any newly discovered deferrals, and record this charter's status at merge.

## Out of scope

- The slideshow deck row list, picker/sliding-follow-up migrations, and any other consumer view conversion; both downstream backlog items remain open.
- Z-order/stacking attributes, new section props or capture semantics for primitives, focus or selection on draw ops, and changes to the morph z-order question in [#995be649093f](../backlog/995be649093f-morph-z-order.md).
- Language syntax or `ui.section` value-shape changes, and vocabulary renames in `mnt/stdlib/*.mnt` or `mnt/demo.mnt`.
- Rewriting accepted ADR prose beyond append-only amendment pointers; re-blessing goldens without an explicit ADR decision.
- Editing `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Screenshot goldens must stay byte-identical and ADR-0194's work counters stay in the ordinary test run. Because the message/wire shape changes, rebuild with `./web/build.sh` and run `node web/smoke-node.cjs`; run any browser e2e rows the ADRs require.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for 0310–0312 (added with their ADRs) and the backlog index row removal at closeout.
- `docs/browser.md` — the authoring-constraint sentence in Composition and the ids/deltas paragraph; no new section vocabulary prose unless an ADR adds it.
- `docs/adr/0010-ui-protocol.md`, `0051-deployment-browser-hosted-core.md`, `0054-view-runtime-morph-presentation.md`, `0067-routing-publication.md`, and `0097-incremental-client-paint.md` — append-only amendment pointers from the reserved-range ADRs.
- `src/render/scene.rs`, `src/render/mod.rs`, `src/reconcile.rs`, `src/emit.rs`, `src/wire.rs` — ordered paint representation, compositor walk, delta rules, wire shape, and lifted rejection with its tests.
- `mnt/stdlib/ui.mnt` and `src/test_fixtures.mnt` / `src/render/mod.rs`'s route publication — path-clause alignment and the fixture-only interleaved differential cases.
- `web/client.js` and the rebuilt `web/mentaculus_core.wasm` only if the ADR-decided message shape reaches the browser shell (`./web/build.sh` writes the wasm artifact; `dist/` is a deployment copy).
- `docs/backlog/9b28019e3007-interleaved-sections.md` — closed at landing (file deleted, index row removed); `9ea9e3f075cb` and `18125cab0e0a` stay open with landing notes; newly discovered deferrals minted as hash-addressed items with index rows.
- `docs/workstreams/interleaved-sections.md` is this charter (status recorded at merge). Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.

Status: merged into main on 2026-12-21.
