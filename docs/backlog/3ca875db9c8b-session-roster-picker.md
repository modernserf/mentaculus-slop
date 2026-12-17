# #3ca875db9c8b — Session roster and picker: reopen a session

- **Kind**: decided, dormant
- **Status**: reopen when a consumer holds several sessions
- **Origin**: `docs/browser.md`; ADR-0062, ADR-0221
- **Depends on**: —
- **Blocks**: —

## Question

ADR-0221 registers `demo.morph.new.repl.session`, so sessions can be minted from the create menu and multiple session morphs can coexist on one screen, each editing its own `repl.session` entity independently. What is not built is a way to reopen or pick among existing sessions: every created session is reachable only where its morph is mounted, and the home board's repl link still opens the single demo session. A session roster or picker (over `repl.session` entities, presumably in the create/REPL flow) is deferred until a consumer actually holds several sessions and needs to reopen one; the lean is not to add a roster surface or a home-link change before that trigger fires.
