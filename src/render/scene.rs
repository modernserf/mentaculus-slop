//! The display protocol's message and scene types (ADR-0010), in the
//! provisional in-memory form the harness renders from.
//!
//! ADR-0010 decision 1 fixes the message *categories* — resource upload,
//! structure, render, and (browser→Mentaculus) events — but leaves the wire
//! format out of scope until the transport is chosen (ADR-0001). These Rust
//! types are that surface, sketched just past the ADR's category list so the
//! compositor has something concrete to consume; the eventual Mentaculus-side
//! emitter maps UI entities onto them, and the wire serialization will be
//! defined against whatever transport wins. Nothing here commits to an
//! encoding: ids are opaque `u64`s, geometry is `f64` logical pixels, and the
//! message set is deliberately minimal.
//!
//! The four primitives (`ui.text`, `ui.line`, `ui.rect`, `ui.image`), the
//! style entities they reference by id, colors/patterns (ADR-0002), and
//! `ui.section` scene nodes mirror the glossary; where the glossary leaves an
//! attribute's representation open the harness picks a provisional shape and
//! says so on the field.

use serde::{Deserialize, Serialize};

/// Opaque resource/section id. Provisional: in the real system these are
/// entity ids from the database; the harness only needs identity.
pub type Id = u64;

/// A point on the coordinate plane: (x, y) in logical pixels, origin at the
/// top-left, floats so subpixel positioning is possible (glossary
/// `point`).
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Self {
        Point { x, y }
    }
}

/// A size in logical pixels: (width, height) floats (glossary `size`).
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

impl Size {
    pub fn new(w: f64, h: f64) -> Self {
        Size { w, h }
    }
}

/// A rectangle in logical pixels: top-left corner plus `w`×`h` extents
/// (glossary `ui.rect`'s border-box; the pure-local resize commit's payload
/// shape -- position + size, ADR-0074).
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Rect { x, y, w, h }
    }
}

/// An RGBA color: int channels 0-255 plus float alpha 0.0-1.0
/// (glossary `color.rgba`).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f64,
}

impl Rgba {
    pub fn new(r: u8, g: u8, b: u8, a: f64) -> Self {
        Rgba { r, g, b, a }
    }
}

/// A `color` value: `color.rgba(...)`, `color.transparent()`, or one of the
/// four `color.theme` slot selectors, resolved against the current theme at
/// draw time (ADR-0002; glossary `color`).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Color {
    // Every case has a real-render producer since ADR-0166: the color view
    // wears a value (a literal rgba, transparent, or a theme slot) as a
    // swatch's fill, so the demo scene builds all three.
    Rgba(Rgba),
    Transparent,
    Background,
    Tint,
    Tone,
    Foreground,
}

/// A resolved 4-color palette (glossary `color.theme`). Slots hold real
/// `color.rgba` values — no slot→slot nesting (ADR-0002).
///
/// Provisional: *how the active theme is chosen globally* is open (DESIGN.md
/// #28), so the harness exposes it as an upload message that simply replaces
/// the current theme.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Theme {
    pub background: Rgba,
    pub tint: Rgba,
    pub tone: Rgba,
    pub foreground: Rgba,
}

impl Theme {
    /// The palette the fixture and tests paint with — a classic light theme:
    /// background white, tint yellow, tone indigo, foreground black
    /// (ADR-0002's example). The real demo scene's theme is glossary data
    /// (`demo.theme.classic`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn classic() -> Self {
        Theme {
            background: Rgba::new(255, 255, 255, 1.0),
            tint: Rgba::new(255, 255, 0, 1.0),
            tone: Rgba::new(75, 75, 130, 1.0),
            foreground: Rgba::new(0, 0, 0, 1.0),
        }
    }

    pub fn slot(&self, color: Color) -> Option<Rgba> {
        match color {
            Color::Rgba(c) => Some(c),
            Color::Transparent => None,
            Color::Background => Some(self.background),
            Color::Tint => Some(self.tint),
            Color::Tone => Some(self.tone),
            Color::Foreground => Some(self.foreground),
        }
    }
}

/// A 1-bit mask over a `size × size` square grid of logical pixels, tiling
/// across the stroked/filled area (glossary `pattern`, ADR-0002). Classic Mac
/// patterns are the 8×8 special case.
///
/// The pinned bit packing (ADR-0216): row-major, rows padded to whole
/// bytes, MSB-first within a byte — for the 8×8 case byte-for-byte the
/// classic Mac convention, so classic patterns paste directly.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Pattern {
    /// Grid side in logical pixels (square grids).
    pub size: u32,
    /// Mask bits, `row_bytes = ceil(size / 8)` bytes per row, bit `7 - (x % 8)`
    /// of byte `(x % 8) / 8` of row `y` = logical pixel `(x, y)`.
    pub data: Vec<u8>,
}

impl Pattern {
    /// Builds from one bit per logical pixel, row-major, `true` = paint —
    /// the form tests and callers write most naturally.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn from_bits(size: u32, bits: &[bool]) -> Self {
        assert_eq!(
            bits.len(),
            (size * size) as usize,
            "bits must fill the grid"
        );
        let row_bytes = size.div_ceil(8) as usize;
        let mut data = vec![0u8; row_bytes * size as usize];
        for (i, &on) in bits.iter().enumerate() {
            if on {
                let (x, y) = ((i as u32) % size, (i as u32) / size);
                data[y as usize * row_bytes + (x as usize) / 8] |= 1 << (7 - (x % 8));
            }
        }
        Pattern { size, data }
    }

    /// The mask bit at logical pixel `(x, y)`, tiled in both directions.
    pub fn bit(&self, x: i64, y: i64) -> bool {
        let size = self.size as i64;
        let (x, y) = (x.rem_euclid(size), y.rem_euclid(size));
        let row_bytes = (size + 7) / 8;
        (self.data[(y * row_bytes + x / 8) as usize] >> (7 - (x % 8))) & 1 == 1
    }
}

/// Text styling (glossary `ui.text.style`).
///
/// Provisional: `font_style` flags' representation is open (DESIGN.md #23) so
/// they ride as a flag-name list; the bitmap faces ignore them (no face
/// ships a bold/italic variant — ADR-0056). `font_face` names an uploaded
/// face resource (ADR-0078's paint half — the [`FaceRes`] the reconciler
/// uploads keyed by the `ui.font.instance` entity); layout and paint read
/// it, never a name. `font_size` selects an integer zoom of the face's
/// native line height for crisp scaling; other sizes round to the nearest
/// whole multiple (minimum 1) per the published-metrics rule in
/// [`crate::render::font`].
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TextStyle {
    pub font_face: Id,
    pub font_size: f64,
    pub font_style: Vec<String>,
    pub text_color: Color,
}

/// A face resource (ADR-0078 decision 3's paint half): the uploaded form of
/// a `ui.font.instance` — the summary metrics the paint geometry reads
/// plus the codepoint table, each glyph's ink referenced as an uploaded
/// bitmap resource (keyed by its character entity, so editing one glyph
/// re-uploads exactly that glyph). Layout's derived twin lives engine-side
/// ([`crate::render::font::DerivedFace`]); the reconciler uploads from the
/// same face table, so the two halves cannot drift.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct FaceRes {
    /// Rows of the line box above the baseline (font pixels).
    pub ascent: u16,
    /// Rows below the baseline (descenders).
    pub descent: u16,
    /// Extra rows between lines; the native line height is
    /// `ascent + descent + line_gap` — the unit `font_size` zooms.
    pub line_gap: u16,
    /// The advance for codepoints without a table entry (the space's
    /// advance; a missing glyph paints no ink — the blank rule).
    pub blank_advance: u16,
    /// The codepoint table, ascending by codepoint (deterministic wire
    /// order; binary-searchable).
    pub glyphs: Vec<FaceGlyph>,
}

impl FaceRes {
    /// The face's native size — the line height at 1× zoom.
    pub fn native_size(&self) -> u16 {
        self.ascent + self.descent + self.line_gap
    }

    /// The table entry for `c`'s cluster, if the face has one.
    pub fn glyph(&self, c: char) -> Option<&FaceGlyph> {
        let cp = c as u32;
        self.glyphs
            .binary_search_by_key(&cp, |g| g.codepoint)
            .ok()
            .map(|i| &self.glyphs[i])
    }
}

/// One glyph of a [`FaceRes`]: the paint geometry plus the ink reference.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct FaceGlyph {
    pub codepoint: u32,
    /// The pen advance, in font pixels.
    pub advance: u16,
    /// `[left bearing, baseline offset]` — the bitmap's left column sits
    /// this far from the pen (negative pulls left), its top row this far
    /// above the baseline.
    pub offset: (i16, u16),
    /// The glyph ink's bitmap resource id (mono1; the mask packing).
    pub bitmap: Id,
}

/// Line styling (glossary `ui.line.style`). Absent fields mean "not drawn":
/// `stroke_color: None` suppresses the stroke entirely.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct LineStyle {
    pub stroke_color: Option<Color>,
    /// Stroke width in logical pixels; defaults to 1 when absent.
    pub stroke_width: Option<f64>,
    pub stroke_pattern: Option<Id>,
}

/// Shape styling (glossary `ui.rect.style`): line styling plus fill, fill
/// pattern, and corner rounding. Absent fields mean "not drawn".
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct RectStyle {
    pub stroke_color: Option<Color>,
    pub stroke_width: Option<f64>,
    pub stroke_pattern: Option<Id>,
    pub fill_color: Option<Color>,
    pub fill_pattern: Option<Id>,
    /// Corner rounding radii `(rx, ry)`, elliptical profile (glossary
    /// `ui.style.corner_radius`).
    pub corner_radius: Option<(f64, f64)>,
}

/// A style resource (the upload form of the `ui.*.style` entities).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Style {
    Text(TextStyle),
    Line(LineStyle),
    Rect(RectStyle),
}

/// The pixel encodings a bitmap resource may carry (ADR-0075 decision 3) —
/// the protocol's decoding key; the glossary `bitmap.encoding.*` cases are
/// the contract's home, each pinning its packing in db.doc.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum BitmapEncoding {
    /// 1 bit per pixel, the mask case — the `pattern` packing: row-major,
    /// top-left origin, rows padded to whole bytes (stride = ceil(width/8)),
    /// MSB-first; bit 1 = ink. No colors stored: 0 resolves to the theme's
    /// background slot and 1 to the foreground slot at draw time (ADR-0002),
    /// so theme changes recolor every mono1 bitmap free.
    Mono1,
    /// 2 bits per pixel, the int 0–3 indexing the current theme's four
    /// slots in `color.theme.slots` order: 0 = background, 1 = tint,
    /// 2 = tone, 3 = foreground (ADR-0226). Row-major, top-left, stride =
    /// ceil(width / 4), MSB-first (pixel 0 of a row is bits 7–6 of byte 0),
    /// pad bits 0. Fully opaque; every slot resolves at draw time so a theme
    /// switch recolors the bitmap free.
    Theme2,
    /// 4 bytes per pixel, R, G, B, A in that order — straight alpha,
    /// composited source-over at paint with rounded 8-bit arithmetic.
    Rgba8,
}

/// A bitmap resource (ADR-0075): the uploaded form of a `bitmap` entity —
/// headerless pixel payload plus its dimensions and encoding. Length is
/// exactly stride × height per `encoding`'s contract; the emitter checks it
/// at upload and the renderer tolerates out-of-range reads (they draw
/// paper) so a malformed store can never blank a card.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub encoding: BitmapEncoding,
    /// The packed bytes, per `encoding`'s contract.
    pub data: Vec<u8>,
}

impl Bitmap {
    /// A solid RGBA8 bitmap, for tests and demos.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn solid(width: u32, height: u32, rgba: Rgba) -> Self {
        let px = width as usize * height as usize;
        let mut data = Vec::with_capacity(px * 4);
        for _ in 0..px {
            data.extend_from_slice(&[rgba.r, rgba.g, rgba.b, (rgba.a * 255.0).round() as u8]);
        }
        Bitmap {
            width,
            height,
            encoding: BitmapEncoding::Rgba8,
            data,
        }
    }
}

/// The text caret (ADR-0053 decision 4): a vertical bar the compositor paints
/// for the *focused* section at `position` (section-local), `height` logical
/// pixels tall, 1 logical pixel wide, in the theme's foreground slot resolved
/// at draw time. Display state rides the log — the position comes from the
/// `ui.section.caret` prop, the gate from `SetFocus` — but the blink phase is
/// browser-local time (never in the log); the harness pins the visible phase.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Caret {
    pub position: Point,
    pub height: f64,
}

/// The pressed chrome (ADR-0139): the two style resources the compositor
/// paints a pressed section's draw ops with while the section is the live
/// grab's pressed subject — every rect op in the card style, every text op in
/// the label style (the substitution is by op kind, the recipe the press
/// names). Display state rides the log as scene props (the caret's
/// posture); *visibility* is gesture state — the compositor applies it
/// paint-time only, keyed on the live grab, and it never routes, never
/// hit-tests, and never enters a command or any other message.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct PressedChrome {
    /// The pressed card style (a `ui.rect.style` resource) for the section's
    /// rect ops.
    pub card: Id,
    /// The pressed label style (a `ui.text.style` resource) for the section's
    /// text ops.
    pub label: Id,
}

/// A slider's domain on the wire (ADR-0176): the half-open integer range the
/// `ui.section.slider` prop carried, decoded to its two bounds. The compositor
/// classifies a grab on a section carrying it as a slide gesture and reads the
/// current value off the thumb's scene rect; the tracks' arithmetic is the
/// in-language `ui.slider.thumb_x`'s inverse, pinned at
/// `SLIDER_THUMB_W`.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Slider {
    pub min: i64,
    pub max: i64,
}

/// A scrolling section's machinery state on the wire (ADR-0279): the
/// section armed by `ui.section.scrolling`, carrying the morph's stored
/// `ui.morph.scroll` offset (logical pixels in the section's content space)
/// and the content extent derived at assembly over its child sections.
/// The section's own size is the viewport. The compositor translates the
/// section's draws, child sections, and caret by the offset and clips at
/// the section frame; the client's wheel gesture reads the extent and
/// clamps against `max(0, extent - viewport)` per axis with no slack.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Scroll {
    pub offset: Point,
    pub extent: Size,
    /// The armed section's stable region key (ADR-0320): absent = default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// The line-height quantization opt-in (ADR-0321): absent = pixel wheel
    /// feel; present = y offsets snap to `ui.morph.scroll.line` boundaries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap: Option<f64>,
}

/// A machinery scroll thumb's descriptor (ADR-0317): the axis and region key
/// link the draggable thumb section to its armed target section.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ScrollThumb {
    pub vertical: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

/// A `ui.section` scene node (ADR-0010 decision 2): position, size, capture
/// set, ordered child sections (by id — the tree is by reference, not
/// nesting, so a section is the unit of independent re-emission), and id.
/// The section's own draw ops live in its `Draw` message; when an
/// interleaved emission needs exact painter's order between primitives and
/// child sections, the `Draw` list carries `DrawOp::Child` slot references
/// (ADR-0310).
///
/// The capture set (ADR-0052) is the section's routing predicate: kind-ident
/// names of the `ui.event` family, 0-item case boxes in the element-tree
/// encoding (`ui.capture({ui.event.click(), …})`, decoded by the emitter);
/// `ui.event.any` in the set captures every kind. Routing (the compositor's
/// event half) consults it topmost-first; a section capturing nothing is
/// event-transparent.
///
/// The caret (ADR-0053 decision 4) is the section's annotation for the text
/// gesture: the compositor paints it iff this section holds keyboard focus.
/// The tag (ADR-0126) is the section's author-chosen identity: an opaque
/// string carried verbatim — the emitter decodes it from the
/// `ui.section.tag` prop, the compositor never interprets it, and the click
/// commit reports it on the event. Absent = untagged; not unique, the
/// subtree scoping keeps collisions local (ADR-0126).
///
/// The pressed chrome (ADR-0139) is the section's opt-in to the grab-keyed
/// styling rule: the emitter decodes it from the `ui.section.press` prop
/// (a `ui.press(card, label)` naming the two style resources), and the
/// compositor paints the section's own draw ops through it while the live
/// grab's pressed subject — the click retarget's own winner — is this
/// section. Absent = the section never paints pressed; only capturing
/// sections are ever reachable by the rule, so a stamp without a capture
/// set is dead data (the captureless-disabled posture).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Section {
    pub id: Id,
    pub position: Point,
    pub size: Size,
    pub capture: Vec<String>,
    /// Child sections in paint order (painter's algorithm: last child on
    /// top among sections). Primitives are anonymous draw ops, not children
    /// here; an interleaved `Draw` references these slots (ADR-0310).
    pub children: Vec<Id>,
    /// The text caret (ADR-0053), painted iff this section is focused.
    #[cfg_attr(not(test), allow(dead_code))]
    // painted by paint_section; the JS compositor reads it too
    pub caret: Option<Caret>,
    /// The section's author-chosen tag (ADR-0126), carried verbatim;
    /// reported on the click commit. `serde(default)` so persisted logs
    /// from before the field replay as all-untagged.
    #[serde(default)]
    #[cfg_attr(not(test), allow(dead_code))]
    // read by the click commit (pointer_up); nothing else
    pub tag: Option<String>,
    /// The pressed chrome (ADR-0139): the card/label styles the live grab's
    /// pressed subject paints through. `serde(default)` so persisted logs
    /// from before the field replay as all-unstamped.
    #[serde(default)]
    pub pressed: Option<PressedChrome>,
    /// The tear-off stamp (ADR-0141): presence of the `ui.section.drag`
    /// prop — the select-mode press affordance the compositor classifies
    /// the grab by (the outline ghost over the resolved spawn rect, the
    /// `ui.event.torn` commit at the release). The stamped value and
    /// view ride no further on the wire: the compositor classifies, and
    /// the driver resolves the payload from its own assembly records.
    /// `serde(default)` so persisted logs from before the prop replay as
    /// all-unstamped.
    #[serde(default)]
    pub drag: bool,
    /// The tear-off ghost/spawn size (ADR-0278): the resolved policy size
    /// (per-stamp override, view-declared default, else the section bounds)
    /// the compositor previews and the driver writes. `None` falls back to
    /// the section's own size (pre-ADR-0278 logs and tests).
    #[serde(default)]
    pub drag_size: Option<Size>,
    /// The slide gesture's domain (ADR-0176): presence of the
    /// `ui.section.slider` prop — the component stamps its range, the
    /// compositor classifies a grab on it as a slide and owns the gesture
    /// (the thumb follows through the gesture-rect channel, one `slid`
    /// commit on release). `serde(default)` so persisted logs from before
    /// the prop replay as all-unslider'd.
    #[serde(default)]
    pub slider: Option<Slider>,
    /// The standard inner-scroll state (ADR-0279): presence of the
    /// `ui.section.scrolling` prop with the morph's stored offset and the
    /// derived content extent. Absent = not a scrolling section.
    /// `serde(default)` so persisted logs from before the prop replay as
    /// unscrolled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<Scroll>,
    /// The draggable scroll thumb marker (ADR-0317): presence of the
    /// `ui.section.scroll.thumb` prop with its axis and region key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_thumb: Option<ScrollThumb>,
    /// The playhead's mapping (ADR-0183/0185): presence of the
    /// `ui.section.playhead` prop — the frame the static bar sits at and the
    /// timeline's length. The phase is a browser-local paint parameter (the
    /// declared ephemeral-phase tier), so the scene declares the scale and
    /// never the position. `serde(default)` so persisted logs from before
    /// the prop replay as headless.
    #[serde(default)]
    pub playhead: Option<Playhead>,
    /// The step phase's declaration (ADR-0225): presence of the
    /// `ui.section.step` prop — the animation nonce, the step count, and the
    /// per-step duration in milliseconds. The active step is a browser paint
    /// parameter (the declared ephemeral-phase tier), and the section's
    /// child sections are its frames in order. `serde(default)` so persisted
    /// logs from before the prop replay as stepless.
    #[serde(default)]
    pub step: Option<Step>,
    /// The palette cycle phase's declaration (ADR-0234): presence of the
    /// `ui.section.cycle` prop — the period, palette-entry origin, and run
    /// length that rotate a theme2 bitmap's slot-to-color mapping at paint
    /// time. The phase itself is a browser paint parameter, so the scene
    /// declares the rotation recipe and never the phase. `serde(default)` so
    /// persisted logs from before the prop replay as uncycled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<Cycle>,
}

/// A section's playhead mapping (ADR-0183/0185): the frame the static bar
/// sits at (`origin`, the transport's stored start) and the timeline's length
/// (`frames`). The browser paints the bar at `phase / frames` across the
/// section's width; `phase` is its own audio clock, never part of the scene.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Playhead {
    pub origin: i64,
    pub frames: i64,
}

/// A section's step-phase declaration (ADR-0225, ADR-0233): the nonce naming
/// the animation instance, the number of frame children (`steps`), and the
/// per-step duration in milliseconds. `wrap` is absent for the default clamp
/// mode (settle on the final frame); `Some(rest)` is the wrap mode (loop
/// forever, static posture frame `rest`). The browser latches its own clock
/// per (section, nonce) at first paint, computes the active step, and paints
/// only that child frame; the step is time, never part of the scene.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Step {
    pub nonce: i64,
    pub steps: i64,
    pub duration_ms: i64,
    /// Absent = clamp mode (ADR-0225); `Some(rest)` = wrap mode (ADR-0233),
    /// with `rest` naming the static resting frame (0 for bare
    /// `ui.step.wrap()`). `serde(default)` so old step declarations replay
    /// as clamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap: Option<i64>,
}

/// A section's palette cycle declaration (ADR-0234): the phase period in
/// milliseconds, the palette-entry origin, and the run length. At paint, the
/// compositor advances `floor(elapsed / period_ms) mod run` and resolves a
/// theme2 slot `k` to palette entry `(origin + k + phase) mod run`; the phase
/// is time, never part of the scene.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Cycle {
    pub period_ms: i64,
    pub origin: i64,
    pub run: i64,
}

impl Section {
    /// Whether this section captures `kind` (an `ui.event.*` ident name):
    /// the kind names directly, or the `ui.event.any` wildcard (ADR-0052
    /// decision 3's routing predicate). A section that captures nothing is
    /// transparent to every kind.
    pub fn captures(&self, kind: &str) -> bool {
        self.capture
            .iter()
            .any(|k| k == kind || k == "ui.event.any")
    }

    /// Whether the capture set NAMES `kind` directly — no wildcard
    /// reading. The resize ring's band-only hit rule (ADR-0074) keys on
    /// the direct member: `ui.event.any` must not inherit the ring's
    /// band semantics by accident.
    pub fn captures_directly(&self, kind: &str) -> bool {
        self.capture.iter().any(|k| k == kind)
    }
}

/// One render operation within a section, in the section's local coordinates
/// (ADR-0010: each message is in the target section's local frame).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum DrawOp {
    /// One line of text anchored at `position`'s top-left corner (glossary
    /// `ui.text`: no wrapping, no multi-style runs — those are view-side).
    Text {
        position: Point,
        style: Id,
        text: String,
    },
    /// A stroked line between two positions; stroke drawn *outset* (glossary
    /// `ui.line`). The precise outset geometry is pinned in
    /// [`crate::render::raster`] and matches the glossary's worked example.
    Line { from: Point, to: Point, style: Id },
    /// A rectangle with top-left `position`; stroke drawn *inset*
    /// (border-box) per glossary `ui.rect`.
    Rect {
        position: Point,
        size: Size,
        style: Id,
    },
    /// A bitmap anchored at `position`'s top-left corner (glossary
    /// `ui.image`), integer-zoomed: each bitmap pixel covers `scale` logical
    /// pixels (absent scale = 1; ADR-0075 decision 6).
    Image {
        position: Point,
        image: Id,
        scale: u32,
    },
    /// A child-section reference in an ordered paint list (ADR-0310): slot
    /// `index` of the target section's `Section.children`. Its presence marks
    /// the enclosing `Draw` list as the section's complete ordered paint
    /// list; without any `Child` op, `Draw` keeps the legacy meaning (all
    /// primitives, then `Section.children` in order).
    Child { index: usize },
}

/// A display-protocol message in the Mentaculus → browser direction
/// (ADR-0010 decision 1's categories; the browser → Mentaculus direction is
/// [`Event`], not a `Message`).
///
/// Semantics pinned for the harness's reproducible-cache contract: applying
/// the message log left to right must land every compositor in the same
/// display state — which is why keyboard focus rides [`Message::SetFocus`]
/// (the [`Message::SetTheme`] mechanic, ADR-0052 decision 4): the last
/// SetFocus in the log *is* the focus.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Message {
    /// Resource upload — styles, patterns, and bitmaps by id; uploading over
    /// an existing id replaces it (shared resources referenced by render
    /// messages).
    UploadStyle(Id, Style),
    UploadPattern(Id, Pattern),
    UploadBitmap(Id, Bitmap),
    /// The face resource (ADR-0078's paint half): a `ui.font.instance`'s
    /// summary metrics and codepoint table; the table's glyph entries
    /// reference bitmap resources uploaded alongside (per character
    /// entity, so one glyph's edit re-uploads one glyph). Uploading over
    /// an existing id replaces it, like every resource.
    UploadFace(Id, FaceRes),
    /// Sets (replaces) the current theme; slot selectors resolve against it
    /// at draw time (ADR-0002). The global selection mechanism is open
    /// (DESIGN.md #28).
    SetTheme(Theme),
    /// Structure — create or replace a section wholesale (update = re-emit
    /// the node: position, size, capture, children).
    UpsertSection(Section),
    /// Structure — delete a section *and its descendant subtree* (a view
    /// re-emits subtrees wholesale, so orphaned descendants are not
    /// meaningful display state). Emitted by the reconciler (7.3) when a
    /// previous emission's child has no new partner.
    DeleteSection(Id),
    /// Structure — reorder one section's children. A separate message (not a
    /// full `UpsertSection`) because reordering is the common damage-tracked
    /// delta and must not touch anything else. Emitted by the reconciler
    /// (7.3) when the section-children list is a pure permutation of the
    /// previous one.
    ReorderChildren {
        parent: Id,
        order: Vec<Id>,
    },
    /// Render — replace the target section's draw-op list with `ops`. The
    /// section is the unit of independent re-render: a changed view re-emits
    /// its whole op list, so replacement (not append) is the semantic. An op
    /// list containing `DrawOp::Child` is an interleaved ordered paint list
    /// (ADR-0310); one without keeps the legacy primitive-then-children order.
    Draw {
        section: Id,
        ops: Vec<DrawOp>,
    },
    /// Keyboard focus (ADR-0052 decision 4): display state, set by
    /// Mentaculus — the browser never moves focus on its own account, and
    /// click-to-focus is a policy spelled in-language off the delivered
    /// `pointer.down`. Applying a focus change delivers `focus.lost`/
    /// `focus.gained` events to the affected sections (capture-gated), the
    /// same single ingress as every event. `None` clears focus.
    #[cfg_attr(not(test), allow(dead_code))]
    SetFocus(Option<Id>),
}

/// One delivered event (ADR-0052): the addressed section plus the routed
/// kind's value. The envelope (which section was hit) stays compositor-side;
/// the in-language delivery is the event value alone — these Rust shapes
/// mirror the glossary boxes (`ui.event.pointer.down(point)`, …), and the
/// runtime translates the envelope into the receiving view invocation.
///
/// The semantic gesture commits join as their machinery lands: `scrolled`
/// is here (the pure-local pan commit, ADR-0055 decision 6 — the absolute
/// new viewport origin, not a delta), `moved` joins (the pure-local move
/// gesture's commit, ADR-0061 — the drag frame's new position in its
/// parent's coordinates), and `resized` joins (the pure-local resize
/// gesture's commit, ADR-0074 — the drag frame's new rect in its parent's
/// coordinates, position + size); `selected` remains vocabulary-pinned
/// (ADR-0052 decision 1) until its machinery lands.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Event {
    pub section: Id,
    pub kind: EventKind,
}

/// The routed event kinds (ADR-0052 decision 1's table, minus the still-
/// deferred gesture commits, plus ADR-0053's `pointer.move`, ADR-0055's
/// `scrolled`, and ADR-0061's `moved`). Payload geometry is in the addressed
/// section's local coordinates — `Moved` the exception: its payload is the
/// drag frame's new position in the frame's PARENT's coordinates (the
/// machine reads it straight into `ui.morph.position`). `Key`'s `text` follows
/// the browser key-name convention (the W3C `KeyboardEvent.key` spelling)
/// and `mods` names `ui.event.mod.*` idents. `PointerMove` delivers only
/// under a grab, capture-gated on the grabber (ADR-0053 decision 2);
/// `text` — IME composition commits and paste — stays vocabulary-only, no
/// compositor produces it yet (ADR-0053 decision 2's deferral, the
/// `resized` precedent). `Scrolled` carries the clamped absolute origin in
/// BOARD coordinates (the addressed section — the board plane —
/// machinery-owned; the driver pans, ADR-0055 decision 6). `Click` carries
/// the addressed section's tag (ADR-0126) verbatim, `None` untagged — the
/// in-language value is the one-slot `ui.event.click(point)` untagged and
/// the two-slot `ui.event.click(point, tag)` tagged (ADR-0126's
/// added-slot reading of ADR-0052).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum EventKind {
    PointerDown(#[cfg_attr(not(test), allow(dead_code))] Point),
    /// The same press with the shift modifier held (ADR-0314): gesture-time
    /// context, never stored; machinery select arms toggle instead of replace.
    PointerDownShift(#[cfg_attr(not(test), allow(dead_code))] Point),
    PointerMove(#[cfg_attr(not(test), allow(dead_code))] Point),
    PointerUp(#[cfg_attr(not(test), allow(dead_code))] Point),
    /// The same release with shift held (ADR-0314).
    PointerUpShift(#[cfg_attr(not(test), allow(dead_code))] Point),
    Click {
        #[cfg_attr(not(test), allow(dead_code))]
        at: Point,
        #[cfg_attr(not(test), allow(dead_code))]
        tag: Option<String>,
    },
    Key {
        #[cfg_attr(not(test), allow(dead_code))]
        text: String,
        #[cfg_attr(not(test), allow(dead_code))]
        mods: Vec<String>,
    },
    /// Text that arrives as text rather than as keys (ADR-0249): paste
    /// ingress through the browser's paste listener, newline-normalized and
    /// stored verbatim. Routed to the focused capturing section like `Key`.
    Text(#[cfg_attr(not(test), allow(dead_code))] String),
    FocusGained,
    FocusLost,
    Scrolled(#[cfg_attr(not(test), allow(dead_code))] Point),
    Moved(#[cfg_attr(not(test), allow(dead_code))] Point),
    Resized(#[cfg_attr(not(test), allow(dead_code))] Rect),
    /// The pure-local tear-off gesture's commit (ADR-0141): `at` is the
    /// release point in the scene root's coordinates, rounded to whole
    /// logical pixels — the release resolution walks root-space rects
    /// (frames, board offsets), nothing frame-local surviving the tear.
    /// `corner` is the spawn's top-left, also in root coordinates: the
    /// stamped section's press-rect translated by the pointer delta, so the
    /// spawned morph lands exactly where the outline ghost showed (the grab
    /// offset preserved, the cursor riding the new morph where it rode the
    /// source). Machinery's commit: the select-mode delivery intercepts it,
    /// no view handler ever sees it.
    Torn {
        #[cfg_attr(not(test), allow(dead_code))]
        at: Point,
        #[cfg_attr(not(test), allow(dead_code))]
        corner: Point,
    },
    /// The pure-local slide gesture's commit (ADR-0176): the value the
    /// release's thumb position names — an int member of the slider's
    /// range — and the section's tag (the tagged-click shape). Machinery's
    /// commit: the compositor computes it from the scene and the pointer,
    /// no view handler receives a per-move event.
    Slid {
        #[cfg_attr(not(test), allow(dead_code))]
        value: i64,
        #[cfg_attr(not(test), allow(dead_code))]
        tag: Option<String>,
    },
    /// The pure-local marquee band commit (ADR-0314): the band's root-space
    /// rect snapped to whole logical pixels, and whether the shift modifier
    /// was held at release (extend rather than replace). Machinery's commit:
    /// the driver expands it through the assembled frame walk.
    Selected {
        #[cfg_attr(not(test), allow(dead_code))]
        rect: Rect,
        #[cfg_attr(not(test), allow(dead_code))]
        extend: bool,
    },
}

impl EventKind {
    /// The kind's glossary ident — the capture-set member this delivery is
    /// gated on (the 0-item case box; ADR-0052 decision 2).
    pub fn ident(&self) -> &'static str {
        match self {
            EventKind::PointerDown(_) | EventKind::PointerDownShift(_) => "ui.event.pointer.down",
            EventKind::PointerMove(_) => "ui.event.pointer.move",
            EventKind::PointerUp(_) | EventKind::PointerUpShift(_) => "ui.event.pointer.up",
            EventKind::Click { .. } => "ui.event.click",
            EventKind::Key { .. } => "ui.event.key",
            EventKind::Text(_) => "ui.event.text",
            EventKind::FocusGained => "ui.event.focus.gained",
            EventKind::FocusLost => "ui.event.focus.lost",
            EventKind::Scrolled(_) => "ui.event.scrolled",
            EventKind::Moved(_) => "ui.event.moved",
            EventKind::Resized(_) => "ui.event.resized",
            EventKind::Torn { .. } => "ui.event.torn",
            EventKind::Slid { .. } => "ui.event.slid",
            EventKind::Selected { .. } => "ui.event.selected",
        }
    }
}
