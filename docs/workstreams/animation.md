# Workstream: animation

Charter (seeded from triage in the primary workspace): **looping playback and palette cycling on the paint tier** — the declared ephemeral phase family ([ADR-0183](../adr/0183-the-playback-spine.md), [ADR-0225](../adr/0225-the-ephemeral-step-phase.md)) gains two members: the **looping step phase** (the stored-frame sequence player ADR-0225 already built, amended from settle-on-final to wrap-around, with a view-side helper that turns a bitmap list into frame sections) and the **palette cycle phase** (`ui.section.cycle` carrying `ui.cycle(period_ms, origin, run)` — the classic Amiga/VGA trick: one stored bitmap whose slot→color resolution rotates at paint time). Both are browser-computed, never read back, never stamped — no machine, driver, or log involvement. Two slices with a human review gate between.

## Problem

The machine can't animate. The only render triggers are transactions and (with the `tick` workstream, in flight) declared-interval wakes — and both produce scene content at coarse rates, when animation is presentation that wants 60 Hz flips of _unchanging_ content. ADR-0225's step phase already stores frames and plays them back browser-side, but it **clamps to the last frame** — match-3's settle-on-final semantics — so a looping sequence (a gif-style sprite, a blinking indicator) cannot be spelled. And the cheapest animation those machines ever had — palette cycling, where pixels never change and the slot→color mapping rotates — has no spelling at all, despite the system already doing paint-time slot resolution: ADR-0075 decision 6 has the compositor resolving theme2's four symbolic slots against the current theme at draw time. That resolution step is exactly where cycling lives.

The dividing line drawn by the tick charter holds throughout: phases paint time _within_ a scene — browser-local, sub-second, never scene content; wakes re-render scenes _about_ time. An animated sprite isn't about time, and neither is a cycled bitmap. Ticks are the wrong tier for both (the seed's integer-second resolution caps them at 1 Hz; every frame change would be a machine pass plus wire deltas re-sending bytes the viewer has).

## Decisions already made at triage (do not relitigate)

- **Both techniques are paint-tier phases.** No driver changes, no `src/runtime.rs`, no new render triggers, no log traffic. Latch, dirty-band, and golden disciplines follow ADR-0225's landed pattern: the compositor computes the phase from its own paint clock (`ment_compositor_*` paint parameters), the reference compositor and goldens never set a clock, `prefers-reduced-motion` paints the static posture.
- **The loop is an amendment to the step phase, not new machinery.** Same latch per (section, nonce), same index arithmetic, same dirty-band note on change — the only delta is wrap instead of clamp where the playback mode says so. Match-3's clamp semantics must not move: a step phase that settles still settles.
- **Frames are stored data; the step phase never knows they're bitmaps.** A looping sprite's frames are an extra-data attr (`list.of(bitmap())` — the `demo.match3.anim` record precedent); a view-side library helper emits one `ui.image` child section per stored frame, and the step phase picks among sections as always. Text frames, rect frames, and mixed content come free with the same helper.
- **Reduced motion paints the posture that reads as not playing.** ADR-0225 paints the final frame for a settling step phase — right there, wrong for a loop. A wrap-mode step's static posture is the resting frame: lean frame 0 unless the prop names one.
- **The cycle phase rotates the mapping, not the pixels.** `ui.cycle(period_ms, origin, run)`: phase = `floor(elapsed / period) mod run` on the paint clock; at paint, slot `k` resolves to palette entry `(origin + k + phase) mod run`. On theme2 (`origin 0, run 4`) the four theme slots rotate through each other — one stored 2bpp bitmap, a four-phase flow — exactly ADR-0075 decision 6's resolution step made time-varying. The `origin`/`run` shape is chosen so the **deferred indexed encoding** lands into it unchanged: its `ui.cycle` rides the referenced palette entity's entry list, the full 8–16-entry run. This workstream lands theme2 only.
- **No stored per-frame palettes, ever.** Writing palette state per frame is log churn, undo noise, and a violation of "phase is time, never state." No view-side color rotation either — that is the tick tier doing paint work at 1 Hz.
- **A cycling image is one section.** No children, no hit-test change, no capture. The cycle phase annotates the section the way the playhead annotates the timeline: paint-only.
- **The step phase restarts; the cycle never does.** Match-3 restarts playback by changing its nonce, which relatches. A decorative cycle has no restart gesture — lean: latch per section at first paint, no nonce. Symmetry with the step phase's latch key is an ADR question, not a triage decision.
- **Transport-synced cycling is named, not built.** The playhead already derives from the transport basis and the audio clock ([ADR-0183](../adr/0183-the-playback-spine.md)); a cycle locked to the playing song's beat is the same shape. Recorded as a deferral on #148c2cdb64d3, built when a consumer appears.

**Non-goals (this workstream):** tick-driven or computed-frame animation (the tick tier's honest use; wants a finer `env.millis` read — its own ADR if a consumer appears), the indexed encoding and palette entities themselves (#bf8f9c7472b1 owns them; the cycle contract only anticipates them), sprite-sheet packing (one bitmap per frame), animation authoring tools, transport-synced cycles, finite loop counts (lean: infinite loop; a loop-N-times-then-clamp is a follow-on if a consumer appears), easing or tweening between frames.

## ADR questions (decide in the ADRs of each slice's range, don't relitigate the lean)

- **Slice 1 — the looping step phase.** The wrap spelling: a mode field on `ui.step(nonce, steps, duration_ms)` vs a sibling prop value (lean: extend the prop value's shape — the step phase is one phase, modes are data, and a second section prop would double the latch plumbing); the exact static-posture rule for wrap mode (frame 0 vs a named resting frame, and whether the prop grows a field to name one); confirmation that the nonce relatch is untouched by wrap; the helper's home and signature (beside the other view-side conveniences in the ui vocabulary — outputs-first per ADR-0006, the bitmap list in, child sections out); the exhibit's placement (lean: a new page on the gallery board, [ADR-0065](../adr/0065-gallery-boards.md)'s components-catalog pattern — a looping sprite specimen and a mixed-content specimen); goldens (static postures only; every pre-existing golden byte-identical — the clamp match-3 goldens must not move); wire impact (whatever the wrap spelling changes in the section payload — smoke/e2e rows per match3 slice 3).
- **Slice 2 — the palette cycle phase.** The prop's exact names (`ui.section.cycle` carrying `ui.cycle(...)` — the `ui.section.step`/`ui.step` naming pattern); the latch key (per section at first paint, no nonce — vs the step phase's `(section, nonce)` for symmetry's sake); the out-of-contract story (`origin + run` exceeding theme2's four slots — lean: the compositor clamps the run to the slot count and the golden pins the degrade, the step phase's malformed-frame posture); the validation home (the entry's `test()` attr pins the contract, the compositor trusts the wire the way it trusts `ui.step`); whether the cycle composes with a step phase on an _ancestor_ section (a cycled sprite inside a playing sequence — lean: independent phases compose naturally, the golden proves one); the exhibit (cycled theme2 specimens beside slice 1's looping ones — flowing water, a pulsing indicator, a spinning marker, one bitmap each); goldens and wire rows as slice 1.

## Phases

### Slice 1 — the looping step phase

1. **ADR: the looping step phase** — the wrap amendment to [ADR-0225](../adr/0225-the-ephemeral-step-phase.md), the static-posture rule, the helper, the exhibit placement; DESIGN.md ADR index row.
2. **Vocabulary + machinery** — the `ui.step` wrap spelling and the bitmap-frames helper in `mnt/stdlib/ui.mnt` (sorted by ident, `test()` attrs pinning the index arithmetic); compositor support in `src/render/` (wrap index, static posture, dirty-band note unchanged); the browser shell's wire handling in `web/`; the exhibit view and its specimens in `mnt/demo.mnt`; compositor unit tests (wrap arithmetic, latch untouched, reduced-motion posture); goldens.
3. **Gates + doc sync** — `cargo fmt`/`build`/`test`, prettier, web smoke/e2e rows; browser.md's ephemeral-phase prose; DESIGN.md ADR index row; backlog updated.

**STOP. Human review of slice 1 before slice 2 begins.**

### Slice 2 — the palette cycle phase (post-approval)

4. **ADR: the palette cycle phase** — the prop contract, the theme2 slot semantics, the indexed-anticipation clause, the latch key, reduced motion, wire format; DESIGN.md ADR index row.
5. **Vocabulary + machinery** — `ui.section.cycle`/`ui.cycle` in `mnt/stdlib/ui.mnt`; the compositor's paint-time slot rotation in `src/render/` (theme2 resolution made time-varying behind the phase); the wire addition in `web/` + smoke/e2e rows; the cycled specimens on the exhibit page in `mnt/demo.mnt`; compositor unit tests (phase arithmetic, clamp degrade, reduced-motion static, composition with an ancestor step phase); goldens.
6. **Browser verification + doc sync** — the exhibits verified in the browser (the loop plays and wraps; the cycle rotates with no transactions in the log; reduced-motion paints both static); browser.md's ephemeral-phase list grows its fourth member; DESIGN.md ADR index row; backlog drain — the indexed-anticipation note on #bf8f9c7472b1 and the transport-sync deferral on #148c2cdb64d3, any remaining-scope items minted with `bin/new-backlog-item`.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus `cargo run -- render-demo` drift: every pre-existing golden byte-identical — the clamp match-3 goldens especially; new goldens pin static postures (the reference compositor never sets a clock). The web smoke/e2e suite green after each slice's wire change.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index rows (one per ADR).
- `docs/browser.md` — the ephemeral-phase prose (the loop mode; the cycle as the fourth member).
- `mnt/stdlib/ui.mnt` — the wrap spelling, the bitmap-frames helper, `ui.section.cycle`/`ui.cycle`.
- `mnt/demo.mnt` — the exhibit page, its specimen views and stored frames.
- `src/render/`, `web/` — the compositor support and wire handling.
- `docs/backlog/` — the anticipation note on #bf8f9c7472b1, the transport-sync deferral on #148c2cdb64d3, follow-ups minted along the way.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- Merge-order note: the open `tick` workstream also adds entries to `mnt/stdlib/ui.mnt`; the ident ranges are disjoint (`ui.section.*`/`ui.step`/`ui.image.*` vs `ui.view.tick`) and there is no functional dependency — either order merges, conflicts trivial.

Status: merged into main on 2026-12-17.
