# Workstream: button-presets

Charter (seeded from triage in the primary workspace — the large/mini preset work already in @): turn the hand-rolled button-shape code scattered across the demo into a small set of standard button components with a declared component contract — preset styles used consistently by the UI, an official disabled convention, a typed schema for `db.command.button_style`, and a props-map signature — and replace the demo's remaining button-like sections with the standard components.

## Problem

Buttons landed as ad-hoc vocabulary: `ui.button.large` and `ui.button.mini` (the triage commit) are positional 5-slot clauses whose disabled state is an `{}` sentinel on the fourth slot, `db.command.button_style` is typed `db.entity()` with a literal `// TODO` where its constraint should be, and the demo still hand-rolls button-like sections — `demo.inspector.button` (eight call sites across the inspector's nav/create/morph tiers), the inspector's mode toggle (its own marked variant), and the editor's add/save/reset bar (three third-width rects). Each site restates geometry and capture sets, and nothing validates that a value assigned to `db.command.button_style` is actually a button component.

## Decisions already made at triage (do not relitigate)

- **Preset roster stays minimal.** No medium size until a call site demands one (presets are cheap entities, added later without ceremony). Stretch-to-fit is a _layout_ concern, not a button variant — it rides the ADR-0079 `ui.layout` vocabulary rather than a `*.fit` preset family (which would explode combinatorially); the editor's save bar is the eventual customer. A **toggle preset** (`ui.button.toggle`) joins the roster as its own component — the inspector's mode toggle is a real repeated pattern, and it is semantically an action-state display, not a gesture button (it always captures, both states switch the mode).
- **The component contract is a schema.** A `ui.button.preset` schema entity; `ui.button.large`, `ui.button.mini`, and `ui.button.toggle` stamp `db.schema(ui.button.preset())`; `db.command.button_style` retypes to `db.attr.type(ui.button.preset())`, killing the TODO — the validator's existing schema-ref check does the work for free (a schema ref is a type expression, the `db.type` subsumption walk). What the schema cannot check is the clause's arity/signature — that stays convention, documented in the schema's `db.doc`, and pinned by a doc-test that applies every member and checks the tree shape.
- **Signature is `[sec, params, label]`.** Props-map-then-content, mirroring `ui.section(props, children)` / `ui.text(props, label)`. The params keys are **new `ui.button.*` attrs** — `ui.button.position()`, `ui.button.width()`, `ui.button.events()` — not a passthrough of section props: the preset owns height (a full `ui.section.size()` in the map would raise an ownership ambiguity the dedicated keys avoid), and the map stays extensible (alignment etc. later without breaking call sites). **Disabled = absent `events`** — no capture prop, the `*.style.disabled` chrome — matching ADR-0080's absence-is-meaningful flavor; the empty-set sentinel retires.
- **The disabled convention is official.** Absent/empty events ⇒ captureless + disabled style is _the_ standard, documented in the schema entry and the ADR (browser.md's "captureless-disabled" wording becomes the citation).
- **Replacement plan.** `demo.inspector.button` → `ui.button.mini` (its `enabled` flag maps directly to the events key; the presets' `{pointer.down, click}` capture vs. the chrome's click-only — passing both is harmless, chrome doesn't fight the board plane's pan). The editor's add/save/reset bar → three minis at computed widths (the stretch question's customer until `ui.layout` absorbs it). The mode toggle → `ui.button.toggle`. Picker rows (ADR-0086) stay hand-rolled — list items with a current-mark, not actions. Home launch buttons are already standard `db.command` morphs, untouched.

## Slices

1. **ADR-xxxx: button presets and the component contract** — the decision record: the preset schema and typed attr, the `[sec, params, label]` signature and its new `ui.button.*` params, the absent-events disabled convention, the toggle preset, and the stretch-to-fit deferral to layout (with the reopen condition: a real call site that `ui.layout` cannot serve).
2. **Schema + typed attr** (glossary-first, per the code conventions): mint `ui.button.preset`, stamp membership on the three components, retype `db.command.button_style`; the schema `db.doc` states the clause-arity contract the validator cannot check.
3. **Signature migration** — `[sec, params, label]` with `ui.button.position()/width()/events()`: rewrite `ui.button.large`, `ui.button.mini`, and the `db.command` render's apply; migrate every `demo.mnt` call site; the pinned geometry/capture tests in `runtime.rs` and the drift tests update.
4. **Toggle preset** — `ui.button.toggle` with its own size band, chrome drawn from the shared button style family, the active mark a parameter; `demo.inspector.toggle` rewritten on it; the gallery board gains the toggle and the disabled variants.
5. **Replace the demo's button-like sections** — inspector tiers onto `ui.button.mini`, the editor's save bar onto three minis; golden screenshots re-blessed (`docs/screenshots/gallery/button.png`, the inspector suites); the demo prose citing pixel coordinates updated.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index line for ADR-xxxx (and the glossary summary row for `ui.button.preset` if the table grows one).
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slice.
- `docs/browser.md` — the standard-button paragraph picks up the preset-schema and signature vocabulary.
