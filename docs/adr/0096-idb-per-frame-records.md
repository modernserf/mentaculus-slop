# ADR-0096: The IndexedDB binding stores the log per frame — the whole-blob echo is retired

- **Status**: Accepted
- **Date**: 2026-12-07

## Context

The repaint-perf workstream's browser timeline (NOTES.md verdict 3): after ADR-0094/0095 the
per-drag-commit cost splits into the machine half (~200 ms wasm `deliverBatch`), the substrate
echo (~190–290 ms), and the commit paint (~40 ms) — the echo is now the largest substrate term
and grows with the session. The IndexedDB binding of ADR-0051 decision 7 keeps **one record per
machine holding the whole log**, and `append` re-`put`s that record on every frame: O(log) per
commit, O(n²) over a session (~1.3 MB re-put per drag commit once boot's faces are in; ~170 B
per trivial frame). The same shape multiplies boot — the demo machine's seed transactions land
as N frames, each paying a growing-blob put. The echo drags a second O(log) term into the
machine's own span: the binding's in-memory image is reallocated and `slice()`-cloned whole per
append.

The ADR-0051 decision 2 seam is untouched by the complaint — the substrate receives encoded-frame
bytes through `ment_host_init`/`ment_host_append`/`ment_host_truncate`, and the crash posture's
authority stays `parse_log`'s `valid_len`. The OPFS binding already pays O(frame) per commit
(sync write+flush per frame); only the IndexedDB binding re-pays the log.

The fork:

- **Coalesced whole-blob puts** (debounce the re-put): bounds frequency, not size; extends the
  loss window beyond what the substrate's transactional semantics already carry. Dominated by
  per-frame records — the same frequency relief without keeping O(log) per flush.
- **Segmented blob** (rewrite only the last fixed-size segment): amortized O(segment) per commit —
  a ~170 B frame rewrites up to a segment — plus segment-map and truncate-straddle bookkeeping.
  Write amplification per commit where per-frame records have none.
- **Per-frame records**: one record per stored unit (the magic, each encoded frame), keyed
  `[machine, seq]` — append puts one frame, load getAll-and-concatenates, truncate walks byte
  lengths. Every O(log) term leaves; the substrate stays byte-shuffling.
- **OPFS via a nested dedicated worker** — the decision-7 acceptance note's open follow-up
  (restores sync handles on Chromium/Gecko): a bigger shape (a third lifetime, an async hop per
  append) chasing a cost per-frame records remove outright. Stays open, orthogonal.

## Decision

The IndexedDB binding stores the log as **per-unit records**, amending decision 7's one-blob
shape:

- A `frames` store with out-of-line keys `[machine, seq]` — seq −1 the log magic, seq ≥ 0 the
  encoded frame exactly as `ment_host_append` passed it, values raw bytes. The frame codec,
  sequence discipline, and checksums stay Rust's (`src/storage.rs`); the substrate never parses —
  except the one-time v1 migration below.
- The in-memory image is a **chunk list**: appends push the record-sized bytes (already standalone
  copies across the ABI; the substrate copies defensively per frame), load concatenates once at
  boot. The per-append whole-log reallocation and `slice()` clone leave the machine's span.
- **Flush discipline**: appends queue their record; the queue drains on the microtask checkpoint —
  a readwrite transaction created before the turn ends. Decision 7's durability posture is
  unchanged in kind: a quiescent batch's frame issues its transaction in its own turn, while a
  synchronous burst (boot's seed frames) coalesces into one transaction of N puts. IDB
  transactions on a store serialize in creation order, so flush/delete/clear ordering is
  substrate-guaranteed; a crash within the turn loses the turn's frames whole — exactly what the
  parse's torn-tail truncation recovers.
- `truncate(valid_len)` walks records accumulating byte lengths from the magic and deletes every
  record not fully inside the valid prefix — the parse's byte-length posture stays authoritative.
  Puts here are atomic, so `valid_len` always lands on a record boundary; the byte walk is the
  conservative form.
- **Version 2 migration**: a legacy v1 whole-blob record migrates inside the upgrade transaction —
  a JS mirror of the parse (the `opfs-smoke` discipline) splits the blob by the 12-byte frame
  header with checksum verification and the resync scan. A torn tail migrates exactly the prefix
  boot would have replayed; damage with a live frame after it — or bad magic — fails the open
  loudly: migration must not silently turn the corrupt case into truncation. (A checksum-valid
  but undecodable payload migrates as a record and fails the boot's parse loudly instead — same
  verdict, one step later.) The `logs` store is deleted after.

## Consequences

- The per-commit echo drops from O(log) (~190–290 ms at boot scale) to O(frame) — one small
  transactional put; boot's echo, O(N²) bytes in the old shape, becomes a handful of coalesced
  transactions. Measured in NOTES.md verdict 5.
- Crash posture unchanged in kind: an interrupted turn loses uncommitted tail frames whole; a
  missing middle is impossible (per-store serialization in creation order).
- Session length shows as record count (~170 B per trivial frame): getAll-at-boot stays trivial in
  the measured ranges; compaction (5.4's) will rewrite records exactly as it would file frames —
  the seq + length framing never precluded it.
- The OPFS binding is untouched (already write+flush per frame). The nested-worker follow-up
  (decision 7 acceptance note) stays open and orthogonal.
- Marks keep the `idb.put` span name for probe continuity, now measuring the flush transaction;
  the mark carries the in-memory log length (the probe's log column). The span lands at
  transaction completion — one batch behind the deliverBatch it echoes — which the pre-existing
  completion-time marking already did; the probe's steady-state numbers read it fine.
