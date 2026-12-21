# ADR-0051: Deployment — the browser hosts the machine: a SharedWorker core, an OPFS-bound log, and multi-window display clients

- **Status**: Accepted (2026-11-19, on the decision-7 gate — see the acceptance note at the end)
- **Date**: 2026-11-18

## Context

ADR-0001 fixed the architecture — the core (language, DB engine, view logic) as a platform-neutral Rust crate with thin adapters — and deferred the deployment shape: a Rust server + JS client, versus the core compiled to WASM running in the browser. Deferral was "until we can prototype persistence needs," with three decision criteria: the persistence workload and browser-storage adequacy; multi-client needs; and DB round-trip latency for interactive morph editing. Three landed decisions have since re-scored those criteria, and one platform fact resolves the objection that kept the fork open.

- **ADR-0050 dissolved the persistence criterion.** The durable form is an append-and-replay frame log behind an engine-internal, substrate-agnostic seam; deployment now chooses a _binding_ (files vs. browser storage), not a storage redesign — ADR-0050's own consequence section weakens the 6.1 → 7.1 edge from "informs" to "provides the seam for." The known workload (one frame per commit, ADR-0050 decision 3) is small enough that both substrates bind it; the residual difference is crash-safety tooling ergonomics, not adequacy.
- **7.2's landed renderer added a fourth criterion, and it cuts one way.** ADR-0010 makes the browser the compositor of protocol messages. The reference compositor (`src/render/`) — the deterministic rasterizer, the published metrics, the wrap rule — is Rust. A JS client must reimplement that module and hold metric conformance across two implementations forever, with 7.6's golden tests as a permanent cross-implementation discipline; a WASM client runs the same Rust in the window — conformance by construction.
- **ADR-0049 removed the server's strongest temptation.** Approval is accountability and policy, not a security boundary; a server deployment invites pretending otherwise. The boundary semantics are already decided and do not need a server process to host them.

The objection plain WASM never answered: per-tab cores fork the state — two windows are two machines with no shared truth — and no cross-tab locking primitive exists for OPFS to repair that after the fact. The platform facts resolve it directly:

- **The SharedWorker** is one process per origin, alive while any window holds a port to it and killed when the last closes. That is precisely "the machine is booted while someone is using it." The Service Worker is rejected as host: its idle-kill lifetime (~30s) and event-woken restarts make "the machine is running" a fiction the browser revokes at will — it is built for request interception, not compute hosting.
- **OPFS sync access handles** (`FileSystemFileHandle.createSyncAccessHandle`) are worker-only, synchronous, and **exclusive per file** — a second context cannot open a file while a handle is held. Exclusivity does not merely permit a single-owner design; it requires one. The SharedWorker is that owner, and cross-window coordination dissolves by construction (no Web Locks, no coordination protocol) rather than by design.

Re-scoring ADR-0001's criteria against what has landed:

| Criterion (ADR-0001)         | Verdict now             | Why                                                                                                                                                                           |
| ---------------------------- | ----------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Persistence workload         | dissolved               | One small frame per commit (ADR-0050 decision 3); both substrates bind the seam; the residual is crash-safety tooling ergonomics, not adequacy                                |
| Multi-client needs           | favors a shared machine | v1 is a single-user personal environment, but multi-window state sharing is expected on day one; cross-user collaboration stays future (ADR-0043's merge is its backbone)     |
| Interactive-editing latency  | softened                | Drag ghosts and gesture commits are browser-local per ADR-0010's two-tier gesture shape; what remains is view-execution latency, which in-browser hosting eliminates entirely |
| Compositor conformance (new) | decisive, one way       | The browser composites the messages (ADR-0010); a JS client pays double-implementation drift forever (7.6), a WASM client is conformance by construction                      |

## Decision

### 1. The core is browser-hosted: the machine runs in a SharedWorker

One SharedWorker per origin hosts the machine — the WASM core: interpreter, database, task table, view execution, emit. Display windows are clients: each applies protocol messages to its own message-log cache (ADR-0010's reproducible cache) and composites with the same Rust rasterizer compiled to WASM; input events flow window → machine over the port through the ordinary send/command path (ADR-0049). A new window catches up by replaying the worker's cached messages — multi-window catch-up is exactly a log replay, and the reproducible cache makes it exact. Rejected alternatives, with reasons: the Service Worker host (lifetime contract above) and plain per-tab WASM (state forks across tabs; no cross-context OPFS locking exists to reconcile it).

### 2. The ADR-0050 seam binds to OPFS sync access handles

Load is read + replay; append is write + flush per frame — one commit, one frame, ADR-0050 decision 3 unchanged. The crash posture ports verbatim: a torn tail is truncated, mid-log corruption fails the load loudly. Handle exclusivity makes the worker the log's sole owner — serialization by construction, no Web Locks, no protocol. `navigator.storage.persist()` is requested for the origin (eviction protection for a machine the user considers theirs). Backups remain file copies: export is the log file itself — ADR-0050 decision 7's posture carried across.

### 3. Machines are named logs

The durable unit per machine is one log file; a connection names its machine, with one default machine per origin. Fully independent windows are simply clients of different machines living in the same worker — one task table each, lazy-loaded at first connection, idle logs closed and evicted. Storage-layer independence is file separation; the seam does not care. Abandoned machines become 5.4's retention/GC problem, eventually surfaced through a management view.

### 4. View execution is in-worker (resolves #11); the wire is the MessagePort

Views run in the worker — zero network round-trips, so #11's "purely latency/round-trip budget" question resolves to a zero budget. ADR-0010's messages cross postMessage (structured clone); this is 7.10's wire format, the resource-upload channel included. Each connection is a first-class client with a machine-assigned id. Per-port message order is guaranteed (MessagePort preserves order); cross-port arrival order is environment input — boundary nondeterminism of the same kind as OS scheduling, so ADR-0018's determinism stance is unaffected: the machine stays deterministic given arrival order, and the deterministic-`provide` testing mechanism pins schedules exactly as it already does.

### 5. The Rust server demotes to a second binding of the same seam

The server stays the dev-harness/CI binding — its file-backed log is 6.2's first implementation — and the future shape for cross-user collaboration (riding ADR-0043's merge semantics) and background compute. ADR-0001's "both adapters sit on the same core" consequence stands with the emphasis flipped: the browser adapter is the user-facing deployment, the server adapter is infrastructure, and the log format is common to both.

### 6. Lifecycle: the machine dies with the last window

The SharedWorker exists only while a client port exists; the last window closing ends the session. Durable state is the log, so nothing is lost — but nothing runs headless: no background compute, no effects outliving the UI. Accepted for v1; the eventual answers (a server binding, or PWA keepalive) ride the same seam when a need arrives. Cold start is WASM compile + log replay — replay cost is measured when logs are real (compaction is 5.4's). Private browsing yields an ephemeral machine — acceptable, and arguably correct for the mode.

### 7. Acceptance gate: the cross-browser OPFS flush smoke test

Sync-access-handle write+flush reliability is load-bearing, and OPFS implementations have a bumpy history (Safari especially). Acceptance of this ADR is gated on a smoke test over Chrome, Firefox, and Safari: append frames, kill the context uncleanly, reload, and verify the committed prefix survives per ADR-0050's posture. The harness lives at `opfs-smoke/` — four static files, no build step; a SharedWorker writer holds the log's sync access handle for its lifetime (decision 1–2's posture in miniature) and a fresh dedicated worker plays the post-reload replay, byte-mirroring `src/storage.rs`'s frame codec and crash posture so a torn tail truncates and mid-file corruption fails loudly exactly as the core would. Its README carries the per-browser procedure, pass criteria, and the results table the acceptance records. Failure falls back to an async IndexedDB binding behind the same seam — still worker-owned, still single-owner, the crash posture weakening to the substrate's transactional semantics — with every other decision here standing.

## Consequences

- **7.1 resolves on acceptance, and three neighbors move with it.** 7.3/#11 is decided (in-worker view execution); 7.10's wire format is pinned (structured clone over MessagePort, resource upload included); 7.3's reconciler diff-half lives in-window over the message stream, owning 7.9's paint-order refinement.
- **Compositor conformance is by construction.** 7.6's cross-implementation drift concern dissolves: the golden tests still pin reference bytes, and the browser now computes with the same code that produced them.
- **Multi-window sharing is free; multi-user stays future.** Same-origin windows share one machine for the price of a port; cross-user collaboration waits for the server binding (decision 5) and rides ADR-0043.
- **ADR-0049's "ADR-0001-era extensions" get their environment.** The boundary is the MessagePort; all same-origin windows are one user for v1, so approver identity stays deferred until a second principal can exist, and boundary-internal channel flow is unchanged.
- **The security posture is origin isolation**, consistent with ADR-0049: accountability and policy, not a security boundary — the worker is not a sandbox for hostile code, and the design does not pretend otherwise.
- **The dev loop keeps ADR-0050's dev mode** — edit source, reload assets, reattach; boot replays minus boot frames. What is lost is the server's shell-level log inspectability (OPFS files are not `ls`-able from a terminal); log export/inspection tooling becomes a small real need, deferred until a corpus exists — the ADR-0050 recovery-tooling stance.
- **On acceptance, ADR-0001 gains a pointer here**: its core-as-platform-neutral-crate decision stands; the deployment fork it deferred closes as "browser-hosted, decided by ADR-0051."
- **Degradation paths are documented, not deliverables**: no SharedWorker (pre-16 Safari) means per-tab WASM without cross-window sharing; no sync access handles means the IndexedDB binding of decision 7.
- **Deferred, not decided here**: cross-device sync; background/scheduled compute; the machine-management surface; SharedWorker-absent fallbacks as shipped code.

## Acceptance note (2026-11-19)

The decision-7 gate ran via the harness at `opfs-smoke/` — a SharedWorker writer and a fresh-context
verifier byte-mirroring `src/storage.rs`'s frame codec and crash posture, driven largely by a
Playwright runner (`automate.mjs`) that kills real browser process trees with SIGKILL for the
unclean modes. Fourteen rows, all PASS (`opfs-smoke/README.md` is the record). Two findings are
material to these decisions:

- **Chromium (157/159) and Gecko (159) withhold `createSyncAccessHandle` from the SharedWorker
  realm** — dedicated-worker realms expose it. With decision 1 hosting the machine in a
  SharedWorker, the primary OPFS binding is unavailable in the production shape on the two dominant
  engines; per decision 7 they ship the IndexedDB binding, which held every kill mode measured
  (scripted port-close, whole-browser SIGKILL, mid-write SIGKILL, graceful close, torn injection) —
  including outlasting Chromium's own localStorage across the same kill.
- **Playwright's WebKit build exposes the API in SharedWorkers, and the OPFS primary binding passed
  every mode**, including hard SIGKILL with per-frame flush — the primary binding is viable where
  the realm exposes it, and the gate question resolves to per-engine realm support rather than
  flush reliability.

Consequences at acceptance: v1 ships the IndexedDB binding on Chromium and Gecko and the OPFS
binding where a SharedWorker realm exposes it (WebKit-line browsers); whether to amend the shape to
storage-in-a-nested-dedicated-worker (restoring OPFS on Chromium/Gecko at the cost of an async
storage hop) is left as an open follow-up riding the same seam. Safari proper was deferred
(macOS-only); the Playwright WebKit row stands as its engine proxy, with confirmation on a real
Safari tracked as WORKPLAN follow-up 7.11 before relying on the primary binding there.
`navigator.storage.persist` is absent from worker navigators and Chrome's page-side request
returned `granted=false` — eviction protection is a deployment-time item to revisit.

## Amendment (2026-12-09, the tagged click and the section tag): the pinned wire grows two optional fields

[ADR-0126](0126-section-tags.md) extends the pinned serialization in place, serde's-default discipline unchanged: `Section` gains `tag: Option<String>` (serde-defaulted, so persisted message logs from before the field replay as all-untagged — the reproducible-cache invariant holds across the vocabulary's own growth), and `EventKind::Click` becomes `{ at, tag: Option<String> }`. The tag rides verbatim: the emitter sets it from the `ui.section.tag` prop, the compositor reports it on the click commit ([ADR-0127](0127-click-commit-retargeting.md)'s retarget naming the section), and the runtime lowers it into the delivered event value's added slot. No transport change, no version negotiation — the same JSON shapes, two more optional fields.

## Amendment (2026-12-21, ordered paint): the 7.9 paint-order refinement is settled

[ADR-0310](0310-ordered-paint-list.md) settles the 7.9 paint-order refinement this record delegated to the reconciler diff-half: mixed primitive/section order crosses the pinned wire as `DrawOp::Child { index }` inside an ordered `Message::Draw`, with well-ordered emissions keeping the legacy primitives-only `Draw`, so existing logs, section ids, and screenshot goldens remain equivalent. [ADR-0311](0311-section-paths-and-mixed-deltas.md) aligns section-only routing/owner paths and mixed-child delta shapes, and [ADR-0312](0312-interleaving-tests-docs-closeout.md) records acceptance, verification, and closeout. The pinned MessagePort/structured-clone wire shape is unchanged in kind (the new op is a serde-derived additive variant). This ADR's accepted prose is unchanged.
