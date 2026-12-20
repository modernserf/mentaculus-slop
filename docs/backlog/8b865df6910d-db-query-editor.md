# #8b865df6910d — The db.query create-and-edit surface (the stored-query editor)

- **Kind**: undecided
- **Status**: open
- **Origin**: inspector create-tier inventory triage; ADR-0060, ADR-0025, ADR-0135, ADR-0146
- **Depends on**: —
- **Blocks**: —

## Question

Stored queries are first-class vocabulary (ADR-0060 puns `db.query` as the stored-query schema; members implement `db.query.rows` with `db.query.filter`/`.limit`/`.select`/`.label` extra data), and the punned default view renders a query's listing. But every stored query in the environment is a pinned source definition — `db.tx.history`, `demo.view.query`, `demo.view.mark`, `demo.history.query`, `demo.history.mark`, `demo.board_morphs.query`, `demo.create.constructors`, `demo.slideshow.available` — and the inspector inventory found no path that mints or edits one: the constructor registry (ADR-0135) has no `db.query` member, and ADR-0146's `db.command.edit`/`db.command.submit` cover command batches only, not a query's rows clause.

Note (2026-12-20): the view-param inspector pass ([ADR-0270](../adr/0270-the-view-param-inspector-contract.md), [ADR-0271](../adr/0271-standard-view-param-inspector-sections.md)) added an inspector stepper for `db.query.limit` (bounded/unbounded presentation narrowing); `filter` and `select` stay out of the inspector by contract — query authoring belongs here.

Two halves, one decided and one not:

- **The creator is decided-cheap.** A degenerate no-form constructor (the `demo.morph.new.value` shape) — mint a bare `db.query` member and mount its punned view — is registry data, not machinery. Nothing about it is open.
- **The editor is the question.** A stored query's substance is its `db.query.rows` clause — a db-resident clause (ADR-0025), not a batch, so `db.command.edit`'s buffer model does not transfer as-is. Does the editing surface reuse `value.editor` over a source spelling, extend the ADR-0146 command-editor shape to a second clause family, or grow a query-specific field model (filter/limit/select as form fields, rows as source)? Each reading buys a different amount of the self-hosting stack.

Related but distinct: #cb0caa3ed136 (per-row result views) is about how rows _render_; #db8d120f0a4d is about engine-visible queries. Neither touches authoring. Reopen with the first consumer who wants to author a query from the environment; that consumer suggests the ADR.
