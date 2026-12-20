# ADR-0292: Cell drag/drop — re-draggable references and per-region pane drops

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

ADR-0273 made a click-capturing `ui.section.drag` section keep its click on a zero-delta tear release, so the inspector's four picker cells can be both clickable controls and tear-off drag sources. Drops that land on the inspector pane are view-side: `demo.inspector` can carry a `ui.view.drop` clause and accept them instead of letting the tear fall through to the screen spawn (or the morph drag to placement). The rejected value-re-point pick is not assumed to return; only navigation/selection/view re-point accepts, plus no value mutation unless ruled.

## Decision

1. **Which cells stamp `ui.section.drag` and what they carry.** The four selector cells stamp `ui.section.drag()` with the cell's current reference and a fallback view for a declined tear:
   - **screen cell**: `ui.drag(current_screen, value())` (the screen entity ref; a declined drop spawns a value-view morph of the screen ref);
   - **board cell**: `ui.drag(presented_board, ui.board())` (a declined drop spawns an embed window of that board);
   - **value cell**: when the selection's value and view attrs are present, `ui.drag(value, selected_view)` (the rendered content under its view; a declined drop spawns a fresh presentation of the content);
   - **view cell**: when the selection's view is present, `ui.drag(selected_view, value())` (the view ref).
     Disabled cells (no selection) carry no drag stamp. The enabled cells keep their click capture; in select mode the assembly arms the drag stamp and adds `pointer.down`, so a zero-delta release still delivers the click through ADR-0273 and a non-zero release tears.
2. **The pane's drop regions share the render geometry.** `demo.inspector.region(out, point(px, py))` is one pure half-open hit test over the same coordinates the cells paint: `screen` (x 12–124, y 26–44), `history` (x 12–124, y 48–66), `value` (x 12–88, y 118–136), `view` (x 12–96, y 162–180); dead space and gaps decline. `demo.inspector`'s `ui.view.drop(cmd, morph, pt, value)` resolves the region and accepts:
   - **screen** region + a screen member (`db.schema(value, ui.screen())`) → `ui.screen.activate(value)`;
   - **history** region + a board member (`db.schema(value, ui.board())`) → `ui.screen.navigate(screen, value, {})`;
   - **value** region + a morph ref (carrying `ui.morph.parent`) → `ui.screen.select(screen, value)`;
   - **view** region + a view member (`db.schema(value, ui.view())`) whose view fits the selected morph's value (`ui.view.fits`) → `demo.morph.view.set(sel, value)` (a fits-guarded retract/assert of `ui.morph.view`, no value write).
     Everything else declines (zero solutions). The drop clause reads the pane's parent screen; no value mutation route exists.
3. **One stamped transaction per accepted drop, composition with landing.** The machinery's `tear_drop` executes the accepted command with `db.command.execute`, so each accepted drop commits one stamped transaction naming the semantic command (`ui.screen.activate`, `ui.screen.navigate`, `ui.screen.select`, `demo.morph.view.set`) and undo restores the pane's prior state and the source cell untouched. A declined drop composes with the standing landing policy: a tear-off over no accepting frame falls through to the screen-parented spawn at the ghost's released corner (`ui.morph.spawn`), and a select-mode morph drag falls through to placement (`ui.morph.move`). Accepting drops consume the gesture and leave the dragged source morph untouched.
4. **Zero-delta click coexistence is untouched.** The drag stamps ride the same sections whose click capture already exists; the compositor's zero-delta tear release synthesizes the grabber-addressed click (ADR-0273), so clicking a cell in select mode still opens its picker/menu, while a drag release over the pane runs the drop clause. No new event kind or wire change is introduced.

## Consequences

**Easier**: each cell's reference becomes draggable into the pane's matching tier (screen activates, board navigates, morph selects, fitting view re-points), with one transaction and the ordinary declined-tear landing as fallback; the pane's geometry stays stated once beside the render.

**Harder**: the drag payload is data captured at render time, so dragging a cell while the selection or active screen changes mid-gesture executes against the current state (the drop guard declines stale references one read deep); the view cell's drag payload uses `value()` as its fallback view, and the pane's view re-point only accepts a selected morph with a fitting value. No value mutation through drops is available by design.
