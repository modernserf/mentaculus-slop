# ADR-0184: The `song` value — the cue list, `song.of`'s gate, `song.plan` and its wrap, and the list helpers

- **Status**: Accepted
- **Date**: 2026-12-14

## Context

[ADR-0183](0183-the-playback-spine.md) fixed the spine: musical time is integer frames at the song's declared rate, the scheduler is a pure DB-resident clause the boundary applies, voices are machine-minted, and the playhead is a declared ephemeral phase. It deliberately left the value's exact shape, the gate, and the scheduler's exact data to this record.

The forces on this slice are narrower and sharper than the seam's:

- **Audio has no goldens.** A play is a host effect, not a pixel, so the only automated claim the whole medium can carry is the **plan as data**. The plan's output must be exact, ordered, and a function of its arguments alone — which means the plan must be pure and voice-free, and the value must be a shape a `test()` can spell.
- **The cue list is not a new noun.** It is the `song` value's first form (#72's spine): a rate, a length, and an ordered list of events. Stages 5–7 accrete facets onto exactly this value; none of them renames it.
- **The list is the write unit.** The deck's precedent ([ADR-0155](0155-the-slideshow-record.md)): one ordered list value, the whole-list write the undo and merge unit, per-element entities a named migration. A cue has no identity in this stage, and inventing one now would put the migration before its consumer (a note span, a per-event channel).
- **Arity pressure.** The sound family's gate is six slots (ADR-0116's finding), and the cue list would be eight if every slot were threaded. An event is the grouping that avoids it: three slots is a value, not a facet set.
- **Expression, not engine.** The scheduler and the list helpers are entirely expressible in the language. Only the gate must read a _referenced entity_ (each cue's sound) through the engine's own reader. The tier discipline ([ADR-0025](0025-db-resident-clauses.md)) says so with one exception, and this record names it.

## Decision

**A three-attribute cue-form value with a boxed event, a native authoring gate, a pure in-language scheduler whose output is `song.plan.play(sound, at, gain)` boxes over the raw timeline, and four list helpers that keep the offset order.**

### 1. The value: `song.rate`, `song.frames`, `song.events`, and the `song.event` box

A song is an attrs-only entity like [sound](0173-sound-values.md) — no `db.shape` on the document, referenced by id — carrying three required attrs:

- `song.rate` — `int()`, cardinality one: frames per second, the timeline's own clock.
- `song.frames` — `int()`, cardinality one: the length in frames, and the loop length.
- `song.events` — `list.of(song.event())`, cardinality one: the ordered cue list.

`song.event(sound, at, gain)` is a **box value** with `db.shape([sound(), int(), float()])`: an entity reference to a sound, an integer offset, and a gain. The gain is **required, not defaulted** — a box literal cannot carry a default, and a default would have to live at every constructor; the helpers take a built event. The event's offset is in `[0, frames)`; an event at exactly the length is offset zero of the next repetition, so the gate rejects it rather than letting one cue double-fire at the seam.

The value holds **no transport state and no voice**. Whether the song is playing, from which frame, whether it repeats, and at what gain are the transport's stored intent ([ADR-0185](0185-the-transport-and-the-seam.md)); the position is derived; a voice is a playing instance the machine mints. The three required attrs are the whole document in this stage, and `pattern`, `track`, and `instrument` are not spelled at all (ADR-0183 decision 1).

The per-event entity migration is **named and deferred with the deck's**: it fires when a consumer needs cue identity — a note span (stage 6) or a per-event channel (stage 4) — not before.

### 2. `song.of` is a native gate, and it rejects rather than sorts

`song.of(out, rate, frames, events)` unifies `out` with `events` iff:

- `rate` and `frames` are positive ints;
- `events` is a list whose every item is a `song.event(snd, at, gain)`;
- `snd` is a **sound** — validated through the full sound reader (the format attrs and the payload length invariant), so a cue cannot name an entity that is not a sound;
- `at` is an int in `[0, frames)`;
- `gain` is a finite, non-negative number;
- the offsets are in **non-decreasing** order.

A non-matching `out` fails the predicate, so `_` in the out slot reads as a pure check — the write site's shape check before asserting `song.events`. Every domain violation throws `db.error.type_mismatch`, naming the side; a referenced entity that is not a sound throws `type_mismatch("sound", …)` where the reader would have failed. The gate is **native** (the sound gate's tier, beside `sound.of`) for one reason the language cannot do honestly: it must call the engine's sound reader over a referenced entity and keep the family's familiar throw wording. Everything else in the song vocabulary is a DB-resident clause.

The gate **rejects an out-of-order list rather than sorting it**. A cue list is a timeline; sorting silently would make a write's undo unit disagree with the text the author typed, and would hide the one mistake the helpers exist to prevent. The helpers preserve the order by construction, so an ordered list is the normal outcome and a rejected one is a real error.

The gate covers exactly the three required facets, the sound gate's discipline: a facet that joins later (a pitch slot) carries its own checked helper, never a wider gate.

### 3. `song.plan` is a pure clause over the raw timeline

`song.plan(out, song, from, to, epoch)` binds `out` to the plays sounding in the raw frame window `[from, to)` — a list of `song.plan.play(sound, at, gain)` boxes, in non-decreasing `at` order.

**The coordinate is the raw timeline frame.** Frame 0 is the song's first frame and the axis runs on past `song.frames` across repetitions. A cue at offset `at` sounds at every raw frame `k × frames + at` (k ≥ 0), and the plan's output time is **absolute**: `at_out = epoch + k × frames + at`, an owner-clock frame the browser divides by the rate. That single choice makes the loop wrap structureless: a window crossing the loop point emits the wrapped cue as an ordinary later play at its raw absolute time, so **the wrap needs no report**, the output stays sorted, and the host has nothing to un-wrap.

The plan reads the song's three attrs (the argument's own contents), performs no writes and no sends, mints nothing, and consults no clock — the epoch is handed to it. Because it is pure and voice-free, its output is exact data, which is the one automated claim this medium can carry; the boundary mints the voice per box and stamps it onto the scheduled-play record ([ADR-0183](0183-the-playback-spine.md) decisions 4–5).

**Absence fails; malformed throws.** An entity that is not a song (a required attr missing) yields zero solutions — the empty answer the boundary turns into silence. A song carrying a non-positive rate or length throws, the reader's half of the gate/reader split: the gate should never have let it be written.

The plan is a `predicate()` clause reached by ordinary dispatch, never a `ui.view.handle` clause — music must survive navigation (ADR-0183 decision 3).

**The walk.** The raw window can touch at most two repetitions once the boundary clamps it (below), so the plan is: `k0 = floor(from / frames)`, `k1 = floor((to - 1) / frames)`, and for each `k` in `[k0, k1]` emit the cues whose offset lies in the repetition's slice of the window, with `shift = epoch + k × frames`. The integer division rides `float.floor` (the language has no integer division and does not need it: the raw index is one multiplication away), and the loop is over repetition indices, never over frames, so the plan is O(cues) per request and does not grow with playback time. The empty window (`from >= to`) binds `[]` — an answer, not a failure.

**The clamp is the caller's, not the plan's.** A non-looping transport is a window that stops at the phrase's end; the boundary builds it. The boundary also clamps any window to **at most one song length** (and never more than a few seconds at the song's rate, ADR-0183 decision 9), which is what bounds the walk to two blocks and keeps a short song from making a long lookahead expensive. Neither rule appears in the plan, whose contract stays "what sounds in this raw window".

### 4. The list helpers keep the order so an editor never hand-writes it

Four pure list→list clauses, the deck's shared-expansion posture (`put_slide`/`take_slide`/`shift_slide`, [ADR-0155](0155-the-slideshow-record.md) decision 3) one medium over:

- `song.add(out, events, ev)` — insert a cue **before the first cue with a strictly greater offset**, so equal-offset cues keep their order and the new cue lands after them.
- `song.remove(out, events, i)` — remove the cue at 0-based index `i`; out of range fails (the `list.at` discipline). Indexed rather than offset-keyed because offsets repeat (a chord is several cues at one frame) and a row UI already knows which row the gesture hit.
- `song.move(out, events, i, at)` — retime the cue at index `i` to offset `at`, keeping its sound and gain and re-inserting it in order. This is the musical move (a piano-roll drag in stage 6 is this predicate) and it preserves the non-decreasing invariant by construction, so a moved list is always gate-ready.
- `song.at(out, events, at)` — bind `out` to the **list** of cues at that offset (the chord list, `[]` when the frame is silent). **Total by design**: silence at a frame is an answer, and a reader asking "what sounds here" should not have to branch on failure.

The helpers use `list.cons`/`list.first`/`list.rest`/`list.at`/`list.member`, so no engine vocabulary is added for them. Their tests pin insertion order, removal by index, retiming with a re-sort, and the silent-frame answer.

### 5. The noun stays frozen, and the tests are the golden

`song`, `song.event`, `song.plan.play`, and the four helpers are the whole vocabulary. `event` is a **value** and stays one: no `event` schema, no per-event entity, no `event.of`. A `voice` never appears in a song. `pattern`, `track`, and `instrument` remain unspelled.

The automated claims are the glossary `test()` attrs: a window inside the song, a window spanning the loop wrap (the wrapped cue at its raw absolute time), an empty window, a seek offset with a nonzero epoch (absolute times shift together), and a mid-flight edit (a set-replace between two plans, the second plan seeing the new list). The gate's tests pin every throw side and the pure-check reading; the helpers' tests pin the order arithmetic.

## Consequences

**Easier:** the scheduler is ordinary database code with an exact, diffable output — the first real assertion the sound medium has ever had. The value is small enough to read at a glance and to write in a test literal (`[song.event(snd, 10, 1.0)]`). The boundary needs no musical knowledge: it asks a window, gets plays with absolute times, and mints voices. Stage 5 adds a pitch slot to `song.event`; stage 6 adds span variants beside it; neither renames the value.

**Harder:** an out-of-order list is a hard error, so a hand-built list must be built in order (the helpers and the gate's message are the answer). The plan's purity is now a load-bearing property: any future need to read a clock, the transport, or an effect inside `plan` is an ADR, because it would silently make the exact output inexact. The gate re-validates each referenced sound's payload invariant, so authoring a song over a large sound costs one length check per cue — acceptable at authoring time, and the boundary's play resolution (not the gate) is the hot path.

**Follow-up work:** [ADR-0185](0185-the-transport-and-the-seam.md) builds the transport on this value — the record, the commands, the tracked heads, the refill export, the node registry, the playhead, and the demo song. Stage 4 adds a per-event channel, which is the `song.event` shape's first widening; stage 5 adds a pitch slot; stage 6 is the first plan-with-control-lanes. The per-event entity migration reopens with `song.at`'s first consumer that needs cue identity rather than a value.

## Doc sync landed with this record

`docs/glossary.mnt`: the Songs block (sixteen entries) with `db.doc`s and the `test()` attrs described above, beside the Sounds block. `src/interp/builtins.rs`: `song_of`, the family note, and its `HEAD_NAMES` entry; `src/interp/machine.rs`: the dispatch arm. `src/doc_tests.rs`: the entry count (646 → 662). `docs/DESIGN.md`: the ADR-0184 index row. `docs/stdlib.md`: the Songs block. ADR-0183 needed no amendment — the clamp this record sharpens ("at most one song length") is the "bounded maximum" its decision 9 already stated.
