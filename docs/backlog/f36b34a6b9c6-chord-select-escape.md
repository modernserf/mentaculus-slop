# #f36b34a6b9c6 — The chord-select mode escape

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0083, ADR-0084; noted by ADR-0314
- **Depends on**: —
- **Blocks**: deleting the masking modes

## Question

The spring-loaded select chord (ADR-0084) rents the existing mode machinery — since ADR-0251 it arms only the board layer's windowed posture (screen chrome is always windowed and interactive, and delivery is no longer masked, ADR-0252). The open escape is deleting the mode datum entirely: if the chord becomes the whole board-tool interaction, `ui.screen.mode` could retire. Decide after the spring's flow is lived with and the selection model is shaped.

**Widened by ADR-0314 (marquee):** `ui.screen.mode` now carries a third tool — `browse`, `select`, `marquee`. The spring chord springs only `select` and deliberately no-ops over a hand-set `marquee` (so it cannot clobber a tool it did not open), but a mode-retirement chord would have to choose among three tools (or spring one and leave the others mode state). The question stays open; this note records the extra tool without closing it.
