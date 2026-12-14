# ADR-0185: The transport and the seam — stored intent, the command set, the tracked heads, the refill export, the owner's loop, and the playhead prop

- **Status**: Accepted
- **Date**: 2026-12-14

## Context

[ADR-0183](0183-the-playback-spine.md) fixed the spine and [ADR-0184](0184-the-song-value.md) the value. What is left is the whole working machine around them: where the intent lives, which commands write it, what the two new effect heads are, how the window asks for a window of music, what it does with the answer, and how the head that shows the position is declared by the scene without the position ever entering it.

The constraints are the spine's, restated only where they bite here:

- **The record stores intent and nothing else.** No playhead position, no epoch, no last-refill time. The owner derives position from its own `AudioContext` clock.
- **The commands are ordinary typed commands.** One stamped transaction per gesture, undoable, no-op suppressed, the database the only state.
- **The owner pulls.** The machine does not push on a timer and knows no tempo; the browser owns the clock, the horizon, and the node registry.
- **The browser's clock is the only clock; the machine's coordination is integer frames.** The basis crossing the wire is the mapping, never a position.
- **A reload restarts the phrase** at the stored start frame. Continuation is deferred in #72.

## Decision

**A six-attribute screen-tier record, a six-command vocabulary with a restart nonce, two tracked effect heads on `sound.play`'s tier, an out-of-band refill export answered by the ordinary audio batch, an owner loop with a registry that can cancel the future, and a playhead declared by a section prop whose phase is a paint parameter.**

### 1. The record is screen state: six attrs beside `volume`/`muted`

- `ui.screen.song` — `song()` ref, cardinality one: the timeline the screen is set to play.
- `ui.screen.song_start` — `int()`, cardinality one, **absent reads 0**: the frame the phrase begins at.
- `ui.screen.song_playing` — `value()` presence marker: playing when present.
- `ui.screen.song_loop` — `value()` presence marker: repeat the timeline when present.
- `ui.screen.song_gain` — `float()`, cardinality one, **absent reads 1.0**: the player multiplier.
- `ui.screen.song_run` — `int()`, cardinality one, **absent reads 0**: the restart nonce.

The screen tier is the implementation of "a transport is a user preference" — the lean triage named. It is not a `song.player` entity per presented song, because the position is derived already (so there is nothing per-presentation to own) and because a screen-level record is what survives navigation while a view is unmounted. A second transport per machine is not in this stage's vocabulary, and `ui.screen.root` is the one screen the driver presents. The attrs follow the `ui.screen.volume`/`ui.screen.muted` conventions exactly: presence markers for flags, absent-reads for the numeric defaults, `cardinality one` on the values.

### 2. `song.play` restarts, and the restart nonce is why it is observable

`song.play(screen, song)` is one command:

- a **different** song than the stored one replaces `ui.screen.song` (retract-carried) and retracts `ui.screen.song_start` (the new song plays from its top);
- the **same** song leaves the selection and the stored start alone;
- it asserts `ui.screen.song_playing` (no-op suppressed), and
- it always bumps `ui.screen.song_run`.

Pressing play again on a song that is already playing therefore writes **only the nonce** — and that is deliberate. Without it, play-while-playing would produce no transaction and the owner would see no basis change, so it could not restart; with it, the answer to "what does play do when already playing" is **restart**, which is what a play button on a paused-at-the-end non-looping phrase must do, and what a musician expects from "play". A seek followed by play resumes from the sought frame because the same-song branch preserves the start; choosing a different song clears it, which is a play-through-from-the-top, not a resume.

**The command has one arity.** `db.command.batch` is cardinality-one (ADR-0059: one command, one transaction), so an entity cannot carry per-arity batch clauses; the subject-open spelling (`song.play(song)`, short by the screen slot) is the resume form, completed by the standard button's context binding. `song.restart(batch, screen)` is the shared nonce expansion both the command and its tests read, so the nonce moves exactly once per play.

### 3. The rest of the command set, with its no-op and undo discipline

- `song.stop(screen)` — retract the play intent; empty batch when already stopped (a veto: no transaction). The basis change alone tells the owner to cancel every future voice.
- `song.seek(screen, at)` — `at` an int in `[0, frames)` of the stored song, **validated and thrown** when out of range (a user gesture deserves a loud refusal, not a silent veto); retract-carried, no-op suppressed, `0` retracts (absent reads 0). A running transport re-epochs on the basis change.
- `song.loop(screen)` / `song.unloop(screen)` — the presence pair, no-op suppressed, one transaction per gesture (the `mute`/`unmute` shape).
- `song.set_gain(screen, gain)` — a non-negative **finite** float (negative, NaN, and infinite throw), retract-carried, no-op suppressed, `1.0` retracts (absent reads 1.0).

Every command is one `db.command.batch` clause and one stamped transaction, so every gesture is undoable with the log; an undo of play stops the music, and an undo of a seek re-epochs the owner at the previous frame. The gain is applied where the boundary builds each scheduled play's gain (ADR-0183 decision 8), so it takes effect at the next window — already-scheduled voices keep the gain they were built with.

### 4. The tracked heads: `sound.schedule` and `sound.stop`

`sound.schedule(voice, snd, at)` and `sound.schedule(voice, snd, at, gain)` are reserved base-handler effects beside `sound.play`, output-first: the native handler mints a **fresh UUIDv7 voice** through `Machine::mint_voice`, enqueues the play with its voice and absolute frame, and binds the voice into the out slot (the `uuid.now` shape). `sound.stop(voice)` enqueues the cancel for a 0-item voice box. Both send through the receiver chain, so a `provide` shadows them and the play trace is the test surface; both are registered in `HEAD_NAMES` with their glossary entries marked `predicate.builtin`.

The **same mint** is the refill export's: a play the transport scheduled and a play language code scheduled share one identity discipline and one source, so the registry has one kind of key. The heads' first language callers arrive with the note-sequence stage; in v1 the refill export is the scheduled play's producer and the Rust tests pin the mint, the enqueue, the out binding, and the stop.

### 5. The wire: `voice` and `at` join the play; the batch gains `stops` and `transport`

`wire::AudioPlay` gains `voice: Option<String>` and `at: Option<i64>` (an absolute owner-clock frame; absent = an untracked play at arrival). `wire::AudioBatch` gains `stops: Vec<String>` and `transport: Option<AudioTransport>`, where `AudioTransport` is `{playing, rate, frames, start, looping, run}` — the basis, never a position. `run` is the restart nonce: every `song.play` bumps it, so a play that changes nothing else is still an observable basis change. The payload rule is untouched: the content-key **acknowledgement memo** decides whether bytes ride a play, and the owner decodes a whole window before scheduling its first play; a key it cannot decode costs that event, never the window.

The basis ships whenever it moved since the last batch (the `audio_mix_sent` dedupe's sibling, `Machine::audio_transport_sent`), so a transport command that queues no play still reaches the owner. It is re-sent in full on owner election (below), which is what makes a reload, a new tab, or a handoff correct with no play command.

### 6. The refill request: out of band, answered through the ordinary batch

The owner posts `{type:'refill', from, to, epoch}` on its port; the worker (owner only) calls `ment_audio_refill(session, json)`. The export:

1. reads the stored transport; no song or not playing → `{"status":"idle"}` and nothing enqueued;
2. clamps: `from ≥ 0`, `to > from`, the span at most `song.frames` **and** at most `MAX_WINDOW_SECONDS` (2) at the song's rate; a non-looping transport's window stops at `start + frames` and a window past it answers `end`;
3. reads the `song.plan` entity's stored clause and applies it through the ordinary dispatch path (`runtime::apply_first`) with `[song, from, to, epoch]` — the scheduler is database code, reached without a presentation;
4. mints a voice per `song.plan.play(sound, at, gain)`, multiplies the transport's gain in, and pushes the scheduled sends;
5. drains through the ordinary `ment_host_audio` path, so the answer is one targeted `{type:'audio'}` message and there is **one path from machine to window**;
6. returns a small status JSON (`ok`/`empty`/`end`/`idle`/`error`) the worker logs.

The clamp is what bounds the plan to at most two repetitions, and the two-second cap is the machine's safety against a pathological `frames`; the **lookahead** stays the owner's (decision 7). `ment_audio_state(session)` returns the same batch shape with no plays and no stops — the worker posts it to a newly elected owner, so a joining window learns the basis and the mix without waiting for a command.

Rejected: delivering the request as a `ui.event` (a presented section would have to exist — music dies on navigation — and the message log is replayed to every joining window, so a refill in the log would re-plan per connection). The refill is a protocol request on the seam's own channel for exactly the reasons plays are.

### 7. The owner's loop: the epoch, the horizon, and the registry

The basis arrives on the batch. When it says playing, the owner:

- **establishes the epoch** — `epoch = floor(currentTime × rate) − start`, the owner-clock frame at which raw frame 0 sounds — unless the previous basis was already playing with the same `rate`, `frames`, `start`, and `run`, so a loop toggle does not restart the phrase while a play does;
- **cancels every future voice** before re-epoching on a real basis change (a play, a seek, a song change);
- **refills on a browser-local timer** (100 ms) while its horizon is below `0.5 s`, converting seconds to frames at the basis's rate, clamping its own non-looping window at `start + frames` exactly as the machine does, and stopping when a non-looping phrase ends;
- **schedules each play at `at / rate`** on the `AudioContext` clock (`src.start(when)`, immediate when the time is past), and registers `{src, gain}` by voice;
- **releases on `onended`** and **cancels on stop** — `src.stop()` on every future voice, which Web Audio permits before the start time, so a cue scheduled into the future simply never sounds.

A suspended context freezes its clock; the epoch stays valid, the timer keeps checking but requests nothing, and playback resumes at the same phase. The non-looping end stops the timer; the store still says playing (this stage has no completion event), the playhead stands at the end, and the next play press restarts through the nonce.

### 8. The playhead is a section prop, and its phase is a paint parameter

`ui.section.playhead` carries `ui.playhead(origin, frames)` — the frame the **static** bar sits at (the transport's stored start, read by the song view) and the timeline's length. The section's own width is the pixel span. The compositor paints a 1-logical-pixel foreground bar at `phase / frames` across that width, after the subtree like the caret, and:

- **the phase is a paint parameter**: `ment_compositor_playhead(on, phase)` sets it before a paint; `on = 0` restores the scene's static origin. The setter and the paint path note the old and new bars' bands dirty, so the incremental blit follows a moving head without a whole-canvas repaint.
- **the reference compositor and the goldens never set a phase**, so the golden pins the bar at the scene's origin — the static position, never a tick. The browser sets the phase from `floor(currentTime × rate) − epoch`, folded by the loop rule (`raw mod frames` looping, clamped once otherwise) and frozen when the context is suspended.
- **nothing reads it back**: the bar is not a section, captures nothing, and never enters the log.

This is the declared-ephemeral-phase amendment ADR-0183 wrote in words, implemented in the one place a phase can live — a paint argument. A paused transport paints the static head at the stored start.

### 9. The demo, its golden, and the thing to listen for

`demo.song.cue` is four cues over the three demo sounds at 8 000 Hz (16 000 frames — two seconds): the blip at 0, the stereo pair at 9 000, the blip again at 12 000 (quieter), and a wrap-adjacent blip at 15 000. The half-second lookahead (4 000 frames) crosses the loop point on every window, so the wrap is exercised by simply playing it. `demo.board.gallery.song` holds a doc card and the song morph through the standard `song` view (readout, cue strip, play/stop/loop row), reached from the graphics board's new **cue list** button; the board carries the one new golden, `docs/screenshots/demo.board.gallery.song.png`.

The claims the automated gates pin: the plan dumps (ADR-0184's `test()` attrs), the tracked heads' trace and the refill→batch path (Rust tests in `src/audio.rs` and `src/interp/machine.rs`), the command transforms (glossary tests), and the golden's static head. The claims the ear makes, by hand: **stop kills cues already scheduled into the future** (press stop mid-phrase; nothing sounds after the press); **seek restarts from the frame** (seek to 1 000, press play; the blip restarts a second later); **a mid-play edit lands at the next window** (change the cue list's events while looping; the new cue appears within a lookahead, and no voice is cancelled); **a reload restarts the phrase** (reload the page; the phrase begins at the stored start, not mid-bar).

### 10. Failure modes, stated

- **No owner / no window:** nothing schedules; the transport stays intent; the worker drops the refill (a non-owner's request is ignored, and with no owner there is no requester).
- **No song / not playing:** the refill answers idle, no plays.
- **A suspended context:** no refills are requested; the registry keeps its scheduled voices and the clock resumes them.
- **A missing payload:** the ack memo's `audio.forget` heals it; the event is silent, the window is not lost.
- **A malformed song:** the gate should have refused it; the plan throws, the export answers `error`, and the boundary logs it — silence, never a crash.
- **A rate, length, or start change mid-play:** the basis changed, the owner cancels the future and re-epochs; the phrase restarts at the stored start. This is the audible cost of not storing a position, and it is the same restart the reload path takes.

## Consequences

**Easier:** a view gets a transport with three tag cells and two command executions; a REPL gets one with `db.command.execute(_, song.play(...))`; the machine never learns the clock, the worker never learns the tempo, and the browser never learns the plan. The basis and the refill give every later stage (mixing, multitrack, tuned samples, sequences) the same two seams: intent on the screen, plans over frames, voices in the host.

**Harder:** the transport is per screen, not per song view — two song morphs on one board share one transport, and the second play replaces the first's song; that is the honest cost of the screen tier, and a per-player record is the named follow-up if a second consumer appears. The restart nonce is state that exists only to make a gesture observable; a transport without a play-again story would not need it. The owner holds three pieces of local state (the epoch, the next window, the registry) that a reload throws away, so "resume" does not exist yet. The playhead adds a paint parameter and a dirty-band record to the compositor, and the phase is only as smooth as the browser's `currentTime` and the rAF cadence.

**Follow-up work:** stage 3's mixer hangs track buses from the master bus and uses the voice id for gain ramps; stage 4 adds per-event channels and a polyphony ceiling to the plan; stage 5 adds loop points and a pitch slot; stage 6 is the scheduled head's first language caller. A per-player record (`song.player`) reopens if a second transport consumer arrives; a boundary-driven completion write reopens with a completion event; continuation across reloads reopens when the machine can learn a stable position without a clock of its own.

**Gates.** `cargo fmt`; `cargo build` native and for `wasm32-unknown-unknown`; `cargo test` (706 passed, 3 ignored); `npx prettier --check "**/*.md"` clean; the wasm rebuilt into `web/`; `node web/smoke-node.cjs` PASS; and `npm run test:e2e` producing **exactly the parent commit's results** (run on both trees in this sandbox with each tree's own wasm): five failing probes and the same messages on both — the inspector/repl probes' missing `field`/`input` section tags, the peer-window canvas-convergence timeout, and the repaint probe's `deltas never reached 2` — with every other probe passing. Goldens: one new board golden; every pre-existing golden byte-identical.

## Doc sync landed with this record

`docs/glossary.mnt`: the six transport attrs, `song.restart`, the six commands (docs, shapes, batch clauses, tests), the two tracked effect heads, `ui.playhead`, `ui.section.playhead`, and the song view's render/handle clauses plus `ui.view.song.marks`. `docs/demo.mnt`: `demo.song.cue`, `demo.board.gallery.song`, the doc and song morphs, and the graphics board's cue-list button. `docs/screenshots/demo.board.gallery.song.png`: the one new golden (every pre-existing golden byte-identical). `src/runtime.rs`: both freshness probes grow (the glossary probe names `song.plan`/`ui.playhead`, the demo probe names `demo.song.cue`). `src/audio.rs`, `src/interp/builtins.rs`, `src/interp/machine.rs`, `src/wire.rs`, `src/web.rs`, `web/worker.js`, `web/client.js`, `web/mentaculus-wasm.js`, `src/render/{scene,mod}.rs`, `src/reconcile.rs`, `src/emit.rs`: the seam and the playhead. `docs/browser.md`: the playback section grown to the transport and the playhead's prop. `docs/stdlib.md`: the Songs block finished with the transport. `docs/DESIGN.md`: the ADR rows and #72 annotated. `docs/WORKPLAN.md`: the landed row. `web/README.md`: the audio bridge's refill half.
