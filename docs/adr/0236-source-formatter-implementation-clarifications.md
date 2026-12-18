# ADR-0236: Source formatter implementation clarifications — hard-separator safety, delimiter hugs, and paragraph-broken clause attrs

- **Status**: Accepted
- **Date**: 2026-12-18

> **Amended by [ADR-0241](0241-kr-hugging.md):** decision 4's multi-argument exclusion is lifted; the hug extends to all-composite calls, and decision 1's comma regime is restated by line-sharing.

## Context

[ADR-0235](0235-source-formatter.md) decided the `.mnt` source formatter's trivia model, comment attachment, blank-line policy, 100-column layout walk, and correctness gate. Landing the walk over the real corpus surfaced four places where the rules, read literally, either contradict each other or leave a choice that would be a silent divergence between the code and the record. This amendment records the resolutions; everything in ADR-0235 stands otherwise.

Forces:

- **The value-equality gate is the contract.** `parse(format(src))` must equal `parse(src)` as values and formatting must be idempotent over the corpus and fixtures ([ADR-0235](0235-source-formatter.md) decision 8). A layout rule that makes the parser fold two items together is not allowed to stand.
- **The parser is untouched.** Commas and newlines are interchangeable separators except that operator lookahead crosses newlines (soft) but never commas (hard). Leading-operator continuation (`a = 1` ⏎ `+ 2`) is one predicate; the box-head carve-out (`op(` after a newline) is a fresh item.
- **The corpus is the house style.** The hand-written `mnt/` sources consistently keep multi-line collection arguments attached to their call's opening delimiter (`db.doc([`, `ui.rect({`) and keep clause attrs as paragraphs.

## Decision

1. **Hard-separator safety at a broken item boundary.** ADR-0235 decision 7's newline separator stands for every broken boundary **except** one: when the next item's first code token is an infix operator (`+ - * / = == != < > <= >=`) and is not immediately followed by `(`, a newline would let the parser's soft operator lookahead continue the previous expression. The formatter writes the hard separator comma after the previous item at that boundary instead. The check is syntactic (first token of the item, and the next token for the `op(` box-head carve-out), not content-dependent, and flat groups keep their comma separators unchanged. All other broken boundaries are comma-free.

2. **Entry clause attrs stay paragraph-broken.** A clause attr directly inside a top-level entry (`foo()::`, `[params]::`, `var::`) is always laid out as a broken keyword-anchored block (`head::` / one body statement per line at +4 / `end` at the construct's indent), even when its flat form would fit the column width. The entry's own attribute list is likewise always one attr per line. Clause literals in expression position (and `try` blocks) retain flat-first: they stay inline when they fit and break at their keyword anchors when they do not. This keeps the clause-paragraph rule and the blank-before-clause-attr rule coherent on every entry.

3. **Infix chains break before operators; a single operator may hug a breaking right operand.** When an infix chain breaks, every top-level operator of the chain starts its continuation line (leading-operator style). A single-operator binary node whose right operand is a breakable composite (box, list, map, comprehension, clause, try, or nested binary) keeps the operator on the left operand's line and lets the right operand break internally (`tree = ui.section(`, `a == foo(`), rather than leading-breaking the operator away from a composite that is breaking on its own line. Atom operands and multi-operator chains take the leading-operator break. This is the reading that matches the corpus's assignment and comparison shape.

4. **The hug.** A broken call (box literal) whose **sole** argument is a delimited composite (`Box`, `List`, or `Map`) that itself must break hugs its delimiters: the child's opener follows the call's opener on the same line, the child's contents indent one level from the call's indent, and the child's closer is followed immediately by the call's closer (`db.doc([` ... `])`, `text.para([` ... `])`). A sole argument that would render flat on its own line is laid out normally on its own indented line. The hug is not applied to multi-argument calls, list/map items, or clause/try blocks. Comments attached before the child disable the hug so their attachment line remains clear.

## Consequences

**Easier:** the value-equality gate holds even when a broken list/map/call item begins with a negative literal, prefix minus, or other infix-operator spelling; the `.mnt` corpus keeps its doc/collection delimiter hugging and clause-paragraph shape under the formatter; the code and ADR-0235 now agree on the choices a reader would otherwise have to infer.

**Harder:** a broken boundary can carry a comma in the operator-leading-item case, so the punctuation rule is conditional rather than purely "newlines everywhere"; entry clause attrs cannot collapse to one-liners even when short; the hug is a call-level exception rather than a property of every group.

**Gates and sync:** the value-equality + idempotence gate is run over `mnt/stdlib/*.mnt`, `mnt/demo.mnt`, `src/test_fixtures.mnt`, and `src/formatter_fixtures.mnt`; the one-time corpus reformat lands with this record, `AGENTS.md`'s Build & Test list gains the formatter `--check` row, backlog item #e60d3e6e0c44 closes, and the lint companion is minted as its own backlog item.
