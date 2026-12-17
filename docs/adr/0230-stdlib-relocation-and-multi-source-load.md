# ADR-0230: The standard library under `mnt/` — the split layout, the multi-source batch loader, and the web ABI v2 bundle

- **Status**: Accepted
- **Date**: 2026-12-17

## Context

ADR-0047 sanctioned moving the glossary out of `docs/glossary.mnt` once the stdlib migration made it code, and its follow-up backlog item (#9f6fa1549e6c) left the layout and loader contract open. The single file had grown to roughly 31k lines and 760 entries: schemas, attrs, clauses, executable tests, and prose documentation all sat together under `docs/` even though most of it is source, and the once-sorted order had decayed as entries were appended. Separately, the loader took one text per call; cross-file references only worked if the earlier file had loaded first, which would force core/db mutual references behind a header or a topological order.

The existing constraints were:

- **Identity is already source-stable.** Every non-reserved entry carries `db.id` (ADR-0050 decision 5); the rest are reserved-vocabulary heads pinned to UUIDv5 derivations. A separate ident-to-id header would duplicate the source of truth.
- **One load is one transaction.** `load_glossary_into` already runs one name-resolution pass, then one compilation pass, then a single transaction diff (ADR-0025). Boot frames and the idempotent reload loop depend on that shape (ADR-0050 decision 4/6).
- **The web boot is live-fetched.** ADR-0088 has the worker fetch the boot sources from the serving origin at every session/reset; the wasm ABI was a hand-rolled `extern "C"` surface taking two `(ptr, len)` texts (glossary and demo).

## Decision

**(1) Layout: `mnt/stdlib/` and `mnt/demo.mnt`.** The vocabulary moves out of `docs/` to five sorted files under `mnt/stdlib/` — `core.mnt`, `db.mnt`, `ui.mnt`, `media.mnt`, `repl.mnt` — and the demo data moves to `mnt/demo.mnt`. `core.mnt` holds the language core, operators, and value/type/operation families; `db.mnt` the `db.*` family; `ui.mnt` the `ui.*` family; `media.mnt` the media values and editors (`bitmap`, `color`, `font`, `headline`, `pattern`, `sound`, `song`); `repl.mnt` the `repl.*` family. `STDLIB_FILES` names the list in load order (`core, db, ui, media, repl`). Entries are sorted by ident within each file, and a drift test pins sortedness, uniqueness, and the exact file set. Files are organization only — no namespace↔file binding (ADR-0047(5)).

**(2) Multi-source batch loader, no headers file.** `load_sources` / `load_sources_into` take `&[Source { path, text }]`, parse every source into entries, then run one shared pass 1 across the combined entry list and one shared pass 2, committing a single transaction. Cross-file forward references and core↔db mutual references therefore resolve without load order, a manifest, or a `headers.mnt`; the shared collision ledger catches duplicate ids across files too. Errors carry their source path through `LoadError::InSource`. The single-source `load_glossary` / `load_glossary_into` remain wrappers. `mint_db_ids` still operates on one file; `:load <directory>` loads all `.mnt` files in sorted order as one batch.

**(3) Web ABI v2: one JSON source bundle.** `ment_abi_version()` is `2`. `ment_session_new` takes `(log_ptr, log_len, sources_ptr, sources_len, dev)`, with `sources` UTF-8 JSON:

```json
{
  "stdlib": [
    { "path": "mnt/stdlib/core.mnt", "text": "..." },
    { "path": "mnt/stdlib/db.mnt", "text": "..." },
    { "path": "mnt/stdlib/ui.mnt", "text": "..." },
    { "path": "mnt/stdlib/media.mnt", "text": "..." },
    { "path": "mnt/stdlib/repl.mnt", "text": "..." }
  ],
  "demo": { "path": "mnt/demo.mnt", "text": "..." }
}
```

The stdlib list loads as one combined transaction before the bundled face seed; the demo remains a separate seed-once load after the faces. The JS loader refuses a module whose ABI version is not 2. `worker.js` fetches the six live files relative to its own URL, `serve.py` maps the `/mnt/` prefix onto the repo's `mnt/`, and `bin/build-dist` copies `mnt/` into `dist/mnt/`. Native tests and Node probes read the same file list.

**(4) Validation and path sweep.** `validator` reads the named stdlib sources: lints parse each source with path-bearing errors, validate the union, and the drift tests update to `mnt/stdlib/*.mnt` + `mnt/demo.mnt`; `render-glossary` defaults to the whole stdlib, while `mint` requires an explicit file. Living docs, comments, and path constants update in the same pass; historical ADRs/workstream text stays as the record (with amendment pointers where useful).

## Consequences

**Easier**: smaller sorted source files; `cargo test` and the browser boot share the same live sources; no duplicated ident header; core↔db references need no order choreography; error messages name the source file; the browser bundle carries provenance instead of anonymous concatenated text.

**Harder**: the wasm core must be rebuilt for ABI v2 (the loader check fails stale modules loudly); the fixed stdlib file list is duplicated between Rust (`STDLIB_FILES`) and `worker.js` (a future manifest can unify them if the list grows); `mint` is per-file and requires an explicit path; old `docs/*.mnt` path references in historical records are intentionally not rewritten.

**Follow-up work**: namespace backfill and `db.namespace` attrs remain on #451b93c51f44; the vocabulary placement sweep remains on #8b169fa73ac7. A manifest-driven source list is unbuilt and unnamed until a second boot-source consumer needs it.
