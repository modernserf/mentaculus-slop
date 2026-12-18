# ADR-0241: K&R hugging for all-composite call arguments — the shared-line comma regime

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

[ADR-0235](adr/0235-source-formatter.md) decision 7 made newline the separator in broken groups, and [ADR-0236](adr/0236-source-formatter-implementation-clarifications.md) decision 4 scoped the hug to a breaking call's _sole_ composite argument (`db.doc([` … `])`) — explicitly not multi-argument calls. The reformatted corpus therefore renders the dominant UI constructor shape as a vertical stack:

```
bar = ui.section(
    {
        ui.section.position() => point(0.0, 76.0)
        ui.section.size() => size(w, 24.0)
    }
    [cancel_sec, create_sec]
)
```

Three lines of punctuation around what is one gesture — `ui.section(props, kids)` is the shape the whole browser subsystem is built from. The K&R form keeps the delimiters attached:

```
bar = ui.section({
    ui.section.position() => point(0.0, 76.0)
    ui.section.size() => size(w, 24.0)
}, [cancel_sec, create_sec])
```

Forces bearing on the change:

- **The gates are the contract.** Value equality and idempotence ([ADR-0235](adr/0235-source-formatter.md) decision 8) must re-prove the new layout; the hug decision must re-derive identically from AST + width on every pass.
- **The comma-free rule was justified by indentation.** "Newline is the separator" holds because a one-per-line boundary is marked by indentation alone. In the K&R form two items _share a line_ (`}, [`), and indentation no longer marks the boundary — the sketch itself already carries the comma.
- **Comments need their attachment lines** (the sole-arg hug already disables on an attached comment; [ADR-0236](adr/0236-source-formatter-implementation-clarifications.md) decision 4). Clause and try literals are keyword-anchored, not delimiter-delimited ([ADR-0236](adr/0236-source-formatter-implementation-clarifications.md) decision 2). An atom among the arguments breaks the all-delimited symmetry.
- **The corpus churns once.** `format --check` enforces the current style, so this is a corpus rewrite event, not a local option — the same posture as the original reformat.

## Decision

**The hug extends to a breaking call whose arguments are all delimited composites, and the comma policy is restated by line-sharing: a boundary carries a comma exactly when its items share a line.**

1. **The all-composite hug.** A breaking call (box literal) every argument of which is a delimited composite (`Box`, `List`, `Map`) hugs: each child's opener follows the preceding delimiter (`(` or `,`) on the same line; each child's closer shares the line with what follows it (`,` or the call's closer); children indent one level from the call head's indent; the last closer is followed immediately by the call's closer. Each child lays itself out by its own rules — flat when it fits its remaining width, else broken one-item-per-line — so flat and breaking children mix freely inside one hugged call, minimal per node throughout. The sole-argument hug of [ADR-0236](adr/0236-source-formatter-implementation-clarifications.md) decision 4 is the one-argument special case and stands unchanged, including its flat-fitting-argument rule.

2. **The shared-line comma regime.** [ADR-0235](adr/0235-source-formatter.md) decision 7's phrasing is superseded by a restatement that subsumes it: flat groups are all-commas; one-per-line broken boundaries are comma-free; hugged boundaries — where two items share a line — carry commas (`}, [`, `])`), because there, and only there, indentation no longer marks the boundary. [ADR-0236](adr/0236-source-formatter-implementation-clarifications.md) decision 1's hard-separator safety carve-out (the comma at a newline boundary before an operator-leading item) stands unchanged as the one exception. Flat, broken, hugged, and safety are the four regimes; the rule is one sentence.

3. **The fallbacks stand.** An atom among the arguments — anything not a `Box`, `List`, or `Map` literal — sends the call back to the one-per-line broken form; mixed calls are rare in the corpus and an atom flowing inline would make the hug's shape depend on the atom's width. Clause and try literals are never hugged (keyword-anchored per [ADR-0236](adr/0236-source-formatter-implementation-clarifications.md) decision 2). A comment attached to any argument disables the hug for the whole call — the attachment line stays clear, the sole-arg precedent generalized to call-wide scope.

4. **Gates unchanged.** The value-equality and idempotence gates re-prove the layout (a hugged call re-parses value-identically — the commas are separator punctuation; the hug decision is a pure function of AST + width, so reformatting hugged source is stable). Screenshot goldens are byte-identical: rendering cannot change. The corpus re-churns once under the amended walk, `format --check` enforcing the new style from then on.

## Consequences

**Easier:** the constructor shape reads as one gesture; the punctuation policy becomes line-based — one principle covering flat, broken, and hugged — instead of brokenness-based with a hug exception; nested constructor trees (`ui.section({…}, [ui.rect({…}), …])`) compose recursively by the same rule.

**Costs accepted:** a one-time corpus rewrite of every breaking all-composite call (the `ui.section`/`ui.rect` family across `mnt/stdlib/ui.mnt` and `mnt/demo.mnt` — dozens of sites, mechanical, gate-proven); [ADR-0235](adr/0235-source-formatter.md) decision 7's phrasing is superseded and [ADR-0236](adr/0236-source-formatter-implementation-clarifications.md) decision 4's multi-argument exclusion is lifted, so two records gain amendments-by-reference to this one; the four punctuation regimes are more cases than one rule, accepted for the density they buy.

The vocabulary ledger: no language vocabulary and no gate change — layout only, over the existing notation. The formatter fixtures (`src/formatter_fixtures.mnt`) gain the hugged shapes; the backlog item minted alongside this ADR closes at the workstream's merge.
