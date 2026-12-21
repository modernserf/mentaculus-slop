# #8b169fa73ac7 — Vocabulary placement sweep

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: ADR-0073
- **Depends on**: — (the namespace migration #451b93c51f44 landed; re-run the namespace backfill lint when the sweep lands)
- **Blocks**: vocabulary coherence

## Task

Sweep the vocabulary placement decided by ADR-0073: the sixty-four ident re-points across the `view`/`morph`/`board`/`screen` families (role machinery under `ui.*`, standard views beside their subjects with the `.view` suffix, `screen.root` → `ui.screen.root`); the four renamed schema entities becoming the `ui.*` subfamily roots, with their `db.schema(db.namespace())` schema markers and namespace nodes added under the landed namespace migration (re-run the namespace backfill lint after the sweep); the roughly one hundred hardcoded vocabulary strings in `src/` (runtime/emit/web — the palette marker, the render/handle attr lookups, the boot singleton, the morph/screen attrs; `demo.*`-prefixed names guarded); the living docs and ADR prose (ADR-0073 itself is exempt — it is the record); and the screenshot goldens re-blessed only where the depiction carries an ident string.
