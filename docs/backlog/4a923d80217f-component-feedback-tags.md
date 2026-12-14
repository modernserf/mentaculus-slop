# #4a923d80217f — Component feedback and tag hygiene

- **Kind**: decided, unbuilt
- **Status**: open
- **Origin**: `docs/workstreams/inspector-sections.md`, `docs/workstreams/gesture-feedback.md`; ADR-0139, ADR-0146
- **Depends on**: —
- **Blocks**: consistent component feedback

## Task

The inspector extension rows and the slideshow editor rows carry no pressed chrome yet; the roster's feedback pass supplies it through ADR-0139's prop. The tag namespace is shared between the pane and its per-view extension by authoring discipline and dispatch order, not by any mechanism — a collision-avoidance rule is wanted. Stretch-to-fit button labels remain deferred to the ADR-0079 layout vocabulary, with the entity editor's save bar as the named reopen condition.
