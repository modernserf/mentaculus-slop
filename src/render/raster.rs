//! The harness's software rasterizer: the reference compositor's painting
//! rules over ADR-0010 scenes.
//!
//! Every rule here is a *provisional* harness contract — pinned in code and
//! tests now so the real browser has something deterministic to conform to
//! (and so the metric-conformance suite has a probe target). The rules:
//!
//! - **Pixel-center sampling.** A device pixel is painted iff its center,
//!   at logical point `((i + 0.5)/scale, (j + 0.5)/scale)`, lies inside the
//!   shape's logical region. Half-open intervals (`[x0, x1)`) throughout, so
//!   abutting shapes never double-paint a seam. No antialiasing — the
//!   aesthetic is chunky logical pixels (`point`'s gloss).
//! - **Quantized corners.** Rounded-rect corners stair-step on the *logical*
//!   pixel grid: the ellipse is sampled at the center of the enclosing
//!   logical cell (lattice anchored at the shape's own corner apex), so the
//!   staircase is a property of the shape, not of the device scale — the
//!   same corner profile at 1:1 and 4:1, each step exactly k× device
//!   pixels. (The retrofantastical corner as a chunky glyph; the analytic
//!   curve refines with zoom and reads anti-aliased-adjacent, against the
//!   aesthetic.)
//! - **Line stroke = swept pen (outset).** The stroke of width `w` is the
//!   union of `w × w` squares whose top-left corners travel from `from` to
//!   `to` — the classic pen that hangs below-and-right of its point, and the
//!   only reading that makes the glossary's worked example exact: a line
//!   from (0,0) to (10,0) with a 3px stroke fills the rectangle (0,0) to
//!   (12,2) with *inclusive* last-pixel corners, i.e. 13×3 device pixels
//!   `[0,13) × [0,3)` at 1:1.
//! - **Rect stroke = inset, border-box.** The band between the stated rect
//!   and the rect inset by the stroke width; the stated corners bound the
//!   drawn pixels (glossary `ui.rect`). Corner rounding follows the stroke
//!   (inner radii shrink by the stroke width).
//! - **Patterns** sample the 1-bit mask at the drawing operation's own
//!   *section-local* logical pixel coordinates, tiling in both directions —
//!   patterns stay anchored to the section grid, not the shape. (Provisional
//!   anchor choice; revisit if shapes-with-patterns must move in lockstep.)
//! - **Text and images** snap their cell/row origins to the nearest device
//!   pixel; each glyph is its face's bitmap placed by left bearing and
//!   baseline offset at integer zoom ([`super::font`], ADR-0056), each
//!   image pixel one logical pixel.
//! - **Colors** resolve theme slots at draw time (ADR-0002) and composite
//!   source-over with round-to-nearest 8-bit arithmetic.

use super::scene::{
    Bitmap, BitmapEncoding, Color, DrawOp, Id, Pattern, Point, Rgba, Size, Style, TextStyle, Theme,
};
use super::{Resources, font};
use unicode_segmentation::UnicodeSegmentation;

/// An RGBA8 framebuffer: device pixels, row-major, top-left first.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Framebuffer {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, RGBA order.
    pub data: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u32, height: u32) -> Self {
        Framebuffer {
            width,
            height,
            data: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    /// Zeroes the half-open device-pixel rectangle, clamped to the
    /// framebuffer — the incremental paint's clear step (ADR-0097): the
    /// region then repaints from the scene walk, matching a fresh
    /// framebuffer's zero fill exactly.
    pub fn clear_rect(&mut self, x0: u32, y0: u32, x1: u32, y1: u32) {
        let x0 = x0.min(self.width);
        let x1 = x1.min(self.width).max(x0);
        let y0 = y0.min(self.height);
        let y1 = y1.min(self.height).max(y0);
        let row = (x1 - x0) as usize * 4;
        for j in y0..y1 {
            let start = (j as usize * self.width as usize + x0 as usize) * 4;
            self.data[start..start + row].fill(0);
        }
    }

    /// The RGBA8 value at device pixel `(i, j)`, or `None` out of bounds.
    pub fn pixel(&self, i: u32, j: u32) -> Option<[u8; 4]> {
        if i >= self.width || j >= self.height {
            return None;
        }
        let o = ((j as usize) * (self.width as usize) + i as usize) * 4;
        Some([
            self.data[o],
            self.data[o + 1],
            self.data[o + 2],
            self.data[o + 3],
        ])
    }

    fn set(&mut self, i: u32, j: u32, px: [u8; 4]) {
        let o = ((j as usize) * (self.width as usize) + i as usize) * 4;
        self.data[o..o + 4].copy_from_slice(&px);
    }

    /// Encodes the framebuffer as an RGB PNG (8-bit rows, deflate-packed by
    /// the `png` crate, alpha flattened over `background`) — the screenshot
    /// format everywhere (the tracked goldens, the demo subcommands'
    /// output): the same flattened pixels the BMP carried at a fraction of
    /// the bytes, eyeballable without extra tools. Deterministic bytes for
    /// a given framebuffer — the goldens' bit-diff discipline stays exact.
    pub fn to_png(&self, background: Rgba) -> Vec<u8> {
        let mut rgb = Vec::with_capacity(self.width as usize * self.height as usize * 3);
        for j in 0..self.height {
            for i in 0..self.width {
                let [r, g, b, a] = self.pixel(i, j).unwrap();
                let a = a as f64 / 255.0;
                rgb.push((r as f64 * a + background.r as f64 * (1.0 - a)).round() as u8);
                rgb.push((g as f64 * a + background.g as f64 * (1.0 - a)).round() as u8);
                rgb.push((b as f64 * a + background.b as f64 * (1.0 - a)).round() as u8);
            }
        }
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .expect("PNG header encode cannot fail over an in-memory sink");
            writer
                .write_image_data(&rgb)
                .expect("PNG data encode cannot fail over an in-memory sink");
        }
        out
    }
}

/// A half-open logical rectangle in canvas-plane coordinates.
#[derive(Clone, Copy, Debug)]
pub struct PlaneRect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl PlaneRect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

/// One parameter bound (`t ≥ v` / `t > v` / `t ≤ v` / `t < v`), used to test
/// swept-pen membership exactly: the pen covers a pixel iff the constraints
/// from both components, plus `t ∈ [0, 1]`, leave a feasible t.
#[derive(Clone, Copy, Debug)]
enum Bound {
    Lower(f64, bool),
    Upper(f64, bool),
}

/// Whether some `t` satisfies every bound. Decided on the tightest lower and
/// upper bounds, with openness taken conservatively (a bound is closed only
/// if *every* constraint achieving it is closed — `t ≥ 1` and `t > 1` is
/// `t > 1`).
fn feasible(bounds: &[Bound]) -> bool {
    let mut lo = f64::NEG_INFINITY;
    let mut lo_closed = true;
    let mut hi = f64::INFINITY;
    let mut hi_closed = true;
    for b in bounds {
        match *b {
            Bound::Lower(v, closed) => {
                if v > lo || (v == lo && !closed) {
                    lo = v;
                    lo_closed = closed;
                } else if v == lo {
                    lo_closed &= closed;
                }
            }
            Bound::Upper(v, closed) => {
                if v < hi || (v == hi && !closed) {
                    hi = v;
                    hi_closed = closed;
                } else if v == hi {
                    hi_closed &= closed;
                }
            }
        }
    }
    if lo == hi {
        lo_closed && hi_closed
    } else {
        lo < hi
    }
}

/// The per-op paint surface: one framebuffer, one accumulated transform, one
/// clip. The compositor drives it; the methods below are the rasterization
/// contracts.
pub struct Painter<'a> {
    pub fb: &'a mut Framebuffer,
    /// Device pixels per logical pixel.
    pub scale: u32,
    /// Logical translation from op-local coordinates to canvas-plane
    /// coordinates (the chain of section positions).
    pub origin: Point,
    /// Clip in canvas-plane coordinates (the chain of section bounds).
    pub clip: PlaneRect,
    pub theme: Option<Theme>,
    /// The palette cycle rotation for this section's own draw ops (ADR-0234):
    /// `(origin, run, phase)`. `None` is the identity slot mapping; `run` is
    /// clamped to `THEME_SLOTS` when a theme2 bitmap resolves its cells.
    pub cycle: Option<(i64, i64, i64)>,
    pub warnings: &'a mut Vec<String>,
}

impl<'a> Painter<'a> {
    /// Resolves a `color` value against the current theme at draw time
    /// (ADR-0002). `what` names the op part in the warning, if resolution
    /// fails.
    fn resolve(&mut self, color: Color, what: &str) -> Option<Rgba> {
        match color {
            Color::Transparent => None,
            Color::Rgba(c) => Some(c),
            slot => match self.theme.as_ref() {
                Some(theme) => theme.slot(slot),
                None => {
                    self.warnings.push(format!(
                        "no current theme: cannot resolve {what} slot color; skipped"
                    ));
                    None
                }
            },
        }
    }

    fn plane(&self, local: Point) -> Point {
        Point::new(local.x + self.origin.x, local.y + self.origin.y)
    }

    /// Iterates device pixels whose plane-center passes `test` and the clip,
    /// over the shape's device bounding box.
    fn each_center(
        &mut self,
        bbox: PlaneRect,
        mut test: impl FnMut(f64, f64) -> bool,
        mut paint: impl FnMut(&mut Self, f64, f64, u32, u32),
    ) {
        let k = self.scale as f64;
        let max_w = self.fb.width as f64;
        let max_h = self.fb.height as f64;
        // device i is in range iff x0·k - 0.5 ≤ i < x1·k - 0.5 (centers)
        let di0 = f64::max((bbox.x0 * k - 0.5).ceil(), 0.0).min(max_w) as u32;
        let di1 = f64::max((bbox.x1 * k - 0.5).ceil(), 0.0).min(max_w) as u32;
        let dj0 = f64::max((bbox.y0 * k - 0.5).ceil(), 0.0).min(max_h) as u32;
        let dj1 = f64::max((bbox.y1 * k - 0.5).ceil(), 0.0).min(max_h) as u32;
        let clip = self.clip;
        for j in dj0..dj1 {
            for i in di0..di1 {
                let cx = (i as f64 + 0.5) / k;
                let cy = (j as f64 + 0.5) / k;
                if clip.contains(cx, cy) && test(cx, cy) {
                    paint(self, cx, cy, i, j);
                }
            }
        }
    }

    fn put(&mut self, i: u32, j: u32, rgba: Rgba, pattern: Option<&Pattern>, lx: f64, ly: f64) {
        if let Some(p) = pattern {
            if !p.bit(lx.floor() as i64, ly.floor() as i64) {
                return;
            }
        }
        let dst = self.fb.pixel(i, j).unwrap();
        self.fb.set(i, j, source_over(dst, rgba));
    }

    /// Fill a local-space rect (optional corner rounding) — `ui.rect` fill.
    /// A `color.transparent()` fill draws nothing (glossary
    /// `ui.style.fill_color`'s meaning).
    pub fn fill_rect(
        &mut self,
        position: Point,
        size: Size,
        color: Color,
        pattern: Option<&Pattern>,
        radius: Option<(f64, f64)>,
    ) {
        let Some(rgba) = self.resolve(color, "rect fill") else {
            return;
        };
        if size.w <= 0.0 || size.h <= 0.0 {
            return;
        }
        let p0 = self.plane(position);
        let rect = PlaneRect {
            x0: p0.x,
            y0: p0.y,
            x1: p0.x + size.w,
            y1: p0.y + size.h,
        };
        let rad = sanitize_radius(radius, size);
        self.each_center(
            rect,
            |cx, cy| inside_rounded(cx, cy, &rect, rad),
            |slf, cx, cy, i, j| {
                slf.put(i, j, rgba, pattern, cx - slf.origin.x, cy - slf.origin.y);
            },
        );
    }

    /// Stroke a local-space rect *inset* (border-box): the band between the
    /// stated rect and the rect inset by the stroke width (glossary
    /// `ui.rect`).
    pub fn stroke_rect(
        &mut self,
        position: Point,
        size: Size,
        width: f64,
        color: Color,
        pattern: Option<&Pattern>,
        radius: Option<(f64, f64)>,
    ) {
        let Some(rgba) = self.resolve(color, "rect stroke") else {
            return;
        };
        let w = width.max(0.0);
        if size.w <= 0.0 || size.h <= 0.0 {
            return;
        }
        let p0 = self.plane(position);
        let outer = PlaneRect {
            x0: p0.x,
            y0: p0.y,
            x1: p0.x + size.w,
            y1: p0.y + size.h,
        };
        let rad = sanitize_radius(radius, size);
        let inner = PlaneRect {
            x0: outer.x0 + w,
            y0: outer.y0 + w,
            x1: outer.x1 - w,
            y1: outer.y1 - w,
        };
        let inner_rad = rad
            .map(|(rx, ry)| (rx - w, ry - w))
            .filter(|(rx, ry)| *rx > 0.0 && *ry > 0.0);
        self.each_center(
            outer,
            |cx, cy| {
                inside_rounded(cx, cy, &outer, rad)
                    && !(inner.x0 < inner.x1
                        && inner.y0 < inner.y1
                        && inside_rounded(cx, cy, &inner, inner_rad))
            },
            |slf, cx, cy, i, j| {
                slf.put(i, j, rgba, pattern, cx - slf.origin.x, cy - slf.origin.y);
            },
        );
    }

    /// Stroke a local-space line *outset*: the swept pen (module docs).
    pub fn stroke_line(
        &mut self,
        from: Point,
        to: Point,
        width: f64,
        color: Color,
        pattern: Option<&Pattern>,
    ) {
        let Some(rgba) = self.resolve(color, "line stroke") else {
            return;
        };
        let w = width.max(0.0);
        let a = self.plane(from);
        let b = self.plane(to);
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        // the pen hangs below-right, so the segment's box extends by w on the
        // right/bottom and nothing on the left/top
        let bbox = PlaneRect {
            x0: a.x.min(b.x),
            y0: a.y.min(b.y),
            x1: a.x.max(b.x) + w,
            y1: a.y.max(b.y) + w,
        };
        self.each_center(
            bbox,
            |cx, cy| {
                let mut bounds = vec![Bound::Lower(0.0, true), Bound::Upper(1.0, true)];
                for (u, d) in [(cx - a.x, dx), (cy - a.y, dy)] {
                    if d == 0.0 {
                        // no t freedom: the fixed coordinate must be under
                        // the pen ([0, w))
                        if !(0.0 <= u && u < w) {
                            return false;
                        }
                    } else {
                        // 0 ≤ u - t·d  and  u - t·d < w
                        if d > 0.0 {
                            bounds.push(Bound::Upper(u / d, true));
                            bounds.push(Bound::Lower((u - w) / d, false));
                        } else {
                            bounds.push(Bound::Lower(u / d, true));
                            bounds.push(Bound::Upper((u - w) / d, false));
                        }
                    }
                }
                feasible(&bounds)
            },
            |slf, cx, cy, i, j| {
                slf.put(i, j, rgba, pattern, cx - slf.origin.x, cy - slf.origin.y);
            },
        );
    }

    /// Blit one line of text (glossary `ui.text`): grapheme clusters at
    /// their face's per-glyph advances, glyph ink placed by left bearing
    /// and baseline offset (ADR-0056), the line-box origin snapped to the
    /// nearest device pixel. The face and glyph inks resolve from the
    /// uploaded resources (ADR-0078's paint half — the same resource path
    /// the browser rides, so harness and client paint cannot drift).
    /// Graphemes without a glyph paint no ink and advance the face's blank
    /// advance; combining sequences use their base char's glyph.
    pub fn blit_text(&mut self, position: Point, style: &TextStyle, text: &str, res: &Resources) {
        let Some(rgba) = self.resolve(style.text_color, "text") else {
            return;
        };
        let Some(face) = res.face(style.font_face) else {
            self.warn(format!(
                "ui.text: face {} is not uploaded (ADR-0078: the style names a face resource)",
                style.font_face
            ));
            return;
        };
        // font pixels are `zoom` logical px each, and one logical pixel is
        // `scale` device px
        let zoom = font::scale_of_native(face.native_size(), style.font_size) as usize;
        let k = self.scale as usize;
        let font_px = zoom * k; // device px per font bitmap pixel
        let ascent = face.ascent as i64 * font_px as i64;
        let p = self.plane(position);
        let dx0 = (p.x * self.scale as f64).round() as i64;
        let dy0 = (p.y * self.scale as f64).round() as i64;
        let clip = self.clip;
        let (w, h) = (self.fb.width as i64, self.fb.height as i64);
        let mut pen = 0i64;
        for g in text.graphemes(true) {
            let glyph = g.chars().next().and_then(|c| face.glyph(c));
            if let Some(glyph) = glyph {
                let Some(bitmap) = res.bitmap(glyph.bitmap) else {
                    self.warn(format!(
                        "ui.text: face {} glyph {}'s ink {} is not uploaded",
                        style.font_face, glyph.codepoint, glyph.bitmap
                    ));
                    pen += glyph.advance as i64 * font_px as i64;
                    continue;
                };
                if bitmap.encoding != BitmapEncoding::Mono1 {
                    self.warn(format!(
                        "ui.text: face {} glyph {}'s ink is not mono1",
                        style.font_face, glyph.codepoint
                    ));
                    pen += glyph.advance as i64 * font_px as i64;
                    continue;
                }
                // the bitmap's top-left: baseline row minus the glyph's
                // baseline offset, pen plus its left bearing
                let gy0 = dy0 + ascent - glyph.offset.1 as i64 * font_px as i64;
                let gx0 = dx0 + pen + glyph.offset.0 as i64 * font_px as i64;
                let stride = (bitmap.width as usize + 7) / 8;
                for r in 0..bitmap.height as usize {
                    for c in 0..bitmap.width as usize {
                        let byte = bitmap.data[r * stride + c / 8];
                        if (byte >> (7 - c % 8)) & 1 == 0 {
                            continue;
                        }
                        for sj in 0..font_px {
                            for si in 0..font_px {
                                let i = gx0 + (c * font_px + si) as i64;
                                let j = gy0 + (r * font_px + sj) as i64;
                                if i < 0 || j < 0 || i >= w || j >= h {
                                    continue;
                                }
                                let (iu, ju) = (i as u32, j as u32);
                                let cx = (iu as f64 + 0.5) / self.scale as f64;
                                let cy = (ju as f64 + 0.5) / self.scale as f64;
                                if clip.contains(cx, cy) {
                                    self.fb.set(
                                        iu,
                                        ju,
                                        source_over(self.fb.pixel(iu, ju).unwrap(), rgba),
                                    );
                                }
                            }
                        }
                    }
                }
                pen += glyph.advance as i64 * font_px as i64;
            } else {
                pen += face.blank_advance as i64 * font_px as i64;
            }
        }
    }

    /// Paints a bitmap at `position`'s top-left corner, integer-zoomed: each
    /// bitmap pixel covers `scale` logical pixels (the element's
    /// `ui.image.scale`, default 1 — the k×-expansion property, ADR-0075
    /// decision 6: a scaled bitmap is the exact k× replication on the
    /// logical grid), origin snapped to the nearest device pixel. mono1
    /// resolves its two colors against the current theme at draw time (0 →
    /// background, 1 → foreground; without a theme the slot-color rule —
    /// warn and skip) and paints opaque, paper first; its out-of-range bit
    /// reads draw paper (ADR-0075 decision 2's render tolerance — a
    /// malformed store degrades, never blanks). theme2 resolves all four
    /// theme slots at draw time (cell 0–3 → background/tint/tone/foreground),
    /// paints fully opaque, overwrites like mono1, and a missing-byte read
    /// maps to cell 0 → background (ADR-0226). rgba8 composites source-over
    /// with rounded 8-bit arithmetic; out-of-range pixels skip.
    pub fn paint_bitmap(&mut self, position: Point, scale: u32, bitmap: &Bitmap) {
        let zoom = self.scale as usize * scale.max(1) as usize;
        let p = self.plane(position);
        let dx0 = (p.x * self.scale as f64).round() as i64;
        let dy0 = (p.y * self.scale as f64).round() as i64;
        let clip = self.clip;
        let (w, h) = (self.fb.width as i64, self.fb.height as i64);
        let (bw, bh) = (bitmap.width as usize, bitmap.height as usize);
        // Resolve the theme-dependent palettes once, before the pixel walk:
        // an unresolved slot takes the slot-color rule (warn and skip the
        // bitmap).
        let mono_palette = match bitmap.encoding {
            BitmapEncoding::Mono1 => match (
                self.resolve(Color::Background, "bitmap paper"),
                self.resolve(Color::Foreground, "bitmap ink"),
            ) {
                (Some(paper), Some(ink)) => Some((paper, ink)),
                _ => return, // resolution warned; skip the bitmap
            },
            _ => None,
        };
        let theme_palette = match bitmap.encoding {
            BitmapEncoding::Theme2 => {
                let slots = [
                    self.resolve(Color::Background, "bitmap background"),
                    self.resolve(Color::Tint, "bitmap tint"),
                    self.resolve(Color::Tone, "bitmap tone"),
                    self.resolve(Color::Foreground, "bitmap foreground"),
                ];
                match slots {
                    [Some(bg), Some(ti), Some(to), Some(fg)] => Some([bg, ti, to, fg]),
                    _ => return, // resolution warned; skip the bitmap
                }
            }
            _ => None,
        };
        let stride =
            (bw * match bitmap.encoding {
                BitmapEncoding::Mono1 => 1,
                BitmapEncoding::Theme2 => 2,
                BitmapEncoding::Rgba8 => 32,
            } + 7)
                / 8;
        for iy in 0..bh {
            for ix in 0..bw {
                let color = match bitmap.encoding {
                    BitmapEncoding::Mono1 => {
                        let bi = iy * stride + ix / 8;
                        let bit = match bitmap.data.get(bi) {
                            Some(byte) => (byte >> (7 - ix % 8)) & 1,
                            None => 0, // out-of-range reads draw paper
                        };
                        let (paper, ink) = mono_palette.expect("resolved above");
                        if bit == 1 { ink } else { paper }
                    }
                    BitmapEncoding::Theme2 => {
                        let bi = iy * stride + ix / 4;
                        let cell = match bitmap.data.get(bi) {
                            Some(byte) => (byte >> (6 - 2 * (ix % 4))) & 0b11,
                            None => 0, // missing-byte reads draw the bg slot
                        };
                        let slots = theme_palette.expect("resolved above");
                        let slot = match self.cycle {
                            Some((origin, run, phase)) => {
                                let run = run.clamp(1, super::THEME_SLOTS) as usize;
                                (origin + cell as i64 + phase).rem_euclid(run as i64) as usize
                            }
                            None => cell as usize,
                        };
                        slots[slot.min(slots.len() - 1)]
                    }
                    BitmapEncoding::Rgba8 => {
                        let o = (iy * bw + ix) * 4;
                        match bitmap.data.get(o..o + 4) {
                            Some(px) => Rgba::new(px[0], px[1], px[2], px[3] as f64 / 255.0),
                            None => continue, // out-of-range pixels skip
                        }
                    }
                };
                for sj in 0..zoom {
                    for si in 0..zoom {
                        let i = dx0 + ix as i64 * zoom as i64 + si as i64;
                        let j = dy0 + iy as i64 * zoom as i64 + sj as i64;
                        if i < 0 || j < 0 || i >= w || j >= h {
                            continue;
                        }
                        let (iu, ju) = (i as u32, j as u32);
                        let cx = (iu as f64 + 0.5) / self.scale as f64;
                        let cy = (ju as f64 + 0.5) / self.scale as f64;
                        if clip.contains(cx, cy) {
                            if matches!(
                                bitmap.encoding,
                                BitmapEncoding::Mono1 | BitmapEncoding::Theme2
                            ) {
                                // opaque: overwrite (theme slots are opaque)
                                self.fb.set(
                                    iu,
                                    ju,
                                    [color.r, color.g, color.b, (color.a * 255.0).round() as u8],
                                );
                            } else {
                                self.fb.set(
                                    iu,
                                    ju,
                                    source_over(self.fb.pixel(iu, ju).unwrap(), color),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// Draws one render operation, resolving style/pattern/image resources
    /// from `res`; missing references skip their part with a warning.
    pub fn draw(&mut self, op: &DrawOp, res: &Resources) {
        match op {
            DrawOp::Text {
                position,
                style,
                text,
            } => match res.style(*style) {
                Some(Style::Text(ts)) => self.blit_text(*position, ts, text, res),
                other => self.warn_style("ui.text", *style, other, "ui.text.style"),
            },
            DrawOp::Line { from, to, style } => match res.style(*style) {
                Some(Style::Line(ls)) => {
                    if let Some(color) = ls.stroke_color {
                        let pattern = ls.stroke_pattern.and_then(|id| res.pattern(id));
                        self.stroke_line(
                            *from,
                            *to,
                            ls.stroke_width.unwrap_or(1.0),
                            color,
                            pattern.as_ref(),
                        );
                    }
                }
                other => self.warn_style("ui.line", *style, other, "ui.line.style"),
            },
            DrawOp::Rect {
                position,
                size,
                style,
            } => match res.style(*style) {
                Some(Style::Rect(rs)) => {
                    if let Some(color) = rs.fill_color {
                        let pattern = rs.fill_pattern.and_then(|id| res.pattern(id));
                        self.fill_rect(*position, *size, color, pattern.as_ref(), rs.corner_radius);
                    }
                    if let Some(color) = rs.stroke_color {
                        let pattern = rs.stroke_pattern.and_then(|id| res.pattern(id));
                        self.stroke_rect(
                            *position,
                            *size,
                            rs.stroke_width.unwrap_or(1.0),
                            color,
                            pattern.as_ref(),
                            rs.corner_radius,
                        );
                    }
                }
                other => self.warn_style("ui.rect", *style, other, "ui.rect.style"),
            },
            DrawOp::Image {
                position,
                image,
                scale,
            } => match res.bitmap(*image) {
                Some(bm) => self.paint_bitmap(*position, *scale, &bm),
                None => self.warnings.push(format!(
                    "draw ui.image references missing bitmap {image}; skipped"
                )),
            },
            // Child references are compositor walk markers (ADR-0310); the
            // painter never receives one as a rasterizable op.
            DrawOp::Child { .. } => {}
        }
    }

    fn warn_style(&mut self, what: &str, id: Id, other: Option<&Style>, wanted: &str) {
        let note = match other {
            None => format!("draw {what} references missing style {id}; skipped"),
            Some(_) => format!("draw {what} references style {id} that is not a {wanted}; skipped"),
        };
        self.warnings.push(note);
    }

    fn warn(&mut self, note: String) {
        self.warnings.push(note);
    }
}

/// Source-over compositing of `src` onto `dst` (both straight alpha), with
/// round-to-nearest 8-bit arithmetic — deterministic on all platforms.
pub fn source_over(dst: [u8; 4], src: Rgba) -> [u8; 4] {
    let sa = src.a;
    let da = dst[3] as f64 / 255.0;
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return [0, 0, 0, 0];
    }
    let mix = |sc: u8, dc: u8| ((sc as f64 * sa + dc as f64 * da * (1.0 - sa)) / oa).round();
    let a = (oa * 255.0).round().min(255.0);
    [
        mix(src.r, dst[0]) as u8,
        mix(src.g, dst[1]) as u8,
        mix(src.b, dst[2]) as u8,
        a as u8,
    ]
}

/// Clamp corner radii to the rect (an over-large radius degenerates to the
/// rect's half-size), dropping non-positive radii.
fn sanitize_radius(radius: Option<(f64, f64)>, size: Size) -> Option<(f64, f64)> {
    let (rx, ry) = radius?;
    if rx <= 0.0 || ry <= 0.0 {
        return None;
    }
    Some((rx.min(size.w / 2.0), ry.min(size.h / 2.0)))
}

/// Rounded-rect membership for a logical point: core box, else the
/// *quantized* elliptical corner test — the ellipse (`dx² + dy² ≤ 1` in
/// normalized corner coordinates) sampled at the center of the sample's
/// enclosing logical cell, the cell lattice anchored at the shape's own
/// corner apex. The staircase therefore depends only on the shape's corner
/// region, never on the device scale: an integer-aligned shape paints the
/// same corner profile at every zoom (scale k is the exact k× expansion of
/// scale 1 — the golden suite's covariance contract), and a fractional
/// origin drags its whole lattice with it rather than re-sampling the curve
/// finer. Edges and the core box stay continuous; only the corner
/// quadrants quantize.
fn inside_rounded(x: f64, y: f64, r: &PlaneRect, radius: Option<(f64, f64)>) -> bool {
    if !r.contains(x, y) {
        return false;
    }
    let Some((rx, ry)) = radius.filter(|(rx, ry)| *rx > 0.0 && *ry > 0.0) else {
        return true;
    };
    let core_x0 = r.x0 + rx;
    let core_y0 = r.y0 + ry;
    let core_x1 = r.x1 - rx;
    let core_y1 = r.y1 - ry;
    if (x >= core_x0 && x < core_x1) || (y >= core_y0 && y < core_y1) {
        return true;
    }
    // One corner quadrant (the bands don't overlap — `sanitize_radius`
    // clamps to half-size): snap the sample to its logical cell's center,
    // measured inward from the apex edges, then the usual ellipse test.
    let left = x < core_x0;
    let top = y < core_y0;
    let (ax, ay) = (
        if left { r.x0 } else { r.x1 },
        if top { r.y0 } else { r.y1 },
    );
    let sx = if left {
        ax + (x - ax).floor() + 0.5
    } else {
        ax - (ax - x).floor() - 0.5
    };
    let sy = if top {
        ay + (y - ay).floor() + 0.5
    } else {
        ay - (ay - y).floor() - 0.5
    };
    let qx = if left { core_x0 } else { core_x1 };
    let qy = if top { core_y0 } else { core_y1 };
    let dx = (sx - qx) / rx;
    let dy = (sy - qy) / ry;
    dx * dx + dy * dy <= 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: [u8; 4]) -> Framebuffer {
        let mut fb = Framebuffer::new(w, h);
        for j in 0..h {
            for i in 0..w {
                fb.set(i, j, c);
            }
        }
        fb
    }

    fn painter<'a>(
        fb: &'a mut Framebuffer,
        scale: u32,
        warnings: &'a mut Vec<String>,
    ) -> Painter<'a> {
        Painter {
            fb,
            scale,
            origin: Point::default(),
            clip: PlaneRect {
                x0: 0.0,
                y0: 0.0,
                x1: f64::INFINITY,
                y1: f64::INFINITY,
            },
            theme: Some(Theme::classic()),
            cycle: None,
            warnings,
        }
    }

    fn mask(fb: &Framebuffer, rgba: Rgba) -> Vec<(u32, u32)> {
        let want = source_over([0, 0, 0, 0], rgba);
        let mut hits = Vec::new();
        for j in 0..fb.height {
            for i in 0..fb.width {
                if fb.pixel(i, j) == Some(want) {
                    hits.push((i, j));
                }
            }
        }
        hits
    }

    const BLACK: Rgba = Rgba {
        r: 0,
        g: 0,
        b: 0,
        a: 1.0,
    };

    #[test]
    fn line_outset_matches_the_worked_example() {
        // Glossary `ui.line`: (0,0)→(10,0) with a 3px stroke fills (0,0) to
        // (12,2) — inclusive corners, i.e. device rect [0,13) × [0,3) at 1:1.
        let mut fb = Framebuffer::new(16, 5);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).stroke_line(
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            3.0,
            Color::Rgba(BLACK),
            None,
        );
        assert!(warns.is_empty());
        let hits = mask(&fb, BLACK);
        assert_eq!(hits.len(), 13 * 3);
        for j in 0..3u32 {
            for i in 0..13u32 {
                assert!(hits.contains(&(i, j)), "missing ({i},{j})");
            }
        }
        assert!(!hits.contains(&(13, 0)));
        assert!(!hits.contains(&(0, 3)));
    }

    #[test]
    fn line_sweep_is_direction_symmetric_and_works_vertically() {
        // The swept-pen region doesn't depend on travel direction.
        let mut fb = Framebuffer::new(16, 5);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).stroke_line(
            Point::new(10.0, 0.0),
            Point::new(0.0, 0.0),
            3.0,
            Color::Rgba(BLACK),
            None,
        );
        assert_eq!(mask(&fb, BLACK).len(), 13 * 3);

        // Vertical: (0,0)→(0,10), w=2 → cols [0,2), rows [0,12).
        let mut fb = Framebuffer::new(4, 14);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).stroke_line(
            Point::new(0.0, 0.0),
            Point::new(0.0, 10.0),
            2.0,
            Color::Rgba(BLACK),
            None,
        );
        let hits = mask(&fb, BLACK);
        assert_eq!(hits.len(), 2 * 12);
        assert!(hits.contains(&(0, 0)) && hits.contains(&(1, 11)));
        assert!(!hits.contains(&(2, 0)));
        assert!(!hits.contains(&(0, 12)));
    }

    #[test]
    fn diagonal_pen_stamps_the_segment_square() {
        // w=1 diagonal (0,0)→(4,4): exactly the diagonal pixels, endpoints
        // included (the pen at t=1 stamps [4,5)²).
        let mut fb = Framebuffer::new(6, 6);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).stroke_line(
            Point::new(0.0, 0.0),
            Point::new(4.0, 4.0),
            1.0,
            Color::Rgba(BLACK),
            None,
        );
        let hits = mask(&fb, BLACK);
        assert_eq!(hits, vec![(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);
    }

    #[test]
    fn one_px_line_is_the_classic_pixel_line() {
        let mut fb = Framebuffer::new(8, 8);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).stroke_line(
            Point::new(1.0, 2.0),
            Point::new(5.0, 2.0),
            1.0,
            Color::Rgba(BLACK),
            None,
        );
        assert_eq!(
            mask(&fb, BLACK),
            vec![(1, 2), (2, 2), (3, 2), (4, 2), (5, 2)]
        );
    }

    #[test]
    fn rect_stroke_is_inset_border_box() {
        // Rect (0,0) 8×6, 2px stroke: outer [0,8)×[0,6), inner [2,6)×[2,4).
        let mut fb = Framebuffer::new(10, 8);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).stroke_rect(
            Point::new(0.0, 0.0),
            Size::new(8.0, 6.0),
            2.0,
            Color::Rgba(BLACK),
            None,
            None,
        );
        let hits = mask(&fb, BLACK);
        assert_eq!(hits.len(), (8 * 6 - 4 * 2) as usize);
        // the stated corners bound the drawn pixels
        assert!(hits.contains(&(0, 0)) && hits.contains(&(7, 5)));
        // the interior is untouched
        for j in 2..4u32 {
            for i in 2..6u32 {
                assert!(!hits.contains(&(i, j)));
            }
        }
    }

    #[test]
    fn rect_fill_and_corner_rounding() {
        // 8×8 with radius (4,4): corner pixels vanish, center stays.
        let mut fb = Framebuffer::new(8, 8);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).fill_rect(
            Point::new(0.0, 0.0),
            Size::new(8.0, 8.0),
            Color::Rgba(BLACK),
            None,
            Some((4.0, 4.0)),
        );
        let hits = mask(&fb, BLACK);
        assert!(hits.contains(&(4, 4)));
        assert!(!hits.contains(&(0, 0)), "sharp corner must be rounded away");
        assert!(!hits.contains(&(7, 0)));
        // the ellipse profile leaves mid-edge pixels in
        assert!(hits.contains(&(0, 3)) || hits.contains(&(0, 4)));
    }

    #[test]
    fn rounded_corner_profile_pins_the_staircase() {
        // The quantized ellipse is a per-row inset profile on the logical
        // grid. Radius (4,4) on an 8×8 rect samples to insets [2,1,0,0] per
        // corner quadrant — cell-center sampling, not curve rounding.
        let mut fb = Framebuffer::new(8, 8);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).fill_rect(
            Point::new(0.0, 0.0),
            Size::new(8.0, 8.0),
            Color::Rgba(BLACK),
            None,
            Some((4.0, 4.0)),
        );
        let hits = mask(&fb, BLACK);
        let row = |j: u32, x0: u32, x1: u32| {
            (x0..x1).all(|i| hits.contains(&(i, j)))
                && !(0..8u32).any(|i| (i < x0 || i >= x1) && hits.contains(&(i, j)))
        };
        assert!(row(0, 2, 6));
        assert!(row(1, 1, 7));
        for j in 2..6u32 {
            assert!(row(j, 0, 8));
        }
        assert!(row(6, 1, 7));
        assert!(row(7, 2, 6));
        assert_eq!(hits.len(), 4 + 6 + 8 * 4 + 6 + 4);

        // Radius 6 (the demo card's): insets [4,2,1,1,0,0] — the top row
        // cuts deepest, the profile tails off gently. Pinned because this is
        // the corner the whole UI actually shows.
        let mut fb = Framebuffer::new(20, 20);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).fill_rect(
            Point::new(0.0, 0.0),
            Size::new(20.0, 20.0),
            Color::Rgba(BLACK),
            None,
            Some((6.0, 6.0)),
        );
        let hits = mask(&fb, BLACK);
        let insets = [4u32, 2, 1, 1, 0, 0];
        for (j, inset) in insets.iter().enumerate() {
            let (j, inset) = (j as u32, *inset);
            assert!(hits.contains(&(inset, j)), "row {j} starts at {inset}");
            if inset > 0 {
                assert!(!hits.contains(&(inset - 1, j)), "row {j} cut at {inset}");
            } else {
                assert!(hits.contains(&(0, j)), "row {j} reaches the edge");
            }
            // mirror symmetry across both axes
            assert!(hits.contains(&(20 - 1 - inset, j)));
            assert!(!hits.contains(&(20 - inset, j)));
            assert!(hits.contains(&(inset, 20 - 1 - j)));
            if inset > 0 {
                assert!(!hits.contains(&(inset - 1, 20 - 1 - j)));
            } else {
                assert!(hits.contains(&(0, 20 - 1 - j)));
            }
        }
    }

    #[test]
    fn rounded_rects_paint_as_the_kx_expansion_of_scale_1() {
        // The corner staircase is defined on the logical grid, so zooming
        // replays the same profile at k× device size — the covariance the
        // golden suite asserts for text, now for corners too (fill and
        // stroke, the stroke's inner lattice riding the outer's because the
        // stroke width is a whole number of logical pixels here).
        let cases: [(&str, u32, f64, f64, Option<(f64, f64)>); 3] = [
            ("fill r4", 0, 8.0, 0.0, Some((4.0, 4.0))),
            ("fill r6", 1, 20.0, 0.0, Some((6.0, 6.0))),
            ("fill sharp", 2, 9.0, 0.0, None),
        ];
        for (name, id, w, _y, radius) in cases {
            let mut base = Framebuffer::new(24, 24);
            let mut warns = Vec::new();
            painter(&mut base, 1, &mut warns).fill_rect(
                Point::new(2.0, 2.0 + 24.0 * id as f64),
                Size::new(w, w),
                Color::Rgba(BLACK),
                None,
                radius,
            );
            for k in [2u32, 3, 4] {
                let mut fb = Framebuffer::new(24 * k, 24 * k);
                let mut warns = Vec::new();
                painter(&mut fb, k, &mut warns).fill_rect(
                    Point::new(2.0, 2.0 + 24.0 * id as f64),
                    Size::new(w, w),
                    Color::Rgba(BLACK),
                    None,
                    radius,
                );
                for j in 0..fb.height {
                    for i in 0..fb.width {
                        assert_eq!(
                            fb.pixel(i, j),
                            base.pixel(i / k, j / k),
                            "{name} at ({i},{j}) scale {k}"
                        );
                    }
                }
            }
        }

        let mut base = Framebuffer::new(24, 24);
        let mut warns = Vec::new();
        painter(&mut base, 1, &mut warns).stroke_rect(
            Point::new(2.0, 2.0),
            Size::new(20.0, 20.0),
            2.0,
            Color::Rgba(BLACK),
            None,
            Some((6.0, 6.0)),
        );
        for k in [2u32, 3, 4] {
            let mut fb = Framebuffer::new(24 * k, 24 * k);
            let mut warns = Vec::new();
            painter(&mut fb, k, &mut warns).stroke_rect(
                Point::new(2.0, 2.0),
                Size::new(20.0, 20.0),
                2.0,
                Color::Rgba(BLACK),
                None,
                Some((6.0, 6.0)),
            );
            for j in 0..fb.height {
                for i in 0..fb.width {
                    assert_eq!(
                        fb.pixel(i, j),
                        base.pixel(i / k, j / k),
                        "stroke at ({i},{j}) scale {k}"
                    );
                }
            }
        }
    }

    #[test]
    fn fractional_origin_anchors_the_corner_lattice_to_the_shape() {
        // The staircase's lattice hangs off the shape's own corner apex, so
        // a fractional origin translates the whole corner glyph instead of
        // re-sampling the curve: at x0 = 0.75 the top row's cells shift one
        // lattice step right (device columns [3,7), not [2,6)).
        let mut fb = Framebuffer::new(10, 2);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).fill_rect(
            Point::new(0.75, 0.0),
            Size::new(8.0, 8.0),
            Color::Rgba(BLACK),
            None,
            Some((4.0, 4.0)),
        );
        let hits = mask(&fb, BLACK);
        assert!(!hits.contains(&(2, 0)) && !hits.contains(&(7, 0)));
        assert!(hits.contains(&(3, 0)) && hits.contains(&(6, 0)));
        // ...while the shape-relative profile is unchanged: 4 cells wide.
        assert_eq!(
            hits.iter().filter(|(_, j)| *j == 0).count(),
            4,
            "top row stays the r=4 profile"
        );
    }

    #[test]
    fn pattern_tiling_anchors_to_local_grid() {
        // 2×2 pattern [1,0;0,1] over a 4×4 rect at scale 2: checkerboard in
        // logical pixels — each logical pixel is 2×2 device pixels.
        let pat = Pattern::from_bits(2, &[true, false, false, true]);
        let mut fb = Framebuffer::new(8, 8);
        let mut warns = Vec::new();
        painter(&mut fb, 2, &mut warns).fill_rect(
            Point::new(0.0, 0.0),
            Size::new(4.0, 4.0),
            Color::Rgba(BLACK),
            Some(&pat),
            None,
        );
        let hits = mask(&fb, BLACK);
        assert_eq!(hits.len(), 8 * 8 / 2);
        assert!(hits.contains(&(0, 0)) && hits.contains(&(1, 1))); // logical (0,0)
        assert!(!hits.contains(&(2, 0)) && !hits.contains(&(3, 1))); // logical (1,0)
        assert!(hits.contains(&(2, 2)) && hits.contains(&(3, 3))); // logical (1,1)
        assert!(!hits.contains(&(4, 2)) && !hits.contains(&(5, 3))); // logical (2,1)
    }

    #[test]
    fn theme_slots_resolve_at_draw_time() {
        // Without a current theme, slot colors warn and skip.
        let mut fb = Framebuffer::new(4, 4);
        let mut warns = Vec::new();
        {
            let mut p = painter(&mut fb, 1, &mut warns);
            p.theme = None;
            p.fill_rect(
                Point::new(0.0, 0.0),
                Size::new(4.0, 4.0),
                Color::Tint,
                None,
                None,
            );
        }
        assert_eq!(warns.len(), 1);
        assert!(mask(&fb, BLACK).is_empty());

        // With the classic theme, the slot resolves at draw time.
        let mut fb = Framebuffer::new(4, 4);
        let mut warns = Vec::new();
        painter(&mut fb, 1, &mut warns).fill_rect(
            Point::new(0.0, 0.0),
            Size::new(4.0, 4.0),
            Color::Tint,
            None,
            None,
        );
        assert_eq!(mask(&fb, Rgba::new(255, 255, 0, 1.0)).len(), 16);
    }

    #[test]
    fn source_over_blends_and_rounds() {
        let white = [255, 255, 255, 255];
        // 50% red over white → (255, 128, 128): 127.5 rounds away from zero.
        assert_eq!(
            source_over(white, Rgba::new(255, 0, 0, 0.5)),
            [255, 128, 128, 255]
        );
        // opaque source replaces; transparent source leaves dst
        assert_eq!(
            source_over(white, Rgba::new(0, 255, 0, 1.0)),
            [0, 255, 0, 255]
        );
        assert_eq!(source_over(white, Rgba::new(9, 9, 9, 0.0)), white);
    }

    /// A bundled face uploaded as resources (the fixture bridge) — the
    /// blit path's only source of glyph data now. Direct resource inserts:
    /// the same state `Compositor::apply` builds from the upload messages.
    fn uploaded_body() -> Resources {
        let mut res = Resources::default();
        let (face, bitmaps) = font::compiled_face_resources("body", 900);
        for (id, b) in bitmaps {
            res.bitmaps.insert(id, b);
        }
        res.faces.insert(900, face);
        res
    }

    #[test]
    fn text_blits_the_bundled_glyph() {
        // 'A' at the body face's 1× (font size 14 over the native 12),
        // 1:1, at (0,0): the glyph bitmap lands on the canvas at its
        // baseline offset — data-driven off the compiled glyph, so the
        // claim survives face re-exports.
        let g = font::face("body").glyph('A').expect("the body face has A");
        let fce = font::face("body");
        let top = (fce.ascent - g.y) as i32; // the glyph's top row
        let mut fb = Framebuffer::new(16, 16);
        let mut warns = Vec::new();
        let res = uploaded_body();
        painter(&mut fb, 1, &mut warns).blit_text(
            Point::new(0.0, 0.0),
            &TextStyle {
                font_face: 900,
                font_size: 14.0,
                font_style: Vec::new(),
                text_color: Color::Rgba(BLACK),
            },
            "A",
            &res,
        );
        let hits = mask(&fb, BLACK);
        // the glyph's first inked row paints exactly its set bits, and a
        // blank column inside the glyph's width stays blank
        let r = (0..g.height as usize)
            .find(|r| g.rows[*r] != 0)
            .expect("the glyph has ink");
        let j = top + r as i32;
        let mut first_set = None;
        for c in 0..g.width as usize {
            if (g.rows[r] >> c) & 1 == 1 {
                assert!(hits.contains(&(c as u32, j as u32)), "ink at ({c},{j})");
                first_set = first_set.or(Some(c));
            }
        }
        let first_set = first_set.expect("the row has a set bit");
        let blank = (0..first_set).find(|c| (g.rows[r] >> c) & 1 == 0);
        if let Some(c) = blank {
            assert!(!hits.contains(&(c as u32, j as u32)));
        }
        // the glyph spans exactly rows top..top+height; everything else blank
        assert!(hits.iter().all(|(_, jj)| *jj >= top as u32));
        assert!(
            hits.iter()
                .all(|(_, jj)| *jj < (top + g.height as i32) as u32)
        );
    }

    #[test]
    fn text_zooms_whole_cells() {
        // 24px text (2× the native 12) at scale 2: zoom 2 → font pixel
        // 2 logical = 4 device; the glyph is the exact k× expansion.
        let g = font::face("body").glyph('A').expect("the body face has A");
        let fce = font::face("body");
        let k = 4i32; // zoom 2 (24px over the native 12) × scale 2
        let gy0 = (fce.ascent as i32 - g.y as i32) * k;
        let mut fb = Framebuffer::new(64, 48);
        let mut warns = Vec::new();
        let res = uploaded_body();
        painter(&mut fb, 2, &mut warns).blit_text(
            Point::new(0.0, 0.0),
            &TextStyle {
                font_face: 900,
                font_size: 24.0,
                font_style: Vec::new(),
                text_color: Color::Rgba(BLACK),
            },
            "A",
            &res,
        );
        let hits = mask(&fb, BLACK);
        // the glyph's first inked row's first set bit is a k×k device block
        let r = (0..g.height as usize)
            .find(|r| g.rows[*r] != 0)
            .expect("the glyph has ink");
        let c = (0..g.width as usize)
            .find(|c| (g.rows[r] >> c) & 1 == 1)
            .unwrap();
        let (i0, j0) = (c as i32 * k, gy0 + r as i32 * k);
        for dj in 0..k {
            for di in 0..k {
                assert!(
                    hits.contains(&((i0 + di) as u32, (j0 + dj) as u32)),
                    "font pixel ({c},{r}) is {k}×{k} device px"
                );
            }
        }
        // the font pixel just left of it is blank in the row
        if c > 0 {
            let c_prev = c - 1;
            if (g.rows[r] >> c_prev) & 1 == 0 {
                assert!(!hits.contains(&((c_prev as i32 * k) as u32, j0 as u32)));
            }
        }
        // nothing past the k×-expanded glyph cell
        assert!(hits.iter().all(|(i, _)| *i < (g.advance as i32 * k) as u32));
    }

    #[test]
    fn image_blits_one_logical_pixel_each() {
        let mut fb = Framebuffer::new(8, 8);
        let mut warns = Vec::new();
        let mut img = Bitmap::solid(2, 2, Rgba::new(255, 0, 0, 1.0));
        img.data[0] = 0;
        img.data[3] = 0; // top-left bitmap pixel now transparent
        painter(&mut fb, 2, &mut warns).paint_bitmap(Point::new(2.0, 2.0), 1, &img);
        let red = mask(&fb, Rgba::new(255, 0, 0, 1.0));
        assert_eq!(red.len(), 3 * 4); // three bitmap pixels × 2×2 device px
        assert!(red.contains(&(6, 6)));
        assert!(!red.contains(&(4, 4)));
    }

    #[test]
    fn bitmap_zoom_is_the_kx_expansion_and_mono1_resolves_the_theme() {
        // A 2×1 mono1 bitmap, bit 1 then 0: at element scale 2 on a 2× device
        // grid, each bitmap pixel is the exact 4×4 device block.
        let mut fb = Framebuffer::new(16, 8);
        let mut warns = Vec::new();
        let mut p = painter(&mut fb, 2, &mut warns);
        p.theme = Some(Theme::classic());
        let bm = Bitmap {
            width: 2,
            height: 1,
            encoding: BitmapEncoding::Mono1,
            data: vec![0b1000_0000],
        };
        p.paint_bitmap(Point::new(1.0, 1.0), 2, &bm);
        let theme = Theme::classic();
        let ink = theme.slot(Color::Foreground).unwrap();
        let paper = theme.slot(Color::Background).unwrap();
        let ink_mask = mask(&fb, ink);
        let paper_mask = mask(&fb, paper);
        // the bitmap's 1 logical-pixel origin snap × the 2×2 zoom per pixel:
        // ink at device x 2..6, paper at 6..10, both at y 2..6
        assert_eq!(ink_mask.len(), 16);
        assert_eq!(paper_mask.len(), 16);
        assert!(
            ink_mask
                .iter()
                .copied()
                .all(|(i, j)| (2..6).contains(&i) && (2..6).contains(&j))
        );
        assert!(
            paper_mask
                .iter()
                .copied()
                .all(|(i, j)| (6..10).contains(&i) && (2..6).contains(&j))
        );
    }

    #[test]
    fn theme2_resolves_four_slots_and_recolors_on_theme_switch() {
        // 1x4 theme2 row: cells 0,1,2,3 packed MSB-first into 0x1B.
        let bm = Bitmap {
            width: 4,
            height: 1,
            encoding: BitmapEncoding::Theme2,
            data: vec![0b00_01_10_11],
        };
        let classic = Theme::classic();
        let classic_slots = [
            classic.background,
            classic.tint,
            classic.tone,
            classic.foreground,
        ];
        let mut fb = Framebuffer::new(4, 1);
        let mut warns = Vec::new();
        {
            let mut p = painter(&mut fb, 1, &mut warns);
            p.theme = Some(classic);
            p.paint_bitmap(Point::new(0.0, 0.0), 1, &bm);
        }
        assert!(warns.is_empty(), "theme2 paints warning-free: {warns:?}");
        for (i, slot) in classic_slots.iter().enumerate() {
            assert_eq!(
                fb.pixel(i as u32, 0),
                Some([slot.r, slot.g, slot.b, (slot.a * 255.0).round() as u8]),
                "cell {i} is the {} slot",
                ["bg", "ti", "to", "fg"][i]
            );
        }
        // The same bytes against another theme recolor at paint time.
        let other = Theme {
            background: Rgba::new(1, 2, 3, 1.0),
            tint: Rgba::new(4, 4, 4, 1.0),
            tone: Rgba::new(5, 5, 5, 1.0),
            foreground: Rgba::new(6, 6, 6, 1.0),
        };
        let other_slots = [other.background, other.tint, other.tone, other.foreground];
        let mut fb2 = Framebuffer::new(4, 1);
        let mut warns2 = Vec::new();
        {
            let mut p = painter(&mut fb2, 1, &mut warns2);
            p.theme = Some(other);
            p.paint_bitmap(Point::new(0.0, 0.0), 1, &bm);
        }
        for (i, slot) in other_slots.iter().enumerate() {
            assert_eq!(
                fb2.pixel(i as u32, 0),
                Some([slot.r, slot.g, slot.b, (slot.a * 255.0).round() as u8])
            );
        }
        // Missing bytes map to cell 0 -> the background slot (tolerance).
        let short = Bitmap {
            width: 4,
            height: 1,
            encoding: BitmapEncoding::Theme2,
            data: Vec::new(),
        };
        let mut fb3 = Framebuffer::new(4, 1);
        let mut warns3 = Vec::new();
        {
            let mut p = painter(&mut fb3, 1, &mut warns3);
            p.theme = Some(classic);
            p.paint_bitmap(Point::new(0.0, 0.0), 1, &short);
        }
        let bg = classic.background;
        let want = [bg.r, bg.g, bg.b, (bg.a * 255.0).round() as u8];
        for i in 0..4 {
            assert_eq!(fb3.pixel(i, 0), Some(want));
        }
        // No theme: the slot-color rule warns and skips the bitmap.
        let mut fb4 = Framebuffer::new(4, 1);
        let mut warns4 = Vec::new();
        {
            let mut p = painter(&mut fb4, 1, &mut warns4);
            p.theme = None;
            p.paint_bitmap(Point::new(0.0, 0.0), 1, &bm);
        }
        assert!(!warns4.is_empty(), "unresolved slots warn");
        assert_eq!(fb4.pixel(0, 0), Some([0, 0, 0, 0]), "bitmap skipped");
    }

    #[test]
    fn clip_bounds_every_op() {
        let mut fb = solid(8, 8, [1, 2, 3, 255]);
        let mut warns = Vec::new();
        {
            let mut p = painter(&mut fb, 1, &mut warns);
            p.clip = PlaneRect {
                x0: 0.0,
                y0: 0.0,
                x1: 4.0,
                y1: 8.0,
            };
            p.fill_rect(
                Point::new(0.0, 0.0),
                Size::new(8.0, 8.0),
                Color::Rgba(BLACK),
                None,
                None,
            );
        }
        let want = source_over([1, 2, 3, 255], BLACK);
        assert_eq!(fb.pixel(3, 0), Some(want));
        assert_eq!(fb.pixel(4, 0), Some([1, 2, 3, 255]));
    }

    #[test]
    fn feasibility_rule_is_exact_at_tight_bounds() {
        use Bound::{Lower, Upper};
        // t ∈ [1,1] is feasible; t ∈ (1,1] and [1,1) are not.
        assert!(feasible(&[Lower(1.0, true), Upper(1.0, true)]));
        assert!(!feasible(&[Lower(1.0, false), Upper(1.0, true)]));
        assert!(!feasible(&[Lower(1.0, true), Upper(1.0, false)]));
        // an open interval inside closed bounds is feasible
        assert!(feasible(&[
            Lower(1.0, false),
            Upper(2.0, false),
            Lower(0.0, true),
            Upper(3.0, true)
        ]));
        // unbounded
        assert!(feasible(&[]));
        // crossing bounds
        assert!(!feasible(&[Lower(2.0, false), Upper(1.0, true)]));
    }

    /// The resource path paints multi-glyph text exactly as the statics
    /// path did — two glyphs, ink-position verified.
    #[test]
    fn resource_text_paints_multiglyph() {
        let mut fb = Framebuffer::new(64, 16);
        let mut warns = Vec::new();
        let mut res = Resources::default();
        let (face, bitmaps) = font::compiled_face_resources("body", 900);
        for (id, b) in &bitmaps {
            res.bitmaps.insert(*id, b.clone());
        }
        res.faces.insert(900, face);
        let style = TextStyle {
            font_face: 900,
            font_size: 14.0,
            font_style: Vec::new(),
            text_color: Color::Rgba(BLACK),
        };
        painter(&mut fb, 1, &mut warns).blit_text(Point::new(0.0, 0.0), &style, "co", &res);
        let mut hits = Vec::new();
        for j in 0..fb.height {
            for i in 0..fb.width {
                if fb.pixel(i, j) != Some([0, 0, 0, 0]) {
                    hits.push((i, j));
                }
            }
        }
        hits.sort();
        // the ink count straight from the compiled glyphs: their set bits
        let want: usize = "co"
            .chars()
            .map(|c| {
                font::face("body")
                    .glyph(c)
                    .expect("compiled glyph")
                    .rows
                    .iter()
                    .map(|r| r.count_ones() as usize)
                    .sum::<usize>()
            })
            .sum();
        assert_eq!(hits.len(), want, "c and o paint fully from resources");
        assert!(warns.is_empty());
    }

    /// The resource path's tolerance (ADR-0075's posture at the paint half):
    /// a missing face warns and paints nothing; a missing glyph bitmap warns
    /// and the line still advances (and paints the glyphs it has).
    #[test]
    fn text_with_missing_face_resources_warns_and_degrades() {
        // a missing face: one warning, no ink
        let mut fb = Framebuffer::new(16, 8);
        let mut warns = Vec::new();
        let res = Resources::default();
        painter(&mut fb, 1, &mut warns).blit_text(
            Point::new(0.0, 0.0),
            &TextStyle {
                font_face: 4242,
                font_size: 8.0,
                font_style: Vec::new(),
                text_color: Color::Rgba(BLACK),
            },
            "A",
            &res,
        );
        assert_eq!(warns.len(), 1, "the missing face warns");
        assert!(mask(&fb, BLACK).is_empty(), "no ink without a face");

        // a missing glyph bitmap: that glyph warns and advances blank; the
        // rest of the line paints
        let mut fb = Framebuffer::new(32, 16);
        let mut warns = Vec::new();
        let mut res = Resources::default();
        let (face, _) = font::compiled_face_resources("body", 900);
        // drop every glyph ink: the face uploads, the bitmaps do not
        res.faces.insert(900, face);
        painter(&mut fb, 1, &mut warns).blit_text(
            Point::new(0.0, 0.0),
            &TextStyle {
                font_face: 900,
                font_size: 14.0,
                font_style: Vec::new(),
                text_color: Color::Rgba(BLACK),
            },
            "co",
            &res,
        );
        assert_eq!(warns.len(), 2, "each missing glyph ink warns");
        assert!(mask(&fb, BLACK).is_empty(), "both glyphs skipped, warned");

        // and through the compositor: the painter's warnings are the
        // compositor's (the fixture suite's zero-warning criterion reads
        // them), so a scene naming an unuploaded face is loud, never silent
        let mut comp = crate::render::Compositor::new();
        comp.apply(&crate::render::scene::Message::SetTheme(
            crate::render::scene::Theme::classic(),
        ));
        comp.apply(&crate::render::scene::Message::UploadStyle(
            10,
            crate::render::scene::Style::Text(TextStyle {
                font_face: 4242,
                font_size: 8.0,
                font_style: vec![],
                text_color: crate::render::scene::Color::Foreground,
            }),
        ));
        comp.apply(&crate::render::scene::Message::UpsertSection(
            crate::render::scene::Section {
                id: 1,
                position: Point::new(0.0, 0.0),
                size: Size::new(16.0, 8.0),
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
            },
        ));
        comp.apply(&crate::render::scene::Message::Draw {
            section: 1,
            ops: vec![DrawOp::Text {
                position: Point::new(0.0, 0.0),
                style: 10,
                text: "A".into(),
            }],
        });
        let fb2 = comp.paint(Size::new(16.0, 8.0), 1);
        let w2 = comp.take_warnings();
        assert_eq!(w2.len(), 1, "the compositor hears the missing-face warning");
        assert!(
            w2[0].contains("face 4242"),
            "the warning names the face: {w2:?}"
        );
        let _ = fb2;
    }
}
