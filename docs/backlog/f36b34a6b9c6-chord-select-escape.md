# #f36b34a6b9c6 — The chord-select mode escape

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0083, ADR-0084
- **Depends on**: #1014f622dab4 (multi-select)
- **Blocks**: deleting the masking modes

## Question

The spring-loaded select chord (ADR-0084) rents the existing mode machinery — since ADR-0251 it arms only the board layer's windowed posture (screen chrome is always windowed and interactive, and delivery is no longer masked, ADR-0252). The open escape is deleting the mode datum entirely: if the chord becomes the whole board-tool interaction, `ui.screen.mode` could retire. Decide after the spring's flow is lived with and #1014f622dab4's multi-select is shaped.
