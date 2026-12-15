# ADR-0193: The loader's one basis-ident scan, the single-load golden seam, and the test-performance measurement record

- **Status**: Accepted
- **Date**: 2026-12-15

## Context

Three test-suite costs remained on the triage tree (171.4s parallel wall, 712 tests):

1. **The loader replayed the log per identifier lookup.** `load_glossary_into` called `id_existing`, whose fallback for any name absent from `pending` was `db.entities_by_value(DB_IDENT, …)`, which calls `Db::checkout()` — replaying the entire log into four fresh indexes. Loading `docs/demo.mnt` over a basis carrying faces/demo datoms took 18.9–36.7s; the expanded glossary test attrs and route sweeps inherited that cost per reload.
2. **The golden path double-loaded.** `emit::check_goldens` called `load_disk_machine()` for the manifest, then each `golden_scene` called `template_machine()`, paying two full loads; `emit::tests::tmp_render_font_gallery` did the same.
3. The stale `Cargo.toml` test-profile comment claimed ~18s after the previous optimization, while the measured suite had grown to 171.4s.

[ADR-0087](0087-shared-template-test-machine.md) established the shared template seam; [ADR-0171](0171-the-fixture-machine-seam.md) split the fixture and demo templates. The loader and golden cleanup ride those seams rather than introducing new caches.

## Decision

### Loader resolver: one basis-ident scan, exact precedence preserved

`load_glossary_into` scans the caller's live `checkout` **once** for `db.ident` datoms before pass 1:

- The scan builds `name → [entities in datom order]`, preserving AEVT ascending-entity order so the first entity matches the old `entities_by_value().first()` resolution for duplicate/shadowed names.
- Every basis name that is neither reserved vocabulary nor a core ident (`idents::ALL`) is seeded into `pending` as that first entity. Reserved names still resolve first through `is_reserved`; core names still resolve through `idents::ALL`; file-local pass-1 names still land in `pending` as before. Thus `id_existing`'s precedence is unchanged (reserved → file pending/basis seed → core idents → absent), and its per-lookup `Db::entities_by_value` fallback is removed.
- The reserved-vocabulary registration's `already` check uses the same basis map (`name → entities`, membership of the derived id) instead of a per-head `db.entities_by_value`. No `Db::checkout()` replay remains in the compile path.
- Semantics stay exact: existing `db.ident` records resolve as before; a source `db.id` disagreeing with the recorded id still raises `DbIdMismatch`; duplicate source ids still raise `DbIdCollision`/`AnonymousDbIdCollision`; missing/forbidden ids and anonymous rules are untouched; idempotent reload diff is unchanged. Regression tests pin cross-load existing-ident resolution in both value and attr position, `DbIdMismatch` on a shadowed duplicate with first-entity-wins, and reload idempotence; the existing reload/idempotence suite stays green.
- `load_disk_machine` and the live-session `load_glossary_into` both benefit because the seed reads the checkout they already hold.

### Golden-path machine seam

`golden_scene` now takes the caller's already-cloned session: `fn golden_scene(g: &Golden, mut session: Machine)`. `check_goldens` obtains the manifest from one `template_machine()` clone and passes a fresh `m.clone()` to each golden, preserving ADR-0101's fresh-per-golden isolation and byte-identical output. `render_eyeball` keeps its `load_disk_machine()` for the manifest (production CLI path) and passes a clone to `golden_scene`; `tmp_render_font_gallery` starts from `template_machine()` and clones per scene. No test path calls `load_disk_machine()` twice; `load_disk_machine` stays for CLI and genuinely fresh loads.

### Regression meter and measurement record

- Keep the three existing ignored `bench_*` probes; no new wall-clock assertion is added. Measurements are recorded here and in the `Cargo.toml` test-profile comment, refreshed to the measured steady state.
- Isolated timings are from the test-profile binary with `--exact` (process wall, including startup); full-suite wall is without `--report-time` to avoid parallel contention inflation.

**Before (triage, 10 logical CPUs, test profile `opt-level = 3`):** full suite 171.4s parallel wall (712 tests; sum of per-test durations 769s). Isolated/selected: `demo_data_seeds_once_and_forks_skip_loudly` 119s; `demo_view_trees_conform` 61.9s; `glossary_test_attrs_pass` ~11.2s after only the loader fix; template init 10–15s; demo pass-2 compile 10.4–36.7s depending on basis size; `check_goldens` 2 loads.

**After (loader scan + Arc task views + golden seam):**

- Full suite (715 tests: 712 passed, 3 ignored): **9.18s parallel wall; 19.64s serial (`--test-threads=1`)**.
- Isolated process wall: `glossary_test_attrs_pass` 1.40s; `demo_data_seeds_once_and_forks_skip_loudly` 0.18s; `durable_reload_log_serializes` 0.18s; `stale_vocabulary_re_lands_and_boot_repair_defaults_the_origin` 0.10s; `demo_view_trees_conform` 4.26s; `synthetic_trees_conform` 1.33s; `wave2_demo_trees_conform` 0.37s; `screenshot_goldens_match` 1.06s; `tmp_render_font_gallery` 0.21s.
- Goldens remain byte-identical (`screenshot_goldens_match` green); the one-load template init after the loader scan is sub-second.

**Deferred follow-up:** adjacent scheduler clone costs (choicepoint vectors, predicates, task predicates) and broader interpreter IR/work are not folded in; a dormant backlog item names the reopen trigger, and the existing dormant bytecode-compiler item owns IR caching.

## Consequences

**Easier:**

- Template/demo loads, the glossary test runner, route sweeps, and golden checks no longer pay log replay per identifier or duplicate disk loads. The suite's serial floor is ~20s and parallel wall ~9s at this corpus size, with the remaining time genuine interpreter work.
- The loader's resolution contract is one documented scan plus the unchanged precedence chain; tests pin the shadow/fork rules.

**Harder:**

- Duplicate/shadowed `db.ident` behavior is intentionally first-entity-in-AEVT-order; anyone assuming a unique ident per name in a compiled basis must keep that rule in mind (the loader refuses source disagreements as before).
- `golden_scene` callers must pass a fresh machine (template clone) to preserve ADR-0101; the signature makes that supply explicit instead of hiding a load inside.
- Future basis changes must not reintroduce a `Db::checkout()` fallback into the loader compile path.

**Follow-up work:**

- Dormant backlog item for scheduler clone costs beyond view sharing, with a reopen trigger.
- `Cargo.toml` test-profile comment refreshed; `docs/testing.md` note on the single-load golden seam.
- Append-only amendment pointers on ADR-0064 (view representation) and ADR-0087 (golden seam extension).
