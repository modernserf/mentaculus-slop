# #a6e571bd7d5f — Bitmap editor brush size

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0227 (out of scope at triage)
- **Depends on**: —
- **Blocks**: —

## Question

The bitmap editor's stroke paints one pixel per cell. A brush size would make each stamp cover an n×n block (or a named footprint) — but the semantics are undecided: does the size control square pixels, a shape, or a mask? Does the chosen size live on the editor morph as a declared param (`demo.bitmap.editor.size`, default 1) written through `ui.view.param.set` like `slot`/`color`/`scale`, or is it a tool property? The stroke pipeline's Bresenham connect and `bitmap.put`'s one-value fold would need a footprint expansion before the put, and out-of-bounds clipping semantics must match `bitmap.put`'s veto. No consumer beyond the demo editor exists; revisit when the editor controls or a second drawing surface need it.
