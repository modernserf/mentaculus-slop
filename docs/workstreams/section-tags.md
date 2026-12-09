# Workstream: section-tags

Charter (seeded from triage in the primary workspace — the click-dispatch discussion already in @): give sections a stable, author-chosen tag that rides the click event, retarget the click commit to the deepest click-capturing section under the grabber, and replace the demo's region-test click dispatches with tag unification.

## Problem

The compositor event already carries a source section — `Event { section, kind }` (`src/render/scene.rs`) — but for a click that section is never the button. Buttons capture only `{ui.event.click}` (ADR-0102's presets), the press falls through to the frame whose capture set is the subtree union, and `pointer_up` addresses the committed click to the grabber — the frame. The runtime boundary then strips even that: `event_box` builds `ui.event.click(ui.position(x, y))` with the point as the only payload, and sections are anonymous anyway (the emitter assigns sequential protocol ids in walk order, churned by every re-render). The only dispatch mechanism views have left is region-testing: `demo.inspector.click` is a nested try/else ladder over hardcoded frame-local pixels with every button's geometry stated twice — once in the preset call sites, once in the ladder — and the entity editor's add/save/reset bar repeats the pattern ("the region test routes them", browser.md). Disabled buttons are emulated inside the ladder by a guard read failing (the selection read, the history head), not by the captureless-disabled convention ADR-0102 already declared.

## Decisions already made at triage (do not relitigate)

- **A tag prop on the section vocabulary.** `ui.section.tag()` — an opaque value prop, absent = untagged, carried through the emitter onto the protocol section and reported verbatim on the click event. The tag is the only stable identity a section can carry (protocol ids are walk-order-assigned and churn on re-render). Presets set it; ADR-0102's presets gain it. Uniqueness is not enforced globally — the subtree scoping below keeps collisions local.
- **The click commit retargets.** At release-inside, the compositor re-resolves the click's source to the deepest section within the grabber's subtree whose bounds contain the release point and which captures `ui.event.click` — topmost-first, the press hit-test's own rule — and addresses the event there. Grab semantics unchanged: the frame still owns the press/drag stream; only the click commit's `section` field becomes button-exact. Where no deeper click-capturing section contains the point, the click lands on the grabber exactly as today.
- **Captureless-disabled becomes mechanical.** A disabled button renders captureless (ADR-0102's convention); its subtree then contains no click-capturing section at the point, the retarget finds nothing, and the click no-ops by the same rule that already drops clicks over chrome's empty areas. The ladder's guard-read-as-disabled emulation retires.
- **Click-only retargeting.** The gesture commits (`moved`/`resized`/`scrolled`) and the pointer stream stay grabber-exact — ADR-0061/ADR-0070's grabber-exact discipline is untouched. Only the click commit re-resolves, and only within the grabber's subtree.
- **The dispatch becomes unification.** With the tag on the event, the inspector's ladder and the editor bar's region tests become pattern matches — the shape is
  `try ui.event.click(_, "home") = event then … end`
  per tier (the point slot wildcarded where position does not matter). The presets' positions become the single source of geometry; the duplicated ladder arithmetic dies.
- **Migration is honest, not total.** The inspector ladder and the editor bar migrate; every other click-capturing nested section (picker rows, gallery buttons) is audited and migrated only where the reading improves. Region tests stay legal — the ladder is not banned, it is no longer the only tool.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **Event shape.** How the tag rides the event value: a second slot on `ui.event.click(pos, tag)` — breaking single-slot patterns like the shape card's `ui.event.click(_)` (box patterns require arity match, so every existing click handler migrates) — versus a widened envelope or a sibling event kind. Pick one; amend the event vocabulary entries and ADR-0052's delivery table, and migrate the existing handlers in the same slice.
- **Retarget rule scope.** Apply whenever the grabber's subtree contains a deeper click-capturing section containing the point (broad — also serves plain nested-section morphs, but changes any view relying on grabber-exact clicks), versus only when the press rode a frame's subtree union (narrow — needs the emitter to mark which capture sets are unions). Decide, and record the moved-button case: the retarget reads the release-time tree, so a button that moved between press and release is found where it now paints.
- **Tag identity.** What the presets stamp and handlers unify against — the label text, a name, or the action's value (e.g. the `db.command` box for board buttons) — and whether `ui.section.tag()` validates anything. The inspector's tier names should fall out of the choice naturally.

## Slices

1. **ADR: the section tag and the tagged click event** — the vocabulary decision record: the `ui.section.tag()` prop, the emitter/wire carry (ADR-0051 decision 4's event format amended), the event-shape decision, ADR-0052's click row amended.
2. **ADR: click-commit retargeting** — the compositor rule, the scope decision, the mechanical disabled-button story, the back-compat statement (no deeper click-capturing section ⇒ grabber, exactly today's behavior); amendments recorded for ADR-0102 (presets stamp tags; the disabled convention becomes enforcement, not emulation) and ADR-0111 (the click's payload stays frame-local — the tag identifies, the point still addresses).
3. **Compositor + emitter** — the tag prop end to end (`emit.rs`/`reconcile.rs`, the wire format), `pointer_up`'s retargeting rule with unit tests (button wins over frame, frame-only still lands on frame, disabled drops, moved button found at release), the JS compositor matched.
4. **Runtime delivery** — `event_box` carries the source; the owning-morph resolution rides the retargeted section's frame (machinery unchanged — `owners` already maps inner sections); existing click handlers migrated per the event-shape decision; the drift tests update.
5. **Migration** — the ADR-0102 presets and `demo.inspector.button` stamp tags; `demo.inspector.click`'s ladder and the editor bar's region tests become tag unification; the audit of the remaining click-capturing nested sections; goldens re-blessed (`docs/screenshots/`, the inspector suites); the demo prose citing pixel coordinates updated.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines for the ADRs landed from the reserved range.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/browser.md` — the captureless-disabled paragraph (the convention becomes mechanical) and the editor bar's "the region test routes them" wording pick up the tag vocabulary.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.
