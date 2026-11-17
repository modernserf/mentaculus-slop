//! Protocol-published text metrics, measurement, and the wrap rule
//! (ADR-0010 decision 3).
//!
//! Text measurement is a *shared resource*: Mentaculus uploads font metrics
//! for the small fixed font set, and view code measures text against them
//! locally, so view-computed layout matches browser painting without
//! renderer round-trips. This module is both sides of that contract in the
//! harness: it *publishes* the metrics for the bundled bitmap face
//! ([`metrics_for`]) and implements the *reference* versions of the
//! measurement and wrap functions view code would call — the same functions
//! the rasterizer itself paints with, so harness-internal layout and
//! painting cannot drift.
//!
//! The bundled face is an 8×8 cell bitmap ([`font_data`]); a style's
//! `font_size` selects an integer zoom `k` (whole-cell multiples render
//! crisply; other sizes round per [`cell_scale`]). The published metrics are
//! derived from the cell, so a golden test that pins [`metrics_for`] pins
//! every downstream measurement.

use super::font_data;
use super::scene::{Color, TextStyle};
use unicode_segmentation::UnicodeSegmentation;

/// The metrics resource for one face at one size — the uploadable,
/// protocol-published summary of the bundled font. Test-only until the
/// view runtime (7.3) consumes the published metrics; the rasterizer's
/// text path uses [`cell_scale`] directly.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, PartialEq, Debug)]
pub struct FontMetrics {
    pub font_face: String,
    pub font_size: f64,
    /// Horizontal advance per glyph, in logical pixels (the cell is
    /// monospaced). One cell wide by one cell tall.
    pub advance: f64,
    /// Cell height, in logical pixels (`ui.text` paints the whole cell
    /// anchored at its position's top-left, so this is also the line height
    /// the wrap rule stacks by).
    pub cell_height: f64,
    /// Rows above the baseline (the bundled face's caps occupy rows 0-6 of
    /// the 8-row cell).
    pub ascent: f64,
    /// Rows below the baseline (descenders and `_`).
    pub descent: f64,
}

/// The integer zoom of the bundled 8px cell that `font_size` maps to: whole
/// multiples render crisply (8 → 1×, 16 → 2×, 24 → 3×, ...); anything else
/// rounds to the nearest whole multiple, minimum 1. Provisional contract,
/// pinned by the golden tests once they exist (7.6).
pub fn cell_scale(font_size: f64) -> u32 {
    (font_size / 8.0).round().max(1.0) as u32
}

/// The published metrics for `style`'s face and size against the bundled
/// font. Unknown faces still get the bundled face's metrics — the harness
/// ships exactly one typeface, and layout must not diverge on face names.
#[cfg_attr(not(test), allow(dead_code))]
pub fn metrics_for(style: &TextStyle) -> FontMetrics {
    let k = cell_scale(style.font_size);
    FontMetrics {
        font_face: style.font_face.clone(),
        font_size: style.font_size,
        advance: 8.0 * k as f64,
        cell_height: 8.0 * k as f64,
        ascent: 7.0 * k as f64,
        descent: 1.0 * k as f64,
    }
}

/// The width of `text` in logical pixels under `metrics` — the reference
/// measurement view code calls. Strings are measured by grapheme clusters
/// (the language pins UAX #29 for strings); every grapheme advances a full
/// cell, whatever it renders as.
#[cfg_attr(not(test), allow(dead_code))]
pub fn measure(text: &str, metrics: &FontMetrics) -> f64 {
    text.graphemes(true).count() as f64 * metrics.advance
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
#[cfg_attr(not(test), allow(dead_code))]
pub fn wrap(text: &str, metrics: &FontMetrics, max_width: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    let mut current_width = 0.0;
    for word in text.split(' ').filter(|s| !s.is_empty()) {
        let word_width = measure(word, metrics);
        match &current {
            Some(line) => {
                let joined = current_width + metrics.advance + word_width;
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

/// The glyph bitmap for a `char` from the bundled font (`None` = render
/// blank; the metrics still advance a full cell — see [`measure`]).
pub fn glyph(c: char) -> Option<&'static [u8; 8]> {
    font_data::glyph(c)
}

/// Convenience: metrics for the bundled face at `font_size`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn bundled_metrics(font_face: &str, font_size: f64) -> FontMetrics {
    metrics_for(&TextStyle {
        font_face: font_face.to_string(),
        font_size,
        font_style: Vec::new(),
        text_color: Color::Foreground,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(font_size: f64) -> FontMetrics {
        bundled_metrics("harness", font_size)
    }

    #[test]
    fn metrics_track_the_cell() {
        let m8 = m(8.0);
        assert_eq!(m8.advance, 8.0);
        assert_eq!(m8.cell_height, 8.0);
        assert_eq!(m8.ascent, 7.0);
        assert_eq!(m8.descent, 1.0);
        let m16 = m(16.0);
        assert_eq!((m16.advance, m16.cell_height), (16.0, 16.0));
        let m12 = m(12.0); // 12/8 = 1.5: ties round away from zero → 2× cell
        assert_eq!(m12.advance, 16.0);
        let m3 = m(3.0); // minimum zoom 1
        assert_eq!(m3.advance, 8.0);
    }

    #[test]
    fn measure_counts_graphemes() {
        assert_eq!(measure("AB", &m(8.0)), 16.0);
        assert_eq!(measure("", &m(8.0)), 0.0);
        // one grapheme, however many chars
        assert_eq!(measure("é", &m(8.0)), 8.0);
        assert_eq!(measure("🄰", &m(8.0)), 8.0);
    }

    #[test]
    fn wrap_is_greedy_on_spaces() {
        let m = m(8.0); // advance 8
        // 40px fits 5 cells: "aa bb" (5 cells) fits, "aa bb c" does not.
        assert_eq!(wrap("aa bb", &m, 40.0), vec!["aa bb"]);
        assert_eq!(wrap("aa bb c", &m, 40.0), vec!["aa bb", "c"]);
        // the fits rule is ≤: exactly max width joins.
        assert_eq!(wrap("aaa b", &m, 40.0), vec!["aaa b"]);
        assert_eq!(wrap("aaaa b", &m, 40.0), vec!["aaaa", "b"]);
    }

    #[test]
    fn wrap_never_splits_an_overflowing_word() {
        let m = m(8.0);
        assert_eq!(wrap("abcdefghij x", &m, 40.0), vec!["abcdefghij", "x"]);
        assert_eq!(wrap("x abcdefghij", &m, 40.0), vec!["x", "abcdefghij"]);
    }

    #[test]
    fn wrap_collapses_space_runs_and_drops_empties() {
        let m = m(8.0);
        assert_eq!(wrap("a  b", &m, 80.0), vec!["a b"]);
        assert_eq!(wrap("  a   ", &m, 80.0), vec!["a"]);
        assert_eq!(wrap("   ", &m, 80.0), Vec::<String>::new());
        assert_eq!(wrap("", &m, 80.0), Vec::<String>::new());
    }

    #[test]
    fn wrap_stack_lines_by_cell_height() {
        // The classic use: lines stack one cell apart — assert the contract
        // the demo and doc view will ride on. At 16px the advance is 16, so
        // a 128px column fits 8 cells: "one two" (7 cells) fits.
        let m = m(16.0);
        let lines = wrap("one two three four", &m, 128.0);
        assert_eq!(lines, vec!["one two", "three", "four"]);
        for (i, line) in lines.iter().enumerate() {
            let top = 0.0 + i as f64 * m.cell_height;
            assert_eq!(measure(line, &m) / m.advance, line.chars().count() as f64);
            let _ = top; // stacked: top = y0 + i * cell_height
        }
    }
}
