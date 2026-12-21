# ADR-0282: The picker roster under the standard scroll — no header, viewport-capped mount, and marked-row reveal

- **Status**: Accepted
- **Date**: 2026-12-20

## Context

ADR-0279 decision 9 sequences the standard picker as the first consumer with chrome beside a scrolling region. Two questions remained: whether `ui.picker` renders a header above the armed roster, and how the marked row's reveal interacts with mount.

## Decision

1. **No header; the card is fixed chrome and the roster is the armed section.** `ui.picker` renders its full-bleed `ui.style.card()` rect beside one armed roster section carrying `ui.section.scrolling()`. The existing 4-pixel top pad is roster content (rows occupy content coordinates `[4 + 14·i, 4 + 14·(i+1))`), so it scrolls with the rows; there is no separate title band in v1. The outer card section keeps `{pointer.down, click}` capture; the handler reads `ui.morph.scroll` (absent `(0, 0)`), computes content `y = release_y + scroll_y`, ignores content above the 4-pixel pad, and hit-tests `db.query.row_at` over the full row list on `content_y − 4.0`. Row sections stay captureless; the card retarget remains the click target.

2. **Mount caps height to the viewport budget.** `ui.picker.mount` still sizes to `8 + 14 · rows`, then caps that height to `max(22, screen_height − cascaded_y)` when the screen carries `ui.screen.size` (no cap when size is absent); rows past the budget overflow the armed roster and scroll in place rather than extending the frame below the viewport. The cascade position arithmetic is unchanged.

3. **Mount reveals the first marked row through the shared helper.** When the mounted config carries `ui.picker.mark`, mount runs the completed mark query, finds the first marked row in roster order (deterministic membership scan), computes its band `[4 + 14·mi, 18 + 14·mi]`, and calls `ui.morph.scroll.reveal(ry, 0, top, bottom, h)`. The result is clamped to `[0, max(0, (4 + 14·rows) − h)]` and written as `ui.morph.scroll` `point(0, sy)` in the mount batch only when `sy > 0` (zero is the absent default). A mark query with no matching row (or no mark config) writes no scroll attr; multiple marked rows reveal the first in roster order.

4. **History virtualization uses the extent-spacer pattern.** The history view renders only the row sections in the offset window but emits one empty child section spanning `14 · rows`, so the assembly's derived extent reaches the full list without rendering it; its untagged click fallback maps `content_y = y + scroll_y` into `db.query.row_at`. Picker rows are rendered in full (no roster virtualization in v1) and need no spacer.

## Consequences

**Easier:** the picker gains scrolling with zero new vocabulary — one arm prop, the standard attr read, and the shared reveal helper; mounted rosters never extend off-screen; marked rows (the history menu's current board, view-as's current view) stay visible at mount even in an overflowing roster.

**Harder:** the mount height is now screen-dependent (the same rows can mount at different heights on different viewports), and the top pad scrolls away at the bottom of the list; marked-row reveal is tied to the first mark in roster order, with no animated scroll.

> **Amendment (2026-12-21, scroll-experience):** the picker roster remains on the default `ui.morph.scroll` region; its unkeyed reads and writes are unchanged by ADR-0320, and its thumb uses the draggable thumb gesture of ADR-0317.
