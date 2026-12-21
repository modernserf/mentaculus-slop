# ADR-0248: `ui.input.multiline` and `string.editor` — Commit/Reset in the inspector and field-local scroll

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

ADR-0103's input component contract is `[sec, params, state]` render-only with the `[buffer, caret, anchor]` triple and absent `ui.input.events()` spelling disabled. Its two variants own fixed bands and faces; there is no multiline variant, no preset height/scroll key, and no bundled face can paint non-ASCII glyphs. The standard editors edit canonical source (`value.editor`) or a single-line expression row (`db.entity.editor`); no field lets a user type plain prose. The workstream decided `string.editor` is the consumer value view and the first multiline input customer, with its action controls in the view's inspector extension section (the `db.command` editor / bitmap-editor precedent), labels **Commit** and **Reset**, command verbs `submit` and `reset`. The inspector extension is already the per-view editor home (ADR-0144/ADR-0146), stays live in both modes through the palette exemption, and the pane's extension band is 136×128 (ADR-0145/ADR-0148). Migrating `db.entity.editor`'s frame bar is separate backlog [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md).

## Decision

**`ui.input.multiline` is a render-only input preset variant; `string.editor` is a value view of `string()` rendering that preset, committing and resetting through its inspector section, with field-local scroll carried as a declared view param.**

### 1. The multiline preset contract

- **Signature and state unchanged**: `ui.input.multiline(sec, params, state)` with `state = [buffer, caret, anchor]`; render-only, owning its chrome and face. It stamps `db.schema(ui.input.preset())` and joins the roster contract (the preset schema's tests pin all three variants).
- **Params keys**: `ui.input.position()` and `ui.input.width()` required as before; new optional **`ui.input.height()`** (float logical pixels; absent = three-row default 48 = 3×14 line height + 2×3 pads) and **`ui.input.scroll()`** (int first visible visual line; absent = 0). Reused keys: `ui.input.events()` (absent = captureless-disabled via `ui.input.multiline.style.disabled()`), `ui.input.focused()` (caret strip passthrough), `ui.input.tag()` (stamped on the walk's field section). The variant owns line height 14 (body face at 1×), the 4-pixel side gutters and 3-pixel vertical pads; visible rows are `max(1, floor((height - 6.0) / 14.0))`.
- **Capture set**: the wrapped walk's own capture is `{pointer.down, pointer.move, key, text}` — the multiline field is the first consumer of `ui.event.text` (ADR-0249); the preset strips the walk's capture and stamps `ui.input.events()` on the outer section exactly as the one-line variants do. Chrome styles are `ui.input.multiline.style()` and `.style.disabled()` (the squared foreground stroke + background fill and the doubled dither stroke), face style `ui.input.multiline.text()` (body face, 14px, foreground). The outer section carries `(w, h)`.

### 2. `string.editor`: view, params, commands

- **View**: `ui.view.of(string())`; the morph value is the string subject; the buffer is plain content (never source notation, quoting, or a parsed form). The view renders content only — one `ui.input.multiline` filling the morph frame at `(0,0)` with the morph's width and height, scroll from its param, events `{pointer.down, pointer.move, key, text}`, and tag `string.editor`. No entity-attr binding, no inspector attr picker, no rejection branch (any string is valid): editing an entity's string attr stays with `db.entity.editor`.
- **Declared params**: `string.editor.buffer()` (1-item, no default — absence derives from `ui.morph.value` via `string.editor.text`), `string.editor.caret()` (int, default 0), `string.editor.anchor()` (int, default 0), `string.editor.scroll()` (int, default 0 — the field-local scroll), and `string.editor.column()` (float, no default — the remembered preferred x for vertical navigation across visual lines; absent derives from the caret's current x, horizontal edits retract it, vertical moves write it).
- **Handle**: a `pointer.down` sends `ui.focus(morph)` (the click-to-focus policy), then every event pipes through `ui.field.multiline.edit` over the read buffer/caret/anchor/scroll/column and geometry, and the resulting five values commit through `string.editor.edit`. **Enter inserts a newline** — there is no keyboard Commit chord in v1; Commit is the inspector gesture.
- **Commands**:
  - `string.editor.edit(morph, buffer, caret, anchor, scroll, column)` — retract-carried writes for buffer/caret/anchor/scroll and `ok(x)`/`fail()` for the column preference, each with no-op suppression; one stamped transaction per gesture.
  - `string.editor.submit(morph)` (UI label **Commit**) — writes `ui.morph.value` to the buffer string retract-carried (same value writes nothing), then disposes every draft param (buffer, caret, anchor, scroll, column), scrolling back to the top on the next render.
  - `string.editor.reset(morph)` (UI label **Reset**) — disposes every draft param without touching the subject; a clean editor expands to the empty batch.
  - `string.editor.text(out, morph)` — the shared buffer read (param when present, else the morph value; strict string).
- **Inspector section**: `ui.view.inspector(sec, morph)` paints ONE 136×128 `ui.style.panel()` card carrying the surface marker, with two `ui.button.mini` controls: **Commit** at (12,10) width 54 tag `commit`, **Reset** at (70,10) width 54 tag `reset`, both capturing `{pointer.down, click}`. `ui.view.inspector_handle(cmd, morph, event)` maps `ui.event.click(_, "commit")` to `string.editor.submit(morph)`, `ui.event.click(_, "reset")` to `string.editor.reset(morph)`, and declines everything else. The frame stays content only (the existing morph-frame bar on `db.entity.editor` is untouched).
- **Reach and default sizing**: registered at `ui.view.of(string())`, so the view-as/`+` picker lists it for string selections automatically. The editors gallery adds the exhibit `demo.morph.gallery.editors.string` (view `string.editor()`, 320×84, a wrapping multiline string) and its board golden (`docs/screenshots/demo.board.gallery.editors.png`) is intentionally re-blessed; no other golden changes.

### 3. Scroll lifecycle and naming

Scroll is the declared param `string.editor.scroll()`, passed into the multiline walk, clamped to `[0, max(0, lines - rows)]`; caret-follow computes the new value in the pure edit command over the same wrap walk; Commit and Reset dispose it so the editor reopens at the top. The **Commit** label is UI vocabulary for the draft→subject gesture and is distinct from a transaction commit (which is the command-flow stamp every gesture rides). Reset disposes the draft without changing the subject.

## Consequences

**Easier**: a string field is a view plus one preset variant; the inspector extension owns its actions with no new action component; scroll is field-local data with no wheel/routing vocabulary; the view registry already reaches it through view-as/`+`.

**Harder**: the pane extension is fixed at 128px and the two-button card leaves most of it blank; `string.editor` adds a tenth entry to the editors board and re-blesses its golden; preferred-x needs a fifth declared param not named in the charter's base param list, documented as the vertical-navigation state; non-ASCII paste is stored but paints blank until a face carries non-ASCII glyphs.

**Follow-up work**: entity-editor inspector bar migration [#789314146e4e](../backlog/789314146e4e-editable-entity-table.md); standardized inner scrolling [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md); IME deferred on the ASCII-font trigger (ADR-0249).

## Amendment (2026-12-20, standard morph scroll)

[ADR-0279](0279-the-morph-scroll-offset.md) absorbs the multiline field into the standard morph scroll: `string.editor.scroll` and `ui.field.multiline.clamp_scroll` retire. The declared param roster drops `scroll`; scroll state is `ui.morph.scroll(point)` in pixel content space (the field writes y, x stays 0), `ui.input.scroll()` remains the preset's plumbing key re-pinned to pixel y, and `ui.input.multiline` arms its field section with `ui.section.scrolling()`. `ui.field.multiline.edit` returns the revealed pixel y through `ui.morph.scroll.reveal` plus the extent clamp; `string.editor.edit` writes it retract-carried, the wheel writes the same attr through the driver, and Commit/Reset retract it. Hit-testing and caret placement use the raw pixel offset (partial lines show at the top), and the partial-pixel clamp replaces the old line-quantized clamp.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
