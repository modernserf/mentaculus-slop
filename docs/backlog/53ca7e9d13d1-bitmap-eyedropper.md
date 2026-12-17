# #53ca7e9d13d1 — Bitmap editor eyedropper

- **Kind**: undecided
- **Status**: open
- **Origin**: ADR-0227 (out of scope at triage)
- **Depends on**: —
- **Blocks**: —

## Question

An eyedropper tool would read the pixel under a stroke and adopt it as the current ink — setting `demo.bitmap.editor.slot` for theme2 or `demo.bitmap.editor.color` for rgba8 (converting the rgba8 byte pixel back to `color.rgba`, the inverse of `demo.bitmap.editor.channels`). Questions: is it a third `demo.bitmap.editor.tool` enum member (the tool row-table already iterates the schema) or a modifier on the existing picker tool? What does it do on mono1 (no ink state to set)? Does a single click read/commit once without opening a stroke? Deferred until a painter workflow demonstrates the need; no design beyond the sketch.
