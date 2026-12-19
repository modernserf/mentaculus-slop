# ADR-0065: Gallery boards and the board-level screenshot manifest

- **Status**: Accepted
- **Date**: 2026-12-02

## Context

Screenshot testing is used inconsistently: five manifest goldens pin individual demo morphs ([ADR-0058](0058-demo-data-as-source.md)), chosen ad hoc as views landed, and there is no systematic way to depict a component's states. Meanwhile the idea the UI wants — HyperCard-meets-Storybook — is a catalog of components where each component's variants are visible, navigable, and alive: not a test fixture you run, a board you visit.

Two pieces of machinery make this cheap:

- `board-demo` already renders **any seeded board** through the driver's assembly path (board plane, morph frames, chrome, shadows — [ADR-0054](0054-view-runtime-morph-presentation.md), [ADR-0055](0055-board-plane-viewport-pan.md), [ADR-0057](0057-screen-chrome-drop-shadow.md)); only the manifest runner lacks a board carrier.
- Views are pure functions of stored state — a view invocation reads the morph's stored attrs and returns a tree — so a state or parameter variant is just stored data on a morph.

## Decision

1. **One gallery board per view component**, in `docs/demo.mnt`: `demo.board.gallery.<component>`, navigable from the demo's boards via board links. Each gallery morph depicts one state or parameter variant, the state expressed as stored data (`ui.morph.value`, extra-data attrs, `ui.morph.size`). One morph per variant; a variant that needs setup (a focused caret, a hover) is a display-state question, not stored data — see the limit below.
2. **The screenshot manifest gains board carriers.** A board entity carrying `test.screenshot(path)` renders the whole presented board through the driver assembly path (the `board-demo` render). Gallery boards carry one attr each; goldens live under `docs/screenshots/gallery/<component>.bmp`; the bless command and failure posture are unchanged (`render-demo --bless` blesses both suites; failures write actuals to `target/screenshots/`). _(Amended: a board carrier renders the **board page alone** — the driver's viewport chrome suppressed, the `set_chrome(false)` posture — so the floating chrome never drifts over a gallery page; a `test.screenshot` on the screen singleton is a **screen carrier**, rendered whole — chrome and presented board both — at the stored viewport, the chrome-inclusive picture's home.)_
3. **The board golden is the component's catalog page** — every state visible at once, labeled — the board page alone, the floating chrome out of the frame (amended with decision 2; the chrome-inclusive picture is a screen carrier's). Per-morph goldens stay reserved for isolated view-contract pins; the existing five morph goldens (`doc`, `demo`, `query`, `source`, `repl`) are reviewed for retirement once gallery boards cover their content.
4. **Stored state only, for now.** Focus, hover, and caret-visible rendering are driver presentation context, not database state; galleries depict stored variants only. Presentation-context forcing (render _as if_ focused/themed) is deferred to the display-state question in [testing.md](../testing.md) — the same question dark mode raises, and decided with it.
5. **Gallery boards are living documentation.** Each component's section in [browser.md](../browser.md) links its gallery board; a gallery board is what "show me this component" means in the running demo.
6. **The locator hook lands with the galleries** (decided alongside, [testing.md](../testing.md) invariant 11): the wasm session exposes section rects keyed by morph ident; `client.js` mirrors them to `window.__mentaculusRects` after each paint; browser tests locate morphs by ident instead of hardcoded geometry. Galleries give the browser probe many locatable morphs, which is what makes the hook worth its ABI surface.

## Consequences

**Easier**: state coverage becomes systematic and visible — a new view family lands with a gallery board and a board golden as part of the same pass; component churn is caught per component instead of by whichever golden happened to include the view; the docs gain interactive exhibits.

**Harder**: board goldens churn with every chrome, shadow, or metrics change — declared churn ([testing.md](../testing.md) invariant 6), blessed explicitly, never speculative. The seed-once lifecycle ([ADR-0058](0058-demo-data-as-source.md)) applies unchanged: gallery edits never clobber stored sessions; a hard reset re-seeds. The one-morph-per-variant discipline bounds entity growth — a state explosion belongs in the view's parameter space, not the gallery's morph count.

**Follow-up work**:

- Board-carrier support in the manifest runner (`emit::check_goldens` + the driver render path).
- The first gallery boards — button, doc, query, source, repl are the candidates that retire the existing morph goldens once covered.
- The rects hook through the wasm ABI and `client.js`; retarget the browser probe's geometry clicks onto it.
- Revisit per-morph golden retirement after the galleries land.

**Amended 2026-12-21 (ADR-0253/ADR-0256)**: the `demo.board.gallery.*` tier retires in favor of type-first boards (`demo.board.<topic>`, board entities keeping their pinned `db.id`s across renames) and new boards for previously viewless types; board goldens re-path with the carrier ident and re-bless wholesale. Gallery-board prose is no longer hand-authored documents: board and specimen captions are `db.doc` on the subject rendered by sibling `db.doc.view` morphs (ADR-0255).
