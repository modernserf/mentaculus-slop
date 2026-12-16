# #15d60e2faf4a — Board export delivery: file write, export command, clipboard, download

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/board-export.md`; ADR-0195, ADR-0196
- **Depends on**: —
- **Blocks**: a comfortable export workflow outside the REPL console

## Task

The board export's v1 delivery is a bound string printed with `log(text)` (native CLI stdout; in the browser, devtools `console.log` plus a `repl.entry` output value). The remaining decided work is delivery beyond that console path: a file-writing/export command or REPL verb that writes the exported block to a chosen source file, clipboard copy, browser download, and any transcript-selection affordance for the output entry. The browser shell has no clipboard or download path today, so that work is UI/shell work beyond the pure read of `ui.board.export`. Whole-deck export and assigning idents in the UI remain separate decisions; source-level id references for unnamed targets are tracked as #c88d6bfabee2.
