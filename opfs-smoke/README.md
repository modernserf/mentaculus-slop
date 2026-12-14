# OPFS flush smoke test — the ADR-0051 decision-7 acceptance gate

The deployment ADR ([0051](../docs/adr/0051-deployment-browser-hosted-core.md)) is accepted only
once a smoke test over Chrome, Firefox, and Safari proves that sync-access-handle write+flush
survives unclean context death: append frames, kill the context uncleanly, reload, verify the
committed prefix survives per ADR-0050's crash posture. This directory is that harness — four
static files, no build step.

The harness is a faithful JS mirror of `src/storage.rs` (ADR-0050): the `MNTLOG\x01\0` magic, the
`[u32 seq][u32 len][u32 crc]` frame header, CRC-32 (IEEE) over `seq || len || payload`, LEB128
value encoding, torn-tail truncation, and loud mid-file corruption. Each frame embeds its index as
an Int value, so a recovered log reads back its own committed prefix. A log written here is
byte-compatible with the Rust frame codec; a captured log (`Download log bytes` after a verify)
can be inspected offline with the same eyes as a real one.

## Files

- `index.html` — the control page (capabilities, writer controls, kill instructions, verdict).
- `smoke-page.js` — page logic: SharedWorker connection, localStorage flush-count mirror, verdict.
- `smoke-writer.sharedworker.js` — the writer host: ADR-0051 decisions 1–2 in miniature (a
  SharedWorker owning the log's storage binding for its whole lifetime, never closing it; its death
  is the crash being measured). Opens lazily on first write and replays the log through the crash
  posture exactly as `FrameLog::open` does.
- `smoke-verify.worker.js` — the verifier: a fresh dedicated worker — the post-reload replay —
  opening a fresh sync access handle where available (a leaked handle from the killed context
  surfaces here), applying the posture, appending one continuation frame to prove the log stays
  usable, and handing the raw bytes back.
- `smoke-format.js` — the frame codec + `parseLog` (the JS twin of `src/storage.rs`), shared via
  `importScripts`.
- `idb-log.js` — the IndexedDB fallback binding (decision 7): one record holds the whole log; one
  commit is one strict-durability readwrite transaction, the substrate's flush.

## Two bindings, chosen per engine

The primary binding is the OPFS sync access handle. Where an engine does not expose
`createSyncAccessHandle` the writer and verifier automatically drop to the IndexedDB binding behind
the same protocol — decision 7's documented fallback, with the crash posture weakening to
transactional semantics. Which engines this covers: Safari has never shipped
`FileSystemSyncAccessHandle`; iOS browsers are all WebKit regardless of badge (Chrome/Firefox on
iOS report `CriOS`/`FxiOS` and get WebKit's surface); and any shared-worker or version gap shows up
as a probe line rather than a bare TypeError. The boot probe checks every layer — the global
interface, the method on the file handle, and an actual handle open on a throwaway file — and the
capability matrix plus the verdict both name the binding that ran, so each results row records
which substrate it exercised. A browser landing on the IDB binding is not a flush-reliability
result: it exercises decision 7's fallback branch, and the acceptance reading differs accordingly.

## Running it

Serve the directory over HTTP and open it on the machine with the browsers. `localhost` is a secure
context, so plain HTTP is fine as long as the URL is `http://localhost:<port>`:

```sh
python3 -m http.server 8130 --directory opfs-smoke
```

From the sandbox, publish the port first (`sbx ports <sandbox> --publish 8130:8130/tcp`), then open
`http://localhost:8130/` on the host. If the page is reached through any host other than `localhost`
it needs HTTPS — OPFS requires a secure context.

If behavior looks stale after a harness update (SharedWorker and worker scripts cache per origin),
close **every** tab of the origin first — that kills the writer — then reopen. The page loads both
workers with a `?v=` query precisely so a fresh fetch (and a fresh writer identity) is guaranteed
across harness revisions; the capability matrix's `harness rev` row should read `diag-5`.

## Procedure (per browser)

1. Open the page. Check the capability matrix: secure context, SharedWorker, sync handles. Click
   `Request storage.persist()` (decision 2's eviction protection; note the result).
2. Write 50 frames. Note the flushed count (the page also mirrors it into localStorage).
3. Kill the context uncleanly — the four modes, ideally all:
   - **Scripted kill**: `Close port` (the SharedWorker lifetime contract ends the worker), then
     reload the page.
   - **Mid-write kill**: `Write forever`, then `Reload page` mid-flight — the worker dies possibly
     mid-frame; the torn-tail posture should truncate it.
   - **Tab close**: close the tab entirely, reopen the URL.
   - **Hard kill**: force-quit the whole browser or kill the tab from the task manager mid-write,
     reopen. This is the gold standard — do it at least once on Safari.
4. After reopening, `Verify log`. The verdict is computed against the last recorded flush count:
   - **PASS** — every flushed frame recovered intact (CRC-verified, sequence-continuous), any
     partial frame truncated as a torn tail, continuation append ok, handle released by the killed
     context. On the IDB binding the same criteria hold with the transactional posture.
   - **FAIL** — frames flushed before the kill are missing or corrupt; damage beyond a torn tail
     (mid-file corruption, bad magic); a leaked sync-access handle (verify reports
     `handle-busy` with no writer connected); the worker failed to die on port close (the page
     warns when the same boot id reappears).
   - **INCONCLUSIVE** — the context wasn't actually killed (writer still alive, other tab open):
     close everything and verify again.

## Differentiating a FAIL: graceful close vs. flush durability vs. the fallback

When a verify comes back with fewer frames than were flushed (worst case: `log status: empty`, the
whole log gone including the separately-flushed magic), the binding selector and the **Graceful
close** button isolate the cause in three runs on the same browser:

1. **Graceful close** — write frames, then `Graceful close` (flush + explicit handle close, the
   worker stays alive), then Verify. If this recovers everything, the substrate's close-commit path
   works and the loss is specific to **flush durability across unclean death** — decision 7's
   precise question, answered in the negative for that browser.
2. **Forced IndexedDB binding** — reset the log, set the binding selector to IndexedDB, write,
   kill the context uncleanly, Verify. If this passes, the decision-7 fallback substrate holds and
   the deployment is safe on that browser via the fallback.
3. Note the **Chrome/engine version** (capability matrix's engine row, or `chrome://version`) —
   OPFS flush durability has a bug history in Chromium, and version data turns "my Chrome fails"
   into a reportable finding.

A browser where unclean kills lose flushed OPFS data but the IDB fallback passes does not block
ADR-0051's acceptance — it exercises decision 7's own fallback branch; record it in the results
table as such. 5. Repeat with the `Inject torn tail (flushed)` button for a deterministic torn tail, and once with
`Write forever` + hard kill for the mid-frame case. (On the IDB binding there is no unflushed
state — both torn variants commit as a deterministic torn tail.) 6. Record a row per (browser, mode) below — including which **Binding** ran, from the verdict line.
The page keeps a per-browser session record in localStorage, but this table is the acceptance
record of truth.

Caveats: `Inject torn tail (unflushed)` followed by more writes can leave a byte hole — if the
unflushed bytes never land, the next append creates mid-file damage, which the posture reports as
the loud case. That is a legitimate finding, not a harness bug; kill/reload immediately after an
unflushed injection. Private-browsing windows run an ephemeral OPFS and may also lose localStorage
— don't record results from private windows. On engines whose worker navigator lacks
`storage.persist()` (Firefox and Safari omit StorageManager methods in workers), the page performs
the request instead — the grant is origin-scoped, so it covers the worker's log all the same; the
capability matrix shows which side has it. If a file handle ever needs handing to a worker without
an OPFS root, the harness does that transparently over the port.

## Results

The gate: each engine needs a PASS across at least the scripted and hard-kill modes (ADR-0051
decision 7), with the binding recorded. Rows marked (auto) were produced by `automate.mjs` — a
Playwright runner that drives the same page a human would, kills the browser process tree with
`SIGKILL` for unclean modes, relaunches on the same profile, and reads the verdict. Adjudication
note: mid-write rows compare against the page's localStorage flush count, which undercounts by the
progress messages lost in the kill — adjudicate on contiguity + posture (a contiguous log from 0
with clean/torn-truncated status is a PASS regardless of the count).

| Date       | Engine + version              | Binding                                                      | Kill mode                 | Flushed | Recovered | Posture                                               | Verdict                |
| ---------- | ----------------------------- | ------------------------------------------------------------ | ------------------------- | ------- | --------- | ----------------------------------------------------- | ---------------------- |
| 2026-11-19 | Chrome 157.0.0.0 (macOS)      | IndexedDB — decision-7 fallback                              | scripted port-close       | 200     | 200       | clean + continuation                                  | **PASS**               |
| 2026-11-19 | Chromium 159 headless (auto)  | IndexedDB — fallback                                         | scripted port-close       | 50      | 50        | clean + continuation                                  | **PASS**               |
| 2026-11-19 | Chromium 159 headless (auto)  | IndexedDB — fallback                                         | hard SIGKILL (whole tree) | 50      | 50        | clean + continuation; localStorage lost recent writes | **PASS**               |
| 2026-11-19 | Chromium 159 headless (auto)  | IndexedDB — fallback                                         | mid-write SIGKILL         | ≥50     | 64        | clean, contiguous 0–63                                | **PASS**               |
| 2026-11-19 | Chromium 159 headless (auto)  | IndexedDB — fallback                                         | graceful close            | 50      | 50        | clean + continuation                                  | **PASS**               |
| 2026-11-19 | Chromium 159 headless (auto)  | IndexedDB — fallback                                         | torn injection            | 50      | 50        | torn tail truncated (32B)                             | **PASS**               |
| 2026-11-19 | Firefox 159 Playwright (auto) | IndexedDB — fallback (SharedWorker realm lacks sync handles) | scripted port-close       | 50      | 50        | clean + continuation                                  | **PASS**               |
| 2026-11-19 | Firefox 159 Playwright (auto) | IndexedDB — fallback                                         | hard SIGKILL (whole tree) | 50      | 50        | clean + continuation                                  | **PASS**               |
| 2026-11-19 | Firefox 159 Playwright (auto) | IndexedDB — fallback                                         | mid-write SIGKILL         | ≥50     | 67        | clean, contiguous 0–66                                | **PASS**               |
| 2026-11-19 | WebKit Playwright (auto)      | **OPFS sync access handles — primary binding**               | scripted port-close       | 50      | 50        | clean + continuation                                  | **PASS**               |
| 2026-11-19 | WebKit Playwright (auto)      | **OPFS — primary**                                           | hard SIGKILL (whole tree) | 50      | 50        | clean + continuation — flush survived the kill        | **PASS**               |
| 2026-11-19 | WebKit Playwright (auto)      | **OPFS — primary**                                           | mid-write SIGKILL         | 88*     | 110       | clean, contiguous 0–109 (*localStorage undercount)    | **PASS** (adjudicated) |
| 2026-11-19 | WebKit Playwright (auto)      | **OPFS — primary**                                           | graceful close            | 50      | 50        | clean + continuation                                  | **PASS**               |
| 2026-11-19 | WebKit Playwright (auto)      | **OPFS — primary**                                           | torn injection            | 50      | 50        | torn tail truncated (32B)                             | **PASS**               |

Findings (2026-11-19):

- **Chromium and Gecko both withhold `createSyncAccessHandle` from the SharedWorker realm**
  (Chromium 157/159, Firefox 159 measured; dedicated-worker realms expose it). With decision 1
  hosting the machine in a SharedWorker, the primary OPFS binding is unavailable in the production
  shape on both — decision 7's IndexedDB fallback is the shipping binding there, and it held every
  kill mode (including whole-browser SIGKILL, where it proved **more** durable than Chromium's own
  localStorage, which lost recent writes across the same kill).
- **Playwright's WebKit build exposes the API — and the OPFS primary binding passed every mode**,
  including hard SIGKILL with per-frame flush. The primary binding is viable where the API exists;
  the gate question becomes per-engine realm support rather than flush reliability.
- **`navigator.storage.persist` is absent from both engines' worker navigators**; Chrome's
  page-side request returned `granted=false` (eviction protection not granted — deployment flag).
- Headless-Firefox `persist()` parks on a permission prompt indefinitely — the harness races it
  with a timeout rather than stalling a run.
- Safari proper remains unrun (macOS-only); the Playwright WebKit row is the engine proxy — deferred at acceptance (2026-11-19), tracked as backlog #9f6564b08c43.

On a filled table: flip ADR-0051 to Accepted (with browsers that ran the IDB binding noted as
riding decision 7's fallback), update the ADR-0001 pointer, DESIGN.md's ADR index, and the
backlog — #11/#15 are retired numbers (the crosswalk is in `docs/backlog/LEGACY.md`) and #9f6564b08c43 is
the Safari row.
