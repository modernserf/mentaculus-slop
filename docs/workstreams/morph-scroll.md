# Workstream: morph-scroll

Charter (seeded from triage in the primary workspace): the **standard morph scroll offset** — `ui.morph.scroll`, the armed scrolling section, machinery's pure-local wheel commit, the outset-band thumb — plus the consumers ADR-0279 sequences: the multiline field's absorption, `db.tx.history.view` virtualization, and the `ui.picker` roster. The design is fully decided in [ADR-0279](../adr/0279-the-morph-scroll-offset.md); the slices below implement its decisions and do not relitigate them.

## Problem

Inner-scrolling regions have been deferred since ADR-0055; every non-plane surface just clips. The pressure points: `db.tx.history.view` renders only the newest rows that fit its morph (the ADR-0207 amendment exists because rendering the whole stamped log was too slow — virtualization wants an offset to read); a `ui.picker` roster taller than its viewport shows only its first rows until the board pans; the multiline field carries a deliberately field-local scroll param (`string.editor.scroll`, ADR-0248) that predates and now yields to the standard; the slideshow deck editor clips long decks. Wheel over anything that is not the plane or an embed pans the board, so there is no way to scroll a long morph in place.

## Decisions already made at triage (do not relitigate)

All arithmetic and rejected alternatives are in [ADR-0279](../adr/0279-the-morph-scroll-offset.md); the one-line shapes:

- **Offset**: `ui.morph.scroll(point)` — one standard attr per morph, logical pixels in the armed section's content space, absent reads (0, 0); DB state, no browser-local state, no per-view param.
- **Arm**: `ui.section.scrolling()` prop on the section whose children translate by the offset and clip at the frame — the ADR-0176 slider shape (opt-in prop, not a capture member; the commit is machinery's). One armed section per morph in v1.
- **Gesture**: wheel over an armed section is pure-local — provisional paint-time offset, one `ui.event.scrolled(offset)` commit on settle, driver-handled with a retract-carried `ui.morph.scroll` write. Wheel only; drag-to-scroll is deferred. Views never receive per-move events and never write the attr.
- **Clamp**: extent derived from the stamped tree (the `ui.section.extent`/fit-pass measurement precedent), ceiling `max(0, extent − viewport)` per axis — **no ADR-0258 slack inside morph frames** — no auto-clamp on shrink.
- **Reveal**: `ui.morph.scroll.reveal(out, current, top, bottom, viewport)` is the shared pure scroll-into-view helper; committing commands clamp with the decision 4 formula and write retract-carried.
- **Routing**: innermost armed section wins; an armed section whose extent fits its viewport captures nothing (wheel falls through to embed/board pan as today). Embeds recurse.
- **Thumb**: machinery-painted, proportional, capture-nothing, in the right-edge outset band over the ADR-0260 shadow L; both modes; not draggable in v1; stepped deltas, no animation.
- **Field absorption**: `string.editor.scroll` and `ui.field.multiline.clamp_scroll` retire; the walk re-pins to pixel y (`first visible line = floor(y / lh)`, paint and hit-test translate by the raw offset); caret-follow and the wheel are two writers of one attr; Commit/Reset retract the attr; ADR-0248 is amended.
- **Consumer order**: history view virtualization first (supersedes the newest-rows-only amendment, ADR-0207 amended), then the picker roster, then (after #9b28019e3007 lands elsewhere) the deck list.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the leans)

- **Thumb style vocabulary**: reuse `ui.style.bar.tint`/`.tone` versus new `ui.style.thumb.*` entities; the exact band geometry in outset coordinates.
- **Wheel plumbing**: client-side provisional accumulation (delta mode conversion, settle timing) mirroring the existing pan gesture; whether any of it rises to a recorded decision or stays implementation.
- **Extent measurement seam**: reuse `ui.section.extent.walk` versus a driver-internal bounding walk over the armed subtree; where the per-gesture measurement caches, if it does.
- **The picker's fixed-chrome case**: whether `ui.picker` renders any header above the armed roster and how the marked row's reveal interacts with mount — the first consumer with chrome beside the scrolling region.

## Slices

1. **Vocabulary** — the stdlib entries: `ui.morph.scroll(point)` attr, `ui.section.scrolling()` prop, `ui.morph.scroll.reveal` helper; glossary docs and executable tests; no machinery yet.
2. **Machinery** — extent derivation and clamp at assembly/gesture time; the driver's `scrolled` handling writing `ui.morph.scroll`; innermost-armed routing with fitted fall-through; the client's provisional wheel paint and commit; runtime and e2e tests (scroll probes re-pin where wheel behavior changes).
3. **Thumb** — the capture-nothing proportional thumb section in the outset band, both modes, tint/tone split; screen goldens re-bless.
4. **String editor migration** — the multiline preset arms its section; the walk re-pins to pixel offsets across paint, hit-test, and caret; `string.editor.scroll` and `clamp_scroll` retire with their tests migrated; `ui.input.scroll`'s doc re-pins to pixel y; Commit/Reset retract the attr; ADR-0248 amendment pointer.
5. **History view virtualization** — `db.tx.history.view` reads the offset and lays the offset window; `db.query.row_at` maps clicks through the same offset; opening reveals row 0 through the reveal helper; ADR-0207 amendment pointer.
6. **Picker roster** — `ui.picker` arms its roster; overflowing rosters scroll and mount with the marked row revealed; resolves #9ea9e3f075cb's picker bullet (note recorded there at merge).
7. **Docs, backlog, closeout** — `docs/browser.md` (pan/scroll, routing, the field's wheel capture), `docs/stdlib.md`, `docs/DESIGN.md` sync; #18125cab0e0a's remainder list confirmed current; charter status recorded at merge.

## Out of scope

- The slideshow deck editor's row list — blocked by #9b28019e3007 (interleaved sections); stays with [#9ea9e3f075cb](../backlog/9ea9e3f075cb-slideshow-polish.md).
- The REPL transcript and inspector extension band migrations — candidate later consumers, not sequenced here.
- Thumb dragging, drag-to-scroll, view-intercepted scroll, per-region offsets, line-quantized wheel feel — [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md) remainders.
- Momentum and elastic overscroll (ADR-0258's standing out-of-scope), horizontal scrolling in text fields, scrollbar-drag as a v1 affordance.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, `cargo run --quiet -- format --check mnt/stdlib/*.mnt mnt/demo.mnt src/test_fixtures.mnt src/formatter_fixtures.mnt`, `cargo run --quiet -- lint --deny all`. When `src/web.rs` or `web/client.js` change: rebuild the wasm core, run `node web/smoke-node.cjs`, and run the browser scroll probes (wheel-over-overflowing-morph re-pins land in slice 2, the string-editor probe in slice 4, the history-view and picker probes in slices 5–6).

## Shared-file sync (at merge)

- `docs/DESIGN.md` — ADR index rows for the reserved range (ADR-0279 is already indexed at triage) and glossary summary rows if one grows.
- `docs/browser.md` — the inner-scroll vocabulary: armed sections, the wheel commit and clamp, the thumb, the field's wheel capture in the standard editors paragraph.
- `docs/stdlib.md` — the scroll vocabulary notes.
- `mnt/stdlib/*.mnt` — glossary entries and executable tests; `src/test_fixtures.mnt` if fixtures are added.
- `docs/adr/0248-the-string-editor.md`, `docs/adr/0207-history-view-and-undo-gesture.md` — append-only amendment pointers.
- `docs/backlog/18125cab0e0a-inner-scrolling-experience.md` — remainders kept current (already decided-but-unbuilt at triage). `docs/backlog/9ea9e3f075cb-slideshow-polish.md` — picker bullet resolved at merge.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/morph-scroll.md` is this charter (status recorded at merge).

Status: merged into main on 2026-12-20.
