# ADR-0183: The playback spine — the song's frame clock, the plan boundary, machine-minted voices, the refill request, and the playhead's declared phase

- **Status**: Accepted
- **Date**: 2026-12-14

## Context

The play seam ([ADR-0174](0174-the-play-seam.md)) landed shaped for **one sound, now, once**: `sound.play` queues `{sound, gain}`, the boundary drains the queue into a `wire::AudioBatch`, the worker fans it out of band to the exactly-once audio owner, and the window starts one node at whatever "now" it received. Everything the sequencer needs is missing, and each gap is structural rather than a missing feature:

- **Nothing schedules.** A play has no start time, so a lookahead window cannot exist; every voice starts at arrival.
- **Nothing has identity.** `AudioPlay` carries a content key, not a voice. There is no handle to stop, seek, or reconcile, so `stop`/`seek`/`note_off` have nothing to name.
- **Nothing knows a timeline.** A sound is one clip; no value says "these sounds, at these offsets, over this loop", so nothing can be planned, previewed, or asserted. Audio has no goldens — there is no pixel to compare — so the scheduler must be **assertable as data** or it is untestable.

The forces that shape every decision here:

- **The log is replayed.** The worker replays its live message log to every joining window (`sendCatchup`), so anything in the log re-executes per connection and on reconnect. A refill in the log would re-plan on every catch-up; the request must be as out of band as the play it answers.
- **The machine has no clock.** The audio clock lives in the window (`AudioContext.currentTime`). The machine cannot know "now", so it cannot derive a position, and it must be told every time-basis it uses.
- **The position is derived.** The durable split [ADR-0174](0174-the-play-seam.md) recorded and DESIGN.md #71/#72 adopted: the machine may store playback **intent** (what, from when, at what rate, looping) and never playback **position**. A stored playhead would break "replaying the messages reproduces the display state" — the log would have to carry ticks.
- **Only the owner knows its horizon.** Whether the scheduler has enough scheduled audio, and how much is enough, is a property of the window's device and its event loop. A machine-side timer would be a second, worse clock.
- **Music must survive navigation.** A `ui.view.handle` clause runs only while its section is presented (ADR-0054), so a view handler cannot be the scheduler: switching boards would stop the music. The scheduler has to be reachable without a presentation.
- **The nouns must be frozen once.** Multitrack and arrangement will arrive, and `song`/`pattern`/`track`/`instrument`/`event` will be used by code that has not been written. The vocabulary has to be pinned before the first of them disagrees.

This record is the spine those stages inherit; DESIGN.md #72's six-stage plan depends on it. Its sibling records are [ADR-0184](0184-the-song-value.md) (the `song` value and `plan`'s exact data) and [ADR-0185](0185-the-transport-and-the-seam.md) (the transport record, its commands, and the seam's implementation).

## Decision

**A pure plan over integer frames, machine-minted voices on the wire, an out-of-band refill request answered by the boundary, and a browser-painted playhead admitted as a declared ephemeral phase.**

### 1. The nouns are frozen: sound, event, song, voice

- **sound** — a sample payload with format metadata: the attrs-only entity of [ADR-0173](0173-sound-values.md). A sound is the _material_; it has no time of its own.
- **event** — one sound placed on a timeline: a sound, an integer frame offset, and a gain. An event is _data_; it is not stored as its own entity in this stage (the deck's list-value precedent, [ADR-0155](0155-the-slideshow-record.md), whose per-element migration is named and deferred).
- **song** — a timeline: a declared rate, a length, and an ordered list of events. A song is the _document_.
- **voice** — one playing instance of a sound, minted by the machine: an identity, not a value stored on a sound or a song.

`pattern`, `track`, and `instrument` are **not** in this stage's vocabulary and are not reserved words for later use by accident: they arrive with their stages (#72 (3)–(6)), and stage 5 alone decides whether a tuned instrument's root pitch is a sound facet or an instrument entity. The four nouns above are the ones this stage's code can use, and no name in this stage redefines them.

### 2. Musical time is integer frames at the song's declared rate, and so is the wire clock

A song declares `song.rate` (frames per second — the timeline's own clock) and `song.frames` (its length in frames). Event offsets, window bounds, and the epoch are **integers on that frame axis**; no stored or transmitted float is musical time. The browser converts frames to `AudioContext` seconds by dividing by the rate, exactly where it already resamples a sound's stored rate to the device — the device's clock is the device's business.

The transport's coordinate is the **raw timeline frame**: 0 is the song's first frame and the axis increases without bound across repetitions. A window is the half-open raw range `[from, to)`. The owner's **epoch** is the owner-clock frame at which raw frame 0 sounds — an integer, because musical time is integer frames; the plan's absolute time is `at = epoch + raw`, an owner-clock frame, and the browser schedules the voice at `at / rate` seconds. The epoch is browser-local, rebuilt on every start, and never stored (decision 11).

Repetition needs no separate coordinate: a window past `song.frames` is planned against the repeating axis, and the plays' `at` values stay in raw-timeline order, so a wrap inside a window is just an event whose absolute time is past the loop point. The wrap's exact edge arithmetic is [ADR-0184](0184-the-song-value.md)'s.

### 3. `song.plan` is a pure DB-resident clause the boundary invokes, not a view handler

The scheduler is `song.plan(out, song, from, to, epoch)` — the five slots triage fixed. It binds the plays for window `[from, to)` with absolute times `at = epoch + raw`, and it is **pure**: it reads the song entity's attrs and its arguments and nothing else — no other entity, no clock, no effect — and mints nothing, writes nothing, sends nothing. Because it is pure and voice-free, its output is exact data — the only automated claim audio can carry — and it can be dumped by a `test()` attr and diffed like any value.

The boundary reaches it by the **ordinary dispatch path**: the export applies the song's stored `predicate()` clause through `apply` (the `ui.view.render` invocation's mechanism, `runtime::apply_first`; the `test.screenshot` manifest carriers' precedent for native code reaching a stored clause), not by a reserved head and not by a `ui.view.handle` clause. It is explicitly **not** a view handler: a view handler only runs while its section is presented (ADR-0054), and music must survive navigation. Being a DB-resident clause also means the musical semantics are reviewable, testable, and rewritable as database code — the reason the whole seam exists in language rather than in the host.

The plan's output shape is [ADR-0184](0184-the-song-value.md)'s; this record fixes only that it is ground data naming a sound reference, an absolute frame `at`, and a gain, with no voices and no effects in it.

### 4. Voices are machine-minted ids, and the plan never mints one

A voice is a **0-item box holding a fresh UUIDv7** — the `uuid.now` binding shape, from the machine's one identity source (the same v7 source transaction ids use). Voices are **never reused** (the reconciler's section-id discipline, ADR-0010): a stop, a seek, or a gain change must address the same thing the machine believes it started, and a voice id that reappeared would retarget a live node.

The plan does not mint (it is pure), so the boundary mints one voice per play **as it translates the plan into scheduled-play records**. The reserved `sound.schedule` base handler uses the same mint function, so a language-made play and a refill-made play share one identity discipline and one counter. Keeping the mint out of the plan is what keeps plan dumps deterministic: the exact data is a function of the song, the window, and the epoch, never of when it ran.

### 5. The scheduled-play record: `voice` and `at` join `AudioPlay`

`wire::AudioPlay` gains two **optional** fields:

- `voice` — the minted id, a UUID in canonical string form (the wire's existing uuid spelling for ids is opaque; a string key is what the owner's registry and the stop message need);
- `at` — an **absolute owner-clock frame** (integer), the time the node must start.

An untracked `sound.play` leaves both absent and plays at arrival, so the one-shot path and its tests are unchanged; a scheduled play always carries both. A rebuilt `AudioPlay` is the same record with a voice and an absolute start, not a second type.

The payload rule is unchanged from [ADR-0174](0174-the-play-seam.md) decision 5 as amended: the content-key **acknowledgement memo** (`audio.have` after a decode, `audio.forget` healing a missing payload) decides whether bytes ride a play. The owner decodes a whole window before scheduling its first play; a key the window cannot decode costs that event, never the window. A refill is worth a round trip where a single blip is not, and that round trip is the request itself — the answer carries what the memo says the owner lacks.

### 6. The refill request is out of band, and it is not a delivered event

The audio owner posts `{type:'refill', from, to, epoch}` on its port; the worker calls a new wasm export `ment_audio_refill(sptr, json)`. The export reads the transport's stored intent, applies `song.plan` for the window, mints voices, and enqueues the scheduled plays; it then ends through the existing `ment_host_audio` drain, so the answer is an ordinary targeted `{type:'audio'}` message to the owner and there is **one path from machine to window**. The export returns a small status JSON (playing, at end, idle) for the worker's log; it is not a state channel.

Rejected: an ordinary delivered `ui.event` kind. It would need a presented section (so music would stop on navigation), and it would ride the message log, which the worker replays to every joining window — a delivered refill would re-plan per connection and re-run on reconnect, exactly the replay failure the play seam was built to avoid. The refill is a protocol request, not a gesture, and it belongs on the seam's own channel for the same reason plays do.

The request names **no player**: the machine's one stored transport is read from the store at request time, so a presented section, a client-side target, and a player id are all unnecessary. (The record's tier and whether a player slot ever joins are [ADR-0185](0185-the-transport-and-the-seam.md)'s.) An owner that is not the audio owner is ignored by the worker: a non-owner cannot drive the mix.

### 7. The transport basis rides the audio batch, deduplicated like the mix

The `{type:'audio'}` batch gains a `transport` field — `{playing, rate, frames, start, looping, run}` — shipped whenever it moved since the previous batch (the `audio_mix_sent` dedupe's sibling, `Machine::audio_transport_sent`) and re-sent in full when an owner is elected (the payload memo's reset sibling). The owner learns the rate, the stored start frame, the song's length, the loop rule, and the gain from the batch; it never derives them from a plan response and never needs a second protocol. A new owner gets the basis with its first election, which is what makes a reload or a handoff correct without a play command.

The basis is **intent**: a play, a seek, a stop, a loop toggle, a song change, or a rate change re-ships it. An edit to the song's events alone does not change the basis, so it lands at the next window — the plan reads the store at request time, and a window is planned against the basis at the moment it was asked for.

### 8. The loop rule is resolved before the plan, so the plan needs no loop slot

The window is planned against the raw axis; whether the axis repeats is the **transport's** rule, not the song's. The export enforces it where it builds the window: a non-looping transport's window is clamped at `start + frames`, so the plan never sees raw frames past the phrase and no wrap occurs; a looping transport's window runs past the boundary and repetition maps it. That is why the triage signature stays at five slots — the plan needs no loop parameter, and its contract stays "what sounds in this raw window".

The gain resolves the same way. The transport's stored gain is a player multiplier the boundary applies to each planned event's gain as it builds the scheduled play, so the plan stays a pure song function and per-event gains stay song data.

### 9. The owner owns the lookahead; the machine owns only a clamp

Only the owner knows when its horizon runs low, so the refill cadence and the lookahead are **browser-local constants** in `web/client.js` (a short timer while running; a lookahead of a fraction of a second; the exact numbers are the implementation's and tunable without a protocol change). The timer is not a language clock and not a log message: it produces nothing until a refill is actually needed, and no tick ever reaches the machine or the scene.

The machine clamps the requested window to a bounded maximum number of frames (a few seconds at the song's rate) so a bad or hostile request cannot make the plan or the batch explode; the clamp is a machine constant. The lookahead is the owner's judgment; the bound is the machine's safety.

### 10. The owner's node registry; stop and seek cancel voices that have not started

The owner keys a registry by voice: `{src, gain, at, key}`, where `src` is the started `AudioBufferSourceNode` and `gain` its own `GainNode` under the master bus. A scheduled voice is started with `src.start(at)`; a **stop or seek calls `src.stop()` on every future voice** — Web Audio permits stopping a source before its start time, so a scheduled voice simply never sounds — and an entry releases on `onended`. That is the registry's first real job: cancelling the future is the difference between "stop" and "stop after the next cue".

The master bus stays the root ([ADR-0174](0174-the-play-seam.md)'s amendment); per-voice gains are this stage's only added nodes. Because a voice id is stable and never reused, a gain change is a ramp on the existing node rather than a rebuild — the discipline the mixer's track buses (stage 3) will lean on. A transport stop clears the stored intent and the basis says `playing: false`; the owner cancels its future voices from that alone, so the machine never has to name them.

### 11. The epoch is browser-local, and an attaching owner restarts the phrase

The epoch is rebuilt on every start, election, play, and seek:

```
epoch = floor(ctx.currentTime * rate) - start
```

— the owner-clock frame at which raw frame 0 sounds, given the stored start frame. An owner that attaches (a reload, a new tab, a handoff) **starts the phrase at the stored start frame**; it does not resume mid-bar. The record stores intent and no position, and an audio clock does not survive its page, so a restart is the only honest v1: a stored position would have to be written by the boundary on some timer, and that is the tick the whole design refuses. Continuation across reloads is deferred, not forgotten (#72).

A handoff (the old owner's `bye`, a failed post) clears the payload memo and re-sends the basis; the new owner re-establishes its own epoch and re-plans from the stored start, so the audible consequence is the same restart. A **suspended** context freezes its clock: the epoch stays valid, the owner stops refilling, and playback resumes at the same phase when the clock does.

### 12. The playhead is a declared ephemeral phase, and the reproducible-cache invariant is amended in words

The scene declares the mapping — origin frame, rate, width — as a section prop; the browser computes the phase from the transport basis, its own audio clock, and its own layout, paints a 1-logical-pixel bar in the foreground, and never writes it back. No read depends on the phase; the next render may reset it; a paused transport paints a static head at the resolved position.

The amendment to [browser.md](../browser.md)'s display-protocol invariant: the browser's state is a reproducible cache of the message log **for everything the scene describes and every read can observe**, plus the scene's **declared ephemeral phases** — time-valued annotations the scene declares by prop, whose phase the browser alone computes and whose phase is never authoritative. Replaying the messages reproduces the same scene at the same instant; a phase is time, not state, and it can never be read back, routed on, or hit-tested. The caret's blink is the precedent and stays the first member; the playhead is the second. Goldens pin the head's static position and never a phase, because a phase is browser-painted and never in the scene.

The prop's exact spelling and slots, the painted posture, and the clip rule are [ADR-0185](0185-the-transport-and-the-seam.md)'s.

### 13. Reserved heads: `sound.schedule` and `sound.stop` join `sound.play`'s tier

`sound.schedule(out, snd, at)` and `sound.schedule(out, snd, at, gain)` are reserved base-handler effects beside `sound.play` — arity is part of the send shape, the `random`/`random.in_range` precedent. Output-first (ADR-0006): `out` binds the fresh voice (the `uuid.now` shape), the call sends through the receiver chain, the native root handler mints the voice and enqueues the scheduled play, and a `provide` shadows it for deterministic tests. `sound.stop(voice)` enqueues a stop; the batch gains a `stops` list of voices, and the owner cancels exactly those nodes. All three heads are reserved so no user clause can split-brain an effect.

In v1 the refill export is the scheduled play's producer — it mints through the same `Machine` mint and pushes into the same queue the base handler would — so the head's reserved entry, its base handler, and the export cannot mint or enqueue differently. The head's first **language** callers arrive with the note-sequence stage, when in-language code holds an epoch to schedule against. Until then its test surface is the play trace, like `sound.play`'s — and its existence is what gives the seam a language-visible face instead of a private host convention.

## Consequences

**Easier:** the musical semantics are a pure function of (song, window, epoch) and therefore dump exactly — a `test.eq` on a plan is the first real assertion audio has ever had. The boundary has one job (ask, translate, enqueue) and no musical knowledge; the host has one job (schedule, cancel) and no scheduling policy. The worker still has no clock and no tempo, and a joining window still learns what it needs from one basis message. A stop, a seek, and a gain change all address a stable voice, so the mixer and multitrack stages have the identity they need. Adding a stage means adding facets to the song value, not re-architecting the seam.

**Harder:** a reload or a handoff restarts the phrase rather than resuming — audible and accepted, with continuation deferred (#72). The browser now owns two clock-driven loops (the caret's blink and the refill timer) and one more piece of time-valued state (the playhead phase), so its local-state inventory grows even though none of it is authoritative. The wire grows a second optional pair (`voice`, `at`) and the batch a `transport` and a `stops` field, and both must stay in the pinned `wire.rs` tests. The plan's exactness is a property of its purity, so any future need to mint, read a clock, or consult the transport inside `plan` is an ADR, not an edit.

**Follow-up work:** [ADR-0184](0184-the-song-value.md) fixes the song's schema, `song.of`'s gate, `plan`'s exact output and wrap edge arithmetic, and the list helpers; [ADR-0185](0185-the-transport-and-the-seam.md) fixes the record's attrs and tier, its commands, the tracked heads' base handlers, the registry and refill loop, the playhead prop, and the demo/golden. Stage 3 (mixing) hangs track buses from the master bus and uses the never-reused voice id for ramps; stage 4 (multitrack) adds per-event channels and a polyphony ceiling to the plan; stage 5 (tuned samples) adds loop points and a pitch slot; stage 6 (note sequences) is the scheduled head's first language caller. DESIGN.md #72 carries the staged path.

## Doc sync landed with this record

`docs/browser.md`: the Playback section's "no transport, no loop" bullet replaced by the refill seam's paragraph (the scheduled-play record, the plan boundary, the request's transport, the basis, the registry, the epoch/restart rule, the lookahead split), and the display-protocol invariant amended to admit declared ephemeral phases, with the caret note and the browser-local-state list updated to name the playhead. `docs/DESIGN.md`: the ADR-0183 index row. The value, the record, the commands, the compiler's half, and the demo are later slices' sync lists.
