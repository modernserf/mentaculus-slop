# Workstream: home-board

Charter (seeded from triage in the primary workspace): rebuild the demo
home board as the launch/navigation hub — one doc column, one button per
other board — and retire the home board's standalone REPL morph.

## Problem

The home board accreted: a welcome doc, five ad-hoc link buttons at
stale coordinates, and the live REPL morph. We want the board launch
presents (and the chrome home button returns to) to be a clean hub: a
doc column explaining the demo, then a uniform column of buttons — one
per other board — at grid coordinates. The live REPL moves off home
entirely: the repl gallery board already presents the same session
through `demo.morph.gallery.repl.cell8` / `cell12`, so the standalone
`demo.morph.repl` is redundant and retires.

## Decisions already made at triage (do not relitigate)

- **Layout** (user-fixed): leftmost column is a `demo.doc` morph at
  x 24, y 24, w 320, h 320. Button column: each button x 368, w 148,
  h 40, y = 24 + 52·index. Nothing else on the board.
- **Button order** = the boards' definition order in `demo.mnt`;
  labels = each board's `demo.board.label`.
- **`demo.morph.repl` retires**; the shell's live REPL surface is
  `demo.morph.gallery.repl.cell8` (same session value, same cell width
  as the retired morph).
- **Boot overlap accepted**: the inspector chrome is viewport-fixed at
  x 336–472 of the 480-wide viewport, so the button column boots
  behind it; the user pans right to reach it. The doc copy mentions
  that the board pans.
- **`demo.morph.home.welcome` renames to `demo.morph.home.doc`**
  (matches the `DemoSeed.home_doc` field; only other reference is the
  `demo_entities` resolve).
- **Out of scope**: button-padding removal (the buttons render with
  padding, so visual alignment with the 52-pitch grid is off until a
  separate change lands it); any other board's content; the chrome.

## The fourteen buttons

| index | target                       | label    | y     |
| ----- | ---------------------------- | -------- | ----- |
| 0     | `demo.board.text`            | text     | 24.0  |
| 1     | `demo.board.graphics`        | graphics | 76.0  |
| 2     | `demo.board.gallery.button`  | buttons  | 128.0 |
| 3     | `demo.board.gallery.doc`     | docs     | 180.0 |
| 4     | `demo.board.gallery.query`   | queries  | 232.0 |
| 5     | `demo.board.gallery.source`  | sources  | 284.0 |
| 6     | `demo.board.gallery.repl`    | repl     | 336.0 |
| 7     | `demo.board.gallery.views`   | views    | 388.0 |
| 8     | `demo.board.gallery.test`    | tests    | 440.0 |
| 9     | `demo.board.gallery.editors` | editors  | 492.0 |
| 10    | `demo.board.gallery.value`   | values   | 544.0 |
| 11    | `demo.board.gallery.bitmap`  | bitmaps  | 596.0 |
| 12    | `demo.board.gallery.pretty`  | pretty   | 648.0 |
| 13    | `demo.board.gallery.font`    | fonts    | 700.0 |

Each button: view `db.command.view()`, value
`ui.screen.navigate(<target>, {})`, `db.command.view.label(<label>)`,
position `point(368.0, <y>)`, size `size(148.0, 40.0)`, parent
`demo.board()`. Ident convention: `demo.morph.home.link.<label>` (the
retired five re-mint under the same idents where they survive, so the
e2e probes that address `demo.morph.home.link.text` /
`demo.morph.home.link.repl` by ident string keep working).

**Ids**: mint one fresh block, suffix series
`…-0000-7000-8000-0000000000d1` through `…de` (exactly fourteen,
lexicographically ascending = index order = paint order per parent).
Pick an unused minter prefix following the file's incrementing
convention (highest existing block: `01a246a4-…`). Never reuse the
retired entities' ids.

Board content extent grows past the 480×280 viewport (buttons end at
(516, 740)): home becomes a pannable board on boot. The pan-clamp test
recomputes its expectations from the driver's derived extent — do not
hand-derive them here.

## Doc copy draft (welcome → doc morph)

```mnt
ui.morph.value([
    text.heading(["Mentaculus"])
    text.para([
        "This is a board: a large two-dimensional space the viewport pans over. Everything on it is a morph -- a value plus a view, positioned in the database. The column of buttons navigates -- one per board, showcase first, galleries after."
    ])
    text.para([
        "The panel at the right is viewport-fixed chrome -- back, forward, home. It stays put while the board pans, and it survives board switches."
    ])
])
```

Size the copy to fit ~304×304 of content inside the (320, 320) frame
(the doc view clips to `ui.morph.size`; measure at the headline
metrics per ADR-0056 and trim rather than pad the frame).

## Chunk plan

One chunk per pi session; each chunk ends with the gates green.

1. **Retire `demo.morph.repl`.** `demo.mnt`: delete the entity (its
   `repl.session.view.cell(8.0)` prop is already on the cell8 variant);
   reword the "web REPL" section comment (no more "the home board's
   morph presenting it") and the cell8 variant's `db.doc` ("the home
   morph's own width" is stale; it is now the shell's live surface).
   `src/runtime.rs`: `DemoSeed.repl` resolves
   `demo.morph.gallery.repl.cell8`; add a navigate helper (the
   `navigate_to_text` precedent — click home's repl button, i.e. the
   frame of `demo.morph.home.link.repl`, which still exists at this
   point) and drive the five REPL tests through it before touching
   `d.frame_of[&seed.repl]` (frames exist only for presented morphs).
   Update the home-board enumeration assertion (seven morphs → six).
   `web/e2e/repl.cjs`: navigate (click
   `demo.morph.home.link.repl`) before `clickMorph(page,
'demo.morph.gallery.repl.cell8', 40, 210)`.
2. **Rebuild the home board.** `demo.mnt` per the spec above (rename +
   re-geometry + copy; retire the five links; mint the fourteen; fix
   the boards-section comment "the screen singleton, the three
   boards"). `src/runtime.rs`: `home_doc` resolves the renamed ident;
   the five `link_*` fields become `home_links: Vec<uuid::Uuid>` in
   index order; `demo_entities()` updated; the home enumeration test
   expects fifteen morphs (doc + fourteen buttons); pan-clamp,
   inspector-home-button, and plane-widening tests re-expect; nav
   tests that click link frames re-point at `home_links` entries.
   `web/e2e/inspector.cjs`: `demo.morph.home.welcome` →
   `demo.morph.home.doc` (the button-ident probes need no edit — see
   the ident convention above).
3. **Sweep + record.** Grep for stragglers (`home.welcome`,
   `demo.morph.repl`, "the three boards", "the home board's morph");
   confirm goldens untouched (home has no `test.screenshot`; the repl
   gallery golden paints caption + variants only); WORKPLAN.md landed
   row per repo convention; full gates.

## Constraints

- Gates per chunk: `cargo +nightly fmt && cargo build && cargo test &&
npx prettier --check "**/*.md"`. Web-visible chunks (all three) also
  rebuild and probe the shell: `web/build.sh`, `node
web/smoke-node.cjs`, `npm run test:e2e` (playwright; `npm run
pw:install` first on a fresh sandbox if missing).
- Fresh sandbox: run `bin/setup-env` once, first thing, before any
  gates (installs rustup nightly + prettier that the stock kit image
  lacks).
- This repo uses **jj**, not git — no git-specific workflows.
- Editing `.mnt` files: load and follow the `mentaculus-code` skill
  (`.agents/skills/mentaculus-code/SKILL.md`).
- Markdown is soft-wrapped (paragraphs are single logical lines);
  prettier checks it.
- Demo data seeds once per stored session: an existing browser session
  needs a hard reset to see the new board; that is expected, not a bug.
- Structural decisions discovered mid-stream get an ADR from the
  reserved range (see `docs/adr/RESERVED.md`); the triage decisions
  above are content-level and documented in `db.doc` entries — expected
  ADR usage: none.

## Triage reference points

- `demo.mnt` boards section opens ~line 2600 (section comment,
  `ui.screen.root`, the board entities); the home morphs at ~2632–2693;
  the repl gallery board at ~3771; `demo.morph.repl` at ~3369.
- `src/runtime.rs`: `DemoSeed` ~line 74, `demo_entities` resolves
  ~1763–1780, home enumeration ~2481 and ~2946, pan-clamp ~2839,
  plane-widening ~3118, inspector home test ~3409, REPL tests ~5764+.
- `web/e2e/`: `repl.cjs` (the only probe clicking the retired morph),
  `boot-input.cjs` / `windows.cjs` (click `demo.morph.home.link.text` —
  ident survives), `inspector.cjs` (clicks the renamed doc morph).
