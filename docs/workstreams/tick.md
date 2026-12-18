# Workstream: tick

Charter (seeded from triage in the primary workspace): **non-transaction render triggers and the seeded render environment** — the display loop's trigger set grows from one ({quiescent batch}) to two ({quiescent batch, wake}), and render invocations gain a driver-seeded ambient read (`env.unix`), the inward sibling of ADR-0044's send-through builtins. The first consumer is a **clock morph** — demo chrome showing the current time, rendered by an ordinary view, advanced by wakes that stamp nothing. Two slices: the **mechanism** (the wake + the ambient read, with driver tests and doc amendments), then the **clock** (view, placement, constructor row, goldens), with a human review gate between.

## Problem

Today the only thing that re-invokes a view is a stamped transaction (ADR-0054: render once per quiescent batch), and a render is a pure read of the checkout. A view that wants to show anything time-varying is therefore stuck as the joke clock — correct only when some unrelated write lands. The declared ephemeral phases ([ADR-0183](../adr/0183-the-playback-spine.md), [ADR-0225](../adr/0225-the-ephemeral-step-phase.md)) were built exactly to keep time out of the scene, but phases modulate paint within a scene: the caret blinks, the playhead slides, the step phase picks a stored frame — none of them can put _content_ (digits) into the scene, and their clocks are elapsed-since-latch, not civil time.

The naive clock needs two separable pieces, and each is independently useful:

- **A trigger that is not a DB update.** ADR-0054's own conclusion is that the loop is runtime glue over landed pieces; a second trigger is more of the same glue, not engine machinery.
- **A time source the pure render can read.** ADR-0011 classifies current time as an effect, but a `use` send is the wrong spelling inside a render: render invocations establish no provide extent (ADR-0054 §5), so an unmatched `use` bubbles to the root as `db.error.unhandled`; and per-send reads break within-invocation determinism — two clock morphs on one screen could disagree. The right spelling is ADR-0011's own DB-lookup template: _a predicate is pure because it reads the task's snapshot_ — a render reads the pass's stamped seed.

## Decisions already made at triage (do not relitigate)

- **The trigger set grows to {quiescent batch, wake}.** A wake is an explicit driver entry the browser shell calls from a timer; tests and the reference driver call it directly. Never a hidden `setInterval` inside the machinery — the goldens never self-tick.
- **Subscription is declared, not inferred.** The view entity carries `ui.view.tick(ms)` — data, like `ui.view.param` (ADR-0080's declaration culture). The driver reads subscriptions at assembly. No dependency tracking: a view declares "wake me," it does not declare what it reads. V1 wake granularity is **whole-plane re-invocation** at the subscribed rate — the reconciler diffs, so non-clock morphs emit nothing; per-subscribed-frame wake granularity is the recorded reopen, not v1 (ADR-0054's no-refinement-until-measured stance).
- **Wakes are render triggers only.** A wake never delivers events (no `ui.view.handle` run), never executes commands, never stamps a transaction: undo, history, and audit are untouched by construction. Time is an input to display, never a command. An alarm — code that _acts_ on time — is #17407c76748d's `wait` territory, deliberately not this.
- **One seed per render pass.** The driver reads the host clock once at pass start and threads the seed into the invocation context; `env.unix(out)` unifies against it. `env.unix` is a reserved-head read, not a `use` send — the inward sibling of ADR-0044 decision 3's send-through builtins (`ui.focus` is boundary-_performed_, outward; `env.unix` is boundary-_sourced_, inward). Every clock on the screen shows the same second; transaction renders seed too, so a clock is current at every pass — wakes just make passes frequent.
- **The purity sentence is amended, not abandoned.** Render: "reads the checkout **and the seeded environment**, performs nothing." No provide extent is established around render invocations; `env.*` reads do not interact with cancellation; handler clauses cannot read the env in v1 (stamped timestamps join when the time model lands).
- **Recompute is honest at attach — accepted divergence.** Wake-driven emissions are ordinary render messages, so replaying the message record still reproduces exactly the display state. But a fresh attach recomputes with the _current_ seed: the clock shows attach-time, not history. This is the ADR-0225 posture ("a second window replays from its own first paint") applied to scene content — both windows show now, which is what a clock means.
- **The dividing line versus the phases stands.** Phases paint time _within_ a scene — browser-local, sub-second, never scene content, `prefers-reduced-motion`-gated. Wakes re-render scenes _about_ time — machine-side, second-grained, and their content is ordinary sections. `ui.view.tick` floors at 250 ms so the tiers cannot blur. Reduced motion does **not** stop the clock — a clock is information, not motion. (A blinking colon on the clock face would be a phase inside a ticked scene; the tiers compose.)
- **`env.unix` is a stopgap, not the time model.** It binds raw integer seconds since the Unix epoch, UTC — no civil formatting, no zones, no `instant` value. #697d0e12f381 stays the owner of all three; the demo clock does integer arithmetic.
- **The timer is idle when idle.** The timer exists only while a presented view subscribes; view-as re-pointing updates the subscription set at the next transaction render. A board whose only subscribed view closes disarms the timer.

**Non-goals (this workstream):** the time model (instants, civil time, zones — #697d0e12f381), language timers and `wait` (#17407c76748d), sub-second animation (the phase tier, ADR-0225), stamped timestamps, analog faces or rich clock styling, per-frame wake granularity, and wake sources beyond the timer (media-ended, clipboard, focus-driven repaints — the _class_ of non-transaction triggers is what the ADR names; only the timer lands).

## ADR questions (decide in the ADRs of each slice's range, don't relitigate the lean)

- **Slice 1 — the mechanism.** The attr's exact spelling and shape (`ui.view.tick(ms)` bare vs a value-carrying form); the floor's number and the clamp rule; the wake entry's signature and where a test's pinned seed rides (driver construction vs entry argument — lean: entry argument, so one driver serves both the harness and the browser timer); where the seed lives in the invocation context and `env.unix`'s exact contract (always binds, never fails, constant within a pass); wake/batch coalescing (the driver's one render pass serves both — a wake is just a pass with no batch behind it); the idle rule's mechanics (subscription set recomputed per assembly, arm/disarm at render); the harness posture (reference driver never ticks; `env.unix` pinned per test, the ADR-0018 decision 4 discipline); the placement of the new vocabulary (`ui.view.tick` in `mnt/stdlib/ui.mnt` beside `ui.view.param`; `env.unix` in `mnt/stdlib/core.mnt` beside `uuid.now` — the boundary-sourced tier); and the exact invariant sentences to amend (ADR-0054's loop decision, browser.md's purity and reproducible-cache paragraphs, ADR-0044 decision 3's family gaining its inward sibling).
- **Slice 2 — the clock.** The clock view entity's render recipe (digits from the seed via integer arithmetic, the text style, the size convention); placement (lean: a screen-parented demo morph, fixed chrome); the registry constructor row (the [ADR-0213](../adr/0213-the-color-constructor-and-the-create-and-mount-skeleton.md) create-and-mount skeleton; the test-pinned 8-row/120px menu grows for a ninth row); the goldens posture (new screenshots only, seed-stamped; every pre-existing golden byte-identical); and the driver tests (two clocks show one second; a clock is current at every transaction render; a wake commits nothing — undo untouched; closing the clock disarms the timer; the menu's new row count).

## Phases

### Slice 1 — the wake and the seeded environment

1. **ADR: the display-loop wake and the ambient read** — the trigger set, the subscription attr, the wake entry, the per-pass seed and `env.unix`, the purity/recompute amendments, the vocabulary placement; DESIGN.md ADR index row.
2. **Machinery + tests** — the `ui.view.tick` and `env.unix` entries in `mnt/stdlib/ui.mnt` / `mnt/stdlib/core.mnt` (sorted by ident, `test()` attrs pinning the seed contract); driver support in `src/runtime.rs` (assembly reads subscriptions; the wake entry; the seed threaded to render invocation; the `env.unix` read in the interpreter) — no wire change, wakes reuse the render-delta message path; the browser shell's timer wiring in `web/` calling the wake entry; driver tests: a wake re-renders a subscribed view with no transaction in the log, an unsubscribed board never re-renders, a wake commits nothing (undo untouched), one seed per pass (two clocks, one second), `env.unix` unifies against the pin.
3. **Gates + doc sync** — `cargo fmt`/`build`/`test`, prettier; browser.md's loop and purity prose amended; DESIGN.md ADR index row; #697d0e12f381 noted (the env read is a stopgap) and #17407c76748d noted (wake ≠ timer) in the same pass.

**STOP. Human review of slice 1 before slice 2 begins.**

### Slice 2 — the clock morph (post-approval)

4. **ADR: the clock** — the view entity, the render recipe, placement, the constructor row, the goldens posture.
5. **Landing** — the clock view and constructor in `mnt/demo.mnt`; the demo screen's clock morph in the seed content; driver tests through the delivery path; goldens (new screenshots only, seed-stamped, pre-existing byte-identical).
6. **Browser verification + doc sync** — wasm rebuild; the clock verified in the browser (it advances with no transaction in the log, and an unrelated edit's undo re-renders it still-current); browser.md's demo-surface prose; DESIGN.md ADR index row; backlog drain — the per-frame-wake-granularity reopen item minted with `bin/new-backlog-item`, any remaining-scope items recorded, #697d0e12f381/#17407c76748d updates if slice 1 left them stale.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. Plus `cargo run -- render-demo` drift: every pre-existing golden byte-identical; new goldens seed-stamped (the reference driver never ticks and pins `env.unix`). The web e2e suite green after slice 1's timer wiring.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index rows (one per ADR).
- `docs/browser.md` — the display-loop trigger sentence, the amended purity sentence, the env-read tier beside the send-through family, the recompute amendment to the reproducible-cache paragraph, the clock's demo-surface mention.
- `mnt/stdlib/ui.mnt`, `mnt/stdlib/core.mnt` — the `ui.view.tick` and `env.unix` entries.
- `mnt/demo.mnt` — the clock view, constructor, and seed content.
- `src/runtime.rs` (+ interpreter), `web/` — the wake machinery and the timer wiring.
- `docs/backlog/` — the per-frame-granularity reopen item and follow-ups minted along the way; #697d0e12f381 and #17407c76748d updated where this workstream's decisions touch them.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter.
- No known merge-order dependency on other open workstreams.

Status: slice 1 landed (ADR-0231, the wake + seeded environment, machinery, driver tests, web timer wiring, and doc sync) — awaiting human review before slice 2 begins.
