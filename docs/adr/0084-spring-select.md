# ADR-0084: The spring-loaded select

- **Status**: Accepted
- **Date**: 2026-12-06

## Context

Select mode is modal state: the screen's `ui.screen.mode` attr (ADR-0070) says which contract the presentation runs under, and the palette's toggle row moves between the modes. The modal round trip costs two palette visits per editing burst — reach the palette, arm select, do the gesture, reach the palette, return to browse — and the cost repeats for every burst.

ADR-0083 parked the deeper alternative as an open question: a one-button escape (a chord- or right-click-select, the ADR-0076 shell-chord precedent) that would **delete the masking modes entirely** and leave the inspector ladder as the whole design. That is a redesign of the machinery's contract — the delivery mask, the press-select, the assembly's opt-ins all exist _because_ the mode is state, and every view's browse-mode behavior (buttons fire, fields take the caret) would need re-arming per gesture instead of per mode.

The narrower need is real, though: hold a modifier, and select mode should stand for the gesture's duration — the graphics-tool spring (hold-space-to-pan's family) — releasing back to wherever the mode attr actually stands. The question was where the held-modifier state lives:

- **Browser-local, marked on pointer events**: the client tracks Control and flags each pointer event. Rejected — the entire select-mode half is machine-rendered: the rings are assembly output, the delivery mask runs in `Driver::deliver`, the client's ghost engine only reads what the compositor recorded from the last render. A client-side spring cannot paint rings without duplicating the assembly, and duplicating machinery policy in the thin client is the one thing ADR-0051's division forbids.
- **Machine-transient input state**: the worker session holds a `spring` flag the assembly and delivery consult. Rejected — the machine is the SharedWorker's, shared by every window; transient machine state leaks the spring into windows whose modifier is not held, and it is invisible to the log, so a reload mid-hold diverges from a reload after.
- **Log state through the vocabulary**: the chord's down and up each execute a typed command, and the transactions are the state — the ADR-0076 chord posture, already proven by the layer toggles (where a chord in one window hides chrome in every window and nobody minds).

One semantic wrinkle: releasing Control must not clobber a select mode the user set by hand. The spring needs to remember whether _it_ opened the mode standing when the release lands.

## Decision

**The spring writes the mode through the vocabulary; the machinery never learns it exists.** Holding Control in the browser shell opens select mode; releasing closes it — unless the mode standing was set another way, in which case both directions are no-ops. Three pieces of vocabulary (the `ui.view.palette` marker pattern):

- `ui.screen.spring` — the screen's **spring-open marker**: a one-datum attr whose value is its own 0-item box; present is the signal. Its meaning is ownership: the current select-mode instance was opened by the spring, so the release closes it. Absent = the mode was set another way (the palette toggle, a typed command) and the spring owns nothing.
- `ui.screen.spring.hold(screen)` — enter select mode (the same write `ui.screen.mode.set` makes) **and** mark the instance, one command, one transaction, the box stamped. No-op when select mode already stands — a mode the spring did not open is a mode it does not own, so no marker lands.
- `ui.screen.spring.release(screen)` — retract the marker and, because the marker's presence is exactly the ownership, retract the select datom with it (absent reads browse). No-op when no marker stands — a hand-set select survives the chord untouched.

The ownership rule in one line: **the spring owns the mode instance it opens, and only that one.** Interleavings stay deterministic — toggle select by hand, tap Control, release, and select still stands; spring-open, click the palette's browse row mid-hold, release, and browse stands (the marker retracts; the select datom it would retract is already gone).

**The shell wiring is the ADR-0076 shape.** `spring_select` (the `machinery_execute` seam, `toggle_layer`'s precedent) executes the hold or release box in-language; it surfaces as the `ment_spring_select` ABI export, a worker `{type: 'spring', on}` message, and the browser chord — Control keydown opens, Control keyup closes, intercepted before the key forwarding like the layer chords (a bare Control press is not text). The client's only added state is a held flag deduplicating auto-repeat; window blur releases too, because a modifier swallowed by an alt-tab never sees its keyup and a stuck spring would pin select mode. The canvas `contextmenu` is suppressed so macOS's ctrl-click-select does not pop the browser menu.

Everything the mode arms — the rings, the capture opt-ins, the press-select, the delivery mask, the client's ghost engine — follows from the mode attr the commands wrote. No assembly or delivery code changes; the ADR-0083 open question stays open, because the masking modes all still exist. The spring is the additive lighter escape: it rents the modes, it does not delete them.

## Consequences

- The modal round trip collapses to a keypress per burst: hold Control, gesture, release — and the palette toggle keeps working for those who prefer modes as state.
- The chord is per-window input but per-log state: rings appear in every window while one window holds Control, exactly as a layer toggle already shows/hides chrome everywhere. The demo's multi-window story stays "every window converges through the ordinary delta broadcast."
- The ADR-0082 create handoff wins over a held spring: a create retracts `ui.screen.mode` mid-hold, and the machinery does not re-arm — the user releases and re-presses Control. Deterministic, documented, and rare; if it ever chafes, the repair is a vocabulary question (hold re-asserting on the next render), not a machinery one. (Amended by ADR-0252: creates no longer retract the mode — screen-mounted editors are typeable in every mode — so a held spring survives a create, and this bullet describes retired behavior.)
- Undo history carries the spring's opens and closes as stamped commands — auditable like every toggle, mildly chatty for a held key. The no-op suppression keeps repeated holds cheap.
- Keyboard chords remain shell policy, not vocabulary: other shells pick their own spring modifier; the commands do not care what held them.
- The chord composes with the layer chords harmlessly — their Control keydown springs open for the chord's duration, and nothing selects without a pointer press.

## Amendment (2026-12-19, board-layer scope)

The spring's hold/release vocabulary and ownership marker stand unchanged, but under [ADR-0251](0251-layered-posture.md) the chord arms **only the board layer** (board morphs enter the windowed posture for the hold's duration): screen chrome is always windowed and always interactive, so the chord no longer changes it. The hold marker still means the board-tool mode instance the spring opened, and the create handoff no longer retracts the mode, so the spring is no longer clobbered by creates.

**Amended 2026-12-21 (ADR-0314)**: see [ADR-0314](0314-marquee-mode-and-shift.md) — the board tool now has a third value (`ui.screen.mode.marquee()`), but the spring still rents modelessly only **select**. `ui.screen.spring.hold` is a no-op when either select or a hand-set marquee already stands (it never clobbers a mode instance it did not open); `release` retracts only its marker and the select datom.
