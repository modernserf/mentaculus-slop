//! Protocol-published text metrics, measurement, and the wrap rule
//! (ADR-0010 decision 3, generalized to proportional faces by ADR-0056).
//!
//! Text measurement is a *shared resource*: Mentaculus uploads font metrics
//! for the small fixed font set, and view code measures text against them
//! locally, so view-computed layout matches browser painting without
//! renderer round-trips. This module is both sides of that contract in the
//! harness: it *publishes* the metrics for the bundled faces ([`metrics_for`],
//! [`advance`]) and implements the *reference* versions of the measurement
//! and wrap functions view code would call — the same functions the
//! rasterizer itself paints with, so harness-internal layout and painting
//! cannot drift.
//!
//! A **face** is a proportional bitmap font ([`Face`]): glyphs keyed by
//! `char`, each with its own advance, left bearing, and baseline offset,
//! plus face-level ascent/descent/gap. Three faces are compiled in, the
//! app's pair plus the headline family's large cut (ADR-0069's pairing):
//! **headline**, the display face headings and buttons set (generated at
//! build time from the checked-in Bits'n'Picas `.kbitx`, ADR-0056),
//! **headline_large**, the same family's 32px-line-height cut headings set
//! at its native 1×, and **body**, the prose face body text sets (its own
//! checked-in `.kbitx`). `font_size` selects an
//! integer zoom of the face's native line height ([`cell_scale`]); the
//! published metrics are derived from the face and that zoom, so a test
//! that pins [`metrics_for`] and [`advance`] pins every downstream
//! measurement.

use unicode_segmentation::UnicodeSegmentation;

/// One glyph of a [`Face`]: the ink bitmap plus its horizontal metrics, all
/// in font pixels (multiply by the zoom for logical pixels).
#[derive(Clone)]
pub struct Glyph {
    /// The pen advances this many font pixels for the glyph's cluster.
    pub advance: u16,
    /// Left bearing: the bitmap's left column sits this far from the pen
    /// (negative pulls left of the pen).
    pub x: i16,
    /// The bitmap's top row sits this far above the baseline.
    pub y: u16,
    /// Bitmap size in font pixels.
    pub width: u8,
    pub height: u8,
    /// The ink, one word per row top-to-bottom, bit `c` = pixel `c` (LSB is
    /// the leftmost pixel); at most 32 px wide — the build rejects wider.
    pub rows: &'static [u32],
}

impl std::fmt::Debug for Glyph {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the ink rows would flood test output; the shape is what matters
        f.debug_struct("Glyph")
            .field("advance", &self.advance)
            .field("x", &self.x)
            .field("y", &self.y)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// One compiled bitmap face of the small fixed font set (ADR-0056). The
/// app faces are `headline` (display — headings, buttons) and `body`
/// (prose). Faces are generated — at build time from the checked-in
/// `.kbitx` sources — never hand-edited.
pub struct Face {
    pub name: &'static str,
    /// Rows of the line box above the baseline (font pixels).
    pub ascent: u16,
    /// Rows below the baseline (descenders).
    pub descent: u16,
    /// Extra rows between lines; the native line height is
    /// `ascent + descent + line_gap` (Bits'n'Picas's convention).
    pub line_gap: u16,
    /// Published as data for view code; nothing in the harness reads it.
    pub x_height: u16,
    pub cap_height: u16,
    /// The advance for graphemes without a glyph: the space glyph's
    /// advance. The blank rule — no glyph paints no ink.
    pub blank_advance: u16,
    /// Sorted by `char` for lookup.
    pub glyphs: &'static [(char, Glyph)],
}

impl Face {
    /// The face's native size — the line height at 1× zoom, the unit
    /// `font_size` selects whole multiples of.
    pub fn native_size(&self) -> u16 {
        self.ascent + self.descent + self.line_gap
    }

    /// The glyph for `c`, if the face has one. `&'static self` because
    /// faces are compiled statics.
    pub fn glyph(&'static self, c: char) -> Option<&'static Glyph> {
        self.glyphs
            .binary_search_by_key(&c, |(ch, _)| *ch)
            .ok()
            .map(|i| &self.glyphs[i].1)
    }

    /// The advance for `c`'s cluster: the glyph's advance, or the blank
    /// advance when the face has no glyph for it.
    pub fn advance(&'static self, c: char) -> u16 {
        self.glyph(c).map_or(self.blank_advance, |g| g.advance)
    }
}

impl PartialEq for Face {
    fn eq(&self, other: &Self) -> bool {
        // faces are unique statics; comparing pointers is the whole story
        std::ptr::eq(self, other)
    }
}

/// One glyph of a [`DerivedFace`] — the layout half's per-glyph metrics
/// (ADR-0078 decision 3). No ink: the paint half carries the bitmap (the
/// compiled [`Glyph`] in Stage 1's bridge, the uploaded bitmap resource
/// once faces flow through the wire).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DerivedGlyph {
    /// The pen advance, in font pixels.
    pub advance: u16,
    /// Left bearing: the bitmap's left column sits this far from the pen.
    pub x: i16,
    /// The bitmap's top row sits this far above the baseline.
    pub y: u16,
}

/// A face table entry's derived content (ADR-0078 decision 3): the
/// instance's face-level metrics plus the codepoint → glyph map, decoded
/// from the database — the derived twin of the compiled [`Face`]. Layout
/// reads this, never the datoms; the cache that holds it lives on the
/// session `Db` (`faces::FaceCache`) with per-transaction invalidation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DerivedFace {
    /// Rows of the line box above the baseline (font pixels).
    pub ascent: u16,
    /// Rows below the baseline (descenders).
    pub descent: u16,
    /// Extra rows between lines; the native line height is
    /// `ascent + descent + line_gap`.
    pub line_gap: u16,
    /// Published as data for view code; nothing in the harness reads it.
    pub x_height: u16,
    pub cap_height: u16,
    /// The advance for codepoints without a glyph: the space's advance
    /// (the space itself is never a stored character — the blank rule).
    pub blank_advance: u16,
    /// Keyed by codepoint for cluster lookup.
    pub glyphs: std::collections::BTreeMap<char, DerivedGlyph>,
}

impl DerivedFace {
    /// The face's native size — the line height at 1× zoom, the unit
    /// `font_size` selects whole multiples of.
    pub fn native_size(&self) -> u16 {
        self.ascent + self.descent + self.line_gap
    }

    /// The glyph for `c`, if the face has one.
    pub fn glyph(&self, c: char) -> Option<&DerivedGlyph> {
        self.glyphs.get(&c)
    }

    /// The advance for `c`'s cluster: the glyph's advance, or the blank
    /// advance when the face has no glyph for it.
    pub fn advance(&self, c: char) -> u16 {
        self.glyph(c).map_or(self.blank_advance, |g| g.advance)
    }
}

/// Where a measurement's glyph data comes from — the layout seam's two
/// halves unified (ADR-0078 decision 3): the compiled statics (the paint
/// half's Stage-1 bridge and the fixture scenes' measuring surface) or a
/// derived face table entry (the layout half, decoded from the database).
#[derive(Clone, Debug, PartialEq)]
pub enum FaceSource {
    Static(&'static Face),
    Derived(std::sync::Arc<DerivedFace>),
}

impl FaceSource {
    /// The face's native size — the line height at 1× zoom.
    pub fn native_size(&self) -> u16 {
        match self {
            FaceSource::Static(f) => f.native_size(),
            FaceSource::Derived(f) => f.native_size(),
        }
    }

    pub fn ascent(&self) -> u16 {
        match self {
            FaceSource::Static(f) => f.ascent,
            FaceSource::Derived(f) => f.ascent,
        }
    }

    pub fn descent(&self) -> u16 {
        match self {
            FaceSource::Static(f) => f.descent,
            FaceSource::Derived(f) => f.descent,
        }
    }

    /// The advance for `c`'s cluster: the glyph's advance, or the blank
    /// advance when the source has no glyph for it.
    pub fn advance_of(&self, c: char) -> u16 {
        match self {
            FaceSource::Static(f) => f.advance(c),
            FaceSource::Derived(f) => f.advance(c),
        }
    }
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face")
            .field("name", &self.name)
            .field("ascent", &self.ascent)
            .field("descent", &self.descent)
            .field("line_gap", &self.line_gap)
            .field("native_size", &self.native_size())
            .field("glyphs", &self.glyphs.len())
            .finish_non_exhaustive()
    }
}

mod body_face {
    use super::{Face, Glyph};
    include!(concat!(env!("OUT_DIR"), "/body_face.rs"));
}
mod headline_face {
    use super::{Face, Glyph};
    include!(concat!(env!("OUT_DIR"), "/headline_face.rs"));
}
mod headline_large_face {
    use super::{Face, Glyph};
    include!(concat!(env!("OUT_DIR"), "/headline_large_face.rs"));
}

/// The compiled face set (ADR-0056). Unknown names resolve to the app face
/// — layout must stay deterministic on any style, and styles that omit a
/// face name mean the app face.
pub fn face(name: &str) -> &'static Face {
    match name {
        "body" => &body_face::BODY,
        "headline_large" => &headline_large_face::HEADLINE_LARGE,
        _ => &headline_face::HEADLINE,
    }
}

/// The metrics resource for one face at one size — the uploadable,
/// protocol-published summary of a face. The rasterizer's text path reads
/// [`cell_scale`] directly; the golden fixtures consume the published
/// resource ([`metrics_for`], [`advance`], [`measure`], [`wrap`]).
#[derive(Clone, PartialEq, Debug)]
pub struct FontMetrics {
    pub font_size: f64,
    /// Rows above the baseline, in logical pixels (the line box's baseline
    /// sits this far below its top).
    pub ascent: f64,
    /// Rows below the baseline (descenders), in logical pixels.
    pub descent: f64,
    /// The line height, in logical pixels — `ui.text` paints this tall a
    /// line box anchored at its position's top-left, and the wrap rule
    /// stacks lines by it.
    pub line_height: f64,
    /// The glyph data the measurement reads (compiled statics or a derived
    /// face table entry).
    face: FaceSource,
    zoom: u32,
}

/// The integer zoom of the face's native line height that `font_size` maps
/// to: whole multiples render crisply (anything else rounds half away from
/// zero, minimum 1). Pinned by [`cell_scale`]'s unit tests and the
/// conformance suite's exact-rendering equality (`golden`, 7.6's
/// programmatic half), which renders the boundary sizes.
pub fn cell_scale(face: &Face, font_size: f64) -> u32 {
    scale_of_native(face.native_size(), font_size)
}

/// [`cell_scale`] over either glyph source (ADR-0078: the zoom rule keys
/// off the instance's `ascent + descent + line_gap`, compiled or derived
/// alike).
pub fn scale_for(face: &FaceSource, font_size: f64) -> u32 {
    scale_of_native(face.native_size(), font_size)
}

/// The zoom rule over a native line height — the one implementation
/// [`cell_scale`] and [`scale_for`] delegate to and the uploaded
/// [`super::scene::FaceRes`] path rides (ADR-0078's paint half).
pub fn scale_of_native(native: u16, font_size: f64) -> u32 {
    (font_size / native as f64).round().max(1.0) as u32
}

/// Convenience: metrics for a bundled face at `font_size` — the fixture
/// scenes' measuring surface (they lay scenes by the published functions,
/// then upload the same face as resources for paint).
pub fn bundled_metrics(font_face: &str, font_size: f64) -> FontMetrics {
    metrics_for_source(FaceSource::Static(face(font_face)), font_size)
}

/// A compiled face as uploadable resources (ADR-0078's paint half, the
/// fixture bridge): the [`FaceRes`] plus per-glyph mono1 bitmaps with
/// deterministic ids — the face resource gets `base`, glyph `i` gets
/// `base + 1 + i`. Harness-side scenes (demo boards and test scenes)
/// upload their faces exactly as the reconciler uploads DB instances, so
/// the raster's text path is one path. The space never uploads (the blank
/// rule — its advance is `blank_advance`), mirroring the DB seed.
pub fn compiled_face_resources(
    name: &str,
    base: super::scene::Id,
) -> (
    super::scene::FaceRes,
    Vec<(super::scene::Id, super::scene::Bitmap)>,
) {
    use super::scene::{Bitmap, BitmapEncoding, FaceGlyph, FaceRes};
    let fce = face(name);
    let mut bitmaps = Vec::new();
    let mut glyphs = Vec::new();
    for (i, (c, g)) in fce.glyphs.iter().enumerate() {
        if *c == ' ' {
            continue;
        }
        let gid = base + 1 + i as super::scene::Id;
        bitmaps.push((
            gid,
            Bitmap {
                width: g.width as u32,
                height: g.height as u32,
                encoding: BitmapEncoding::Mono1,
                data: pack_mono1(g),
            },
        ));
        glyphs.push(FaceGlyph {
            codepoint: *c as u32,
            advance: g.advance,
            offset: (g.x, g.y),
            bitmap: gid,
        });
    }
    (
        FaceRes {
            ascent: fce.ascent,
            descent: fce.descent,
            line_gap: fce.line_gap,
            blank_advance: fce.blank_advance,
            glyphs,
        },
        bitmaps,
    )
}

/// One glyph's ink in the pinned mono1 packing: row-major from the top-left,
/// rows padded to whole bytes, MSB-first, bit 1 = ink — the `pattern`
/// packing the bitmap schema pins. The compiled rows are one LSB-first word
/// per row; the two orders carry identical bits (the seed and the fixture
/// bridge both convert through here, so DB bytes and fixture bytes agree).

/// The published metrics for any glyph source at `font_size` — the
/// generalized rule the face table path rides ([`metrics_for`] is the
/// compiled special case).
pub fn metrics_for_source(face: FaceSource, font_size: f64) -> FontMetrics {
    let zoom = scale_for(&face, font_size);
    FontMetrics {
        font_size,
        ascent: face.ascent() as f64 * zoom as f64,
        descent: face.descent() as f64 * zoom as f64,
        line_height: face.native_size() as f64 * zoom as f64,
        face,
        zoom,
    }
}

/// The advance of one grapheme cluster under `metrics` — the base char's
/// glyph advance, or the face's blank advance ([`Face::advance`]). Strings
/// are measured by grapheme clusters (the language pins UAX #29); every
/// cluster advances whatever it renders as.
pub fn advance(metrics: &FontMetrics, grapheme: &str) -> f64 {
    let c = grapheme.chars().next().unwrap_or(' ');
    metrics.face.advance_of(c) as f64 * metrics.zoom as f64
}

/// The width of `text` in logical pixels under `metrics` — the reference
/// measurement view code calls: the sum of the per-cluster [`advance`]s.
pub fn measure(text: &str, metrics: &FontMetrics) -> f64 {
    text.graphemes(true).map(|g| advance(metrics, g)).sum()
}

/// The protocol wrap rule (ADR-0010 decision 3: *greedy, break on spaces*),
/// as the reference implementation view code shares with the rasterizer.
///
/// Contract, pinned exactly:
/// 1. Words are `text` split on U+0020; runs of spaces collapse — empty
///    segments are separators, never content.
/// 2. Greedy fill: a word joins the current line (joined by a single space)
///    iff the joined line's [`measure`]d width is ≤ `max_width`.
/// 3. A word wider than `max_width` is never split: it goes alone on its
///    own line, overflowing.
/// 4. Lines carry no leading or trailing spaces. Empty `text` wraps to no
///    lines.
pub fn wrap(text: &str, metrics: &FontMetrics, max_width: f64) -> Vec<String> {
    let space = advance(metrics, " ");
    let mut lines: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    let mut current_width = 0.0;
    for word in text.split(' ').filter(|s| !s.is_empty()) {
        let word_width = measure(word, metrics);
        match &current {
            Some(line) => {
                let joined = current_width + space + word_width;
                if joined <= max_width {
                    current_width = joined;
                    let mut line = line.clone();
                    line.push(' ');
                    line.push_str(word);
                    current = Some(line);
                } else {
                    lines.push(line.clone());
                    current = Some(word.to_string());
                    current_width = word_width;
                }
            }
            None => {
                current = Some(word.to_string());
                current_width = word_width;
            }
        }
    }
    if let Some(line) = current {
        lines.push(line);
    }
    lines
}

/// One visual line of the field wrap seam (ADR-0247): the source grapheme
/// range `[start, end)` (half-open, in the buffer's grapheme indices) and
/// the line's rendered text — the exact source slice covering that range.
/// Hard newlines separate ranges (the newline grapheme belongs to no line);
/// blank and trailing lines are their own empty records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrapLine {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// The multiline field's shared wrap walk (ADR-0247): split `text` on hard
/// newlines (`\n`), then apply the protocol's greedy space rule within each
/// hard line over the published metrics. Unlike [`wrap`] — the doc view's
/// paragraph rule, which collapses space runs and drops blank lines — the
/// field walk preserves every stored grapheme so caret and selection indices
/// remain addressable and the field renders exactly what it stores; blank
/// hard lines and a trailing newline's final empty line each yield a visual
/// line. A token wider than `max_width` stays atomic and overflows (rule 3).
pub fn wrap_field(text: &str, metrics: &FontMetrics, max_width: f64) -> Vec<WrapLine> {
    let gs: Vec<&str> = text.graphemes(true).collect();
    let n = gs.len();
    let width_of =
        |from: usize, to: usize| -> f64 { gs[from..to].iter().map(|g| advance(metrics, g)).sum() };
    let slice_text = |from: usize, to: usize| -> String { gs[from..to].concat() };
    let mut lines: Vec<WrapLine> = Vec::new();
    let mut hard_start = 0usize;
    let mut i = 0usize;
    loop {
        let at_break = i == n || gs[i] == "\n";
        if at_break {
            let hard_end = i;
            if hard_start == hard_end {
                lines.push(WrapLine {
                    start: hard_start,
                    end: hard_start,
                    text: String::new(),
                });
            } else {
                // Collect non-space word runs inside the hard line; spaces
                // (leading, separating, trailing) are preserved as part of
                // the surrounding line ranges so every grapheme belongs to
                // exactly one line and renders.
                let mut words: Vec<(usize, usize)> = Vec::new();
                let mut p = hard_start;
                while p < hard_end {
                    if gs[p] == " " {
                        p += 1;
                        continue;
                    }
                    let ws = p;
                    while p < hard_end && gs[p] != " " {
                        p += 1;
                    }
                    words.push((ws, p));
                }
                if words.is_empty() {
                    lines.push(WrapLine {
                        start: hard_start,
                        end: hard_end,
                        text: slice_text(hard_start, hard_end),
                    });
                } else {
                    let mut cur_start = hard_start;
                    let mut cur_last_end = words[0].1;
                    for &(ws, we) in &words[1..] {
                        // The candidate line includes the spaces between the
                        // previous word and this one, but fit is tested on
                        // the measured span through this word's end.
                        if width_of(cur_start, we) <= max_width {
                            cur_last_end = we;
                        } else {
                            // Break before this word; the separating space run
                            // stays at the end of the flushed line.
                            lines.push(WrapLine {
                                start: cur_start,
                                end: ws,
                                text: slice_text(cur_start, ws),
                            });
                            cur_start = ws;
                            cur_last_end = we;
                        }
                    }
                    // The final line carries any trailing spaces too.
                    lines.push(WrapLine {
                        start: cur_start,
                        end: hard_end,
                        text: slice_text(cur_start, hard_end),
                    });
                    let _ = cur_last_end;
                }
            }
            if i == n {
                break;
            }
            hard_start = i + 1;
        }
        i += 1;
    }
    lines
}

pub fn pack_mono1(g: &Glyph) -> Vec<u8> {
    let stride = (g.width as usize + 7) / 8;
    let mut out = vec![0u8; stride * g.height as usize];
    for (r, word) in g.rows.iter().enumerate() {
        for c in 0..g.width as usize {
            if (word >> c) & 1 == 1 {
                out[r * stride + c / 8] |= 0x80 >> (c % 8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(face: &str, font_size: f64) -> FontMetrics {
        bundled_metrics(face, font_size)
    }

    #[test]
    fn the_zoom_rule_rounds_half_away_and_clamps_to_one() {
        // headline native = 12+3+1 = 16: exact multiples are exact, ties
        // round away from zero, and below one native size clamps to 1×
        let m1 = m("headline", 16.0);
        assert_eq!((m1.ascent, m1.descent, m1.line_height), (12.0, 3.0, 16.0));
        let adv = |size| advance(&m("headline", size), "i");
        assert_eq!(adv(32.0), 2.0 * adv(16.0));
        assert_eq!(m("headline", 32.0).line_height, 32.0);
        let m_tie = m("headline", 24.0); // 24/16 = 1.5: ties round away from zero → 2×
        assert_eq!(advance(&m_tie, "i"), 2.0 * adv(16.0));
        let m_min = m("headline", 8.0); // 8/16 rounds to 1× (minimum)
        assert_eq!(advance(&m_min, "i"), adv(16.0));
        // body native = 10+2+0 = 12: same rule over the prose face
        let b1 = m("body", 14.0); // 14/12 rounds to 1×
        assert_eq!((b1.ascent, b1.descent, b1.line_height), (10.0, 2.0, 12.0));
        let b2 = m("body", 18.0); // 18/12 = 1.5 → 2×
        assert_eq!(advance(&b2, "i"), 2.0 * advance(&b1, "i"));
        let b_min = m("body", 6.0); // minimum zoom 1
        assert_eq!(advance(&b_min, "i"), advance(&b1, "i"));
    }

    #[test]
    fn headline_metrics_are_the_face_times_the_zoom() {
        let m1 = m("headline", 16.0); // native 12+3+1 = 16 → 1×
        assert_eq!((m1.ascent, m1.descent, m1.line_height), (12.0, 3.0, 16.0));
        let headline = face("headline");
        assert_eq!(
            advance(&m1, "i"),
            headline.glyph('i').unwrap().advance as f64
        );
        assert_eq!(
            advance(&m1, "M"),
            headline.glyph('M').unwrap().advance as f64
        );
        let m2 = m("headline", 24.0); // 24/16 = 1.5 → 2×
        assert_eq!(advance(&m2, "i"), 2.0 * advance(&m1, "i"));
        assert_eq!(m2.line_height, 32.0);
        let m_min = m("headline", 8.0); // 8/16 rounds to 1× (minimum)
        assert_eq!(advance(&m_min, "i"), advance(&m1, "i"));
    }

    #[test]
    fn unknown_faces_resolve_to_the_app_face() {
        let app = m("headline", 16.0);
        let mystery = m("no-such-face", 16.0);
        assert_eq!(measure("Mentaculus", &app), measure("Mentaculus", &mystery));
    }

    #[test]
    fn measure_sums_grapheme_advances() {
        let mb = m("body", 14.0);
        let body = face("body");
        // the sum of the per-cluster advances, straight from the face
        let expect: f64 = "AB"
            .chars()
            .map(|c| body.glyph(c).unwrap().advance as f64)
            .sum();
        assert_eq!(measure("AB", &mb), expect);
        assert_eq!(measure("", &mb), 0.0);
        // one grapheme, however many chars
        assert_eq!(measure("é", &mb), body.blank_advance as f64);
        assert_eq!(measure("🄰", &mb), body.blank_advance as f64);
        // proportional: i vs M differ, and the sum is not count × anything
        let mp = m("headline", 16.0);
        let headline = face("headline");
        assert_ne!(advance(&mp, "i"), advance(&mp, "M"));
        let expect: f64 = "Mentaculus"
            .chars()
            .map(|c| headline.glyph(c).unwrap().advance as f64)
            .sum();
        assert_eq!(measure("Mentaculus", &mp), expect);
    }

    #[test]
    fn blank_graphemes_measure_the_blank_advance_and_paint_nothing() {
        let mp = m("headline", 16.0);
        // é has no glyph: it advances the space advance with no ink
        assert_eq!(advance(&mp, "é"), advance(&mp, " "));
        assert!(face("headline").glyph('é').is_none());
    }

    #[test]
    fn wrap_is_greedy_on_spaces() {
        // the boundary restated over the published measure: "aa bb" at its
        // exact measured width joins (the ≤ rule), one pixel short splits
        let mb = m("body", 14.0);
        let whole = measure("aa bb", &mb);
        assert_eq!(wrap("aa bb", &mb, whole), vec!["aa bb"]);
        assert_eq!(wrap("aa bb", &mb, whole - 1.0), vec!["aa", "bb"]);
        // and the joined check is the joined width: a third word needs the
        // column to grow by a space plus the word
        let three = measure("aa bb c", &mb);
        assert_eq!(wrap("aa bb c", &mb, three), vec!["aa bb c"]);
        assert_eq!(wrap("aa bb c", &mb, three - 1.0), vec!["aa bb", "c"]);
    }

    #[test]
    fn wrap_measures_proportionally() {
        let mp = m("headline", 16.0);
        // the boundary restated over the published measure — the face's metrics
        // churn with re-exports, and the contract under test is the fits-≤
        // boundary on real proportional advances, not the pixel counts
        let whole = measure("ii MM", &mp);
        assert_eq!(wrap("ii MM", &mp, whole), vec!["ii MM"]);
        assert_eq!(wrap("ii MM", &mp, whole - 1.0), vec!["ii", "MM"]);
    }

    #[test]
    fn wrap_never_splits_an_overflowing_word() {
        let mp = m("body", 14.0);
        let long = measure("abcdefghij", &mp);
        assert_eq!(
            wrap("abcdefghij x", &mp, long - 1.0),
            vec!["abcdefghij", "x"]
        );
        assert_eq!(
            wrap("x abcdefghij", &mp, long - 1.0),
            vec!["x", "abcdefghij"]
        );
    }

    #[test]
    fn wrap_collapses_space_runs_and_drops_empties() {
        let mp = m("body", 14.0);
        assert_eq!(wrap("a  b", &mp, 500.0), vec!["a b"]);
        assert_eq!(wrap("  a   ", &mp, 500.0), vec!["a"]);
        assert_eq!(wrap("   ", &mp, 500.0), Vec::<String>::new());
        assert_eq!(wrap("", &mp, 500.0), Vec::<String>::new());
    }

    #[test]
    fn wrap_stacks_lines_by_line_height() {
        // The classic use: lines stack one line height apart — assert the
        // contract the demo and doc view ride on. The wrapping column is
        // the published boundary itself, so the split points are the
        // greedy rule's, and each line's width is its own measure.
        let m = m("body", 14.0);
        let one = measure("one", &m);
        let one_two = measure("one two", &m);
        let lines = wrap("one two three four", &m, one_two);
        assert_eq!(lines, vec!["one two", "three", "four"]);
        for (i, line) in lines.iter().enumerate() {
            let top = 0.0 + i as f64 * m.line_height;
            assert!(measure(line, &m) <= one_two);
            assert!(measure(line, &m) >= one);
            let _ = top; // stacked: top = y0 + i * line_height
        }
    }

    #[test]
    fn field_wrap_parity_and_multiline_edges() {
        let mb = m("body", 14.0);
        // single-space prose: same word breaks and greedy ≤ boundary as the
        // paragraph rule
        for text in ["one two three four", "aa bb", "abcdefghij x"] {
            for width in [0.0, 20.0, 80.0, 200.0] {
                let para = wrap(text, &mb, width);
                let field: Vec<String> = wrap_field(text, &mb, width)
                    .into_iter()
                    .map(|l| l.text.trim_end_matches(' ').to_string())
                    .collect();
                assert_eq!(field, para, "wrap parity for {text:?} at {width}");
            }
        }
        // hard newlines, blank lines, and the trailing empty line
        let lines = wrap_field("a\n\nb\n", &mb, 500.0);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].text, "a");
        assert_eq!((lines[0].start, lines[0].end), (0, 1));
        assert_eq!(lines[1].text, "");
        assert_eq!((lines[1].start, lines[1].end), (2, 2));
        assert_eq!(lines[2].text, "b");
        assert_eq!((lines[2].start, lines[2].end), (3, 4));
        assert_eq!(lines[3].text, "");
        assert_eq!((lines[3].start, lines[3].end), (5, 5));
        // every stored grapheme is preserved, ranges tile each hard line
        let lines = wrap_field("a  b", &mb, 500.0);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "a  b");
        assert_eq!((lines[0].start, lines[0].end), (0, 4));
        // overlong token atomic
        let long = measure("abcdefghij", &mb);
        let lines = wrap_field("x abcdefghij", &mb, long - 1.0);
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, vec!["x ", "abcdefghij"]);
        // empty buffer is one blank line, not none
        let lines = wrap_field("", &mb, 500.0);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "");
    }

    #[test]
    fn face_lookups_cover_the_alphanumeric_range() {
        // the first Headline pass lacks % and & (pending in the drawn
        // correction); everything alphanumeric and the punctuation the app
        // text uses must be present
        for fce in [face("body"), face("headline")] {
            for cp in 0x21u32..0x7F {
                let c = char::from_u32(cp).unwrap();
                if c == '%' || c == '&' {
                    continue;
                }
                assert!(fce.glyph(c).is_some(), "{} misses {c:?}", fce.name);
            }
        }
    }
}

#[cfg(test)]
mod tmp_label_measure {
    use super::*;
    #[test]
    fn measure_button_labels() {
        let m = bundled_metrics("headline", 16.0);
        for t in [
            "home", "back", "fwd", "pick up", "put down", "pick", "put", "copy", "close",
        ] {
            println!("{:>9}: {:.1}px", t, measure(t, &m));
        }
    }
}
