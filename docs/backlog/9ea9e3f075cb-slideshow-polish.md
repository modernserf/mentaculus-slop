# #9ea9e3f075cb — Slideshow deck polish

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/slideshow.md`; ADR-0155, ADR-0157
- **Depends on**: #9b28019e3007 (interleaved sections) for the row list
- **Blocks**: a comfortable deck editor

## Task

The slideshow deck's known remainders: the editor's fixed frame clips a long deck (a scrollable row list is the follow-up once [#9b28019e3007](9b28019e3007-interleaved-sections.md) lands), and the editor rows carry no pressed chrome yet. The standard `ui.picker` roster overflow bullet is resolved: `ui.picker` now arms its roster under the standard morph scroll, viewport-caps its mount, and reveals the marked row ([ADR-0282](../adr/0282-the-picker-roster.md)). The named slide-entity migration (ADR-0155) reopens when the first of thumbnails, per-slide framing, or notes/timing arrives; that thumbnail version is also #36c5be926f5f's trigger.
