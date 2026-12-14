# #b07adca05ae0 — Per-event `song` entities

- **Kind**: decided, dormant
- **Status**: reopen with `song.at`'s first consumer that needs cue identity
- **Origin**: ADR-0184
- **Depends on**: —
- **Blocks**: cue identity, per-cue editing

## Task

The cue-form `song` stores one list of `song.event(sound, at, gain)` values; the whole-list write is the undo unit. The named migration to per-event entities reopens when `song.at`'s first consumer needs cue identity rather than a value — for example per-cue editing, per-cue state, or a piano-roll that addresses cues. Until then the list is the shape.
