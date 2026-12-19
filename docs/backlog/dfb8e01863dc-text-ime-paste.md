# #dfb8e01863dc — IME text events

- **Kind**: decided, dormant
- **Status**: IME-only dormant — reopen when a face carries glyphs beyond ASCII
- **Origin**: ADR-0053
- **Depends on**: —
- **Blocks**: composed-text input

## Task

Paste landed through `ui.event.text` / `EventKind::Text` ([ADR-0249](../adr/0249-text-paste-ingress.md)): the browser paste listener normalizes line endings and the focused capturing section receives the text; the multiline field captures it. IME and composition remain deferred with ADR-0053: the key stream covers printable keys and editing keys, and `ui.event.text` stays the door for composed text. Reopen when a face carries glyphs beyond ASCII (the standing missing-glyph rule means composition would commit invisible characters today).
