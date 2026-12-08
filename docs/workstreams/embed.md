# Workstream: embed

Charter (seeded from triage in the primary workspace): the `ui.board` view — a window onto a board, the ADR-0055 embed — lands as recursive presentation, without the morph hierarchy.

## Problem

ADR-0055 deferred the embed — "the iframe case, a live interactive rendering of another board inside the current one" — under its honest name: the deferred morph-parented-morph machinery plus recursive presentation. Today cross-board presence is representation only: a board button navigates (re-points `ui.screen.board`), and nothing shows two boards at once. The next UI work (side-by-side boards, a preview pane, a board picker that shows live content) wants the embed.

Two design debts compound here:

1. **Recursive presentation is missing.** The assembly renders one plane over one board; nothing nests a second plane (with its own frames, capture unions, focus targets, delivery mapping) inside a morph's frame.
2. **The morph hierarchy has been deliberately deferred.** Morphs' `ui.morph.parent` names a board or the screen; parent = morph (groups, clipping containers) is unpinned territory that ADR-0055's wording lumped the embed into.

## Decisions already made at triage (do not relitigate)

- **The embed is the `ui.board` view, by punning (ADR-0093).** The `ui.board` schema entity becomes its own default view, exactly the `db.command`/`db.query` pattern: `ui.board.render(tree, board)` draws the window chrome (the 1-logical-pixel foreground border marking the boundary; no fill — the sub-board's content paints the interior), and a board-valued morph presented under `ui.board` embeds that board.
- **Recursive presentation, NOT the morph hierarchy.** The sub-board's morphs keep `ui.morph.parent` = the sub-board. Nothing re-parents into the embed morph. The machinery, on encountering an embed frame (value is a board ref under the `ui.board` view), splices a nested board-plane section + sub-frames into the frame-local tree — ADR-0054's machinery-made frames applying recursively, so capture unions, focus targets, the section-id→morph delivery mapping, per-morph failure containment, and ADR-0097 dirty-subtree repaint all apply to nested frames uniformly. The machinery special-casing its own view is a posture change and gets its own ADR paragraph.
- **The embed has its own viewport: `ui.board.viewport`** (extra-data attr on the embed morph, `point()`, default (0, 0) — the ADR-0080 declared-default pattern). It is `ui.screen.origin`'s pattern one level down: committed clamped against the sub-board's derived extent (ADR-0055 decision 3), no auto-clamp on content shrink. Scroll or empty-drag over the embed pans the embed, not the screen: the nested plane captures `scrolled`, and the driver handles it per-section. `ui.board`'s render takes the viewport read via `ui.view.param.of`.
- **Cross-boundary moves are delivery-side.** The `moved` commit (machinery-side, the ADR-0070 pickup precedent of origin conversion across planes) checks the release point: a drag out of the embed frame re-parents the morph to the base board with its position converted across the two origins (embed position + viewport − screen origin); a drop onto an embed re-parents inward, symmetric. Pin in the ADR whether select mode (rings, masking, press-select) applies inside embeds in v1 or embeds present browse-only — either is defensible; the drag-out gesture is the minimum.
- **Cycles are defined behavior.** A embeds B embeds A must not overflow: the assembly walks ancestor boards before splicing and degrades a cyclic embed to the bordered empty card (the standard total-view degradation), not a throw riding per-morph containment.
- **Links stay links; the embed is opt-in.** Making `ui.board` the default view of board refs would turn every board button into a window. Board-link morphs keep their explicit link view; the embed arrives through view-as (ADR-0086) or explicit `ui.morph.view`. Whether the pun's default flips later is a recorded open question.
- **Knock-on pinned:** this forces open question #13's residual (clip composition when nested sections exceed parents) — the embed is its forcing case; the ADR decides the clip rule for nested planes.

## Slices

1. **ADR-0104: the embed** — the decision record: `ui.board` as the punned default view, recursive machinery presentation (not the morph hierarchy), the nested viewport attr and its clamped commit, cross-boundary moves, cycle degradation, links-stay-links, and the clip-composition rule. DESIGN.md summary rows + open-questions table updated in the same slice.
2. **Machinery: recursive assembly** — the ancestor check and nested plane/frame splice in `src/runtime.rs`, section-id space and the envelope/delivery/focus tables extended to nested frames, the bordered-empty-card degradation, unit tests through the assembly path, and the clip rule from ADR-0104 in the compositor.
3. **The embed viewport** — `ui.board.viewport` glossary entry, the driver's per-section `scrolled` handling with the clamped commit, pure-local provisional pan scoped to the nested plane, and the browser-side gesture wiring.
4. **Cross-boundary moves + select mode** — the `moved` re-parent conversion both directions; the select-mode-inside-embeds decision implemented (rings/masking recurse, or embeds are browse-only in v1).
5. **Gallery + demo** — `demo.board.gallery.embed` (ADR-0065) with a live specimen embed (the values gallery inside the embeds gallery, so the nesting is real content), goldens for the embed and one nested-pan state, and the demo seed updated.

## Out of scope

- Morph-parented morphs (parent = a morph) — groups and clipping containers stay deferred; the embed deliberately does not open that door.
- Off-viewport culling (ADR-0055's deferral stands; nesting raises its cost but not its need).
- Zoom inside embeds; per-embed themes (ADR-0100's future-ADR note covers per-board themes).
- Making `ui.board` the automatic default presentation for board refs (links stay links).

## Merge gate notes

- `cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.
- Golden re-blesses expected only for new embed goldens; existing goldens should stay byte-identical (the machinery is additive — verify, don't assume).
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.
