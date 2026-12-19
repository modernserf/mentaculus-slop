# ADR-0247: The soft-wrapped multiline field — the wrap/line observation seam and `ui.field.multiline`

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

Text editing is single-line by construction: `ui.field.view` emits one `ui.text` and places its caret and selection over one flat prefix, and `ui.field.edit` handles only one-line keys. A soft-wrapped multiline field over a string value needs a reusable layout observation — visual lines with source grapheme ranges — because caret placement, hit-testing, selection fragments, wrapping, and field-local scroll must all invert the same wrap walk. The protocol's only wrap rule so far is `src/render/font.rs::wrap`, whose paragraph contract (greedy fill on spaces, atomic overlong tokens, collapsed space runs, empty text to no lines) is pinned for `ui.doc.view` but not observable in language. The reserved range 0247-0249 was allocated to the multiline-text workstream (charter: `docs/workstreams/multiline-text.md`), bounded to rungs 1-3: a soft-wrapped multiline plain-text field, `ui.input.multiline`, and `string.editor`, with rich-doc source mapping [#7fd125ee7bd3](../backlog/7fd125ee7bd3-doc-layout-source-map.md) and structured-text editing [#3b636c2883bd](../backlog/3b636c2883bd-structured-text-editing.md) out of scope.

The field's buffer is one string with `\n` separators; caret and anchor stay grapheme offsets; a selection paints one rect per visual line across both hard newlines and soft wrap. The bundle faces cover only U+0020-U+007E; missing glyphs paint blank and advance blank, so non-ASCII is stored verbatim and renders blank (IME stays deferred).

## Decision

**A native wrap/line observation builtin returns visual lines with source grapheme ranges; the multiline mechanics live in a sibling `ui.field.multiline.*` family, leaving existing single-line `ui.field.edit`/`ui.field.view` callers untouched.**

### 1. The wrap seam: `ui.field.wrap` and `ui.field.line`

- **`ui.field.wrap(out, buffer, width, style)`** is a native builtin beside `ui.doc.view`/`ui.doc.links`. It binds `out` to the ordered list of **`ui.field.line(start, end, text)`** records in visual top-to-bottom order. `start` and `end` are half-open source grapheme indices (`string.length`'s unit); `text` is the exact source slice covering that range. Hard newline graphemes belong to no line, so a soft-wrap boundary shares an index (previous line's end = next line's start) while a hard newline leaves a gap.
- **The walk.** Split the buffer on hard `\n`; apply the protocol's greedy space rule within each hard line over the published metrics of `style` (strict `ui.text.style` resolution — a non-entity style, a dangling face ref, or a missing face/size attr throws, the `font.measure`/`ui.doc.view` posture; a non-string buffer throws `type_mismatch("string", ...)`, a non-float, negative, or non-finite width throws `type_mismatch("non-negative float width", "out of range")`). Words join the current line iff the measured line through the next word's end is at most `width`; an overlong token stays atomic and overflows; spaces are preserved verbatim (the field must render exactly what it stores, and every stored grapheme must be addressable). Empty buffers, blank hard lines, and a trailing newline's final empty line each yield an empty record.
- **Parity and deliberate difference.** The seam shares `font.rs::wrap`'s greedy fit boundary, measured advances, overlong-token atomicity, and blank handling; it deliberately does not collapse space runs or drop blank hard lines, because collapsing would make stored spaces unrenderable and unaddressable in an editor. A field with single-space words and no newlines produces the same line breaks as the paragraph rule after trimming line-boundary spaces; the Rust parity test pins that relationship.
- **Wrap-boundary affinity.** Caret `c` maps to the **last** visual line whose range contains it (`start <= c <= end`): at a soft-wrap boundary (previous end = next start) the caret sits at the next line's start; a caret just before a hard newline sits on the line before it, and a trailing empty line owns the buffer-end index. Hit-testing picks the row `floor(y / line_height)` scrolled by the scroll offset (clamped to the line list) and reuses `ui.field.index.at` over that line's text after the 4-pixel gutter.

### 2. The multiline field mechanics: `ui.field.multiline.*`

Existing `ui.field.edit` and `ui.field.view` remain the one-line walks, so every current caller and golden is untouched. The multiline sibling family lives in `mnt/stdlib/ui.mnt` over the builtin wrap:

- **Geometry constants.** 4-logical-pixel side gutters (wrap column `width - 8.0`), 3-logical-pixel top/bottom pads; line height `lh` is the caller's (body face at 1×: 14); visible rows = `max(1, floor((height - 6.0) / lh))`.
- **`ui.field.multiline.edit(out, s, c, a, event, style, width, height, lh, scroll, column)`** returns `[buffer, caret, anchor, scroll, column]` (column `ok(preferred_x)`/`fail()`). It dispatches one event, single-solution try chain:
  - `ui.event.key`: backspace/delete (reusing `ui.field.backspace`/`ui.field.delete` over the grapheme buffer), enter inserts `\n`, left/right move one grapheme with shift extending the selection (plain moves collapse a selection to its near edge), up/down move one visual line preserving the preferred x (`column` when present, else the caret's current measured x; target boundary nearest that x via `ui.field.index.at`; clamped at the first/last line; shift keeps the anchor, plain collapses), Home/End jump to the current visual line's start/end (shift-extending), printable one-grapheme inserts reuse `ui.field.insertable`/`ui.field.insert`, tab is a no-op.
  - `ui.event.text(s)`: newlines normalize (CRLF and lone CR to LF) and the whole string replaces the selection or inserts at the caret (multi-grapheme insertion); the column preference clears.
  - `ui.event.pointer.down(point)` hit-tests the caret and collapses the anchor; `ui.event.pointer.move(point)` hit-tests the caret and keeps the anchor (drag selection).
  - Catch-all no-op. A trailing newline leaves a final empty line; overlong tokens overflow and clip with the section's normal clipping.
- **Caret-follow scroll.** The output `scroll` is computed by `ui.field.multiline.follow` over the same wrap walk: clamp the standing scroll to `[0, max(0, lines - rows)]`, then shift minimally so the new caret line is inside the visible rows (a visible caret leaves the clamped scroll unchanged). The scroll unit is the first visible visual line; absent scroll is top (0).
- **`ui.field.multiline.view(out, s, c, a, w, h, lh, scroll, text_style, sel_style)`** emits one section sized `(w, h)` capturing `{pointer.down, pointer.move, key, text}`, with the visible line texts stacked at `3 + (index - scroll) * lh`, one selection rect per visible visual-line intersection in `sel_style` (drawn under the text), and one `ui.section.caret` prop at the caret's measured x and visible line when that line is on screen. When the caret line is scrolled out of view no caret prop is emitted.
- **No wheel, no scrollbar, no inner-scroll vocabulary.** Scroll is field-local: a view param passed into the walk. Wheel over the field continues to pan the board plane; standardized inner scrolling is backlog [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md).

## Consequences

**Easier**: every field geometry question (render, press, drag-select, caret, scroll) reads one shared wrap walk and cannot drift; single-line callers keep their exact contract and goldens; a new multiline consumer mounts the mechanics without re-deriving wrapping.

**Harder**: the field wrap differs deliberately from the doc paragraph rule (spaces and blank hard lines preserved), so the two walks are documented siblings rather than one collapsed function; the .mnt mechanics re-measure prefixes through `font.measure` (acceptable for field-sized buffers; the hot wrap itself is native); the in-language `ui.text.measure`/`ui.text.wrap` surface and `db.doc.view` self-host remain unbuilt and are recorded as the partial delivery on backlog [#f33dfa488972](../backlog/f33dfa488972-measure-wrap-doc-view.md).

**Follow-up work**: standard inner-scrolling vocabulary [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md); doc layout source map [#7fd125ee7bd3](../backlog/7fd125ee7bd3-doc-layout-source-map.md); structured-text editing [#3b636c2883bd](../backlog/3b636c2883bd-structured-text-editing.md).
