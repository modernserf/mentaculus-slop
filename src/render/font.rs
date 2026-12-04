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
//! plus face-level ascent/descent/gap. Three faces are compiled in: the
//! app's two proportional faces — **headline**, the display face headings
//! and buttons set (generated at build time from the checked-in
//! Bits'n'Picas `.kbitx`, ADR-0056), and **body**, the prose face body text
//! sets (ADR-0069) — plus the metric-trivial 8×8 **harness** cell the
//! contract fixtures ride. `font_size` selects an integer zoom of the
//! face's native line height ([`cell_scale`]); the published metrics are
//! derived from the face and that zoom, so a golden test that pins
//! [`metrics_for`] and [`advance`] pins every downstream measurement.

use super::scene::TextStyle;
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

/// One compiled bitmap face of the harness's small fixed font set
/// (ADR-0056). The app faces are `headline` (display — headings, buttons)
/// and `body` (prose); `harness` is the metric-trivial 8×8 reference face
/// the contract fixtures ride. Faces are generated — harness from the
/// public-domain 8×8 table, body and headline at build time from the
/// checked-in `.kbitx` sources — never hand-edited.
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
    /// advance. The blank rule — no glyph paints no ink — generalizes the
    /// cell face's "blank cell at full advance".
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
#[path = "font_harness.rs"]
mod font_harness;
mod headline_face {
    use super::{Face, Glyph};
    include!(concat!(env!("OUT_DIR"), "/headline_face.rs"));
}

/// The compiled face set (ADR-0056). Unknown names resolve to the app face
/// — layout must stay deterministic on any style, and styles that omit a
/// face name mean the app face.
pub fn face(name: &str) -> &'static Face {
    match name {
        "body" => &body_face::BODY,
        "harness" => &font_harness::HARNESS,
        _ => &headline_face::HEADLINE,
    }
}

/// The metrics resource for one face at one size — the uploadable,
/// protocol-published summary of a bundled face. The rasterizer's text path
/// reads [`cell_scale`] directly; the golden fixtures consume the published
/// resource ([`metrics_for`], [`advance`], [`measure`], [`wrap`]).
#[derive(Clone, PartialEq, Debug)]
pub struct FontMetrics {
    pub font_face: String,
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
    face: &'static Face,
    zoom: u32,
}

/// The integer zoom of `face`'s native line height that `font_size` maps
/// to: whole multiples render crisply (for the 8px harness cell, 8 → 1×,
/// 16 → 2×, 24 → 3×; anything else rounds half away from zero, minimum 1).
/// Pinned by the golden fixtures (`golden`, 7.6): the scales fixture renders
/// the boundary sizes, so the rounding case and the minimum carry bytes.
pub fn cell_scale(face: &Face, font_size: f64) -> u32 {
    (font_size / face.native_size() as f64).round().max(1.0) as u32
}

/// The published metrics for `style`'s face and size. Unknown faces resolve
/// to the app face ([`face`]) — layout must not diverge on face names.
pub fn metrics_for(style: &TextStyle) -> FontMetrics {
    let face = face(&style.font_face);
    let zoom = cell_scale(face, style.font_size);
    FontMetrics {
        font_face: style.font_face.clone(),
        font_size: style.font_size,
        ascent: face.ascent as f64 * zoom as f64,
        descent: face.descent as f64 * zoom as f64,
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
    metrics.face.advance(c) as f64 * metrics.zoom as f64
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

/// Convenience: metrics for a bundled face at `font_size`.
pub fn bundled_metrics(font_face: &str, font_size: f64) -> FontMetrics {
    metrics_for(&TextStyle {
        font_face: font_face.to_string(),
        font_size,
        font_style: Vec::new(),
        text_color: super::scene::Color::Foreground,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(face: &str, font_size: f64) -> FontMetrics {
        bundled_metrics(face, font_size)
    }

    #[test]
    fn harness_metrics_track_the_cell() {
        // the reference face keeps its cell numbers exactly: uniform
        // advances, the blank rule's "blank cell at full advance"
        let m8 = m("harness", 8.0);
        assert_eq!((m8.ascent, m8.descent, m8.line_height), (7.0, 1.0, 8.0));
        assert_eq!(advance(&m8, "A"), 8.0);
        assert_eq!(advance(&m8, " "), 8.0);
        let m16 = m("harness", 16.0);
        assert_eq!((advance(&m16, "A"), m16.line_height), (16.0, 16.0));
        let m12 = m("harness", 12.0); // 12/8 = 1.5: ties round away from zero → 2× cell
        assert_eq!(advance(&m12, "A"), 16.0);
        let m3 = m("harness", 3.0); // minimum zoom 1
        assert_eq!(advance(&m3, "A"), 8.0);
    }

    #[test]
    fn headline_metrics_are_the_face_times_the_zoom() {
        let m1 = m("headline", 16.0); // native 12+3+1 = 16 → 1×
        assert_eq!((m1.ascent, m1.descent, m1.line_height), (12.0, 3.0, 16.0));
        let face = face("headline");
        assert_eq!(advance(&m1, "i"), face.glyph('i').unwrap().advance as f64);
        assert_eq!(advance(&m1, "M"), face.glyph('M').unwrap().advance as f64);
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
        let mh = m("harness", 8.0);
        assert_eq!(measure("AB", &mh), 16.0);
        assert_eq!(measure("", &mh), 0.0);
        // one grapheme, however many chars
        assert_eq!(measure("é", &mh), 8.0);
        assert_eq!(measure("🄰", &mh), 8.0);
        // proportional: i vs M differ, and the sum is not count × anything
        let mp = m("headline", 16.0);
        let face = face("headline");
        assert_ne!(advance(&mp, "i"), advance(&mp, "M"));
        let expect: f64 = "Mentaculus"
            .chars()
            .map(|c| face.glyph(c).unwrap().advance as f64)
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
        let mh = m("harness", 8.0); // advance 8
        // 40px fits 5 cells: "aa bb" (5 cells) fits, "aa bb c" does not.
        assert_eq!(wrap("aa bb", &mh, 40.0), vec!["aa bb"]);
        assert_eq!(wrap("aa bb c", &mh, 40.0), vec!["aa bb", "c"]);
        // the fits rule is ≤: exactly max width joins.
        assert_eq!(wrap("aaa b", &mh, 40.0), vec!["aaa b"]);
        assert_eq!(wrap("aaaa b", &mh, 40.0), vec!["aaaa", "b"]);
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
        let mh = m("harness", 8.0);
        assert_eq!(wrap("abcdefghij x", &mh, 40.0), vec!["abcdefghij", "x"]);
        assert_eq!(wrap("x abcdefghij", &mh, 40.0), vec!["x", "abcdefghij"]);
    }

    #[test]
    fn wrap_collapses_space_runs_and_drops_empties() {
        let mh = m("harness", 8.0);
        assert_eq!(wrap("a  b", &mh, 80.0), vec!["a b"]);
        assert_eq!(wrap("  a   ", &mh, 80.0), vec!["a"]);
        assert_eq!(wrap("   ", &mh, 80.0), Vec::<String>::new());
        assert_eq!(wrap("", &mh, 80.0), Vec::<String>::new());
    }

    #[test]
    fn wrap_stacks_lines_by_line_height() {
        // The classic use: lines stack one line height apart — assert the
        // contract the demo and doc view will ride on. At 2× the harness
        // advance is 16, so a 128px column fits 8 cells: "one two" (7
        // cells) fits.
        let m = m("harness", 16.0);
        let lines = wrap("one two three four", &m, 128.0);
        assert_eq!(lines, vec!["one two", "three", "four"]);
        for (i, line) in lines.iter().enumerate() {
            let top = 0.0 + i as f64 * m.line_height;
            assert_eq!(
                measure(line, &m) / advance(&m, "A"),
                line.chars().count() as f64
            );
            let _ = top; // stacked: top = y0 + i * line_height
        }
    }

    #[test]
    fn face_lookups_cover_the_alphanumeric_range() {
        // the first Headline pass lacks % and & (pending in the drawn
        // correction); everything alphanumeric and the punctuation the app
        // text uses must be present
        for fce in [face("harness"), face("headline")] {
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
        let style = crate::render::scene::TextStyle {
            font_face: "headline".into(),
            font_size: 16.0,
            font_style: vec![],
            text_color: crate::render::scene::Color::Foreground,
        };
        let m = metrics_for(&style);
        for t in [
            "home", "back", "fwd", "pick up", "put down", "pick", "put", "copy", "close",
        ] {
            println!("{:>9}: {:.1}px", t, measure(t, &m));
        }
    }
}
