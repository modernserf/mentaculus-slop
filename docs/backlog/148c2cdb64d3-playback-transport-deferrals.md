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
- **Transport-synced palette cycling** reopens when a consumer arrives. The playhead already derives its phase from the transport basis and the browser's audio clock (ADR-0183/0185); a cycle locked to the playing song's beat is the same shape — a `ui.cycle` phase derived from the transport's frame position rather than the section-latched paint clock — while remaining a browser-computed paint phase with no log traffic. Named and deferred by ADR-0234; the section-latched `ui.section.cycle` landed without it.

The staged sequencer path itself is #17407c76748d.
