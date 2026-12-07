# Workstream: screen-theme

Charter (seeded from triage in the primary workspace): theme stops being a board attribute and becomes a screen-level user preference; the board background paints the theme's background slot; the screenshot suite gains a setup mechanism, smoke-tested with one dark full-screen golden.

## Problem

Theme ownership is wrong and the rendering has two visible gaps:

1. **Theme rides the board.** `ui.board.theme` (glossary) is read by the driver off the presented board and spliced into the scene root's `ui.section.theme` (`src/runtime.rs`, the `render()` assembly), so navigating recolors the whole UI. Theme should be the user's current preference — consistent across navigation — not a board-level design decision. The global-selection policy has been open since ADR-0002 (DESIGN.md question #28); the board-carried attr was only ever "the v1 mechanic" (ADR-0054).
2. **The board background is an accident.** Nothing paints the plane behind the morphs: the compositor clears to transparent, the byte goldens flatten onto white (`render/golden.rs`), and the browser canvas sits on a white page. A dark theme today renders dark morphs on a white viewport.
3. **The screenshot suite cannot set presentation context.** Goldens render stored state only; testing.md explicitly defers the presentation-context override question (render a component _as if_ themed — or focused, or hovered) to "the dark-mode work", which is this workstream.

The working copy already carries `demo.theme.dark()` (classic inverted) in `docs/demo.mnt`; it rides the seed commit.

## Decisions already made at triage (do not relitigate)

- **Theme belongs to the screen.** New `ui.screen.theme` attr (`color.theme`, cardinality one) and a `ui.screen.set_theme` command (set-replace with the no-op suppression — the `ui.screen.mode.set` precedent). The driver reads the theme off the screen singleton; `ui.screen.navigate` never touches it, so cross-navigation consistency falls out. Absent theme → the compositor default (the existing fallback posture). `ui.board.theme` is retired outright — glossary entry, the three demo boards' attrs, and every prose reference — with per-board themes left for a future ADR if a real need appears. Carrier discrimination in `emit.rs` becomes structural (screen = carries `ui.screen.size`, morph = carries `ui.morph.parent`, else board). Resolves DESIGN.md #28.
- **The board background is machinery.** New `ui.style.background()` (fill = the `color.background()` slot, sibling of `ui.style.shadow` and `ui.style.ring.*`); the driver splices a full-viewport background rect as the first draw under the root. Theme-resolved at draw time, so `ui.screen.set_theme` recolors on re-render, and board-hidden keeps the themed backdrop (the plane section stays). Light goldens are expected to re-bless byte-identical (classic background is white) — verify, don't assume.
- **Screenshot setup is a carrier clause keyed by golden path.** A carrier entry may carry a setup clause alongside its `test.screenshot` attr; the runner executes the setups whose head path unifies with path P on that carrier's fresh session, then renders P — path-keyed so a multi-golden carrier does not leak one golden's setup into another. This is the general answer to testing.md's deferred question (theme now; focus/hover overrides later ride the same mechanism).
- **The setup clause attempts the `test.screenshot` pun.** Sketch shape (illustrative — exact spelling pinned by the ADR spike):

  ```
  ui.screen.root(
      db.id("01a22e1e-620a-71c2-9aed-134a76e0143a")
      // ... existing attrs ...
      test.screenshot("docs/screenshots/demo-dark.png")
      test.screenshot("docs/screenshots/demo-dark.png", _)::
          db.command.execute(_, ui.screen.set_theme(demo.theme.dark()))
      end
  )
  ```

  The head's second slot binds the carrier; a subject-open `ui.screen.set_theme` completes its screen slot against the carrier (the `db.command` subject-open completion precedent — the runner is the gesture context). Whether arity-2 `test.screenshot` heads coexist with the attr cleanly is the spike's deliverable; the documented fallback is a separate `test.setup(path)` clause name. Either way the ADR records the rule and the `test.screenshot` glossary doc grows the setup sentence.

- **The smoke test is full-screen.** One new golden, `docs/screenshots/demo-dark.png`, carried by the screen singleton itself — chrome and inspector in frame — with the setup clause flipping to `demo.theme.dark()`. The gallery morph keeps its single light golden; a dark gallery golden is not added (the goldens-are-few policy).

## Slices

1. **ADR-0100: theme is a screen-level preference** — the decision record: ownership move (`ui.screen.theme` + `ui.screen.set_theme`), navigation independence, `ui.board.theme` retirement and the structural carrier discrimination, the machinery background rect, and the DESIGN.md #28 resolution. Screenshots setup is deliberately _not_ in this ADR.
2. **Engine: the theme moves** — glossary entries (`ui.screen.theme`, `ui.screen.set_theme`; `ui.board.theme` retired; `ui.style.background` added), the driver read path and `render_isolated` re-themed from the screen singleton, `emit.rs`/`reconcile.rs` updates (structural carrier discrimination; the root background rect), the demo boards' attrs dropped, re-bless of the manifest goldens, and the unit tests that read theme off boards updated.
3. **ADR-0101: screenshot setup** — the presentation-context mechanism: the pun-vs-fallback spike result, path-keyed execution and runner ordering (setups for P run on the fresh session before rendering P; per-carrier fresh sessions already exist), and the framing that resolves testing.md's deferred display-state question.
4. **Runner: setup execution + the dark screen golden** — the runner's setup walk, the screen singleton's manifest attr + setup clause, `docs/screenshots/demo-dark.png` blessed, the `emit.rs` manifest test's expected path list and carrier list extended (the screen singleton becomes the first screen carrier), and the `test.screenshot` glossary doc updated.
5. **Docs sweep** — `ui.section.theme`'s "provisional" doc (resolved: the screen chooses), browser.md's current-theme-selection open question and theme prose, testing.md's display-state-galleries paragraph, and the demo doc entries that mention board theming.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test` (the drift tests police every `.mnt` and doc example), `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines for ADR-0100/0101, question #28's resolution in the open-questions agenda and summary table, and the glossary table rows (`ui.board.theme` out; `ui.screen.theme`, `ui.screen.set_theme`, `ui.style.background` in). The question-table edits land in the workstream as the docs change — the sync tests require it — so the merge summary verifies no drift rather than introducing the rows.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices (the 8.9 pattern).
