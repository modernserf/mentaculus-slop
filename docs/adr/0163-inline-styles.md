# ADR-0163: Inline styles — the style slot's props-map form, and content-keyed resource identity

- **Status**: Accepted
- **Date**: 2026-12-12

## Context

A primitive's style slot (`ui.text.style`, `ui.line.style`, `ui.rect.style`) has always been a **ref to a stored style entity**, and `src/reconcile.rs` resolves it through `ref_id` — the strictest form. `style_uncached` then requires the target to declare one of the three `ui.*.style` schemas and decodes its datoms.

That is the right default — a shared, theme-resolved, editable style is the recommended form — but it is the only form, and it makes some presentations impossible. The forcing case is the color view (ADR-0166): a `color` value is a value, not an entity, and a render is a pure read (ADR-0054), so the scene cannot mint the style entity that turning a color into pixels requires. The same pressure shows elsewhere: `ui.style.background` exists solely because the driver needed a fill-only style at a rect (ADR-0100), and every literal fill a demo wants costs another stored entity that no one asked to name.

Two smaller gaps ride along:

- **The constructor is the only shared thing, and it is spelled three times inline in one function.** An inline spelling that decoded through _different_ code would drift from the stored spelling on every default (face → the app instance, size → 16, color → foreground, flags empty).
- **The resource table is keyed by entity.** `ShadowRes.entity` is what keeps a resource's protocol id stable across emissions, and `Walk::refresh` re-uses a row's id when its content is unchanged. An inline style has no entity to key by, and a render may not mint a `uuid` (determinism, ADR-0054).

The grammar needs no work: nested map literals already parse from any expression position (`src/parser.rs` reaches `parse_brace` from any expression), so `ui.rect.style() => {ui.style.fill_color() => c}` is already a well-formed element value. No sugar is introduced — a bare color is not a fill-only style, and there is no new style constructor.

## Decision

### 1. The style slot is a union: a stored-style ref, or a props map

The style slot of `ui.text`, `ui.line`, and `ui.rect` accepts either form. A ref resolves exactly as before; a map is an **inline style** carrying that family's `ui.style.*` attrs, the same map shape the primitives' own props already use. The family is the slot attr's own ident — `ui.text.style`, `ui.line.style`, `ui.rect.style` are simultaneously the attr, the schema, and (since ADR-0093) the view — so nothing new names the family.

Styles stay **entities by default**. The inline map is the escape hatch for computed and one-off styling; the shared, stored, theme-resolved style entity remains the recommended form, and no demo style entity is migrated.

### 2. One style constructor over an attribute source

`style_uncached` splits into a single constructor (`Resolver::style_of`) over an attribute source: the entity's datoms, or an inline props map. Every attribute read and every default goes through that one function, so the two spellings cannot diverge. The entity path is behavior-preserving down to the byte (every golden stays identical).

### 3. Identity is content-keyed — candidate (a)

Of the three candidates considered, the **content-keyed** one is chosen:

- **(a) content-keyed** — _chosen_. The resource table's key generalizes: an entity row is keyed by its entity (unchanged), an inline row by its content. Identical contents share one row and one protocol id; a content change is a different resource.
- (b) positional — ids keyed by owning section plus op index, stored in the shadow section. It buys in-place re-upload at per-op id bookkeeping and reorder questions. Rejected.
- (c) inline on the draw op — the wire's style slot becomes `Id | Inline(Style)`. It needs no ids at all but rides style bytes on every emission and grows a compositor and raster-cache case. Rejected.

The constraints the choice had to meet:

- **Determinism.** No `uuid.now`, no hashing, no iteration-order dependence. Inline ids come from the emission's own monotonic counter, minted during the walk in tree order on first use — the same counter and the same order the sections use.
- **The fresh-reconciler-equals-static-emitter criterion holds structurally.** `emit_fresh` _is_ a fresh reconciler's first emission (one walk, not two), so parity is not a coincidence to be tested but a property of there being one implementation. The delta tests still assert paint-equality against a fresh emission of the final tree, inline styles included.
- **No hashing.** `Resource` carries floats and cannot be hashed. The content rows are a small vector compared by exact equality; the entity rows keep their `HashMap<Uuid, _>` (a u64 compare per lookup), so the hot path — the glyph bitmaps of a face — does not degrade.
- **Bounded growth.** A per-emission sweep drops the content rows the scene no longer carries, so memory is a function of the scene, not of how many style spellings it has ever worn. Entity rows are never swept: they are bounded by the database, and their stability across scenes is the feature (a style reused after a scene change re-uploads in place rather than churning a fresh id).
- **In-place re-upload posture.** An edited style entity still re-uploads over its stable id without redrawing the sections that name it. An inline style has no identity to hold onto, so a content change is a _different_ resource — see the damage rule.
- **The compositor does not change at all**, and neither does the wire: `Message::UploadStyle(Id, Style)` and `DrawOp::{Text,Line,Rect}.style: Id` are untouched.

### 4. The damage rule for a changed inline style

Under content keying, an inline style whose content changes in place (same tree position, same view code, different color) mints a **fresh id**: the style uploads under a new id and the owning section's op list re-emits, because the ops name a different style id. This is the asymmetry with the entity path, accepted deliberately and recorded in `docs/browser.md`'s primitives invariant: an inline style is bytes, not a thing — there is no identity to hold a re-upload onto, and inventing one (candidate b) costs per-op id bookkeeping to buy back a correctness-neutral optimization for the spelling the design actively recommends against.

### 5. The inline map is validated against the family's declared attr set

The entity path is protected by schema membership; an inline map has no schema to check against, and `prop` deliberately ignores keys it does not recognize (`src/emit.rs`), so a typo would vanish silently. The inline path therefore validates every key against the family schema's `db.schema.attr` list before decoding, and a failure names the offending attr and the legal set — a recorded attr of another family by name (`ui.text.position`), an unrecorded name (a typo, whose uuid derives but which has no `db.ident`) as such. A key with no value is rejected too.

**Where the error lands, honestly**: it is an **emission rejection**, not a per-morph containment. Resolution runs before any emission state changes, so the previous scene stands and the error surfaces with the offending attr named; the per-morph containment (ADR-0054 decision 7) covers _render_ failures per frame, which is a different seam — the resolver walks one tree and does not know where one morph's frame ends. Reaching per-morph containment would mean resolving each frame subtree independently, a restructure this capability does not pay for. An inline-style typo therefore degrades like every other decode error in a view's tree (a dangling font face, a malformed bitmap), not like a thrown render.

### 6. The inline path shares the defaults literally

The constructor does: face → the app instance (ADR-0078 decision 4), size → 16, color → foreground, flags → empty. Sharing them is the point of decision 2 — the two spellings are one decode, so a default can only move once.

## Consequences

- A `color` value can be rendered at a rect with no stored entity to mint, which is what ADR-0166's color view needs.
- One-off and computed styling no longer costs a stored entity; the demo's nine style entities stay, the gallery depicting both spellings as twins.
- The resolver gains a second resource table and a per-emission sweep; the entity table, the compositor, and the wire are untouched. The two tables do not share rows: an entity style and an inline style of identical content upload under two ids (the twin exhibit in the gallery paints exactly that), because the entity row's identity is what lets a later edit re-upload in place — deduplicating across the key kinds would trade that for a byte saving nobody asked for.
- An inline style edit redraws its section where an entity style edit would not — stated in the primitives invariant rather than papered over.
- The style family's attr set is now read at resolve time for the inline path; a family that forgets a `db.schema.attr` datom makes that attr unusable inline, loudly.
- `ui.rect.style`'s slot is no longer harmlessly strict: a value that is neither a ref nor a map is rejected with a decode error rather than silently failing the ref read.
