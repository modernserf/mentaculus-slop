# ADR-0302: The fixed-input scrolling REPL transcript — extent spacer, boundary tail-follow, and fixed sibling fall-through

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

`repl.session()` pins its transcript to the bottom with render-time arithmetic (`offset = max(0, used − area)`, bands at `j·14 − offset`) and draws the prompt/input line at the bottom edge. Long transcripts clip at the fixed input instead of scrolling under it. The charter fixes the transcript frame, the spacer/extent shape, the retained-offset render rule, the tail-follow writer, and wheel routing over the fixed input band.

## Decision

1. **Fixed chrome stays outside the armed transcript; the transcript lays content coordinates.** The prompt `ui.text` and the `ui.input.body` field keep their frame positions (`field_y = h − 24`, prompt at `(4, field_y + 3)`), unchanged siblings of the transcript. The transcript section keeps its frame `(4, 4)` sized `(fw, area = h − 28)` and stamps `ui.section.scrolling()`. Render lays every `ui.text` band at content `y = j·14.0` — the render-time `- offset` arithmetic and `overflow` read are removed; the compositor translates the armed section's draws by the stored `ui.morph.scroll` and clips at the frame.
2. **Extent comes from an empty spacer child section.** The transcript bands are primitives, so render appends one empty child section sized `(fw, 14·nl)` (at `(0, 0)`) after the bands (primitives still precede child sections). The assembly derives the transcript extent from that spacer; a fitted transcript (including an empty session, extent 0) arms nothing and the wheel falls through to the plane.
3. **Keep the full line walk; no virtualization.** Render continues to fold the session's entries through `repl.session.lines` and lays all bands in content coordinates. No offset read exists in the render; `ui.morph.scroll` is consumed by the compositor and by the tail writer.
4. **The tail-follow writer is the REPL boundary invoking one committing command.** After `repl.session.submit` or `repl.session.next` is answered and its entries are appended (same delivery, before the next render), the driver's REPL boundary executes the standard consumer command `repl.session.tail(session)`. Its pure batch folds the session's current lines, computes `nl`, and for every morph whose view is `repl.session()` and value is that session reads its frame height `h` (and any stored offset), computes the target through `ui.morph.scroll.reveal` over the last line's band `[14·(nl − 1), 14·nl]` (or `[0, 0]` when empty) with viewport `h − 28`, clamps with `max(0, 14·nl − (h − 28))`, and writes `ui.morph.scroll = point(0, sy)` retract-carried — retracting the attr when the clamped target is zero, writing nothing when the effective offset is unchanged. An empty move list vetoes the command (no transaction when nothing changed). The writer forces the tail on the next appended entry, so a wheeled-up morph returns to the newest bottom band on the next submit/next; multiple morphs presenting the same session each update their own offset in the same command transaction.
5. **Wheel over the fixed input falls through.** The full-width prompt/input band below the transcript frame is outside the armed section and captures no `ui.event.scrolled`; hit-testing finds no scrolling section there, so the wheel routes to the embed/board plane as before. An overflowing transcript scrolls only when the pointer is over its own armed frame.
6. **Tests and goldens.** Tests pin the armed transcript section, content-coordinate bands, spacer size, fixed prompt/input geometry, the tail command's reveal/retract/veto behavior, and the scroll-0 render tree. At rest the demo's sessions fit (live 10 lines = 140 ≤ 180 area; fresh empty), so `demo.board.repl` remains byte-identical; the browser probe adds a long-transcript wheel/tail-follow case beside the existing scroll probes.

## Consequences

**Easier:** the REPL joins the standard scroll protocol with fixed input chrome and no render-time scroll arithmetic; tail-follow is an ordinary pure command using the shared reveal helper and clamp law, and the driver hook is the existing REPL boundary beside its submit/next answers. Shared sessions converge because the command updates every presenting morph.

**Harder:** tail-follow commits an extra stamped `repl.session.tail` transaction only when an offset changes (the boundary's evaluation entries already commit separately), and the transcript still walks every line to build bands (kept deliberately; a virtualization remainder would need a cheap line count or windowed line fold). A future multiline REPL input with its own scrolling would need per-region offsets, reopening #18125cab0e0a.

**Follow-ups:** no new backlog item; per-region offsets and the other deferred scroll mechanics remain in [#18125cab0e0a](../backlog/18125cab0e0a-inner-scrolling-experience.md), and the REPL input remains the body preset on the fixed chrome band.

> **Amendment (2026-12-21, scroll-experience):** the REPL transcript stays on the default `ui.morph.scroll` region (ADR-0320) with pixel wheel feel (no snap prop, ADR-0321); its thumb uses the draggable scrub gesture (ADR-0317), and the real multiline input remains a default-region field with line snap if its own armed section is added later.
