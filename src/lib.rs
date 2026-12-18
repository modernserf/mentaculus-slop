//! Mentaculus core: the platform-neutral crate (ADR-0001) — concrete-syntax
//! front end (lexer → parser), the prototype interpreter (ADR-0022), the
//! database (ADR-0008/0050), and the display stack (ADR-0010/0054). The CLI
//! (`main.rs`) is one binding; the browser shell's WASM core (ADR-0051) is
//! the other, compiled from this same lib via the `web` module.

// The auto-trait (Send/Sync) chains through the interpreter's nested types
// (Machine → ParkedTask → ChoicePoint → Cont → im::Vector → RRBPool → …)
// exceed the default recursion limit of 128 when a `static OnceLock<Mutex<
// Machine>>` forces the check (the template fixtures, ADR-0087/0171).
// rustc currently accepts the overflow with a warning; the next release
// makes it a hard error, so the limit is raised here by one step.
#![recursion_limit = "256"]

pub mod ast;
#[cfg_attr(not(test), allow(dead_code))] // consumed by the wasm-gated shell + host tests
pub mod audio; // the play seam's native half: queued plays + the screen's mix → the host batch (ADR-0174)
pub mod db;
pub mod diag; // the spanned-diagnostic model (ADR-0238)
#[cfg(test)]
pub mod doc_tests;
#[cfg(test)]
pub mod editor_grammar;
pub mod emit; // the display-server seam: scene entities → protocol messages (wave 4, 7.2)
pub mod faces; // faces as database content (ADR-0078): the boot seed + the engine-side face table
pub mod formatter;
pub mod glossary;
pub mod glossary_html; // the `render-glossary` CLI subcommand
pub mod idents;
pub mod ids; // id minting: UUIDv7 with a per-target randomness source (ADR-0007, the wasm seam)
pub mod index; // the file-resident source index: heads + occurrences over the front end (ADR-0099)
pub mod interp;
pub mod lexer;
pub mod lint; // the static `.mnt` lint (ADR-0238)
pub mod parser;
pub mod perf; // the repaint-perf workstream's env-gated phase timers (MENT_PERF_PHASES)
pub mod reconcile; // the view runtime's diff half: the reconciler (wave 4 item 7.3)
pub mod render; // the reference compositor (ADR-0010 harness, wave 4 item 7.2)
pub mod runtime; // the display driver: the view runtime loop (ADR-0054, wave 4 item 7.12)
pub mod storage; // the durable log: append-and-replay frame file (ADR-0050, wave 5 item 6.2)
#[cfg_attr(not(test), allow(dead_code))] // consumed by doc-test drift checks
pub mod validator;
pub mod value;
#[cfg(target_arch = "wasm32")]
pub mod web;
pub mod wire; // the ADR-0051 shell's wire format: messages/events ↔ JSON (native-tested) // the WASM ABI: session + compositor (ADR-0051 decision 1)
