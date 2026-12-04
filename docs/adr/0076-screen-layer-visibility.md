# ADR-0076: Screen layer visibility

- **Status**: Accepted
- **Date**: 2026-12-04

## Context

The screen's content decomposes, today and by construction, into exactly two assembly layers: the **board layer** (the presented board's morphs on the machinery plane, ADR-0055) and the **chrome layer** (the screen-parented morphs with their ADR-0057 shadow/frame pairs). Both present unconditionally. Two forces bear on that:

- **In-code control**: code should be able to hide a layer — a scratchpad demo that clears the board to show chrome alone, a presentation mode that shows the board without the palette. Visibility is presentation state the screen owns, so it belongs in the database where all screen state lives (`ui.screen.mode`, `ui.screen.origin`), not in a display-side flag.
- **The inspector must always be reachable.** The inspector palette is chrome (`demo.morph.chrome`). If chrome can hide, something outside the scene must be able to bring it back — a hidden inspector with no in-scene affordance (the palette itself is hidden) and no external path is a trap.

The alternatives considered for the state shape: two boolean attrs (per-layer visibility flags — booleans are not a stored-value idiom here, and each new layer would add attrs); a set-valued attr holding a set box of hidden layers (one datom to read and rewrite wholesale — every toggle rewrites the whole set, undo granularity is the set, and merges of concurrent toggles conflict wholesale); and per-datom layer membership — each hidden layer its own datom.

## Decision

**Layer membership is a datom.** The screen carries a multi-valued attr `ui.screen.hidden` — each datom's value is one hidden layer's case box. Absent = all visible (the ordinary-signal convention, `ui.screen.mode`'s). The EAVT log is itself a set, so membership costs no set vocabulary: hide is one assert, show one explicit retract (ADR-0009's discipline), and undo, replay, and merge all ride the per-datom grain — concurrent toggles of different layers merge; concurrent toggles of one layer resolve last-writer-wins like any datom.

**The layers are an enum.** `ui.screen.layer` is an enum-type schema (the `ui.event` shape: extends `db.type()` via `db.schema.extends`) whose cases mirror the assembly's root-child decomposition — `ui.screen.layer.board()` for the plane's children, `ui.screen.layer.chrome()` for the shadow/frame pairs. A future layer (a grid overlay is the plausible third) joins as a case plus its assembly reading, never as new state shape.

**Three typed commands**, the `ui.screen.mode.set` shape (screen explicit, pure batch clause, no-op suppression, one command one transaction, the box stamped):

- `ui.screen.layer.hide(screen, layer)` — assert the datom when absent.
- `ui.screen.layer.show(screen, layer)` — retract the datom when present.
- `ui.screen.layer.toggle(screen, layer)` — try the datom: retract, else assert.

**The machinery implements visibility** (views never read it — the ADR-0070 stance). In `Driver::render`:

- Board hidden → the plane renders **empty but present**: no child frames, no rings, no view invocations (cost and containment noise skip with them). The section itself stays so its protocol id — the client's cached pan anchor — never moves, and the presented board's theme still rides the root (the board is un-presented visually, not un-presented). Pan and scroll commits still land, clamped as always: harmless on an invisible extent, correct the moment the layer returns.
- Chrome hidden → the shadow/frame pairs are suppressed — exactly the walk `Driver::set_chrome(false)` already performs for the screenshot suite's board carriers; the stored attr drives the same suppression. Nothing in the envelope table presents the chrome, so delivery to it drops (undelivered is a normal outcome).

Select mode is orthogonal: hiding the board in select mode empties the plane; the mode and its selection stand, and the layers' return restores the editing surface.

**The external trigger is the same command, machinery-executed.** `toggle_layer` (the `machinery_execute` seam, `ui.screen.select`'s precedent) asks `db.command.execute` in-language with the completed `ui.screen.layer.toggle(ui.screen.root, …)` box — so the external path commits through the vocabulary, stamps the command box, and rides undo like every toggle. It surfaces as a wasm ABI export (`ment_layer_toggle`), a worker message (`{type: 'toggle', layer}`), and browser-shell key chords — Cmd/Ctrl+I toggles chrome, Cmd/Ctrl+B the board. The chord is client-side input routing, the resize precedent: the browser holds no state, the transaction is the state, and every window converges through the ordinary delta broadcast.

## Consequences

- The inspector is always reachable: whatever the database says about chrome, the shell chord can toggle it back — and the toggle itself is a stamped, undoable command, not a side channel.
- In-language code (a view, a REPL goal, a `db.command.view` button) toggles layers with ordinary commands; no machinery hook is needed.
- The screenshot suite is untouched — absence is visibility, so every golden boots unchanged.
- Multi-window comes free: a toggle in one window broadcasts to all (the delta fan-out), and a window that connects later replays the stamped commands in the log.
- A hidden board with pan still committing origins is mildly odd but harmless; if a consumer ever cares, the plane's capture set can drop with the layer — deferred until then.
- Keyboard chords are shell policy, not vocabulary: Mentaculus sees a stamped command, never a keystroke, so other shells (a future native compositor) pick their own affordances.
