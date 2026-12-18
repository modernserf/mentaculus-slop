# #bf8f9c7472b1 — Indexed bitmap encodings and PNG codecs

- **Kind**: decided, dormant
- **Status**: reopen with the first palette consumer or image-import need
- **Origin**: ADR-0075, ADR-0128
- **Depends on**: a palette/view consumer
- **Blocks**: indexed images

## Task

`bitmap.encoding` debuts mono1 and rgba8. Indexed4 and indexed8 wait for their palette/view consumer, with `bitmap.palette` defined then. PNG is a future codec family, not an encoding. The fill builtin is a consumer of indexed modes but not the forcing one (ADR-0128).

Note: ADR-0226's `bitmap.encoding.theme2()` is not a reopen — its palette is the fixed four theme slots, not an arbitrary stored palette, and no `bitmap.palette` attr exists. The item stays dormant for a genuinely arbitrary-palette consumer or image import.

Anticipation from ADR-0234: the palette cycle phase's `ui.cycle(period_ms, origin, run)` is already shaped for the indexed encoding — its `origin`/`run` ride the referenced palette entity's entry list unchanged (the full 8–16-entry run), with the theme2 compositor clamping today's run to the four theme slots. No cycle-contract change is needed when indexed bitmaps and stored palettes land.
