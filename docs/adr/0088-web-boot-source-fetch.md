# ADR-0088: The web session boots from the served repo's live source files

- **Status**: Accepted
- **Date**: 2026-12-06

## Context

The browser shell's boot sources — the glossary (`docs/glossary.mnt`, the vocabulary) and the demo data (`docs/demo.mnt`, the screen, boards, morphs) — were `include_str!`-bundled into the wasm at compile time (ADR-0051's "no filesystem to read from" posture). Two consequences followed:

- The demo re-seeded on **reset session** from the bytes baked into the binary at the last `web/build.sh`, not from the file on disk: editing `demo.mnt` and clicking reset without rebuilding served the stale copy.
- The glossary's re-land on a normal reload was probe-gated _and_ bundle-gated: an edit that tripped the freshness probe still needed a wasm rebuild before the change reached the browser.

The wasm still has no filesystem (ADR-0051 stands), but the browser _does_ have the serving origin: `web/serve.py` serves the shell's static assets over HTTP with no-store headers already in place for the dev loop.

## Decision

**The session's boot sources are fetched from the serving origin at every session creation — boot and reset alike — and a failed fetch fails the boot loudly.**

1. **Fetch, never bundle** — the worker fetches `/docs/glossary.mnt` and `/docs/demo.mnt` before calling `ment_session_new`, and passes both texts in as `(ptr, len)` UTF-8 arguments. `web/serve.py` maps those two paths onto the repo's `docs/` directory (the live files, never a build-time copy). No bundled fallback exists: a failed fetch, a missing source, or a non-UTF-8 body refuses the boot with the error surfaced to every window. A stale or unparsable source fails equally loudly at the load itself (the loader's parse and `db.id` fork errors). Booting silently over a stale copy would be exactly the drift this ADR refuses.

2. **Load semantics unchanged** — the fetched text rides the existing loaders: the glossary's freshness probe still skips a log whose replay already carries the vocabulary, the demo is still seed-once (stored demo state — the boards the user may have edited — still wins over the source), and dev mode still forces the re-land. What changed is only _where the text comes from_.

3. **Reset re-fetches** — the reset flow fetches before clearing the store, so an edited `demo.mnt` (or `glossary.mnt`) lands on the next reset with no rebuild. This is the loop's point: edit the file, click reset, see the new content.

4. **The `include_str!` bundles leave the boot path** — `GLOSSARY_SOURCE`/`DEMO_SOURCE` are gone; the web host is the only caller of the boot loaders and passes the fetched text. The native harness is untouched (the REPL's `:load` reads from disk, per its own posture), and the faces seed stays bundled (ADR-0078 decision 2 — compiled bitmap fonts are program constants, not editable source).

## Consequences

- **Easier**: the edit-file → reset → see-it loop for both demo content and vocabulary, with no wasm rebuild; the browser's authority is unambiguously the served repo; `web/build.sh` is needed only when Rust changes, never when `.mnt` files change.
- **Harder**: the browser no longer boots without a cooperating origin — `serve.py` (or any static server mapping the two docs paths) is now required at the boot moment, and a dead or wrong server is a failed boot, visibly. The old bundle meant the page worked from any static directory; that convenience is deliberately traded away.
- **Follow-up work**: a future session type that _is_ the repo (the long-term Smalltalk-image direction, DESIGN's open-question agenda) supersedes this fetch posture entirely — this ADR is the bridge that makes the current shell's provenance honest, not the destination.

## Amendment (2026-12-17, multi-source boot bundle)

The boot sources moved to `mnt/stdlib/*.mnt` and `mnt/demo.mnt` and the worker now fetches all six live files at every session creation. ABI v2 passes them to the wasm core as one JSON bundle of named texts (the stdlib files loaded in one combined transaction, demo separately), preserving this decision's fetch-never-bundle posture; see [ADR-0230](0230-stdlib-relocation-and-multi-source-load.md).
