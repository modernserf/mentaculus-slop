# #18125cab0e0a — Inner-scrolling regions and the scroll-offset vocabulary

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/multiline-text.md`; `docs/browser.md`; ADR-0055; resolved by ADR-0279; implemented by the `morph-scroll` workstream; consumer migrations completed by `scroll-consumers` (ADRs 0300–0302)
- **Depends on**: — (the interleaved-sections seam landed via ADRs 0310–0312; #9b28019e3007 closed)
- **Blocks**: the slideshow deck list

## Task

ADR-0279 resolved the vocabulary and the `morph-scroll` workstream implemented it: `ui.morph.scroll(point)` is the standard per-morph offset, `ui.section.scrolling()` arms the scrollable section, the wheel over an armed overflowing section is machinery's pure-local gesture committing through the driver under a no-slack `max(0, extent − viewport)` clamp, and the multiline field is absorbed into the standard (`string.editor.scroll` retired; caret-follow and the wheel as two writers of one attr). The history view virtualizes and the picker roster scrolls; ADR-0300/0301/0302 migrated the editable entity table (`db.entity` armed body, offset-mapped hit tests, Add reveal, Commit/Reset retract), the standard bitmap (scaled content wrapper, fitted-image fall-through, `bitmap.scale.set` clamp), and the fixed-input REPL transcript (armed transcript under fixed prompt/input, extent spacer, boundary `repl.session.tail` tail-follow), and extended the standard thumb per overflowing axis (bottom-edge horizontal thumbs join the right-edge vertical thumb, ADR-0280 amendment). No new consumer-specific deferral was minted; this item carries only what ADR-0279 deferred, reopening as noted:

- **Thumb dragging** — the proportional thumb is capture-nothing in v1; making it draggable to scrub reopens.
- **Drag-to-scroll** — wheel is the v1 gesture; a drag beginning on content is a view event, so drag-to-scroll needs a press-routing story of its own.
- **View-intercepted scroll** — a view capturing `scrolled` for infinite-load-style behavior; v1 gives views no scroll writes.
- **Per-region offsets** — one offset per morph; two independent scroll regions in one morph reopen the item.
- **Line-quantized wheel feel** — the pixel wheel scroll shows partial lines through the floor rule; if text fields specifically want per-line snapping, reopen decision 8's paint rule.

## Landing note (2026-12-21)

Interleaved section children landed (ADRs 0310–0312): exact painter's order within a section (`DrawOp::Child { index }` ordered `Draw` lists), section-only paths across the published route clauses and driver owner tables, and the fixture interleaved differential corpus. No scroll consumer was converted in that workstream; this item remains open and unstarted.
