# #1ae114b06ae4 — Window chrome remainder: close box, z-order controls, and cursor affordances

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/windowed-select.md` (triage); the machinery window bar and ring (ADR range reserved at triage)
- **Depends on**: —
- **Blocks**: —

## Task

The windowed-select workstream landed the machinery window bar (move, ADR-0250), the restructured gapped resize ring, and the read-only window label, plus the layered posture and interactive delivery (ADR-0251/0252). The classic window-manager controls it deliberately omitted remain unbuilt:

- **Close box** — a bar-mounted control executing the close command (`demo.morph.close` today, [#45a7b437cf9d](45a7b437cf9d-morph-close-command.md) promotes it); v1 closes come from the palette's action row.
- **Z-order controls** — raise/lower (the painter's-order stacking is create-order today; the move-drag residuals in ADR-0074 decision 3 note bands tucking under later siblings). A raise/lower pair is typed commands over `ui.morph` list order or a stacking attr — vocabulary question.
- **Cursor affordances** — hover cursors over the bar (move), the ring bands (resize per edge), and the body (text/pointer by view intent). The compositor knows the hit classification at hover time (the press walk without the grab); the client needs a cursor route keyed off it.
