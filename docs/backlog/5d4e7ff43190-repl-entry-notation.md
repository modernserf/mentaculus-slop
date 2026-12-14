# #5d4e7ff43190 — Top-level `{…}` REPL input as entry notation

- **Kind**: decided, dormant
- **Status**: reopen with the first REPL-survival consumer
- **Origin**: `docs/language.md`; ADR-0109
- **Depends on**: —
- **Blocks**: live anonymous-entry minting

## Question

ADR-0109 made the anonymous entry file/`--mint`/`--load` notation only: REPL input evaluates a top-level `{…}` as a map/set value expression (retyping it as a define would silently change existing REPL semantics), and live writes stay `db.transact`. Also open, the same consumer forcing it: whether an anonymous entry could ever be minted at a live gesture (every entry needs a pinned id, so the gesture would mint-and-write one).
