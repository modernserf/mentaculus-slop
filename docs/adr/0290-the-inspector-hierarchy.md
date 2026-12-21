# ADR-0290: The inspector hierarchy — pickers navigate, edit routes mutate, and the fixed tier re-flows

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

The inspector's fixed tier still reflects ADR-0148/0149's cells: the board cell opens history, the value cell branches into `demo.value.edit` (entity → `db.entity.editor`, else `value.editor` with the selection subject), the view cell opens the view-as picker, `+` adds a presentation, and `edit morph` opens the entity editor. The screen is not in the tier at all, the cells are click-only glass, and the value cell's editor branch is the rejected value-editor model. The workstream's contract is the row order at triage: mode toggle; screen picker; board picker (history); back/home/forward; new/find/undo; a rule; value picker + `edit`; put/copy/close; view picker + `+`; the selected view's inspector extension below. Pickers navigate; the explicit `edit` and `view +` routes mutate content.

## Decision

1. **The fixed tier's rows and geometry (pane height stays 190).** Inner grid x 12–124; 18-pixel rows at a 22-pixel stride (4-pixel gaps); the rule at y 114; extension mount stays at (0, 190), so the post-commit fit pass, cap arithmetic, and `ui.morph.size` initial 136×190 are unchanged:
   - toggle row 4–22 (browse x 8–64, select x 66–122, unchanged);
   - **screen picker** cell at y 26–44, x 12–124 tag `screen`;
   - **board picker** (history) cell at y 48–66, x 12–124 tag `history`;
   - nav row y 70–88: back x 12–48 (36), home x 50–90 (40), fwd x 92–124 (32) — the toolbar order unchanged;
   - create row y 92–110: new x 12–44 (32), find x 46–82 (36, reserved/captureless-disabled), undo x 84–124 (40);
   - rule y 114, x 8 to w−12;
   - **value + edit** row y 118–136: value cell x 12–88 (76 wide), 4-pixel gap, `edit` mini x 92–124 (32 wide);
   - actions row y 140–158: pick/put x 12–44 (32), copy x 46–82 (36), close x 84–124 (40);
   - **view + `+`** row y 162–180: view cell x 12–96 (84 wide), 4-pixel gap, `+` mini x 100–124 (24 wide).
2. **The visual grammar: selectors are square cells, actions are rounded minis; no chevron.** The four pickers render through `demo.inspector.cell` / `ui.button.cell` (square-cornered bordered cards carrying the current value as their content and a fixed dispatch tag: `screen`, `history`, `value`, `view`); `edit` and `+` render through `demo.inspector.button` / `ui.button.mini` (rounded action cards whose painted label is their tag). The bundled faces carry ASCII only — no U+25BE/U+25B8 chevron glyph exists in any compiled face — so no chevron is typeset or drawn; the square border versus the rounded mini is the selector/action distinction, and adding a glyph or drawn arrow would be a restyle with no contract change.
3. **Pickers navigate; `edit` and `view +` mutate.** The screen cell opens the screen picker (ADR-0293) and picking activates; the board cell keeps the history menu (ADR-0150); the value cell opens the morph picker over the selectable closure (ADR-0291) and picking runs `ui.screen.select` — it never writes the selected morph's `ui.morph.value`; the view cell keeps ADR-0172's in-place re-pointing picker; `+` keeps ADR-0187's add-presentation intent. The explicit **`edit`** mini (label and tag `edit`, replacing `edit morph`) executes `demo.morph.edit(sel, fresh)` — the selected morph entity's own `db.entity.editor` (its attrs, `ui.morph.value` included). **`demo.value.edit` retires** with its dispatch clause and tests; no editor detection or value-entity branch survives. `view +` is not routed through `edit`.
4. **Dispatch roster — painted order, one clause per tag.** `demo.inspector.dispatch` clauses run in order: browse, select, screen, history, back, home, fwd, new, undo, value, edit, pick, put, copy, close, view, `+`, then the extension fallback (ADR-0144). Find still paints no clause (captureless seat, #0bc4de95e55b). Pick and put are one command painted two ways. Each clause's headline read stays one read deep, so a stale selection no-ops rather than throwing.
5. **Empty and damaged states.** With no selection the value and view cells (and `edit` plus the other actions) render captureless-disabled; the cell content is `?` for both cells; `+` and all actions are captureless. With a damaged selection (a missing attr under a live selection) the cells stay **enabled** carrying `?` (the stale-control posture), and the dispatch clause fails one read deep. Screen and board cells are always enabled; find is always the disabled seat. Mode never gates activeness (ADR-0085).
6. **Tests and goldens.** The pinned layout tests, tag rosters, child counts, and frame-local points re-derive to the new rows; `demo.value.edit` tests retire; both screen goldens and any gallery golden whose pixels drift are re-blessed (the buttons gallery is unchanged; `demo.board.screen`'s pixels are reconciled when the screen schema/doc data changes).

## Consequences

**Easier**: the row order reads as one hierarchy — screen, board, controls, content route, actions, view route — and every picker mutates its own state atom while the two explicit routes (`edit`, `view +`) are the only content mutations. The 190-pixel pane and extension origin survive untouched, so no fit arithmetic or extension clause changes.

**Harder**: the value cell is narrower (76) and the view cell remains 84; the action row moved below the value row and `edit` above actions, so every pinned coordinate in the demo tests moves once; the old value-editor workflow is gone (the entity editor is reached through `edit`, and an editor view is one fitting choice in the view/+ menus). No chevron glyph exists in the bundled faces, so the selector grammar relies on cell versus mini chrome.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
