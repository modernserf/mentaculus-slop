# Workstream: gesture-feedback

Charter (seeded from triage in the primary workspace — the "views vs sub-morphs / where does pressed state live" discussion already in @): give the button family a pressed state as a machinery-applied declarative styling rule keyed on the live grab, write the derived-content-vs-stored-content policy line into the docs, and open the named question of unlogged session state.

## Problem

A pressed button should invert its palette until the release — the same visual family as a selected toggle (which inverts through the tone), but through the foreground. Nothing in the current model has a home for that state:

- **Views managing it** means per-button attrs on the owning morph (`db.entity.editor`-style: one attr per button's pressedness), written from a handler that would have to track press and release per button — the manual-UI-bookkeeping posture the codebase has been steadily abstracting away (ADR-0102/0103's component presets, ADR-0126/0127's tag unification). And it would be log state for state that dies with the gesture.
- **Sub-morphs managing it** means render-time morph minting and lifecycle, which collides with two load-bearing invariants: render is pure (`ui.view.render` performs nothing, ADR-0054) and the browser layer holds no independent mutable state. Synthesized sub-morphs are not data, and per the architecture nothing that is not data should be a morph.
- **The renderer ad-hoc drawing it** (the drag-rectangle way) is rejected — no per-component knowledge in the compositor.

The gap is real but narrow: the machinery already tracks exactly the fact "which section holds the pointer stream between down and release" — the grab. The caret hoist (ADR-0103's amendment), the chrome shadow (ADR-0057), and the select-mode ring (ADR-0070) are all precedent for the assembly applying a uniform styling rule keyed on machinery-known state with zero view code. Pressed chrome is that pattern applied to the grab. Classic Mac backs the division: `TrackControl` did the hiliting, the app got one click — the manual bookkeeping in classic app code is control _values_ (the durable tier), not pressedness.

## Decisions already made at triage (do not relitigate)

- **Pressed is gesture feedback, not state.** It exists only between `pointer.down` and the release; it never enters the log, never appears in a command, and is not a view param. The click — the command stamp — is the record of the gesture (ADR-0059's CQRS division). The renderer does not draw pressed ad hoc; the assembly applies a _declarative_ rule to the live grabber.
- **The declaration is preset-owned chrome plus a section prop.** Each ADR-0102 preset member gains a pressed style entity — `*.style.pressed()`, the inverted-foreground recipe, the sibling of the existing `*.style.disabled`/`*.style.toggled()` roster — and the preset's section stamps a prop naming the pressed chrome ("when grabbed, look like this"), consistent with "the component is the paint, the view the intent" (ADR-0103). Only capturing sections can become grabbers, so a text field never inverts unless its component opts in.
- **The assembly paints the grabber with its pressed chrome for the grab's duration.** Paint-time only — the provisional pan offset precedent (ADR-0055: a paint-time-only offset the hit-test ignores). Routing, hit-testing, capture, focus, and the reconciler's delta equivalence are untouched; the drag outline and resize ghost (ADR-0061/0074) stay browser-side local feedback exactly as they are (DESIGN.md #37's escape hatch unchanged).
- **Toggled stays durable.** `ui.button.toggled()` read at render, flipped by a stamped command — unchanged. The same visual family landing in two tiers (pressed = machinery/gesture, toggled = log/state) is the taxonomy working, not a wart. Pressed+toggled precedence is an ADR question (below).
- **The content rule for views is derived-vs-stored, not focused-vs-anything.** Views whose content is derived from data (`db.query` rows, `db.entity.editor` rows) render sections and own state through declared params (ADR-0080) and commands; views whose content is itself stored morphs (the board, the embed, ADR-0104) present sub-morphs, long-lived and user-authorable. The bridge is **promotion by gesture, never by render**: when a rendered row should become a first-class thing (draggable, editable in place), the gesture mints or re-parents a real stored morph through the existing stamped verbs (the pickup/copy precedent, ADR-0133) — render never mints. This goes into `browser.md` prose (the sections-vs-morphs distinction already implies it); no ADR until a real consumer appears.
- **Transient state is a three-tier taxonomy worth naming.** Logged state (what the gesture did — commands, correct as-is), session/draft state (buffers, carets, selection, focus — currently logged via per-keystroke commands, defensible), and gesture feedback (pressed, drag outline, hover — machinery, never stored). The session tier gets a named open question, not a decision: if per-keystroke undo ever hurts, the expected shape is an unlogged session overlay — an EAV layer with the same predicates that dies with the session (the per-run rollback of ADR-0064 shows the machinery can scope visibility). Not now; the point is that "state in the DB model" and "not every edit in the log" can both stay true.
- **Hover is out of scope but shares the mechanism.** 7.7's deferral notes that hover should ride the same declarative prop when it lands.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Prop shape.** How the pressed chrome is declared: a prop naming a style entity outright (`ui.section.press(some-style)`) versus a boolean prop the assembly resolves against variant-owned chrome (`*.style.pressed()` per preset member). The boolean form keeps chrome ownership with the variant (the ADR-0103 rule) but needs the assembly to know the preset family; the style-naming form is uniform machinery but lets call sites name arbitrary chrome. Pick one; record the toggle case: `ui.button.toggle` never disables and always captures, so its press feedback exists in both toggled states — precedence between `pressed` and `toggled` chrome must be pinned (and the gallery depicts it).
- **Scope of the rule.** Buttons only for v1 (the `db.command`/`ui.button` preset family), or any stamped section? The narrow version keeps the first consumer honest; the broad version is the caret-hoist's full generality. Also decide the interaction with the click-commit retargeting (ADR-0127): the press grabs the frame, the release retargets the click to the deeper button — the pressed chrome must track the _grabber's subtree containing the pointer_ (a frame-level grab over a pressed-stamped section paints that section), or the button stays inverted for the whole frame-grab duration. Pin the exact subject of the rule.
- **Machinery mechanics.** Where the rule lives in the assembly/compositor (a paint-time style substitution on the stamped section, the caret-hoist shape) versus a machinery sibling section (the chrome-shadow shape) — and what the drift/golden tests pin: pressedness is time- and pointer-dependent, so goldens pin the unpressed rest state, with unit tests (not goldens) covering the pressed transforms.

## Slices

1. **ADR: pressed chrome** — the grab-keyed declarative styling rule: the prop shape decision, the per-preset pressed styles (the inverted-foreground recipe, ADR-0102 amendment), the rule's subject pinned against ADR-0127's retargeting, the toggled-precedence case, the paint-time-only statement (ADR-0055 precedent cited), and the hover follow-up named.
2. **Implementation: the prop and the rule** — the prop end to end (`emit.rs`/`reconcile.rs`, wire format), the assembly's pressed-chrome rule with unit tests (grab paints, release unpaints, non-stamped sections unaffected, retargeted-click frame-grab case), the ADR-0102 presets stamping it, the demo gallery board's button page depicting pressed and pressed+toggled variants, goldens re-blessed.
3. **Docs: the state-tier policy** — `browser.md`: the derived-vs-stored content line in the Views section (promotion by gesture, never by render), the three-tier transient-state statement in the invariants/policy vicinity, and the new open question (unlogged session overlay) in Open Questions; `DESIGN.md`'s consolidated open-questions list synced (the shared-file-sync rule).

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index line for the pressed-chrome ADR and the consolidated open-questions entry for the session overlay.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/browser.md` — per slice 3 (the policy prose and the open question).
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.

Status: merged into main on 2026-12-11.
