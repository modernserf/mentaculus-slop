# Workstream: input-presets

Charter (seeded from triage in the primary workspace): split the visual text input out of the editors the way ADR-0102 split the button out of `db.command` — a standard `ui.input` component (a preset schema with headline and body variants) owning the chrome, band, and face of a one-line editable field, and the editors rebuilt on it as thin semantics: `value.editor` on the headline variant, `db.entity.editor`'s rows on the body variant, and the REPL's input migrated onto the body variant, closing ADR-0082's standing deferral.

## Problem

The standard editors render their editable lines through `ui.field.view` — the bare ADR-0053 editing section (selection rect, buffer text, caret prop) with no chrome: the caller paints the frame background (`ui.style.card`), passes its text style and `ui.style.field.select` positionally, and restates the geometry per call site (the 4-logical-pixel left gutter, the 3-pixel vertical centering, the 20-pixel band). Nothing validates that an editing field draws like an editing field, and there is no bordered, backgrounded **input** a new view can mount — the visual identity of an editable field exists only as scattered arguments to the mechanics walk, exactly the ad-hoc state the button family was in before ADR-0102. Meanwhile ADR-0082's explicit deferral — "the REPL's migration onto `ui.field`" — still stands: `repl.session` renders its own field band beside the transcript, prompt drawn inside the field.

Wanted: `ui.input` — a one-line text input with a 1px rectangular foreground border and solid background, selection highlighting, the blinking cursor (already compositor machinery — ADR-0053's `ui.section.caret` prop, blink phase browser-local), variable width and fixed height, in height-appropriate variants for the headline and body faces.

## Decisions already made at triage (do not relitigate)

- **The component contract mirrors the button roster.** A `ui.input.preset` schema entity; `ui.input.body` and `ui.input.headline` stamp `db.schema(ui.input.preset())` — the ADR-0102 posture (schema stamp, the contract's clause-arity documented in the schema's `db.doc` and pinned by an executable test attr applying every member and checking the tree shape), extended to fields. No assigned-style attr exists yet (`db.command.button_style`'s analog is a future need), so the schema's job at triage is the contract and the gallery's apply-a-stored-preset exhibit, not attr validation.
- **Signature is `[sec, params, state]`.** Props-map-then-state, mirroring the button's `[sec, params, label]` and `ui.section(props, children)`. The params keys are new `ui.input.*` attrs — `ui.input.position()` (required, a `ui.position`), `ui.input.width()` (required, a float in logical pixels), `ui.input.events()` (optional, a `ui.capture`; default the editing set `{pointer.down, pointer.move, key}`). The state slot is the `[buffer, caret, anchor]` triple — `ui.field.edit`'s state shape verbatim — so an owner's handle clause pipes delivered events through the shared walk unchanged. The variant owns the height band and face; a size key in the params map would raise the ownership ambiguity ADR-0102's dedicated keys avoided.
- **The component is render-only.** The preset draws chrome + field tree; the owning view keeps its handle clause, edit commands, and submit semantics — the `db.command`/`ui.button` division of labor: the component is the paint, the view the intent. `ui.field.view` stays the bare, chromeless field walk (ADR-0082's citation intact); the presets wrap it with the chrome and the editors stop calling it directly.
- **Disabled = absent events.** ADR-0102's official spelling reused — a captureless input is a read-only field, rendered with the disabled chrome. No second way to spell it.
- **The variants own face and band.** `ui.input.body` — the body face at 1× (`ui.doc.style.body`), line height 14, band 20 (the field band today); `ui.input.headline` — the headline face at 1× (16px, the `ui.button.label.style` precedent), line height 16, band 22. Height = the face's line height + two 3-logical-pixel vertical pads, the rule the current field already follows; tests pin both bands.
- **Chrome is variant-owned style entities** (the restyle-the-entity precedent): each variant carries its background fill, its 1px rectangular foreground stroke border (radius 0 — ADR-0090's quantized corners), and its text style; the shared `ui.style.field.select` remains the one selection highlight both variants reference.
- **The cursor is already machinery.** The caret prop is compositor-painted, focus-gated, and blinked at the browser's cadence (ADR-0053); the input just places it. No new display state, nothing in the log.
- **The prompt leaves the field.** The REPL's `> ` prompt moves to a text section beside the input; `ui.input` stays prompt-free — a plain one-line input. The REPL keeps `repl.session.edit`/`submit`/its buffer attr; only the render changes.

## Slices

1. **ADR-0103: the input component contract** — the decision record: the preset schema, the `[sec, params, state]` signature and its params attrs, the render-only stance, the absent-events disabled convention, the variant bands and faces, the chrome style entities, the prompt ruling, and `ui.field.view`'s disposition.
2. **Schema + variants** (glossary-first, per the code conventions): mint `ui.input.preset`, `ui.input.body`, `ui.input.headline`, the params attrs, and the style entities; the executable contract test pins signature and tree shape per member.
3. **`value.editor` onto `ui.input.headline`** — headline face, band 22, the size-write arithmetic updated; render/handle tests and the editors gallery goldens re-blessed.
4. **`db.entity.editor` rows onto `ui.input.body`** — per-row inputs gain the chrome; the identity row and the add/save/reset bar (ADR-0102 minis) unchanged; tests/goldens.
5. **REPL onto `ui.input.body`** — the prompt beside the field, transcript bands untouched; the ADR-0082 deferral closed in its amendment note; tests/goldens.
6. **Gallery + doc sync** — the editors gallery gains the variants and the disabled variant through a small exhibit view applying stored presets (the ADR-0102 `demo.gallery.preset` precedent); browser.md's editors paragraph and REPL section, DESIGN.md, and the WORKPLAN row updated.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index line for ADR-0103 (and the glossary summary row for `ui.input.preset` if the table grows one).
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slice.
- `docs/browser.md` — the standard-editors paragraph and the REPL/session prose pick up the `ui.input` component vocabulary.
