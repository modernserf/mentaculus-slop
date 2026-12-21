# ADR-0316: Selection demo exhibits, docs, and the declared golden drift

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

The selection workstream adds a third tool to the palette, a card-many state shape, an inspector tier, and a portable snapshot view. Each changes the rendered pixels or the stored demo data. The repo's golden discipline (testing.md invariant 6) requires churn to be declared and pinned here rather than discovered at merge, and the closeout slice owns the docs/backlog sync.

## Decision

### 1. Demo exhibits

- **Graphics board** (`demo.board.graphics`, the existing selectable-shapes surface) is the multi-select and marquee exhibit: its two shape morphs (`demo.morph.graphics.shape.a`, `.b`) already carry `demo.shape`'s self-select and sit side by side, so select/marquee/toggle/multi-move/multi-close are lived there without new board content. The board's doc gains the multi-select/marquee sentence.
- **Screen board** (`demo.board.screen`, the screen docs board) gains a `ui.selection` specimen morph presenting a small stored selection snapshot (a schema entity with two `ui.selection.morph` member refs to the two graphics shapes) under the punned `ui.selection()` view, beside the existing screen schema entity doc. It depicts the snapshot view's card/rows and gives the punned view a golden carrier; the snapshot is seeded data like every demo entry (not live state, so it is unaffected by screen selection churn).
- **Palette**: the mode stack's three rows with drawn hand/arrow/rectangle glyphs are exercised by both screen goldens and the inspector e2e probe (the `marquee` tag joins the tag roster).
- The inspector tier's multi-selection text (`n selected` / `n views`) is exercised by demo `.mnt` tests on a two-shape selection; the screen goldens depict the unselected state, so only the palette/layout change appears in tracked bytes.

### 2. Declared re-bless list

The deliberate golden drift is exactly:

- `docs/screenshots/ui.screen.root.png` and `docs/screenshots/ui.screen.root.dark.png` — the palette grows from one mode row to three (44 px taller fixed tier, shifted rows, drawn mode glyphs);
- `docs/screenshots/demo.board.screen.png` — the new selection-snapshot specimen joins the screen board.

Every other board/morph golden stays byte-identical (board carriers suppress chrome, and no browse-mode board content other than the screen board changes). The re-bless is performed once with `cargo run -- render-demo --bless` after the code land, never speculatively.

### 3. Docs

- `docs/browser.md`: the selection paragraphs become the state model (card-many `ui.screen.selected`, the command family and shared moves helper, set readers), the marquee tool and gesture-time shift, the inspector selection tier and fan-out, the portable `ui.selection` snapshot and tear-off minting, and the palette's three mode rows with drawn glyphs. The query bullet's "standard selection vocabulary (`ui.screen.select`) remains ADR-0059's follow-up" sentence is corrected: the default is the landing standard command, with card-many selection and row-membership highlighting; query-side multi-row selection UI remains a follow-up. DESIGN.md's concept glossary (screen/selection/mode/inspector) gains the selection row/tier wording; ADR index rows for 0313–0316 join the index.
- `docs/stdlib.md`'s UI family paragraph gains the selection command family, `ui.selection` schema/bounds/spawn, marquee mode, and the shared-fan-out sentence.

### 4. Backlog sync

- **Narrow [#1014f622dab4](../backlog/1014f622dab4-morph-view-editing.md)** to its in-palette re-pointing-fields remainder; mark the multi-select half landed by this workstream.
- **Note [#f36b34a6b9c6](../backlog/f36b34a6b9c6-chord-select-escape.md)**: the third mode (marquee) widens the mode-retirement question (a chord would have to choose among three tools or spring only one, as ADR-0084 now does); the question stays open.
- **Fence [#cc11059e7ad9](../backlog/cc11059e7ad9-retention-liveness.md)**: selection-entity liveness (`ui.selection` snapshots) is command discipline (`ui.morph.close_batch`), not store retention; retention decides which transactions survive, not which entities are meaningful.
- **Mint deferrals** as hash-addressed backlog items with DESIGN.md index rows: selection group drag handle / union outline (`group drag handle`), selection ordering and z-order operations (`selection ordering/z-order ops`, cross-referencing [#995be649093f](../backlog/995be649093f-morph-z-order.md)), and query-view multi-row selection affordance (`query multi-row affordance`).
- Apply the append-only amendment pointers to ADR-0070, 0250, 0251, 0252, and 0084 (never rewrite their prose): 0070 for the palette's three mode rows/arms and marquee residual; 0250/0251 for marquee sharing the windowed posture; 0252 for shift toggles and the selected commit's customer; 0084 for the spring remaining select-only and preserving a hand-set marquee.

## Consequences

Easier: the selection workstream's demo surface is the existing graphics shapes plus one screen-board snapshot specimen, so no new navigation or gallery machinery is needed; the re-bless list is two screen goldens plus the screen board, a small declared set.

Harder: the palette layout constants move (190→234 and every row y/pinned test/e2e coordinate), and the screen-board golden changes for the new specimen; every affected pin is re-derived in the same landing pass.

Status note: the closeout slice records the charter's status at merge; all deferrals above are minted as backlog items before the gates run.
