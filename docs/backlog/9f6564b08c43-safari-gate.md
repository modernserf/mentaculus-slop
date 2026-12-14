# #9f6564b08c43 — Confirm the ADR-0051 gate on real Safari

- **Kind**: decided, unbuilt (manual verification)
- **Status**: open
- **Origin**: ADR-0051; `opfs-smoke/README.md`
- **Depends on**: macOS hardware
- **Blocks**: closing the deployment gate

## Task

Confirm the ADR-0051 deployment gate on real Safari (macOS-only). The Playwright WebKit row in `opfs-smoke/README.md` is the engine proxy: it exposes the API and passed the harness rows, but Safari proper is the remaining verification.
