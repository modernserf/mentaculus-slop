# ADR-0035: Structured text — block/inline values for `db.doc` and beyond

- **Status**: Accepted (decision 3's bare-0-item-box mention convention was later replaced by the label-less `text.link` form, enabled by `db.shape`'s per-arity shapes — see [ADR-0036](0036-per-arity-shapes.md))
- **Date**: 2026-11-12

## Context

Open question #41 (resolving database.md's #16) asks for the shape of the structured rich-text type behind `db.doc`, which today holds a plain string. The glossary's 200+ definitions are dense prose packed into one-line strings: cross-references are free-text ("See stdlib.md \"Bytes\""), entity mentions are quoted names, and there is no way to express a section break or a list. The browser track (T7) needs rendered docs; a doc browser cannot render what the value model cannot express.

Forces:

- The value model is closed: primitives, boxes, lists, maps. Anything new must be **values made of existing values** — the uuid (ADR-0019), error (ADR-0016), geometry, and range precedents all dissolved new types into box values, inheriting equality, ordering, groundness, and unification for free.
- `db.doc` values are stored, so docs must be ground and totally ordered (they are index-key-eligible like any stored value).
- The display side already has its primitives (`ui.text` + sections, ADR-0010) and an open question about text style flags (#23). Whatever the doc type records about appearance must not preempt #23.
- Strings are byte-exact and opaque. Any markup convention *inside* strings would make the language remember a second format: delimiters, escapes, a parser — exactly the "second format the language remembers" the bytes family rejected for base64 leniency (ADR-0028).

## Decision

**1. No new primitive: a structured-text document is a list of blocks.** A **block** is a box whose head declares membership in the `text.block` enum-type schema. A block's content slot holds its **inline content**: a list whose items are **runs** — a plain `string`, or an **inline markup box** whose head declares membership in the `text.inline` enum. Strings are the leaves; boxes and lists are all the structure there is. Boxes all the way down, strings at the leaves — the clause-value precedent (a clause box containing two list boxes), applied to prose.

**2. The block vocabulary** (cases join when concrete need appears — the `db.error` path). Each case declares `db.schema(text.block())` and a `db.shape`, with the inline-content slot typed `list.of(union(string(), text.inline()))`:

- `text.para(inlines)` — a paragraph.
- `text.heading(inlines)` — a section heading. **One level.** A document is a flat block sequence; a heading marks where a section starts, the way a markdown heading does — there is no explicit section-tree wrapper block. Sub-levels, a preformatted code block, quote, table, and nested item lists are deferred (not decided against); the flat sequence plus one heading level covers every db.doc structure in the glossary today.
- `text.items(items)` — an itemized list; the slot is a list with one inline-content list per item. Ordered lists are deferred.

**3. The inline vocabulary.** Each case declares `db.schema(text.inline())` and a `db.shape`:

- A plain `string` run — no markup, ever (decision 5).
- `text.em(inlines)` — emphasis (stress).
- `text.strong(inlines)` — strong importance.
- `text.code(string)` — a verbatim run. The slot is a **string**, not inline content: code cannot carry markup, so nesting is structurally impossible rather than conventionally discouraged.
- `text.link(target, inlines)` — a hyperlink; `target` is an arbitrary value (decision 7), `inlines` the label.
- `text.link(target)` — the **label-less form is the entity mention**: the target is a 0-item box (the ref-value shape, ADR-0019) naming the entity its tag refers to, its label synthesized by the view from the entity's `db.ident` — the wiki-style `[[target]]` beside the labeled `text.link(target, inlines)`. Declared, not conventional: `db.shape` is per-arity (ADR-0036), so the case carries both shapes. This is the compact spelling for the glossary's dominant cross-reference ("the `db.shape` attr" → `text.link(db.shape())` inline), and because every box head inside a glossary entry must resolve (the validator's ident-resolution check), **mentions are validated references for free**. The bare 0-item box is no longer a run — inline content is exactly the declared union — so no positional reading and no use-vs-mention ambiguity: the bare box was a silent, undeclared member of the slot's union ("any 0-item box"), and wrapping makes the mention a declared case with a checked slot. The collection-literal collision dissolves with the convention: `list()` is the empty list (bracket sugar, ADR-0004's value model) — which *is* a 0-item box whose head names the `list` entity — and in target position the only reading is "target", so `text.link(list())` mentions the `list` entity, which the bare form could never spell; `map()` is unaffected either way (brace literals have their own syntax, so `map()` is a genuine 0-item box). Same accepted caveat as uuids: no type expression distinguishes a 0-item box from any other, so the label-less form's 0-item-box requirement is a validator check, not a shape.

Nesting is by shape, not rule: `em`/`strong`/`link` hold inline content and may contain other inline boxes; authoring convention keeps it shallow (one level, no em-in-em).

**4. Markup is semantic, never visual.** `em`, `strong`, `code`, `link` name roles; which font, flags, or color render each role is the view's mapping table, resolved per theme at draw time (the ADR-0002 symbolic-color precedent). Visual style attributes would couple the value type to one rendering and preempt open question #23 (`ui.text.style` flags), which stays open and orthogonal.

**5. No markup in strings.** A string never carries markup delimiters — no markdown, no backticks, no escaping scheme. A string with markup in it is just text with punctuation in it. Structure exists only as structure. This is the canonical-form discipline: one way to say each thing, no format the language parses out of an opaque primitive. Authoring ergonomics — a doc editor that produces boxes from keystrokes — is a browser/UI concern, not a notation concern.

**6. `db.doc` carries `union(string(), list.of(text.block()))`.** A bare string denotes a **one-paragraph document** — the string is its single paragraph's inline content. The two forms are distinct values (never mixed within one doc); `text.of(out, v)` normalizes — a string lifts to `[text.para([s])]`, a block list passes through unchanged, anything else fails — so consumers never branch on the union. Short entries keep the compact string form; structure is opt-in per entry. The `db.doc` attr's `db.attr.type` is updated accordingly, and the glossary validator accepts both forms, checking the structured form for block/inline conformance.

**7. Link targets are values.** `text.link`'s target slot accepts any ground value; two readings are conventional:

- A **0-item box** targets the entity its tag names — in-system navigation (jump to that entity's doc).
- A **string** targets a document — the file-plus-section spelling the docs already use (`"stdlib.md § Bytes"`, `"adr/0027-bytes-literal.md"`), or an external locator (`"https://…"`) when one is ever needed.

No target vocabulary is engine-enforced: a view resolves the targets it knows and renders unknown ones inert (label content only, no link affordance). The target is data, so new target kinds need no type change.

**8. Relation to views.** The document is data; rendering is a view. The standard **doc view** (view code, not a glossary entity — views are not entities) renders one section per block — the section being ADR-0010's unit of independent re-render and damage tracking — and lays each block's runs as `ui.text` spans; the protocol's published wrap rule does the line breaking, so layout stays view-computed per ADR-0010. Entity mentions and resolvable links render as links (click-through to the target's doc or morph) — the mention's label synthesized from the target entity's `db.ident`; headings render in the heading style per the view's role→style table. No display-protocol change is required: docs are ordinary values rendered by an ordinary view.

**9. Value-model inheritance.** Equality, total ordering, and groundness are inherited — boxes order id-first, lists element-wise, strings byte-wise — so documents sort among stored values and serve as map keys with no new ordering rule. Docs stored in `db.doc` are ground: inline leaves are strings, mention targets are 0-item boxes (the ref-value shape), markup boxes carry ground slots.

**10. Glossary and validation.** The `text.*` entities are glossary entries (the enum schemas `text.block`/`text.inline` extending `db.type()` via `db.schema.extends` — the `db.error` pattern; the case entities with their `db.shape`s; `text.of` as a predicate). The validator (`src/validator.rs`) learns the structured `db.doc` form: string or block list, known block/inline heads, slot arities, string leaves in `code`, inline-content slots well-formed, the label-less link's target a 0-item box; and per ADR-0036, at most one `db.shape` per arity per entity.

### Usage sketch

```
db.shape(
    db.doc([
        text.para([
            "The declarative type shape of a box-valued entity: one type list per arity."
        ])
        text.para([
            "The list's length is the arity it governs: repeating ",
            text.link(db.shape()),
            " means two independent shapes, one per arity — never competing (ADR-0036)."
        ])
        text.para(["See ",
            text.link("database.md § Types", ["Types in database.md"]), "."])
    ])
    db.schema(db.attr())
    db.attr.type(list.of(value()))
)
```

## Consequences

- The glossary can say what its definitions mean: sections, lists, and cross-references that resolve — entity mentions are validated by the existing ident-resolution check, and the new validator pass checks block/inline conformance.
- T7 gets its data model: rendered docs in the browser ride existing protocol machinery (sections, `ui.text`, the wrap rule), no protocol change.
- The union keeps short entries cheap — the glossary stays readable as source; only entries with real structure pay the box tax.
- Deferred (not decided against): heading levels, preformatted code blocks, quote/table/image blocks, nested item lists, ordered lists, plain-text extraction (`string.display` of a doc renders literal notation; a flattening renderer joins the vocabulary when the text index, #58, needs it), anchors/ids for blocks, and the editing vocabulary (doc surgery predicates — build lists/lists/maps vocabulary first).
- Rejected alternatives:
  - **Markup delimiters inside strings** (markdown-in-a-string): a second format the language parses, remembers, and escapes; structure in strings is not unifiable data. Decision 5 exists to keep this out.
  - **A wrapper entity `text.doc(blocks)`**: the list is the doc; a wrapper adds a nothing-box around every document (the `list` precedent: the sugar is the box).
  - **Visual markup boxes** (`bold(...)`/`italic(...)`): couples the value to one rendering and preempts #23; roles keep docs portable across themes and renders.
  - **Splitting `db.doc` into plain and structured attrs**: one concept, two homes — the union with `text.of` normalization is one attr.
  - **Explicit section-tree blocks**: a heading in a flat sequence carries the same information with one less nesting level; markdown and HTML both start flat.
  - **The bare 0-item box as the inline mention** (the original decision 3): a positional, undeclared member of the inline slot's declared union — the slot type said `union(string(), text.inline())` while the grammar admitted any 0-item box. Replaced by the label-less `text.link` (ADR-0036), which also made the `list` entity mentionable for the first time.
  - **A sibling `text.ref(target)` case** for the mention: one concept, two cases, two render paths; the label-less `text.link` is the same concept once `db.shape` is per-arity (ADR-0036).
  - **Level-carrying headings now**: no concrete need; the glossary's sections are single-level, and levels join when a doc needs them.
