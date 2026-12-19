# #18125cab0e0a — Inner-scrolling regions and the scroll-offset vocabulary

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/workstreams/multiline-text.md`; `docs/browser.md`; ADR-0055
- **Depends on**: —
- **Blocks**: user-driven inner scrolling in long-list surfaces such as #9ea9e3f075cb's deck list

## Question

Plane pan is settled: `ui.screen.origin` and the embed's `ui.board.viewport` are pure-local provisional paint with one `ui.event.scrolled` commit, driver-clamped to the derived extent under page semantics (no auto-clamp on shrink). **Inner-scrolling regions** were deferred by ADR-0055, and current surfaces just clip (the slideshow deck, the REPL transcript's last page, the fixed inspector extension band). The multiline-text workstream adds the first inner-scroll consumer as a deliberately field-local `string.editor.scroll` param — no wheel capture (wheel over the field still pans the board), no scrollbars, caret-follow only. That is a data point, not the standard.

What should the inner-scroll vocabulary and experience be? Decide the scrollable unit (a section/region with a declared viewport vs. a view-owned offset), where the offset lives (a generic view-state attr vs. a view param; state-in-DB with no browser-local state), gesture ownership (generalize the driver's pure-local scroll commit to inner regions vs. view-captured wheel/pointer with a handler command), extent derivation and clamp rules, scroll-into-view (pure render cannot write, so committing commands must compute it), nested frames/embeds and capture/routing, scrollbar or chunked-vs-smooth experience, and how the field-local scroll param migrates or is absorbed. Reopen with the first surface that needs user-driven inner scrolling outside a text field.
