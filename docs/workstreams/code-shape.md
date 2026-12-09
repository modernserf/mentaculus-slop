# Workstream: code-shape

Charter (seeded from triage in the primary workspace): a behavior-preserving readability pass over the `.mnt` corpus — group sprawling positional argument lists with the value structures we already have, adopt the splat (`@`) and pattern-matching-output idioms the language already provides, and factor or split the very long test attrs. No semantics change: every test verdict, rendered output, and stored shape that a user depends on stays put (signatures change only with their callers and `db.shape` in the same commit).

## Problem

Three observations from reading the corpus:

**Long positional argument lists.** The geometric/editor families spell out flat coordinate plumbing slot by slot. `demo.character.editor.drag.move(m, ch, px, py, s, ox, oy, a)` takes eight positional slots — where `(px, py)` is a point, `s` a scale, and `(ox, oy, a)` the character offset triple — and the same tuple threads through `demo.character.editor.caret.at`, `demo.editor.character.paint.at`, and `demo.editor.bitmap.paint.at` (eight slots each); `demo.bitmap.editor.line.walk` carries ten. Every call site repeats the tuple verbatim (`db.shape` pins the arity, so adding a field touches every caller), and the slots are hard to tell apart at the site: `demo.character.editor.drag.move(m, ch, 10.0, 62.0, 8, 0, 7, 7)`. Meanwhile the value structures to group with already exist — `point(x, y)` is in the vocabulary, pair lists like `[snap, oldy]` already ride in single slots, and the character entity `ch` itself owns width and offset as attrs the predicates re-read slot by slot.

**Splats and pattern-match outputs unused.** The `@` splat (ADR-0013) appears zero times in `docs/demo.mnt` and, outside its own glossary entry and the comprehension-desugaring examples, nowhere in `docs/glossary.mnt` either. A mechanical census — output variables bound in one call and read exactly once more (the signature of a splat-liftable pair) — finds roughly 72 candidates in `demo.mnt` and 172 in `glossary.mnt`, e.g.

```
float.floor(snap, px / s + 0.5)
apply([batch, ch, snap], wclause)
// → apply([batch, ch, @float.floor(px / s + 0.5)], wclause)
```

The pattern-matching output form (`ui.rect(rprops) = card`, a pattern in the output slot instead of a fresh variable) is used, but clusters almost entirely in the `ui.view` render family; elsewhere assertions bind then compare in two steps — `bitmap.get(paper, b, 1, 0)` then `test.eq(paper, 0)` — where `test.ok(bitmap.get(0, b, 1, 0))` (pattern `0` against the out slot) or the splat `test.eq(@bitmap.get(b, 1, 0), 0)` reads tighter. The census is a shortlist, not a mandate: some single-use variables are deliberately named for the doc's readability, and a splat over a multi-solution predicate changes nothing semantically but is not always the clearer spelling.

**Very long test attrs.** The `test()` clauses run to hundreds of lines: the board/inspector interaction test in `demo.mnt` is ~307 lines, three glossary tests exceed 120; on the Rust side `select_mode_is_machinery_policy` is ~460 lines and `the_basic_editors_walk_the_workflow` ~264. The `drag.move` test is six repetitions of the execute → `db.datom` → `test.eq` triple differing only in the command and expected value. The runner already runs every test attr on an entity in datom order with per-test rollback (ADR-0064), so splitting one attr into several is supported today; what is undecided is when to split, when to factor a repeated step into a helper predicate (and where such helpers live — a `demo.test.*` namespace, or inline clauses), and how failures disambiguate which repetition broke.

## Decisions already made at triage (do not relitigate)

- **Behavior-preserving.** Every test verdict, golden, and rendered output is unchanged; signature changes land together with their `db.shape`, `db.doc` text, and every call site in the same commit.
- **Group with existing structures only.** `point`, lists/pairs, maps, and the entity ids already in hand; if a needed grouping type does not exist, record that in the ADR rather than inventing one here.
- **The census is a shortlist, not a quota.** Single-use variables that carry doc readability stay; the ADR records the idiom and the adoption bar, not a per-site list.
- **Scope is the `.mnt` corpus** (`docs/glossary.mnt`, `docs/demo.mnt`) plus the long Rust tests only insofar as the same factoring convention applies to them; engine changes are out of scope unless the test-factoring decision requires one (say, an optional caption on assertions).

## ADR questions (decide in the ADR, don't relitigate the lean)

- **Grouping vocabulary**: which groupings pay for themselves — `(px, py)` → `point`, the offset triple → a single list/map slot or an entity-attr read off `ch` — and where the line is: when does an eight-slot predicate become three or four grouped slots, and when do the grouped forms lose more in site noise than the arity saves?
- **Splat and pattern-match adoption bar**: which census classes convert (assertion-adjacent pairs, single-use intermediates in clause bodies) and the readability criterion; how the two idioms interact (`test.eq(@bitmap.get(b, 1, 0), 0)` vs `test.ok(bitmap.get(0, b, 1, 0))` — splat in expression position vs pattern in the out slot).
- **Test factoring convention**: split into multiple `test()` attrs vs factor repeated steps into helper predicates (and helpers' home namespace); whether failure disambiguation needs captions on assertions (an optional message argument) or whether one-attr-per-behavior makes captions unnecessary.

## Slices

1. **ADR: the grouping vocabulary** — the arg-grouping decision for the geometric/editor families, with the signature changes it commits to; DESIGN.md ADR index updated in the same slice.
2. **Splat + pattern-match pass** — the census-driven adoption across `glossary.mnt` and `demo.mnt`, with the idiom ADR recorded (may fold into slice 1's ADR or its own).
3. **Test-factoring pass** — the long test attrs split or factored per the convention ADR; `drag.move`'s sixfold repetition is the first site.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines.
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- Workstream must not touch `bin/`, `docs/workstreams/README.md`, `docs/adr/RESERVED.md`, or other workstreams' charters.
