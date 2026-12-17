# #bedd1266cb7c — Bitmap and sound media predicates as glossary clauses

- **Kind**: undecided
- **Status**: open
- **Origin**: docs/stdlib.md § Bitmaps, § Sounds, § Songs; ADR-0075, ADR-0128, ADR-0173, ADR-0184; triage 2026-12-15
- **Depends on**: derived-vocab workstream (bytes construction and bitwise enablers); a sound-reader predicate for song.of
- **Blocks**: —

## Question

Should any of the media predicate families — `bitmap.*` (authoring, per-pixel access, fill/blit), `sound.of`/`sound.silence`/`sound.envelope`, and `song.of` — migrate to glossary clauses after the byte-level enablers land?

With `bytes.of` and bitwise ops, the packing arithmetic that previously forced `bitmap.*` and sound packing native becomes expressible in-language, and entity attribute reads can go through `db.datom`. Against migration: the operations are hot on paint/editor/view paths, throw detailed `type_mismatch` messages that must be preserved byte-for-byte, and `bitmap.blit`/`sound.envelope` carry substantial encoding-specific arithmetic. `song.of` is the one native member of the Songs block because it must call the engine's sound reader over a referenced entity; migrating it first needs a sound-reader predicate exposed to the language.

The lean: keep these natives for now; revisit `song.of` first if a sound-reader predicate is wanted for other consumers, and revisit bitmap/sound packing only with a concrete consumer or measurement showing clause overhead is acceptable. Record the decisions in an ADR if a family moves.

## Coordination note (2026-12-16, pattern workstream)

The pattern family landed its three bit predicates as native builtins alongside the bitmap family (ADR-0217): `pattern.get`, `pattern.set`, and `pattern.fill` in `src/interp/builtins.rs` with `predicate.builtin()` glossary entries. The sweep should consider them with `bitmap.*` when it revisits native media predicates; no separate decision was taken here.
