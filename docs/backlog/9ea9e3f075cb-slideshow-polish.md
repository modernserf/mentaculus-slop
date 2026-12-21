# #9ea9e3f075cb — Slideshow deck polish

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/slideshow.md`; ADR-0155, ADR-0157
- **Depends on**: — (the interleaved-sections seam landed via ADRs 0310–0312; #9b28019e3007 closed)
- **Blocks**: a comfortable deck editor

## Task

The slideshow deck's known remainders: the editor's fixed frame clips a long deck (the interleaved-sections seam landed via ADRs 0310–0312, so the scrollable row list is ready to build here), and the editor rows carry no pressed chrome yet. The standard `ui.picker` roster overflow bullet is resolved: `ui.picker` now arms its roster under the standard morph scroll, viewport-caps its mount, and reveals the marked row ([ADR-0282](../adr/0282-the-picker-roster.md)). The named slide-entity migration (ADR-0155) reopens when the first of thumbnails, per-slide framing, or notes/timing arrives; that thumbnail version is also #36c5be926f5f's trigger.

## Landing note (2026-12-21)

Interleaved section children landed (ADRs 0310–0312): exact painter's order within a section (`DrawOp::Child { index }` ordered `Draw` lists), section-only routing/owner paths, and the fixture interleaved corpus. No consumer UI was converted in that workstream; this item remains open and unstarted.
