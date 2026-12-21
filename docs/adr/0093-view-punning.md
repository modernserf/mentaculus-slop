# ADR-0093: Default view punning — a schema entity is its own default view

- **Status**: Accepted
- **Date**: 2026-12-07

## Context

ADR-0073 named every standard view beside its subject with the `.view` suffix: `db.command.view`, `db.query.view`, `db.entity.view`, `repl.session.view`, `bitmap.view` (ADR-0075), `value.view` (ADR-0077), `ui.font`/`ui.font.instance`'s views (ADR-0078), and `test.view`. The rule bought name-legibility for ADR-0054's type-compatibility handshake, but the default views accumulated a tax the suffix never paid for:

- One extra glossary entry and one extra pinned id per view — eight entities that existed only to be the presentation of a schema entity that was already there.
- The view's extra-data attrs sat one namespace deeper than their subject's data: `db.command.view.label`, `bitmap.view.scale`, `db.query.view.filter` — the picker, the docs, and the view-registry stamps all paying the extra hop.
- The doc surface doubled: every merged pair of entries said the same thing twice, once about the value and once about the view of the value.

The pun already had a precedent inside the vocabulary: ADR-0060 stored queries by punning the `db.query` ident — one ident as both the ADR-0021 planned unit and the stored-query schema, roles disambiguated by arity and position (the `ui.event` convention). ADR-0073 itself noted the anomaly: `ui.doc.view` was a function in a role family, not a suffixed entity.

## Decision

**The default views ride their schema entities.** The seven default views (`db.entity`, `db.command`, `db.query`, `repl.session`, `bitmap`, `value`, and the `ui.font`/`ui.font.instance` pair) re-point onto the schema entities they present; the view entities' glossary entries merge into their schemas' entries and the view entities' pinned ids retire. A schema entity is a member of `db.schema(ui.view())`, carries its `ui.view.render`/`ui.view.handle` clauses, and stamps its `ui.view.of` declaration — one ident, many roles.

- **`test.view` stays.** `test` is an attr, not a schema — there is no entity to pun; the test runner's view keeps its own name and entry.
- **View extra-data attrs move into the schema namespace**: `db.command.label`, `bitmap.scale`, `db.query.filter`/`db.query.limit`/`db.query.label`/`db.query.select`, `repl.session.cell`, `ui.font.zoom1`. The ADR-0054 extra-data model (ADR-0080's declared params) is unchanged — the attrs just live one hop shallower.
- **Disambiguation is the accumulated convention, not new machinery**: one ident covers several roles, and each reading is the one that consumes the datom — the `db.schema(ui)` membership datom is the family-schema reading, the `db.schema(ui.view())` membership datom the view reading, and the call form the vocabulary reading (the `ui.event` arity/position convention generalized: ADR-0052's 0-item case box vs. delivered payload, ADR-0060's arity-and-position pun). The reserved id space and the ident table need no changes; the roles share the ident they already share.
- **ADR-0073's naming rule is amended, not rewritten**: the `.view` suffix remains the rule for views that are _not_ a subject's default (the doc view's layout function, future secondary presentations); the default view of a schema entity is the entity itself. `test.view` is the shape the suffix still names — a view whose subject family has no schema entity to merge with.

Implementation is the landed stack (WORKPLAN, the unsequenced view-punning row): the glossary merges (529 → 522 entries), the attr re-names, the code sweep over `src/` and `docs/demo.mnt`, and the screenshot goldens re-blessed where the depiction carries an ident string.

## Consequences

**Easier**: the glossary is eight entries and eight pinned ids lighter, and stays so as default views accumulate — a new schema entity with a standard presentation needs no second entry; the extra-data namespaces shrink one hop (`bitmap.scale`, not `bitmap.view.scale`); the doc surface says the value story and the view story in one place; the view-registry scan (ADR-0086) reads schema membership directly.

**Harder**: the ident table's one-name-one-thing reading weakens to one-name-many-roles — a reader must know which datom kind they are looking at to know which role an ident plays (the price ADR-0060 already accepted for stored queries); retired view-entity ids break any stored demo data or log that referenced them (the seed-once re-seed covers the demo; no stored session predates the change); ADR texts written before the change still name the `.view`-era entities — they are records and stand as written, with amendment notes pointing here.

**Follow-up work**: none mechanical. Secondary views (a view beyond the default for a schema that has one) would take a name under the subject family — the ADR-0073 suffix rule as it stands — and whether they ever earn their own entities is the same second-consumer discipline the standard views already follow.

**Amended 2026-12-16 (ADR-0200)**: `db.doc.view` follows the non-default `.view` suffix rule (the doc browser is not a schema entity's own default view; `db.doc` stays an attr-only schema), while `ui.doc.view` stays the layout function.

> **Amendment (2026-12-21, [ADR-0303](0303-the-blessed-entity-table.md)/[ADR-0304](0304-retirement-and-repoint-inventory.md)):** the editable entity table is blessed as the standard `db.entity` view; the old read-only `db.entity` source render and its `db.entity.row_sections`/`db.entity.data_lines` helpers, the `db.entity.editor` family, `demo.db.entity.table`/`demo.style.table`, and the old entity fixture/world are retired and re-pointed. This record keeps its text as history; living behavior follows ADR-0303, ADR-0304, and the rewritten [ADR-0082](0082-basic-editors.md).
