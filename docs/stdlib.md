# Mentaculus Standard Library Types

## Purpose

Define the standard value types every Mentaculus program can rely on: time, structured text, errors, parsing, and the smaller types everything else leans on (spans, geometry, optionality) — plus the operation vocabulary over the language's primitive values (int, float, string, bytes, ids) and over the collection values (lists, maps). This doc enumerates the families and tracks their design; authoritative definitions land in the standard-library sources ([`mnt/stdlib/`](../mnt/stdlib/)) as each type is decided.

## Core Concepts

Skeleton — one subsection per family, each to be filled in with its types, schemas, and operations.

### Time

- `instant` — a point on the timeline; must interoperate with UUIDv7 transaction ids (ADR-0007), which already give log-order ≈ time-order.
- `duration` — exists the moment timeouts do (ADR-0011).
- Civil/calendar date-time for human-facing display; likely a single environment clock and zone (backlog item [#697d0e12f381](backlog/697d0e12f381-time-model.md)).

### Random

Randomness is a `use` effect (ADR-0011), like the current time — there is no generator value and no in-language seed (ADR-0018). Two predicates:

- `random(out)` — binds `out` to a uniform float in [0, 1); head spelling `random(float())`.
- `random.in_range(out, r)` — binds `out` to a uniform int drawn over range value `r`'s members. `r` is an ordinary range value ([Ranges](#ranges), ADR-0017); uniformity is over members, and boundary inclusivity is inherited from the range value itself — `random.in_range` carries no boundary rule of its own.

The environment's base handler is entropy-backed; tests provide deterministic handlers (fixed seed or scripted sequence) via `provide`, so reproducibility is a property of which handler is provided, not an in-language knob. The base handlers are root-provided natives (ADR-0044); a user `provide` of `random`/`random.in_range` shadows innermost-first, which is the whole mechanism. The bare call reaches the channel identically to the `use(...)` spelling — presentation, not semantics (ADR-0044 decision 3). `random.in_range` over a range value with no members fails — no member to draw, absence is failure — and over an infinite range throws `type_mismatch`: no uniform draw exists over unbounded members, so unboundedness is a domain error, not absence. Under concurrency, the handler-call sequence is scheduling-dependent and accepted (ADR-0018 decision 4).

Deferred: seeded-RNG value variants and further distributions (float-in-range, weighted) — add on concrete need.

### Structured text

A **structured-text document** is a list of blocks; a **block** is a box whose head declares membership in the `text.block` enum-type schema; a block's content is **inline content** — a list whose items are **runs**: a plain `string`, or an inline markup box whose head declares membership in the `text.inline` enum ([ADR-0035](adr/0035-structured-text.md), resolving #16's rich-text `db.doc`). No new primitive: boxes all the way down, strings at the leaves — the clause-value precedent applied to prose. Equality, total ordering, and groundness are inherited, so documents sort among stored values and serve as map keys unchanged.

**Blocks** (each a `db.schema(text.block())` case with a `db.shape`; cases join when concrete need appears — the `db.error` path). The inline-content slot is typed `list.of(union(string(), text.inline()))`:

- `text.para(inlines)` — a paragraph.
- `text.heading(inlines)` — a section heading; **one level**, marking where a section starts in a flat block sequence — no section-tree wrapper. Sub-levels, a preformatted code block, quote, table, and nested item lists are deferred (not decided against).
- `text.items(items)` — an itemized list; the slot is a list with one inline-content list per item. Ordered lists are deferred.

**Inlines** (each a `db.schema(text.inline())` case with a `db.shape`):

- A plain `string` run — **no markup in strings, ever**: no delimiters, no escapes, no markdown. A string with markup in it is just text with punctuation in it; structure exists only as structure (the canonical-form discipline — one way to say each thing).
- `text.em(inlines)` — emphasis; `text.strong(inlines)` — strong importance. Nesting is by shape (`em`/`strong`/`link` hold inline content), authoring convention keeps it shallow.
- `text.code(string)` — a verbatim run; the slot is a string, not inline content, so markup inside code is structurally impossible.
- `text.link(target, inlines)` — a hyperlink. The **target is a value**: a 0-item box targets the entity its tag names (in-system navigation); a string targets a document in the docs' own file-plus-section spelling (`"stdlib.md § Bytes"`, `"adr/0027-bytes-literal.md"`) or an external locator. No target vocabulary is engine-enforced — a view resolves the targets it knows and renders unknown ones inert.
- `text.link(target)` — the **label-less form is the entity mention** (the ADR-0019 ref-value shape): the target is a 0-item box naming the entity its head resolves to, its label synthesized by the view from the `db.ident` — the wiki-style `[[target]]` beside the labeled form, declarable because `db.shape` is per-arity ([ADR-0036](adr/0036-per-arity-shapes.md)). In the glossary this is the dominant cross-reference spelling (`text.link(db.shape())` inline), and since every box head in an entry must resolve, mentions are validated references. The bare 0-item box is not a run — inline content is exactly strings and the `text.inline` cases, so no positional reading is needed. The old collection-literal collision dissolves: `list()` is the empty list, which _is_ a 0-item box whose head names the `list` entity, and in target position the only reading is "target" — so `text.link(list())` mentions it, which the bare form could never spell; `map()` is unaffected either way.

**Markup is semantic, never visual.** `em`/`strong`/`code`/`link` name roles; the font/flags/color that render each role is the view's mapping table, resolved per theme at draw time (the ADR-0002 symbolic-color precedent). Visual attributes would preempt backlog item [#a7146c2b48a2](backlog/a7146c2b48a2-text-style-flags.md) (`ui.text.style` flags), which stays open and orthogonal.

**`db.doc` carries `union(string(), list.of(text.block()))`.** A bare string denotes a **one-paragraph document** — the string is its single paragraph's content; the two forms are distinct values, never mixed within one doc. `text.of(out, v)` normalizes — a string lifts to `[text.para([s])]`, a block list passes through unchanged, anything else fails — so consumers never branch on the union. Structure is opt-in per entry: short entries keep the compact string form.

**Relation to views.** The document is data; rendering is a view. The standard doc layout `ui.doc.view` renders one section per block — the ADR-0010 re-render/damage unit — laying runs as `ui.text` spans, with the protocol's published wrap rule breaking lines (layout stays view-computed, ADR-0010); `ui.doc.links` exposes the same layout's per-fragment link targets and rects. `db.doc.view` is the standard entity-doc browser: it reads an entity's `db.label_of` as the headline header and its `db.doc`, normalizes through `text.of`, and makes 0-item-box entity link targets live — browse click opens a fresh doc-view morph on the presenting screen through `ui.morph.create` at the source's size and root-converted position plus (12, 12) (leaving the source untouched), select drag tears the target off as a new `value()` morph using the standing tear-off machinery; string targets remain visually underlined and inert ([ADR-0200](adr/0200-doc-views-and-doc-browsing.md), [ADR-0201](adr/0201-doc-links-and-browse-interaction.md), [ADR-0202](adr/0202-doc-link-opening-and-value-drag.md)). No display-protocol change: docs are ordinary values rendered by an ordinary view.

String concatenation lives in the [Strings](#strings) section below (`string.concat`); its documentation home moved there when the string operation vocabulary was decided (#49).

### Strings

`string` is a language primitive ([language.md](language.md) "Values"), like int and float; the stdlib's role is the operation vocabulary over it. Strings never become "a list of graphemes" — they stay an opaque primitive, and all addressing goes through predicates, so the byte-based engine representation never leaks into the language.

**Graphemes are the user-facing unit.** `string.length(out, s)` counts **grapheme clusters** — what a user perceives as one character — and grapheme position is what `string.graphemes` exposes. This is the right default for a UI-centric computing environment: the metrics rule (ADR-0010) and any future text-format work measure what users see. Codepoints and bytes are explicit secondary views, never the default.

**Pinned segmentation.** Grapheme segmentation is per **UAX #29 as of Unicode 17.0.0**, implemented engine-side by the `unicode-segmentation` crate (whose versions track Unicode versions 1:1; 1.13.x implements Unicode 17.0.0). The accepted Unicode version is part of the language contract — recorded here so a future dependency bump cannot silently change `string.length` results. The pin is exact (`unicode-segmentation = "=1.13.3"` — no range, no caret; a bump is a deliberate contract change), and a test asserts the Cargo.lock resolution against that version. The same contract pins the **`White_Space` property** — the `string.trim` family's whitespace set — to Unicode 17.0.0 (an engine-side table under the same exact-pin discipline).

**Equality is byte-exact; no normalization.** String comparison and map-key unification are byte-exact: `é` as U+00E9 and `e` + U+0301 are different strings (both typically one grapheme, but different bytes). This is a deliberate choice, not an omission; a normalization operation is deferred (below).

**UTF-8 encoding.** The canonical bytes↔text encoding is UTF-8, matching the engine's native string representation — so bytes↔text is a checked decode / trivial encode, not a transcode:

- `string.utf8.encode(out, s)` — text → bytes; always succeeds (every string is valid UTF-8 by construction).
- `string.utf8.decode(out, bytes)` — bytes → text; `out` is the string when `bytes` is valid UTF-8, `fail()` otherwise (the [ok/fail value triple](#booleans-options-and-results)). This is the checked conversion the `bytes` family (#44) needs.

UTF-8 concatenation is closed: `string.concat` of valid strings is always valid UTF-8 — no re-validation is needed.

**Operations this pass** (output first, ADR-0006):

- `string.concat(out, a, b)` — concatenation; the language has no string operator: `+` is int/float only (ADR-0012), so concatenation is a stdlib predicate, not operator sugar.
- `string.length(out, s)` — grapheme-cluster count.
- `string.graphemes(out, s)` — `out` is the list of 1-grapheme-cluster substrings, in order (a list value — lazy production over strings rides the producer convention, [Producers](#producers)).
- `string.find(out, s, needle)` / `string.find(out, s, needle, start)` — byte-exact search: the byte offset of the first occurrence of `needle` at or after byte `start` (default 0); fails when absent or when `start` is out of bounds / not a UTF-8 scalar boundary; the empty needle is found at `start` ([ADR-0197](adr/0197-derived-vocab-enablers.md)).
- `string.slice(out, s, start, end)` — the half-open byte range `[start, end)`; bounds violations and non-boundary offsets fail the predicate, never throw ([ADR-0197](adr/0197-derived-vocab-enablers.md)).
- `string.display(out, value)` — display-style rendering into a string (the `log` precedent: names over ids, `_` for unnamed vars, strings bare). Any value renders, including unbound variables, so the predicate always succeeds. This is the clause-side message builder — the test.ok/test.fail/test.eq clauses label their reports with it (ADR-0025's Tier-M migration).
- `string.render(out, value)` — canonical source-form rendering into a string (strings quoted, names over ids; ready for `parse_top` — the round-trip contract, `<box:id>` the placeholder for an unnamed entity). Any value renders, so the predicate always succeeds. This is `db.entity`'s ident-column renderer and the flat record its data column starts from — the source-style sibling of `string.display`.
- `string.render.pretty(out, value, width, style)` — the multi-line presentation sibling ([ADR-0077](adr/0077-pretty-printing.md)): the identical canonical form flat-first, breaking at composite delimiters against a logical-pixel `width` measured in the caller-chosen `ui.text.style` entity's face (through the published metrics — an unknown face resolves to the app face, a non-integer size rounds to the nearest whole zoom). The break is one item per line at two-space indents with trailing commas and the dangling close — list sugar as brackets, maps one `key => value` pair per line, a pair's value hanging from the arrow — minimal per node (an item that fits its reduced width stays flat), tokens atomic (a too-wide string or bytes literal overflows, never splits). Output is one string whose lines join with `\n`; determinism is a contract (identical inputs, identical output); the multi-line form is canonical-form-equivalent — newlines are separators, so parsing it re-lowers to the same value — byte-different only, and never the stored form. Strictness: a non-float or negative `width`, a non-entity `style`, or a style entity missing its face/size attrs throws `type_mismatch`. This is `value`'s renderer and `db.entity`'s data-column renderer ([ADR-0081](adr/0081-source-view-measured-columns.md)).
- `string.utf8.encode(out, s)`, `string.utf8.decode(out, bytes)` — as above.

**The convenience family** (output first, ADR-0006; the family failure convention: strict input slots throw `db.error.type_mismatch` — a non-string element of `join`'s list included, the `list.concat` item discipline — out slots unify, emptiness fails the predicate). `string.join`, `string.pad_start`, `string.pad_end`, and `string.split` are DB-resident glossary clauses over the byte-search/slice and grapheme enablers ([ADR-0198](adr/0198-quick-roster-tier-boundary.md)); `string.trim`/`trim_start`/`trim_end` remain native.

- `string.split(out, s, sep)` — the pieces of `s` between occurrences of `sep`: byte-exact, left-to-right, **non-overlapping** matches (the only reading under which join inverts split). Piece count = separator occurrences + 1, so adjacent separators yield empty middle pieces, a leading/trailing separator yields a leading/trailing empty piece, and an absent separator yields `[s]`. The **empty separator splits between each grapheme**: the pieces are the clusters — exactly `string.graphemes` (the empty string has no graphemes, so it splits to the empty list; clusters, never UTF-16 units — unlike JavaScript's surrogate-splitting `"".split("")`).
- `string.join(out, list, sep)` — the list's string items with `sep` between neighbors; the empty list joins to `""`; the empty separator is plain concatenation. **Join inverts split**: `string.join(P, string.split(s, sep), sep)` is `s` for every `s` and every `sep` — the family's defining property.
- `string.trim(out, s)`, `string.trim_start(out, s)`, `string.trim_end(out, s)` — leading/trailing whitespace removed (`trim` is both ends). Whitespace is the **`White_Space` property, pinned to Unicode 17.0.0** (the same contract pin as segmentation). Trim is grapheme-wise: `s` is segmented first, and a boundary cluster is dropped only when it is _entirely_ `White_Space` codepoints — a space carrying a combining mark is one cluster and stays. Always succeeds; the empty string trims to itself.
- `string.pad_start(out, s, len, pad_str)`, `string.pad_end(out, s, len, pad_str)` — `s` padded to `len` **graphemes** (the user-facing unit) with whole clusters of `pad_str`, cycled and truncated to fill exactly; the fill never splits a cluster. `len ≤ string.length(s)` leaves `s` unchanged — the predicate is total, so a negative `len` is an ordinary no-op. An empty `pad_str` with an actual gap fails the predicate (the emptiness rule); a non-int `len` throws `type_mismatch("number", received)` (the `list.at` bound discipline).

Deferred (not decided against): slice/index-by-grapheme-position (byte-offset `string.slice`/`string.find` are enablers, [ADR-0197](adr/0197-derived-vocab-enablers.md)), case conversion (needs version-pinned Unicode case tables — the same pinning pattern as segmentation), normalization, and word/sentence segmentation.

### Bytes

`bytes` is a language primitive ([language.md](language.md) "Values"), like string; the stdlib's role is the operation vocabulary over it. Decided in [ADR-0028](adr/0028-bytes-operations.md), following the literal (ADR-0027). Bytes stay an opaque primitive — never a list of ints — with exactly one addressing unit: **the byte**. Where strings needed a user-facing-unit ruling (graphemes) and keep bytes as the explicit secondary view, bytes need no such ruling: the byte is both the storage unit and the addressing unit. Indices are 0-based, the same convention as `list.at` and span offsets.

**Equality and ordering are the value model's** (ADR-0027 decision 8): `=` is exact byte equality; the total ordering is byte-lexicographic within the tag placement between strings and boxes — so bytes work unchanged as map keys and index keys. The infix comparisons stay numeric (ADR-0024); the standard-ordering predicate family is `ord.*` ([ADR-0037](adr/0037-ordering-vocabulary.md), [Ordering](#ordering)).

**One failure convention, inherited** from the lists/maps ruling: input slots are strict (`db.error.type_mismatch("bytes", received)`; a deref'd unbound variable reports `var`); out slots unify (binding when unbound, checking when bound); out-of-bounds and bad bounds fail the predicate — zero solutions, never a throw. The checked decodes below are the one exception, carrying their outcome as a value (the ok/fail reading).

**Operations this pass** (output first, ADR-0006):

- `bytes.length(out, b)` — the byte count.
- `bytes.concat(out, a, b)` — concatenation; binary, the `string.concat` mirror. No `+` overload: the operator set is fixed and numeric (ADR-0012), so composition is a stdlib predicate — the ruling strings made, inherited without re-deriving it.
- `bytes.at(out, b, i)` — the 0-based byte as an **int in [0, 255]**; negative or ≥ length fails the predicate; a non-int index throws `type_mismatch("number", received)` (the `list.at` bound discipline). An int, not a 1-byte bytes value: the single-byte datum is numeric, and the one escape hatch from opacity should compose with arithmetic directly.
- `bytes.slice(out, b, start, end)` — the half-open `[start, end)` sub-sequence (the `range.to` convention). Bounds are checked exactly — a negative bound, `end` beyond the length, or `start > end` fails the predicate; `start = end` is the empty bytes value. No clamping: ADR-0027's `$0100`-says-what-it-means argument applied to bounds — silent clamping is padding, and padding hides intent.

**Construction and bitwise arithmetic** ([ADR-0197](adr/0197-derived-vocab-enablers.md)): `bytes.of(out, list)` constructs bytes from a list of ints, each in [0, 255] — strict throughout (non-list `type_mismatch("list", received)`, non-int item `type_mismatch("int", received)`, out-of-range `type_mismatch("0-255", "int")`). Scalar bitwise arithmetic over 64-bit signed ints lives on `int.*`: `int.and/3`, `int.or/3`, `int.xor/3`, `int.not/2`, `int.shl/3`, `int.shr/3` (arithmetic right shift; counts in `0..=63` else `type_mismatch("0-63", "int")`; wrapping bit-pattern semantics), with the exact-integer pair `int.div/3` and `int.mod/3` documented under [Primitives](#primitives-language-values-stdlib-operations). These enablers unblock the codec/media backlog items without adding a per-byte vector API.

**Interchange encodings.** Both pairs are trivial-encode/checked-decode (the `string.utf8` shape), named by the data they encode, never the carrier: utf8 is an encoding _of_ text (`string.utf8.*`); hex and base64 are encodings _of_ bytes (`bytes.hex.*`, `bytes.base64.*`; the string is the carrier). A checked decode uses the ok/fail value reading (`string.utf8.decode`/`map.get` precedent): malformed _content_ binds `out` to `fail()`; a non-string input throws `type_mismatch("string", received)` — a wrong type is the operation families' type_mismatch, invalid content is the checked case the ok/fail reading exists for. Canonical forms only — every lenient variant accepted would be a second format the language remembers:

- `bytes.hex.encode(out, b)` — lowercase hex, no separators, no `$`: ADR-0027's canonical printer digit form rendered as a value (digests, logs, interchange). Always succeeds; empty bytes encode to the empty string.
- `bytes.hex.decode(out, s)` — `ok(bytes)` for a valid even-length hex string, case-insensitive (the literal lexer's acceptance: `$FF` and `$ff` are one literal), `fail()` for odd length or a non-hex digit; the empty string is `ok($)`. `_` is not accepted: separators are authoring sugar in source syntax (ADR-0027), not a property of the encoding.
- `bytes.base64.encode(out, b)` — the RFC 4648 §4 basic alphabet (`A–Z a–z 0–9 + /`), `=`-padded: the browser alphabet, the data-URL path #26's image work will ride. Always succeeds; empty bytes encode to the empty string.
- `bytes.base64.decode(out, s)` — `ok(bytes)` for valid canonical base64, `fail()` otherwise; **strict**: no whitespace, unpadded input rejected, non-canonical trailing bits rejected (RFC 4648 §3.5's zero-bit tolerance is a MAY — byte-exactness pins the reject, so each base64 string decodes to exactly one bytes value). The empty string is `ok($)`.

Every member is deterministic — exactly one solution per ground input, no choicepoints, no generator reading — and empty-bytes-closed: emptiness is constructible (`$`), so it is usable everywhere, with no empty special cases that throw or normalize (length 0, `concat` identity, `slice(b, 0, 0)` = `$`, both decodes of the empty string `ok($)`). Rendering stays `string.display`'s (the log precedent): a bytes value displays as its canonical literal form (ADR-0027 decision 6).

Deferred (not decided against): subsequence search (`bytes.find`), the byte-value reverse index (`bytes.index`, the `list.index` mirror), split/join, prefix/suffix, repeat, per-byte vector bitwise operations (scalar `int.*` ops and `bytes.of` landed in [ADR-0197](adr/0197-derived-vocab-enablers.md)), the range-value overload of `slice` bounds, the URL-safe base64 variant, digest/hash — add on concrete need. `pattern.data` bit packing is pinned in [ADR-0216](adr/0216-the-pattern-view.md) (row-major, top-left origin, whole-byte-padded rows, MSB-first, bit 1 = ink).

### Patterns

A **pattern** is a database entity — a 1-bit mask over a square grid of logical pixels, carrying `pattern.size` (a punned `bitmap.size(w, h)`, w = h positive) and `pattern.data` (exactly stride × side bytes). Its packing is the one pinned pixel-grid convention ([ADR-0216](adr/0216-the-pattern-view.md)): row-major from the top-left, rows padded to whole bytes (`stride = ceil(side / 8)`), MSB-first within a byte, bit 1 = ink. Patterns are referenced by id from `ui.style.fill_pattern` / `ui.style.stroke_pattern` and tile across the stroked or filled area.

- `pattern.get(bit, p, x, y)` — the int 0 or 1 at 0-based tile pixel `(x, y)`; bounds violations fail, malformed entity content throws (`db.error.type_mismatch`).
- `pattern.set(out, p, x, y, bit)` — the pure update: `out` unifies with `p`'s data re-packed with the bit set to 0 or 1; same failure discipline.
- `pattern.fill(out, size, bit)` — the uniform-fill constructor over a square positive `bitmap.size`: the packed bytes of a mask every bit of which is 0 or 1 (pad bits 0); malformed inputs throw.

The standard view is the punned `pattern()` — a tile-specimen card at the declared integer zoom `pattern.scale` (default 1) with a `W×H` caption, its tiling arithmetic in `pattern.view.tiles`; non-square or malformed subjects degrade to the empty card. The demo's tile editor `demo.editor.pattern` edits the presenting morph's pattern value through the bit vocabulary (click toggles one bit, drag paints a Bresenham run in one stamped transaction). The creator is the registered form flow `demo.morph.new.pattern.open` (width and height, suggested 8 × 8, bounded 1..32 and square; blank all-clear product; commit transforms the form in place into the editor) ([ADR-0217](adr/0217-the-pattern-editor.md), [ADR-0218](adr/0218-the-pattern-constructor.md)).

### Bitmaps

A **bitmap** is a database entity, not a primitive — the `pattern` shape ([ADR-0075](adr/0075-bitmap-values.md), resolving #26): an attrs-only entity carrying `bitmap.size` (`bitmap.size(w, h)` — pixel counts as ints, never the float `size()` geometry type; the attr punned with its own value type — the ident is attr, type expression, and value constructor in one, the `bitmap.encoding` spelling extended to the shape case, [ADR-0131](adr/0131-geometry-shape-cleanup.md)), `bitmap.encoding` (a 0-item case box of the `bitmap.encoding()` enum — the attr punned with its enum-type schema, the `repl.entry.kind` precedent), and `bitmap.data` (the packed bytes). Referenced by id like every shared resource; the data is headerless pixel payload — dimensions and encoding travel as attrs, so metadata is queryable without decoding bytes.

**The packing contract is one convention for every pixel-grid value** — the pinned `pattern` packing: row-major, top-left origin (row 0 = top, the UI orientation), stride = ceil(width × bpp / 8) (whole-byte padding, never 2/4-byte alignment), MSB-first within a byte; multi-byte-per-pixel encodings are per-pixel byte sequences, so no endianness question arises. The length invariant is exactly stride × height.

**Encodings debut with the consumers that exist**; cases join on need, each case's `db.doc` pinning its contract:

- `bitmap.encoding.mono1()` — 1 bpp, the mask case; bit 1 = ink (set bit paints). No colors stored — the mapping is a render decision (default 0 → `color.background()`, 1 → `color.foreground()`, theme-resolved at draw), so theme changes recolor every mono1 bitmap free.
- `bitmap.encoding.theme2()` — 2 bpp, the theme-mapped case ([ADR-0226](adr/0226-theme2-encoding.md)): stride = ceil(width / 4), MSB-first (pixel 0 of a row is bits 7–6 of byte 0), pad bits 0; the pixel unit is the int 0–3 indexing the current theme's four slots in `color.theme.slots` order (0 = background, 1 = tint, 2 = tone, 3 = foreground). No colors stored — all four slots resolve against the current theme at paint, so theme changes recolor every theme2 bitmap free; the encoding is fully opaque (its floor is the background slot; a missing-byte read maps to cell 0) and an out-of-range pixel value throws. It is not the indexed reopen: the palette is the theme, fixed at four screen-owned entries, so no `bitmap.palette` attr exists.
- `bitmap.encoding.rgba8()` — 4 bytes per pixel, R, G, B, A straight alpha, source-over at paint.

Deferred encodings: indexed2/4/8 (when an arbitrary-palette consumer appears), gray8 (on demonstrated need). Out of scope: 16/24-bit packed, planar formats, compression — PNG import/export, when it comes, is a codec family over bytes (the ADR-0028 hex/base64 precedent), not an encoding. Palettes, where indexed modes need one, ride the _view_, never the bitmap — pixel semantics are a render decision; theme2 does not reopen the indexed-codecs item.

**The discipline is the bytes family's split, sharpened by the authoring gate**: input slots are strict (`type_mismatch` throws); coordinate bounds violations fail the predicate — zero solutions, so the pixel editor's off-canvas moves decline as empty batches (ADR-0059's no-op suppression); content violations — malformed entity attrs, a data length off the invariant — throw, because readers must not mis-decode and mutators cannot build valid bytes from an invalid entity. The renderer's tolerance (out-of-range reads draw paper) lives compositor-side and never sees this vocabulary.

**Operations** (output first, ADR-0006):

- `bitmap.of(out, size, encoding, data)` — the authoring gate: unifies `out` with `data` iff the triple satisfies the packing invariant; the check a write site runs before asserting `bitmap.data` (with `_` in the slot it reads as a pure validation). Malformed slots and a length violation throw.
- `bitmap.get(v, bmp, x, y)` — the pixel value. The pixel unit per encoding: mono1 the int 0 or 1; theme2 the int 0–3 (the theme slot index); rgba8 the `[r, g, b, a]` channel list in data's own units (bytes) — the `color.rgba` reading is the caller's one-line conversion. Negative or out-of-bounds coordinates fail.
- `bitmap.set(out, bmp, x, y, v)` — the pure update: `out` is `bmp`'s data re-packed with the pixel set; values are immutable, nothing writes — the caller asserts the new bytes. Same failure discipline; a wrong-shape or out-of-range value throws.
- `bitmap.put(out, size, encoding, data, pixels, v)` — the pure **value-level** paint over a `[x, y]` pixel list (the `map.put` reading: value in, value out — `set`'s entity-reading sibling). One call folds the whole list, so a segment-stroke command commits one transaction per move: every commit is a durable append, and the durability work must scale with strokes, not pixels. Any out-of-bounds pixel fails the predicate — the veto is the decline.

**The drawing vocabulary** ([ADR-0128](adr/0128-bitmap-primitives.md)) composes above the per-pixel pair — value-level over the `(size, encoding, data)` triple, the packing arithmetic staying out-of-language:

- `bitmap.fill(out, size, encoding, v)` — the uniform-fill constructor: out is the packed bytes of a size × encoding bitmap every pixel of which is v — the creation story, `bitmap.of`'s invariant by construction (every in-bounds pixel reads v, every pad bit reads 0). The value slot is per encoding (mono1 the int 0 or 1, theme2 the int 0–3, rgba8 the `[r, g, b, a]` list); malformed inputs throw — a constructor has no absence to decline.
- `bitmap.line(out, from, to)` — the Bresenham walk's pixel list of `bitmap.position` cells, start-first; the family's line primitive beside `bitmap.put`, promoted wholesale from the demo pixel editor's stroke pipeline (the tail-recursive `bitmap.line.walk` helper beside it). Pure plane geometry — a glossary clause pair, deliberately not a builtin (ADR-0025's tier discipline).
- `bitmap.blit(out, ssize, senc, sdata, dsize, ddata, from, to, dst)` — the CopyBits-style region blit: the source region — two `bitmap.position` corners, top-left inclusive, bottom-right exclusive, the QuickDraw rect convention — copied onto the destination at `dst`. Clipping is the semantic: the region clips to source bounds, the placement to destination bounds; a degenerate or fully out-of-bounds region or placement is a no-op (blit clips where put vetoes). The single encoding slot names both triples — encodings must match, cross-encoding blits waiting for their consumer — and both triples' packing invariant is checked. mono1 copies bits (d ← s, paper writes too); theme2 byte-copies slot indices the same way; rgba8 composites source-over, the compositor's paint convention, byte-identical arithmetic.
- `bitmap.blit.or`/`bitmap.blit.xor`/`bitmap.blit.bic` — the rest of QuickDraw's 1-bit transfer matrix (srcOr d ← d ∨ s, srcXor d ← d ⊕ s, srcBic d ← d ∧ ¬s — the eraser), `bitmap.blit`'s clip and shape discipline verbatim; mono1 only, a non-mono1 encoding (rgba8 or theme2) throws.

Deferred from the drawing vocabulary: a region-fill variant (QuickDraw's `FillRect` proper — fill + blit composition when a consumer appears), cross-encoding blits (the mono1-onto-rgba8 stencil, the `pattern`-blit relationship), a value-level rgba8 raw-channel copy, and the palette pair (indexed encodings + `bitmap.palette`) landing with their view consumer; `bytes.repeat` stays deferred (ADR-0028) — fill is a builtin that needs it not.

Rendering is `ui.image`'s: the compositor decodes the referenced bitmap and resolves theme slots and palettes at paint time ([ADR-0075](adr/0075-bitmap-values.md) decision 6). Theme2 resolves all four slots against the current theme at draw time and paints fully opaque (missing-byte reads map to the background slot). The standard read-only view is `bitmap` — the morph's value at the integer zoom of its `bitmap.scale` extra data (absent = 1); the demo's `demo.editor.bitmap` is the editing surface, promoting to a standard editor view when a second consumer appears; its controls live in the view's own `ui.view.inspector` section (color per encoding, zoom and tool rows, [ADR-0227](adr/0227-bitmap-editor-params-and-controls.md)), and rgba8's color control launches the demo's stored rgba8 palette grid ([ADR-0228](adr/0228-the-palette-entity-and-grid.md), [ADR-0229](adr/0229-the-palette-mount-and-pick.md)). Deferred: per-pixel vocabulary for indexed/gray8 cases joins with the encodings; tiles or chunking for large bitmaps is a future open question.

### Sounds

A **sound** is a database entity, not a primitive — the `bitmap` shape one medium over ([ADR-0173](adr/0173-sound-values.md), resolving #71's value half): an attrs-only entity carrying `sound.frames`, `sound.channels`, and `sound.sample_rate` (three ordinary int attrs — frames ≥ 0, channels ≥ 1, rate ≥ 1 Hz), `sound.encoding` (a 0-item case box of the `sound.encoding()` enum — the attr punned with its enum-type schema, the `bitmap.encoding` pun), and `sound.data` (the headerless interleaved samples). Referenced by id like every shared resource; the format travels as attrs, so metadata is queryable without decoding a byte (every stereo sound, every clip over a second). The counts are **separate attrs, not a punned pair**: frames and channels are independently interesting, and audio's natural pair nests outer-then-inner, where `bitmap.size`'s nests inner-then-outer (stride is a function of width).

**The packing contract is per encoding case, and interleave is the new axis.** The payload is **frame-major, channel-minor** — the `rgba8` per-pixel byte sequence one level up: frame 0's channels in order, then frame 1's, and so on, each sample occupying its encoding's bytes-per-sample. The length invariant is exactly **frames × channels × bytes-per-sample**. Each case's `db.doc` pins its own bytes:

- `sound.encoding.pcm8u()` — one unsigned byte per sample (0–255), **silence 0x80** — the classic Mac/Sound Designer convention.
- `sound.encoding.pcm16le()` — signed 16-bit **little-endian** (−32768–32767), **silence 0x0000**. Endianness exists here for the first time in the system: a byte pair is one sample, not a per-channel tuple, so the contract must be stated.

Silence is the encoding's **own** silent sample, never zero bytes: in unsigned PCM a zero payload is full-scale negative DC, so `sound.silence` writes 0x80 for pcm8u. Deferred cases: `pcm8s`, `float32le` — each joins with a consumer. Out of scope: WAV or any container import/export, which is a future codec family over bytes (the ADR-0028 hex/base64 precedent; the PNG ruling), not an encoding.

**The gate/reader asymmetry is the bytes family's split, one step sharper than bytes.** `sound.of` — the authoring gate — throws `type_mismatch` on a domain violation (negative frames, zero channels, non-positive rate, an unknown case) and on a length violation, naming both sides; a non-matching out fails the predicate, so the gate composes with unification. Readers of a sound entity (`sound.envelope`) **fail on absence** (not a sound here) and **throw on malformed content** (readers must not mis-decode); the host player is the tolerant half — an unplayable sound is silence, never a broken display.

**The gate covers the required facets; optional ones carry their own validators.** `sound.of` validates exactly the five required attrs, and a facet that joins the value later — loop points for a sustaining instrument, a root pitch for a tuned one — is written as its own attr with its own checked helper (`sound.loop(out, snd, from, to)`), never by widening the gate into an eight-slot predicate. The gate is a construction check over a fixed format, not a general sound validator.

**Semantics ride the play, never the value.** Gain, rate conversion, and the device's sample rate resolve at play time — a 8000 Hz sound plays on a 48000 Hz device because the host resamples — and the screen's volume/mute are convergent state resolved at the host boundary onto one **master bus** — a live parameter, so muting silences what is already sounding and unmuting restores it mid-flight, and the bus is the root a mixer's track gains will hang from. Nothing about a sound's presentation or playback is stored on it: the waveform is derived per render, and the encoding-independent display unit keeps the geometry free of per-format arithmetic.

**Operations** (output first, ADR-0006):

- `sound.of(out, frames, channels, sample_rate, encoding, data)` — the authoring gate: unifies `out` with `data` iff the five format slots satisfy the invariant. Six slots is deliberately the family's widest predicate — the format genuinely has five independent facets, and grouping them would be a value type with one consumer.
- `sound.silence(out, frames, channels, encoding)` — the silence constructor, the `bitmap.fill` sibling: out is the packed bytes of a silent sound of that shape, written from the encoding's own silence sample (0x80 / 0x0000). The rate is not a slot — frames are frames; the bytes do not know the clock.
- `sound.envelope(out, columns, snd)` — the waveform read: a list of `[min, max]` pairs, one per column, in sample units **normalized to [−1.0, 1.0]** with silence at 0.0 (a display decision: the read decodes to floats and never rewrites bytes, and the encoding-independent unit keeps the geometry free of per-format arithmetic). Column c covers `[floor(c·frames/columns), floor((c+1)·frames/columns))`; an empty range reads `[0.0, 0.0]`; multichannel folds into the column's extremes.
- `sound.duration(out, frames, sample_rate)` — frames ÷ rate, a glossary clause: `/` is already float division (`bitmap.line`'s tier precedent — native vocabulary only where the language cannot carry the expression).
- `sound.play(snd)` / `sound.play(snd, gain)` — the play **effect**: a reserved base-handler head on the `log`/`random`/`uuid.now` tier. The call sends through the receiver chain (a `provide` shadows it for deterministic tests — the play trace is sound's test surface, since audio has no pixels), the native root handler enqueues, and **nothing enters the message log**, so replay, catch-up, and reconnect stay silent by construction. Gain is a finite non-negative play-time multiplier (default 1.0); the screen's `ui.screen.volume`/`ui.screen.muted` resolve even later, at the host boundary. See [browser.md](browser.md) "Playback" for the seam.

Deferred from the composition vocabulary: `sound.get`/`sound.set` (no sample editor, nothing hand-packs), and `sound.slice`/`concat`/`mix`/`gain` — the drawing-vocabulary analogues — hold until a real composing consumer exists: the bitmap family's composition sits on a 3-slot triple, while sound's format is five slots, so every analogue would be a seven- or eight-slot positional thread (ADR-0116's arity finding), and the play gain covers the immediate need. Resampling and synthesis are separate concerns entirely.

The standard view is `sound` itself — the pun (ADR-0093): a waveform of 1-logical-pixel bars over the envelope read, a format/duration readout, and a transport strip whose press plays the morph's value ([ADR-0175](adr/0175-the-playable-view-and-the-demo.md)). It captures `pointer.down` (the view that wants the press must take it, or the board plane pans) and is otherwise read-only — playing changes no state, so the standard-view posture costs nothing. The demo's `demo.board.gallery.sound` depicts a pcm8u blip, a stereo pcm16le pair, and silence, reached from the graphics board's sounds button and the home board's sound button (the third launch column's anchor).

### Songs

A **song** is a timeline, one medium up from a sound: an attrs-only entity carrying `song.rate` (frames per second — the timeline's own clock), `song.frames` (its length in frames, and its loop length), and `song.events` (one ordered list of cue values) — the `sound` shape one level up, referenced by id, with the format travelling as queryable attrs ([ADR-0184](adr/0184-the-song-value.md)). Nothing about playback is stored on it: whether it is playing, from which frame, whether it loops, and at what gain are the transport's stored **intent** ([ADR-0183](adr/0183-the-playback-spine.md), [ADR-0185](adr/0185-the-transport-and-the-seam.md)), the position is derived from the browser's audio clock, and a **voice** is a playing instance the machine mints — never a song datum.

**A cue is a value, not an entity.** `song.event(sound, at, gain)` is a box with the shape `[sound(), int(), float()]`: a sound reference, an integer offset in frames, and the cue's own gain. The cue list is one ordered list value — the deck's precedent ([ADR-0155](adr/0155-the-slideshow-record.md)): the whole-list write is the undo and merge unit, and authoring is exchanging a list. Per-event entities are the named, deferred migration; they fire with the first consumer that needs cue identity (a note span, a per-event channel), not before. The gain is required rather than defaulted — a box literal cannot carry a default, and a default would live at every constructor instead of in the value.

**Musical time is integer frames at the song's declared rate, never stored floats.** A cue at offset `at` sounds at every **raw timeline frame** `k × frames + at` (`k ≥ 0`), the axis running on past `song.frames` across repetitions; a window is a half-open raw range `[from, to)`. The scheduler's output time is absolute against the owner's **epoch** — an integer frame the audio owner computes from its own `AudioContext` clock (`epoch = floor(currentTime × rate) − start`) — so the browser converts to seconds by dividing by the rate, exactly where it resamples a sound's stored rate to the device. The epoch is browser-local and never stored; an owner that attaches restarts the phrase at the transport's stored start frame.

**The vocabulary** (output first, ADR-0006):

- `song.of(out, rate, frames, events)` — the **authoring gate**: unifies `out` with `events` iff the rate and length are positive ints, every cue is a `song.event` whose sound is a sound (the full sound reader, payload invariant included), every offset lies in `[0, frames)`, every gain is finite and non-negative, and the offsets are in non-decreasing order. A non-matching `out` fails, so `_` reads as a pure check; every domain violation throws `db.error.type_mismatch`. The gate **rejects rather than sorts** — a cue list is a timeline, and sorting silently would make a write's undo unit disagree with what the author typed; the helpers exist to keep the order. It is the one native member of the block (`sound.of`'s tier) because it must call the engine's sound reader over a referenced entity.
- `song.plan(out, song, from, to, epoch)` — the **scheduler**, a pure `predicate()` clause: it binds `out` to the plays in the raw window `[from, to)` as `song.plan.play(sound, at, gain)` boxes in non-decreasing `at` order, with `at = epoch + k × frames + offset`. It reads the song's attrs and its arguments, mints nothing, writes nothing, sends nothing, and consults no clock. Because the output time is absolute, a window crossing the loop point emits the wrapped cue as an ordinary later play — the wrap needs no report and the list stays sorted. An empty window binds `[]`; a window longer than the song repeats it; a non-looping transport is a caller-clamped window, never a plan input. Absence fails (an entity that is not a song yields the empty answer the boundary turns into silence); a malformed song throws (the reader's half of the gate/reader split). It is reached by the boundary's ordinary dispatch, so music survives navigation — it is deliberately not a `ui.view.handle` clause.
- `song.add(out, events, ev)` / `song.remove(out, events, i)` / `song.move(out, events, i, at)` / `song.at(out, events, at)` — the **list helpers**, pure list→list clauses and the deck's shared-expansion posture: `add` inserts before the first strictly greater offset (equal-offset cues keep their order), `remove` drops the cue at a 0-based index (out of range fails; offsets repeat, so rows address by index), `move` retimes the cue at an index to a new offset and re-inserts it in order (the musical move — a piano-roll drag in stage 6 is this predicate — and it preserves the order by construction), and `at` binds the **chord list** of cues at a frame, `[]` when the frame is silent (total by design: silence is an answer).

**The transport is stored intent, and the position is derived.** Six screen-tier attrs beside `ui.screen.volume`/`muted` hold what to play and never where playback is: `ui.screen.song` (a `song()` ref), `ui.screen.song_start` (int, absent 0), `ui.screen.song_playing` and `ui.screen.song_loop` (presence markers), `ui.screen.song_gain` (float, absent 1.0), and `ui.screen.song_run` — a restart nonce, because `song.play(screen, song)` **restarts** the phrase even when the intent it writes is unchanged, which is exactly what a play button on a finished non-looping phrase must do ([ADR-0185](adr/0185-the-transport-and-the-seam.md)). The six commands are `song.play`, `song.stop`, `song.seek`, `song.loop`/`song.unloop`, and `song.set_gain` — one stamped transaction each, no-op suppressed, undoable with the log; `song.seek` validates against the stored song's length and throws when out of range, and a different song clears the start while the same song keeps it (a seek followed by play resumes). Playback itself is the owner's: the audio owner posts a refill request carrying a raw frame window and its epoch, the boundary clamps the window and answers with the pure `song.plan`'s plays — one **voice** minted per play, each with its absolute frame — and the browser schedules them on its own `AudioContext` clock, keys a node registry by voice, and can therefore cancel a cue scheduled into the future. A mistyped or unplayable sound is silence, a malformed song is an `error` answer, a suspended context simply stops asking, and an attaching owner restarts the phrase at the stored start. The playhead is a declared ephemeral phase: `ui.section.playhead` carries `ui.playhead(origin, frames)` and the browser paints the bar from its own clock, so no read depends on it and the stored value stays intent.

`pattern`, `track`, and `instrument` are **not** in this stage's vocabulary; they arrive with their stages (#17407c76748d (3)–(6)). A sound's own loop points (a sustaining instrument) and a cue's pitch are **sound and event facets for stage 5**, not song-level fields: the transport's loop — repeat the timeline — is a **player** property, and this is the first of the two loops. Keeping them apart now is what stops "loop" from meaning two things later.

### Uuids

There is **no `uuid` primitive value type**: a **uuid value** is a **0-item box whose tag is the uuid itself** ([ADR-0019](adr/0019-uuid-values.md)). Since every box value is `id` + items, an empty box with a uuid tag _is_ a uuid — equality is tag identity, and ordering and groundness are inherited from boxes (box ordering compares the id first). Core idents make this free everywhere: every `db.ident`-named entity's id — including every database id (entity, attr, tx) — is an ordinary uuid value.

**Generation vocabulary** (output-first, ADR-0006). Box-literal syntax cannot denote a uuid box — box heads come from `db.ident`, an existing entity — so uuid boxes are built only by these predicates, which is also the mechanism for constructing boxes that do not refer to a preexisting database entity:

- `uuid.of(out, bytes)` — `out` is `ok(uuid)` for exactly 16 bytes, `fail()` otherwise.
- `uuid.parse(out, s)` — `out` is `ok(uuid)` for the canonical 8-4-4-4-12 RFC 9562 string form, `fail()` on malformed input.
- `uuid.format(out, u)` — the canonical string form; always succeeds.
- `uuid.now(out)` — a fresh UUIDv7 (`uuid::Uuid::now_v7()`, the same primitive transaction ids use). Nullary: the `id` in `use uuid.now(id)` is the binding destination. A **`use` effect** (ADR-0011/0018 taxonomy): wall-clock access is environment-provided nondeterminism — root handler clock-backed, tests provide deterministic handlers via `provide`.

The checked conversions (`uuid.of`, `uuid.parse`) use the **ok/fail value reading**, matching `string.utf8.decode`: they bind `out` to `fail(...)` rather than yielding zero solutions, so callers branch on the value; lift via `result` when control-flow semantics are wanted.

**No schema membership.** A uuid value's head is an arbitrary id, so there is no `uuid()` type expression, and no type expression can distinguish a uuid box from any other 0-item box — boxes are typed only by their head entity via `db.shape` membership. Runtime verification is by the checked conversions and by equality; by convention, 0-item boxes _are_ uuid values (accepted in ADR-0019). Deferred: `uuid.time(out, u)` (belongs with the `instant` work, #697d0e12f381), `uuid.v5(out, ns, name)`, and a discriminating type check if a future engine-level type expression needs one.

### Errors

Standard error values are ordinary box values, not stored entities: `db.error.type_mismatch("int", "string")` is a box whose head entity is the error case and whose items conform to the case's `db.shape`. `db.error` itself is the enum-type schema — an interface; each case implements it. Decided in [ADR-0016](adr/0016-error-value-model.md), resolving ADR-0011's deferral. Throw still carries an arbitrary value ([ADR-0011](adr/0011-effects-and-cancellation.md) decision 6): the enum is a convenience vocabulary over that freedom, never engine-enforced — an error thrown by user code may be any value at all.

**The enum schema.** `db.error` extends `db.type()` via `db.schema.extends`, so standard errors are type-checkable: `type.check(db.error(), err)` accepts any of them. It declares exactly one requirement, `db.error.message` — a predicate-typed attr. Each case implements it as a predicate `[msg, err]::` (error box in, human-facing message out): the message is **computed, never stored** — nothing about an error value is persisted, and rendering is dispatch on the case entity. The messages are the clauses they already claim to be: the per-case `db.error.message` implementations are glossary attr values, the cause-chain walk composes inner messages in-language, the engine keeps only the generic invocation, and boot-seeded parity covers bare sessions ([ADR-0048](adr/0048-code-in-db-landing.md), landed — the native per-case table retired).

**The cases** (all cases to date; more join when concrete need appears — the first four are the initial set at ADR-0016 time, `db.error.parse` joined via #43, `db.error.does_not_exist` joined when the interpreter's dispatch miss became a throw, ADR-0022(d) as amended, `db.error.constraint` joined when the database write stand-ins (`db.transact`/`db.retract`, phase ⑤) needed a throw for the engine's constraint rejections, `db.error.ambiguous_clause` joined when dispatch fell back to DB-resident clauses (ADR-0025, stage 1 — retired by stage 2's clause choicepoints), and `db.error.multiple_solutions` joined when the lift converters needed a throw for their determinism assertion:

- `db.error.does_not_exist` — `db.shape([string(), int()])`, the head name and the arity: a predicate was called that has no builtin and no stored clause at its (name, arity) — unknown head and arity miss are the same case. The interpreter's dispatch-miss throw.
- `db.error.not_found` — `db.shape([value()])`, slot 0 the sought value: a lookup expected to find something found nothing and the zero-solution result was treated as exceptional (the stdlib's `fail()` convention covers the normal zero-solutions case; this case is for the exceptional reading, e.g. a required record).
- `db.error.type_mismatch` — `db.shape([string(), string()])`, expected and received type names: a value failed a type expectation (`type.check`, checked conversions, engine-side shape expectations).
- `db.error.unhandled` — `db.shape([value()])`, slot 0 the original thrown value: what a top-level error boundary raises when an unhandled throw reaches the root (ADR-0011's error-boundary motivation).
- `db.error.wrapped` — `db.shape([value(), value()])`: the cause-chaining case, below.
- `db.error.parse` — `db.shape([span(), string()])`, the failure span and the expected description: the parse-failure case, riding the ok/fail result reading of parser combinators — see [Parsing](#parsing).
- `db.error.constraint` — `db.shape([value(), value(), value()])`, slots 0–2 the offending entity, the attribute, and the constraint value (`db.constraint.one()` / `db.constraint.unique()`): a transaction was rejected by a constraint carried on the attribute — the command vocabulary's constraint throw, thrown from the base command handler (ADR-0049), mirroring the engine's `TxError::ConstraintViolation` fields as value slots. The message renders constraint and attr as values (`constraint violation: db.constraint.unique() on color.background()`).
- `db.error.ambiguous_clause` — `db.shape([string(), int()])`, the head name and the call arity (the `does_not_exist` slot convention): the dispatch fallback to DB-resident clauses (ADR-0025, stage 1) resolved the (name, arity) to more than one `predicate()` clause on the entity. Stage 1 has no clause choicepoints, so more than one match throws rather than silently picking one; ADR-0025 stage 2's clause choicepoints turn the shape into ordered multi-clause semantics and retire the throw.
- `db.error.multiple_solutions` — `db.shape([int()])`, slot 0 the solution count: a lift converter (`boolean`/`option`) asserted its wrapped predicate's determinism and the predicate yielded more than one solution — lifting asserts determinism, so the multiplicity throws rather than silently truncating or leaking into the converter's own solution count (`result` reifies it into its fail slot instead — see [Booleans, options, and results](#booleans-options-and-results)).

Cases declare `db.schema(db.error())` (case-of) and `db.schema.extends(db.error())` (a case's values are thereby enum values).

**Catching.** Matching a case in `catch` is plain unification on the box — `catch(db.error.type_mismatch(expected, received):: ... end, [...])` — and a bare-variable head (`catch(err:: ...)`) unifies with any thrown value: the catch-all. Catching the enum as a whole is **type-member matching** ([ADR-0034](adr/0034-receiver-heads.md), resolving question #50): a receiver head naming a schema — `catch(db.error(err):: ... end, [...])` — matches any thrown box whose head entity reaches the schema through `db.schema`/`db.schema.extends` edges, binding the whole error box through the head's single slot; the case split then happens by ordinary box unification in the handler. Head matching tests provenance, not conformance — strict shape checks are `type.check`'s, spelled in the handler. Exact-case and catch-all uses are unchanged; user errors remain free-form, catchable by unifying against any value. At the root boundary an unhandled throw is wrapped in `db.error.unhandled` (ADR-0022(h)) and standard errors render through their message predicates — computed per case; the prototype runs them as a native message table until the database wires in. For the unhandled-throw story, see ADR-0011 decision 5 (throw propagation is cancellation).

**Cause chaining.** When an error is raised while handling another error, it is raised as `db.error.wrapped(context, error)` — slot 0 the context (the error being handled, or any non-error value such as the offending value, or a span), slot 1 the wrapped error. Chains are inspected by unification on slots; the wrapper's message predicate renders the inner error's message, so display-level chain-walking falls out without a walk-the-chain API.

**Diagnostics.** The sketch's promised diagnostic type (message + position for user-facing reporting) is now decided: the `diagnostic` value — a (message, span) box — is documented in [Parsing](#parsing), below; severity levels are deferred.

### Parsing

The parsing family is a first-class **parser value** — combinator style, not DCG style — plus the **`span`** value it and every position-reporting subsystem share, the **`diagnostic`** report value, and a small combinator vocabulary. Parse failure rides the standard error enum: failure is `fail(db.error.parse(span, expected))`, a value the combinators branch on, never a throw.

**The `span` value.** `span` is an ordinary stdlib box value, `db.shape([int(), int(), int()])`: **byte offset (0-based)** into the UTF-8 string, **line** (1-based), **column** (1-based, counted in bytes). It is a **point, not a range** — a range is two spans, and span ranges are deferred. Conventions, consistent with the strings pass's byte-exact ruling:

- **LF (`\n`) is the line separator.** No normalization: a `\r` before `\n` counts as a column byte.
- **A tab counts one byte.** Column expansion is a rendering concern, not a value convention.
- Offsets and columns count **bytes** of the UTF-8 string — the engine-native addressing, giving byte-exact equality and O(1) seeks. (The user-facing unit rule of the strings pass governs text measurement, not position addressing; a grapheme-oriented column view can be derived later if a UI needs it.)

Stdlib placement follows the geometry precedent: the engine's own front end (`src/lexer.rs`/`src/parser.rs`) tracks positions internally and converts to spans at the edge — the stdlib span is the **interchange value**, with no engine privilege.

**Parser values.** A `parser` is an ordinary immutable box value wrapping a clause: `db.shape([clause()])`. The wrapped clause has signature `[rest, out]::` — given the unconsumed input string, it binds `out` to `ok([value, rest'])` on success (the parsed value and the remaining input after the match) or `fail(db.error.parse(span, expected))` on failure. **Parsers are deterministic: at most one solution per input** — the same ruling as the lift converters' exactly-one-solution semantics. Grammar ambiguity is not modeled: multiple-parse enumeration is deferred (a different model, not a strict extension of this one). Immutability makes parser values freely shareable — a grammar is a value graph.

**Operations this pass** (output first, ADR-0006):

- `parse.run(out, p, input)` — run parser `p` on `input`, binding `out` per the parser clause contract; the remainder is exposed. Whole-input parsing is the idiom `parse.run` + check the remainder is empty — no separate `parse.all` sugar this pass.
- `parser.succeed(out, value)` — consumes nothing, yields `value`.
- `parser.fail(out, expected)` — always fails at the current offset with the `expected` description.
- `parser.literal(out, s)` — matches the exact string `s` (byte-exact, like string equality), yielding `s`.
- `parser.map(out, p, f)` — `f` is a clause `[out, value]::` transforming the parsed value.
- `parser.seq(out, a, b)` — run `a` then `b` on the remainder; yields `[a_value, b_value]`. Failure reports whichever parser failed (`a` if `a` fails, else `b`).
- `parser.alt(out, a, b)` — try `a`; if it fails, try `b` on the original input. On both failing, reports `a`'s error — furthest-failure/expected-set accumulation is deferred.
- `parser.many(out, p)` — zero or more matches collected into a list, stopping at `p`'s first failure. **Progress guard**: if `p` succeeds without consuming input, `many` fails with `db.error.parse` at the current span — the non-termination guard.
- `span.of(out, s, offset)` — computes the line/column of byte `offset` in `s`; fails (zero solutions) when `offset` is out of bounds — the ordinary zero-solutions signal, lift to the exceptional reading via `option`/`result`. It is a DB-resident glossary clause over `string.utf8.encode`/`bytes.at`/`list.collect` ([ADR-0198](adr/0198-quick-roster-tier-boundary.md)); its bounds admit offsets inside UTF-8 scalars because position addressing is byte-based.

Deferred (not decided against): migrating the parser combinators themselves to glossary clauses ([#109207044a13](backlog/109207044a13-parser-combinators-clauses.md)), `parser.some`, `parser.optional`, `parser.satisfy`, `parser.filter`, furthest-failure error accumulation, span ranges, `parse.all` sugar.

**Failure semantics.** Parse failure is the **ok/fail result reading**: a failing parser binds `out` to `fail(db.error.parse(span, expected))` — a **value**, so combinators branch on failure (`parser.alt` inspects it) without throwing. Throwing is reserved for abortive escapes (ADR-0011). `db.error.parse` is `db.shape([span(), string()])` — the failure span and the expected description — and is a standard enum case: it declares `db.schema(db.error())` + `db.schema.extends(db.error())` and implements the computed `db.error.message` predicate like every case (see [Errors](#errors) and [ADR-0016](adr/0016-error-value-model.md)).

**Diagnostics.** The `diagnostic` value — `db.shape([string(), span()])`, a message plus a position — closes the Errors section's deferral. It is **not an error**: a plain report value that tooling produces (parser front ends, the `expect.*`/`test.*` machinery) and UIs render. Severity levels (error/warning/…) are deferred.

### Primitives (language values, stdlib operations)

The scalar primitives — **int**, **float**, **string**, **bytes** — are language values (language.md "Values"), not stdlib types: they arrive with the language core, like the total value ordering. The stdlib's role for primitives is the predicate/operation vocabulary over them:

- `bytes` — **decided** (see [Bytes](#bytes) below): the byte-indexed operation vocabulary (`bytes.length`/`concat`/`at`/`slice`) and the hex/base64 interchange encoding pairs with checked decodes ([ADR-0028](adr/0028-bytes-operations.md)); literal syntax decided and enforced (ADR-0027: `$`-prefixed hex). Needed by `pattern` (ADR-0002) and images (#26).
- **Integer arithmetic** — exact integer division and modulo are the stdlib builtin pair `int.div/3` and `int.mod/3`, not operators ([ADR-0026](adr/0026-float-semantics.md) amendment 2026-12-17). `int.div(out, a, b)` is floor division — the greatest int ≤ a / b — and `int.mod(out, a, b)` is the paired remainder a − int.div(a, b) · b, taking the divisor's sign (Python `//` and `%`: 7 div 3 = 2, −7 div 3 = −3, −7 mod 3 = 2). Operands must be ints, strict left-to-right with `type_mismatch("number", received)` for any non-int (floats rejected); a zero divisor throws `type_mismatch("non-zero int", "int")`, and the one overflowing pair (`i64::MIN` with −1) throws the integer-overflow string. Out slots unify. `/` remains always-float IEEE with no error case.
- `uuid` — **decided** (see [Uuids](#uuids) below): no `uuid` primitive type; a uuid value is a 0-item box whose tag is the uuid ([ADR-0019](adr/0019-uuid-values.md)); generation vocabulary `uuid.of`/`uuid.parse`/`uuid.format`/`uuid.now`.
- Text API — **decided** (see [Strings](#strings) below): graphemes are the user-facing unit (`string.length` counts grapheme clusters), segmentation pinned to UAX #29 / Unicode 17.0.0, equality is byte-exact (no normalization), UTF-8 is the canonical bytes↔text encoding. Feeds the metrics rule (ADR-0010).

**Derived-vocabulary enablers** ([ADR-0197](adr/0197-derived-vocab-enablers.md)). `ground(x)` tests resolvedness with no unresolved variable leaf anywhere (including nested in boxes/lists/maps; never throws; a non-ground map key fails); `value.type_name(out, value)` binds the runtime type name — `int`, `float`, `string`, `bytes`, `box` (lists are boxes), `map`, or `var` for an unresolved variable; `predicate.arity(out, p)` returns a clause's visible parameter count (inline literal or clause value; non-callables throw `type_mismatch("predicate", received)`, capturing the ClauseCall contract). `int.and`/`int.or`/`int.xor`/`int.not`/`int.shl`/`int.shr` are the scalar bitwise ops documented under [Bytes](#bytes), and `int.div`/`int.mod` are the exact-integer floor-division/modulo pair described above. These are the native primitives the migrated roster clauses are written over. The roster's shared throwing strict-slot checks are DB-resident glossary predicates: `list.ensure(l)`, `map.ensure(m)`, `string.ensure(s)`, `int.ensure(x)` (throws expected `number`), and `ground.ensure(x)` (throws `ground`/`var`). They succeed silently or throw the exact `db.error.type_mismatch` box and never bind; the roster clauses call them instead of repeating the type checks ([ADR-0198](adr/0198-quick-roster-tier-boundary.md)).

**Runtime type checks.** The primitive type expressions double as predicates — one entity, two readings (the `range.to`/`ok` overload precedent): `int(x)`, `string(x)`, `map(x)`, `box(x)` succeed iff `x` derefs to a value of that type. `box` accepts any box regardless of shape — lists included, lists being boxes; `map` fails lists for the same reason. The checks never throw: a value of another type fails the predicate — mismatch is the no answer these predicates exist to produce (they are the checks the operation families throw `type_mismatch` with) — and an unresolved argument fails too, so they are order-sensitive (`int(x), x = 1` fails; `x = 1, int(x)` proceeds). `box` is overloaded one arity further, into the box value's structural view: `box(v, id, items)` unifies `v` with the box whose id is `id` and whose items are `items` — `v` resolved the predicate decomposes (the id slot reads the entity reference, the 0-item box form whose head is the id; the items slot a list, so decomposing a list yields its `list()` id), `v` unresolved it constructs; the never-throws rule covers the ill-shaped slots — a compound box value in the id slot (a box value, not an id), a non-list in the items slot, an unresolved slot in construct mode (construction needs a concrete id). `float/1` joined with its value form (ADR-0026 — float literals and the reserved `inf`/`nan` landed); `bytes/1` joined with ADR-0027's literal landing. The general conformity walker over compound type expressions — schema refs, `db.shape`, `union`, `list.of` — is landed as the glossary-resident `type.check(expr, value)` (database.md § Conformity; ADR-0003): the unary predicates are its primitive-ref spellings, the compound cases glossary clauses (the cycle-guarded membership walk `type.check.reaches` behind the schema-ref case).

### Foundational types (shared dependencies)

- `option` / `result` values — **decided**: they exist as the `ok`/`fail` value triple (see [Booleans, options, and results](#booleans-options-and-results) below); the multi-solution question is resolved in place there too.
- Geometry values — plain `point` and `size` with component-wise arithmetic; the **one coordinate vocabulary**, shared with the display protocol's stored geometry, element-tree props, and event payloads ([ADR-0131](adr/0131-geometry-shape-cleanup.md)). **Decided** — see [Geometry](#geometry) below (the `rect` value family retired at ADR-0131, reopens on the first hit-testing/clipping consumer; transforms deferred).
- Random source — **decided** (ADR-0018): randomness is a `use` effect with no generator value; see [Random](#random) above.
- Producers/streams — **decided** (ADR-0046): the producer convention — no first-class stream value; a producer is a `[state0, item, state]` clause value; see [Producers](#producers) below.

### Booleans, options, and results

`ok` and `fail` are the standard library's value-and-control pair. They follow the fail/throw taxonomy of [ADR-0011](adr/0011-effects-and-cancellation.md): `fail`/`throw` are the two control signals, and `ok`/`fail` reify them as ordinary values so combinators and data structures can carry them.

**The `ok`/`fail` value triple.** `ok`/`fail` are overloaded by arity into three readings:

<!-- prettier-ignore -->
| Reading | Success | Failure | Analogue |
| --- | --- | --- | --- |
| boolean | `ok()` | `fail()` | `true` / `false` |
| option | `ok(value)` | `fail()` | `Some(value)` / `None` |
| result | `ok(value)` | `fail(error)` | `Ok(value)` / `Err(error)` |

The same names also exist as **predicates**: `ok()` is a predicate that always succeeds with exactly one solution, `fail()` a predicate that always fails (language.md "Success and failure"); the predicate reading shares the arity-zero spelling `ok()`/`fail()` with the boolean value reading.

**Value → control.** A value becomes control by unification: unifying `fail()` against a computed value fails the enclosing predicate — this is the ordinary failure signal, consumed by control flow. Thrown errors are reified through `expect.eq(expected, received, thrown)`: it checks `expected` against `received` by unification and throws `thrown` on mismatch. Directionality follows the `catch`-matching rule of ADR-0011 decision 5 ("matches by unification"): `expected` may contain variables unifying with ground terms in `received`, but not vice versa.

**Runtime vs. test assertions.** `expect.eq` is the runtime assertion. Its test-predicate analogues — `test.ok(predicate)`, `test.fail(predicate)`, `test.eq(expected, received)` — are **DB-resident clauses** (ADR-0025's Tier-M migration), not builtins: they throw a **report** value, `report(message, span(0, 0, 0))`, on assertion failure — the unit-test-suitable diagnostic (glossary `report`, `db.shape([string(), span()])`; the zero span is the no-position — richer diagnostics are a separate follow-up) that the glossary test runner renders. `test.ok` counts its wrapped predicate's solutions (`list.count(n, predicate)` — enumerate to quiescence) and succeeds with exactly one solution when n ≥ 1 (a try/then/else block over the count — ADR-0030(6) block syntax; solutions beyond the first are consumed, not propagated); `test.fail` is the mirror (any solution throws, reporting the count, singular/plural via `=` on n); `test.eq` is a try/then/else block over unification, the mismatch report built with `string.display` + `string.concat` on the failure side. Messages: `test.ok: <predicate> had no solutions`, `test.fail: <predicate> had <n> solution(s)`, `test.eq: expected <e>, received <r>`. The wrapped predicate may be a call form, an inline clause literal (free parameter slots enumerate as fresh variables), or a variable carrying either — and a throw _inside_ the wrapped predicate propagates as-is: an error, not an assertion failure. Being session-shadowable clauses, they can be redefined per session; the heads are no longer reserved for definitions. (See the `test()` attr examples in language.md's glossary-entry format section.)

**Running tests from language.** `test.run(result, predicate)` (ADR-0071) is the test runner's in-language surface: it enumerates the wrapped predicate under the runner's per-run rollback (ADR-0064's machine snapshot/restore — db, both checkouts, the ident table, the entropy source, and scheduler residue restore around the run) and binds `result` to `ok()` on at least one solution without a throw, `fail(detail)` otherwise — the cargo gate's verdicts verbatim: a thrown `report` renders its message slot, any other throw renders display-style, zero solutions the plain no-solutions line, a parameterized or non-runnable stored clause its own line. A stored clause value follows the `test()` attr contract: the zero-parameter shape runs as written, and so does the **description shape** ([ADR-0072](adr/0072-test-description.md)) — one ground string parameter is the test's description, rendering metadata the report lines and `test.view` show in place of the clause, never part of the detail. Any other parameterized clause is not runnable as written (there are no call arguments to unify); call forms and inline clause literals follow the `test.ok` convention. The run is side-effect-free **by machinery**, not by trusting tests to behave — so the call is a pure read and view render clauses may run tests; `test.view` is the standard view that does (browser.md "Views"), and the cargo harness shares the verdict logic. A test pinning specific draws provides a handler over the head (ADR-0018's seeded-handler pattern), as the harness already requires.

**Control → value (lifting).** Three higher-order predicates lift the control outcome of a predicate into a value (constructed result first, clause-valued predicate in tail position, per ADR-0006). All three are **DB-resident glossary clauses** — vocabulary over the control-flow primitives, never builtins (the ADR-0025 audit criterion: policy over primitives belongs in the glossary):

- `boolean(out, predicate)` — `out` is `ok()` if `predicate` succeeds, `fail()` if it has zero solutions. The wrapped predicate is a plain predicate under the `test.ok` convention — call form, inline clause literal, or a variable carrying either (no value slot: value-producing predicates are `option`/`result`'s). A throw inside `predicate` propagates — lifting throws is `result`'s job.
- `option(out, predicate)` — `out` is `ok(value)` if `predicate` succeeds with exactly one solution binding the value slot, `fail()` if it has zero solutions. The value slot rides **apply's prepend convention**: the lift runs `apply([value], predicate)`, so a partial call binds out-first — `option(o, map.get(m, k))` reads `map.get(value, m, k)`, `option(o, list.first(l))` reads `list.first(value, l)` (ADR-0006's out-first payoff) — and a 0-item box calls a named clause with the slot (`five()` reads `five(value)`; the code-in-DB route for arbitrary bodies). A predicate with no open slot misses at the prepended arity — valueless predicates are `boolean`'s. A throw inside `predicate` propagates.
- `result(out, predicate)` — `out` is `ok(value)` if `predicate` succeeds, `fail(error)` if `predicate` throws `error` — any thrown value reifies through the catch-all handler, engine errors and user values alike; zero solutions yields `fail()` with no error component. Result always yields exactly one solution: the determinism assertion reifies too (`fail(db.error.multiple_solutions(count))`), riding inside the catch.

Landed structure (the `test.ok` count-then-branch shape — the soft cut's per-solution then-flow would otherwise leak the predicate's multiplicity into the converter):

```
// boolean:
[out, predicate]::
    list.count(n, predicate)
    try n > 1
    then throw(db.error.multiple_solutions(n))
    else try n = 1 then out = ok() else out = fail() end
    end
end

// option (the success branch re-runs the applied predicate once to bind value):
[out, predicate]::
    list.count(n, apply([value], predicate))
    try n > 1
    then throw(db.error.multiple_solutions(n))
    else try n = 1 then apply([value], predicate), out = ok(value) else out = fail() end
    end
end

// result — option's structure under the catch-all:
[out, predicate]::
    catch(err:: out = fail(err) end, [option's structure])
end
```

Two deviations from the original sketches, both discovered in the implementation: the count-then-branch structure replaces the bare soft cut (the soft cut flows one solution per try candidate through the then block — a multi-solution predicate would make the converter itself multi-solution); and the handler is the bare-variable catch-all `err::` (the sketch's `error(err)::` pattern matches only boxes shaped `error(err)` — but throw accepts any value, ADR-0011, and the contract is "fail(error) if predicate throws"). The success branch's re-run of the applied predicate (option/result) exists because the count enumeration checkpoints state — the collect discipline — so the binding arrives from the re-run: predicates must be pure under re-execution.

**Exactly-one-solution semantics.** The converters produce exactly one solution (`result` via the catch, the others by construction). If the wrapped predicate yields **multiple** solutions, that is an **error** — not silently ignored: lifting asserts the predicate is deterministic, and the assertion throws `db.error.multiple_solutions(count)` (the enum case that joined for these converters — the "joins when concrete need appears" path, as `db.error.constraint` did for the write stand-ins). A predicate with **zero** solutions succeeds via the else/fail branch. This resolves the previously-open multi-solution question in place.

**Terminology.** Converting control outcomes into values is called **lift/lifting** (functional-programming provenance); the converter predicates are the lift predicates.

### Geometry

The geometry family is two plain box values — `point` and `size` — with component-wise arithmetic, and it is the **one coordinate vocabulary**: the display protocol's stored geometry (`ui.morph.position`/`ui.morph.size`), its element-tree props (`ui.section.position() => point(...)`), and its event payloads (`ui.event.click(point(...))`) all carry the same values ([ADR-0131](adr/0131-geometry-shape-cleanup.md) — the retired `ui.position`/`ui.size` protocol spellings folded into the core values; there is no frame-edge conversion, stored geometry is the protocol geometry). Transforms (matrices, rotation) are explicitly out of scope (#46, resolved in place and amended by ADR-0131).

**Value types.** Both are box values:

- `point` — `db.shape([float(), float()])`: (x, y), floats — subpixel rendering within the logical grid. The orientation is top-left origin, y-down.
- `size` — `db.shape([float(), float()])`: (width, height). Width/height may be any floats at the value level; non-negative is a convention of use, not an invariant.

**Structural typing, stated plainly.** `point` and `size` share the same `[float(), float()]` shape, so the engine cannot distinguish them — the point/size separation is **by convention**, not engine-checked. The operation set is designed around that fact rather than pretending otherwise.

**Arithmetic.** Component-wise, output-first argument order per ADR-0006 / language.md "Argument order":

- `point.add(out, a, b)` — point + point → point (translation composition).
- `point.sub(out, a, b)` — point − point → point (displacement).
- `point.translate(out, p, s)` — move a point by a size. This is the dedicated point+size operation: `point.add` stays point+point, so intent is legible at call sites even though the engine cannot enforce it.
- `size.add(out, a, b)`, `size.sub(out, a, b)` — component-wise.
- `size.scale(out, s, size)` — component-wise scalar multiply.

**Retired: the `rect` value family.** `rect` (origin + size, `db.shape([point(), size()])`) and its four ops (`rect.contains.point`, `rect.contains.rect`, `rect.intersect`, `rect.union`) retired at [ADR-0131](adr/0131-geometry-shape-cleanup.md) with zero call sites — morphs and `ui.rect` both define origin and size independently, and nothing composed a rect value. Not decided against forever: hit-testing and clipping are the consumers that compose rects, and the ops rejoin when that need lands. The old conversion story (`ui.position.of`/`ui.size.of`, the `rect`→`ui.rect` deferral) retires with it — there is no second geometry vocabulary left to convert to.

**Transforms are out of scope** per the #46 decision.

### Ranges

The range family is the generation/membership primitive for bounded integer domains — and the retired arithmetic range clauses, collapsed into one entity with two readings ([ADR-0017](adr/0017-range-values-and-goals.md)). Decided in the ADR; definitions are in the glossary.

- `range` — the range type (schema, `db.schema(db.schema())`).
- `range.to` — half-open member, `db.shape([int(), int()])`. **Value form** `range.to(min, max)` is the range `[min, max)`; **predicate form** `range.to(out, min, max)` holds for `out ∈ [min, max)`.
- `range.through` — inclusive member, same shape. Predicate form `range.through(out, min, max)` holds for `out ∈ [min, max]` — predicate-level convenience (≈ `range.to(out, min, max+1)`).

`range.to`/`range.through` remain native primitives; `range/2` (membership/iteration over a carried range value) is a DB-resident glossary clause over `range.to` ([ADR-0198](adr/0198-quick-roster-tier-boundary.md)), preserving its range-to-head check, item-bound throws, and infinite-max behavior.

**One entity, two readings.** In call position a range entity is a predicate (`range.to(n, 0, 10)` — three arguments); in box position it is a value (`range.to(0, 10)` — a two-item box). Disambiguation is by arity. The `apply` prepend rule composes: `apply([n], range.to(0, 10))` ≡ `range.to(n, 0, 10)`; the explicit membership/iteration spelling is `range(n, my_range)`.

**Generation and testing.** With `out` unbound the range predicate enumerates; with `out` ground it tests — both by construction of the primitive's definition, no steadfastness issue. `list = [n * n for range.to(n, 1, 3)]`.

**Infinite ranges.** `_` bounds are valid in predicate position and as a partially-ground value, but iteration over them must be bounded by `collect_while` or cancellation (ADR-0011); interpreter-phase confirmation is flagged in the ADR. `collect.take` over an unbounded range producer is the advertised termination story — see [Producers](#producers) below.

### Producers

A **producer** is a clause value of exactly three parameters `[state0, item, state]` (ADR-0044 decision 5's pinned shape): it maps a state to zero or more (item, next-state) solutions. Producers are the language's lazy-sequence story — **decided** ([ADR-0046](adr/0046-streams-producer-convention.md)): there is no first-class stream value and no `stream` namespace. The pull protocol is `apply` — `apply([state0, item, state], producer)` is one pull, item and next state per solution, zero solutions is exhaustion; composition (map, filter, zip, concatenation) is producer clauses whose states are composites, calling sub-producers by `apply` — code-as-data instead of a combinator library.

**Consumers.** The builtin consumers are the collection family: `collect_while(result, final_state, init_state, producer)` (bounded collection in production order) and `collect.stop(final)` (early completion). Derived consumers land as DB-resident glossary clauses — the ADR-0033 direction: `collect.take(result, final_state, init_state, n, producer)` takes the first n items and binds `final_state` to the **rest** — the producer's state positioned after the taken items, the resumption point — making exactly min(n, available) pulls, so an infinite producer terminates after n pulls and a producer shorter than n ends by exhaustion.

**Environment-sourced sequences.** A sequence from outside the computation — UI events, file lines, clock ticks — is a producer backed by a `use` effect: one event per pull, the servicing handler's queue the stream's storage, never a value (ADR-0046 decision 4; the same channel as `random` and `uuid.now`). Reopen triggers for a first-class value: stored/resumable mid-stream state in the DB; multiplexed event consumption beyond one handler queue (browser.md's event vocabulary will cite this reading).

### Lists

`list` is a core value — `[a, b]` is sugar for the `list` box ([language.md](language.md) "Values"), ordered and immutable; the stdlib's role is the operation vocabulary over it. One failure convention governs the family: **out slots unify** — binding when unbound, checking when bound (the arithmetic-predicate discipline); **input slots are strict** — a non-list operand throws `db.error.type_mismatch("list", received)` (`string.concat`'s discipline; a deref'd unbound variable reports `var`); **absence, emptiness, and out-of-bounds fail the predicate** — zero solutions, the ordinary signal, never a throw (lift via `option` when a value is wanted). `list.length`, `list.first`, `list.rest`, `list.append`, `list.concat`, `list.reverse`, `list.index`, `list.map`, and `list.filter` are DB-resident glossary clauses over the remaining primitives ([ADR-0198](adr/0198-quick-roster-tier-boundary.md)); `list.cons`, `list.at`, `list.member`, and `list.sort` stay native.

**Operations** (output first, ADR-0006):

- `list.length(out, l)` — the item count.
- `list.first(out, l)`, `list.rest(out, l)` — the first item and the rest; an empty list fails the predicate.
- `list.cons(cons, head, tail)` — the list structural view, `box/3`'s head+tail reading ([ADR-0114](adr/0114-list-cons.md)): a resolved `cons` decomposes (unresolved slots bind, resolved ones check), an unresolved `cons` constructs `[head, ...tail]` (order-sensitive — construction needs concrete items); empty-list decomposition and any non-list operand fail the predicate, the `box/3` never-throws discipline, never a throw. The paired spelling of `list.first` + `list.rest`; lone accesses stay with them.
- `list.append(out, a, b)` — `a` followed by `b`.
- `list.at(out, l, i)` — the 0-based item; out of bounds or negative fails the predicate; a non-int index throws `type_mismatch("number", received)` (the range-predicate bound discipline).
- `list.index(out, x, l)` — the 0-based position of the first item equal to `x` (exact value equality); absent fails the predicate — the reverse mode of `list.at`, deterministic, no choicepoint.
- `list.member(x, l)` — membership, **one predicate two readings** (the range-predicate precedent): a resolved `x` tests (one solution or none, no choicepoint); an unresolved `x` enumerates the items in order, one solution per unifying item — duplicates preserved, a partially-ground probe binding its variables per candidate.
- `list.reverse(out, l)`.
- `list.sort(out, l)` — stable sort by the **standard value ordering** — the type-tag-first total order that sorts map keys and indexes (glossary `value`), not the numeric infix comparisons (ADR-0024). The `ord.*` predicate family ([ADR-0037](adr/0037-ordering-vocabulary.md), [Ordering](#ordering)) names this ordering as predicates; this operation does not need it, and sorting by an alternative ordering is deferred comparator work.
- `list.concat(out, lists)` — flatten one level; every element of `lists` must itself be a list (a non-list element throws).
- `list.map(out, l, f)` — apply the function clause `f` to each item in order, collecting its outputs. `f` is a two-parameter `[out, x]::` clause — the `parser.map` convention ([Parsing](#parsing)), output first: `x` receives the item, and every solution's `out` is collected (a multi-solution `f` contributes all its outputs; an item for which `f` has zero solutions contributes nothing — the collect filter reading). Any other parameter count fails the predicate (the `apply` length-check reading).
- `list.filter(out, l, p)` — keep the items for which the one-parameter predicate clause `p` succeeds — at least one solution; solutions beyond the first are consumed, the `test.ok` counting semantics.

**Function arguments ride the collect machinery.** `list.map`/`list.filter` accept the same two forms `list.collect` does (ADR-0014's collect-clause contract): an inline clause literal, or a variable bound to a stored clause value. The derived spellings — `[apply([y, x], f) for list.member(x, l)]` and friends — compose anywhere, including inside stored clauses: inline clause literals capture lexically (ADR-0033), so a stored clause CAN carry these definitions over its own arguments. The migration has landed: the nine list operations above are glossary `predicate()` clauses using `predicate.arity` to fail wrong-arity functions before iteration; each carries a glossary entry with `db.doc` + executable tests. Deferred: `list.sort` remains native ([#aece28bbfde4](backlog/aece28bbfde4-list-sort-map-mutation-clauses.md)).

Deferred (not decided against): slicing/take/drop, `list.last`, zip, index enumeration (every matching index), group-by — add on concrete need.

### Maps

A brace collection is a sorted map that doubles as a set (ADR-0004/0005): keys ground at insertion, values may carry variables, a key-only item is a set member, and entries order by the standard value ordering of their keys. The operation vocabulary follows the lists convention — strict input slots (`type_mismatch("map", received)`), unifying out slots, absence fails the predicate — with two decided exceptions noted below.

**Operations** (output first, ADR-0006):

- `map.length(out, m)` — the entry count (set members included). `map.length`, `map.member`, `map.get`, `map.values`, and `map.items` are DB-resident glossary clauses ([ADR-0198](adr/0198-quick-roster-tier-boundary.md)) over the native primitives `map.keys`, `map.item`, `map.put`, `map.remove`; their strictness, ground-key, and set-member contracts are unchanged.
- `map.member(k, m)` — presence test, set members included. A resolved key tests by exact equality (deterministic — keys are unique); an unresolved key reads **existentially** — succeeds iff the map has at least one entry, binding nothing (`map.member(_, m)` is the non-empty test).
- `map.get(out, m, k)` — the **option reading** (the ok/fail value triple; the `string.utf8.decode` precedent — the outcome is a value, so callers branch on it without losing the solution): `ok(v)` for a pair entry, `fail()` when `k` is absent or a key-only set member. Always exactly one solution; distinguish absence from set-membership via `map.member`.
- `map.put(out, m, k, v)` — insert or replace (the `map.collect` last-wins rule); the value may carry variables. A non-ground key **fails the predicate** — ADR-0004's decided insertion rule, not a throw.
- `map.remove(out, m, k)` — the key removed entirely (pair or set member); an absent key is a no-op. The key must be **ground**: `map.get` and `map.remove` throw `type_mismatch("ground", "var")` on a non-ground key (the `db.transact` ground discipline — lookups are pure functions of their inputs).
- `map.item(k, v, m)` — the **pair generator** in key order, one predicate two readings (the range-predicate precedent): a resolved `k` is deterministic — at most one solution, the entry's value unified; an absent key or a key-only set member yields nothing (`item` enumerates pairs only — they have no value); an unresolved `k` enumerates pairs whose key unifies, the value slot checking (resolved) or unifying (unresolved) per candidate.
- `map.keys(out, m)` — all keys, set members included, in key order.
- `map.values(out, m)` — the pair values in key order (set members have no value).
- `map.items(out, m)` — every entry as a `[k, v]` list in key order, **lossless**: a set member's item is `[k, fail()]` (the option reading of its absent value).

Deferred (not decided against): `map.merge`, function-valued update, set algebra (union/intersection/difference — today the set reading is served by `map.member`/`map.keys`); map unification stays open (question 31). `map.put`/`map.remove` remain native pending a mixed set/pair map builder ([#aece28bbfde4](backlog/aece28bbfde4-list-sort-map-mutation-clauses.md)); each operation carries a glossary entry with `db.doc` + executable tests.

### Ordering

Every value admits the **standard value ordering** — the type-tag-first total order with fixed NaN placement (glossary `value`) that sorts map keys, brace collections, index keys, and `list.sort` output. [ADR-0037](adr/0037-ordering-vocabulary.md) makes that ordering callable as the `ord.*` family, each member with a glossary entry; [ADR-0038](adr/0038-ordering-family-as-glossary-clauses.md) fixes the landing split: `ord.cmp` is the one native builtin — the primitive that reads the value ordering and constructs the case values — and the rest of the family (the wrappers, the selectors) is defined in language as DB-resident glossary clauses over it (the `boolean`/`option`/`result` path), callable wherever the glossary is loaded; the ordering _values_ stay core-seeded, so a bare session can construct and compare them but not ask the wrappers.

**The three-way result is an enum.** `ord.ordering` is an enum-type schema (the `db.error` pattern) whose cases are 0-item boxes: `ord.lt()`, `ord.eq()`, `ord.gt()`. The enum extends `db.type()` via `db.schema.extends` — a type expression, and a receiver head type-member-matches any case (`ord.ordering(o):: …`) — and the engine constructs ordering values in a bare session, so the enum and its cases are core-seeded. `ord.eq()` coincides with `=` succeeding: the ordering's Equal is value equality (the `src/value.rs` invariant).

**The family** (output first, ADR-0006; subject-first for the wrappers, the `range.to` reading):

- `ord.cmp(out, a, b)` — out unifies with the ordering case of `a` against `b`.
- `ord.min(out, a, b)` / `ord.max(out, a, b)` — the lesser/greater input. A tie unifies out with the **first** argument — deterministic by construction, and safe because a tie means the values are `=`-equal, so either unifies.
- `ord.lt(a, b)` / `ord.le(a, b)` / `ord.gt(a, b)` / `ord.ge(a, b)` — succeed or fail, never throw. Case and predicate share a name, arity-disjoint (the `ok`/`fail` precedent). No `ord.eq/2`: `=` already is the value-ordering equality (ADR-0026), so a wrapper would duplicate it.

**No strict input slots — there is nothing to strictness-check.** Every value admits the ordering, so no `type_mismatch` exists anywhere in the family: the only failure is an **unresolved input** (the order-sensitivity discipline: `ord.cmp(o, u, 1), u = 0` fails; `u = 0, ord.cmp(o, u, 1)` proceeds). Out slots unify. Every member is deterministic — exactly one solution per ground input, no choicepoints, no generator reading.

**What comes free.** The family delegates to the value ordering unchanged: NaN sorts greatest (the IEEE totalOrder placement), and the type tags order wholesale — all ints precede all floats (`ord.cmp(o, 1.5, 2)` is `ord.gt()`: numerically less, tag-wise after). Numeric cross-type comparison stays the infix operators' business (ADR-0024), never this family's.

**Strings compare by code-point order.** Collated comparison — case-insensitivity, locale rules, natural sort — is a different ordering, exactly as numeric comparison is a different ordering: it gets its own vocabulary under its own decision, never an option flag on `ord.*` (this supersedes the ADR-0024(5) rider's framing). Undefined today; nothing blocks on it.

Deferred (not decided against): comparator-driven generic algorithms — sort-by-key, clause-valued comparators, `list.sort` by an alternative ordering — buildable since ADR-0033's clause values, but a separate higher-order-surface decision.

### Explicitly out of scope

JSON/interchange formats (values are already data), regex (combinators cover it), units/quantities, filesystem paths (the database is the world).

## Invariants

- All stdlib values are immutable and admit the total value ordering (type-tag-first, fixed NaN placement) — see glossary `value`.
- Stdlib types are ordinary schemas/entities: no special engine privileges beyond what other schemas get, except where an ADR says otherwise.
- Spans are defined once here and reused, never redefined per subsystem; primitives live in the language core, and their operation vocabulary is defined once here for the same reason.
- Geometry values (`point`, `size`) are immutable, admit the total value ordering (as boxes), and use the display protocol's coordinate orientation (top-left origin, y-down) — one vocabulary, no conversion ([ADR-0131](adr/0131-geometry-shape-cleanup.md)).
- String operations are deterministic under the pinned Unicode version (17.0.0); string equality is byte-exact (no normalization).
- List, map, and bytes operations follow one failure convention: out slots unify (binding when unbound, checking when bound); input slots are strict — a wrong type throws `db.error.type_mismatch`, and a lookup key must be ground; absence, emptiness, and out-of-bounds fail the predicate — zero solutions, never a throw. `map.get` and the checked decodes (`string.utf8.decode`, `bytes.hex.decode`, `bytes.base64.decode`) carry their outcomes as values (the ok/fail option reading), and `map.put`'s non-ground key fails the predicate (ADR-0004). The generators `list.member`/`map.item` enumerate when their probe slots are unresolved (the range-predicate precedent). (ADR-0028)
- The `ord.*` family has no strict input slots — every value admits the ordering, so no `type_mismatch` exists in it: unresolved inputs fail, out slots unify, and every member is deterministic (ADR-0037).
- The enabler vocabulary preserves its failure conventions ([ADR-0197](adr/0197-derived-vocab-enablers.md)): `ground/1` and `predicate.arity/2` fail or throw as documented, `value.type_name/2` always succeeds except a non-ground map key, `string.find`/`string.slice` bounds violations fail while type errors throw, `bytes.of` is strict throughout, and scalar `int.*` ops throw `type_mismatch` for non-number operands, out-of-range shift counts, or a zero divisor.
- Error values are ordinary box values admitting the total value ordering; `db.error` is an enum-type schema whose cases are schema entities (ADR-0016); throw accepts any value, and the standard error vocabulary is convention and convenience, never enforced by the engine.
- Spans count bytes of the UTF-8 string (0-based offset; 1-based line and byte column; LF separator, no normalization, tabs one byte). Parsers are deterministic — at most one solution per input — and parse failures are values: `fail(db.error.parse(...))`, never a throw inside combinator flow.

## Open Questions

Open questions are tracked in the backlog, not here. See [DESIGN.md](DESIGN.md#backlog-index) for the index and [`backlog/`](backlog/) for the item files.
