# ADR-0001: Core is architecture-agnostic; deployment deferred

- **Status**: Accepted (the deferred deployment decision closed 2026-11-19 by [ADR-0051](0051-deployment-browser-hosted-core.md): the browser hosts the machine)
- **Date**: 2026-09-19

## Context

Mentaculus will be mostly implemented in Rust, but the UI is web-based. Two deployment shapes are viable:

1. **Rust server + JS client.** The database and language core run server-side; a JavaScript client renders the browser layer and exchanges events/updates with the server.
2. **Rust compiled to WASM, run in-browser.** The whole core — database included — runs client-side in a single-page web app.

The tradeoffs hinge on where mutable state lives, since all state lives in the database:

| Concern                                      | Server-side DB                          | Client-side (WASM) DB                          |
| -------------------------------------------- | --------------------------------------- | ---------------------------------------------- |
| Persistence                                  | Server storage, straightforward         | Needs IndexedDB (or similar) persistence layer |
| Sessions                                     | Multi-session / multi-user capable      | Single-user, offline-friendly                  |
| Storage engine                               | Full server-side options                | Constrained to browser storage APIs            |
| View code execution                          | Interpreted server-side; client is thin | Runs in-browser, low latency                   |
| DB round-trips for interactive morph editing | Network latency on every event          | In-process, immediate                          |

## Decision

Build the core — language, DB engine, view logic — as a **platform-neutral Rust crate** (`core`), with thin adapters on top: a `server` binary first, and later a wasm binding crate if that path is chosen. The deployment question (option 1 vs. 2) is **deferred** until we can prototype persistence needs. _(Closed: [ADR-0051](0051-deployment-browser-hosted-core.md) decides it — the browser hosts the machine, a SharedWorker core binding the ADR-0050 storage seam, with the server demoted to a second binding; the platform-neutral-crate decision above stands.)_

## Consequences

- Neither option forecloses the other early; both adapters sit on the same core.
- View code execution differs by option (server interpreter vs. in-browser), so `browser.md`'s execution-model question is blocked on this ADR.
- Deciding requires evidence: prototype the persistence layer under each shape and compare.

## Decision Criteria

Choose deployment based on:

1. **Persistence requirements** — how durable and how heavy the database workload is; browser storage (IndexedDB) adequacy.
2. **Multi-client needs** — whether multi-session/multi-user is a predicate.
3. **Latency of DB round-trips for interactive morph editing** — whether network-latency transactions are acceptable for live dragging/editing.
