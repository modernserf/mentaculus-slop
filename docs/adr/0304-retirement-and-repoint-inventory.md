# ADR-0304: Retirement inventory, re-point sites, and test/golden migration for the entity table

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

[ADR-0303](0303-the-blessed-entity-table.md) promotes the phase-1 table as `db.entity`. Three presentations and their supporting vocabulary must now be removed or re-pointed so no second entity view remains and standard vocabulary names no demo content.

## Decision

### 1. Retirement inventory

Retired outright from `mnt/stdlib/db.mnt`:

- The old read-only `db.entity` render and its measured-column helpers: `db.entity.row_sections` and `db.entity.data_lines` (and their tests).
- The entire `db.entity.editor` family: the view, its render/handle clauses and declared params, `db.entity.editor.add`, `.drag`, `.edit`, `.error`, `.focus`, `.height`, `.key`, `.named`, `.press`, `.reject`, `.reset`, `.rows`, `.rows.of`, `.spelled`, `.submit`, and `db.entity.editor.fixture`.

Retired outright from `mnt/demo.mnt`:

- Every `demo.db.entity.table.*` entry after its rename into `db.entity.*`, including the obsolete `demo.db.entity.table.set`, `.cells`, `.cell_rest`, and `.cell`.
- Every `demo.style.table.*` entry (renamed to `db.entity.style.*`).
- `demo.test.db.entity.table.world` (replaced by `db.entity.fixture`).

### 2. Re-point sites

- **View registry**: `db.entity` stays registered at `ui.view.of(box())`; no `db.entity.editor` registration remains.
- **`demo.morph.edit`**: edits the selected morph with view `db.entity()` and a table-sized frame from the subject's datom count; its test asserts `db.entity()`.
- **`demo.morph.new.value`**: the value-family cascade includes `[value.editor(), db.entity()]`; its view stays `value.editor()`.
- **`demo.morph.new.entity`**: cascade family `[value.editor(), db.entity()]`, view `db.entity()`, stored height for the empty subject (`36.0`), and its workflow test uses `db.entity.add` / `db.entity.edit` / `db.entity.commit` instead of the old editor add/edit/submit steps.
- **`demo.inspector.extension`**: the caught-commit branch matches `db.entity.commit(table)` and records the rejection through `db.entity.reject(table, err)`.
- **`demo.board.entity`**: its entity-form and completed-box specimens are both editable `db.entity` tables; the duplicate old-editor morph over `demo.editors.specimen` retires, leaving one editable table specimen there; the board caption and comment describe the one editable table.
- **`demo.board.drops`**: both table specimens view `db.entity()`; the specimen and demo drop attrs (`demo.drop.*`) stay demo data.
- **`demo.board.schema`**: the `db.entity.editor` specimen re-points to `db.entity()`.
- **`demo.board.morph`**: the source/editor pair over the same morph collapses to one `db.entity()` specimen; the duplicate editor morph retires.
- **`demo.board.view`**: the registry-flip specimen already points at `db.entity()`; comments and docs update to the editable table.
- **Other demo specimens** still viewing `db.entity()` (`demo.board.log`, `.branch`, `.screen`, `.view`, `.value`, etc.) inherit the editable table through the same pun; their captions/comments update where they described a read-only source view.
- **Standard-library docs/tests**: `mnt/stdlib/core.mnt`, `ui.mnt`, and `media.mnt` doc links to `db.entity.editor.*` or the old source-view internals re-point to the surviving standard names (`db.entity`, `db.entity.rows`, `db.entity.drag`); `ui.mnt` prose that cites `db.entity.row_sections` as a precedent describes the local row walk without naming the retired entry.
- **Rust runtime and doc tests**: the inspector edit-flow assertion in `src/runtime.rs` expects `db.entity`; the stale `dbg_dump_insert_attrs` scratch in `src/doc_tests.rs` is retired/replaced with a current-grammar check; the glossary entry-count pin updates deliberately.

### 3. Test migration

The phase-1 executable table suite moves into the standard `db.entity` entry's `test()` attrs and its helper entries' tests in `mnt/stdlib/db.mnt`, using `db.entity.fixture` and standard typed attrs. Demo-level board/specimen tests remain in `mnt/demo.mnt` and exercise the renamed view through the same behavior. Tests for the old read-only source view and the old `db.entity.editor` retire with their vocabulary.

### 4. Goldens

Goldens are re-blessed only where pixels genuinely change. After the `render-demo --bless` audit, exactly nine carriers changed and were re-blessed: `docs/screenshots/demo.board.branch.png`, `demo.board.drops.png`, `demo.board.entity.png`, `demo.board.log.png`, `demo.board.morph.png`, `demo.board.schema.png`, `demo.board.screen.png`, `demo.board.test.png` (the `test.view` topic doc text updated from the retired sibling reference), and `demo.board.view.png`. All other goldens remain byte-identical. The glossary entry count pin moved from 867 to 903 (ADR-0303's promotion/retirement ledger plus `db.entity.fixture`).

## Consequences

**Easier**: every consumer names one entity view and standard vocabulary depends on no demo entry; obsolete helpers have no stale callers; fixture documentation and tests have one taxonomy entry.

**Harder**: every old document/test link to `db.entity.editor` and the source-view internals must be found and updated; board layouts lose a duplicate editor morph and their goldens must be reviewed; stale stored sessions naming retired view ids must be reset/reseeded.

**Follow-up work**: the ADR-0082 rewrite, docs sync, and backlog close are recorded in ADR-0305; no new machinery deferrals were discovered.
