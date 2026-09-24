# The Mentaculus Glossary

## Purpose

This glossary is the beginning of the database: every system concept is an **entity**, and each entry is written in the (sketch) [entity notation](language.md#concrete-syntax-sketch) so the glossary is machine-parseable and eventually loadable. Definitions here are **authoritative** — the summary table in [DESIGN.md](DESIGN.md) is a shortened gloss of these entries. When editing a definition, edit this file first.

## Core Concepts

### Entry format

Each entry is an entity in DB notation. The entry's head is the entity's identity (its `db.ident`); each item is an attribute: a human-readable `db.doc` definition and any number of `db.schema` values:

```
entity_name(
    db.doc("human-readable definition")
    db.schema(schema_name())
)
```

When an entity has multiple values for one attr, each value is its own repeated field occurrence — not multiple values packed into one field. See [DB notation](language.md#db-notation).

Schema parents follow a convention: an entity whose instances are primitive datums declares `db.schema(value())`. An entity whose instances are structured box values declares the `db.shape` attr — a single value, a list of type expressions, positionally describing the box's items; carrying `db.shape` is what makes an entity's instances boxes, and no separate schema is needed.

Type expressions are data: a schema may extend another via `db.schema.extends` — members of the extending schema are thereby members of the extended one, transitively. `value()` and `db.schema()` extend `db.type()`, so every value entity and every schema ref is a type expression without individual markers; `union`, `list.of`, and `map.of` declare `db.schema(db.type())` directly. The grammar and matching rules are defined in the [Types section of database.md](database.md#types).

### Entries

```
value(
    db.doc("An immutable datum: primitives (int, float, string, bytes), boxes, lists, maps, and database entities. All values admit a total ordering — type-tag-first (values of different types order by type tag), with NaN given a fixed placement (IEEE totalOrder-style), since stored values serve as map and index keys; see Values and groundness in database.md. The top type expression: every value conforms to value().")
    db.schema(db.schema())
    db.schema.extends(db.type())
)
int(
    db.doc("a signed integer.")
    db.schema(value())
)
float(
    db.doc("a double precision floating point number.")
    db.schema(value())
)
string(
    db.doc("a string.")
    db.schema(value())
)
bytes(
    db.doc("a block of binary data.")
    db.schema(value())
)
map(
    db.doc("Immutable sorted map (and set) data structure existing alongside lists and boxes; goals with multiple solutions can be collected into maps. A brace collection holds keys with optional values: an item written with the pair arrow (key => value) carries a value; a bare key-only item is a set member, and mixed forms are allowed. Keys are ground at insertion — a key may contain no bindable (unbound) variables, and inserting one fails the insertion; values may contain variables. The _ placeholder is allowed as a key and each occurrence is fresh and distinct ({_, _} has two items). Box keys compare by database-entity identity: box literals reference existing entities and do not create them, so structurally identical box literals denote the same key ({foo(1), foo(1)} is a one-item set). See ADR-0004.")
    db.schema(value())
)
box(
    db.doc("Basic compound data structure: an id (database id) plus a list of values. Used for both data and calls. Contested name — see open questions. As a type expression, box() matches any box regardless of shape.")
    db.schema(value())
)

db.shape(
    db.doc("The declarative type shape of a box-valued entity: one value, a type expression — written as a list [T1, ..., Tn] whose items are, positionally, the types of the box's items. (One datom per attr: repeating db.shape would mean two independent shapes, so the shape is a single list argument.) Carrying db.shape is what makes an entity's instances box values. The expression may contain type variables — a type variable in type position is an ordinary variable, unified at the type level (see ll.cons's db.shape in the linked-list example in database.md).")
    db.schema(db.attr())
)
list(
    db.doc("Immutable, ordered collection value. The square-bracket syntax [a, b] is sugar for list(a, b). Goals collected from concurrent solutions form lists. Its db.shape is variadic — the positional grammar has no rest-parameter notation, so list's shape is documented, not encoded: a list matches list.of(t) when every item matches t (see Types in database.md).")
)
clause(
    db.doc("Head (parameter list) + body (goal list), represented as a \"clause\" box containing two \"list\" boxes. Its box shape is positional: (list-of-parameters, list-of-goals); the parameter types themselves are not fixed, so no db.shape is encoded.")
)

goal(
    db.doc("An element of a clause's body: a call form that may have multiple solutions, evaluated with backtracking and concurrency.")
    db.schema(db.attr())
)

db.ident(
    db.doc("Attribute mapping human-readable names to database ids; code refers to names, storage holds ids.")
    db.schema(db.attr())
)
db.doc(
    db.doc("Attribute holding an entity's human-readable definition.")
    db.schema(db.attr())
)
db.schema(
    db.doc("A set of attrs that must be present in an entity.")
    db.schema(db.schema())
    db.schema(db.attr())
    db.schema.attr(db.schema.attr())
    db.schema.extends(db.type())
)
db.schema.extends(
    db.doc("Attr by which one schema extends another: members of the extending schema are thereby members of the extended one — membership is transitive through extends edges. Distinct from db.schema membership, which is the metaclass relation (\"instances of\"), not inheritance. Example: value() extends db.type(), so every entity declaring db.schema(value()) is a type expression.")
    db.schema(db.attr())
    db.attr.type(db.schema())
)
db.schema.attr(
    db.doc("An attr expected by a schema.")
    db.schema(db.attr())
    db.attr.type(db.attr())
)
db.attr(
    db.doc("Defines the valid value types for an attribute (db.attr.type), which indexes its values join (db.index), and its integrity constraints (db.constraint).")
    db.schema(db.schema())
    db.schema.attr(db.attr.type())
    db.schema.attr(db.index())
    db.schema.attr(db.constraint())
)
db.attr.type(
    db.doc("Attr holding the declared value type of an attribute — the \"type\" side of an attr definition.")
    db.schema(db.attr())
)
db.index(
    db.doc("Attr declaring index membership: repeated once per index kind (eavt, aevt, avet, vaet) that the attr's values join. A plain membership declaration, not a constraint — integrity lives in db.constraint. See Index membership policy in database.md.")
    db.schema(db.schema())
    db.schema(db.attr())
)
db.index.eavt(
    db.doc("entity→attribute→value: enumerate everything known about an entity. On for all attrs.")
    db.schema(db.index())
)
db.index.aevt(
    db.doc("attribute→entity→value: the query-planning workhorse — enumerate entities by attribute. On for all attrs.")
    db.schema(db.index())
)
db.index.avet(
    db.doc("attribute→value→entity: value lookup. Opt-in via db.index(db.index.avet()), and automatically enabled by db.constraint.unique().")
    db.schema(db.index())
)
db.index.vaet(
    db.doc("value→entity: reverse lookup, exists only for ref values.")
    db.schema(db.index())
)

db.constraint(
    db.doc("An integrity rule enforced at transaction boundaries, as distinct from an index. See Types and Index membership policy in database.md, and ADR-0007.")
    db.schema(db.schema())
    db.schema(db.attr())
    db.attr.type(db.constraint())
)
db.constraint.one(
    db.doc("Constraint limiting how many values an attr may carry per entity: at most one value, enforced by explicit retraction — a transaction asserting a new value must itself carry the retract of the old, verified against the basis at commit (ADR-0009). Enforced at transaction boundaries; no dedicated index is needed (EAVT already provides attribute⇒value for an entity).")
    db.schema(db.constraint())
)
db.constraint.unique(
    db.doc("Constraint requiring that no two entities carry the same value for the attr: enforced by lookup-before-commit via AVET at transaction boundaries, so unique implies AVET index membership for the attr.")
    db.schema(db.constraint())
)

db.bytecode.source(
    db.doc("Attr on a bytecode-cache entity holding the content hash of the compiled source. Part of the cache key (source content hash, compiler version); indexed via db.index for hash→bytecode lookup. The cache is derived data in the database — evictable, cold-startable — not an index. See Code as Data in database.md.")
    db.schema(db.attr())
)
db.bytecode.compiler(
    db.doc("Attr on a bytecode-cache entity holding the compiler version that produced the code. Part of the cache key, so stale bytecode can never match after a compiler change.")
    db.schema(db.attr())
)
db.bytecode.code(
    db.doc("Attr on a bytecode-cache entity holding the compiled bytecode bytes.")
    db.schema(db.attr())
)
db.type(
    db.doc("Schema marker for type expressions: an entity whose instances may appear in type-expression position — as a db.attr.type value, in goal signatures (future), or as an argument to type.check. Type expressions are data, not programs; see the Types section of [database.md](database.md). Membership need not be declared directly: schemas may extend db.type via db.schema.extends.")
    db.schema(db.schema())
)
union(
    db.doc("Type constructor for a union type: union(int(), string()) matches a value that matches int() or string(). Members are themselves type expressions.")
    db.schema(db.type())
)
list.of(
    db.doc("Parameterized type constructor: list.of(t) matches a list whose elements all match t.")
    db.schema(db.type())
)
map.of(
    db.doc("Parameterized type constructor: map.of(k, v) matches a map whose keys match k and whose values match v. Maps double as sets, so there is deliberately no set.of — map.of covers both readings.")
    db.schema(db.type())
)
type.check(
    db.doc("Goal that checks value conformity: type.check(expr, value) succeeds when value conforms to the type expression expr. Conformity is implemented by walking the declarative type-expression grammar — checking is an ordinary goal callable in-language, while the expression itself stays data that static analysis can compare.")
    db.schema(goal())
)
db.command(
    db.doc("A message that, when approved, produces a database transaction; recorded in the transaction for undo.")
    db.schema(db.schema())
)
db.entity(
    db.doc("The unit of stored state in the EAVT log: the subject of a set of attribute–value–transaction datoms. The unit this glossary's entries describe.")
)
db.transaction(
    db.doc("The unit of database mutation: a set of datoms recording state change, including the command that triggered it (the basis for undo).")
    db.schema(db.attr())
)

db.commit(
    db.doc("A node in the branching transaction log: an entity holding a set of transaction ids, commit metadata (message, tags, timestamps), and parent commit references. Commits form the DAG through their parent references; the log remains the lossless source of truth. Defined in database terms — no git object-model assumptions (no Merkle tree; the log's transaction ids play the content-addressing role). See Commits and branches in database.md and ADR-0008.")
    db.schema(db.schema())
)
db.branch(
    db.doc("A named reference to a commit. A branch is a pointer, not a container: its history is the commit's ancestor path in the DAG. See Commits and branches in database.md and ADR-0008.")
    db.schema(db.schema())
)
db.basis(
    db.doc("The small set of commits whose union defines a working state — what a checkout is materialized over. Cost of switching or adding a basis is proportional to divergence between bases, not shared history. See Commits and branches in database.md and ADR-0008.")
    db.schema(db.schema())
)
db.checkout(
    db.doc("A materialized index view over a basis. Checkouts are derived data: recomputable from the lossless log. The invariant 'index membership of a materialized view and the view's basis are the same decision' replaces the retired database-wide phrasing. See Commits and branches in database.md and ADR-0008.")
    db.schema(db.schema())
)

view(
    db.doc("Code that produces a UI for values of a type.")
    db.schema(db.schema())
)
morph(
    db.doc("Visible representation of a value: value + view + position + parent + optional extra data.")
    db.schema(db.schema())
)
board(
    db.doc("2D layout plane (dashboard/slide analogy) on which morphs are positioned.")
    db.schema(db.schema())
)

screen(
    db.doc("2D plane morphs can attach to; moves independently of boards.")
    db.schema(db.schema())
)

ui.primitive(
    db.doc("Parent schema for rendering goals: the only way pixels appear on screen; ui.section nodes group and clip them. Views render ui primitives or compose other views; primitives are drawn at absolute positions on the coordinate plane.")
    db.schema(db.schema())
)
ui.section(
    db.doc("Scene node of the display protocol (ADR-0010): a position (ui.position), a size (ui.size), an ordered list of children (primitives and nested sections), a capture set (event kinds the section receives), and an id. Children render relative to the section position and clip to the section size; z-order is the painter's algorithm — children paint in list order, hit-testing walks topmost-first. Sections are the unit of independent re-render and damage tracking, and are strictly lower-level than morphs: the protocol does not know what a morph is.")
    db.schema(db.schema())
)
ui.size(
    db.doc("A size in logical pixels: (width, height) floats. Mirrors ui.position.")
    db.shape([float(), float()])
)
ui.capture(
    db.doc("The set of event kinds a ui.section will receive. The event-kind vocabulary and the encoding of the capture set are open (see ADR-0010 follow-ups); no db.schema or db.shape is encoded.")
)
ui.text(
    db.doc("Renders one line of text, anchored at its position's top-left corner. No wrapping, multi-style runs, or alignment — those are delegated to higher-level views/components.")
    db.schema(ui.primitive())
)
ui.line(
    db.doc("Renders a stroked line between two positions. The stroke is drawn outset: a line from (0,0) to (10,0) with a 3px stroke fills the rectangle (0,0) to (12,2) — the stroke extends outward from the segment, not centered on it.")
    db.schema(ui.primitive())
)
ui.rect(
    db.doc("Renders a rectangle. The stroke is drawn inset: the outline occupies the border-box interior, so the stated corners bound the drawn pixels (unlike SVG, whose default stroke is centered on the path).")
    db.schema(ui.primitive())
)
ui.image(
    db.doc("Renders an image, anchored at its position's top-left corner.")
    db.schema(ui.primitive())
)

ui.position(
    db.doc("A point on the coordinate plane: (x, y) floats, origin at the top-left, units are logical pixels. Because the components are floats, subpixel rendering is possible within the logical grid.")
    db.shape([float(), float()])
)

color(
    db.doc("A color value referenced by style entities. An instance is a color.rgba(...) value, color.transparent(), or one of the four color.theme slot selectors (color.background(), color.tint(), color.tone(), color.foreground()), resolved against the current theme at draw time. Decided in ADR-0002. As a type expression, a schema ref: entity values match color() by schema membership (declaring db.schema(color())); box values must additionally conform to the member's db.shape — color.rgba(\"hello\") fails color() despite its membership datom. See Types in database.md.")
    db.schema(db.schema())
)
color.rgba(
    db.doc("An RGBA color value: int channels 0–255 plus float alpha 0.0–1.0; rgba(255,255,255,1.0) is white.")
    db.schema(color())
    db.shape([int(), int(), int(), float()])
)
color.transparent(
    db.doc("A color value meaning 'not rendered'; e.g. a ui.rect.style with no visible fill.")
    db.schema(color())
)
color.theme(
    db.doc("A named 4-color palette: background, tint, tone, foreground. UI color style attrs may reference its slots symbolically; the renderer resolves slots against the current theme at draw time. See ADR-0002.")
    db.schema(db.schema())
    db.schema.attr(color.background())
    db.schema.attr(color.tint())
    db.schema.attr(color.tone())
    db.schema.attr(color.foreground())
)
color.background(
    db.doc("A color.theme slot, typed color.rgba — a theme must define it with a real color, not another slot (no slot→slot nesting). Also usable as a symbolic color value in any style color attr, resolved against the current theme at draw time.")
    db.schema(db.attr())
    db.attr.type(color.rgba())
    db.schema(color())
)
color.tint(
    db.doc("A color.theme slot, typed color.rgba — a theme must define it with a real color, not another slot (no slot→slot nesting). Also usable as a symbolic color value in any style color attr, resolved against the current theme at draw time.")
    db.schema(db.attr())
    db.attr.type(color.rgba())
    db.schema(color())
)
color.tone(
    db.doc("A color.theme slot, typed color.rgba — a theme must define it with a real color, not another slot (no slot→slot nesting). Also usable as a symbolic color value in any style color attr, resolved against the current theme at draw time.")
    db.schema(db.attr())
    db.attr.type(color.rgba())
    db.schema(color())
)
color.foreground(
    db.doc("A color.theme slot, typed color.rgba — a theme must define it with a real color, not another slot (no slot→slot nesting). Also usable as a symbolic color value in any style color attr, resolved against the current theme at draw time.")
    db.schema(db.attr())
    db.attr.type(color.rgba())
    db.schema(color())
)
pattern(
    db.doc("A 1-bit mask over a variable-size square grid of logical pixels: pattern.size gives the grid dimensions and pattern.data holds the mask bits, tiling across the stroked/filled area. Used for stroke and fill patterns; classic Mac patterns are the 8×8 special case. Referenced by id from style entities. No db.shape: the grid dimensions are not positional box items. The concrete bytes literal syntax needed to write one is open (question #29).")
    db.schema(db.schema())
    db.schema.attr(pattern.size())
    db.schema.attr(pattern.data())
)
pattern.size(
    db.doc("The width and height of the pattern.")
    db.schema(db.attr())
    db.attr.type([int(), int()])
)
pattern.data(
    db.doc("The byte representation of the pattern.")
    db.schema(db.attr())
    db.attr.type(bytes())
)
image(
    db.doc("An image value: pixel data plus enough metadata to draw it. Its encoding — e.g. PNG vs. raw bytes with separate metadata — is open. (Tracked in DESIGN.md as question #26.) No db.shape: the encoding is undecided.")
)

ui.text.style(
    db.doc("Text styling: font, size, and style flags (bold, italic, ...). Referenced by id from ui.text entities; style entities are shared across elements.")
    db.schema(db.schema())
    db.schema.attr(ui.style.font_face())
    db.schema.attr(ui.style.font_size())
    db.schema.attr(ui.style.font_style())
    db.schema.attr(ui.style.text_color())
)
ui.line.style(
    db.doc("Line styling: stroke width, color, and pattern. Referenced by id from ui.line entities; style entities are shared across elements.")
    db.schema(db.schema())
    db.schema.attr(ui.style.stroke_color())
    db.schema.attr(ui.style.stroke_width())
    db.schema.attr(ui.style.stroke_pattern())
)
ui.rect.style(
    db.doc("Shape styling: line styling (stroke) plus a fill color and fill pattern. Referenced by id from ui.rect entities; style entities are shared across elements.")
    db.schema(db.schema())
    db.schema.attr(ui.style.stroke_color())
    db.schema.attr(ui.style.stroke_width())
    db.schema.attr(ui.style.stroke_pattern())
    db.schema.attr(ui.style.fill_color())
    db.schema.attr(ui.style.fill_pattern())
    db.schema.attr(ui.style.corner_radius())
)
ui.style.stroke_color(
    db.doc("Stroke color for line and rect styling.")
    db.schema(db.attr())
    db.attr.type(color())
)
ui.style.stroke_width(
    db.doc("Stroke width for line and rect styling, in logical pixels.")
    db.schema(db.attr())
    db.attr.type(float())
)
ui.style.stroke_pattern(
    db.doc("Stroke pattern for line and rect styling: a bitmask pattern() that tiles across the stroked area (a halftone/pen pattern, not dash lengths — whether a separate dash-length mechanism is needed remains open, question #24).")
    db.schema(db.attr())
    db.attr.type(pattern())
)
ui.style.fill_pattern(
    db.doc("Fill pattern for ui.rect.style; a pattern() referenced by id. A color.transparent() fill means nothing is drawn; a non-transparent fill without a pattern means a solid, unpatterned fill.")
    db.schema(db.attr())
    db.attr.type(pattern())
)
ui.style.fill_color(
    db.doc("Fill color for ui.rect.style.")
    db.schema(db.attr())
    db.attr.type(color())
)
ui.style.corner_radius(
    db.doc("Corner-rounding radii: (rx, ry) floats, giving an elliptical rounding profile for ui.rect.")
    db.schema(db.attr())
    db.attr.type([float(), float()])
)
ui.style.font_face(
    db.doc("Typeface name for ui.text.style. Naming scheme (system fonts vs. entities bundling font data) is undecided.")
    db.schema(db.attr())
    db.attr.type(string())
)
ui.style.font_size(
    db.doc("Font size for ui.text.style, in logical pixels.")
    db.schema(db.attr())
    db.attr.type(float())
)
ui.style.font_style(
    db.doc("Style flags (bold, italic, ...) for ui.text.style. Representation is open. (Tracked in DESIGN.md as question #23.)")
    db.schema(db.attr())
)
ui.style.text_color(
    db.doc("Text fill color for ui.text.style.")
    db.schema(db.attr())
    db.attr.type(color())
)

test(
    db.doc("Defines a unit test associated with the entity.")
    db.schema(db.attr())
)

ok(
    db.doc("A goal that always succeeds with exactly one solution.")
    db.schema(goal())
)

fail(
    db.doc("A goal that always fails (zero solutions).")
    db.schema(goal())
)

test.ok(
    db.doc("Test-only assertion that the wrapped goal succeeds (has at least one solution). See test().")
    db.schema(db.attr())
)

test.fail(
    db.doc("Test-only assertion that the wrapped goal fails (has zero solutions). See test().")
    db.schema(db.attr())
)

apply(
    db.doc("Calls a goal with additional arguments. When the goal is a clause, the arguments are unified with the clause's parameter list; when the goal is another box (call form), the arguments are prepended to the box's existing items — apply([5], int.in_range(1, 10)) ≡ int.in_range(5, 1, 10).")
    db.schema(goal())
)

try_then_else(
    db.doc("Soft-cut-style conditional: try_then_else([try...], [then...], [else...]) evaluates the try block; for every try solution the then block proceeds with that solution's bindings; if the try block has no solutions, the else block runs.")
    db.schema(goal())
)

try_and(
    db.doc("Concurrent conjunction: try_and([try...], [and...]) evaluates both blocks concurrently, allowing multiple solutions; both sides' solution streams are joined at collection.")
    db.schema(goal())
)

list.collect(
    db.doc("Collects all solutions to a goal into a list, in input order (deterministically, not completion order); collection is the join point for the goal's concurrent tasks. The comprehension [x for ...goals...] is this call written in expression position, with the goals wrapped in an inline clause.")
    db.schema(goal())
)

map.collect(
    db.doc("Collects all solutions to a goal into a map. Maps are sorted, not ordered, so input-order preservation does not apply. The comprehension {x for ...goals...} is this call written in expression position, with the goals wrapped in an inline clause; the pair form {k => v for ...goals...} is this call with a two-parameter [k, v] inline clause — one name for the collected key, one for the collected value (ADR-0005).")
    db.schema(goal())
)

collect_while(
    db.doc("Bounded collection: collects solutions in production order — deliberately unlike list.collect's input order — carrying state between solutions. The clause continues by falling through (solution appended, bindings carry the state) and completes by calling collect.stop(final_state), an abortive escape caught by the collection machinery; remaining producers are cancelled and joined before return. Take-first-n is a counting wrapper clause; timeouts are external cancellation (ADR-0011).")
    db.schema(goal())
)

provide(
    db.doc("Defines a dynamically-scoped goal for the scope of its body: provide(clause, [body...]). Goals sent with use from within the body are matched against the clause by unification and, when they match, the handler runs with control resuming at the use site.")
    db.schema(goal())
)

use(
    db.doc("Sends a goal to enclosing dynamically-scoped definitions (see provide): use(goal). Goals are matched against receivers by unification and control resumes at the use site after a handler succeeds. An unmatched use bubbles to the root and fails the whole computation, like an uncaught throw (ADR-0011). Receiver-selection order among nested receivers (e.g. innermost-first) is unsettled. (Tracked in DESIGN.md as question #21.)")
    db.schema(goal())
)

catch(
    db.doc("Defines a dynamically scoped handler for the scope of its body: catch(clause, [body...]). Values thrown with throw from within the body are matched against the clause, the handler runs, and control resumes after the catch block.")
    db.schema(goal())
)

throw(
    db.doc("Sends a goal (typically an error value) up the dynamic scope to a matching catch handler: throw(goal). Goals after the throw in the sending context are unreachable. The throw bubbles toward a matching catch handler — receiver-selection order among nested receivers is question #21 — cancelling sibling tasks as it goes; an uncaught throw reaches the root and fails the whole computation (ADR-0011).")
    db.schema(goal())
)

@(
    db.doc("Splat before: prefix form @goal(args...) written in call-argument position, lifting a goal into expression position. foo(1, 2, @bar(3, 4)) evaluates as bar(out, 3, 4) — with out fresh — then foo(1, 2, out); the lifted goal runs BEFORE the surrounding call. Provisional name and operator. Evaluation details — fresh-variable hygiene, hoisting order for multiple splats, multi-solution and failure behavior — are open. (Tracked in DESIGN.md as question #32.)")
    db.shape([box()])
)
@@(
    db.doc("Splat after: prefix form @@goal(args...) like @, but the lifted goal runs AFTER the surrounding call — foo(1, 2, @@bar(3, 4)) evaluates as foo(1, 2, out), then bar(out, 3, 4). Wanted for symmetry; possibly inessential. Provisional name and operator; same open evaluation details as @. (Tracked in DESIGN.md as question #32.)")
    db.shape([box()])
)

```

## Invariants

- Every glossary entity carries `db.doc`.
- Concepts bolded in the design docs correspond to glossary entities.
- This glossary is authoritative for definitions; DESIGN.md's table is a summary gloss that links here.

## Open Questions

- **Structured rich text for `db.doc`**: definitions are currently plain strings; a structured rich-text type is under consideration. (Tracked in DESIGN.md as question #16.)
- **Validating glossary entries against actual schemas**: once the DB engine exists, entries should be checked against their declared `db.schema`. (Tracked in DESIGN.md as question #17. First slice landed: `cargo test` runs a validator over the glossary's entry fences (`src/validator.rs`, built on the lexer/parser in `src/lexer.rs`/`src/parser.rs`) asserting parse validity (well-formed fences, top-level boxes), `db.doc` presence, known item heads, ident resolution, `db.type` membership closure (direct or via `db.schema.extends`), and `db.shape` presence for required entities. The open remainder is deeper validation — structural shape conformance and eventual checking against a live database's schemas.)
- **Generating DESIGN.md's table from this file**: the summary table in DESIGN.md could be generated from these entries, eliminating duplicate maintenance. Kept here as a doc-local idea; it overlaps questions #16–#17 and has no separate DESIGN.md row.
