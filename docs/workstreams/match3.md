# Workstream: match3

Charter (seeded from triage in the primary workspace): a **match-3 puzzle game** (Bejeweled-like) as demo content — turn-based, untimed, ending when no swap produces a match; no scoring, no 4/5-match bonuses (a run of ≥3 is one match, the whole run clears). Three slices: the **game model** (pure predicates + typed commands, no UI), the **view** (punned board view, lo-fi tileset, gap-click swaps, deadlock overlay, games board), and the **animation** (an ephemeral step-phase display extension that plays the stored cascade back frame by frame), with a human review gate between each slice.

## Problem

The demo has value-schema families that pun as their own views (`bitmap`, `color`, `pattern`, `sound`) and typed commands as the only state-change path, but no demo content that exercises the **compute-to-quiescence-then-present** shape: one gesture → one pure batch that derives a whole derived history (a cascade) → a presentation that plays it back over time. A match-3 is the smallest complete instance of that shape, and it is pure except at two seams: entropy (deals, refills) and time (the playback). Both seams are where the model's existing answers get exercised rather than invented: entropy crosses the command boundary as data (batches are pure — no `use` sends), and time is display state the database does not hold (the caret-blink/playhead doctrine of declared ephemeral phases).

## Decisions already made at triage (do not relitigate)

- **Defaults are 8×8 and 6 kinds, stored as data.** Bejeweled classic is 8×8/7, Candy Crush 9×9/6; fewer kinds → denser matches → bigger cascades and a longer road to deadlock, which suits an untimed ends-at-deadlock game. `demo.match3.size` and `demo.match3.kind_count` are required attrs; the constructor just spells the defaults.
- **The board is a flat row-major `list.of(int())`, not a list of lists.** Well-formedness is one checkable fact (`list.length(data) = w·h` — the `bitmap.size`/`bitmap.data` parallel), a cell read is one `list.at(data, y·w + x)`, and gravity — the column-axis operation that makes list-of-lists awkward — is a strided gather. Not a `bitmap` either: a sibling value-schema entity with bitmap's _shape_ (required attrs, packed payload, punned view), no pixel semantics.
- **Cells are `0..k−1`; `k` is the empty marker.** Settled boards never contain it; animation frames do (cleared-but-not-yet-fallen cells).
- **The board is one value replaced wholesale per move, never cell datoms.** One transaction per move; undo is one transaction; every predicate chews an immutable value. The game is an entity (mutable state, the `repl.session` posture) carrying the value-schema required attrs.
- **The model settles instantly; the animation is presentation of stored data.** The swap command's batch derives the whole cascade to quiescence (swap → clears → falls → refills → repeat) and writes the settled board **plus the frames** as an extra-data attr `demo.match3.anim` (the list of intermediate boards, post-swap through quiescence, empties where cells are cleared). Undo of a move is exactly one transaction, anim included. No `demo.match3.anim` datom = settled.
- **Entropy crosses the command boundary as data.** `db.command.batch` is pure (no `use` sends — it could not be more explicit), so every random value arrives as a command item rolled in a handle clause, which _is_ a use context (the `demo.morph.copy` call-site minting precedent): `use(random.in_range(s, range.to(0, N)))`, then commit. Downstream, one stateless indexed roll (`demo.match3.roll`, a splitmix-style pure hash over `(seed, i)`) derives every refill deterministically — no sequential threading, inspectable before commit, replayable.
- **The swap is two adjacent cells plus a seed**: `demo.match3.swap(game, seed, x1, y1, x2, y2)`. Two cells, not a direction enum — the type grammar has no union shapes, and the hit-test knows both cells anyway. The batch guards adjacency and legality (would it match?); failure is the silent veto, the head-match discipline.
- **Game over is derived at render, never stored.** `demo.match3.moves` enumerates every adjacent swap that produces a match (64 cells × 2 neighbors — trivially cheap); empty → the overlay. Derived means the overlay can never go stale under undo or a second window.
- **Interaction is gap-click.** One board section capturing `pointer.down` (the authoring rule — the board plane's pan grabs uncaptured presses), committing on release-inside click; render and handle read one shared geometry clause (`demo.match3.geometry` — pitch 36 = 32 tile + 4 gap; the `color.theme.slots` precedent: hit-testing welded to paint). A gap hit names the adjacent pair; an illegal pair commits nothing (swap only if it matches, per the game's rules). Cell clicks do nothing in v1. A click during animation replaces the `anim` record (the model is already settled; the nonce restarts playback) — honest v1, no input queue.
- **The overlay is white 50% dither + headline large, and clicking it re-deals.** A full-board rect with `ui.style.fill_color` white + `ui.style.fill_pattern(demo.pattern.gray50())` (the pattern masks the fill — the chrome-shadow dither trick in white), "No more moves!" in a demo text style over `font.headline.large()`. The overlay captures the click and commits a re-deal — the entropy is available there, and it closes the loop on an endless game.
- **The registry constructor deals an authored opening; randomness lives in the re-deal.** The constructor registry machinery mints the command box (ids only), so a randomized `create` batch is impossible today. The constructor deals a curated opening board stored as demo data (also the golden's friend); randomized deals are `demo.match3.deal(game, seed)` committed from the view's own handle. Deal generation repairs deterministically from the seed: no initial matches, at least one move (bounded repair recursion; throw on exhaustion — unreachable at 8×8/6).
- **The tileset is a schema entity of 32×32 bitmaps**, `demo.match3.tileset.items` a list of six bitmaps (circle, square, triangle, x, diamond, + — authored as demo data, bytes computed offline); the view declares `ui.view.param(ui.view.param(demo.match3.tileset(), demo.match3.tileset.lofi()))`. The inspector is a tileset picker (the `db.command` editor-section precedent, `ui.view.param.set` per pick); the lean is that pickers filter to tilesets whose item count equals the game's `kind_count`.
- **Slice 3's playback needs a small display-protocol extension, and v1 ships without it.** A pure render has no clock — render runs on events and commits, so nothing re-invokes it between them. The precedent tier is the declared ephemeral phases (caret blink, playhead): time-valued, browser-computed, never read back. But the playhead modulates paint only; a match-3 needs the phase to pick _content_ (which frame's 64 cells to show) — a section prop the browser resolves against a clock latched per nonce. Slice 1 and 2 land with the board jumping to settled state; the anim frames are computed and stored from day one so the tests pin cascade correctness with no display involved.

**Non-goals (this workstream):** swap-slide animation (tiles sliding before the clear), input queueing, the click-cell-then-click-neighbor gesture, animated/multi-frame tiles, score and survival stats, a better tileset (that is the bitmap-editor motivator, not this charter), randomized registry constructors as a general mechanism.

## ADR questions (decide in the ADRs of each slice's range, don't relitigate the lean)

- **Slice 1 — the model.** The exact predicate roster and contracts (`cell`, `runs`/`matches`, `gravity`/`fall`, `cascade`, `moves`, `roll`, the deal generator) and their argument orders per ADR-0006; what counts as one animation step (per-clear, per-fall, or combined — lean: one frame per derive step, empties marking the just-cleared); the roll's hash recipe; the repair bound and its exhaustion throw; the `anim` value shape (where the nonce rides — lean: `demo.match3.anim(nonce, frames)`, the nonce the handle rolls with the seed); the opening board's data and its self-validating `test()` attr (no runs, ≥1 move, verified by the model's own predicates); the command roster's `db.shape`s.
- **Slice 2 — the view.** The board's placement: lean a new `demo.board.games` reached from a home-board launch button (the sound-gallery precedent), the game morph mounted on it beside a deal `db.command` button; the geometry numbers (margin, board extent, the morph's size convention); the degrade posture for a mismatched tileset/kind count; the overlay's demo style entities; the tileset picker's rows and pick transaction; the constructor's registry row (`db.create.type(demo.match3())`, the create-and-mount skeleton), mount size, and the registry enumeration test's new member count; the six tiles' bytes; goldens.
- **Slice 3 — the step phase.** The prop's name and shape (sibling of `ui.section.playhead`/`ui.playhead(origin, frames)` — carries nonce, step count, per-step duration); where the per-step duration lives (fixed constant vs the anim record); the nonce-latch semantics (browser-local clock latched at first paint of a new nonce; index clamped at the last frame; divergence between windows until settle, the caret-blink posture); the dirty-band story (the playhead's moved-bands note); `prefers-reduced-motion` (lean: static final frame); the glossary entries (ui vocabulary — this slice's only glossary work), the compositor change in `src/render`, the browser-shell change in `web/`, and the wire/golden impact.

## Phases

### Slice 1 — the game model (this review gate's scope)

1. **ADR: the match-3 model** — the schema entry, the cell domain, the predicate roster and contracts, the frames representation, the seed discipline, the command roster; DESIGN.md ADR index row.
2. **Vocabulary + commands** — `demo.match3` and its predicates in `docs/demo.mnt` with `test()` attrs (runs, gravity, cascade-to-quiescence, moves, roll determinism, swap guards and veto, deal repair); the swap and deal commands; the authored opening entity, self-validated by a test.
3. **Gates + doc sync** — `cargo fmt`/`build`/`test`, prettier; `demo.mnt` is loaded by the drift tests, so the entry tests run in the suite; `DESIGN.md` ADR index row; backlog items updated.

**STOP. Human review of slice 1 before slice 2 begins.**

### Slice 2 — the board view (post-approval)

4. **ADR: the match-3 view** — geometry clause, render recipe, gap-click handle, overlay, tileset param and picker, board placement, constructor.
5. **View + tileset + constructor** — the punned view (render/handle/inspector), `demo.match3.tileset.lofi`'s six bitmaps, the games board and home-board link, the registry constructor with the authored opening, driver tests through the delivery path (legal gap click swaps once, illegal clicks commit nothing, overlay renders on a deadlocked board and re-deals on click, undo steps one move); goldens.
6. **Browser verification + doc sync** — wasm rebuild, `browser.md` prose, `DESIGN.md` ADR index row, backlog items updated.

**STOP. Human review of slice 2 before slice 3 begins.**

### Slice 3 — the step phase (post-approval)

7. **ADR: the ephemeral step phase** — the prop, the latch semantics, timing, dirty bands, reduced motion, wire format, glossary entries.
8. **Protocol + playback** — the section prop in the glossary, the compositor support in `src/render` with unit tests, the browser shell in `web/`, the view's render growing the frame sections (keyed on the anim record, absent = settled as today); goldens; web smoke/e2e rows for the wire change.
9. **Browser verification + doc sync** — the playback verified in the browser (a cascade plays through and settles), `browser.md`'s ephemeral-phase list grows its third member, `DESIGN.md` ADR index row, backlog items updated.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus `cargo run -- render-demo` drift: the only changed goldens are the new ones — every pre-existing golden byte-identical. `node web/smoke-node.cjs` where the wire changes (slice 3).

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index rows (one per slice's ADR).
- `docs/browser.md` — slice 3's ephemeral-phase prose; slice 2's demo-surface mention if the launch surface warrants it.
- `docs/demo.mnt` — the schema, predicates, commands, view, tileset, opening board, boards and morphs; goldens under `docs/screenshots/`.
- `docs/glossary.mnt`, `src/render/`, `web/` — slice 3 only (the step-phase vocabulary and machinery).
- `docs/backlog/` — remaining-scope items and follow-ups discovered along the way (minted with `bin/new-backlog-item`).
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- No known merge-order dependency on other open workstreams.

Status: open — slice 1 landed (ADR-0223); awaiting human review before slice 2.
