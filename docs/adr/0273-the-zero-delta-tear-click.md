# ADR-0273: The zero-delta tear click — click-capturing drag-stamped sections keep their click

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

A select-mode press on a `ui.section.drag`-stamped section is consumed by the tear gesture ([ADR-0141](0141-the-tear-off-drag-prop.md)): the press is machinery's and commits nothing, and the compositor's tear release deliberately emitted no click on a zero-delta release — "v1 a cell click is nothing". That rule was written for read-only cells (the demo entity table's cells capture nothing). A section that is both drag-stamped and click-capturing cannot keep its click under it: pressing it in select mode tears and a no-drag release is silent.

The next consumer — an editable cell that stays a tear-off source ([#789314146e4e](../backlog/789314146e4e-editable-entity-table.md)) — needs both gestures on one section: click to edit in either mode, drag to tear a copy in select mode. [ADR-0201](0201-doc-links-and-browse-interaction.md)'s two-sibling workaround does not transfer: overlapping siblings leave only the topmost grabbable, and these cells must click in _both_ modes rather than splitting browse-click from select-tear.

## Decision

**A zero-delta tear release delivers the grabber-addressed `ui.event.click` when the grabber captures `ui.event.click`; a captureless stamped section stays silent.**

1. **The zero-delta click synthesis.** In the compositor's tear release (`src/render/mod.rs::pointer_up`), a non-zero-delta release still emits exactly one `ui.event.torn` (root release point plus the ghost's rounded corner) and no click or move commit. A zero-delta release (release at the press point) inside the grabber's bounds now emits the grabber-addressed `ui.event.click(at, tag?)` — addressed to the grabbed stamped section itself (no subtree retarget), its tag riding off that section, payload frame-local like every click — iff the grabber's capture set names `ui.event.click`. A drag-stamped section that captures no click (the demo entity table's cells, [ADR-0141](0141-the-tear-off-drag-prop.md)) remains silent on a zero-delta release. The press remains consuming; the release's `pointer.up` still drops at the runtime's tear arm, and the synthesized click reaches the view handler and ordinary dispatch.
2. **No wire, vocabulary, or runtime change.** Only the compositor's release path and its tests change (`src/render/mod.rs`); no new event kind, no wire payload, no drop-clause change. The wasm core is rebuilt for the browser shell when the consumer lands.
3. **ADR-0141 amended.** Decision 5's zero-delta sentence ("v1 a cell click is nothing") is amended for click-capturing grabbers: a zero-delta tear release delivers the grabber-addressed click; captureless stamped sections still commit nothing. The classification precedence (tear beats move, and a moved release suppresses the click) is unchanged.
4. **Consumers.** The editable entity table (#789314146e4e) is the first consumer (its value/attr cells click to edit and tear on a select-mode drag). The doc-links drag-only sibling workaround remains usable and may migrate onto this rule later; no migration lands here.

## Consequences

**Easier**: drag-stamping a clickable cell no longer forfeits its click; one section is both a click target and a tear source, and future drag-stamped controls inherit the same rule. The existing captureless table and doc-link consumers are unchanged.

**Harder**: a drag-stamped section that captures click now gets a click on a zero-delta release — the intended cell semantics, but a contract to remember (the move/tear split reads one bit of the capture set at release time). A zero-delta release outside the grabber's bounds still emits nothing.

**Follow-up work**: the editable entity table (#789314146e4e) stamps drag on its editable cells; the inspector's cell gestures were re-triaged into `inspector-nav` and landed in [ADR-0290](0290-the-inspector-hierarchy.md)/[ADR-0292](0292-the-cell-drag-drop.md) (the old #d384d594a0c4 item is closed).

## Origin

Harvested from the abandoned first pass of the `cell-gestures` workstream (its ADR-0273 covered this machinery half alongside a value-cell drag stamp and inspector picker changes that were not kept).
