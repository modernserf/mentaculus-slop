# ADR-0312: Interleaving acceptance, docs, verification level, and closeout

- **Status**: Accepted
- **Date**: 2026-12-21

## Context

ADR-0310 settles the ordered paint seam and ADR-0311 settles section-only paths and mixed-child deltas. The remaining forks are verification and bookkeeping: where the authoring rejection disappears, where the acceptance and equivalence tests land, which documentation sentences must change (and which accepted ADRs receive append-only pointers), how far browser verification goes for a Rust-internal wire change, and how the workstream closes without converting any consumer view to interleaving.

The harness has two sibling rejection tests: `emit.rs`'s `primitives_after_sections_are_rejected` and `reconcile.rs`'s `misordered_children_are_rejected_without_state_changes`. Both pin the authoring constraint that is now lifted. The static emitter delegates to a fresh `Reconciler`, so the actual check lives in the shared resolver; both layers still deserve acceptance coverage for the workstream's contract. The browser client applies protocol messages only through the WASM compositor, so the wire change is exercised by native tests, the rebuilt WASM core, and `web/smoke-node.cjs`; no JS message parser exists to update.

## Decision

### 1. Rejection removal and acceptance tests

The primitives-precede-sections check is removed from the reconciler's resolver (`Resolver::section` in `src/reconcile.rs`); because `emit_tree`/`emit_scene` delegate to a fresh reconciler, both static and incremental emission now accept interleaved trees. The two rejection tests are replaced with acceptance tests in place:

- **`src/emit.rs`** — `primitives_after_sections_are_accepted`: an interleaved tree emits successfully, the ordered `Draw` carries the expected `Child { index }` slot at the painted position, and the compositor paints the later primitive over the earlier child section's subtree (pixel assertion against the actual message log).
- **`src/reconcile.rs`** — an interleaved tree emits cleanly; `interleaving_primitive_crosses_a_section` moves a primitive from before to after a child section and asserts the delta is one replacement `Draw` on the containing section, the child's id is unchanged, and first-emission-plus-delta paints byte-identically to a fresh emission of the final tree; `interleaving_pure_section_permutation_stays_a_reorder` pins `ReorderChildren` with no `Draw` in ordered form; and the compositor/compositor-delta equivalence is checked with an ordered tree mutation so ADR-0097's incremental walk is covered over the ordered form as well as the legacy form.

`src/wire.rs` gains a round-trip pin for `DrawOp::Child { index }` and keeps the old section/draw JSON compatibility tests. The route differential tests (ADR-0311) cover the clause-vs-compositor agreement and painter's-order behavior on interleaved synthetic and fixture trees. All screenshot goldens must remain byte-identical.

### 2. Documentation edits

- **`docs/browser.md`** — the **Composition** paragraph states that within a section, primitives and child sections share one children list in exact painter's order (a primitive after a child section paints over that section's subtree; primitives remain anonymous, capture nothing, and are invisible to routing and focus). The **Ids and deltas** paragraph states the section-only path contract, the ordered `Draw` child-slot representation for interleaved sections, the legacy implicit order for well-ordered emission, and that child-section permutations remain `ReorderChildren` while a primitive crossing is a `Draw`. The demo paragraph drops the old "One authoring constraint: within a section, primitives precede child sections" sentence, noting instead that demo views stay well-ordered in this workstream (interleaving is exercised in fixture/driver tests only here).
- **`mnt/stdlib/ui.mnt`** — `ui.section`'s glossary `db.doc` drops the primitives-precede constraint sentence and states the exact painter's-order semantics; `ui.route.*` docs state the section-only path contract and the section-children filter where their behavior changed. No new section props, capture semantics, or syntax are added.
- **`docs/adr/0010-ui-protocol.md`, `0051-deployment-browser-hosted-core.md`, `0054-view-runtime-morph-presentation.md`, `0067-routing-publication.md`, `0097-incremental-client-paint.md`** — append-only amendment pointers referencing ADRs 0310/0311/0312; accepted prose is not rewritten.
- **`docs/DESIGN.md`** — index rows for ADRs 0310–0312 are added with the ADRs; the closed backlog row for `#9b28019e3007` is removed at closeout.

### 3. Browser verification level and workstream-only rule

Because the protocol change is serde-derived in Rust and the browser shell consumes messages only through the WASM compositor, verification is: native `cargo test` (including the wire round-trip, compositor ordered-walk tests, delta/fresh paint equivalence, and route differential corpus), the full gate list, a rebuild with `./web/build.sh`, and `node web/smoke-node.cjs`. No new browser e2e row is required; existing e2e rows keep passing by construction because well-ordered demo messages are unchanged. No consumer UI conversion lands in this workstream: interleaving is exercised in fixture and driver tests only here, and the two downstream backlog items stay open with landing notes.

### 4. Closeout

`#9b28019e3007`'s backlog file and `docs/DESIGN.md` index row are removed in the closeout slice; `#9ea9e3f075cb` and `#18125cab0e0a` gain short landing notes pointing at the now-available seam while staying open and unstarted. No new deferrals are created by this workstream (none discovered); the charter's status is recorded at merge by `bin/submit-workstream`.

## Consequences

**Easier:** acceptance is pinned at both layers the agreement names, interleaved delta and paint behavior is proven by equivalence tests, and docs stop claiming a constraint the seam no longer enforces.

**Harder:** route clause implementations and their tests must keep the section-only filter discipline; future interleaved consumers can build on the fixture seam and ADRs 0310/0311 rather than re-deciding the protocol.

**Follow-up work:** none minted; the slideshow deck row list and inner-scroll follow-ups remain their own named items.
