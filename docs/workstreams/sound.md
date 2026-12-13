# Workstream: sound

Charter (seeded from triage in the primary workspace): give the system a **sound** value — an attrs-only entity carrying a headerless sample payload beside queryable format metadata, the structural sibling of `bitmap` — and give it **playback**, which the bitmap analogy cannot carry. A bitmap is a picture the scene repaints forever, so it rides the message log; a sound is an event in time, so playing it is a `use` effect at the host boundary (the `log`/`random`/`uuid.now` tier) and never scene state. Ships the value family and its operations, the play seam (worker effect queue → window audio bridge), a playable default view, and the demo content and review surface they need.

## Problem

There is no way to represent a sound and no way to play one. The glossary has no `sound`, `audio`, or sample vocabulary; nothing in `src/` touches Web Audio; the wire has no audio seam. A user cannot record, store, query, compose, or hear anything.

The `bitmap` precedent (ADR-0075, ADR-0128, the stdlib Bitmaps section) is the right starting shape, because it solves the same problem one medium over: **how a media payload becomes database content**. It answers

- how the value is stored — attrs-only entity, headerless bytes, metadata as queryable attrs, referenced by id (the shared-resource model, not a primitive);
- how it is validated — an authoring gate (`bitmap.of`) plus a format enum whose cases each pin a packing contract, an exact length invariant, and the gate-throws/reader-tolerates asymmetry;
- how it is authored — value-level builtins over the raw `(size, encoding, data)` triple, with packing arithmetic out-of-language (ADR-0075 decision 5's ruling: no integer division exists, so no in-language hand-packing);
- how it reaches the browser — one resource per entity, re-uploaded in place on content change.

Three things do not carry over, and each is load-bearing:

**Time.** A scene is a static description repainted at will; a sound has a duration, a start, and an end. Nothing in the UI layer animates.

**Replay.** The worker replays its **live message log** to every joining window (`sendCatchup` in `web/worker.js` sends `session.messages()`). Anything in the log is re-executed per connection and on reconnect. A `PlaySound` message would therefore fire again for every window that joins — so playback must not be scene state.

**The device.** The machine runs in a SharedWorker; `AudioContext` is window-only. The effect is performed in the worker and the sound is emitted by a window, so the seam crosses the worker/page boundary in the one direction the protocol never travels.

There is also a small first: every existing outward effect **converges** (deltas land in every window, the log is truth everywhere). Sound does not converge — two windows playing the same clip is doubled audio. This is the first exactly-once outward effect, and the owner rule is a decision, not an implementation detail.

## The bitmap parallel (guidance, not gospel)

What transfers, and why:

- **The value.** Attrs-only entity, no `db.shape`, referenced by id; `sound` is the value, the way `bitmap` is the value and `ui.image` stays the display word (ADR-0075's image/bitmap split). Sample formats join as an enum-type schema (`sound.encoding`) whose 0-item cases each carry a `db.doc` pinning the packing contract.
- **The payload.** Headerless bytes as one attr value. Metadata travels as attrs so it is AVET-queryable without decoding bytes ("everything mono at 22 050").
- **The invariant.** An exact length relation between the counts and the payload, checked by the authoring gate, tolerated by the player (a malformed sound plays silence or partial rather than blanking anything).
- **Semantics ride the play, never the value.** Bitmap: theme slots and palettes resolve at paint. Sound: gain, pan, loop, and rate conversion resolve at play — the device rate is the host's business (a 22 050 Hz sound plays at 48 kHz because the host resamples; no vocabulary involved). The screen's volume/mute state is the `ui.screen.theme` analogue.
- **Authoring vocabulary over raw slots.** Value-level predicates taking the format slots, packing arithmetic engine-side, one glossary clause where the language can honestly carry it (`sound.duration` is frames ÷ rate — the `bitmap.line` tier precedent, ADR-0025).
- **One asset store.** Sounds are bytes in the log, not URLs in the network — the same posture as bitmaps and compiled faces.

What does not transfer:

- **`ui.image`'s analogue.** There is no `ui.sound` primitive and there should not be one: a primitive is re-painted per render, and playback is not idempotent. Playing is an effect.
- **The `bitmap.size` pun.** Bitmap packs two counts into one punned attr because a picture's dimensions are read wholesale; sound's counts are independently interesting (query stereo, query long clips) and the pair's ordering would be a false symmetry — bitmap's `[w, h]` nests inner-then-outer (stride is a function of width, rows are height) while audio's natural pair nests outer-then-inner. Separate attrs.
- **Per-sample get/set.** The bitmap pair exists because the pixel editor must never hand-pack. There is no sample editor in this workstream, so the pair waits for one.
- **The editor.** Each bitmap stroke is a small commit; each sample edit would rewrite a whole payload. A sound editor wants stroke granularity or chunking, and neither exists yet.

## Decisions already made at triage (do not relitigate)

- **Separate count attrs, not a punned size pair.** `sound.frames` and `sound.channels` are two ordinary `db.attr()` int attrs (each `db.constraint(db.constraint.one())`), alongside `sound.sample_rate` (int, Hz). No `sound.size`, no `db.shape`. Queryability and un-ambiguous ordering beat structural symmetry.
- **The default view is playable.** The `sound` entity puns its own view (ADR-0093): a render clause drawing the waveform and a format/duration readout, and a `ui.view.handle` clause whose transport strip captures `pointer.down` and calls `sound.play` on the morph's value. Playing changes no state, so the read-only standard-view posture costs nothing here; the bitmap view is read-only only because _editing_ is a data change.
- **Playback is an effect, never scene state.** `sound.play` is a reserved base-handler head (the `log`/`random`/`uuid.now` tier, ADR-0044 decision 3), answered synchronously with `ok()` — effects answer synchronously, so playback is fire-and-forget. No `PlaySound` message, no `Message` variant, no command, nothing appended to `session.messages()`. The consequence is worth stating in the ADR: replay, catch-up, and reconnect stay silent, by construction.
- **No transport, no loop, no completion events.** Sequencing is scheduling (a start delay on the play head) rather than awaiting; a completion notification would need an event kind and an audio clock the language does not have. Stored playback state (a soundtrack that survives navigation, a seek position) breaks "replaying the messages reproduces the display state" and is deferred with named reopen conditions — DESIGN.md question #71 carries the remainder.
- **The playback seam stays out of band.** The effect enqueues in the machine; the worker drains the queue after the batch into an `{type:'audio'}` fan-out (the `deltas` fan-out's sibling), and the window's audio bridge performs it. The sound payload rides the same content-keyed cache the reconciler keeps for bitmaps — upload on change only, re-use on every play — but **out of band**, beside the message log rather than inside it.
- **The scene still cannot mint entities in a render.** The waveform is derived, and a derived image cannot become a `bitmap` entity (a render is a pure read; ADR-0163's rationale). The waveform therefore draws from existing primitives, fed by a builtin that decodes samples into a value the view can lay out. No inline-bitmap spelling unless the ADR finds the primitives read badly.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The value's shape and packing.** The five required attrs and their types; the encoding set and each case's pinned contract — `sound.encoding.pcm8u()` (one unsigned byte per sample, **silence 0x80**, the classic Mac/Sound Designer format) and `sound.encoding.pcm16le()` (signed little-endian, silence 0x0000 — the first place endianness exists in the system, since rgba8's "no endianness question ever arises" does not survive); whether any other case debuts. The interleave contract (frame-major, channel-minor — the `rgba8` per-pixel byte sequence one level up), the length invariant (exactly frames × channels × bytes-per-sample), the legal channel counts, and the gate/reader asymmetry.
- **The vocabulary and its tier.** Which members land and as what: `sound.of` (the authoring gate — six slots is the widest predicate in the family, which ADR-0116's arity-pressure finding should be weighed against), `sound.silence` (the `bitmap.fill` sibling — and it must respect encoding silence, not zero bytes), `sound.slice` / `sound.concat` / `sound.mix` / `sound.gain` (the drawing vocabulary's analogues, packing arithmetic engine-side), `sound.duration` (a glossary clause — frames ÷ rate is expressible), and the waveform read (`sound.envelope` returning per-column min/max pairs in sample units, versus a `sound.waveform` returning packed bitmap data, versus an inline-bitmap spelling on `ui.image`). Record what does not land: `sound.get`/`sound.set`, resampling, synthesis, and codecs (`sound.wav.decode` is a future codec family over bytes — the PNG ruling).
- **The play head.** `sound.play`'s spelling, arities, and whether the start delay debuts now; the reserved-head discipline; the gain argument's shape and defaults; what the effect answers; how a cancelled task's pending play behaves under ADR-0011 decision 2; and how `provide` shadows it for deterministic tests (the play trace is the test surface, since audio has no pixels).
- **The seam's mechanics.** The host import (`ment_host_…`) and its two instantiation sites (`web/worker.js` supplies the enqueueing one, `web/client.js` the window's — `web/mentaculus-wasm.js`'s import list is fixed, so a new name touches both); the queue's drain point relative to the batch and to `broadcast`; the audio fan-out's message shape; the payload cache's keying and change detection; the exactly-once owner across windows and its handoff on close; autoplay policy (the context resumes on the delivered gesture and pre-gesture plays are dropped or held); what happens with no window attached (the worker outlives its pages); and the failure mode for an out-of-range rate or an unplayable encoding.
- **Volume and mute.** `ui.screen.volume` and `ui.screen.muted` as screen-singleton state with typed commands (`ui.screen.set_theme`'s shape), resolved at play time so muting silences everything without rewriting any entity; whether both land now or mute alone; and the fact that per-window device volume differs anyway while the stored preference stays convergent.
- **The view's contract.** The pun's stamps and `db.doc` story; the waveform geometry (column count, vertical range, baseline, the clip-boundary rules); the transport strip's affordance, capture set, and tagged-click handling (a view that wants the press must capture `pointer.down`, or the board plane's pan takes it — the demo's pinned authoring rule); whether the strip paints a pressed state or stays static; the degrade to the empty card; and whether any view param debuts (lean: none).
- **The demo and its budget.** Which sounds seed the demo, at what rate and length, and whether their bytes are literals in `docs/demo.mnt` (the `demo.icon` precedent — pcm8u at a low rate keeps a useful blip under a couple of kilobytes of hex) or generated by a demo-level clause (a square wave folds from counters, but `bytes` has no in-language byte constructor, so a generator composes `concat` per sample — decide). The board that carries the sounds, the reach entries, and the golden: the screenshot suite pins the waveform strip and cannot pin the audio, so the review surface is a board golden plus a played-by-hand check, and the play trace is the automated claim.

## Slices

1. **ADR + the value.** ADR-0173: the schema, the encoding cases and their packing contracts, the invariant, the vocabulary and its tiers, the deferred list. Glossary entries for `sound` and its attrs/cases/predicates with `test()` attrs pinning the packing on small exact cases (round-trips, silence values, a stride-crossing stereo case, length violations throwing). `docs/stdlib.md`'s Sounds section replaces the triage stub.
2. **ADR + the play seam.** ADR-0174: the effect head, the reserved-head base handler, the worker queue and drain, the out-of-band audio fan-out, the payload cache, the owner and autoplay policy, volume/mute, and the deferral record for transport/loop. Land the builtin/effect wiring, the host import and both instantiation sites, the worker fan-out, and the window's audio bridge; tests provide a capturing handler and assert the trace (including a cancelled task playing nothing, ADR-0011 decision 2).
3. **ADR + the playable view and the demo.** ADR-0175: the pun, the waveform geometry, the transport strip, the capture/handle contract, the degrade, the demo sounds and board, the golden. Land the view with its registry stamp and test attr, the seeded sounds with pinned ids, the board and its reach entries, and one new golden; every pre-existing golden stays byte-identical.
4. **Docs + landing.** `docs/stdlib.md`'s Sounds section in full; `docs/browser.md` gains the playback seam (the effect-not-message ruling, the owner, the gates) and the standard-view bullet; `docs/DESIGN.md` gains the three ADR index rows and resolves or annotates #71; `docs/WORKPLAN.md` gets the landed row; `web/README.md` gains the audio bridge in its layout description. Glossary cross-references and prettier over the lot.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`. The web smoke path (`node web/smoke-node.cjs`) and `npm run test:e2e` are expected, since the seam changes the worker, the window, and the wasm import list. Goldens: only the new board's golden may appear; every existing golden must stay byte-identical (the waveform draws in view code from landed primitives — if the harness's audio-less render path changes any existing paint, stop and record why before re-blessing).

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the three ADR index rows, the #71 row's status, and the stdlib/browser summary entries the new vocabulary earns.
- `docs/stdlib.md` — the Sounds section (Core Concepts), its invariants (packing, silence, gate/reader asymmetry, semantics-ride-the-play), and the #71 Open Questions bullet's status.
- `docs/browser.md` — the playback seam subsection, the standard-views list entry, and the #71 Open Questions bullet's status.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/glossary.mnt`, `docs/demo.mnt`, `docs/screenshots/<new board>.png` — the entries, the seeded sounds and board, the one new golden.
- `src/interp/builtins.rs` (and the effect/dispatch table), `src/ids.rs` (the host import), `src/web.rs` (the queue drain export), `src/render/` only if the waveform needs a compositor change (the lean: it does not), `web/mentaculus-wasm.js`, `web/worker.js`, `web/client.js`, `web/README.md`.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/sound.md` itself is this charter.

Status: seeded 2026-12-13, awaiting the workstream sandbox.
