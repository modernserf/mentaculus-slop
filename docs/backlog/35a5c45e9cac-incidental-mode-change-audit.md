# #35a5c45e9cac — Audit interactions that incidentally change the board tool mode

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0070, ADR-0084, ADR-0251, ADR-0252; `docs/browser.md`
- **Depends on**: #f36b34a6b9c6 (the chord-select mode escape)
- **Blocks**: —

## Task

Enumerate every writer of `ui.screen.mode` and every interaction path that reaches one, then eliminate the incidental mode changes. The intended writers are the palette's toggle row and the typed `ui.screen.mode.set` command; the known renter is the spring (ADR-0084) — a held Control chord enters select mode for the gesture's duration and releases back. ADR-0251 (screen chrome always windowed and interactive) and ADR-0252 (delivery unmasked in both modes) removed the original reasons several flows flipped the tool — constructors and openers no longer retract the mode — so the audit asks what is left and whether the survivors can go: the spring is the first candidate, once the select gestures it arms are reachable without a mode flip (the mode datum's own retirement question stays in #f36b34a6b9c6). Each elimination lands as an ADR amendment; the sweep ends with only deliberate writers standing.
