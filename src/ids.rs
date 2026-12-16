//! Id minting (ADR-0007: entity and transaction ids are UUIDv7s) with a
//! per-target randomness source.
//!
//! Native builds draw from uuid's rng. **The WASM core must not**: uuid's
//! `js` feature crosses the boundary through wasm-bindgen's externref
//! machinery — its entropy call passes a `js_sys::Uint8Array` *object*, so
//! the raw import's `(ptr, len)` shape is not what it seems, and feeding it
//! a memory pointer would scatter entropy at an arbitrary linear-memory
//! offset. The hand-rolled ABI carries no JS values; so on wasm32 the
//! source is the host's crypto pulled once at boot into a splitmix64 seed
//! (raw `(ptr, len)` import), the timestamp comes from the host clock, and
//! the random fields are constructed per RFC 9562 by hand. uuid is built
//! for wasm32 without its `v7`/rng features entirely (see Cargo.toml).
//!
//! Ordering: the seeded counter makes ids process-unique and monotonic in
//! *draw* order; the timestamp field tracks the host clock. Within one
//! millisecond the sort order of two ids is draw order — uuid's own
//! construction gives the same guarantee through its per-process counter,
//! so ADR-0007's caveats ("approximate order under clock skew") read the
//! same on both targets.

#[cfg(not(target_arch = "wasm32"))]
pub fn now_v7() -> uuid::Uuid {
    uuid::Uuid::now_v7()
}

/// Wall-clock unix milliseconds for the stamped `db.tx.at` metadata
/// (ADR-0206). Native reads the system clock; wasm reads the host clock
/// import the v7 id path already crosses.
#[cfg(not(target_arch = "wasm32"))]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(target_arch = "wasm32")]
pub use imp::{now_ms, now_v7};

#[cfg(target_arch = "wasm32")]
mod imp {
    use std::sync::atomic::{AtomicU64, Ordering};

    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        /// Fill `len` bytes from the host's entropy source
        /// (crypto.getRandomValues) — the one randomness crossing.
        fn ment_host_random(ptr: *mut u8, len: u32);
        /// The host clock in unix milliseconds (Date.now) — the v7
        /// timestamp field.
        fn ment_host_now() -> f64;
    }

    static STATE: AtomicU64 = AtomicU64::new(0);

    fn seed_once() -> u64 {
        static SEED: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        *SEED.get_or_init(|| {
            let mut b = [0u8; 8];
            unsafe { ment_host_random(b.as_mut_ptr(), 8) };
            let s = u64::from_le_bytes(b);
            if s == 0 {
                // splitmix64's forbidden state (the addend maps it back)
                0xA076_1D64_78BD_642F
            } else {
                s
            }
        })
    }

    /// One splitmix64 draw, seeded from the host at first use.
    fn next_random() -> u64 {
        let mut s = STATE.load(Ordering::Relaxed);
        loop {
            // 0 marks unseeded; the first draw folds the host's entropy in.
            let next = if s == 0 {
                seed_once().wrapping_add(0x9E37_79B9_7F4A_7C15)
            } else {
                s.wrapping_add(0x9E37_79B9_7F4A_7C15)
            };
            match STATE.compare_exchange_weak(s, next, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => {
                    let mut z = next.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    z ^= z >> 27;
                    z = z.wrapping_mul(0x94D0_49BB_1331_11EB);
                    return z ^ (z >> 31);
                }
                Err(actual) => s = actual,
            }
        }
    }

    pub fn now_ms() -> u64 {
        unsafe { ment_host_now() as u64 }
    }

    pub fn now_v7() -> uuid::Uuid {
        let ts_ms = now_ms();
        let r = next_random();
        let rand_a = ((r >> 48) & 0x0FFF) as u16;
        let rand_b = r & 0x3FFF_FFFF_FFFF_FFFF;
        let mut b = [0u8; 16];
        b[0..6].copy_from_slice(&ts_ms.to_be_bytes()[2..8]);
        b[6] = 0x70 | (rand_a >> 8) as u8; // version 7
        b[7] = rand_a as u8;
        b[8] = 0x80 | (rand_b >> 56) as u8; // variant 10
        b[9..16].copy_from_slice(&rand_b.to_be_bytes()[1..8]);
        uuid::Uuid::from_bytes(b)
    }
}
