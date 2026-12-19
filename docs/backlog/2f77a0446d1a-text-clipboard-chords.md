# #2f77a0446d1a — Text clipboard copy/cut and modifier-chord forwarding

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/workstreams/multiline-text.md`; `docs/browser.md`; ADR-0053, ADR-0076, ADR-0084
- **Depends on**: —
- **Blocks**: keyboard copy/cut and view-bound modifier chords in text fields

## Question

The multiline-text workstream lands paste-in through `ui.event.text` (a browser paste listener), but copy/cut and modifier chords are out of its scope. Two related gaps:

- **Clipboard write**: copy/cut out of a field need a browser clipboard-write boundary effect or message that does not exist yet — text selection lives on the canvas, so the browser's native copy copies nothing.
- **Chord forwarding**: `web/client.js` swallows every `ctrl/meta/alt` keydown before forwarding (keeping browser chords browser-local; layer and spring chords are shell-intercepted), so view-bound chords such as Cmd/Ctrl+C/X/V/Z or a Commit chord never arrive as `ui.event.key(text, mods)`, even though ADR-0053 makes chords handler policy.

Decide the clipboard-write boundary (an effect/send or one-way host import) and the chord-forwarding policy (a small shell-reserved set vs. forwarding chords to the focused capturing view), covering copy/cut/paste and later editor chords (undo/redo, select-all, formatting shortcuts). Reopen with the first copy/cut request or when keyboard undo/chord bindings are wanted; #b49094bc4d8e owns undo targeting and #0f6ca5b1ed9e owns undo grouping.
