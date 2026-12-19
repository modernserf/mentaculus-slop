# ADR-0249: Text paste ingress — `ui.event.text` and `EventKind::Text`

- **Status**: Accepted
- **Date**: 2026-12-19

## Context

ADR-0053 pinned `ui.event.text(string)` as vocabulary for text that arrives as text rather than as keys, with machinery deferred. The multiline field (ADR-0247/0248) needs paste: plain text with newlines cannot be spelled by the key stream, and the browser's paste event is the one real binding available without an editable target. IME composition would commit characters the bundled ASCII-only faces cannot paint (missing glyphs advance blank), so composition and IME binding remain out until a face carries glyphs beyond ASCII. Modifier chords stay browser-local this iteration (no copy/cut forwarding; clipboard write and chords are backlog [#2f77a0446d1a](../backlog/2f77a0446d1a-text-clipboard-chords.md)). Single-line fields do not learn paste in this iteration.

## Decision

**`EventKind::Text(String)` joins the compositor, wire, and routing family, delivered to the focused capturing section; the browser's paste listener is the sole producer, normalizing line endings to LF.**

### 1. Rust and wire shape

- `src/render/scene.rs` gains **`EventKind::Text(String)`** (serde-external-tagged JSON like the other kinds, e.g. `{"Text":"pasted\ntext"}`), with `ident()` returning `"ui.event.text"`. It contributes to the same event family the wire round-trip tests cover.
- The compositor gains **`text(&mut self, text: &str)`**: addressed to the focused section iff that section exists and captures `ui.event.text` (directly or via `ui.event.any()`); otherwise dropped — never hit-tested, never climbed, matching `key`'s routing rule. Ignoring focus drops. The event carries the string verbatim.
- The wasm shell exports **`ment_compositor_text(c, ptr, len)`**, the loader wraps it as `comp.text(text)`, and `src/runtime.rs::deliver` translates it to the in-language box `ui.event.text(string)`. The existing environment `use` send and receiver chain carry it unchanged; no reserved head, no transaction implied.

### 2. Browser ingress

- `web/client.js` adds a document-level `paste` listener. With a live compositor it reads `clipboardData.getData('text/plain')`, calls `preventDefault()` (the browser default is suppressed), normalizes every CRLF and lone CR to LF (`text.replace(/\r\n?/g, '\n')`), calls `comp.text(normalized)`, and flushes events. Empty clipboard text is left alone.
- There is **no hidden editable target**, no composition listener, no `beforeinput`/`input` binding, and no browser-side echo: the authoritative field renders the text after the handler's command round-trip (ADR-0053's no-provisional-edits rule).
- `web/client.js` also adds `Home`/`End` to `KEY_NAMES` (`"home"`, `"end"`) so the multiline editing contract's line navigation keys reach `ui.event.key`; `PageUp`/`PageDown` remain unmapped. All other key handling, including the browser-local chord swallow and shell chords, is unchanged.

### 3. Capture gating and scope

- `ui.event.text` is a normal capture-set member (`ui.event.text()`); the multiline field's set includes it: `{pointer.down, pointer.move, key, text}`. A section that does not capture it receives nothing even when focused; a non-focused or missing focus drops. Untargeted broadcasts do not exist — delivery is focus-scoped, the key rule.
- IME and composition stay out: `ui.event.text` is produced only by paste in v1, and the event is upstream of composition when that lands. Backlog [#dfb8e01863dc](../backlog/dfb8e01863dc-text-ime-paste.md) narrows to IME-only dormant with the reopen trigger "a face carries glyphs beyond ASCII".
- Single-line fields do not add paste or `text` capture in this workstream.

## Consequences

**Easier**: paste is one event kind and one focus-gated compositor method, with no new routing predicate; the multiline field's paste is a normal `ui.event.text` case in its pure edit walk; WASM smoke and browser e2e can exercise paste without compositor hacks.

**Harder**: the text event's only producer is a browser listener until IME binds; non-ASCII pasted text is stored verbatim but paints blank under the bundled faces (the standing missing-glyph rule); copy/cut and modifier-chord forwarding remain absent.

**Follow-up work**: IME-only item [#dfb8e01863dc](../backlog/dfb8e01863dc-text-ime-paste.md) (dormant, reopen on a face with non-ASCII glyphs); clipboard copy/cut and chord forwarding [#2f77a0446d1a](../backlog/2f77a0446d1a-text-clipboard-chords.md); single-line paste if a consumer wants it.
