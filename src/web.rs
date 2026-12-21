//! The browser shell's WASM core (ADR-0051 decision 1): one module, two
//! instantiations. The **worker** instantiation hosts the machine — a
//! [`crate::runtime::Driver`] over a substrate-bound log (decision 2's
//! binding: the host imports append/truncate the stored bytes, OPFS sync
//! handles where the realm exposes them, IndexedDB otherwise). The
//! **window** instantiation hosts the compositor — the same Rust
//! rasterizer the goldens pin, so browser conformance is by construction.
//!
//! The ABI is hand-rolled `extern "C"` (no bindgen toolchain): byte strings
//! go in as (ptr, len); every string/array-valued export stages its bytes
//! in an output buffer and returns the length — the pointer comes from
//! [`ment_out_ptr`] — so no C struct return ever crosses the boundary
//! (the raw wasm ABI's aggregate-return lowering is exactly what a
//! hand-rolled ABI must not depend on). The wire format is
//! [`crate::wire`] (serde JSON; structured clone over the MessagePort
//! after that, decision 4).
//!
//! Durability posture: the host's append is expected to be synchronous
//! where the substrate allows it (OPFS sync handles — write+flush per
//! frame, the ADR-0050 posture verbatim) and transactional-async where it
//! does not (IndexedDB — decision 7's documented weakening to the
//! substrate's semantics).

use crate::interp::machine::Machine;
use crate::render::Compositor;
use crate::render::scene::{Event, Id};
use crate::runtime::{Delivery, Driver};
use crate::storage::{Frame, LogSink, ParseError, StorageError, encode_frame};
use crate::wire::{Batch, events_from_json, events_json, messages_from_json, messages_json};

// ---------------------------------------------------------------------------
// host imports (wired in the import object's `env`)

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// Initialize a fresh substrate: write the log magic. Returns 0 on
    /// success, nonzero on failure.
    fn ment_host_init() -> u32;
    /// Append one encoded frame to the substrate (durability per frame).
    /// Returns 0 on success, nonzero on failure.
    fn ment_host_append(ptr: *const u8, len: u32) -> u32;
    /// Apply the crash posture: rewrite the stored log to exactly
    /// `valid_len` bytes (the torn tail truncation). Returns 0 on success.
    fn ment_host_truncate(valid_len: u32) -> u32;
    /// A Rust panic's message + location — the shell surfaces it on the
    /// console (browser wasm has no stderr; without this a panic is just a
    /// bare trap).
    fn ment_host_panic(ptr: *const u8, len: u32);
    /// The audio seam (ADR-0174): one JSON [`AudioBatch`] — the plays a
    /// batch produced plus the screen's resolved volume/mute — handed to
    /// the worker's out-of-band fan-out. No return and no failure channel:
    /// playback is fire-and-forget, and a host that cannot play simply does
    /// not (the window bridge decides, under autoplay's gesture gate).
    fn ment_host_audio(ptr: *const u8, len: u32);
}

// ---------------------------------------------------------------------------
// output staging: every string/array return stages here, returns its length;
// the pointer is ment_out_ptr. Rust owns the storage, so nothing to free.

thread_local! {
    static OUT: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static LAST_ERROR: std::cell::RefCell<String> =
        const { std::cell::RefCell::new(String::new()) };
}

fn stage_out(bytes: Vec<u8>) -> u32 {
    OUT.with(|o| {
        let mut o = o.borrow_mut();
        *o = bytes;
        o.len() as u32
    })
}

fn stage_str(s: String) -> u32 {
    stage_out(s.into_bytes())
}

fn stage_error(e: String) {
    LAST_ERROR.with(|l| *l.borrow_mut() = e);
}

fn fail(e: String) -> *mut Session {
    stage_error(e);
    std::ptr::null_mut()
}

/// The staged output's pointer — read `[ptr, ptr + len)` immediately after
/// the call that returned `len`, before any further WASM call (the next
/// stage may reallocate).
#[unsafe(no_mangle)]
pub extern "C" fn ment_out_ptr() -> *const u8 {
    OUT.with(|o| {
        let o = o.borrow();
        if o.is_empty() {
            std::ptr::null()
        } else {
            o.as_ptr()
        }
    })
}

/// The last error's length (0 = none); the pointer via [`ment_out_ptr`].
/// Reading it clears nothing — it is overwritten by the next failure.
#[unsafe(no_mangle)]
pub extern "C" fn ment_error_len() -> u32 {
    LAST_ERROR.with(|l| {
        let l = l.borrow();
        if l.is_empty() {
            0
        } else {
            stage_str(l.clone())
        }
    })
}

/// ABI revision of this module (the JS shells check it at load).
#[unsafe(no_mangle)]
pub extern "C" fn ment_abi_version() -> u32 {
    2
}

/// The build stamp: unix seconds of the build that produced this module
/// (build.rs's MENT_BUILD_STAMP env). The shells surface it at boot — the
/// worker's log, the status line — so a stale SharedWorker running an old
/// module is visible as exactly that, an old stamp, instead of a mystery
/// (the input-presets workstream's caret reports: three browser tests
/// against a worker that never picked the fix up).
#[unsafe(no_mangle)]
pub extern "C" fn ment_build_stamp() -> u64 {
    env!("MENT_BUILD_STAMP").parse().unwrap_or(0)
}

/// Route Rust panics to the host (once per process; idempotent across
/// sessions — the last hook wins, same behavior).
#[unsafe(no_mangle)]
pub extern "C" fn ment_install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("panic: {info}");
        unsafe { ment_host_panic(msg.as_ptr(), msg.len() as u32) };
    }));
}

/// Allocate `len` bytes for the host to write into (input staging — event
/// batches, key text, the stored log at boot). Freed with [`ment_free`].
#[unsafe(no_mangle)]
pub extern "C" fn ment_alloc(len: u32) -> *mut u8 {
    let layout =
        std::alloc::Layout::from_size_align(len.max(1) as usize, 1).expect("nonzero layout");
    unsafe { std::alloc::alloc(layout) }
}

/// Free a [`ment_alloc`] allocation.
///
/// # Safety
/// `[ptr, ptr + len)` must be an allocation this module returned (not null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_free(ptr: *mut u8, len: u32) {
    if ptr.is_null() {
        return;
    }
    let layout =
        std::alloc::Layout::from_size_align(len.max(1) as usize, 1).expect("nonzero layout");
    unsafe { std::alloc::dealloc(ptr, layout) };
}

/// The screen root's protocol id (0 when the driver emitted no root) — the
/// client's canvas anchor.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_root(s: *mut Session) -> Id {
    let session = unsafe { &mut *s };
    session.driver.root_id().unwrap_or(0)
}

/// The board plane's protocol id (0 when no board is presented) — the
/// client's provisional-pan anchor: the subtree a pan gesture paints
/// translated, and the section its scroll commits address (ADR-0055).
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_plane(s: *mut Session) -> Id {
    let session = unsafe { &mut *s };
    session.driver.board_plane_id().unwrap_or(0)
}

// ---------------------------------------------------------------------------
// the substrate sink (ADR-0051 decision 2's binding point)

/// Appends each committed frame to the host substrate, one call per frame
/// (durability-before-visibility, ADR-0050 decision 3: the machine's commit
/// path awaits this before the indexes see the batch — synchronous where
/// the substrate allows, transactional-issued where it does not).
#[derive(Debug, Clone)]
struct HostSink {
    next_seq: u32,
}

impl LogSink for HostSink {
    fn append(&mut self, frame: &Frame) -> Result<(), StorageError> {
        let bytes = encode_frame(self.next_seq, frame);
        self.next_seq += 1;
        let rc = unsafe { ment_host_append(bytes.as_ptr(), bytes.len() as u32) };
        if rc == 0 {
            Ok(())
        } else {
            Err(StorageError::Corrupt {
                offset: 0,
                detail: format!("substrate append failed ({rc})"),
            })
        }
    }

    fn clone_box(&self) -> Box<dyn crate::storage::LogSink> {
        Box::new(self.clone())
    }
}

// ---------------------------------------------------------------------------
// the machine session (worker side)

/// One hosted machine: the display driver over the substrate-bound log.
pub struct Session {
    driver: Driver,
    /// The session's shadow of the display state: every produced message
    /// batch applies here exactly as it ships to the windows, so
    /// [`ment_rects`] reads the same section tree the clients paint —
    /// geometry by conformance, never a second geometry source.
    shadow: Compositor,
}

/// The ABI v2 boot-source bundle (ADR-0230): the stdlib files as named
/// sources loaded in one combined transaction, plus the demo source loaded
/// separately after the face seed. The worker fetches every file from the
/// serving origin at session creation and passes them as one JSON blob —
/// a missing or non-UTF-8 source fails the boot loudly (there is no bundled
/// fallback, ADR-0088).
#[derive(serde::Deserialize)]
struct BootSource {
    path: String,
    text: String,
}

#[derive(serde::Deserialize)]
struct BootBundle {
    stdlib: Vec<BootSource>,
    demo: BootSource,
}

/// Boot a session over the stored log bytes (empty = fresh machine: the
/// substrate is initialized with the log magic, the machine boots from
/// source, and the demo is seeded — the first frames in a new log). The
/// boot sources come in as a JSON bundle of named UTF-8 texts (ADR-0230):
/// the worker fetches `mnt/stdlib/*.mnt` and `mnt/demo.mnt` from the serving
/// origin at session creation and passes them here — a missing or non-UTF-8
/// source fails the boot loudly (there is no bundled fallback). A torn
/// tail in the stored bytes is truncated through [`ment_host_truncate`]
/// before replay; mid-log corruption fails the boot loudly. `dev` selects
/// the boot-skip dev mode (ADR-0050 decision 6) over an existing log.
///
/// Returns the session pointer, or null with the error staged
/// ([`ment_error_len`]).
#[unsafe(no_mangle)]
pub extern "C" fn ment_session_new(
    log_ptr: *const u8,
    log_len: u32,
    sources_ptr: *const u8,
    sources_len: u32,
    dev: u32,
) -> *mut Session {
    let log_bytes: &[u8] = if log_ptr.is_null() || log_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(log_ptr, log_len as usize) }
    };
    let boot_source = |ptr: *const u8, len: u32, what: &str| -> Result<String, String> {
        if ptr.is_null() || len == 0 {
            return Err(format!("boot source missing: {what} was not supplied"));
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        String::from_utf8(bytes.to_vec()).map_err(|_| format!("boot source {what} is not UTF-8"))
    };
    let sources_json = match boot_source(sources_ptr, sources_len, "boot source bundle") {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let bundle: BootBundle = match serde_json::from_str(&sources_json) {
        Ok(b) => b,
        Err(e) => return fail(format!("boot source bundle is not valid JSON: {e}")),
    };
    if bundle.stdlib.is_empty() {
        return fail("boot source missing: stdlib sources were not supplied".to_string());
    }
    if bundle.demo.text.is_empty() {
        return fail("boot source missing: demo.mnt was not supplied".to_string());
    }
    let stdlib_sources: Vec<crate::glossary::Source<'_>> = bundle
        .stdlib
        .iter()
        .map(|s| crate::glossary::Source {
            path: s.path.as_str(),
            text: s.text.as_str(),
        })
        .collect();
    let demo_source = crate::glossary::Source {
        path: bundle.demo.path.as_str(),
        text: bundle.demo.text.as_str(),
    };

    // Parse once here for the crash posture + the sink's sequence base;
    // `Machine::open_bytes` re-parses for the load itself (logs are small;
    // the double parse buys one shared entry point).
    let mut next_seq = 0u32;
    if !log_bytes.is_empty() {
        match crate::storage::parse_log(log_bytes) {
            Ok(parse) => {
                next_seq = parse.next_seq;
                if log_bytes.len() > parse.valid_len {
                    let rc = unsafe { ment_host_truncate(parse.valid_len as u32) };
                    if rc != 0 {
                        return fail(format!("substrate truncate failed ({rc})"));
                    }
                }
            }
            Err(ParseError::BadMagic) => {
                return fail("stored log: not a mentaculus log (bad magic)".to_string());
            }
            Err(ParseError::Corrupt { offset, detail }) => {
                return fail(format!("stored log corrupt at {offset}: {detail}"));
            }
        }
    } else {
        let rc = unsafe { ment_host_init() };
        if rc != 0 {
            return fail(format!("substrate init failed ({rc})"));
        }
    }

    let machine =
        match Machine::open_bytes(log_bytes, dev != 0, HostSink { next_seq }, "the web log") {
            Ok(m) => m,
            Err(e) => return fail(e),
        };
    let mut driver = Driver::new(machine);
    // The vocabulary: fetched from the serving origin (ADR-0088), loaded
    // as a transaction (the REPL's :load mechanics). Correctness-mode
    // reloads over a log whose replay already carries it skip via the
    // probe; dev mode (force) re-lands the source over the old frames.
    if let Err(e) =
        crate::runtime::load_vocabulary_sources(&mut driver.machine, &stdlib_sources, dev != 0)
    {
        return fail(e);
    }
    // The bundled faces seed as database content (ADR-0078 decision 2):
    // after the glossary (the instances are glossary entries), before the
    // demo (whose styles reference the instances). Seed-once — a log whose
    // replay already carries the seed skips via the probe.
    if let Err(e) = crate::runtime::load_bundled_faces(&mut driver.machine, dev != 0) {
        return fail(e);
    }
    if log_bytes.is_empty() {
        // Fresh machine: the demo data (fetched; seed-once — though on a
        // fresh log it always lands) — screen, boards, morphs, all
        // entries (ADR-0054). The load's commits are the log's first user
        // frames.
        if let Err(e) =
            crate::runtime::load_demo_source(&mut driver.machine, &demo_source, dev != 0)
        {
            return fail(e);
        }
    } else if let Err(e) = crate::runtime::repair_screen(&mut driver.machine) {
        // A stored screen predating a newly required attr gains the seed's
        // default (the probe/re-land above put the vocabulary in place).
        return fail(e);
    } else if let Err(e) = crate::runtime::repair_palette(&mut driver.machine) {
        // A stored palette view predating the ui.view.palette marker gains it
        // (the select-mode machinery's exemption reads the marker; without
        // it the palette would go dead in select mode).
        return fail(e);
    }
    if let Err(e) = driver.render() {
        return fail(format!("first render failed: {e}"));
    }
    let mut shadow = Compositor::new();
    shadow.apply_log(driver.log());
    Box::into_raw(Box::new(Session { driver, shadow }))
}

fn batch_json(driver: &mut Driver, msgs: Vec<crate::render::scene::Message>) -> u32 {
    batch_json_with(driver, msgs, Vec::new())
}

/// Batch logs = the machine's emitted lines plus the REPL evaluations' `log`
/// lines (already consumed into transcript entries by the driver) plus the
/// caller's own outcomes. The extra channel exists because `ask()` clears
/// `emitted` per entry — delivery outcomes pushed before the render's view
/// invocations would be wiped by it, so the caller carries them alongside.
fn batch_json_with(
    driver: &mut Driver,
    msgs: Vec<crate::render::scene::Message>,
    mut extra: Vec<String>,
) -> u32 {
    flush_audio(driver);
    let mut logs = driver.machine.drain_emitted();
    logs.append(&mut driver.drain_repl_logs());
    logs.append(&mut extra);
    stage_str(Batch::new(msgs, logs).to_json())
}

/// Drain the play seam (ADR-0174): the batch the boundary resolved is handed
/// to the host's out-of-band audio fan-out. The queue is the boundary's, not
/// the log's: a play performed here is not a message, so catch-up and
/// reconnect replay nothing audible. The decision of *what* to ship — which
/// plays, and whether the screen's mix alone moved — is
/// [`crate::audio::take_batch`]'s, testable on the host.
fn flush_audio(driver: &mut Driver) {
    let Some(batch) = crate::audio::take_batch(&mut driver.machine) else {
        return;
    };
    let json = batch.to_json();
    unsafe { ment_host_audio(json.as_ptr(), json.len() as u32) };
}

/// One refill request (ADR-0183 decision 6): the raw window the audio owner
/// needs planned and the owner's epoch, both integer frames at the song's
/// rate. The window is clamped by [`crate::audio::refill`], so a bad request
/// cannot make the plan or the batch explode.
#[derive(serde::Deserialize, Default)]
struct RefillRequest {
    #[serde(default)]
    from: i64,
    #[serde(default)]
    to: i64,
    #[serde(default)]
    epoch: i64,
}

/// The audio owner's refill request (ADR-0183 decision 6): plan the stored
/// transport's window through the DB-resident `song.plan`, mint a voice per
/// play, and drain the ordinary audio batch — so the answer is one targeted
/// `{type:'audio'}` message and there is exactly one path from machine to
/// window. Returns a small status JSON for the worker's log. Out of band on
/// purpose: the worker replays the message log to every joining window, and a
/// refill in the log would re-plan per connection.
///
/// # Safety
/// `s` must be a session pointer; `[json_ptr, json_ptr + json_len)` must be
/// readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_audio_refill(
    s: *mut Session,
    json_ptr: *const u8,
    json_len: u32,
) -> u32 {
    let session = unsafe { &mut *s };
    let json = if json_ptr.is_null() || json_len == 0 {
        "{}"
    } else {
        match std::str::from_utf8(unsafe {
            std::slice::from_raw_parts(json_ptr, json_len as usize)
        }) {
            Ok(s) => s,
            Err(_) => r#"{"status":"error","detail":"request is not UTF-8"}"#,
        }
    };
    let req: RefillRequest = match serde_json::from_str(json) {
        Ok(r) => r,
        Err(_) => RefillRequest::default(),
    };
    let status = crate::audio::refill(&mut session.driver.machine, req.from, req.to, req.epoch);
    flush_audio(&mut session.driver);
    stage_str(status)
}

/// The audio owner-election state (ADR-0183 decision 7): the transport basis
/// and the mix, with no plays. The worker posts it to a newly elected owner so
/// a reload or a handoff learns what to play without waiting for a command.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_audio_state(s: *mut Session) -> u32 {
    let session = unsafe { &mut *s };
    stage_str(crate::audio::state_batch(&session.driver.machine).to_json())
}

fn resize_screen(driver: &mut Driver, w: f64, h: f64) -> Result<(), String> {
    crate::runtime::resize_active_screen(&mut driver.machine, w, h)
}

/// One render batch: assemble the plane, invoke the views, reconcile — the
/// returned batch is the delta messages since the last call plus the
/// machine's emitted log lines. First call after boot: the full log.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_render(s: *mut Session) -> u32 {
    let session = unsafe { &mut *s };
    match session.driver.render() {
        Ok(msgs) => {
            sync_shadow(session, &msgs);
            batch_json(&mut session.driver, msgs)
        }
        Err(e) => {
            // A render-batch failure is machine-level (view failures are
            // contained per morph); surface it through the log channel and
            // return an empty batch.
            session
                .driver
                .machine
                .emit(format!("view runtime: render failed: {e}\n"));
            batch_json(&mut session.driver, Vec::new())
        }
    }
}

/// One wake batch (ADR-0231): the non-transaction render trigger. `unix_secs`
/// is the caller's Unix second (the browser timer's `Date.now()/1000` or a
/// test's pinned seed); the driver re-renders only while a presented view
/// subscribes, stamping nothing. Returns the delta batch JSON like
/// [`ment_render`].
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_wake(s: *mut Session, unix_secs: f64) -> u32 {
    let session = unsafe { &mut *s };
    let unix = if unix_secs.is_finite() {
        unix_secs.trunc() as i64
    } else {
        (crate::ids::now_ms() / 1000) as i64
    };
    match session.driver.wake(unix) {
        Ok(msgs) => {
            sync_shadow(session, &msgs);
            batch_json(&mut session.driver, msgs)
        }
        Err(e) => {
            session
                .driver
                .machine
                .emit(format!("view runtime: wake render failed: {e}\n"));
            batch_json(&mut session.driver, Vec::new())
        }
    }
}

/// The assembled wake interval in milliseconds (ADR-0231): 0 when no
/// presented view subscribes, else the clamped fastest `ui.view.tick(ms)`.
/// The worker reads it after each batch to arm or disarm its timer.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_tick_ms(s: *mut Session) -> u32 {
    let session = unsafe { &mut *s };
    session.driver.tick_ms().unwrap_or(0).min(u32::MAX as u64) as u32
}

/// Deliver a batch of routed events (JSON array of wire events), then
/// render once — the driver's quiescence contract (ADR-0054 decision 4)
/// collapsed into one call. A handler throw aborts the drain (remaining
/// events dropped, committed commands stand, the throw reported through the
/// log channel), then the render still runs (decision 7). Delivery outcomes
/// ride the batch's log lines: a dropped event, a delivered event with its
/// solution count, and a handler throw are all visible on the page console.
///
/// # Safety
/// `s` must be a session pointer; `[json_ptr, json_ptr + json_len)` must be
/// readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_deliver_batch(
    s: *mut Session,
    json_ptr: *const u8,
    json_len: u32,
) -> u32 {
    let session = unsafe { &mut *s };
    let json = if json_ptr.is_null() || json_len == 0 {
        "[]"
    } else {
        match std::str::from_utf8(unsafe {
            std::slice::from_raw_parts(json_ptr, json_len as usize)
        }) {
            Ok(s) => s,
            Err(e) => {
                session
                    .driver
                    .machine
                    .emit(format!("view runtime: event JSON is not UTF-8: {e}\n"));
                return batch_json(&mut session.driver, Vec::new());
            }
        }
    };
    let events: Vec<Event> = match events_from_json(json) {
        Ok(evs) => evs,
        Err(e) => {
            session
                .driver
                .machine
                .emit(format!("view runtime: bad event batch ({e}); dropped\n"));
            return batch_json(&mut session.driver, Vec::new());
        }
    };
    let mut outcomes: Vec<String> = Vec::new();
    for ev in events {
        match session.driver.deliver(&ev) {
            Ok(Delivery::Dropped) => outcomes.push(format!(
                "view runtime: event at section {} ({}) dropped (no owning frame or no handler)\n",
                ev.section,
                ev.kind.ident()
            )),
            Ok(Delivery::Delivered(n)) => outcomes.push(format!(
                "view runtime: event at section {} ({}) delivered ({} solution{})\n",
                ev.section,
                ev.kind.ident(),
                n,
                if n == 1 { "" } else { "s" }
            )),
            Ok(Delivery::Failed(thrown)) => {
                let why = crate::runtime::throw_string(&mut session.driver.machine, &thrown);
                outcomes.push(format!(
                    "view runtime: handler threw {why}; the batch aborts, committed \
                     commands stand\n"
                ));
                break;
            }
            Err(e) => outcomes.push(format!("view runtime: delivery failed: {e}\n")),
        }
    }
    match session.driver.render() {
        Ok(msgs) => {
            sync_shadow(session, &msgs);
            batch_json_with(&mut session.driver, msgs, outcomes)
        }
        Err(e) => {
            outcomes.push(format!("view runtime: render failed: {e}\n"));
            batch_json_with(&mut session.driver, Vec::new(), outcomes)
        }
    }
}

/// The full message log — a new display client's catch-up replay
/// (ADR-0051 decision 1).
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_messages(s: *mut Session) -> u32 {
    let session = unsafe { &mut *s };
    stage_str(messages_json(session.driver.log()))
}

/// Applies a produced batch to the session's shadow compositor — the same
/// messages the worker broadcasts, so the shadow never diverges from what
/// the windows paint.
fn sync_shadow(session: &mut Session, msgs: &[crate::render::scene::Message]) {
    session.shadow.apply_log(msgs);
}

/// The parent map over the shadow compositor's live tree: child id →
/// parent id, one walk from the root. The arithmetic both locator hooks
/// build on — each builds its own map per call (no cached-walk machinery:
/// the shadow tree is hundreds of sections, the walk is noise beside
/// paint, and a cache would be a coherence liability across batch
/// boundaries; ADR-0160).
fn shadow_parents(
    shadow: &crate::render::Compositor,
    root: u64,
) -> std::collections::HashMap<u64, u64> {
    let mut parents = std::collections::HashMap::new();
    let mut walk = vec![root];
    while let Some(id) = walk.pop() {
        if let Some(sec) = shadow.section(id) {
            for child in &sec.children {
                parents.insert(*child, id);
                walk.push(*child);
            }
        }
    }
    parents
}

/// A section's position accumulated root-relative by the parent walk (the
/// compositor stores positions parent-relative), so a click at the
/// accumulated point lands where the paint is.
fn root_relative(
    shadow: &crate::render::Compositor,
    parents: &std::collections::HashMap<u64, u64>,
    id: u64,
) -> (f64, f64) {
    let (mut x, mut y) = match shadow.section(id) {
        Some(sec) => (sec.position.x, sec.position.y),
        None => (0.0, 0.0),
    };
    let mut cur = id;
    while let Some(&parent) = parents.get(&cur) {
        if let Some(ps) = shadow.section(parent) {
            x += ps.position.x;
            y += ps.position.y;
        }
        cur = parent;
    }
    (x, y)
}

/// The morph frames' rects, canvas-relative, as JSON — the test driver's
/// locator hook (testing.md): one `{ident, x, y, w, h}` entry per morph
/// frame the driver assembled. Coordinates accumulate root-relative from
/// the shadow compositor's section tree (the same applied log the windows
/// paint), so a click at rect + offset lands where the paint is. The
/// worker ships the table with every batch; the client mirrors it onto
/// `window.__mentaculusRects`.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_rects(s: *mut Session) -> u32 {
    let session = unsafe { &mut *s };
    let mut out = String::from("[");
    if let Some(root) = session.driver.root_id() {
        let parents = shadow_parents(&session.shadow, root);
        let mut frames: Vec<(uuid::Uuid, u64)> = session
            .driver
            .frame_of()
            .iter()
            .map(|(e, f)| (*e, *f))
            .collect();
        frames.sort_by_key(|(_, f)| *f); // stable report order
        let mut first = true;
        for (entity, frame) in frames {
            let Some(sec) = session.shadow.section(frame) else {
                continue;
            };
            let (x, y) = root_relative(&session.shadow, &parents, frame);
            let name = session
                .driver
                .machine
                .idents
                .name(&entity)
                .unwrap_or("")
                .to_string();
            if !first {
                out.push(',');
            }
            first = false;
            out.push_str(&format!(
                "{{\"ident\":{},\"x\":{x},\"y\":{y},\"w\":{},\"h\":{}}}",
                serde_json::to_string(&name).unwrap_or_else(|_| "\"?\"".to_string()),
                sec.size.w,
                sec.size.h
            ));
        }
    }
    out.push(']');
    stage_str(out)
}

/// The tagged sections' rects, canvas-relative, as JSON — the test
/// driver's second locator hook (ADR-0160, the browser half of
/// ADR-0159's read side): one `{tag, ident, x, y, w, h}` entry per section
/// carrying a `ui.section.tag`. `ident` is the owning morph's entity name
/// (the envelope reversed — the rects hook's own join), coordinates
/// accumulate root-relative by the same parent-walk arithmetic
/// `ment_rects` runs. Tagged sections only: anonymous sections have no
/// locator meaning, and the table stays small. Report order is the shadow
/// tree's own depth-first child-list walk — deterministic, the same
/// documented order the in-language finder reads. The worker ships the
/// table with every batch; the client mirrors it onto
/// `window.__mentaculusSections`.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_sections(s: *mut Session) -> u32 {
    let session = unsafe { &mut *s };
    let mut out = String::from("[");
    if let Some(root) = session.driver.root_id() {
        let parents = shadow_parents(&session.shadow, root);
        let frames: std::collections::HashMap<u64, uuid::Uuid> = session
            .driver
            .frame_of()
            .iter()
            .map(|(e, f)| (*f, *e))
            .collect();
        // depth-first, child-list order (pre-order): children pushed in
        // reverse so the stack pops them in paint order
        let mut walk = vec![root];
        while let Some(id) = walk.pop() {
            let Some(sec) = session.shadow.section(id) else {
                continue;
            };
            for child in sec.children.iter().rev() {
                walk.push(*child);
            }
            let Some(tag) = &sec.tag else {
                continue;
            };
            // the owning morph: the nearest enclosing frame (the section
            // itself included), the envelope walked upward
            let mut owner = None;
            let mut cur = id;
            loop {
                if let Some(&entity) = frames.get(&cur) {
                    owner = Some(entity);
                    break;
                }
                match parents.get(&cur) {
                    Some(&parent) => cur = parent,
                    None => break,
                }
            }
            let name = owner
                .and_then(|e| session.driver.machine.idents.name(&e))
                .unwrap_or("")
                .to_string();
            let (x, y) = root_relative(&session.shadow, &parents, id);
            if !out.ends_with('[') {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"tag\":{},\"ident\":{},\"x\":{x},\"y\":{y},\"w\":{},\"h\":{}}}",
                serde_json::to_string(tag).unwrap_or_else(|_| "\"?\"".to_string()),
                serde_json::to_string(&name).unwrap_or_else(|_| "\"?\"".to_string()),
                sec.size.w,
                sec.size.h
            ));
        }
    }
    out.push(']');
    stage_str(out)
}

/// The presented embeds' gesture table (ADR-0104): one `{plane, w, h}`
/// entry per presented embed — the nested plane's protocol id and the
/// window frame's size (the interior the client's pre-clamp mirrors,
/// `pan_embed`'s arithmetic). Ships with every batch like the rects hook;
/// the client's gesture engine matches a scroll route against it to pick
/// the pan arithmetic (the board plane pans the screen, a nested plane
/// pans its embed).
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_embeds(s: *mut Session) -> u32 {
    let session = unsafe { &mut *s };
    let mut entries: Vec<(u64, uuid::Uuid)> = session
        .driver
        .embed_planes()
        .iter()
        .map(|(id, m)| (*id, *m))
        .collect();
    entries.sort_by_key(|(id, _)| *id); // stable report order
    let frames = session.driver.embed_frames();
    let mut out = String::from("[");
    let mut first = true;
    for (id, morph) in entries {
        let Some(f) = frames.iter().find(|f| f.morph == morph) else {
            continue;
        };
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(&format!("{{\"plane\":{id},\"w\":{},\"h\":{}}}", f.w, f.h));
    }
    out.push(']');
    stage_str(out)
}

/// The viewport changed: re-point the active screen's `ui.screen.size` (a
/// command through the ordinary transact path — the environment's own
/// boundary-internal write), then render. The client's resize gesture is the deferred pure-local
/// machinery's first commit, spelled as the command it is.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_resize(s: *mut Session, w: f64, h: f64) -> u32 {
    let session = unsafe { &mut *s };
    let outcome = resize_screen(&mut session.driver, w, h);
    let msgs = match outcome {
        Ok(()) => match session.driver.render() {
            Ok(msgs) => msgs,
            Err(e) => {
                session
                    .driver
                    .machine
                    .emit(format!("view runtime: render failed: {e}\n"));
                Vec::new()
            }
        },
        Err(e) => {
            session
                .driver
                .machine
                .emit(format!("view runtime: resize failed: {e}\n"));
            Vec::new()
        }
    };
    sync_shadow(session, &msgs);
    batch_json(&mut session.driver, msgs)
}

/// The external layer toggle (ADR-0076): the shell's inspector chord —
/// `layer` 0 the board layer, 1 the chrome layer. The same typed command
/// in-language executes (`crate::runtime::toggle_layer` — the transaction
/// stamps the completed command box, undoable like every toggle), then one
/// render batch. A failure (an unknown encoding, a vocabulary-less session)
/// reports through the log channel and returns an empty batch.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_layer_toggle(s: *mut Session, layer: u32) -> u32 {
    let session = unsafe { &mut *s };
    let outcome = crate::runtime::toggle_layer(&mut session.driver.machine, layer);
    let msgs = match outcome {
        Ok(_) => match session.driver.render() {
            Ok(msgs) => msgs,
            Err(e) => {
                session
                    .driver
                    .machine
                    .emit(format!("view runtime: render failed: {e}\n"));
                Vec::new()
            }
        },
        Err(e) => {
            session
                .driver
                .machine
                .emit(format!("view runtime: layer toggle failed: {e}\n"));
            Vec::new()
        }
    };
    sync_shadow(session, &msgs);
    batch_json(&mut session.driver, msgs)
}

/// The spring-loaded select (ADR-0084): the shell's held-Control chord —
/// `on` 1 opens select mode for the gesture's duration, 0 closes it. The
/// same typed commands in-language execute (`crate::runtime::spring_select`
/// — `ment_layer_toggle`'s shape: the transaction stamps the completed
/// command box, undoable like every chord), then one render batch — the
/// rings, the capture opt-ins, and the delivery mask all follow the mode
/// attr the commands wrote. A failure reports through the log channel and
/// returns an empty batch.
///
/// # Safety
/// `s` must be a session pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_spring_select(s: *mut Session, on: u32) -> u32 {
    let session = unsafe { &mut *s };
    let outcome = crate::runtime::spring_select(&mut session.driver.machine, on != 0);
    let msgs = match outcome {
        Ok(_) => match session.driver.render() {
            Ok(msgs) => msgs,
            Err(e) => {
                session
                    .driver
                    .machine
                    .emit(format!("view runtime: render failed: {e}\n"));
                Vec::new()
            }
        },
        Err(e) => {
            session
                .driver
                .machine
                .emit(format!("view runtime: spring select failed: {e}\n"));
            Vec::new()
        }
    };
    sync_shadow(session, &msgs);
    batch_json(&mut session.driver, msgs)
}

/// The window-side compositor (the incremental paint's backing store lives
/// in the compositor itself — [`Compositor::backing`], ADR-0097).
pub struct WebCompositor {
    comp: Compositor,
}

/// # Safety
/// `c` must be a compositor pointer this module returned (or null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_new() -> *mut WebCompositor {
    Box::into_raw(Box::new(WebCompositor {
        comp: Compositor::new(),
    }))
}

/// # Safety
/// `c` must be a compositor pointer this module returned (or null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_free(c: *mut WebCompositor) {
    unsafe {
        if !c.is_null() {
            drop(Box::from_raw(c));
        }
    }
}

fn with_comp<R>(c: *mut WebCompositor, f: impl FnOnce(&mut WebCompositor) -> R) -> R {
    let comp = unsafe { &mut *c };
    f(comp)
}

/// Apply a delta batch (JSON array of messages).
///
/// # Safety
/// `c` must be a compositor pointer; `[json_ptr, json_ptr + json_len)` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_apply(
    c: *mut WebCompositor,
    json_ptr: *const u8,
    json_len: u32,
) -> u32 {
    unsafe { apply_json(c, json_ptr, json_len, false) }
}

/// Apply a catch-up log (the worker's full message history).
///
/// # Safety
/// As [`ment_compositor_apply`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_apply_log(
    c: *mut WebCompositor,
    json_ptr: *const u8,
    json_len: u32,
) -> u32 {
    unsafe { apply_json(c, json_ptr, json_len, true) }
}

unsafe fn apply_json(c: *mut WebCompositor, json_ptr: *const u8, json_len: u32, log: bool) -> u32 {
    let json = if json_ptr.is_null() || json_len == 0 {
        "[]"
    } else {
        match std::str::from_utf8(unsafe {
            std::slice::from_raw_parts(json_ptr, json_len as usize)
        }) {
            Ok(s) => s,
            Err(e) => {
                stage_error(format!("message JSON is not UTF-8: {e}"));
                return 1;
            }
        }
    };
    let msgs = match messages_from_json(json) {
        Ok(m) => m,
        Err(e) => {
            stage_error(format!("bad message batch ({e})"));
            return 1;
        }
    };
    with_comp(c, |wc| {
        if log {
            wc.comp.apply_log(&msgs);
        } else {
            for msg in &msgs {
                wc.comp.apply(msg);
            }
        }
        0
    })
}

/// Drain the compositor's accumulated paint warnings (JSON string array).
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_warnings(c: *mut WebCompositor) -> u32 {
    let warns = with_comp(c, |wc| wc.comp.take_warnings());
    stage_str(serde_json::to_string(&warns).expect("warnings serialize"))
}

/// Paint the scene incrementally (ADR-0097): repaint the dirty union in
/// the compositor's persistent backing store and stage the dirty rects
/// plus their pixels, read rect-major off the backing. Layout: `[u32
/// rect_count][u32 fb_w][u32 fb_h]`, then `rect_count` half-open device
/// rects `[i32 x0, y0, x1, y1]`, then per rect (same order) the rows
/// `y0..y1` of `(x1−x0)·4` RGBA bytes. Zero rects = nothing changed — the
/// client blits nothing. The pointer is [`ment_out_ptr`]; copy before the
/// next call.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_paint_delta(
    c: *mut WebCompositor,
    w: f64,
    h: f64,
    scale: u32,
) -> u32 {
    let out = with_comp(c, |wc| {
        let delta = wc
            .comp
            .paint_delta(crate::render::scene::Size::new(w, h), scale);
        let Some(fb) = wc.comp.backing() else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(12 + delta.rects.len() * (16 + 4));
        out.extend_from_slice(&(delta.rects.len() as u32).to_le_bytes());
        out.extend_from_slice(&fb.width.to_le_bytes());
        out.extend_from_slice(&fb.height.to_le_bytes());
        for r in &delta.rects {
            out.extend_from_slice(&r.x0.to_le_bytes());
            out.extend_from_slice(&r.y0.to_le_bytes());
            out.extend_from_slice(&r.x1.to_le_bytes());
            out.extend_from_slice(&r.y1.to_le_bytes());
        }
        for r in &delta.rects {
            let x0 = r.x0.max(0) as usize;
            let rw = (r.x1 - r.x0).max(0) as usize * 4;
            for j in r.y0.max(0)..(r.y1.min(fb.height as i32)) {
                let start = j as usize * fb.width as usize * 4 + x0 * 4;
                let end = (start + rw).min(fb.data.len());
                out.extend_from_slice(&fb.data[start..end]);
            }
        }
        out
    });
    stage_out(out)
}

/// The section's size (its width; [`ment_compositor_section_h`] the height)
/// — the canvas dimensions derive from the root section. 0.0 when absent.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_section_w(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp.section(id).map(|s| s.size.w).unwrap_or_default()
    })
}

/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_section_h(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp.section(id).map(|s| s.size.h).unwrap_or_default()
    })
}

/// A cached section's position — the client reads the pan from the scene
/// (the plane sits at −`ui.screen.origin`; the scene is truth, so a pan
/// committed by any window is every window's reading).
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_section_x(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .section(id)
            .map(|s| s.position.x)
            .unwrap_or_default()
    })
}

/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_section_y(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .section(id)
            .map(|s| s.position.y)
            .unwrap_or_default()
    })
}

/// A section's root-space (canvas) x position — the accumulated ancestor
/// chain, the hit-test space. The client's resize ghost classifies its
/// press bands against the ring's root rect while stretching the ghost in
/// the parent's coordinate space (the commit payload's, ADR-0074) — the
/// two spaces part ways inside an embed's nested plane (ADR-0104). 0.0
/// when absent.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_abs_x(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .absolute_bounds(id)
            .map(|b| b.x0)
            .unwrap_or_default()
    })
}

/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_abs_y(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .absolute_bounds(id)
            .map(|b| b.y0)
            .unwrap_or_default()
    })
}

/// Gesture-time modifier context for the next pointer press/release (ADR-0314):
/// mask bits 1/2/4/8 = shift/control/alt/meta; only shift is read by the
/// machinery select arms and band commit. Never display state.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_set_modifiers(c: *mut WebCompositor, mods_mask: u32) {
    with_comp(c, |wc| wc.comp.set_shift(mods_mask & 1 != 0));
}

/// Pointer input, in root-local logical coordinates — the compositor routes
/// (ADR-0052's strict capture-or-nothing scan, the grab) and queues what it
/// delivers. Returns the addressed section (0 = dropped) — the client's
/// gesture engine reads it to begin a pure-local pan drag when the plane
/// wins the press (ADR-0055 decision 6).
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_pointer_down(c: *mut WebCompositor, x: f64, y: f64) -> Id {
    with_comp(c, |wc| {
        wc.comp.pointer_down(crate::render::scene::Point::new(x, y))
    })
    .unwrap_or(0)
}

/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_pointer_move(c: *mut WebCompositor, x: f64, y: f64) {
    with_comp(c, |wc| {
        wc.comp.pointer_move(crate::render::scene::Point::new(x, y))
    })
}

/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_pointer_up(c: *mut WebCompositor, x: f64, y: f64) {
    with_comp(c, |wc| {
        wc.comp.pointer_up(crate::render::scene::Point::new(x, y))
    })
}

/// Whether a section captures an event kind (or the `ui.event.any`
/// wildcard). The client's gesture engine reads the pure-local move
/// gesture's opt-in off the press's hit: the grabber capturing
/// `ui.event.moved` (ADR-0061). Returns 0/1; 0 also when the section is
/// absent.
///
/// # Safety
/// `c` must be a compositor pointer this module returned; `[kind_ptr,
/// kind_ptr + kind_len)` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_captures(
    c: *mut WebCompositor,
    id: Id,
    kind_ptr: *const u8,
    kind_len: u32,
) -> u32 {
    let kind = if kind_ptr.is_null() || kind_len == 0 {
        String::new()
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(kind_ptr, kind_len as usize) };
        String::from_utf8_lossy(bytes).into_owned()
    };
    let captures = with_comp(c, |wc| wc.comp.captures(id, &kind));
    u32::from(captures)
}

/// The move gesture's drag frame for a grabbed section (ADR-0061): the
/// ancestor the gesture translates — the morph frame. 0 when the walk
/// finds none.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_gesture_frame(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.gesture_frame(id)).unwrap_or(0)
}

/// The press's move-gesture opt-in, generalized (ADR-0070 decision 4): the
/// drag frame when the grabbed section itself captures `ui.event.moved`
/// (the grip — grabber-exact, ADR-0061) or when its drag frame captures it
/// (select mode opts plane-child frames in). 0 when no drag begins.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_move_drag_frame(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.move_drag_frame(id)).unwrap_or(0)
}

/// The press's tear-off classification (ADR-0141): the grabbed section
/// itself stamping the `ui.section.drag` prop — the tear-off drag's
/// subject (the outline ghost paints its bounds, the release commits
/// `ui.event.torn`). 0 when not a tear press. The classification beats
/// the move gesture's: the window bindings ask this first.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_tear_frame(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.tear_frame(id)).unwrap_or(0)
}

/// The slide gesture's thumb section (ADR-0176): nonzero when the grabbed
/// section carries the slider prop — the client marks the drag active (the
/// ghost holds until the commit's batch clears it) and repaints. `0` when
/// the press is not a slide.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_slider_frame(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.slider_frame(id)).unwrap_or(0)
}

/// A pure-local scroll commit (ADR-0055 decision 6): the browser pans
/// provisionally during the gesture and commits once — `origin` the
/// absolute new viewport origin in board coordinates, `(x, y)` the pointer
/// position the commit routes from when no drag-grab is active (wheel),
/// `fallback` the section a miss routes to (the plane; 0 = none — the commit
/// drops). Routed into the event queue (grabber-first, else capture-gated
/// hit-test, else the fallback); the worker delivers it and the driver pans.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_commit(
    c: *mut WebCompositor,
    x: f64,
    y: f64,
    ox: f64,
    oy: f64,
    fallback: Id,
) {
    with_comp(c, |wc| {
        wc.comp.scroll_commit(
            crate::render::scene::Point::new(x, y),
            crate::render::scene::Point::new(ox, oy),
            (fallback != 0).then_some(fallback),
        )
    })
}

/// The section a scroll commit at the point would route to (hit-tested
/// capture-gated, nothing queued) — the client's gesture engine reads it
/// to pick the pan arithmetic before committing: the board plane pans the
/// screen, a nested plane pans its embed (the embeds table names them,
/// ADR-0104). 0 when nothing captures at the point (the caller's fallback
/// rules).
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_target(
    c: *mut WebCompositor,
    x: f64,
    y: f64,
) -> Id {
    with_comp(c, |wc| {
        wc.comp
            .hit_test(crate::render::scene::Point::new(x, y), "ui.event.scrolled")
    })
    .map(|f| f.id)
    .unwrap_or(0)
}

/// Whether a section is armed for standard morph scrolling (ADR-0279):
/// carries a decoded `scroll` state from `ui.section.scrolling`.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_section(c: *mut WebCompositor, id: Id) -> u32 {
    with_comp(c, |wc| wc.comp.scroll_section(id).is_some()) as u32
}

/// The armed section's authoritative content offset (ADR-0279).
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_ox(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .scroll_section(id)
            .map(|s| s.offset.x)
            .unwrap_or_default()
    })
}

/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_oy(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .scroll_section(id)
            .map(|s| s.offset.y)
            .unwrap_or_default()
    })
}

/// The armed section's derived content extent width (ADR-0279).
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_ew(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .scroll_section(id)
            .map(|s| s.extent.w)
            .unwrap_or_default()
    })
}

/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_eh(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .scroll_section(id)
            .map(|s| s.extent.h)
            .unwrap_or_default()
    })
}

/// The armed section's line-height snap opt-in (ADR-0321): 0.0 when
/// absent (pixel wheel feel), else the positive line height.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_snap(c: *mut WebCompositor, id: Id) -> f64 {
    with_comp(c, |wc| {
        wc.comp
            .scroll_section(id)
            .and_then(|s| s.snap)
            .unwrap_or(0.0)
    })
}

/// Whether a section is a draggable scroll thumb (ADR-0317): returns the
/// section id when it carries the thumb marker, else 0.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_scroll_thumb_frame(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.scroll_thumb_frame(id)).unwrap_or(0)
}

/// Clears a thumb's provisional scrub feedback (ADR-0317): the thumb ghost
/// and its target section's provisional content translation.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_clear_scroll_thumb(c: *mut WebCompositor, id: Id) {
    with_comp(c, |wc| wc.comp.clear_scroll_thumb_gesture(id))
}

/// The provisional scroll translation delta (ADR-0279): added to the named
/// armed section's authoritative content translation during paint only —
/// browser wheel feedback, never display state; hit-testing ignores it.
/// Zero clears (the pan/ghost pattern).
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_paint_scroll(
    c: *mut WebCompositor,
    id: Id,
    dx: f64,
    dy: f64,
) {
    with_comp(c, |wc| {
        wc.comp
            .set_gesture_scroll(id, crate::render::scene::Point::new(dx, dy))
    })
}

/// The provisional pan (ADR-0055 decision 6): the named section's subtree
/// paints translated by `(ox, oy)` logical pixels until cleared — browser
/// gesture feedback, never display state; hit-testing ignores it. Zero
/// offsets clear.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_paint_pan(
    c: *mut WebCompositor,
    id: Id,
    ox: f64,
    oy: f64,
) {
    with_comp(c, |wc| {
        wc.comp
            .set_gesture_pan(id, crate::render::scene::Point::new(ox, oy))
    })
}

/// The drag outline (ADR-0061): the named section's bounding box paints as
/// a 1-logical-pixel foreground outline translated by `(ox, oy)` — the
/// classic drag outline, floating above the painted scene, moving with the
/// subtree ghost. Not a section: hit-testing never sees it. Zero offsets
/// clear.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_paint_outline(
    c: *mut WebCompositor,
    id: Id,
    ox: f64,
    oy: f64,
) {
    with_comp(c, |wc| {
        wc.comp
            .set_gesture_outline(id, crate::render::scene::Point::new(ox, oy))
    })
}

/// The playhead's phase (ADR-0183/0185): the browser's computed song-frame
/// position for the declared ephemeral phase, applied to every
/// `ui.section.playhead`-stamped section before the next paint. `on = 0`
/// clears the phase, and the bar falls back to the scene's static origin (a
/// paused transport, and the golden path, which never calls this). The phase
/// is browser-local time, never in the log; the paint path records the moved
/// bars' bands as dirty so the incremental blit follows them.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_playhead(c: *mut WebCompositor, on: u32, phase: f64) {
    with_comp(c, |wc| {
        wc.comp.set_playhead_phase((on != 0).then_some(phase));
    })
}

/// The declared paint clock for the step and palette-cycle phases (ADR-0225,
/// ADR-0233, ADR-0234): the browser's current time in milliseconds and its
/// reduced-motion preference, applied to every `ui.section.step`- and
/// `ui.section.cycle`-stamped section before the next paint. `on = 0` clears
/// the clock and pins the scene's static posture (the golden and reference
/// path); `reduced != 0` pins the static posture without erasing a latch.
/// The phases are browser-local time, never in the log; the paint path
/// records each changed section's band dirty so the incremental blit
/// follows.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_step_phase(
    c: *mut WebCompositor,
    on: u32,
    now_ms: f64,
    reduced: u32,
) {
    with_comp(c, |wc| {
        wc.comp
            .set_step_phase((on != 0).then_some(now_ms), reduced != 0);
    })
}

/// Whether any step-stamped (clamp or wrap) or cycle-stamped section still
/// needs the paint clock (ADR-0225, ADR-0233, ADR-0234) — the browser rAF
/// loop's gate. 1 while stepping/cycling, 0 at a clamp's last frame, under
/// reduced motion, or on the static path.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_stepping(c: *mut WebCompositor) -> u32 {
    with_comp(c, |wc| wc.comp.step_stepping() as u32)
}

/// The press's resize opt-in (ADR-0074): the grabbed section itself
/// capturing `ui.event.resized` — the select-mode ring. Returns the gesture
/// subject (the walk names the ring itself), 0 when the press is not a
/// resize.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_resize_frame(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.resize_frame(id)).unwrap_or(0)
}

/// The resize ring paired to a frame (ADR-0074): the frame's next sibling
/// when that sibling itself captures `ui.event.resized` — select mode
/// interleaves each ring immediately after its frame. 0 when the frame is
/// not windowed (no ring).
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_ring_frame(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.ring_for_frame(id)).unwrap_or(0)
}

/// The window bar paired to a frame (ADR-0250): the frame's previous
/// sibling when that sibling itself captures `ui.event.moved` and
/// `ui.event.pointer.down` directly — the assembly interleaves each bar
/// immediately before its frame. 0 when the frame is not windowed.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_bar_frame(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.bar_for_frame(id)).unwrap_or(0)
}

/// The bar paired to a ring's frame (ADR-0250): the client's resize ghost
/// moves and stretches the bar with the ring. 0 when no bar is paired.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_bar_for_ring(c: *mut WebCompositor, id: Id) -> Id {
    with_comp(c, |wc| wc.comp.bar_for_ring(id)).unwrap_or(0)
}

/// The ring ghost (ADR-0074): the named section paints at the overriding
/// rect `(x, y, w, h)` in place of its scene geometry — the ring sliding
/// with a move drag or stretching with a resize — above the painted scene;
/// hit-testing ignores it. Zero width or height clears.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_set_gesture_rect(
    c: *mut WebCompositor,
    id: Id,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) {
    with_comp(c, |wc| {
        wc.comp
            .set_gesture_rect(id, crate::render::scene::Rect::new(x, y, w, h))
    })
}

/// Keyboard input for the focused section: `text` in the browser key-name
/// convention; `mods_mask` bits 1/2/4/8 = shift/control/alt/meta.
///
/// # Safety
/// `c` must be a compositor pointer; `[text_ptr, text_ptr + text_len)` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_key(
    c: *mut WebCompositor,
    text_ptr: *const u8,
    text_len: u32,
    mods_mask: u32,
) {
    let text = if text_ptr.is_null() || text_len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(text_ptr, text_len as usize) })
            .into_owned()
    };
    let mut mods: Vec<&str> = Vec::new();
    if mods_mask & 1 != 0 {
        mods.push("ui.event.mod.shift");
    }
    if mods_mask & 2 != 0 {
        mods.push("ui.event.mod.control");
    }
    if mods_mask & 4 != 0 {
        mods.push("ui.event.mod.alt");
    }
    if mods_mask & 8 != 0 {
        mods.push("ui.event.mod.meta");
    }
    with_comp(c, |wc| wc.comp.key(&text, &mods));
}

/// Text ingress for the focused section (ADR-0249): the browser's paste
/// listener normalizes line endings and hands the plain text here; the
/// compositor routes it to the focused section iff it captures
/// `ui.event.text`.
///
/// # Safety
/// `c` must be a compositor pointer; `[text_ptr, text_ptr + text_len)` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_text(
    c: *mut WebCompositor,
    text_ptr: *const u8,
    text_len: u32,
) {
    let text = if text_ptr.is_null() || text_len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(text_ptr, text_len as usize) })
            .into_owned()
    };
    with_comp(c, |wc| wc.comp.text(&text));
}

/// Drain the routed event queue (JSON array of wire events — the worker
/// forwards them to the driver). Empty when nothing queued.
///
/// # Safety
/// `c` must be a compositor pointer this module returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ment_compositor_take_events(c: *mut WebCompositor) -> u32 {
    let evs = with_comp(c, |wc| wc.comp.take_events());
    stage_str(events_json(&evs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_version_is_two() {
        assert_eq!(ment_abi_version(), 2);
    }

    #[test]
    fn boot_bundle_parses_the_v2_source_json() {
        let json = r#"{
            "stdlib": [
                { "path": "mnt/stdlib/core.mnt", "text": "core" },
                { "path": "mnt/stdlib/db.mnt", "text": "db" }
            ],
            "demo": { "path": "mnt/demo.mnt", "text": "demo" }
        }"#;
        let bundle: BootBundle = serde_json::from_str(json).expect("bundle parses");
        assert_eq!(bundle.stdlib.len(), 2);
        assert_eq!(bundle.stdlib[0].path, "mnt/stdlib/core.mnt");
        assert_eq!(bundle.stdlib[1].text, "db");
        assert_eq!(bundle.demo.path, "mnt/demo.mnt");
        assert_eq!(bundle.demo.text, "demo");
    }
}
