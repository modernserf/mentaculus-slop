# Workstream: boot-indicator

Charter (seeded from triage in the primary workspace): give the browser shell visible boot progress — a phase label and an indeterminate, freeze-proof animation in the page chrome — so a slow boot, reset, restart, or catch-up reads as work happening instead of a blank canvas and a static `booting…` line.

## Problem

"Booting" now takes an appreciable amount of time, and the shell shows nothing moving while it happens. `web/index.html` seeds `#status` with `booting…`, but `web/client.js`'s `updateStatus()` returns early until the first paint, so the status line never changes from initial load to ready. The canvas is blank for the whole boot. The reset and restart-worker affordances are likewise silent until their fresh catch-up lands, and a boot failure shows only `boot failed` in the status line while details stay in the console.

The time is spread across real phases in two realms. In the SharedWorker: open the OPFS/IndexedDB log, compile and instantiate the 2.2 MB WASM core, fetch `docs/glossary.mnt` and `docs/demo.mnt` from the serving origin (ADR-0088), then call `session(...)` — parse and load roughly 39k lines of source, seed/probe, and replay the stored log in one synchronous WASM call — and emit the catch-up JSON. In each window: compile and instantiate the same WASM core for the compositor, apply the catch-up log synchronously, and paint. Most of the big steps are monolithic synchronous calls, so there is no natural percentage to show, and a JS-timer or rAF animation in either realm can freeze while that realm is busy in WASM.

## Decisions already made at triage (do not relitigate)

- **Phase labels at boundaries, no fake determinate progress.** The worker reports a small named phase at each boundary — opening log, loading core, fetching sources, loading glossary/demo and replaying the log, ready — and the window reports its own phases (compiling display core, replaying scene, painting). A percentage or per-frame replay count is out of scope: it would require Rust-side progress callbacks and still could not repaint the canvas mid-call.
- **The animation must not depend on either realm's event loop.** The moving affordance is CSS-only using `transform`/`opacity`, so it stays alive while the worker or window thread is blocked in synchronous WASM. JS timers and `requestAnimationFrame` are not the animation source. Text status should still update immediately: a `postMessage` queued before the worker enters a synchronous call reaches the window even while the worker is blocked.
- **Boot status is browser-local shell chrome, not Mentaculus state.** It touches no `.mnt` source, no database attr, no message-log entry, no compositor scene, and no screenshot golden. The status line and the frame placeholder stay in HTML/CSS in the shell; the machine log remains free of boot bookkeeping. Existing `{type:…}` out-of-band worker/client messages are the precedent for phase reports.
- **The indicator covers the whole session lifecycle.** Initial boot, reset-session, restart-worker and reconnect, and window catch-up all get phase feedback. The final status still resolves to the existing build-stamp line (`live · core …` / `stale worker …`); readiness semantics stay unchanged — do not mark the session live or set `window.__mentaculusReady` before the first paint.
- **The blank canvas gets a chrome placeholder.** A lightweight CSS boot card/placeholder inside `#frame` gives the empty frame a visible "loading…" surface until the first paint replaces it, rather than trying to paint a boot screen through the compositor before the machine exists.
- **Failures surface in the chrome.** Boot/reset errors show their message in the status area rather than only `boot failed` plus the console, and in-flight reset/restart controls guard against duplicate requests.
- **No determinate progress bar, no additional protocol/log semantics, no Rust core change expected.** If Phase 2 needs sub-step progress later, that is a separate record.

## ADR questions (decide in the ADRs of the reserved range, don't relitigate the lean)

- **The phase message contract.** Name and shape of the worker-to-port status message, the exact phase vocabulary and ordering (including the window's own phases, which do not come from the worker), whether late-joining ports learn the current phase immediately or simply wait for ready(), how the status clears when the catch-up arrives, and how reset/restart phases share the channel. State whether the message carries a free-form label, a closed phase token plus detail, or both, and how a window joining mid-boot avoids showing a stale phase from another session.
- **The visual affordance and its accessibility.** Exact markup and CSS for the status line and the `#frame` placeholder: bar spinner versus ellipsis/dots, placement and sizing relative to the existing shell chrome, and how the boot card reads against the page's monochrome shell and the canvas's dark frame. Include `prefers-reduced-motion` behavior (keep the phase text, replace the motion with a static indeterminate mark), an `aria-live`/`role=status` posture for screen readers, and whether the placeholder blocks pointer/keyboard input while shown.
- **Lifecycle and failure edge cases.** Multiple windows attached during boot; a reset requested while a boot/reset is already in flight; the restart-worker close/reconnect retry loop (each dying worker greets a join with `restarting`); an error that arrives before any window attaches or after a window has dropped and reconnected; and whether the reset/restart buttons are disabled during in-flight work or merely dedupe. The status line must never claim `live` before the first paint, and a stale-worker verdict must still be readable once the boot phases finish.
- **Testing the indicator.** What the probes can assert cheaply (phase text appears, error text surfaces, ready hook still fires only after paint) without timing-flaking the e2e suite or coupling tests to exact CSS.

## Slices

1. **ADR: browser boot feedback** — record the shell-chrome boundary, the phase message contract, the CSS-only animation and reduced-motion posture, lifecycle/failure behavior, and the unchanged readiness/build-stamp semantics. Update the ADR index in `DESIGN.md`.
2. **Worker phase reporting** — add a small phase-report helper and posts at each boot/reset/restart boundary in `web/worker.js`; let newly connected ports while booting receive the current phase; keep catch-up and error messages unchanged.
3. **Client status, animation, and placeholder** — add the CSS-only indeterminate affordance, the optional `#frame` boot card, and the client state machine in `web/index.html`/`web/client.js` that shows worker phases and window phases, clears the boot overlay on first paint, and merges into `updateStatus()`'s live/stale verdict.
4. **Lifecycle, controls, and failure text** — drive reset, restart-worker, reconnect, and catch-up through the same status states; surface error messages in the chrome; guard or disable the reset/restart buttons while a transition is in flight as the ADR decides.
5. **Docs, probes, and landing** — update `web/README.md`'s shell/boot section and the browser-shell notes in `docs/browser.md` where the shell contract is described; add the cheap probe assertions if the ADR calls for them; run prettier across the touched files; record the landed workstream on `main`.

## Gates

`cargo fmt`, `cargo build`, `cargo test`, `npx prettier --check "**/*.md"`, plus `node web/smoke-node.cjs` and `npm run test:e2e` (the shell's boot path is the subject). No wasm rebuild is expected unless `src/web.rs` changes; no screenshot goldens should change. If the phase message touches the shell protocol documentation, keep `docs/browser.md` and `web/README.md` in sync.

## Shared-file sync (at merge)

- `docs/DESIGN.md` — the ADR index row for the boot-feedback record.
- `docs/browser.md` — the web-shell boot/status prose where shell-chrome behavior is described.
- `web/README.md` — the shell/boot section (status line, phase reports, boot overlay, reset/restart feedback).
- `web/index.html`, `web/client.js`, `web/worker.js` — the indicator markup/styles, phase reports, and client state machine.
- `web/e2e/` — only the thin probe assertions the ADR names.
- Workstream must not touch `bin/`, `docs/adr/RESERVED.md`, or another workstream's charter. `docs/workstreams/boot-indicator.md` itself is this charter.

Status: merged into main on 2026-12-15.
