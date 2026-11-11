# ADR-0027: Bytes literal — `$`-prefixed hex

- **Status**: Accepted
- **Date**: 2026-11-10

## Context

Open question #29 (language.md): the concrete syntax for byte data. The value
model is already complete — `ValueData::Bytes(Vec<u8>)` sorts in the total
ordering (tag between strings and boxes, byte-lexicographic within),
unifies byte-exactly, stores as an EAV value, and is `ground`. But nothing
in the engine can construct one: there is no literal and no operation that
produces bytes. `bytes/1` is deliberately unregistered (registering it would
document ahead of the engine), the printer's bytes arm renders the
unreachable `<bytes>` placeholder — violating nothing today, but violating
ADR-0022(f) the moment a bytes value exists — and `LowerError::NotYetImplemented`
names the bytes literal as "the likeliest next rider": the same staging the
float deferral used before ADR-0026.

Downstream consumers wait on this: `pattern.data` bit masks (ADR-0002), the
bytecode cache's `db.bytecode.code` attr, image representation (#26), and the
stdlib bytes family (stdlib.md lists its operation vocabulary as undecided).

The float precedent (ADR-0026) is the template: one decision covering the
concrete spelling, the construction path, the printer rendering, and the
runtime type check, with the round-trip guarantee (ADR-0022(f)) as the hard
constraint — every value the engine can hold must be renderable to syntax
the parser takes back.

Forces:

- **Density doesn't matter; canonical form does.** The database stores bytes
  as binary (`Vec<u8>`); the textual form is surface only — source, REPL
  transcripts, docs. Hex doubles the size; that is irrelevant. What matters:
  a value the source can name, the printer can render, and the parser can
  take back — byte-identically.
- **Every bytes value must be printable.** The DB can hold bytes the source
  never wrote: an empty `db.bytecode.code`, `string.utf8.encode` output. A
  syntax with no spelling for some constructible value re-opens the
  round-trip hole ADR-0026(10) closed for floats.
- **`$` is free and on-theme.** No current token or operator uses `$`; it is
  the classic Mac Pascal/assembler hex spelling — fitting the environment's
  Smalltalk/Mac/Oberon lineage, with ADR-0002's classic-Mac patterns the
  motivating consumer. The alternatives carry other heritages: `0x` is
  C-flavored, `16r` Smalltalk's. `$` wins on heritage and brevity.
- **Unification and ordering are already decoupled from the syntax.** The
  value ordering (map keys, indexes, sort) and the unifier's bytes arm sit
  implemented but unexercisable, as the float arms did before ADR-0026. The
  literal only has to produce canonical values; equality and exactness need
  no new machinery.

## Decision

1. **Spelling**: `$` followed by an **even number of hex digits**
   (case-insensitive `0-9`, `a-f`, `A-F`), `_` allowed **between** two hex
   digits as a visual separator: `$A9F4_F00F`, `$6869`, `$00`, `$ff`. Zero
   digits is a valid even count: **`$` alone is the empty bytes value**.
   Evenness keeps the literal's meaning purely lexical — an odd digit run
   has no canonical byte split, and padding is not a convention the language
   should remember (`$100` is an error; `$0100` says what it means). The
   empty spelling is not a convenience — it is round-trip closure: the DB
   can hold an empty bytes value (an empty bytecode cache entry, an encoded
   empty string), and the printer must render something the parser takes
   back (ADR-0022(f)). A stray `$` in source lexes as empty bytes rather
   than erroring; it surfaces immediately downstream (type mismatches,
   map-key failures) instead of silently corrupting.
2. **Lexing**: a new `TokType::Bytes`, mirroring the float lexer's error
   style ("malformed float literal"):
   - `$` followed by a hex digit: consume the run of hex digits and `_`.
     A `_` is accepted only when flanked by hex digits — leading, trailing,
     or doubled `_` is a "misplaced `_` in bytes literal" error. If the
     character stopping the run is an identifier character, or the run's
     hex-digit count is odd, it is a "malformed bytes literal" error —
     this catches `$abc`, `$100`, and near-misses like `$a9g4` (which must
     not silently lex as `$a9` plus the ident `g4`).
   - `$` followed by a non-hex-digit: the empty bytes literal — unless the
     character is an identifier character (`$xyz`, `$_`), which is an
     "expected hex digit after `$`" error.
   The token keeps the raw slice in `Tok.text` (like `Str`); decoding
   happens at the parser.
3. **Parsing**: a new `Ast::Bytes(Vec<u8>)` decodes the token, case-folded —
   `$FF` and `$ff` are the same literal. **No unary-minus fold**: the fold
   peek matches Int/Float only, so `-$A9` is the inert unary box
   `-(bytes)`, same as `-(x)` over any non-numeric (ADR-0026(9)
   precedent) — bytes have no sign to fold.
4. **Lowering**: `Ast::Bytes` lowers to a new `Term::Bytes(Vec<u8>)` (the
   `Term::Float` path is the model, rename arm included). With the literal
   landed, `LowerError::NotYetImplemented` has no current rider and is
   **removed** — floats retired its first use; bytes were its staged second.
5. **Materialization**: the machine's `Term::Bytes` arm produces
   `Value::bytes`. No construction-time canonicalization is needed beyond
   case-folding — the NaN-canonicalization analog is vacuous, since hex
   decode yields canonical bytes.
6. **Printing**: `render_bytes` emits the canonical form — `$` plus
   lowercase hex, **no separators** — for every bytes value, empty included
   (`$`), and joins the standing round-trip suite. The printer, not the
   author, decides presentation; transcripts are stable and byte-exact.
7. **`bytes/1`** joins the runtime type-check builtin family (`int/1`,
   `float/1`, `string/1`, `map/1`, `box/1`): succeeds iff the argument
   derefs to a bytes value, fails otherwise — never throws, order-sensitive
   — the joining condition the glossary's `bytes()` entry already states.
8. **Equality and ordering, now exercisable, pinned**: `=` is exact byte
   equality (the unifier's `Bytes`/`Bytes` arm); the total ordering places
   bytes between strings and boxes, byte-lexicographic within (value.rs;
   database.md's total-ordering requirement) — so bytes work unchanged as
   map keys and index keys. **No numeric-equality analog**: `==` stays
   float-only — bytes have no inexactness gap for a second equality to
   bridge.
9. **Semantics are the value model's, not the syntax's.** Bytes are
   immutable, opaque, byte-exact — never a list of ints, never coercing to
   or from strings. Text↔bytes is `string.utf8.encode`/`string.utf8.decode`
   (decided; the trivial-encode/checked-decode pair), not literal spelling.

Not touched (mirroring ADR-0026's scope note): the bytes operation family —
length, concatenation, slicing, indexing, hex/base64 rendering — undecided
and stdlib-owned; `string.utf8.encode`/`decode` (decided, unimplemented —
the natural next rider); `pattern.data` byte packing — ADR-0002's separate
deferral, not decided by this syntax; image encoding (#26).

## Consequences

- Bytes become constructible: the unifier's, ordering's, and printer's
  bytes arms go from unreachable to exercised; patterns and bytecode cache
  entries become writable in source; `bytes/1` exists; the round-trip
  guarantee closes over the whole primitive set (`int`, `float`, `string`,
  `bytes`).
- The grammar grows one token type and one AST/IR variant each. The lexer's
  `$` branch now owns the character: any other future use of `$` needs a
  different spelling or a disambiguation rule.
- Long blobs read poorly without separators — acceptable. The canonical
  printer form is for the machine; source authors have `_`. If long blobs
  become common in source (image data, #26), a second spelling can be added
  later as another constructor, not an amendment to this one.
- Implementation pass (front end): lexer, parser, lowering, machine,
  printer, `bytes/1` in the builtin table, round-trip and REPL transcript
  tests — and the doc updates this ADR retires conditions on: language.md's
  enforced-subset paragraph, the glossary's `bytes()` entry ("no predicate form
  yet" lapses once `bytes/1` exists, in the same pass as the builtin-table
  drift test requires), stdlib.md's runtime-check paragraph, and the
  `NotYetImplemented`/placeholder comments in lower.rs, printer.rs, and
  builtins.rs.
- Follow-ups, in natural order: `string.utf8.encode`/`decode` (decided;
  gives bytes a non-literal construction path); the bytes operation family
  ADR (stdlib-owned); `pattern.data` byte packing (ADR-0002's rider); image
  encoding (#26).
