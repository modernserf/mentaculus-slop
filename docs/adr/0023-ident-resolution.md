# ADR-0023: Ident resolution — the session ident table resolves written names; the database's `db.ident` record drives resolution, the reserved vocabulary keeps its UUIDv5 ids

- **Status**: Accepted
- **Date**: 2026-11-06

## Context

database.md § Ident and language.md ("Id indirection") pin the design: `db.ident` maps human-readable names to database ids; when writing a box you write the name, and it is stored as the id; renames are metadata edits. The prototype never implemented the database-backed half. ADR-0022(e) as amended by its phase-② amendment pins the interpreter's stance — "ident ids come from `idents::id(name)`, deterministic UUIDv5" — and its phase-⑤ amendment began only the ident table's *read-side* migration: the session database seeds core-ident `db.ident` datoms, and committed idents sync into the printer's reverse table for *rendering*. Resolution — which entity a written name *denotes* — still recomputes UUIDv5 unconditionally (`Idents::register`).

The glossary loader (ADR-0022(g)'s session-database bootstrap, reached through the REPL's `:load`) exposed the split: it mints fresh UUIDv7 entity ids for non-core entry heads precisely because "name→id resolution must always go through the stored `db.ident` datoms, never through recomputation" (its module doc). The two stances collide in the other direction too: a name loaded into the database resolves under v5 recomputation to an id that matches *nothing stored*, so after `:load docs/glossary.mnt` a query naming its subjects directly — `db.query(out, [db.datom(int(), db.doc(), v)])` — finds zero rows and fails. Today the only in-session resolution path is the manual `db.ident` indirection (`db.datom(t, db.ident(), "int"), db.datom(t, doc, v)`) — correct per ADR-0021 ("idents resolve at the caller") but procedural, and it defeats the point of writing names.

Forces to balance:

- **The decided design says the database is authoritative**: you write the name, the database's record says which entity it is. Recomputation makes a *different*, unstored id authoritative.
- **The REPL's create-by-writing workflow**: writing `sky()` before any `db.ident` record exists must keep working — every existing transcript (phase-⑤ acceptance included) transacts `[sky(), db.ident(), "sky"]`, where the literal lowers *before* the record exists and the record then names that same entity.
- **The interpreter's machinery compares UUIDv5 constants**: builtin dispatch seeds `HEAD_NAMES`/`VALUE_HEAD_NAMES`, `db.query`'s pattern-head check compares against `idents::id("db.datom")`, list sugar uses the `LIST` const, `Db::new()` seeds `idents::ALL`, and the loader resolves core names through `idents::ALL` first. A shadow record claiming a reserved name for a different entity must not hijack any of this.
- **Lowering's interface**: the lowerer holds only `&mut Idents` — resolution must stay a table lookup, not a database query per head (the table is the projection; the database is the source).

## Decision

**(a) The session ident table becomes bidirectional, and it is a projection of the database.** `Idents` gains a forward map (name → id) beside the existing reverse map (id → name, rendering). The forward map is maintained — never independently populated — by syncing committed `db.ident` datoms at every session mutation point: the `Machine::new()` boot walk, `Machine::transact`'s post-commit sync (asserts re-point the mapping; retracts drop it), and the REPL `:load` post-load walk. Every session write path funnels through one of those three points, so the table's invariant — *the forward map reflects exactly the session database's `db.ident` records, last-writer-wins per name* — holds by construction.

**(b) Resolution rule for a written name**: the forward map's id wins, except reserved names (c), which keep the UUIDv5 derivation. The derivation is therefore the *fallback*, not the rule — amending ADR-0022(e)'s phase-② amendment from "ident ids come from `idents::id(name)`" to "unrecorded names resolve to their UUIDv5 derivation". This keeps create-by-writing intact: `sky()` written before any record exists denotes its stable, derivable id; the subsequent `db.ident` record names that same id, so resolution is unchanged. It also keeps every unrecorded name cross-session stable, as the phase-② amendment wanted.

**(c) The reserved vocabulary is pinned.** Core idents (`idents::ALL`) and builtin heads (`HEAD_NAMES`, `VALUE_HEAD_NAMES`) always resolve to their UUIDv5 ids; a `db.ident` record claiming a reserved name for a different entity never drives resolution — it still drives rendering (the reverse map keeps its database-wins semantics). Rationale: the machinery in the force list compares v5 constants, and a shadow record would silently redirect builtin-headed boxes and break the pattern-head check. Rejected alternative: rejecting reserved-name claims at the database layer (a constraint/validation question — follow-up work under the constraint machinery, not needed for correctness here).

**(d) Database wins for everything else — renames, retracts, forks.** Asserting `(e, DB_IDENT, name)` re-points `name` → e at the next resolution (renames are metadata edits, database.md § Ident). Retracting the record drops the mapping (the name falls back to its derivation). Two entities claiming one name: last-writer-wins in the table — the database does not enforce `db.ident` name uniqueness, and the projection neither invents nor hides conflicts; a uniqueness constraint on the attr is follow-up work. Known consequence, accepted: datoms written under a name *before* it was recorded (or after a re-point) live on the previously-resolved entity and are orphaned by the re-point — reachable by explicit id, not by the name; this is the rename-is-a-metadata-edit semantics applied at session scale.

**(e) Clause-store sharp edge, accepted.** Clause bodies lower at definition time and bake the head ids they resolved then; a definition written before a `:load` or a re-point keeps the old resolution until redefined. The clause store stays session-side with its owning ADR (ADR-0022(e) unchanged there) — code-in-DB's store-source-and-re-lower subsumes the edge, so nothing is built for it now beyond a code comment.

**(f) The glossary loader is unchanged.** Its `id_existing` (pending map → core idents → stored `db.ident` datoms) already implements database-backed resolution against the database, and the ids it mints gain their denotations through the same forward sync as any other committed record.

## Consequences

Easier: glossary and session data are queryable by written name — `db.datom(int(), db.doc(), v)` works straight after `:load`; the manual `db.ident` indirection becomes optional; renames are observable in-session without restarting; the loader's "resolution must go through stored datoms" warning stops being a live trap.

Harder: the ident table is real state with a sync invariant — three guarded mutation points instead of one method that never said no; name forks can orphan datoms (d); clause staleness (e); and a shadow record for a reserved name renders confusingly (cosmetic, matching today's rendering-wins rule).

Follow-up work this creates: `db.ident` name-uniqueness / reserved-name validation at the database layer (constraint machinery or the schema work); code-in-DB closing the clause-staleness edge; the ident table and clause store still migrate together per ADR-0022(e) — this ADR moves the write side of resolution only.
