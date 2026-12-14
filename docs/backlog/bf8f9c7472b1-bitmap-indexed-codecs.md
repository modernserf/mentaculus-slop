# #bf8f9c7472b1 — Indexed bitmap encodings and PNG codecs

- **Kind**: decided, dormant
- **Status**: reopen with the first palette consumer or image-import need
- **Origin**: ADR-0075, ADR-0128
- **Depends on**: a palette/view consumer
- **Blocks**: indexed images

## Task

`bitmap.encoding` debuts mono1 and rgba8. Indexed4 and indexed8 wait for their palette/view consumer, with `bitmap.palette` defined then. PNG is a future codec family, not an encoding. The fill builtin is a consumer of indexed modes but not the forcing one (ADR-0128).
