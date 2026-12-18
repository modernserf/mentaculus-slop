# #17407c76748d — Sequenced sound playback: mixing, multitrack, tuned samples, arrangement

- **Kind**: decided, unbuilt (staged)
- **Status**: open
- **Origin**: `docs/stdlib.md`, `docs/browser.md`; ADR-0183, ADR-0184, ADR-0185
- **Depends on**: #697d0e12f381 (stage 1); the transport spine is landed
- **Blocks**: a live sequencer

## Task

The cue-form `song` and its transport (stage 2) are landed: integer frames at `song.rate`, one list of `song.event(sound, at, gain)` values, a pure `song.plan`, machine-minted voices, the out-of-band refill, and a browser-painted playhead. What remains of the six-stage path:

- **Stage 1 — Language timers.** `now`, `wait`, and the time model (#697d0e12f381): a monotonic instant, a duration value, the `uuid.now` relationship. The risky piece is the parked-then-resumed task and what basis a resumed task reads.
- **Stage 3 — Routing and mixing.** A mixer as data (master plus tracks with gain/mute/solo) projected into nodes by a delta reconciler with stable, never-reused node ids, so a gain change is a ramp, never a rebuild.
- **Stage 4 — Multitrack playback.** Per-event channels, a polyphony ceiling with a stealing rule, and mute/solo as graph parameters so they never reschedule.
- **Stage 5 — Tuned sample playback.** Loop points on the sound (an instrument sustains), a pitch/note slot (the float family needs `pow`/`exp`, which it lacks), `ui.event.key_up`, and a polyphonic clickable/typeable keyboard.
- **Stage 6 — Note and control sequences.** Note spans and control lanes over time, a piano-roll editor on the landed move/resize gestures, a groovebox playing a looped pattern, then multi-pattern **arrangement**.

A display-loop **wake** is a render trigger, not this item's language timer: wakes re-invoke views for display content and stamp nothing (ADR-0231), while stage 1's `wait`/alarm work is code that acts on time and remains here.

The spine every stage inherits: musical time is integer frame counts at a declared rate (never stored floats); the scheduler is a pure plan function of (song, window, epoch); voices are machine-minted ids; the browser holds declared ephemeral phases (the playhead and the step phase, like the caret's blink) whose phase is time and never authoritative; the log stays proportional to intent, with no ticks; and the nouns — sound, event, pattern, track, instrument, song — are pinned once.
