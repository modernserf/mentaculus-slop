# #18125cab0e0a — Inner-scrolling regions and the scroll-offset vocabulary

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/multiline-text.md`; `docs/browser.md`; ADR-0055; resolved by ADR-0279
- **Depends on**: —
- **Blocks**: the ADR-0279 decision 9 consumers — `db.tx.history.view` virtualization, the `ui.picker` roster overflow in [#9ea9e3f075cb](9ea9e3f075cb-slideshow-polish.md), the slideshow deck list (after #9b28019e3007)

## Task

ADR-0279 resolved the vocabulary: `ui.morph.scroll(point)` is the standard per-morph offset, `ui.section.scrolling()` arms the scrollable section, the wheel over an armed overflowing section is machinery's pure-local gesture committing through the driver under a no-slack `max(0, extent − viewport)` clamp, and the multiline field is absorbed into the standard (`string.editor.scroll` retired; caret-follow and the wheel as two writers of one attr). The implementation runs in the `morph-scroll` workstream (`docs/workstreams/morph-scroll.md`); this item carries only what ADR-0279 deferred, reopening as noted:

- **Thumb dragging** — the proportional thumb is capture-nothing in v1; making it draggable to scrub reopens.
- **Drag-to-scroll** — wheel is the v1 gesture; a drag beginning on content is a view event, so drag-to-scroll needs a press-routing story of its own.
- **View-intercepted scroll** — a view capturing `scrolled` for infinite-load-style behavior; v1 gives views no scroll writes.
- **Per-region offsets** — one offset per morph; two independent scroll regions in one morph reopen the item.
- **Line-quantized wheel feel** — the pixel wheel scroll shows partial lines through the floor rule; if text fields specifically want per-line snapping, reopen decision 8's paint rule.
