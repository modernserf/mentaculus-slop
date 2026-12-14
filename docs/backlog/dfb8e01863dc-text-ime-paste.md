# #dfb8e01863dc — IME and paste text events

- **Kind**: decided, dormant
- **Status**: reopen with the first IME or paste consumer
- **Origin**: ADR-0053
- **Depends on**: —
- **Blocks**: composed-text input

## Task

`ui.event.text(string)` is pinned as vocabulary for IME and paste, with machinery deferred (ADR-0053). The key stream covers printable keys and editing keys; `ui.event.text` is the door for composed text and paste.
