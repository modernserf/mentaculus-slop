//! The repaint-perf workstream's phase timers (the measurement
//! infrastructure the charter names): opt-in wall-clock phases behind the
//! `MENT_PERF_PHASES` environment variable, printed to stderr — one line
//! per timed render. Off by default (a `OnceLock` read, so an off render
//! pays one bool check per phase boundary); the bench probes and the
//! browser timeline work read these lines as their native half of the
//! evidence. Native-only: the browser side measures through
//! `performance.mark/measure` instead (worker.js), so the gate compiles to
//! a no-op on wasm32.

/// Whether phase printing is on: `MENT_PERF_PHASES` set to anything but
/// empty/`0` (checked once; the process lifetime is one session, the
/// browser worker one machine).
pub fn phases_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var("MENT_PERF_PHASES") {
        Ok(v) => !v.is_empty() && v != "0",
        Err(_) => false,
    })
}

/// Resolve-site counters (the resolve_tree anatomy): styles, faces, and
/// glyph bitmaps re-resolved per emission. The reconciler resolves each
/// op's style fresh — a text op names its style entity, and the style
/// resolution re-resolves the face shadow (all glyph bitmaps) behind it,
/// so the counts expose the repeated-work blast radius directly. Read and
/// reset by the reconcile phase line (delta per emission).
pub mod resolves {
    use std::sync::atomic::{AtomicUsize, Ordering};
    pub static STYLE: AtomicUsize = AtomicUsize::new(0);
    pub static FACE: AtomicUsize = AtomicUsize::new(0);
    pub static BITMAP: AtomicUsize = AtomicUsize::new(0);
    /// The `font.glyph`/face-shadow character-entity scans: how many
    /// candidate entities the value index returned (each then read for its
    /// codepoint), and how many lookups paid that scan. The quadratic shape
    /// in the character-table walk is rows × candidates.
    pub static GLYPH_SCANNED: AtomicUsize = AtomicUsize::new(0);
    pub static GLYPH_LOOKUPS: AtomicUsize = AtomicUsize::new(0);
    /// (style, face, bitmap) deltas since the last `take`, resetting all.
    pub fn take() -> (usize, usize, usize) {
        (
            STYLE.swap(0, Ordering::Relaxed),
            FACE.swap(0, Ordering::Relaxed),
            BITMAP.swap(0, Ordering::Relaxed),
        )
    }
    /// (scanned, lookups) deltas since the last glyph take, resetting both.
    /// Separate from [`take`] so the assembly phase (view code's
    /// `font.glyph` calls) and `resolve_tree` (the face shadow's own scan)
    /// attribute their scans to their own phase line.
    pub fn take_glyphs() -> (usize, usize) {
        (
            GLYPH_SCANNED.swap(0, Ordering::Relaxed),
            GLYPH_LOOKUPS.swap(0, Ordering::Relaxed),
        )
    }
}

/// Prints one phase line when phases are on. `label` names the batch
/// (render/reconcile), `parts` the (phase, preformatted value) pairs in
/// call order — durations format as µs, counts as bare integers, so one
/// helper serves both.
pub fn phase_line(label: &str, parts: &[(&str, String)]) {
    if !phases_enabled() || parts.is_empty() {
        return;
    }
    let body: Vec<String> = parts
        .iter()
        .map(|(name, v)| format!("{name}={v}"))
        .collect();
    eprintln!("[perf] {label}: {}", body.join(" "));
}

/// The canonical duration formatting: whole microseconds (unambiguous at
/// these scales, where the 0.1 ms digit matters).
pub fn us(d: std::time::Duration) -> String {
    format!("{}µs", d.as_micros())
}
