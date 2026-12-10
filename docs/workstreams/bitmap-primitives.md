# Workstream: bitmap-primitives

Charter (seeded from triage in the primary workspace): grow the `bitmap` value family from per-pixel access to drawing and compositing primitives — a uniform-fill constructor (size + encoding + pixel value), a pure Bresenham line ported wholesale from the demo pixel editor, and a CopyBits-style region blit — as value-level predicates over the `(size, encoding, data)` triple in the ADR-0075 packing, with the QuickDraw lineage as design guidance and an ADR recording what translates to our immutable-log environment and what does not.

## Problem

The landed vocabulary (ADR-0075, WORKPLAN 7.25) is pixel-level only: `bitmap.of` (the validation gate), `bitmap.get`/`bitmap.set` (one pixel), `bitmap.put` (a pixel list at one value). Nothing composes above it:

**No creation story.** Authoring a blank or filled bitmap in language means hand-writing every byte — there is no way to derive uniform data from a size and a fill value. `bytes.at`/`slice`/`concat` cannot express a run of N fill bytes, and the stride arithmetic is out-of-language by ADR-0075's own ruling (`bitmap.of` exists precisely because nothing in-language may hand-pack). Every authoring site must transact literal bytes.

**The demo carries family vocabulary hostage.** The pixel editor's stroke pipeline includes a Bresenham walk — `demo.bitmap.editor.line(out, from, to)` plus `demo.bitmap.editor.line.walk` — that is pure plane geometry: no bitmap, no encoding, no demo state, returning exactly the `bitmap.position` cell list `bitmap.put` consumes. It belongs beside `bitmap.put` as the family's line primitive; the demo namespace is the wrong home for it (the `demo.editor.*` → standard-view promotion precedent runs the other way).

**No compositing.** Copying a region between bitmaps is inexpressible without hand-rolled per-pixel loops over two triples at the call site. The compositor has a mono1 blit code path; the language has nothing. Blitting is the workhorse the demo's board art, icon composition, and any future sprite/tile work all want.

## The QuickDraw lineage (guidance, not gospel)

The house conventions are already Mac-flavored — ADR-0075 pinned `pattern`'s packing as "the classic Mac convention": row-major, whole-byte padded, MSB-first, bit 1 = ink, top-left origin. QuickDraw's shape for each ask:

- **`NewBitMap` + `FillRect`** → the fill: QuickDraw fills through a mutable `BitMap` record under the current port's pen and pattern state; our fill is a pure constructor — `(size, encoding, v) → data` — with the packing invariant constructor-checked like `bitmap.of`.
- **`CopyBits`** → the blit: source bitmap + source rect + destination point + transfer mode, clipped to the destination bounds. QuickDraw's 1-bit transfer modes (`srcCopy`, `srcOr`, `srcXor`, `srcBic`) are per-pixel bit ops; color QuickDraw routes through alpha/source-over, which is already rgba8's landed paint convention (ADR-0075 decision 3).
- **`LineTo`** → the line: QuickDraw's line state (`MoveTo`/`LineTo` pen position) has no analogue — our line is pure `(from, to) → pixel list`, the walk the demo already proved out.

What does **not** translate, and should be recorded as such in the ADR: the graphics-port/current-pen mutable state machine (our predicates are pure; state lives in the log as typed-command attr values), color QuickDraw's stored-RGB model (color resolves at draw time — palettes ride the view, ADR-0075 decision 4), first-class Regions (a region handle machinery our rect-shaped MVP has no consumer for), and the full 8-mode transfer matrix (our debuting encodings are mono1 and rgba8; modes beyond the natural bit ops and source-over have no consumer yet).

## Decisions already made at triage (do not relitigate)

- **Value-level over the `(size, encoding, data)` triple**, matching `bitmap.put`'s shape — fill and blit take raw triples, not entity refs; reading the entity's attrs into slots stays the caller's job (the demo commands already do).
- **The line port is behavior-preserving**: `demo.bitmap.editor.line`/`.walk` retire onto `bitmap.line`/`bitmap.line.walk` (same walk, same test expectations modulo the namespace), the demo stroke pipeline retargets, goldens untouched.
- **Blit clips; fill and per-pixel writes fail.** CopyBits semantics for the blit — the source rect clipped to source bounds, the destination run clipped to destination bounds (the compositor's render-tolerant ethos) — while `bitmap.put`'s out-of-bounds-veto discipline stands for the pixel-list path.
- **No compositor, protocol, or render changes.** This is language vocabulary over values; the compositor's decode-and-blit path is untouched (its own follow-ups ride other rows). New builtins land in `src/interp/builtins.rs` beside `bitmap.put` with the both-sides message-clause discipline.
- **Palette is a question, not a commitment.** Fill's value slot is per-encoding (mono1 the int, rgba8 the `[r, g, b, a]` list); whether `bitmap.encoding.indexed4()`/`.indexed8()` and the `bitmap.palette` view attr (the ADR-0093 amendment reserved the name) debut in this workstream is an ADR decision below. No palettes stored on bitmaps regardless — ADR-0075 decision 4 is settled.

## ADR questions (decide in the ADR, don't relitigate the lean)

- **Fill shape and construction**: the signature (`bitmap.fill(out, size, encoding, v)`) and how uniform bytes get built — a `bytes.repeat` addition to the bytes vocabulary that a glossary predicate composes, or fill as a builtin computing the packed bytes directly. Whether a region-fill variant (QuickDraw's `FillRect` proper — fill a rect inside an existing bitmap) lands now or waits for the blit's region representation.
- **The palette fork**: stay mono1/rgba8 (indexed modes keep waiting for their palette consumer, per ADR-0075 decision 3), or debut `indexed4`/`indexed8` + the `bitmap.palette` view attr here because fill is exactly the consumer that makes "fill color" meaningful for them.
- **Blit signature and region representation**: region as two `bitmap.position` corners, a `[x, y, w, h]` quadruple, or a new `bitmap.rect` value (`ui.rect` is a render primitive, not a geometry value; the `bitmap.position` precedent — ADR-0119 — says mint a plane value only when a second consumer appears). Arity pressure against the code-shape findings (ADR-0116): a cross-encoding blit carries two full triples — does cross-encoding land at all, or does blit require matching encodings first?
- **Transfer modes**: the minimal mono1 set (copy/or/xor/bic — QuickDraw's exact four, natural bit ops), rgba8 as source-over only (the compositor's convention; do any other modes make sense value-level?), and whether mono1-onto-rgba8 stencil blits (the `pattern`-blit relationship) are in or out.
- **Builtin vs glossary composition**: blit and fill as `predicate.builtin()` (stride/packing arithmetic out-of-language, matching `bitmap.put`) vs glossary predicates composed over `bitmap.get`/`put` loops (expressible for blit, but O(region) per-pixel solutions — the determinism is fine, the cost is the question ADR-0075's costs section already flags for large bitmaps).

## Slices

1. **ADR: the bitmap primitives vocabulary** — the fill/line/blit decisions, the QuickDraw translation record, the palette fork, builtin-vs-composed; DESIGN.md's ADR index updated in the same slice.
2. **`bitmap.fill`** — the creation story per the ADR (builtin or new bytes vocabulary), packing tests pinning uniform fills for both encodings.
3. **`bitmap.line`** — the walk ported wholesale, `demo.bitmap.editor.line`/`.walk` retired, the demo stroke pipeline retargeted, goldens untouched.
4. **`bitmap.blit`** — region copy with CopyBits clipping and the decided mode set (cross-encoding per the ADR), tests pinning clip edges, mode semantics, and stride-crossing regions.

## Gates

`cargo +nightly fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index lines (+ any open-question rows the ADR resolves).
- `docs/WORKPLAN.md` — an unsequenced row recording the landed slices.
- `docs/stdlib.md` — the Bitmaps section's predicate list grows beside the landed vocabulary.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or other workstreams' charters.

Status: merged into main on 2026-12-10.
