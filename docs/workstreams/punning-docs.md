# Workstream: punning-docs

Charter (seeded from triage in the primary workspace): clean up the
documentation after the view-punning stack (`nyu`..`qylzkqos`, "the default
view of a schema is the schema entity itself"). The code, glossary merges,
and goldens are landed and green; the prose was swept by find-and-replace and
doc concatenation, and the ADR layer was not touched at all. This workstream
is docs-only.

## Problem

The stack renamed seven default views onto their schema entities (`db.entity`,
`db.command`, `db.query`, `repl.session`, `bitmap`, `value`, `ui.font`,
`ui.font.instance`) and merged each view glossary entry into its schema
entry (glossary 529 → 522 entries; the view entities' pinned ids retired;
`screenshot` goldens re-blessed). `test.view` stays — `test` is an attr, not
a schema, so no pun is available. The prose sweep left six kinds of damage:

1. **The ADR layer is now inconsistent** (the big one). No ADR records the
   punning decision, so the change is currently undocumented as a decision —
   and the mechanical rename of the DESIGN.md ADR index makes those lines
   misquote the ADR texts they summarize. Worst case ADR-0073's index line now
   reads "the standard views beside their subjects with the `.view` suffix
   (`db.command`, `db.query`, ...)" — self-contradictory. Eighteen ADR files
   still use the old names (correct — they are records of what was decided at
   the time), but nothing points from them to the new names.

2. **DESIGN.md glossary table has duplicate and split rows**: `db.query`
   appears twice (the schema row and the renamed view row), `repl.session`
   twice, and the `command` schema row vs the `db.command` view row are the
   same entity under two different keys.

3. **Concatenation artifacts in the merged glossary entries** — the view
   entry's `db.doc` paragraphs were appended to the schema entry's:
   - indentation breaks at the seams: the bitmap entry's appended view
     paragraph sits at 12 spaces (house style is 8) and the db.query entry's
     at 16 spaces;
   - the seams read as bolted-on or tautological. db.command got it right
     ("The default view of a command is a button, which executes the command
     on click."); the others did not — db.entity's schema doc is one sentence
     and then "Renders the standard source view: a view of any entity"
     arrives with no transition; repl.session says "The standard REPL view: a
     view of a `repl.session()` value"; value says "The standard value: a
     view of any value"; bitmap says "The standard read-only view of a
     `bitmap` value".

4. **Redundancy inside the merged entries**: db.command's schema paragraph 3
   ("the slot a context-supplying view leaves open and completes at gesture
   time") and the appended handle paragraph restate the same subject-open
   completion mechanics in full. Each merged pair needs one dedup pass. The
   ui.font entry's pun sentence ("the ident is one in both roles, the
   `bitmap.encoding()` pun") is now wrong — the ident is one in THREE roles
   (family schema, family-ref attr, default view).

5. **browser.md tautologies** from blind find-and-replace: "`db.command()` is
   a view of a `db.command()` value" and "`db.query()` is a view of a
   `db.query()` value" (and "`value()` is a view of any value", where
   `value()` is also the top type expression). The Views section should state
   the punning convention once and then lean on it.

6. **WORKPLAN.md has no row for the punning change itself** — the landed
   work is invisible in the plan (the stack only renamed existing rows).

## Decisions already made at triage (do not relitigate)

- **ADR-0093 records the decision** (`docs/adr/0093-view-punning.md`,
  "Default view punning — a schema entity is its own default view"). Context:
  ADR-0073's `.view` suffix, the accumulated tax (one extra glossary entry and
  id per view, attr names one namespace deeper — `db.command.view.label`,
  `bitmap.view.scale` — picker/doc verbosity), and ADR-0060's pun as the
  precedent being generalized. Decision: the seven default views ride their
  schema entities; view extra-data attrs ride the schema namespace
  (`db.command.label`, `bitmap.scale`, `db.query.filter/limit/label/select`,
  `repl.session.cell`, `ui.font.zoom1`); one ident, many roles, disambiguated
  by which reading consumes the datom (`db.schema(ui)` membership vs
  `db.schema(ui.view())` membership vs the call form) — the `ui.event`
  arity/position convention. `test.view` unchanged and the ADR says why. Note
  the glossary count move (529 → 522) and the retired view-entity ids as
  consequences.
- **Old ADRs are records, not living prose — they are amended, not
  rewritten.** No rename sweeps inside any `docs/adr/*.md` body. Amendment
  notes only, in the house patterns:
  - ADR-0073 gets an **Amendment section** (the ADR-0068 pattern): its
    `.view`-suffix naming rule is superseded by ADR-0093 for default views.
  - The ADRs whose decision text _defines_ a renamed entity get a one-line
    amendment note (the ADR-0083 inline pattern): 0059 (`db.command.view`),
    0060 (`db.query.view`), 0062 (`repl.session.view`), 0075 (`bitmap.view`),
    0077 (`value.view`), 0081 (`db.entity.view`/`db.query.view`). Pure
    reference-only ADRs (0069, 0071, 0072, 0076, 0078, 0079, 0080, 0082,
    0086, ...) stay untouched — the rename changes none of their decisions.
- **DESIGN.md ADR index**: restore the pre-rename names in the nine
  sed-renamed index lines (0059, 0060, 0062, 0071, 0073, 0075, 0077, 0081,
  0086 — recover the originals from `jj file show srtorqqyvxrl docs/DESIGN.md`)
  and append an "— amended (ADR-0093): the default views ride the schema
  entities" clause to the six defining ones plus 0073 (the ADR-0068 index-line
  precedent). Add ADR-0093's own index line. The open-questions table rows are
  living prose — the new names stand there, no restoration.
- **DESIGN.md glossary table**: merge `db.query`'s two rows and
  `repl.session`'s two rows into one row each covering schema + default view;
  re-key the `command` row to `db.command` and fold the button description
  in. State the convention once above the table: a schema entity is also its
  own default view (link ADR-0093). (`value`, `bitmap`, `db.entity` have no
  duplicate rows — their view descriptions ride the entry docs.)
- **Glossary seams**: fix the two indentation breaks; rewrite each merged
  entry's transition in the db.command pattern ("The default view of X is
  ..."), killing the "a view of an X() value" tautologies at the seams; one
  dedup pass per pair (the db.command schema-para-3/handle overlap is the
  known case; check each pair for doubled ADR citations); fix ui.font's
  three-roles sentence. No behavior: clauses, tests, ids, and counts stay
  byte-identical wherever possible — `cargo test` must stay green.
- **browser.md**: open the Views section with the convention sentence +
  ADR-0093 link, then rewrite the tautological first sentences to lean on it
  (e.g. "a `db.command` morph's value is the command its click executes" —
  the entity is named once, not pun-explained twice per paragraph).
- **WORKPLAN.md**: add the missing landed row as an unsequenced bullet (the
  7.10/8.9 pattern) recording the punning change end to end: the seven
  re-points, the entry merges (529 → 522), the attr re-names, the code sweep,
  goldens re-blessed, ADR-0093. The renamed historical rows (7.25, 7.26
  amendment, 7.31, 8.8, 8.9) stay as renamed — WORKPLAN is living status;
  only the new row carries the story.
- **stdlib.md / testing.md**: light touch only — the mechanical renames read
  correctly there ("the runner sibling of `db.entity`" etc.); fix a sentence
  only if it parses wrong.
- **Out of scope**: any code change, any golden re-bless, any glossary
  clause/test edit, renaming inside ADR bodies beyond the amendment notes,
  and `test.view`.

## Gates

`cargo test` (the drift tests police the glossary and doc examples), `cargo
+nightly fmt` (expect no churn), `npx prettier --check "**/*.md"` (`--write`
for the edited files), and the screenshot suite byte-identical (no
`render-demo --bless`).
