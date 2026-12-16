# The Mentaculus Database

## Purpose

The database is the single source of mutable state in Mentaculus. Persistent data is accessed through it, Datalog-style. All mutable state — application data, and source code itself — lives here. The language never mutates values; it issues commands that produce transactions against this store.

## Core Concepts

### EAVT Log

- The database is a **transaction log** with index views over it. The log is kept in **TEAV order** — transaction, then entity, attribute, value, with the op as the final tiebreak (`Assert` < `Retract`) — so a transaction's datoms are contiguous and per-transaction replay is well-defined; the indexes re-key the same datoms as projections (EAVT/AEVT/AVET/VAET), each with its own key order.
- **Indexes are checkout-local.** `Db` holds the log only; a **checkout** (`Checkout` in `src/db.rs`) is a materialized index view over a single basis (see [Commits and branches](#commits-and-branches)). Materializing the default checkout replays the log transaction by transaction through the same application path incremental commits take, so per-transaction application and full-log replay produce identical views.
- A **datom** — the unit of stored fact — has the shape `(assert|retract, transaction, entity, attribute, value)`. The op records whether the fact was asserted or retracted; the transaction field names the transaction that produced it.
- **Transaction ids are UUIDv7** (see [Ids](#ids)), so log order ≈ time order. This is a convenience, not a guarantee: id order is approximate under clock skew and is never treated as causal order.
- It is common for attributes to have **multiple values** (cardinality-many).
- **Lots but not all** historical data is kept — partial history retention, with the liveness policy as an open question. Retention follows **per-branch reachability**: a datom is retained if its transaction is reachable from any live ref (branch, tag, open checkout basis); GC collects transactions unreachable from all refs. See [Commits and branches](#commits-and-branches) and backlog item [#cc11059e7ad9](backlog/cc11059e7ad9-retention-liveness.md).
- The glossary (`docs/glossary.mnt`) is itself loaded into a database as ordinary datoms by the loader in `src/glossary.rs`: one `db.ident` datom per newly minted entity plus each entry's attr datoms, in a single transaction. Clause items — an anonymous clause as the `predicate` attr, a named clause as the attr its head names (`test()::`, language.md § Glossary entry format) — compile to the documented `clause(params, predicates)` box value with clause-scoped fresh variables. Comprehensions inside clause items compile per their desugaring (ADR-0014): the collect call hoists as a preceding stored predicate, a fresh unnamed output var spliced into the argument slot, the inline clause stored as a `clause` value. Anonymous entries ([ADR-0109](adr/0109-anonymous-entries.md)) load through the same two passes with nothing named: the `db.id` is required and pinned against the same collision ledger, no `db.ident` datom is emitted — the entity is referenced by lookup (query over its attrs, VAET) and never by name — and reload keys on the pinned id, replacing the entity's attrs in one transaction (the ADR-0048 `:load` discipline verbatim; an anonymous entry never mints at load). Because the glossary and demo load into one machine but each loader's collision ledger is per call, `src/glossary.rs`'s `sources_loaded_together_have_disjoint_db_ids` drift test checks their pinned ids together.

### Commits and branches

The transaction log is a **DAG**, not a linear sequence (ADR-0008):

- A **commit** is an entity holding a set of transaction ids, commit metadata (message, tags, timestamps), and parent commit references.
- A **branch** is a named reference to a commit; a **basis** is the small set of commits whose union defines a working state. A **checkout** is a materialized index view over a basis.
- The log remains the complete, lossless source of truth: any basis's view is recomputable from it, so the cost of an additional checkout is proportional to the divergence between bases, not to shared history. No separate Merkle tree is needed for v1 — the log's transaction ids play the content-addressing role.
- Transaction validity is **path-relative**: constraints (`db.constraint.unique`, `db.constraint.one`) are enforced against the basis state a transaction commits to, and every query takes an implicit branch/basis argument (`as-of` generalized to a DAG point). Merge semantics are decided (ADR-0043): a basis's state at a two-parent commit is computed pointwise from its parent states (the union view), a merge commit names a union basis with two parents, and the engine never chooses — conflicts are exactly the union state's constraint violations, resolved by explicit datoms carried in the merge transaction.

### Ids

Ids are **UUIDv7** (RFC 9562): time-ordered UUIDs whose collision-freedom needs no coordination between nodes or processes. Transaction ids use the same scheme, which is what makes log order approximate time order. Every stored id — entity, attribute, and transaction — is itself usable as a uuid value: a uuid value is a 0-item box whose tag is the uuid ([ADR-0019](adr/0019-uuid-values.md), [stdlib.md](stdlib.md) "Uuids").

Accepted trade-offs, stated so they are not rediscovered as surprises:

- **Ordering is approximate.** UUIDv7 orders by embedding a timestamp, so clock skew across writers makes id order drift from true creation order. Id order is never treated as causal order; causality comes from transaction structure.
- **Ids leak creation time.** The timestamp is in the id. This is accepted — arguably a feature, since it makes debugging and rough dating free.
- **Ids are 16 bytes**, versus Datomic's packed ~63-bit ids, making index keys roughly 2× larger. Accepted at Mentaculus's scale.

### Values and groundness

Stored values use the language's value taxonomy — primitives (`int`, `float`, `string`, `bytes`), plus `box`, `map`, and database entities (see [language.md](language.md)).

**Storage admits only ground values: no bindable (id-less) variable ever appears stored.** Binding happens in the query/execution layer, and every variable must materialize before assert — a transaction never contains an unbound var. An id-carrying variable reference is a ground, storable value naming a variable slot (equal ids are the same logical variable). Stored varrefs live in a **disjoint id space** from live variables (the loader's per-clause-compile numbering sets the high bit; ADR-0059 decision 5), so data-side unification — `db.datom` row unification, `=`, the occurs check — can never alias a stored varref with a running task's variable. This ground-before-assert invariant is what makes ground values safe as map keys and index keys: a stored value is always a fully concrete datum that can be ordered, hashed, and compared.

Because values are index keys, the database requires a **defined total order across all stored values** — type-tag-first ordering (compare type tags before payloads, so values of different types have a fixed relative order), with a specified placement for `NaN` (IEEE `totalOrder`-style: NaN ordered consistently rather than incomparably). Note this is a known Rust trap: the derived `Ord` on a `Float`-containing enum is partial and inconsistent for NaN, so the ordering must be implemented explicitly, not derived. See the `value` glossary entry's total-ordering claim.

### Index membership policy

The indexes are **EAVT / AEVT / AVET / VAET** — the same datoms keyed in different orders:

- **EAVT** (entity→attribute→value): enumerate everything known about an entity. On for **all attrs**.
- **AEVT** (attribute→entity→value): the query-planning workhorse — enumerate entities by attribute. On for **all attrs**.
- **AVET** (attribute→value→entity): value lookup. **Opt-in** per attr via `db.index(db.index.avet())`, and **automatically enabled** by `db.constraint(db.constraint.unique())` (see [Types](#types)).
- **VAET** (value→entity): reverse lookup, exists only for ref values. A **ref value** is a 0-item box whose tag is the referenced id — the uuid-value shape ([ADR-0019](adr/0019-uuid-values.md)); every 0-item box indexes into VAET. This is the accepted prototype convention: shape is ambiguous by design (an empty list box reads as a ref), and ADR-0019 states that ambiguity plainly.

AVET is opt-in for concrete reasons, not cargo-culted from Datomic:

- AVET keys on the value, so large values bloat keys and hurt B-tree fanout.
- Low-cardinality attributes collapse into huge posting lists, where AVET is useless.
- Every index is write amplification per datom; unused indexes are pure cost.

Membership is evaluated **per transaction**: a transaction's own `db.index` / `db.constraint` datoms take effect before its data datoms apply, so a transaction that declares `db.index(db.index.avet())` on an attr and first uses it is indexed from that transaction on. AVET additionally **retro-indexes on declaration** ([ADR-0039](adr/0039-avet-retro-indexing.md)): the transition into AVET-declared copies the attr's existing datoms into the view (the AEVT range on `(a)`), and the transition out purges them — AVET membership is a pointwise function of the basis, `AVET(B) = { (e, a, v, t) ∈ B : a is AVET-declared at B }`, not replay-accumulated state. The backfill costs O(datoms on the attr) once per declaration transaction, per checkout replaying across it. In the prototype (`src/db.rs`) all four projections are maintained per checkout — EAVT/AEVT for every datom, AVET per the opt-in policy above, VAET per the ref-value convention. (Prototype note: the backfill/purge seam is decided here and recorded for implementation in `Checkout::apply`.)

**Constraints are not indexes.** `db.constraint.one()` — enforced by explicit retraction (ADR-0009): a transaction asserting a new value carries the retract of the old, verified against the basis at commit; EAVT already provides attribute⇒value for an entity, so no dedicated index is needed — and `db.constraint.unique` (enforced by lookup-before-commit via AVET — complete over the attr's values, since AVET retro-indexes on declaration (ADR-0039); a `unique` declaration constrains future writes and does not retroactively fail over pre-existing duplicates) are integrity constraints enforced at transaction boundaries. See [Types](#types).

### Queries

- The database owns the **planned datom-pattern query interface** (ADR-0021) — the middle of a three-layer split. The low-level index API (the `Checkout` lookups: `attr_values`, `entities_with`, `entities_by_value`) stays engine-internal; the planned pattern interface is its language surface; the high-level vocabulary (entity→map readers, filters) is ordinary user-space clauses over the planned primitives.
- **Pattern predicate** `db.datom(e, a, v)` matches datoms of the checkout's basis view (retracted datoms absent); the engine selects the index per call from the binding shape, completed to all eight shapes — all three bound: EAVT membership probe; attribute and value bound: AVET when the attr declares it (a `unique` constraint counts), else an AEVT range plus value filter; entity and attribute bound: an EAVT range on the (entity, attribute) prefix; attribute only: an AEVT range; entity bound: an EAVT range on the entity prefix; value only or nothing bound: a scan (a VAET arm for ref values is a possible future refinement, not implemented). Solutions stream in index order — deterministic, since stored values have a total order — one per stored datom: a value asserted in two transactions without an intervening retract matches twice, adjacent in every projection's order (tx is the final key component). Slots are fully-ground-or-free; a partially-ground value term cannot drive a B-tree range, so it plans as a free slot and unifies per solution (ordinary unification). The attribute slot is the attr uuid — `db.ident` resolution happens at the caller. Unknown attrs and plain misses alike yield zero solutions: fail, never an error. The attribute+value shape is complete over the attr's values — AVET retro-indexes on declaration (ADR-0039), so pre-declaration datoms are visible.
- **Attr-headed form** `db.datom(p)` ([ADR-0120](adr/0120-attr-headed-datom-patterns.md); mechanism: [ADR-0121](adr/0121-attr-pattern-head-validation.md)): when `p` is a box whose head ident resolves to a recorded attr, the call reads entity-first, value-last and lowers to the identical three-arg call — `db.datom(ui.morph.size(m, size(w, h)))` ≡ `db.datom(m, ui.morph.size(), size(w, h))`, `db.datom(ui.morph.size(m))` ≡ `db.datom(m, ui.morph.size(), _)`, and `db.datom(width())` ≡ `db.datom(_, width(), _)` (the AEVT enumeration shape). Slot count 0–2; the attr reading applies to the outermost head only, never to the slots. The head must resolve at load — an unknown or non-attr ident, or a variable head, is a load error; the head-wildcard shapes stay on `db.datom/3`, which is unchanged. Planning is untouched: both spellings are the same call.
- **Row read** `db.pull(entity, [pattern, ...])` ([ADR-0123](adr/0123-datom-pull.md); as DB-resident clauses per [ADR-0125](adr/0125-db-pull-clauses.md)): one entity's attrs read as a struct — the members are attr-headed patterns with the entity slot elided, the first argument supplying it for every member, read as the members' successive `db.datom/3` calls in written order (programmer-ordered, never planner-permuted: with the entity bound every member is an `(e, a)` prefix probe, nothing to optimize). Member shapes: the one-slot value pattern is the core, the zero-slot form the `(e, a)` presence probe; a two-slot member — an explicit entity inside the member — matches no clause, so the pull fails, mixed-entity groups staying on `db.datom/1` and `db.query`. Strict and ordinary: absence of any member fails the whole predicate (consumed by control flow, never a throw); optional reads stay on `try` + `db.datom/1`; a multi-valued member is a generator — one solution per datom, in index order. The entity slot is an ordinary pattern: a variable entity unifies across the members, the constrained-enumeration reading, never special-cased. The pattern list is an ordinary list value — computed lists admitted, the members' variables unifying through the caller's scope. Member heads ride `db.datom/3`'s fail-never reading: the head is used as the attr directly, so an unknown or non-attr ident yields zero solutions — silent today, loud validation deferred (ADR-0125's pinned baseline). One position only — never a `db.query` member shape, where the unit-entry validation throws `does_not_exist`. The call box is a stored value like any predicate call: clause values carry it verbatim, dispatch resolves it against the entry's clauses. The read family's division of labor: `db.datom/3` for the head-wildcard shapes, `db.datom/1` for the single fact with a bound attr, `db.pull` for the same-entity group — attr-headed when the attr is bound and the read is one fact, the pull when one entity's attrs cluster.
- **Planned unit** `db.query(out, [pattern, ...])` succeeds once per solution of the conjunction, `out` bound to the variable bindings (ADR-0006 argument order, output first). Evaluated against one checkout, the unit is pure — so the planner may permute its patterns for selectivity, subject to one placement rule: filter patterns (pointwise-builtin boxes over bindings, ADR-0041) must be placed after the patterns that bind their variables. **This is the only place reordering happens**: clause-body predicate order is observable (effects interleave; `list.collect` preserves input order), so no planner ever reorders it. Negation and aggregation are not patterns — they compose in user space (ADR-0041).
- `db.query`'s solution order is **planner-deterministic** — same query and same checkout give the same plan and the same order — but not programmer-predictable; callers wanting a specific order sort afterwards.
- Patterns are ordinary boxes: no new concrete syntax, so nothing here waits on the notation question (#2). One exception, decided after notation resolved ([ADR-0120](adr/0120-attr-headed-datom-patterns.md); mechanism: [ADR-0121](adr/0121-attr-pattern-head-validation.md)): a pattern list member whose box head resolves to a recorded attr reads as an attr-headed datom pattern — `db.query(out, [ui.morph.size(m, s), ui.morph.position(m, p)])` — lowered to the same `db.datom/3` calls; filter-pattern disambiguation (ADR-0041) is static at lowering (attr resolution wins), while members that are not datom patterns ride the unit-entry validation. The sugar never reaches storage — clause values and `db.tx.command` stamps carry only the canonical shapes (the splat/comprehension discipline). A _stored_ query stays ground through the id-carrying variable-reference convention ([Values and groundness](#values-and-groundness)).
- **No Datalog evaluator**: the engine plans primitive patterns only; joins and recursion across user clauses come from the existing predicate machinery. Engine-internal query consumers — `db.constraint.unique` lookup-before-commit, `db.schema.attr_required` member scans (ADR-0020), `db.ident` resolution, the bytecode-cache lookup (ADR-0007) — share the same machinery.
- The planning unit is deliberately smaller than Datomic's `q`: predicate ordering is observable in a language with effects and input-order collection, so no planner ever reorders a clause body (see the invariant below). Datomic, DataScript, and Datahike all ship the query engine in the library, and the ownership call follows them — but scoped to what purity actually permits.
- **Stored queries** (ADR-0060) are the high layer's value form: the `db.query` ident is punned — the builtin planned unit and, on the same entity, the schema of stored query heads (`db.schema(db.schema())` + `db.schema.attr_required(db.query.rows())`; one reserved id, roles disambiguated by arity and position). A query value is a box headed by a member whose pure `db.query.rows` clause — parameters are the leading row slot plus the box's items — succeeds once per result row, over the full read vocabulary; `db.query.run(rows, q)` applies it and collects the solutions (zero solutions an empty result, many the point; evaluation-deterministic order, sort afterwards). Liveness needs no query machinery: the render loop re-runs every presented view per quiescent batch, so a query morph re-answers its question after every transaction; incremental maintenance stays the later optimization (backlog item [#db8d120f0a4d](backlog/db8d120f0a4d-engine-visible-stored-queries.md)).

### Ident

- `db.ident` is an attribute that maps **human-readable names to database ids**.
- When writing a box in a code editor, you write the `db.ident`; it is stored as the id.
- Implication for refactoring: renames are metadata edits (repoint the ident), not code rewrites.
- **Prototype realization** ([ADR-0023](adr/0023-ident-resolution.md)): the session ident table is a bidirectional projection of the committed `db.ident` datoms — written names resolve through its forward map (an unrecorded name falls back to its UUIDv5 derivation), the reserved vocabulary stays pinned to its derivation, and re-points/retractions re-sync at each session mutation point (last-writer-wins per name in-session; the boot/`:load` sync walks order by entity — ADR-0023(d)).
- **Namespaces** ([ADR-0047](adr/0047-namespaces.md)): dotted names are a naming convention, not modules — resolution stays flat (the record for `foo.bar.baz` is one string), and structure is data: members carry `db.namespace(parent)`, a ref value reverse-enumerable through VAET and coherence-checked against the ident string, and one constraint — `db.constraint.namespace()` — requires every proper prefix of an asserted or re-pointed ident record to be a recorded ident, verified batch-local at commit (loader/validator-enforced until the constraint machinery lands). `db.ident` declares AVET as the constraint's lookup substrate (the high-cardinality-string AVET use alongside `db.bytecode.source`).

### Labels

- `db.label` is an **optional universal display attribute** — a card-one string naming an entity for humans ([ADR-0189](adr/0189-db-label-vocabulary.md)). It is not identity: labels may collide, are never resolved by name, and carry no uniqueness constraint, requiredness, namespace semantics, or AVET index. `db.ident` stays the exclusive code-facing resolution symbol and `db.doc` stays prose.
- **The helper family is total and output-first** (glossary entries with executable tests): `db.label_of(s, e)` binds the effective display name — stored `db.label` → `db.ident` → `string.render(e)`; `db.ident_of(s, e)` binds the code-facing name — `db.ident` → `string.render(e)`; and `db.qualified_label(s, e)` emits `"<label> - <ident>"` when a non-empty label and a distinct ident are both present, falling back to `db.label_of` otherwise (label equal to ident reads once; empty label reads as the ident). Qualification is opt-in, never baked into `db.label_of`, and automatic collision-aware display waits for a concrete list surface.
- **Document mentions stay code-facing.** Label-less `text.link` entity mentions synthesize from `db.ident`; human-facing UI surfaces display `db.label` (or through the command view's `db.command.label_of`, which reads the morph's `db.label` else the command head's `db.label_of`). The demo's inspector keeps its own `"?"` absence text and `demo.create.row_label` stays domain-specific.
- **Migration**: `db.command.label` and `fixture.board.label` retired into `db.label`, and `demo.board.label` migrated off every board (its entity survives in the demo only as the editors-gallery specimen's third attr, preserving the golden's rendered row); `db.query.label` is a per-row display clause and stays. Source-seeded demo and fixture data carry `db.label`, and the boot freshness probes re-land old logs once; retired-attr datoms stay in the append-only log as stale, unread facts (a hard reset is the clean path).

### Types

Data integrity is preserved with **schema**, **attr**, **index membership**, and **constraints**. Indexes and constraints are distinct things:

- **Indexes** are EAVT / AEVT / AVET / VAET — the same datoms keyed in different orders (see [Index membership policy](#index-membership-policy)).
- **Constraints** are integrity rules enforced at transaction boundaries: `db.constraint.one()` — at most one value per attr, enforced by explicit retraction (ADR-0009; a transaction asserting a new value carries the retract of the old, verified at commit; EAVT already provides attribute⇒value for an entity, so no dedicated index is needed) — and `db.constraint.unique()` — no two entities may carry the same value, enforced by lookup-before-commit via AVET (so `unique` implies AVET membership). Constraints are **entities** — members of the `db.constraint` schema, attached to an attr by the attr's `db.constraint` values: `db.constraint(db.constraint.unique())`.
- **Requiredness** is the "at least one" dual of `db.constraint.one`'s "at most one", declared **per schema** rather than per attr: `db.schema.attr_required(color.background())` on a schema entity requires every member to carry at least one value of the attr ([ADR-0020](adr/0020-schema-attr-required.md)). Enforcement is post-tx and transitive through `db.schema.extends`; batch-local by default, with a whole-member scan when a transaction reshapes requiredness or the extends graph, so a declaration that strands existing members fails at declaration time. Requiredness is not a `db.constraint` value — it rides the schema machinery (`db.schema`, `db.schema.extends`), and `AttrMeta` carries no `required` flag.
- An **attr** defines the valid types of its value (`db.attr.type`), which indexes its values join (`db.index` — a plain membership declaration per index kind, not a constraint), and its constraints (`db.constraint`).
- A **schema** defines a set of attrs that must be present in an entity.
- An entity can satisfy **multiple schemas, or none**.

#### Type expressions are data

A **type expression** is a declarative value — data, not a program — drawn from a closed grammar:

- **Primitive refs**: `int()`, `float()`, `string()`, `bytes()`.
- **`value()`** — the top type ("any"): every value conforms to it.
- **Schema refs**: `color()`, `pattern()`, `ui.primitive()` — a schema used in type position. A schema whose members carry type variables may be parameterized: `ll(t)` matches an entity whose membership datom names `ll` and whose box items match `t, ll(t)` per its shape.
- **`box()`** — any box, regardless of shape. A _specific_ box type is not an anonymous expression: a value conforms to a schema ref (see below) and, when the schema's members carry `db.shape`, item-by-item against that shape. Inline record types would be a future extension if ever needed.
- **Fixed-length list types**: `[int(), int()]` matches a list of exactly two items, matching the given expressions positionally — this is what `db.attr.type([int(), int()])` says. Variadic element matching is `list.of(t)` instead.
- **Parameterized constructors**: `list.of(t)` matches a list whose elements all match `t`; `map.of(k, v)` matches a map whose keys match `k` and values match `v` (maps double as sets, so there is no separate `set.of`).
- **`union(...)`** — `union(int(), string())` matches a value matching either member.
- **Type variables**: a bare variable in type position — e.g. the `t` in `list.of(t)` — is an ordinary variable, unified at the type level. `ll.nil` ignores its type parameter because its shape never mentions it.

Type expressions appear in three places: as `db.attr.type(...)` values, as predicate signatures (future), and as arguments to `type.check`. Entities whose instances may appear in type position are members of the `db.type` schema — declared directly (`db.schema(db.type())` on `union`, `list.of`, `map.of`) or through **schema subsumption**: a schema may extend another via `db.schema.extends` (`value` and `db.schema` extend `db.type`), and membership is transitive through extends edges. `db.schema` membership itself is the metaclass relation — "instances of" — not inheritance; `db.schema.extends` is the inheritance edge. See the [glossary](glossary.mnt).

`db.shape` is **purely positional** and holds **one value per arity**: a type expression written as a list `[T1, ..., Tn]` whose items are the types of the box's items, in order — the same convention as `db.attr.type([int(), int()])`. The list's length is the arity it governs, so an entity may carry several `db.shape` datoms — one per arity, at most one per arity (two of the same length are the shape-analog of `db.error.ambiguous_clause` — [ADR-0036](adr/0036-per-arity-shapes.md)). Carrying `db.shape` is itself the declaration that an entity's instances are box values (there is no separate `shape` schema). The positional grammar has no rest-parameter notation, so true-variadic shapes (e.g. `list`) are documented in their glossary entries rather than encoded; per-arity shapes cover the finite case (`text.link`'s optional label, ADR-0035).

#### Matching rules

How a value matches a type expression depends on the kind of value:

1. **Entity values match by schema membership.** `color.transparent()` matches `color()` because it declares `db.schema(color())` — the schema's membership datom is the evidence.
2. **Box values match by the `db.shape` of the head ident, transitively.** `color.rgba(0, 0, 0, 1.0)` matches `color()` because `color.rgba` declares `db.schema(color())` _and_ its `db.shape([int(), int(), int(), float()])` — the shape whose length matches the box's arity (ADR-0036) — accepts the box's items. `color.rgba("hello")` fails `color()`: the membership datom is present, but the items do not match `color.rgba`'s declared shape. A box whose arity has no shape on its head fails the same way.

The two rules compose: matching `value` against `T` succeeds when `T = value()`, when `T` is a schema ref and `value` is a member (or a conforming box member), when `T` is a constructor/`union(...)` and the item-wise or membership-wise rules apply, or when `T` is a type variable (unifying it).

One evidence form needs naming: rule 2's membership datom is not required when the box value's head **is** the schema ref itself — the self-referential spelling a punned attr uses (`bitmap.size(3, 2)` against `bitmap.size()`, [ADR-0131](adr/0131-geometry-shape-cleanup.md)). The membership walk's identity base case (the head reaches itself) is the evidence, and the head's own `db.shape` — `bitmap.size`'s `db.shape([int(), int()])` — walks the items. No membership datom, no new rule; the bare `[3, 2]` list, headed by `list`, reaches nothing and fails.

#### Schema / `db.shape` / interface vocabulary

The three concepts are distinct and deliberately so:

- **Schema = interface** (the Rust-trait reading): a set of attrs an entity must have, including clause attrs — a schema with clause attrs is exactly a trait with required methods. The entities declaring the schema are its implementations.
- **`db.shape` = the struct**: the positional type list of a box value — data layout, not behavior.
- **Schema membership = implements**: the `db.schema(X())` datom is the witness.
- **Schema-as-enum**: the set of entities declaring a schema is its union type — free, with no separate mechanism. `color()` "is" the union of `color.rgba`, `color.transparent`, and the theme slots.

#### Conformity vs. static analysis

Two distinct activities share the type-expression grammar:

- **Value conformity** is dynamic, implemented as an ordinary predicate: `type.check(expr, value)` walks the declarative grammar and succeeds when `value` conforms to `expr` — landed as glossary clauses over the unary primitive predicates (ADR-0003; the schema-ref case rides the cycle-guarded membership walk `type.check.reaches`, and the walker reads expressions as data — an unresolved slot in type position matches anything). Checking stays callable in-language, composable with backtracking, and uniform with the rest of the predicate vocabulary. (The primitive refs already ship as direct unary predicates — `int(x)`, `string(x)`, `map(x)`, `box(x)` — the predicate-form spellings of `type.check(int(), x)` and friends; see stdlib.md "Primitives".)
- **Static analysis of predicate bodies** is a separate, best-effort pass: it compares _type expressions with type expressions_ over bindings that have no values yet — e.g. inferring that a variable bound to `color.rgba(...)` on one side and passed where `color()` is expected on the other are compatible. This is only possible because types are comparable data; predicates-as-types would make it impossible or undecidable. The flavor is Hindley-Milner: unconstrained variables are `value()`, and a variable constrained on both sides must have compatible inferred types.

This keeps the existing stance true with sharper terms: a full, mandatory typechecker is still deferred — primitives and schemas get us quite far — but the static pass is now well-defined best-effort analysis over data, not an open question about what types even are.

#### Worked example: parameterized types

A linked list demonstrates the whole grammar — type variables, recursive positional shapes, and a constructor that ignores its type parameter:

```
ll(
    db.doc("Schema for linked-list cons cells and the empty list.")
    db.schema(db.schema())
    db.schema(db.type())
)
ll.cons(
    db.schema(ll())
    db.shape([t, ll(t)])  // one value: a list of types, positionally
                          // (element, rest); matching ll.cons(h, tail)
                          // against ll(T) unifies T, then checks h against T
                          // and tail against ll(T)
)
ll.nil(
    db.schema(ll())
    db.shape([])          // ignores the type param: ll.nil matches ll(T) for any T
)
```

No named shape items are needed: the purely positional grammar suffices — `[t, ll(t)]` puts the type variable and its recursive reference in positions. A `db.shape` datom holds a single list — one shape per (entity, arity), keyed by the list's length ([ADR-0036](adr/0036-per-arity-shapes.md)) — so the shape is written as one list argument.

### Code as Data

- **Source code lives in the database.**
- Code can be loaded from the database and **interpreted** — landed in the prototype (ADR-0025, stage 1): a loaded entity's `predicate()` attr dispatches as a user-defined predicate through the ordinary predicate machinery (builtins, then session defines, then DB-resident clauses, then the does-not-exist throw; more than one arity-matching clause is the ordered multi-clause search — clause-index order the outermost ordering key, the remaining clauses riding out as forked alternatives (ADR-0048, stage 2, landed; the stage-1 `db.error.ambiguous_clause` throw retired with its thrower)), and `:load` is idempotent — the loader's transaction carries the retracts of the attr values it replaces (ADR-0009's discipline).
- **Defines transact, and the store is retired** (landed, [ADR-0048](adr/0048-code-in-db-landing.md) stage 3): a REPL definition is one transaction — the `db.ident` record for an unrecorded head, ident records for any missing dotted prefixes ([ADR-0047](adr/0047-namespaces.md)), the `predicate()` clause value, and the retracts of the entity's arity-matching clauses (define replaces the arity family; `db.retract` removes a clause live by exact value — identical clause text compiles to identical stored values; an identical re-definition is a no-op). Dispatch reads static builtins → DB clauses → does-not-exist; the session clause store is gone (ADR-0022(e)'s fork retired), and more than one arity-matching clause is an ordered multi-clause search over forked tasks ([ADR-0045](adr/0045-prototype-task-scheduler.md); `db.error.ambiguous_clause` retired with its thrower). **The clause value is the source of record**: the bytecode cache's key hashes its canonical serialization — (source content hash, compiler version), ADR-0007's key now defined.
- Compiled code is **cached as derived data in the database** — not as an index. Cache entries are ordinary entities:

```
my_function.bytecode(
    db.doc("Compiled bytecode for my_function's source.")
    db.bytecode.source("sha-256-of-source")
    db.bytecode.compiler("mentaculum-compiler-0.1")
    db.bytecode.code("byte-bytes")
)
```

The cache key is **(source content hash, compiler version)**. Content-addressing means identical source shares one bytecode entry across entity lifecycles; putting the compiler version in the key ensures stale bytecode can never match. Lookup is: hash the source → AVET-style query on `db.bytecode.source` (declare `db.index` there — a legitimate high-cardinality AVET use) → hit, or compile-and-assert. **Eviction is retraction**, indistinguishable from a cache miss — fine under partial history; GC retracts entries whose source is gone. Provenance ("when did this function's bytecode change") comes free from the log. The lifecycle rationale for keeping this out of the index layer: **indexes are deterministic, complete, and lossless relative to the log; caches are evictable and cold-startable.** Conflating the two forces eviction semantics into structures whose value is determinism. An out-of-DB memo with the same keys is a later pure optimization.

- An entity representing something like a "function" has a **`predicate` attr**.
- A schema may define a set of attrs with clause values; this makes the schema function like an **interface**, and the entities that conform to that schema are its **implementations**.

### Source export

`db.entity.entry(out, e)` is the entity-to-entry writer: it binds one complete, loadable DB-notation entry for the entity's current datoms — named head plus body when the entity carries a `db.ident` (the ident datom is represented by the head, not repeated as an item), anonymous braces when it does not, with the synthesized `db.id("<uuid>")` first and every `attr(value)` item rendered flat through `string.render` ([ADR-0195](adr/0195-entry-rendering-and-reference-policy.md)). Items are sorted deterministically by rendered line. The reference policy is strict: every value must render without the `<box:id>` placeholder and must be accepted by `string.parse.value`; an unrenderable name, an unnamed reference anywhere in a value, or a non-ground form such as a clause value carrying variable references throws a string naming the owning entity uuid, the attribute, and the offending text, so the exporter never emits silently un-loadable source. Reloading an emitted entry updates the same entity in place through the pinned `db.id` and the loader's per-key diff (ADR-0048); `string.render`'s value contract is untouched and the anonymous-entry form stays out of the printer (ADR-0109).

`ui.board.export(out, board)` is the board-level writer ([ADR-0196](adr/0196-board-export-walk.md)): the board must carry a `db.ident` (else it throws the same loud string), and it binds the board's entry followed by the deduplicated morph-parented descendant closure in ascending entity-id order (painter's order), separated by blank lines. It is pure database reading — no transactions or effects — and v1 delivery is printing the returned string with `log(text)`; file-writing commands, clipboard, and download are deferred to backlog item [#15d60e2faf4a](backlog/15d60e2faf4a-board-export-delivery.md). Referencing an unnamed entity remains unspellable in source ([#c88d6bfabee2](backlog/c88d6bfabee2-source-id-references.md)).

### Commands

- A **command** is a message that, when handled **and approved**, updates the database. The approval flow is decided ([ADR-0049](adr/0049-command-approval-flow.md)): commands are `use` effects at the environment boundary — the receiver that services a command **approves it by performing the transaction**; decline is spelled with the existing signals (throw = loud decline, failure = silent veto via head-match commitment, delegation = re-`use` outward). The base command handlers are root-provided natives — the environment's default approver (in the prototype, the operator's standing self-approval); a user `provide` on a command head is a policy scope, interposed innermost-first. The flow is accountability and policy, not a security boundary.
- The command that triggered a transaction is **included in the transaction**: the command is a **value** — recorded in the transaction's `db.tx.command` attr, the commit-metadata pattern (transaction metadata rides the transaction entity, as ADR-0008's commit metadata rides the commit). There is no command entity and no command id: the transaction id is the handle, and reading a transaction's command is the EAVT prefix `(tx, db.tx.command)`. One command, one transaction — every transaction records exactly one command value; boot/seeding transactions carry none (the genesis exemption). The generic write stamps its triple list verbatim; boundary-internal writers stamp their subject (a definition's clause value, a load's provenance).
- Two write paths record commands uniformly: **in-language sends** (the command vocabulary — the migrated `db.transact`/`db.retract` and the typed commands below — policy-interposable) and **boundary-internal writes** (boot seeding, REPL defines, `:load` — the environment acting as operator, not channel-mediated in v1). The committing send's solution names the committed transaction id; undo and similar meta-operations read the command from the transaction by the stamp. **Landed in the prototype** (T4.2): the in-language writes dispatch as send-through builtins with the base handler committing; the stamped shapes are the ones §187 spells — the generic write stamps its triple list, a definition stamps its clause value, the REPL's `:load` stamps the loaded path, boot/seed transactions carry none.
- **Typed commands** (ADR-0059): a command value is a box headed by a member of the `db.command` schema, and the member implements the `db.command.batch` **expansion clause** — the pure function from the box's items to the op-tagged batch the command commits (4-item `[op, entity, attribute, value]` lists over the `db.op` enum — the stored datom shape minus its transaction slot, so one command, one transaction can carry the retracts its cardinality-one asserts require, ADR-0009; unchanged values write nothing — the resize precedent's no-op suppression). `db.command.execute(tx, cmd)` expands in-language — destructure, read the head's batch clause, apply it through a collect with a single-solution assertion (zero solutions is a veto; more than one throws: one command, one transaction) — and hands box and batch to the reserved send-through `db.command.commit(tx, cmd, batch)`, whose base handler commits exactly one transaction **stamped with the command box verbatim** (ADR-0049 decision 3's typed case). Failure in the expansion is a veto; a throw is a loud decline; a policy `provide` on the commit head interposes like on any command head. The subject is the box's first item (ADR-0006) — the slot a context-supplying view leaves open and completes at gesture time (browser.md § Views; ADR-0059 decision 3).

## Invariants

- All mutable state lives in the database; nothing else mutates.
- Every mutation is a transaction, and every transaction records its triggering command.
- Code is data: source is stored in the database like any other value.
- Names and ids are distinct: `db.ident` provides the mapping; stored references use ids.
- Labels are display, never identity: `db.label` is optional, card-one, collision-tolerant, and never resolved by name.
- **Every stored value is ground** — no _bindable_ (id-less) variable ever appears stored; an id-carrying variable reference is a ground, storable value naming a variable slot. Binding lives in the query/execution layer and materializes before assert; a transaction never contains an unbound var. (See [Values and groundness](#values-and-groundness).)
- **Index membership of a materialized view and the view's basis are the same decision.** The database splits into the log (`Db`) and per-checkout index views (`Checkout` in `src/db.rs`): a checkout is a materialized view over a single basis, its EAVT/AEVT/AVET/VAET sets are maintained only by that checkout's application of transactions, and two bases never share index state — a datom cannot be in a view's index while absent from the view's basis. The log is lossless, TEAV-ordered, and shared; views are derived from it by per-transaction replay.
- **VAET indexes ref values, and a ref value is a 0-item box** — the uuid-value shape ([ADR-0019](adr/0019-uuid-values.md); adopted as the prototype's convention, so every 0-item box indexes into VAET).
- **Planning never reorders clause-body predicates.** Predicate order is observable — effects interleave with predicates, and `list.collect` preserves input order — so query planning is per-pattern index selection plus permutation _within_ a pure `db.query` unit evaluated against a single checkout, and nowhere else (ADR-0021).
- **Retention follows per-branch reachability.** A datom is retained if its transaction is reachable from any live ref (branch, tag, open checkout basis); GC collects transactions unreachable from all refs. (See [Commits and branches](#commits-and-branches) and ADR-0008.)
- **Uniqueness and cardinality are constraints, not indexes** — enforced at transaction boundaries (lookup-before-commit via AVET for `db.constraint.unique()`; explicit retraction for `db.constraint.one()` (ADR-0009) — the transaction carries the retract, verified against the basis at commit). **Requiredness is schema machinery, not a constraint** — every member of a schema carries at least one value of each `db.schema.attr_required` attr, transitively through `db.schema.extends`, verified post-tx with a declaration-time member scan (ADR-0020).

## Open Questions

Open questions are tracked in the backlog, not here. See [DESIGN.md](DESIGN.md#backlog-index) for the index and [`backlog/`](backlog/) for the item files.
