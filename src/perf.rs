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

/// Test-only deterministic work counters (ADR-0194). The budget tests assert
/// *work* — log replays, deep checkout clones, disk loads, solver steps,
/// forks — rather than wall-clock time, because the suite runs in parallel on
/// shared machines (ADR-0087's measurement hygiene) and timing assertions
/// would be flaky. Counters are thread-local and only accumulate inside
/// [`count::record`]: outside a recorded scope every bump is a no-op check,
/// and in non-test builds the whole module compiles to empty inline
/// functions. The ignored `bench_*` probes print timings and the same counts
/// as the human-readable measurement record.
pub mod count {
    /// Work accumulated during one [`record`] scope.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Counts {
        /// `Db::checkout()` calls — one full log replay each.
        pub db_checkouts: usize,
        /// Deep `Checkout::clone()` index copies. Read-only scheduler work
        /// shares `Arc<Checkout>` handles; only query entry and own-write
        /// copy-on-write advance should pay a deep clone.
        pub checkout_clones: usize,
        /// `load_disk_machine()` calls — the shared template pays at most one
        /// per test run; per-scene golden paths must clone, never reload.
        pub disk_loads: usize,
        /// Top-level query entries (`Machine::ask`/`ask_seeded`).
        pub asks: usize,
        /// Interpreter scheduler steps (`Machine::step`).
        pub solver_steps: usize,
        /// Forked task alternatives (`Machine::fork_alternative`).
        pub forks: usize,
        /// Successful machine transactions (`Machine::transact`) — each pays
        /// the deliberate copy-on-write view advance (ADR-0192).
        pub writes: usize,
        /// Full `Machine::snapshot()` rollbacks (ADR-0064) — the deliberate
        /// whole-machine clone around a test clause or `test.run`.
        pub snapshots: usize,
        /// Shared task-view handle clones (capture/fork/checkpoint). These are
        /// O(1) `Arc` bumps, not deep index copies.
        pub view_clones: usize,
    }

    #[cfg(test)]
    mod imp {
        use super::Counts;
        use std::cell::Cell;

        const ZERO: Counts = Counts {
            db_checkouts: 0,
            checkout_clones: 0,
            disk_loads: 0,
            asks: 0,
            solver_steps: 0,
            forks: 0,
            writes: 0,
            snapshots: 0,
            view_clones: 0,
        };

        thread_local! {
            static ACTIVE: Cell<bool> = const { Cell::new(false) };
            static COUNTS: Cell<Counts> = const { Cell::new(ZERO) };
        }

        #[inline]
        fn bump(f: impl FnOnce(&mut Counts)) {
            ACTIVE.with(|active| {
                if active.get() {
                    COUNTS.with(|counts| {
                        let mut c = counts.get();
                        f(&mut c);
                        counts.set(c);
                    });
                }
            });
        }

        struct Scope {
            prev_active: bool,
            prev_counts: Counts,
        }

        impl Drop for Scope {
            fn drop(&mut self) {
                ACTIVE.with(|a| a.set(self.prev_active));
                COUNTS.with(|c| c.set(self.prev_counts));
            }
        }

        /// Run `f` on the current thread with counting enabled, returning its
        /// value and the counts accumulated during the call. Nested scopes
        /// restore the enclosing scope's state, and a panic restores via the
        /// guard's drop. Thread-local state keeps parallel tests isolated.
        #[inline]
        pub fn record<T>(f: impl FnOnce() -> T) -> (T, Counts) {
            let _scope = Scope {
                prev_active: ACTIVE.with(|a| a.replace(true)),
                prev_counts: COUNTS.with(|c| c.replace(ZERO)),
            };
            let out = f();
            (out, COUNTS.with(|c| c.get()))
        }

        #[inline]
        pub fn db_checkout() {
            bump(|c| c.db_checkouts += 1);
        }
        #[inline]
        pub fn checkout_clone() {
            bump(|c| c.checkout_clones += 1);
        }
        #[inline]
        pub fn disk_load() {
            bump(|c| c.disk_loads += 1);
        }
        #[inline]
        pub fn ask() {
            bump(|c| c.asks += 1);
        }
        #[inline]
        pub fn solver_step() {
            bump(|c| c.solver_steps += 1);
        }
        #[inline]
        pub fn fork() {
            bump(|c| c.forks += 1);
        }
        #[inline]
        pub fn write() {
            bump(|c| c.writes += 1);
        }
        #[inline]
        pub fn snapshot() {
            bump(|c| c.snapshots += 1);
        }
        #[inline]
        pub fn view_clone() {
            bump(|c| c.view_clones += 1);
        }
    }

    #[cfg(not(test))]
    mod imp {
        use super::Counts;

        /// In non-test builds counting is compiled out; the API stays so
        /// instrumentation call sites need no `cfg(test)` gates.
        #[inline(always)]
        pub fn record<T>(f: impl FnOnce() -> T) -> (T, Counts) {
            (f(), Counts::default())
        }
        #[inline(always)]
        pub fn db_checkout() {}
        #[inline(always)]
        pub fn checkout_clone() {}
        #[inline(always)]
        pub fn disk_load() {}
        #[inline(always)]
        pub fn ask() {}
        #[inline(always)]
        pub fn solver_step() {}
        #[inline(always)]
        pub fn fork() {}
        #[inline(always)]
        pub fn write() {}
        #[inline(always)]
        pub fn snapshot() {}
        #[inline(always)]
        pub fn view_clone() {}
    }

    pub use imp::*;
}
