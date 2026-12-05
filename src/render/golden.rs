//! The golden metric-conformance fixtures (wave 4, item 7.6): the test
//! side of ADR-0010's published text metrics and wrap rule.
//!
//! The protocol publishes a text-measurement contract — the metrics
//! resource ([`font::bundled_metrics`], derived from a compiled face via
//! [`font::cell_scale`]), the per-glyph advance ([`font::advance`]), the
//! measurement function ([`font::measure`]), and the wrap rule
//! ([`font::wrap`]) — and view code computes layout from it *before*
//! anything paints: line boxes, stacking, underlines, and column widths
//! are all measured, not observed. Conformance means the pixels agree with
//! that computation: painted text never escapes the measured rect, glyphs
//! advance exactly the published advances, lines stack by the published
//! line height, and a measured-width box hugs its text.
//!
//! This module pins that claim two ways:
//!
//! 1. **Exact-buffer goldens.** Four fixtures, each a scene whose *every
//!    position is computed by the published functions* — the view-code
//!    stance, so the golden tests exactly the claim view code relies on.
//!    (The fixtures are harness-side Rust, not glossary views: the
//!    machine-side re-expression of measurement is 8.7's
//!    `ui.text.measure`/`ui.text.wrap` dogfood, and a fixture that calls
//!    the reference functions directly is the tighter probe.) Each is
//!    rendered and byte-compared at the suite's scales: **1:1**, the
//!    human-review form (device pixels are logical pixels), and **2:1**,
//!    the manifest goldens' shipping scale ([`crate::emit::GOLDEN_SCALE`]).
//!    Files live under `docs/screenshots/metrics-*.png` beside the
//!    manifest goldens, with the same churn discipline: goldens are few,
//!    updates are explicit (`render-demo --bless`), failures write the
//!    actual bytes to `target/screenshots/`, and the renderer is
//!    bit-deterministic — a diff always means a real change.
//! 2. **Programmatic conformance assertions**, which pin every scale even
//!    though only two get bytes: painted text must equal *exactly* the
//!    published cell rendering (glyph bits × `cell_scale` × the
//!    nearest-device-pixel snap, restated independently in the tests from
//!    the contract, not by calling the rasterizer's text path); ink never
//!    escapes the measured rect; and — the integer-aligned fixtures'
//!    geometry being integral, which pixel-center sampling makes exact —
//!    painting at scale k is precisely the k× expansion of painting at
//!    scale 1, asserted for k = 2..4. The snap fixture is the deliberate
//!    exception: fractional origins snap per scale (the nearest *device*
//!    pixel), so it is pinned directly instead — by the snap assertions and
//!    its 1:1/2:1 golden pair.
//!
//! The four fixtures, one contract facet each:
//!
//! - `metrics-wrap` — the wrap rule: a paragraph wrapped by [`font::wrap`]
//!   (greedy, break on spaces, exact-fit joins, overflow words never
//!   split), stacked at the line height; beside it the first lines spread
//!   out, each hugged by a measured-width box and underlined by a line of
//!   exactly the measured extent. A non-ASCII grapheme (`é`) rides the
//!   text: it measures a full cell and paints blank, and the layout shows
//!   it.
//! - `metrics-scales` — the metrics resource: one string at font sizes
//!   8/12/16/24/3, each row's box exactly `measure × line_height` and its
//!   baseline line at `y + ascent`. The 12px row renders at 2× (rounding)
//!   and the 3px row at 1× (minimum zoom), pinning [`font::cell_scale`]
//!   visually and bytewise.
//! - `metrics-fit` — the measured exact-fit boundary: the same word in a
//!   box one advance wider than measured, exactly measured, and one
//!   advance short (overflowing the box edge by a cell).
//! - `metrics-snap` — origin snapping: text and an image at fractional
//!   positions snap to the nearest device pixel as a unit while box edges
//!   center-sample; the 1:1 and 2:1 goldens show a half-pixel pair landing
//!   a device pixel apart at 1:1 and collapsing at 2:1.
//! - `metrics-proportional` — the per-glyph contract (ADR-0056): the app's
//!   Headline face wrapping through the same published functions, each
//!   line's measured-width box hugging its proportional extents, lines
//!   stacked at the face's line height. This fixture's bytes churn with
//!   every Headline re-export — bless after each font iteration.

use super::scene::{
    Bitmap, BitmapEncoding, Color, DrawOp, Id, LineStyle, Message, Point, RectStyle, Rgba, Section,
    Size, Style, TextStyle, Theme,
};
use super::{Compositor, Framebuffer, font};

/// The device scales the byte goldens pin: 1:1 (the review form) and 2:1
/// (the suite's shipping scale, [`crate::emit::GOLDEN_SCALE`]). Every other
/// scale is pinned exactly by the covariance assertions.
pub const GOLDEN_SCALES: [u32; 2] = [1, 2];

/// The fixture root section's protocol id — the only section each scene
/// has, so ops' local coordinates are canvas coordinates.
const ROOT: Id = 1;

/// One fixture: a named scene (message log) and the canvas it paints onto.
/// `integer_aligned` says whether every drawn coordinate is a whole logical
/// pixel; only such fixtures are scale-covariant (see the covariance test).
pub struct Fixture {
    pub name: &'static str,
    pub canvas: Size,
    pub log: Vec<Message>,
    pub integer_aligned: bool,
}

/// The tracked golden path for `fixture` at `scale` (repository-relative,
/// like the manifest goldens').
fn golden_path(name: &str, scale: u32) -> String {
    format!("docs/screenshots/{name}-{scale}x.png")
}

/// Assembles a fixture log: theme first (the harness resolves slots at draw
/// time), then the uploads, then the root section and its draw ops.
fn scene_log(name: &'static str, canvas: Size, uploads: Vec<Message>, ops: Vec<DrawOp>) -> Fixture {
    let mut log = Vec::with_capacity(uploads.len() + 3);
    log.push(Message::SetTheme(Theme::classic()));
    log.extend(uploads);
    log.push(Message::UpsertSection(Section {
        id: ROOT,
        position: Point::new(0.0, 0.0),
        size: canvas,
        capture: vec![],
        children: vec![],
        caret: None,
    }));
    log.push(Message::Draw { section: ROOT, ops });
    Fixture {
        name,
        canvas,
        log,
        integer_aligned: true,
    }
}

/// The face-upload id bases, per face: fixtures sharing a face share one
/// upload (the scales fixture's five styles reference the same resource),
/// and glyph bitmap ids allocate deterministically above the base (the
/// bridge's `base + 1 + i`), clear of every style/pattern/image id.
const HARNESS_FACE: Id = 900;
const HEADLINE_FACE: Id = 950;

fn face_base(name: &str) -> Id {
    if name == "harness" {
        HARNESS_FACE
    } else {
        HEADLINE_FACE
    }
}

/// The face + glyph-bitmap uploads for a bundled face — bitmaps before the
/// face, the reconciler's nested-resource order (ADR-0078's paint half at
/// the fixture bridge: harness-side scenes upload faces exactly as the
/// reconciler uploads DB instances).
fn face_uploads(name: &str, base: Id) -> Vec<Message> {
    let (res, bitmaps) = font::compiled_face_resources(name, base);
    let mut msgs: Vec<Message> = bitmaps
        .into_iter()
        .map(|(id, b)| Message::UploadBitmap(id, b))
        .collect();
    msgs.push(Message::UploadFace(base, res));
    msgs
}

fn text_style(face: &str, font_size: f64) -> TextStyle {
    TextStyle {
        font_face: face_base(face),
        font_size,
        font_style: vec![],
        text_color: Color::Foreground,
    }
}

fn fill_style() -> RectStyle {
    RectStyle {
        fill_color: Some(Color::Tint),
        ..Default::default()
    }
}

fn line_style() -> LineStyle {
    LineStyle {
        stroke_color: Some(Color::Tone),
        stroke_width: Some(1.0),
        stroke_pattern: None,
    }
}

/// The wrap-rule fixture's paragraph: ASCII plus one non-ASCII grapheme —
/// it measures a full cell and paints blank, so the wrapped layout shows
/// the measure/paint split the contract allows.
const WRAP_TEXT: &str = "greedy on spaces; overflow never splits; a blank cell advances too: é.";

/// The wrap fixture's column width: ten cells at font size 8 — wide enough
/// that one joined line lands exactly on it (the ≤ boundary).
const WRAP_WIDTH: f64 = 80.0;

/// How many of the wrapped lines the annotated right column spreads out.
const WRAP_ANNOTATED: usize = 4;

/// The annotated column's vertical pitch: box (8) + underline (1) + gap.
const WRAP_PITCH: f64 = 20.0;

/// The wrap rule: left column stacks the wrapped lines at exactly
/// `line_height` (the classic layout `wrap` exists to enable); right column
/// spreads the first lines, each in a measured-width box over a
/// measured-extent underline — hugging, pinned in pixels.
fn wrap_fixture() -> Fixture {
    let m = font::bundled_metrics("harness", 8.0);
    let lines = font::wrap(WRAP_TEXT, &m, WRAP_WIDTH);
    let (x0, y0) = (8.0, 8.0);
    let (xa, ya) = (112.0, 8.0);
    let mut ops = Vec::new();
    // left: the plain stacked layout
    for (i, line) in lines.iter().enumerate() {
        ops.push(DrawOp::Text {
            position: Point::new(x0, y0 + i as f64 * m.line_height),
            style: 10,
            text: line.clone(),
        });
    }
    // right: measured boxes + measured underlines
    for (i, line) in lines.iter().take(WRAP_ANNOTATED).enumerate() {
        let y = ya + i as f64 * WRAP_PITCH;
        let w = font::measure(line, &m);
        ops.push(DrawOp::Rect {
            position: Point::new(xa, y),
            size: Size::new(w, m.line_height),
            style: 20,
        });
        ops.push(DrawOp::Text {
            position: Point::new(xa, y),
            style: 10,
            text: line.clone(),
        });
        ops.push(DrawOp::Line {
            from: Point::new(xa, y + m.line_height),
            to: Point::new(xa + w - 1.0, y + m.line_height),
            style: 21,
        });
    }
    let height = ya + (WRAP_ANNOTATED - 1) as f64 * WRAP_PITCH + m.line_height + 1.0 + 7.0;
    scene_log(
        "metrics-wrap",
        Size::new(192.0, height),
        face_uploads("harness", HARNESS_FACE)
            .into_iter()
            .chain([
                Message::UploadStyle(10, Style::Text(text_style("harness", 8.0))),
                Message::UploadStyle(20, Style::Rect(fill_style())),
                Message::UploadStyle(21, Style::Line(line_style())),
            ])
            .collect(),
        ops,
    )
}

/// The metrics resource: "Mentaculus" at font sizes 8/12/16/24/3 — one box
/// per row, exactly `measure × line_height` (the yellow always fits the
/// text it was measured for), and a baseline line at `y + ascent`. The 12px
/// row renders at 2× cell (round-half) and the 3px row at 1× (minimum
/// zoom), so `cell_scale`'s rounding is visible in the golden bytes.
fn scales_fixture() -> Fixture {
    const SIZES: [f64; 5] = [8.0, 12.0, 16.0, 24.0, 3.0];
    const TEXT: &str = "Mentaculus"; // ten cells, no descenders: the baseline row stays clean
    let x0 = 8.0;
    let mut y = 8.0;
    let mut uploads = Vec::new();
    let mut ops = Vec::new();
    for (n, size) in SIZES.iter().enumerate() {
        let style = text_style("harness", *size);
        let m = font::bundled_metrics("harness", *size);
        let w = font::measure(TEXT, &m);
        uploads.push(Message::UploadStyle(30 + n as Id, Style::Text(style)));
        ops.push(DrawOp::Rect {
            position: Point::new(x0, y),
            size: Size::new(w, m.line_height),
            style: 20,
        });
        ops.push(DrawOp::Line {
            from: Point::new(x0, y + m.ascent),
            to: Point::new(x0 + w - 1.0, y + m.ascent),
            style: 21,
        });
        ops.push(DrawOp::Text {
            position: Point::new(x0, y),
            style: 30 + n as Id,
            text: TEXT.into(),
        });
        y += m.line_height + 8.0;
    }
    let width = x0 + 8.0 * 3.0 * 10.0 + 8.0; // the 24px row is 240 logical px wide
    scene_log(
        "metrics-scales",
        Size::new(width, y),
        face_uploads("harness", HARNESS_FACE)
            .into_iter()
            .chain([
                Message::UploadStyle(20, Style::Rect(fill_style())),
                Message::UploadStyle(21, Style::Line(line_style())),
            ])
            .chain(uploads)
            .collect(),
        ops,
    )
}

/// The exact-fit boundary: "conform" (seven cells) in a tint box one cell
/// wider than measured, exactly measured, and one cell short — the short
/// box's right edge cuts one advance inside the word, the overflow plain to
/// see. `wrap`'s `≤` rule makes the middle box the largest a line box can
/// be while still joining.
fn fit_fixture() -> Fixture {
    let m = font::bundled_metrics("harness", 8.0);
    let word = "conform";
    let w = font::measure(word, &m);
    let rows: [(f64, f64, &str); 3] = [
        (8.0, w + font::advance(&m, " "), "+1 cell"),
        (88.0, w, "measured"),
        (160.0, w - font::advance(&m, " "), "-1 cell"),
    ];
    let mut ops = Vec::new();
    for (x, box_w, caption) in rows {
        ops.push(DrawOp::Rect {
            position: Point::new(x, 12.0),
            size: Size::new(box_w, 16.0),
            style: 20,
        });
        ops.push(DrawOp::Text {
            position: Point::new(x, 16.0),
            style: 10,
            text: word.into(),
        });
        ops.push(DrawOp::Text {
            position: Point::new(x, 32.0),
            style: 10,
            text: caption.into(),
        });
    }
    scene_log(
        "metrics-fit",
        Size::new(216.0, 48.0),
        face_uploads("harness", HARNESS_FACE)
            .into_iter()
            .chain([
                Message::UploadStyle(10, Style::Text(text_style("harness", 8.0))),
                Message::UploadStyle(20, Style::Rect(fill_style())),
            ])
            .collect(),
        ops,
    )
}

/// Origin snapping: text and an image at integer, sub-half, and over-half
/// fractional positions against integer-aligned boxes. Origins snap to the
/// nearest device pixel as a unit; box edges center-sample per pixel. The
/// "ay"/image pair at 15.4/15.6 (87.4/87.6) lands a device pixel apart at
/// 1:1 and collapses onto one device column at 2:1 — the golden pair shows
/// it, the snap assertions pin it.
fn snap_fixture() -> Fixture {
    const ROWS: [(f64, f64, f64); 3] = [(8.0, 16.0, 12.0), (32.0, 15.4, 35.5), (56.0, 15.6, 59.6)];
    // 8×5 checker in the tone and tint slots' colors, so it reads against
    // the tint boxes (provisional raw RGBA8 encoding pending DESIGN.md #26)
    let (w, h) = (8u32, 5u32);
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for j in 0..h {
        for i in 0..w {
            let c = if (i + j) % 2 == 0 {
                Rgba::new(75, 75, 130, 1.0)
            } else {
                Rgba::new(255, 255, 0, 1.0)
            };
            pixels.extend_from_slice(&[c.r, c.g, c.b, 255]);
        }
    }
    let mut ops = Vec::new();
    for (y_box, x_snap, y_snap) in ROWS {
        ops.push(DrawOp::Rect {
            position: Point::new(8.0, y_box),
            size: Size::new(96.0, 12.0),
            style: 20,
        });
        ops.push(DrawOp::Text {
            position: Point::new(x_snap, y_snap),
            style: 10,
            text: "ay".into(),
        });
        ops.push(DrawOp::Image {
            position: Point::new(x_snap + 72.0, y_snap),
            image: 40,
            scale: 1,
        });
    }
    scene_log(
        "metrics-snap",
        Size::new(112.0, 76.0),
        face_uploads("harness", HARNESS_FACE)
            .into_iter()
            .chain([
                Message::UploadStyle(10, Style::Text(text_style("harness", 8.0))),
                Message::UploadStyle(20, Style::Rect(fill_style())),
                Message::UploadBitmap(
                    40,
                    Bitmap {
                        width: w,
                        height: h,
                        encoding: BitmapEncoding::Rgba8,
                        data: pixels,
                    },
                ),
            ])
            .collect(),
        ops,
    )
    .with_snapped_origins()
}

impl Fixture {
    /// Marks the fixture as carrying fractional (snapped) origins: not
    /// scale-covariant — snapping picks the nearest device pixel *at each
    /// scale*, so the per-scale behavior is pinned directly instead.
    fn with_snapped_origins(mut self) -> Self {
        self.integer_aligned = false;
        self
    }
}

/// The per-glyph contract on the app's proportional face (ADR-0056):
/// Headline at 1× — a paragraph wrapped by the same published functions,
/// each line in a measured-width box over a measured-extent underline
/// (hugging proportional extents: no two lines' boxes match), lines
/// stacked at the face's line height. The exact-fit row shows one space
/// advance deciding a join. This fixture's bytes churn with every
/// Headline re-export.
fn proportional_fixture() -> Fixture {
    let m = font::bundled_metrics("headline", 16.0);
    let text = "The quick brown fox jumps over a lazy dog";
    let column = 176.0;
    let lines = font::wrap(text, &m, column);
    let (x0, y0) = (8.0, 8.0);
    let mut ops = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let y = y0 + i as f64 * m.line_height;
        let w = font::measure(line, &m);
        ops.push(DrawOp::Rect {
            position: Point::new(x0, y),
            size: Size::new(w, m.line_height),
            style: 20,
        });
        ops.push(DrawOp::Text {
            position: Point::new(x0, y),
            style: 10,
            text: line.clone(),
        });
        // the measured extent, in the line box's last row — Headline's
        // gap row, free of ink even under descenders
        ops.push(DrawOp::Line {
            from: Point::new(x0, y + m.line_height - 1.0),
            to: Point::new(x0 + w - 1.0, y + m.line_height - 1.0),
            style: 21,
        });
    }
    let height = y0 + lines.len() as f64 * m.line_height + 8.0;
    scene_log(
        "metrics-proportional",
        Size::new(column + 16.0, height),
        face_uploads("headline", HEADLINE_FACE)
            .into_iter()
            .chain([
                Message::UploadStyle(10, Style::Text(text_style("headline", 16.0))),
                Message::UploadStyle(20, Style::Rect(fill_style())),
                Message::UploadStyle(21, Style::Line(line_style())),
            ])
            .collect(),
        ops,
    )
}

/// The fixture suite, one contract facet each (module docs).
pub fn fixtures() -> Vec<Fixture> {
    vec![
        wrap_fixture(),
        scales_fixture(),
        fit_fixture(),
        snap_fixture(),
        proportional_fixture(),
    ]
}

/// Renders one fixture at `scale` device px per logical px. Fixture scenes
/// are warning-free by construction (theme uploaded first); a warning here
/// is a fixture bug.
pub fn paint(fixture: &Fixture, scale: u32) -> Framebuffer {
    let mut comp = Compositor::new();
    comp.apply_log(&fixture.log);
    let warnings = comp.take_warnings();
    assert!(
        warnings.is_empty(),
        "fixture {} painted with warnings: {warnings:?}",
        fixture.name
    );
    comp.paint(fixture.canvas, scale)
}

/// Checks (or, with `bless`, rewrites) every fixture golden at every suite
/// scale: paint → encode → byte-compare against the tracked file. Never
/// called with `bless` from a test — blessing is a human decision made
/// through the `render-demo --bless` subcommand, which blesses the manifest
/// goldens ([`crate::emit::check_goldens`]) and this suite together.
pub fn check_all(bless: bool) -> Result<Vec<String>, String> {
    let mut report = Vec::new();
    for fixture in fixtures() {
        for scale in GOLDEN_SCALES {
            let path = golden_path(fixture.name, scale);
            let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(&path);
            let fb = paint(&fixture, scale);
            let bytes = fb.to_png(Rgba::new(255, 255, 255, 1.0));
            if bless {
                if let Some(dir) = repo.parent() {
                    std::fs::create_dir_all(dir)
                        .map_err(|e| format!("creating {}: {e}", dir.display()))?;
                }
                std::fs::write(&repo, &bytes)
                    .map_err(|e| format!("writing {}: {e}", repo.display()))?;
                report.push(format!(
                    "blessed {path} ({}×{} px at {scale}×, {} bytes)",
                    fb.width,
                    fb.height,
                    bytes.len()
                ));
            } else {
                let expected = std::fs::read(&repo).map_err(|_| {
                    format!(
                        "{path}: golden missing — write it with `cargo run -- render-demo --bless`"
                    )
                })?;
                if expected != bytes {
                    let name = format!("{}-{scale}x.actual.png", fixture.name);
                    let actual =
                        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/screenshots");
                    std::fs::create_dir_all(&actual).ok();
                    let actual = actual.join(name);
                    std::fs::write(&actual, &bytes)
                        .map_err(|e| format!("writing {}: {e}", actual.display()))?;
                    return Err(format!(
                        "{path}: rendered bytes differ from the blessed golden\n  blessed: {}\n  actual:  {}\n  if the change is intended, re-bless with `cargo run -- render-demo --bless`",
                        repo.display(),
                        actual.display()
                    ));
                }
                report.push(format!(
                    "{path}: ok ({}×{} px at {scale}×)",
                    fb.width, fb.height
                ));
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use unicode_segmentation::UnicodeSegmentation;

    /// The pixels that differ from the unpainted framebuffer — the drawn
    /// ink (fixtures render on nothing; the byte goldens flatten onto white).
    fn ink(fb: &Framebuffer) -> BTreeSet<(u32, u32)> {
        let mut set = BTreeSet::new();
        for j in 0..fb.height {
            for i in 0..fb.width {
                if fb.pixel(i, j) != Some([0, 0, 0, 0]) {
                    set.insert((i, j));
                }
            }
        }
        set
    }

    /// Renders one text draw alone on a blank canvas (protocol-level: a
    /// log through the compositor, like every real frame).
    fn render_one_text(
        face: &str,
        style: &TextStyle,
        at: Point,
        text: &str,
        canvas: Size,
        scale: u32,
    ) -> Framebuffer {
        let fixture = scene_log(
            "probe",
            canvas,
            face_uploads(face, face_base(face))
                .into_iter()
                .chain([Message::UploadStyle(10, Style::Text(style.clone()))])
                .collect(),
            vec![DrawOp::Text {
                position: at,
                style: 10,
                text: text.into(),
            }],
        );
        paint(&fixture, scale)
    }

    /// The published rendering of `text`, restated from the contract —
    /// the face's glyph bits ([`font::Face::glyph`]) at their own advances
    /// × the integer zoom ([`font::cell_scale`]) × the nearest-device-pixel
    /// snap — independently of the rasterizer's text path. This is the
    /// conformance target the assertions below check the painted pixels
    /// against.
    fn published_ink(
        text: &str,
        face: &str,
        style: &TextStyle,
        at: Point,
        scale: u32,
        canvas: Size,
    ) -> BTreeSet<(u32, u32)> {
        let k = scale as i64;
        let (w_dev, h_dev) = (
            (canvas.w * scale as f64).round() as i64,
            (canvas.h * scale as f64).round() as i64,
        );
        let fce = font::face(face);
        let font_px = font::cell_scale(fce, style.font_size) as i64 * k;
        let ascent = fce.ascent as i64 * font_px;
        let (dx0, dy0) = (
            (at.x * scale as f64).round() as i64,
            (at.y * scale as f64).round() as i64,
        );
        let mut set = BTreeSet::new();
        let mut pen = 0i64;
        for g in text.graphemes(true) {
            let glyph = g.chars().next().and_then(|c| fce.glyph(c));
            let Some(glyph) = glyph else {
                // blank: advances the blank advance, paints nothing
                pen += fce.blank_advance as i64 * font_px;
                continue;
            };
            let gy0 = dy0 + ascent - glyph.y as i64 * font_px;
            let gx0 = dx0 + pen + glyph.x as i64 * font_px;
            for r in 0..glyph.height as usize {
                for c in 0..glyph.width as usize {
                    if (glyph.rows[r] >> c) & 1 == 0 {
                        continue;
                    }
                    for sj in 0..font_px {
                        for si in 0..font_px {
                            let i = gx0 + c as i64 * font_px + si;
                            let j = gy0 + r as i64 * font_px + sj;
                            if i >= 0 && j >= 0 && i < w_dev && j < h_dev {
                                set.insert((i as u32, j as u32));
                            }
                        }
                    }
                }
            }
            pen += glyph.advance as i64 * font_px;
        }
        set
    }

    /// The core conformance claim: the compositor paints text exactly as
    /// the published contract predicts — across texts (including blank
    /// graphemes), both faces, font sizes (including each face's rounding
    /// and minimum zoom), integer and fractional origins, and scales 1–4.
    #[test]
    fn painted_text_is_exactly_the_published_rendering() {
        let texts = ["Mentaculus", "conform", "ay yq _", "é x 🄰", "Mi l1 ."];
        let sizes = [8.0, 12.0, 16.0, 24.0, 3.0];
        let headline_sizes = [16.0, 24.0, 32.0, 8.0, 48.0];
        let origins = [(4.0, 4.0), (15.4, 35.5), (2.6, 0.0), (0.0, 0.0)];
        let canvas = Size::new(128.0, 64.0);
        for scale in [1, 2, 3, 4] {
            for (face, sizes) in [("harness", sizes), ("headline", headline_sizes)] {
                for size in sizes {
                    let style = text_style(face, size);
                    for text in texts {
                        for (x, y) in origins {
                            let at = Point::new(x, y);
                            let fb = render_one_text(face, &style, at, text, canvas, scale);
                            assert_eq!(
                                ink(&fb),
                                published_ink(text, face, &style, at, scale, canvas),
                                "text {text:?} at ({x},{y}) {face} size {size} scale {scale}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The published claim view code relies on: painted ink stays inside
    /// the measured rect — `[origin, origin + measure) × [origin, origin +
    /// line_height)`, snapped. Blank graphemes measure; nothing paints
    /// outside what measuring predicts. Harness-face only: Headline's
    /// first export draws some glyphs past its own declared metrics (`$`
    /// above the ascent, `g`/`y` below the descent — the very proportions
    /// being redrawn), so the measured-rect claim is the corrected cut's
    /// to carry; the exact-rendering equality above already pins Headline
    /// ink to its glyph boxes.
    #[test]
    fn text_ink_never_escapes_the_measured_rect() {
        let texts = ["Mentaculus", "conform", "ay yq _", "é x 🄰", "Mi l1 ."];
        let sizes = [8.0, 12.0, 16.0, 24.0, 3.0];
        let canvas = Size::new(128.0, 64.0);
        for scale in [1, 2, 3, 4] {
            for size in sizes {
                let style = text_style("harness", size);
                let m = font::bundled_metrics("harness", size);
                for text in texts {
                    for (x, y) in [(4.0, 4.0), (15.4, 35.5), (2.6, 0.0)] {
                        let at = Point::new(x, y);
                        let fb = render_one_text("harness", &style, at, text, canvas, scale);
                        let dx0 = (at.x * scale as f64).round() as i64;
                        let dy0 = (at.y * scale as f64).round() as i64;
                        let width = (font::measure(text, &m) * scale as f64) as i64;
                        let height = (m.line_height * scale as f64) as i64;
                        for (i, j) in ink(&fb) {
                            assert!(
                                i as i64 >= dx0
                                    && (i as i64) < dx0 + width
                                    && j as i64 >= dy0
                                    && (j as i64) < dy0 + height,
                                "text {text:?} at ({x},{y}) size {size} scale {scale}: ink ({i},{j}) outside the measured rect"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Integer-aligned geometry paints identically at every scale, up to
    /// exact k× expansion: pixel-center sampling makes the scale-k decision
    /// for device pixel (i, j) the same as the scale-1 decision for
    /// (i/k, j/k). The three integer-aligned fixtures are integral by
    /// construction, so this pins every scale from the two that carry
    /// bytes; the snap fixture is excluded (it snaps per scale, and is
    /// pinned directly below).
    #[test]
    fn scale_k_painting_is_the_kx_expansion_of_scale_1() {
        for fixture in fixtures().into_iter().filter(|f| f.integer_aligned) {
            let base = paint(&fixture, 1);
            for k in [2u32, 3, 4] {
                let fb = paint(&fixture, k);
                assert_eq!((fb.width, fb.height), (base.width * k, base.height * k));
                for j in 0..fb.height {
                    for i in 0..fb.width {
                        assert_eq!(
                            fb.pixel(i, j),
                            base.pixel(i / k, j / k),
                            "fixture {} at ({i},{j}) scale {k}",
                            fixture.name
                        );
                    }
                }
            }
        }
    }

    /// The snap fixture is the covariance test's deliberate exception:
    /// its fractional origins snap to the nearest device pixel *at each
    /// scale*, so its 1:1 rendering is not the k=1 reduction of its 2:1
    /// rendering — but each scale's rendering is still exactly the
    /// published rendering for that scale's snap (the snap assertions).
    /// This test pins the marking itself, so the exclusion can't silently
    /// widen.
    #[test]
    fn snap_fixture_is_marked_not_scale_covariant() {
        let names = fixtures()
            .iter()
            .map(|f| (f.name, f.integer_aligned))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                ("metrics-wrap", true),
                ("metrics-scales", true),
                ("metrics-fit", true),
                ("metrics-snap", false),
                ("metrics-proportional", true),
            ]
        );
    }

    /// The wrap fixture's layout is the published rule, asserted on the
    /// wrapped lines and then in pixels: every line measures within the
    /// column, one joins at exactly the boundary, the blank grapheme survives
    /// into a line, and each annotated underline inks exactly its line's
    /// measured extent — hugging, at both byte scales.
    #[test]
    fn wrap_fixture_layout_is_the_published_rule() {
        let m = font::bundled_metrics("harness", 8.0);
        let lines = font::wrap(WRAP_TEXT, &m, WRAP_WIDTH);
        assert!(
            lines.len() >= 6,
            "the fixture paragraph must wrap: {lines:?}"
        );
        for line in &lines {
            assert!(font::measure(line, &m) <= WRAP_WIDTH, "{line:?} overflows");
        }
        // rejoining the lines recovers the text (spaces normalized by the rule)
        let words = |s: &str| {
            s.split(' ')
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(words(&lines.join(" ")), words(WRAP_TEXT));
        // the ≤ boundary exercised exactly, and the blank cell carried
        assert!(lines.iter().any(|l| font::measure(l, &m) == WRAP_WIDTH));
        assert!(lines.iter().any(|l| l.contains('é')));

        // in pixels: each annotated underline's ink is exactly [xa, xa+measure)
        // on its own device row band (Tone over the blank background)
        let xa = 112.0;
        let tone = [75u8, 75, 130, 255];
        for scale in GOLDEN_SCALES {
            let fixture = wrap_fixture();
            let fb = paint(&fixture, scale);
            for (i, line) in lines.iter().take(WRAP_ANNOTATED).enumerate() {
                let y = 8.0 + i as f64 * WRAP_PITCH + m.line_height;
                let w = font::measure(line, &m);
                let (j0, j1) = ((y * scale as f64) as u32, ((y + 1.0) * scale as f64) as u32);
                let mut cols = BTreeSet::new();
                for j in j0..j1 {
                    for ii in 0..fb.width {
                        if fb.pixel(ii, j) == Some(tone) {
                            cols.insert(ii);
                        }
                    }
                }
                let expected: BTreeSet<u32> =
                    ((xa * scale as f64) as u32..((xa + w) * scale as f64) as u32).collect();
                assert_eq!(
                    cols,
                    expected,
                    "underline {i} at scale {scale}: {:?} != {:?}",
                    cols.iter().collect::<Vec<_>>(),
                    expected.iter().collect::<Vec<_>>()
                );
            }
        }
    }

    /// The snap contract, directly: a half-pixel pair lands a device pixel
    /// apart at 1:1 (round-half-away splits 15.4/15.6) and collapses onto
    /// one device column at 2:1 — while the fractional origins stay put in
    /// the scene data.
    #[test]
    fn half_pixel_origins_snap_by_scale() {
        let style = text_style("harness", 8.0);
        let canvas = Size::new(64.0, 32.0);
        let a = Point::new(15.4, 8.0);
        let b = Point::new(15.6, 8.0);
        let at_1x = |at: Point| ink(&render_one_text("harness", &style, at, "ay", canvas, 1));
        let at_2x = |at: Point| ink(&render_one_text("harness", &style, at, "ay", canvas, 2));
        assert_ne!(at_1x(a), at_1x(b), "15.4 and 15.6 differ at 1:1");
        assert_eq!(
            at_1x(a),
            published_ink("ay", "harness", &style, a, 1, canvas)
        );
        assert_eq!(at_2x(a), at_2x(b), "15.4 and 15.6 collapse at 2:1");
        assert_eq!(
            at_2x(a),
            published_ink("ay", "harness", &style, a, 2, canvas)
        );
    }

    /// The byte goldens: each fixture at each suite scale equals its
    /// tracked PNG, exactly. A failure means the renderer or a fixture
    /// moved — review the actual bytes (written to `target/screenshots/`),
    /// then re-bless deliberately.
    #[test]
    fn metric_goldens_match() {
        let report = check_all(false).expect("metric goldens match");
        assert_eq!(report.len(), fixtures().len() * GOLDEN_SCALES.len());
    }
}
