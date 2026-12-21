# Workstream: scroll-experience

Charter (seeded from triage in the primary workspace): land the five deferred remainders of [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md) — thumb dragging, drag-to-scroll, view-intercepted scroll, per-region offsets, and line-quantized wheel feel. The standard scroll vocabulary itself is built and accepted (ADRs 0279–0282 and 0300–0302); these five were explicitly left as reopen conditions, so each gets one reserved ADR (0317–0321) before code. The interleaved-sections seam (ADRs 0310–0312) and the consumer migrations are landed, so no prerequisite work remains. The item closes only if all five land; a partial landing narrows its remainder list and leaves it open.

## Problem

The standard inner-scroll machinery works, but its v1 deliberately stopped short of five things users now hit:

- The proportional thumbs are capture-nothing and static ([ADR-0280](../adr/0280-the-scroll-thumb.md) decision 4, as amended for the horizontal axis). A long roster shows a thumb that reports position but cannot be grabbed to scrub; dragging it is a press on a section that currently routes nothing.
- Wheel is the only gesture ([ADR-0279](../adr/0279-the-morph-scroll-offset.md) decision 3). A drag beginning on armed content is a view event, so there is no way to grab and pull a long list; drag-to-scroll needs a press-routing story of its own.
- Views never see a scroll commit and never write the offset. A view that wants infinite-load-style behavior has no seam to capture `scrolled` and no way to turn it into a command; the driver claims every commit on an armed section ([ADR-0281](../adr/0281-wheel-plumbing-and-extent.md) decision 5).
- One offset per morph ([ADR-0279](../adr/0279-the-morph-scroll-offset.md) decision 1). A morph with two independent scroll regions cannot express two positions; the standard attr has no region key and the driver's section→morph table is one-to-one.
- Wheel offsets are pixels, and the multiline walk shows a partial line at the top through the floor rule ([ADR-0279](../adr/0279-the-morph-scroll-offset.md) decision 8). A field that wants per-line snapping has no opt-in, and the caret-follow reveal writes raw pixels.

These are the exact remainders named by [ADR-0279](../adr/0279-the-morph-scroll-offset.md)'s follow-up work, [ADR-0280](../adr/0280-the-scroll-thumb.md)'s amendment, and [ADR-0300](../adr/0300-standard-scroll-consumer-contract.md)'s follow-ups. Nothing here reopens board/embed panning ([ADR-0055](../adr/0055-board-plane-viewport-pan.md), [ADR-0258](../adr/0258-pan-scroll-slack.md), [ADR-0104](../adr/0104-the-embed.md)) or the accepted consumer contracts.

## Decisions already made at triage (do not relitigate)

- **The standard stays standard.** `ui.morph.scroll(point)`, `ui.section.scrolling()`, the derived-extent walk, the no-slack `max(0, extent − viewport)` clamp, `ui.morph.scroll.reveal`, the provisional wheel paint with a 150 ms settle, and the per-axis outset thumbs are the substrate. Only a remainder ADR may change their shape, and only for the remainder it owns.
- **Scroll is database state.** No browser-local scroll state is introduced; every write rides a committing event/command transaction ([ADR-0055](../adr/0055-board-plane-viewport-pan.md), [ADR-0279](../adr/0279-the-morph-scroll-offset.md) decision 1). The compositor's provisional delta stays paint-time and invisible to hit-testing.
- **The board plane and embed viewport keep their own regime.** `ui.screen.origin`, ADR-0258's half-viewport slack, and `ui.board.viewport` are untouched; no inner-scroll gesture generalizes to them.
- **No new style entities.** The thumbs keep `ui.style.bar.tint`/`.tone` in the shadow L's outset strips ([ADR-0280](../adr/0280-the-scroll-thumb.md) decision 1 and its amendment), including for any new grab affordance.
- **No motion or overscroll.** Momentum, elastic overscroll, fade-at-rest, and thumb animation stay out of scope ([ADR-0258](../adr/0258-pan-scroll-slack.md), [ADR-0279](../adr/0279-the-morph-scroll-offset.md) decision 7). A minimum hit target for a draggable thumb is a gesture-arithmetic question for ADR-0317, not a reopening of ADR-0258.
- **Accepted ADR prose is append-only.** Amend ADR-0279–0282, 0300–0302, and the press-routing records (0052/0070/0252) by pointer from the reserved-range ADRs; never rewrite their accepted text.
- **The in-flight `selection` workstream owns press and modifier semantics.** Its ADRs 0313–0316 decide the marquee, the shift modifier, and selection-level fan-out; this workstream's gesture slices must rebase onto them and honor ADR-0252's press-for-chrome / release-inside-for-body timing. Do not edit its charter or design its state model here.
- **The backlog item's status follows the landing.** Close `#18125cab0e0a` only when all five remainders are gone; otherwise shrink its list and keep it open. New deferrals minted here are separate hash-addressed items with DESIGN index rows.

## ADR questions (decide in ADRs 0317–0321, don't relitigate the substrate)

- **Thumb dragging (0317).** Which capture members the thumb section gains and where its grab/owner entry lives, given it is currently capture-nothing and participates in both axes ([ADR-0280](../adr/0280-the-scroll-thumb.md) decision 4 as amended); whether scrubbing commits one `ui.event.scrolled` on settle under the pure-local precedent or rides the slider's `slid` shape; the pixel→offset arithmetic along each outset track, including a minimum grab target for fractional thumbs and the max-offset alignment; whether a thumb press selects the morph under ADR-0252's chrome-arm rule; how a drag interacts with the nested-armed wheel route and with selection's marquee/modifier; pointer-capture conflicts with the frame's `pointer.down` grab; and the golden/e2e pins for the new gesture.
- **Drag-to-scroll (0318).** Who receives a press that begins on armed content when the section also hosts view handlers (text selection, cell drag, picker click, marquee); whether the arm is a capture member, a mode-gated machinery arm, or a modifier/middle-button gesture; how the provisional paint and settle commit mirror the wheel path without a second gesture machine; arbitration between a content drag and selection's body-release-inside select ([ADR-0252](../adr/0252-interactive-delivery.md) decision 3 and ADR-0313–0316); nested-region routing and fall-through to embed/board pan; and the probe corpus that proves view-bound drags still reach their handlers.
- **View-intercepted scroll (0319).** Whether views may add `ui.event.scrolled` to a capture set and what payload they receive; how the driver decides between claiming the commit for `ui.morph.scroll` and delivering it to the view; what command a view commits for infinite-load-style behavior and where that vocabulary lives (standard vs demo-specific); whether an intercepted commit still applies the no-slack clamp or leaves the offset untouched; behavior on nested armed sections and on fitted sections; and the tests that pin both the intercepted and fall-through paths. The infinite-load feature itself is not built — only the interception seam and one executable exhibit.
- **Per-region offsets (0320).** The state shape for more than one scroll region in a morph (keyed attr membership vs a new attr, and how a region is named stably across re-renders); compatibility for today's single-region consumers, whose unkeyed reads must keep working; the driver/wire side table's keying beyond one section→morph pair; which pure helper signatures change (`ui.morph.scroll.reveal`, the no-slack clamp); thumb emission and hit-test mapping per region; which existing consumers migrate and which stay on the default region; and the executable two-region exhibit that proves independent positions. The extent walk and no-auto-clamp rule stand unless this ADR says otherwise for a keyed region.
- **Line-quantized wheel feel (0321).** Whether snapping is a field-local opt-in or a standard wheel rule; the exact pixel↔line conversion against the multiline layout walk's `lh` and the floor rule ([ADR-0279](../adr/0279-the-morph-scroll-offset.md) decision 8); interaction with caret-follow's `ui.morph.scroll.reveal` write and the driver's clamp so the two writers still agree; whether `ui.input.scroll()`'s unit or the extent spacer changes; and the goldens and `.mnt` view tests that re-pin. Non-text consumers keep pixel wheel feel.

## Slices

1. **ADRs 0317–0321** — land the reserved-range ADRs resolving the five question groups above, including their DESIGN.md index rows and append-only amendment pointers in the same edits. No code, stdlib, demo, or test changes in this slice.
2. **Per-region offset state and routing** — the ADR-0320 attr/wire/driver shape, keyed section→morph table, reveal/clamp helpers, and the two-region exhibit; migrate only the consumers the ADR names, with unkeyed single-region reads unchanged. `.mnt` tests and driver/wire round-trips pin the keyed state.
3. **View-intercepted scroll** — the ADR-0319 capture/payload/driver decision, the intercept command and its one exhibit, nested routing, and tests for both intercepted and fall-through commits.
4. **Thumb dragging and drag-to-scroll** — the ADR-0317/0318 capture sets, grab/owner entries, scrub and drag arithmetic, settle commits, golden re-blesses, wasm rebuild, `node web/smoke-node.cjs`, and browser e2e probes for scrubbing, content drag, and the view-handler fall-through. Rebase onto `selection`'s landed press/modifier semantics before this slice merges.
5. **Line-quantized feel, docs, backlog, closeout** — the ADR-0321 field opt-in and re-pinned multiline tests; sync `docs/browser.md`, `docs/stdlib.md`, and `docs/DESIGN.md`; apply the amendment pointers; narrow or close `#18125cab0e0a` per its final remainder list and mint any newly discovered deferrals with index rows; run the full gates; record this charter's status at merge.

## Out of scope

- Momentum, elastic overscroll, fade-at-rest, animated scrolling, and general scroll physics beyond the clamp.
- Reopening the board/embed pan regime, `ui.screen.origin`'s slack, or `ui.board.viewport`; converting `ui.board` into an armed scrolling view.
- A new `ui.style.thumb.*` family or any chrome restyling beyond the bar tint/tone key the thumbs already use.
- Re-virtualizing history, reworking picker column packing, or rewriting the ADR-0300 consumer contracts except where ADR-0320's keyed state requires a named migration.
- Building an infinite-load feature; ADR-0319 lands only the interception seam and one executable exhibit.
- Selection's marquee, shift-toggle, fan-out, or tear-off model; the `selection` workstream owns those (ADRs 0313–0316).
- The slideshow deck row list and `#9ea9e3f075cb` slideshow polish; both remain their own items.
- Rewriting accepted ADR prose beyond append-only pointers, and editing `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. Screenshot goldens drift only where ADR-0317/0318/0321 pin a re-bless; every other golden stays byte-identical. The capture/wire changes require `./web/build.sh`, `node web/smoke-node.cjs`, and the ADR-pinned e2e rows for thumb drag, content drag, and interception fall-through. `.mnt` doc-example drift and the lint corpus stay green.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for 0317–0321; the `#18125cab0e0a` index row updated or removed with its closeout, plus rows for any newly minted deferrals.
- `docs/browser.md` — the standard-scroll paragraph's thumb/gesture/interception prose, the consumer conventions, and the remainder pointer.
- `docs/stdlib.md` — the standard scroll vocabulary summary where ADRs 0319/0320 change it; the multiline field's scroll note where ADR-0321 changes it.
- `mnt/stdlib/ui.mnt` — the `ui.morph.scroll`/`ui.section.scrolling` docs and any keyed or intercept vocabulary, capture members, and pure helpers the ADRs decide; `mnt/demo.mnt` — the two-region, intercept, and drag exhibits the ADRs pin.
- `src/runtime.rs`, `src/reconcile.rs`, `src/render/*`, `src/wire.rs`, and `web/` — keyed scroll state, section→morph routing, grab/owner entries, compositor paint and hit-test translation, and the client gesture states.
- Append-only amendment pointers on `docs/adr/0052-capture-set-event-vocabulary.md`, `0070-interaction-modes.md`, `0252-interactive-delivery.md`, `0279-the-morph-scroll-offset.md`, `0280-the-scroll-thumb.md`, `0281-wheel-plumbing-and-extent.md`, `0282-the-picker-roster.md`, and `0300`–`0302`.
- `docs/backlog/18125cab0e0a-inner-scrolling-experience.md` — remainder list narrowed or item closed; new deferrals minted as hash-addressed items with index rows.
- `docs/workstreams/scroll-experience.md` is this charter (status recorded at merge). Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.

Status: merged into main on 2026-12-21.
