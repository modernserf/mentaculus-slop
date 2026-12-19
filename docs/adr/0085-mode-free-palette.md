# ADR-0085: The mode-free palette

- **Status**: Accepted
- **Date**: 2026-12-06

## Context

ADR-0083 gated the inspector ladder's morph-tier actions (edit / pick / copy / close) on **select mode holding a selection**: the presentation lines render in every mode, but the buttons stay captureless-disabled outside one. The rationale was the stale-selection hazard — toggle back to browse with a selection standing, and a destructive close could hit a morph the user had stopped thinking about; disabling the actions in browse kept the pane honest by refusing what it still displayed.

Two forces broke that balance:

- **The spring** (ADR-0084) made the gating chafe in the flow it exists for: hold Control, press-select a morph, release — and the palette refused to act on the very selection the chord created until select mode was re-entered. The spring's whole point is gesture-shaped editing; the gate amputated its second half.
- **The display/activeness divergence**: ADR-0083's own who-line posture (the stale selection _displayed_, not hidden) means the pane shows a target its buttons refuse — the presentation lines name exactly what close/copy/pickup would hit, while the actions pretend there is nothing to act on. Display and activeness disagreed by design.

The hazard side of the original rationale also inverted: the presentation lines ARE the confirmation. The pane displays the selection's value, view, params, and geometry in every mode; a browse-mode close acts on precisely the target the who-line names. The mode gate was guarding against a surprise the pane already annotates.

## Decision

**The whole ladder is mode-independent; the palette reads selection and history, never the mode.** The morph tier's actions are gated on the selection alone:

- `demo.inspector.morph_half(texts, secs, s)` — the mode-derived activeness parameter retires; the clause derives activeness from the selection it already reads. Selection present: the actions render enabled. Absent: the "nothing selected" line and the captureless-disabled actions, as before.
- `demo.inspector.click`'s morph-tier guards drop the mode conjunct — the selection read headlines the branch. A synthetic browse-mode delivery with no selection still fails honestly.
- `demo.inspector`'s render stops computing the mode-derived flag (the toggle marks keep their mode reads — they are paint decisions, not activeness).

The mode survives untouched as the **machinery's** contract — the rings, the delivery mask, the press-select (ADR-0070), the spring that opens it (ADR-0084). Views never read it; now the palette's activeness doesn't either. ADR-0083 decision 3's activeness gating is amended; its other decisions stand.

## Consequences

- Display and activeness always agree: the pane acts on exactly the selection it displays, in either mode.
- The spring flow lands end to end: select at a held Control, release, and the palette still edits, picks, copies, closes.
- The destructive-action hazard is accepted deliberately: the target is named on-screen (the who-line), and the selection only exists because a select-mode press or the spring created it — deliberate acts, annotated targets.
- The ADR-0082 edit handoff needs nothing: its mode retract is already conditional, so edit from browse is a clean no-op handoff.
- The toggle row remains the only mode-aware paint in the palette (the active state's mark); switching modes is still possible from the palette itself, as before.
- A future palette carrying `ui.view.palette` inherits the same posture: mode-free activeness, selection- and history-derived.

## Amendment (2026-12-19, board tool)

The palette's mode-free activeness and the machinery's mode contract survive; [ADR-0251](0251-layered-posture.md) narrows what that mode is — the **board layer's tool** — while screen chrome is always windowed and the palette is an ordinary screen window whose `ui.view.palette` marker only skips the select write.
