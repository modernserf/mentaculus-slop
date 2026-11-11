# ADR-0028: Bytes operations — the byte-indexed family and hex/base64 encodings

- **Status**: Accepted
- **Date**: 2026-11-10

## Context

The bytes operation family is the stdlib-owned follow-up ADR-0027 named and
deferred: "the bytes operation family — length, concatenation, slicing,
indexing, hex/base64 rendering — undecided and stdlib-owned." The literal
itself has landed and is enforced (`$`-prefixed hex, ADR-0027): bytes are
constructible in source, and the value model's ordering and unification arms
are exercised. So is the bytes↔text pair — `string.utf8.encode`/
`string.utf8.decode` shipped with the strings pass (stdlib.md "Strings").
What does not exist is any way to *manipulate* a bytes value: no length, no
extraction, no composition, no inspection. A `$6869` can be built, stored,
compared, and printed — and nothing else. Even `string.utf8.decode`'s output
is more usable than its input.

Downstream consumers wait: `pattern.data` byte packing (ADR-0002's separate
deferral — packing needs at least length/slice/at to build), the bytecode
cache's `db.bytecode.code` attr (inspection; eventually a digest), image
representation (#26 — base64 data URLs are the browser interchange path), and
a runtime construction path for bytes the source never wrote: the literal
only covers source-time constants, so bytes arriving as text (user input,
loaded data) have no way in — `bytes.hex.decode` is that path.

Forces:

- **One unit; no user-facing ruling needed.** The strings pass spent its
  decision budget on which unit users see (graphemes, pinned to UAX #29),
  demoting bytes to the explicit secondary view. Bytes have no such fork:
  the byte is the storage unit *and* the addressing unit. The family's
  freedom is all in conventions — bounds, strictness, emptiness — not units.
- **The failure convention already exists.** The lists/maps ruling (stdlib.md
  "Lists") pinned it: input slots are strict (`db.error.type_mismatch`), out
  slots unify, absence/out-of-bounds fails the predicate — zero solutions, never
  a throw. A second convention for bytes would be drift dressed as design;
  inheritance is the decision to make before any operation is named.
- **Checked decodes are established form.** `string.utf8.decode` and
  `map.get` fixed the ok/fail value reading for outcomes callers branch on
  without losing the solution. Both text encodings of bytes (hex, base64)
  are *parses of strings*, so they ride the same reading: trivial encode,
  checked decode.
- **Canonical forms only.** The byte-exact ethic (strings: no normalization;
  ADR-0027: the printer decides presentation) constrains the encodings: hex
  is the literal's canonical digit form, base64 is strict RFC 4648. Every
  lenient variant accepted — whitespace, unpadded input, `_` separators in a
  *string* encoding — is a second format the language must remember forever.
- **The scope note names the set; the pass keeps it minimal.** ADR-0027
  lists length/concat/slice/at plus hex/base64. Everything beyond waits on
  concrete need — the lists/maps pattern, whose deferred lists grow only
  when a consumer appears.
- **Engine-side placement is forced for now.** Stored-clause vocabulary over
  arguments is blocked by the inline-clause capture question (#57), and byte
  operations on the native `Vec<u8>` are engine-shaped anyway — the
  `string.concat`/`list.*` precedent exactly.

## Decision

1. **Family prefix `bytes.`, native builtins.** The vocabulary joins the
   engine's static builtin table (the `string.*`/`list.*`/`map.*`
   precedent), each member carrying a glossary entry — `db.doc` +
   executable tests, `db.schema(predicate.builtin())`, no `predicate()` clause (the
   operator precedent, ADR-0024). Names are dotted idents, arity-disjoint
   from the type expression `bytes()` (the `map`/`map.get` coexistence).
2. **The byte is the unit; indices are 0-based.** `bytes.length` counts
   bytes; `bytes.at`/`bytes.slice` address by byte offset — the same 0-based
   convention as `list.at` and span offsets (stdlib.md "Parsing"). No
   secondary view exists to name.
3. **The failure convention is inherited, not invented** — the lists/maps
   ruling verbatim: input slots are strict (`db.error.type_mismatch("bytes",
   received)`; a deref'd unbound variable reports `var`), out slots unify
   (binding when unbound, checking when bound), out-of-bounds and bad bounds
   fail the predicate — zero solutions, never a throw. The checked decodes below
   are the one exception, carrying their outcome as a value (the ok/fail
   reading), as `map.get` is for the maps family. Order-sensitivity follows:
   an unresolved input fails (`bytes.length(out, u), u = $ff` fails;
   `u = $ff, bytes.length(out, u)` proceeds), the runtime-check discipline.
4. **The core four** (output first, ADR-0006):
   - `bytes.length(out, b)` — the byte count.
   - `bytes.concat(out, a, b)` — concatenation; **binary**, the
     `string.concat` mirror. No `+` overload: the operator set is fixed and
     numeric (ADR-0012), so composition is a stdlib predicate — the same
     ruling strings made, bytes inherit without re-deriving it.
   - `bytes.at(out, b, i)` — the 0-based byte as an **int in [0, 255]**;
     negative or ≥ length fails the predicate; a non-int index throws
     `type_mismatch("number", received)` (the `list.at` bound discipline).
     An int, not a 1-byte bytes value: the single-byte datum is numeric, and
     the one escape hatch from opacity should compose with arithmetic
     (`bytes.at(b, 0) + 1`) directly; wrapping it back into bytes is
     `bytes.concat`'s or the literal's job.
   - `bytes.slice(out, b, start, end)` — the half-open `[start, end)`
     sub-sequence (the `range.to` convention). Bounds are checked **exactly**:
     a negative bound, `end` beyond the length, or `start > end` fails the
     predicate; `start = end` is the empty bytes value. **No clamping** —
     ADR-0027's `$0100`-says-what-it-means argument applied to bounds:
     silent clamping is padding, and padding hides intent.
5. **Encodings are pairs, named by the data.** utf8 is an encoding *of*
   text — hence `string.utf8.*`; hex and base64 are encodings *of* bytes —
   hence `bytes.hex.*` and `bytes.base64.*`, the string being only the
   carrier. The family names the data, never the carrier; both pairs are
   trivial-encode/checked-decode, the `string.utf8` shape. The scope note's
   "hex/base64 rendering" is upgraded to pairs deliberately: an encoding
   with no checked parse is a printer detail, not an interchange format —
   and the decode side is the runtime construction path for bytes arriving
   as text, which no other operation provides.
6. **The hex pair.** `bytes.hex.encode(out, b)` — lowercase hex, no
   separators, no `$`: ADR-0027(6)'s canonical printer digit form rendered
   as a value (digests, logs, interchange). Always succeeds for bytes input;
   empty bytes encode to the empty string. `bytes.hex.decode(out, s)` —
   `ok(bytes)` for a valid even-length hex string, **case-insensitive**
   (the literal lexer's acceptance: `$FF` and `$ff` are one literal, and a
   decode that rejects one would be a second convention), `fail()` for odd
   length or a non-hex digit; the empty string is `ok($)`. **`_` is not
   accepted**: separators are authoring sugar in source *syntax*
   (ADR-0027 decision 1), not a property of the encoding; the canonical
   form is separator-free, and accepting both would be two formats.
7. **The base64 pair.** `bytes.base64.encode(out, b)` — the RFC 4648 §4
   basic alphabet (`A–Z a–z 0–9 + /`), `=`-padded: the browser alphabet,
   the data-URL path #26's image work will ride. Always succeeds; empty
   bytes encode to the empty string. `bytes.base64.decode(out, s)` —
   `ok(bytes)` for valid canonical base64, `fail()` otherwise; **strict**:
   no whitespace, unpadded input rejected, and non-canonical trailing bits
   rejected (RFC 4648 §3.5's zero-bit tolerance is a MAY — byte-exactness
   pins the reject, so each base64 string decodes to exactly one bytes
   value). The empty string is `ok($)`. A non-string input to either decode
   throws `type_mismatch("string", received)` — malformed *content* is the
   checked case the ok/fail reading exists for; a wrong type is the
   operation families' type_mismatch (the `string.utf8.decode` split).
8. **Empty-bytes closure.** Every member accepts the empty bytes value with
   its ordinary behavior — length 0, `concat` identity, `slice(b, 0, 0)` is
   `$`, both decodes of the empty string are `ok($)` — no empty special
   cases that throw or normalize. This is ADR-0027's round-trip-closure
   reasoning at the operation layer: emptiness is constructible
   (`$`), so it must be usable everywhere.
9. **No comparison vocabulary.** The total ordering (ADR-0027(8)) *is* the
   comparison — byte-lexicographic within the tag, already serving map keys
   and indexes. The infix operators stay numeric (ADR-0024); ordering as
   predicates is the `ord.*` family's open question (#56), which a
   `bytes.compare` would duplicate for one type. Every member of this
   family is deterministic — exactly one solution per ground input, no
   choicepoints, no generator reading (enumeration is deferred, below).

Not touched (mirroring ADR-0027's scope note): `pattern.data` bit packing —
ADR-0002's separate rider, now *writable* against this vocabulary but still
its own decision (it may want bit-level operations, not these); image
encoding (#26 — base64 here is its likely interchange primitive, decided;
the encoding itself is not); digest/hash (a bytes→fixed-bytes family —
add on concrete need, likely with the bytecode cache or #26); subsequence
search (`bytes.find`), the byte-value reverse index (`bytes.index`, the
`list.index` mirror), construction from a list of ints (`bytes.of`),
split/join, prefix/suffix, repeat, bitwise operations, the range-value
overload of `slice` bounds, and the URL-safe base64 variant — all deferred,
not decided against, the lists/maps way. String collation stays #56's —
never bytes' business.

## Consequences

- Bytes become manipulable: `pattern.data` packing is unblocked (its rider
  can be written against length/slice/at), the bytecode cache inspectable,
  images have their interchange primitive, and decode output — bytes the
  source never wrote — can finally be taken apart.
- The builtin table grows eight entries, and the exact-set drift test
  (`doc_tests.rs`) grows with it in the same pass. Eight glossary entries
  (`bytes.length` … `bytes.base64.decode`) land with the implementation —
  `db.doc` + executable tests each, including the empty-value cases and
  one `type_mismatch` throw per strict slot.
- Doc updates this ADR retires conditions on: stdlib.md's Primitives bytes
  bullet (operation vocabulary decided), the lists/maps failure-convention
  invariant (bytes join it; `string.utf8.decode` joins the ok/fail
  enumeration), DESIGN.md's concept map (a bytes row, the string row's
  sibling), language.md's bytes-literal bullet (family pointer), and the
  glossary `bytes()` entry's See pointer ("Bytes" now exists).
- Implementation pass (engine): eight natives in `builtins.rs`
  (`string_concat`'s strictness shape throughout; hex and base64 hand-rolled
  against pinned tables — two table encodings are not a dependency), the
  dispatch arms in `machine.rs`, the drift test, REPL transcript tests, and
  round-trip tests: encode∘decode identity over a corpus including the empty
  value, and the printer agreement pin — `$` + `bytes.hex.encode(b)` must
  equal the printer's rendering of `b`.
- Follow-ups, in natural order: `pattern.data` byte packing (ADR-0002's
  rider); image encoding (#26, riding base64); digest/hash on concrete
  need; the deferred list above grows the lists/maps way — on need, never
  speculatively.
