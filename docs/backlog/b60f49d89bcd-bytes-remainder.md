# #b60f49d89bcd — Bytes operation remainder

- **Kind**: decided, dormant
- **Status**: reopen with a consumer
- **Origin**: ADR-0028
- **Depends on**: a real consumer
- **Blocks**: —

## Task

ADR-0028 settled the byte-indexed family and the hex/base64 encodings. `bytes.of` and the scalar-int bitwise ops (`int.and`/`int.or`/`int.xor`/`int.not`/`int.shl`/`int.shr`) landed as the derived-vocab enablers (ADR-0197). Still deliberately deferred: search, reverse index, split/join, per-byte bitwise operations, URL-safe base64, and digest. Each waits for its consumer.
