# #148c2cdb64d3 — Playback transport deferrals: per-player, reload continuation, completion

- **Kind**: decided, dormant
- **Status**: reopen on the named triggers
- **Origin**: `docs/workstreams/playback-transport.md`; ADR-0185, ADR-0174
- **Depends on**: #697d0e12f381 (for continuation)
- **Blocks**: #17407c76748d's later stages

## Question

The cue-form `song` and its transport are landed. Three deferrals remain, each with its trigger:

- **A per-player record** (`song.player`) reopens if a second transport consumer arrives. The transport is per screen today, so two song morphs on one board share one transport and the second play replaces the first's song.
- **A boundary-driven completion write** reopens with a completion event.
- **Continuation across reloads** reopens when the machine can learn a stable position without a clock of its own. The owner holds the epoch, next window, and registry in local state, so a reload restarts the phrase at the stored frame.

The staged sequencer path itself is #17407c76748d.
