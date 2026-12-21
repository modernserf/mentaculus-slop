//! The programmatic metric-conformance assertions (wave 4, item 7.6).
//!
//! The protocol publishes a text-measurement contract — the metrics
//! resource ([`font::bundled_metrics`], derived from a compiled face via
//! [`font::cell_scale`]), the per-glyph advance ([`font::advance`]), the
//! measurement function ([`font::measure`]), and the wrap rule
//! ([`font::wrap`]) — and view code computes layout from it *before*
//! anything paints: line boxes, stacking, underlines, and column widths
//! are all measured, not observed. Conformance means the pixels agree with
//! that computation.
//!
//! This module is the conformance suite's programmatic half: the claims
//! pinned at *every* scale, restated from the contract independently of
//! the rasterizer's text path. (The byte-golden fixture suite that rode
//! beside it — five `metrics-*` scenes over the retired 8×8 harness cell —
//! went with the cell itself, ADR-0107; the manifest goldens under
//! `docs/screenshots/` exercise the same rasterizer through real views,
//! and `render-demo --bless` blesses that suite alone.) Three claims:
//!
//! 1. **Painted text is exactly the published rendering** — the face's
//!    glyph bits × the integer zoom ([`font::cell_scale`]) × the
//!    nearest-device-pixel snap — asserted across both bundled faces,
//!    font sizes including each face's rounding and minimum zoom, integer
//!    and fractional origins (the fractional pair that lands a device
//!    pixel apart at 1:1 and collapses at 2:1), and scales 1–4.
//! 2. **Ink never escapes the measured rect** — `[origin, origin +
//!    measure) × [origin, origin + line_height)`, snapped. Carried on the
//!    body face (the corrected cut, ADR-0069); Headline's first export
//!    draws some glyphs past its own declared metrics (`$` above the
//!    ascent, `g`/`y` below the descent — the very proportions being
//!    redrawn), so its ink is pinned to the glyph boxes by the
//!    exact-rendering equality instead.
//! 3. **Integer-aligned painting is the exact k× expansion of scale 1**
//!    for k = 2..4 — pixel-center sampling makes the scale-k decision for
//!    device pixel (i, j) the same as the scale-1 decision for (i/k, j/k),
//!    so integral-geometry scenes pin every scale from a single rendering.
//!
//! The machine-side re-expression of measurement remains 8.7's
//! `ui.text.measure`/`ui.text.wrap` dogfood; these assertions are
//! harness-side Rust because a probe that calls the reference functions
//! directly is the tighter one.

#[cfg(test)]
mod tests {
    use super::super::scene::{
        Bitmap, BitmapEncoding, Color, DrawOp, Id, LineStyle, Message, Point, RectStyle, Rgba,
        Section, Size, Style, TextStyle, Theme,
    };
    use super::super::{Compositor, Framebuffer, font};
    use std::collections::BTreeSet;
    use unicode_segmentation::UnicodeSegmentation;

    /// The face-upload id base the probe scenes use: glyph bitmap ids
    /// allocate deterministically above the base (the bridge's
    /// `base + 1 + i`), clear of every style/pattern/image id.
    const FACE_BASE: Id = 900;

    /// The face + glyph-bitmap uploads for a bundled face — bitmaps before
    /// the face, the reconciler's nested-resource order (ADR-0078's paint
    /// half: harness-side scenes upload faces exactly as the reconciler
    /// uploads DB instances).
    fn face_uploads(name: &str, base: Id) -> Vec<Message> {
        let (res, bitmaps) = font::compiled_face_resources(name, base);
        let mut msgs: Vec<Message> = bitmaps
            .into_iter()
            .map(|(id, b)| Message::UploadBitmap(id, b))
            .collect();
        msgs.push(Message::UploadFace(base, res));
        msgs
    }

    fn text_style(_face: &str, font_size: f64) -> TextStyle {
        TextStyle {
            font_face: FACE_BASE,
            font_size,
            font_style: vec![],
            text_color: Color::Foreground,
        }
    }

    /// Assembles a probe scene: theme first (the harness resolves slots at
    /// draw time), then the uploads, then the root section and its draw
    /// ops. The root is the only section, so ops' local coordinates are
    /// canvas coordinates.
    fn scene_log(canvas: Size, uploads: Vec<Message>, ops: Vec<DrawOp>) -> Vec<Message> {
        let mut log = Vec::with_capacity(uploads.len() + 3);
        log.push(Message::SetTheme(Theme::classic()));
        log.extend(uploads);
        log.push(Message::UpsertSection(Section {
            id: 1,
            position: Point::new(0.0, 0.0),
            size: canvas,
            capture: vec![],
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        log.push(Message::Draw { section: 1, ops });
        log
    }

    /// The pixels that differ from the unpainted framebuffer — the drawn
    /// ink (probe scenes render on nothing).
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
        let log = scene_log(
            canvas,
            face_uploads(face, FACE_BASE)
                .into_iter()
                .chain([Message::UploadStyle(10, Style::Text(style.clone()))])
                .collect(),
            vec![DrawOp::Text {
                position: at,
                style: 10,
                text: text.into(),
            }],
        );
        let mut comp = Compositor::new();
        comp.apply_log(&log);
        let warnings = comp.take_warnings();
        assert!(
            warnings.is_empty(),
            "probe scene painted with warnings: {warnings:?}"
        );
        comp.paint(canvas, scale)
    }

    /// Renders a whole probe-scene log at `scale`. Scenes are
    /// warning-free by construction (theme uploaded first); a warning
    /// here is a scene bug.
    fn paint(log: &[Message], canvas: Size, scale: u32) -> Framebuffer {
        let mut comp = Compositor::new();
        comp.apply_log(log);
        let warnings = comp.take_warnings();
        assert!(
            warnings.is_empty(),
            "probe scene painted with warnings: {warnings:?}"
        );
        comp.paint(canvas, scale)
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
    /// graphemes), both bundled faces, font sizes (including each face's
    /// rounding and minimum zoom), integer and fractional origins (the
    /// half-pixel pair lands a device pixel apart at 1:1 and collapses at
    /// 2:1 — snapping is per-scale by contract, and the published target
    /// snaps with the rasterizer), and scales 1–4.
    #[test]
    fn painted_text_is_exactly_the_published_rendering() {
        let texts = ["Mentaculus", "conform", "ay yq _", "é x 🄰", "Mi l1 ."];
        let body_sizes = [12.0, 18.0, 36.0, 6.0]; // native 12: 1×, 1.5→2×, 3×, minimum
        let headline_sizes = [16.0, 24.0, 48.0, 8.0]; // native 16: 1×, 1.5→2×, 3×, minimum
        let origins = [(4.0, 4.0), (15.4, 35.5), (2.6, 0.0), (0.0, 0.0)];
        let canvas = Size::new(128.0, 64.0);
        for scale in [1, 2, 3, 4] {
            for (face, sizes) in [("body", body_sizes), ("headline", headline_sizes)] {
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
    /// outside what measuring predicts. Carried on the body face (see the
    /// module doc for Headline's standing caveat).
    #[test]
    fn text_ink_never_escapes_the_measured_rect() {
        let texts = ["Mentaculus", "conform", "ay yq _", "é x 🄰", "Mi l1 ."];
        let sizes = [12.0, 18.0, 24.0, 6.0];
        let canvas = Size::new(128.0, 64.0);
        for scale in [1, 2, 3, 4] {
            for size in sizes {
                let style = text_style("body", size);
                let m = font::bundled_metrics("body", size);
                for text in texts {
                    for (x, y) in [(4.0, 4.0), (15.4, 35.5), (2.6, 0.0)] {
                        let at = Point::new(x, y);
                        let fb = render_one_text("body", &style, at, text, canvas, scale);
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

    /// A checker bitmap for the primitives scene (provisional raw RGBA8
    /// encoding pending DESIGN.md #26).
    fn checker_bitmap(id: Id) -> Message {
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
        Message::UploadBitmap(
            id,
            Bitmap {
                width: w,
                height: h,
                encoding: BitmapEncoding::Rgba8,
                data: pixels,
            },
        )
    }

    /// The integer-aligned probe scenes for the covariance claim: every
    /// drawn coordinate integral, over both faces and the primitive set —
    /// wrapped text over a measured-width box, an underline, and an image.
    fn covariance_scenes() -> Vec<(&'static str, Vec<Message>, Size)> {
        let mut scenes = Vec::new();
        for face in ["body", "headline"] {
            let (size, native) = if face == "body" {
                (14.0, 12.0)
            } else {
                (16.0, 16.0)
            };
            let m = font::bundled_metrics(face, size);
            let lines = font::wrap("the quick brown fox", &m, 160.0);
            let mut ops = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let y = 8.0 + i as f64 * native;
                let w = font::measure(line, &m);
                ops.push(DrawOp::Rect {
                    position: Point::new(8.0, y),
                    size: Size::new(w, native),
                    style: 20,
                });
                ops.push(DrawOp::Text {
                    position: Point::new(8.0, y),
                    style: 10,
                    text: line.clone(),
                });
                ops.push(DrawOp::Line {
                    from: Point::new(8.0, y + native - 1.0),
                    to: Point::new(8.0 + w - 1.0, y + native - 1.0),
                    style: 21,
                });
            }
            ops.push(DrawOp::Image {
                position: Point::new(176.0, 8.0),
                image: 40,
                scale: 1,
            });
            let canvas = Size::new(192.0, 8.0 + lines.len() as f64 * native + 8.0);
            let log = scene_log(
                canvas,
                face_uploads(face, FACE_BASE)
                    .into_iter()
                    .chain([
                        Message::UploadStyle(10, Style::Text(text_style(face, size))),
                        Message::UploadStyle(
                            20,
                            Style::Rect(RectStyle {
                                fill_color: Some(Color::Tint),
                                ..Default::default()
                            }),
                        ),
                        Message::UploadStyle(
                            21,
                            Style::Line(LineStyle {
                                stroke_color: Some(Color::Tone),
                                stroke_width: Some(1.0),
                                stroke_pattern: None,
                            }),
                        ),
                        checker_bitmap(40),
                    ])
                    .collect(),
                ops,
            );
            scenes.push((face, log, canvas));
        }
        scenes
    }

    /// Integer-aligned geometry paints identically at every scale, up to
    /// exact k× expansion: pixel-center sampling makes the scale-k decision
    /// for device pixel (i, j) the same as the scale-1 decision for
    /// (i/k, j/k). The probe scenes are integral by construction, so this
    /// pins every scale for integer-aligned content.
    #[test]
    fn scale_k_painting_is_the_kx_expansion_of_scale_1() {
        for (name, log, canvas) in covariance_scenes() {
            let base = paint(&log, canvas, 1);
            for k in [2u32, 3, 4] {
                let fb = paint(&log, canvas, k);
                assert_eq!((fb.width, fb.height), (base.width * k, base.height * k));
                for j in 0..fb.height {
                    for i in 0..fb.width {
                        assert_eq!(
                            fb.pixel(i, j),
                            base.pixel(i / k, j / k),
                            "scene {name} at ({i},{j}) scale {k}"
                        );
                    }
                }
            }
        }
    }

    /// The snap contract, directly: a half-pixel pair lands a device pixel
    /// apart at 1:1 (round-half-away splits 15.4/15.6) and collapses onto
    /// one device column at 2:1 — while the fractional origins stay put in
    /// the scene data. (Per-scale snapping: the exact-rendering equality
    /// above pins each scale's rendering against the equally-snapped
    /// published target.)
    #[test]
    fn half_pixel_origins_snap_by_scale() {
        let style = text_style("body", 14.0);
        let canvas = Size::new(64.0, 32.0);
        let a = Point::new(15.4, 8.0);
        let b = Point::new(15.6, 8.0);
        let at_1x = |at: Point| ink(&render_one_text("body", &style, at, "ay", canvas, 1));
        let at_2x = |at: Point| ink(&render_one_text("body", &style, at, "ay", canvas, 2));
        assert_ne!(at_1x(a), at_1x(b), "15.4 and 15.6 differ at 1:1");
        assert_eq!(at_1x(a), published_ink("ay", "body", &style, a, 1, canvas));
        assert_eq!(at_2x(a), at_2x(b), "15.4 and 15.6 collapse at 2:1");
        assert_eq!(at_2x(a), published_ink("ay", "body", &style, a, 2, canvas));
    }
}
