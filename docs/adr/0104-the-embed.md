# ADR-0104: The embed — `ui.board` as the punned window view, recursive presentation

- **Status**: Accepted
- **Date**: 2026-12-08

## Context

ADR-0055 decision 7 deferred the embed — "the iframe case, a live interactive rendering of another board inside the current one" — under its honest name: the deferred morph-parented-morph machinery plus recursive presentation. Today cross-board presence is representation only: a board button navigates (re-points `ui.screen.board`), and nothing shows two boards at once. The next UI work (side-by-side boards, a preview pane, a board picker that shows live content) wants the embed.

Two design debts compound:

1. **Recursive presentation is missing.** The assembly renders one plane over one board; nothing nests a second plane (with its own frames, capture unions, focus targets, delivery mapping) inside a morph's frame.
2. **The morph hierarchy has been deliberately deferred.** Morphs' `ui.morph.parent` names a board or the screen; parent = morph (groups, clipping containers) is unpinned territory that ADR-0055's wording lumped the embed into.

What exists to build on: the ADR-0093 pun (a schema entity is its own default view — `db.command`/`db.query` carry their `ui.view.render`/`ui.view.handle` clauses and `ui.view.param` declarations directly); ADR-0080's declared params (`ui.view.param.of`, the absent-reads-as-default read); ADR-0054's machinery-made frames (the frame is the clip, the envelope table, per-morph containment); ADR-0055's plane posture (one machinery plane, derived extent, the clamped pan commit, the pure-local scroll gesture); ADR-0070's machinery-implemented select mode; ADR-0074's ring; ADR-0097's dirty-subtree repaint. The compositor already walks arbitrary section depth with composing clips — nesting costs the protocol nothing.

## Decision

**The embed is the `ui.board` view, punned; presentation recurses through machinery-made nested planes; the morph hierarchy stays deferred.** Seven decisions, taken together.

### 1. `ui.board` is its own default view (the ADR-0093 pun applied)

The `ui.board` schema entity joins `db.schema(ui.view())`, stamps `ui.view.of(ui.board())`, declares its param interface — `ui.view.param(ui.board.viewport(), point(0.0, 0.0))` — and carries the view clauses. `ui.view.render(tree, morph)` draws the **window chrome**: a 1-logical-pixel foreground border marking the boundary (the `ui.board.window.style` resource: foreground stroke, no fill), no backdrop fill — the sub-board's content paints the interior — and, when the viewport is away from the origin, a 4×3 foreground tick at the interior's top-left corner, the panned mark (the scroll indicator's minimal v1; ADR-0055's "later: scroll indicators" stays deferred for the screen chrome). No `ui.view.handle`: nothing routes to the window itself — the border captures nothing, the interior's events belong to the machinery plane or the sub-morphs (decision 3), and scroll is driver-handled (decision 4).

A board-valued morph presented **under the `ui.board` view** embeds that board. The view-selection relationship stays explicit (ADR-0054): nothing about `ui.morph.view` changes, so board links — `db.command` morphs whose value is a `ui.screen.navigate` command — are untouched. **Links stay links; the embed is opt-in**, through explicit `ui.morph.view(ui.board())` or the view-as picker (ADR-0086's registry scan now offers `ui.board` for board refs via the `ui.view.of` stamp). Whether the pun's default ever flips — board-valued morphs presenting windows automatically — is recorded as an open question (DESIGN.md #67); the v1 answer is no.

### 2. Recursive presentation, not the morph hierarchy

The sub-board's morphs keep `ui.morph.parent` = the sub-board. Nothing re-parents into the embed morph; `ui.morph.parent` still names a board or the screen only, and ADR-0055's deferral of morph-parented morphs stands (groups and clipping containers remain closed — the embed deliberately does not open that door).

Instead, the machinery recognizes the embed and **splices a nested board-plane section into the embed's frame**. The machinery special-cases its own view here — a posture change ADR-0054's "the machinery owns the frame and the wiring; view code owns everything inside the frame" did not contemplate — and this paragraph is the amendment: the driver reads exactly one thing about a morph that it never read before, namely whether the morph's view is the `ui.board` entity and its `ui.morph.value` a board ref. Everything else about the embed is the same machinery that already assembles the screen: the nested plane sits at `inset − ui.board.viewport` in frame coordinates, sized to the sub-board's derived extent (ADR-0055 decision 3), capturing `{pointer.down, scrolled}` exactly as the base plane does; the sub-frames are the same machinery-made frames at their **stored** coordinates; and ADR-0054's recursive consequences apply uniformly — capture unions, focus targets, the section-id→morph delivery mapping, per-morph failure containment, and ADR-0097's dirty-subtree repaint all work on nested frames with no new mechanism. The `ui.board` clauses stay in charge of the chrome; the machinery stays in charge of the plane, exactly as on the screen.

The frame's children are `[nested plane, chrome tree]` when the embed splices and `[chrome tree]` when it does not (the degradation, decision 5) — painter's order puts the border above the content, so a scrolled sub-board paints up to the boundary and never over it. The border tree's root is a section and the plane is a section, so the shadow path's section-among-sections indexing stays aligned with the frame's child positions (the envelope invariant the assembly must keep).

### 3. The nested viewport: `ui.board.viewport`

The embed has its own viewport: **`ui.board.viewport`**, an extra-data attr on the embed morph, a `point()` in sub-board coordinates — the sub-board coordinate at the window interior's top-left. It is `ui.screen.origin`'s pattern one level down, declared through ADR-0080's contract: `ui.view.param(ui.board.viewport(), point(0.0, 0.0))`, absence reading as the declared default. The default is consumed where the value is — the driver resolves it through the same `ui.view.param.of` clause the view's contract declares (applied in-language, first solution, at assembly), so the default has one home; the view's render clause reads the same attr for the panned mark.

The commit is `ui.screen.origin`'s clamped-commit twin, machinery-side (`pan_embed` beside `pan_screen`): retract/assert in one transaction, clamped to `[0, max(0, extent − interior)]` per axis — the interior being `ui.morph.size` inset by the border on every side — against the sub-board's derived extent, with the no-op suppression (unchanged geometry commits nothing). Page semantics hold one level down: no auto-clamp when content shrinks (you see void until you pan), the clamp floor is 0, and select mode's ring padding participates exactly as it does on the base plane (the plane's size pads, the clamp pads to match). Viewport state is database state: it survives reload, replays across windows, and is undoable.

**Scroll and empty-drag over the embed pan the embed, not the screen.** The nested plane captures `scrolled` (and `pointer.down` for the pan drag); the compositor's routing is unchanged — the topmost `scrolled`-capturing section at the point wins, which is the base plane everywhere except over an embed's interior — and the driver handles the commit per section: the base plane's commit pans the screen, a nested plane's commit pans that embed (the section-id → embed morph mapping is assembly-built, the envelope table's newest column). Select mode's delivery masking never touches either plane: a press on empty board — base or embedded — is a pan, never a selection (the ADR-0070 posture, now recursively true).

### 4. Cross-boundary moves are delivery-side

Select mode **recurses into embeds**: rings, press-select, the masking, and the move/resize commits apply to sub-frames exactly as to plane frames — the machinery-made-frame uniformity of decision 2 covers the editing machinery too, and a modal tool that stopped at the window boundary would be a tool you could not use on half the morphs you can see. (The v1 alternative — embeds present browse-only — was rejected on exactly that ground; the drag-out gesture needs press-select to begin, so browse-only embeds could not offer even the minimum.)

The `moved` commit checks the release point (machinery-side, the ADR-0070 pickup precedent of origin conversion across planes): the payload is the drag frame's new position in its parent's coordinates, which the driver converts to **root coordinates** through the presented-board chain — `root = position + O(parent)`, where `O(base) = −ui.screen.origin` and `O(child of an embed at frame position b, viewport v) = O(parent) + b + inset − v` (the border inset rides the chain because the plane lives one pixel in). The release point then names the deepest embed frame whose root rect contains it, or the base board when none does. A release on a different plane than the drag's own re-parents the morph with the position converted back down the target's chain — the same point, expressed in the target board's coordinates (`position = root − O(target)`); the visual position never jumps. **Drag out of an embed lands on the base board; a drop onto an embed re-parents inward, symmetric**; sibling-to-sibling and through-nesting conversions fall out of the same chain arithmetic. The writer is a promoted typed command, **`ui.morph.mount(morph, board, pt)`** beside `ui.morph.place` — the re-parenting writer with the retract-carried, no-op-suppressed batch (unchanged parent and position write nothing). Chrome morphs (parent = the screen) have no presented-board chain and place as always; the boundary is a board-plane boundary. The release test reads the moved payload's top-left — the frame's new corner — against the embed frame's root rect, half-open (top-left inside); the top-left decides, not the body. Nothing clamps the converted position (the pickup precedent: pan finds it).

Resize stays in-frame: the ring's commit is parent-relative geometry on the morph it rings, with no boundary semantics.

### 5. Cycles are defined behavior

A embeds B embeds A must not overflow. The assembly walks the ancestor boards before splicing — the chain of boards already being presented above the frame — and a cyclic target **degrades to the bordered empty card**: the chrome tree alone, no nested plane, a containment diagnostic on the log channel (the standard total-view posture: the degradation is defined behavior, not a throw riding per-morph containment). The same degradation covers an embed whose value is absent or not a board ref. A shared sub-board under two parents is not a cycle — the check is per-chain, so a DAG of embeds presents everywhere it is wanted.

### 6. The clip rule (closing open question #13's residual)

Every section's paint and hit region is its own bounds intersected with its parent's accumulated clip — recursive composition, already the compositor's law (`flatten`/`paint_section` intersect own bounds into the ancestor clip on the way down). The embed is the forcing case and the rule already answers it: a nested plane exceeding its embed frame paints and routes only inside the frame; a frame exceeding the viewport clips at the viewport; the border, a frame child, sits inside the frame's clip by construction. ADR-0010's "browser resolves the nested transform chain" is now spelled to the bottom: the chain is the clip chain, there is no per-level escape hatch, and nothing new is enforced — the compositor's existing walk is the rule. (Two genuinely new payload rules rode in with the recursion, both fixing latent bugs the raw arithmetic carried since ADR-0074: the `resized` commit's rect is computed parent-relative — the ring's own section position anchoring it — because inside a panned plane root-absolute is not parent-relative; and the gesture ghosts — the select-mode ring and the drag outline — translate their parent-relative forms by the accumulated ancestor chain, so a sub-morph's ring ghosts where the ring will land, not where the raw coordinates happen to fall on the screen. The delivery insets the stroke unchanged.)

### 7. Failure containment stays per morph, recursively

A sub-morph whose render fails drops its own frame; the embed window renders around it (the containment diagnostic names the chain). A failed `ui.board` render — the chrome clause itself — drops the whole embed frame under ADR-0054's per-morph rule, the rest of the plane rendering. Nothing nests an error boundary inside the window; the per-morph boundary is already at the right granularity.

## Consequences

**Easier:**

- The iframe case exists: two boards visible at once, the sub-board live — its buttons dispatch, its editors take the caret, its selection rings — with zero protocol changes and zero view cooperation. Every future "show me a board here" surface (preview panes, pickers, side-by-side) is a morph authoring decision.
- The scrolling vocabulary is uniform: one gesture (wheel or empty-drag), one commit shape (`ui.event.scrolled`), one clamp law, at two levels. A third level would be more of the same.
- The machinery is proven recursive where it was single-plane: the envelope table is a tree walk, and the editing machinery's uniformity is enforced by the same code path, not by a second implementation.

**Harder:**

- Whole-plane re-invocation is now whole-**forest** re-invocation: every embed re-invokes its sub-board's views every batch, and nesting multiplies invocation cost the way board count multiplies it today. Fine at demo scale; ADR-0040's measured-need gate stands.
- The section-id → morph mapping is a tree, not two flat tables — consumers of scene structure (the rects hook, the drag-frame walk) must know frames can sit below a plane that sits below a frame. The drag-frame walk's plane recognition generalized accordingly (a frame's parent being the root **or a scrolled-capturing plane** names the boundary).
- Two truth sources for the border inset (the machinery's splice arithmetic, the chrome's drawing) must agree at 1 logical pixel; the constant is machinery's and the chrome draws to match, the resize-ring-stroke precedent.

**Rejected alternatives:**

- **Morph-parented morphs as the embed** (the embed morph is the sub-morphs' parent): opens the groups/clipping-containers door the charter keeps shut; re-parenting on navigate; the envelope and gesture machinery would need parent-of-parent disambiguation everywhere. The machinery-side splice delivers the same visual with none of the schema churn.
- **Embeds present browse-only in v1**: defensible on effort, indefensible on the drag-out minimum — press-select is how drags begin in select mode, so browse-only embeds could not offer even that. Rejected in favor of full recursion (decision 4).
- **View-side splicing** (the `ui.board` render clause emits the plane and the sub-frames): views are frame-local and pure; enumerating another board's morphs is assembly, and the envelope table would need tree parsing to find it. The machinery splice keeps the mapping structural.
- **Per-embed zoom or themes**: out of scope (ADR-0100's future-ADR note covers per-board themes; zoom has no second consumer).

## Follow-up work

- Whether `ui.board`'s pun flips to the automatic default presentation for board refs — recorded open (DESIGN.md #67), reopening on the first board-picker or preview-pane surface that wants it.
- Off-viewport culling stays deferred (ADR-0055's stance); nesting raises its cost but not its need.
- Inner-scrolling regions (a view capturing `scrolled` inside a morph) remain the ADR-0055 additive refinement; the nested plane is machinery's version of the same shape.
- The e2e probe gains embed rows (pan an embed, cross-boundary drag, cycle degradation) when the browser half of the gesture wiring lands in a browser-testable state.

## Glossary and doc sync landed with this record

`ui.board` punned (render clause, `ui.view.of`, the `ui.board.viewport` declaration, tests), `ui.board.viewport` the attr, `ui.board.window.style` the border resource, `ui.morph.mount` the re-parenting writer; demo boards `demo.board.gallery.embeds` and `demo.board.gallery.embeds.pan` with the values-gallery specimen, the cycle exhibit, and the panned-state golden (ADR-0065); DESIGN.md's ADR index, the open-questions table (#13 resolved, #67 opened), and browser.md's cross-board-presence paragraph.
