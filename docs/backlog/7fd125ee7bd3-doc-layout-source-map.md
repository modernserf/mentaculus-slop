# #7fd125ee7bd3 — Doc layout source map: selectable rich docs and value drop targets

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/workstreams/multiline-text.md`; `docs/browser.md`; ADR-0035, ADR-0201
- **Depends on**: the multiline-text workstream's layout-to-source range seam
- **Blocks**: #3b636c2883bd

## Question

The doc layout renders structured text (`ui.doc.view`) and observes link fragments (`ui.doc.links`), but exposes no source-position mapping over its laid-out runs. Rung 4 of the text-editing ladder is the observer that makes a rendered document addressable: each visual line and fragment carries its source address (block index, inline path, grapheme span), so view code can invert paint geometry into document positions and back.

How should that seam be shaped? The leading candidate is to generalize the layout core's link-fragment observer into a full source-range observation over the same wrapped layout while preserving passive `ui.doc.view` output. With it, a read-only rendered doc can draw a caret and selection from hit-testing, and a drop clause can map a release point to an insertion address. Open pieces: the address and record vocabulary; how block and run spans are reported across wrapped lines and link fragments; whether the observer is a native builtin beside `ui.doc.links` (same width/`body_style` contract); and which affordances land first — selectable formatted docs (click-to-caret, drag-select, copy) and/or value/entity drops into a doc inserting `text.link` or blocks through the existing `ui.view.drop` machinery. Design an ADR when picked up.
