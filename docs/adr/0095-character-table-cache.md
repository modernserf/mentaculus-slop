# ADR-0095: The engine-side character table for glyph-entity lookup

- **Status**: Accepted
- **Date**: 2026-12-07

## Context

The phase probes (NOTES.md verdict 1) left the move-commit render's largest
single cost in the _view invocation_ half: the `ui.font.instance` character
table's ~54 ms, out of ~66 ms of assembly. The anatomy: the view's row walk
calls `font.glyph` once per codepoint (~94 rows), and each call resolves the
character entity by `entities_by_value` on the link attr — returning all ~95
character entities of the instance — then `.find()`s the codepoint by reading
each candidate's `ui.font.character.codepoint` attr. ~8.7k entity reads per
invocation, quadratic in the face's glyph count, repeated per emission.

The same walk exists a second time: the reconciler's face-shadow build
(`resolve_face`) re-derives codepoint → character entity per face, per
emission (now memoized per emission by ADR-0094, but still re-walked every
emission — 2 builds × ~95 reads on the gallery).

The derived face (`DerivedFace`, ADR-0078 decision 3) deliberately carries
geometry only — codepoint → advance/offset — not database entity ids. The
entity map is a second derived projection of the same subtree, with the same
validity rule: correct as of the last commit that touched no character of the
instance.

The fork:

- **Per-call index** — an AVET-style (instance, codepoint) compound index
  maintained at commit. Fastest lookup, but new index machinery for one
  consumer, and the index's completeness backstop duplicates ADR-0021's
  planning layer for a case the face cache's subtree rule already handles.
- **View-code restructure** — a new vocabulary predicate
  (`font.glyph.batch`? rows from one map read). Moves the cost, adds API
  surface, and still re-walks per invocation; the reconciler's build gains
  nothing.
- **Engine-side character table, cached like the face** — one
  `instance → (codepoint → character entity)` projection built lazily on
  the ADR-0078 decision 3 pattern: derived state cached on the session,
  invalidated per commit by the same subtree rule (any character of a
  cached instance touched → the entry drops). `font.glyph` and the
  face-shadow build both read it; the walk runs once per invalidation
  instead of per row / per emission.

## Decision

`faces::character_table(m, instance)` — the codepoint-ascending map from
codepoint to the first character entity (the same or_insert discipline the
face-shadow build rides, entities in EAVT entity order), built lazily,
cached on the session `Db` alongside the face entries, invalidated by the
identical rule: the cache entry lists every character entity of the instance
as members (not just the per-codepoint winners — a losing duplicate's
codepoint edit can change the projection), and any touch of an instance, a
member, or a link datom pointing at the instance drops the entry. A malformed
instance throws through the face table first (the render-side posture
`font.glyph` already had).

Consumers:

- `font.glyph` resolves the entity by map lookup — O(log n) against the
  row walk's linear scan; absence still fails (the blank rule's
  lookup-side reading is untouched).
- The reconciler's face-shadow build reads the same table instead of
  re-walking, so the projection is shared and the coherence point (the
  face table) stays single.

## Consequences

- The character-table view's per-invocation cost collapses from ~8.7k
  entity reads (~54 ms) to one ~95-entry build per invalidation plus
  O(log n) lookups per row; the gallery's move-commit assembly phase falls
  accordingly (measured in NOTES.md).
- The per-commit invalidation walk is unchanged in shape — the characters
  map drops with the face entry, so no new invalidation semantics; a
  no-op commit rebuilds nothing (the existing `builds` pin keeps its
  meaning: it counts face builds, and the character map rides the same
  drop).
- Cross-window glyph edits and re-links land exactly as before — the map
  is a projection of committed state, read through the same checkout the
  face geometry reads, so the two can never disagree.
- The `perf::resolves` glyph counters move to the build site: per-emission
  `glyph_lookups` stays (rows looked up), `glyph_scanned` now counts one
  walk per cache build instead of one walk per lookup.
