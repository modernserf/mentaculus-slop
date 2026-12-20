# #b49094bc4d8e — Undo and redo shortcut targeting over the command log

- **Kind**: undecided
- **Status**: open
- **Origin**: Triage for the `undo` workstream (fork 4); ADR-0049, ADR-0059, ADR-0205, ADR-0207, ADR-0267 (undo-unit rows now landed)
- **Depends on**: —
- **Blocks**: keyboard undo/redo gestures

## Question

Undo is an ordinary stamped transaction (`db.tx.undo(target)`) and redo is undo-of-undo, so the command log contains undo rows like any others. That makes the mechanism uniform but leaves global gesture targeting undefined: a "undo the latest transaction" binding that includes undo rows toggles between undo and redo (pressing Undo twice undoes, then redoes), while the classic stack wants Undo to target the newest non-undo transaction and Redo the newest undo row, with undo/redo chains needing a rule for what counts as the newest undo. The `undo` workstream ships only the history view's row gesture (now over undo-unit rows, ADR-0267) and leaves keyboard shortcuts out of scope.

Forces:

- log-relative simplicity and uniformity versus classic undo-stack expectations;
- redo targeting after undo/redo chains and after unrelated transactions land between an undo and a redo;
- any rule must be expressible as a pure query over the `db.tx.command` stamps and tx metadata — no pointer or stack outside the log, since the log is the sole source of truth.

Reopen when a keyboard undo/redo binding is wanted; the history view's rows are the v1 gesture.
