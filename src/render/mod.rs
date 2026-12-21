//! The reference compositor (wave 4, item 7.2): the browser-side half of the
//! ADR-0010 display protocol, as a test harness.
//!
//! ADR-0010 makes Mentaculus the display *server* and the browser the
//! *compositor*: Mentaculus emits messages (resource upload, structure,
//! render); the browser executes them; its state is a **reproducible cache
//! of the message log** — replaying the messages produces exactly the
//! display state. [`Compositor`] is that cache, plus a deterministic
//! software rasterizer ([`raster`]) that paints the section tree with the
//! painter's algorithm, the protocol-published text metrics and wrap rule
//! ([`font`]), draw-time theme resolution (ADR-0002), and the pinned outset/
//! inset stroke geometry (module [`raster`] docs), plus the event half
//! (7.4, ADR-0052): capture-set routing, the pointer grab, and keyboard
//! focus over the cached tree — [`Compositor::pointer_down`],
//! [`Compositor::pointer_up`], [`Compositor::key`], and the delivered
//! [`Event`] queue — plus the text-editing gesture's compositor half (7.5,
//! ADR-0053): [`Compositor::pointer_move`] with the coalescing rule (moves
//! collapse in place, keys never), and the focused section's caret painted
//! from its `ui.section.caret` prop.
//!
//! The Mentaculus-side counterpart — scene entities → message log — lives in
//! [`crate::emit`]; the demo scene it emits is glossary data (`demo.*`), and
//! the screenshot manifest pins the rendered bytes. Deliberately out of
//! scope here, with their owners:
//! - the machine-side delivery of routed events (the environment runtime's
//!   `use` send into the running machine, and the receiver context around
//!   view invocations) — ADR-0052 decision 5's interactive-morphs follow-up;
//! - the semantic gesture machinery (`moved`/`resized`/`scrolled`/
//!   `selected` commit on browser-executed gestures) — vocabulary pinned,
//!   execution follow-up;
//! - view execution (who *emits* these messages from view code) — 7.3;
//! - transport and wire format — ADR-0001, undecided;
//! - the real browser's pixels — `golden` (7.6) pins this module against
//!   the published metrics with programmatic conformance assertions (its
//!   byte-golden fixture suite retired with the harness face, ADR-0107);
//!   the manifest goldens exercise the same rules through real views and
//!   the real browser conforms to both.
//!
//! Nothing under `render/` depends on the interpreter: it consumes protocol
//! messages exactly as the future JS compositor will.

pub mod font;
pub mod golden;
pub mod raster;
pub mod scene;

pub use raster::{Framebuffer, Painter};
pub use scene::{
    Bitmap, BitmapEncoding, Color, Cycle, DrawOp, Event, EventKind, FaceGlyph, FaceRes, Id,
    Message, Pattern, Playhead, Point, Rect, ScrollThumb, Section, Size, Slider, Step, Style,
    Theme,
};

/// The select-mode resize ring's stroke width, in logical pixels (ADR-0074).
/// The ring section is the morph frame inflated by this much on every side;
/// the runtime's assembly and delivery mirror it (the ADR-0057 shadow
/// offset's precedent: a machinery constant, pinned by tests on both ends).
pub const RESIZE_RING_STROKE: f64 = 4.0;

/// The chrome shadow's visible outset beyond the ring, in logical pixels
/// (ADR-0260): the ring rect translated down-right by this much minus the
/// ring rect leaves an L-shaped right/bottom band this wide. Independent of
/// `RESIZE_RING_STROKE` so tuning the ring stroke does not change the
/// visible shadow width. The runtime's assembly mirrors it (the ADR-0057/
/// ADR-0250 constant precedent; pinned by tests on both ends).
pub const CHROME_SHADOW_OUTSET: f64 = 4.0;

/// The machinery window bar's height, in logical pixels (ADR-0250): the
/// outside-the-frame sibling immediately before every windowed morph's
/// frame, spanning `y − 16 .. y`. The runtime's assembly mirrors it (the
/// ADR-0057 shadow offset's precedent: one machinery constant, pinned by
/// tests on both ends).
pub const WINDOW_BAR_HEIGHT: f64 = 16.0;

/// The smallest rect a resize commit can produce: the 1×1 frame floor plus
/// the stroke on every side. Whole numbers throughout — the commit snaps
/// the moving edges and clamps against this floor (no flip; the anchored
/// edge stays put).
pub const RESIZE_RING_MIN: f64 = 1.0 + 2.0 * RESIZE_RING_STROKE;

/// The slider thumb's width in logical pixels (ADR-0176): the machinery
/// constant the in-language `ui.slider.thumb_x` mirrors (the track's travel
/// is the section's width minus this) and the gesture's inverse arithmetic
/// reads. The thumb is the section's first child section — the carrier's
/// own structural rule — and its scene rect is the value at the press.
pub const SLIDER_THUMB_W: f64 = 8.0;

/// The slider thumb's height and vertical inset inside the 20-pixel band —
/// the in-language component's numbers, pinned by its test (the machinery
/// never paints the thumb itself; it only ghosts the rendered section).
pub const SLIDER_THUMB_H: f64 = 16.0;
pub const SLIDER_THUMB_Y: f64 = 2.0;

/// The minimum grab length of a draggable scroll thumb along its track
/// (ADR-0317): fractional thumbs shorter than this get an expanded hit band
/// centered on the visual thumb, clamped to the track.
pub const SCROLL_THUMB_MIN_GRAB: f64 = 8.0;

/// The line-quantization mirror (ADR-0321): shared arithmetic with
/// `ui.morph.scroll.line` and the runtime's `quantize_scroll`.
fn quantize_scroll_offset(offset: f64, lh: f64) -> f64 {
    if offset <= 0.0 || lh <= 0.0 {
        return offset.max(0.0);
    }
    let k = ((offset - 3.0) / lh + 0.5).floor();
    if k < 1.0 { 0.0 } else { 3.0 + k * lh }
}

/// The live thumb-scrub gesture (ADR-0317): the grabbed thumb section, its
/// armed target, the track geometry, and the offset the drag names.
#[derive(Clone, Copy, Debug)]
struct ThumbGrab {
    thumb: Id,
    target: Id,
    vertical: bool,
    track: f64,
    thumb_len: f64,
    extent: f64,
    initial: Point,
    offset: Point,
    grab_delta: f64,
    track_origin: f64,
    rendered_top: f64,
}

/// The number of theme slots a `theme2` bitmap's cells index (ADR-0226);
/// the palette cycle clamps its run here (ADR-0234).
pub const THEME_SLOTS: i64 = 4;

use std::collections::{HashMap, HashSet};

/// The uploaded shared resources a scene references by id.
#[derive(Default, Debug)]
pub struct Resources {
    styles: HashMap<Id, Style>,
    patterns: HashMap<Id, Pattern>,
    bitmaps: HashMap<Id, Bitmap>,
    faces: HashMap<Id, FaceRes>,
}

impl Resources {
    pub fn style(&self, id: Id) -> Option<&Style> {
        self.styles.get(&id)
    }

    pub fn pattern(&self, id: Id) -> Option<Pattern> {
        self.patterns.get(&id).cloned()
    }

    pub fn bitmap(&self, id: Id) -> Option<Bitmap> {
        self.bitmaps.get(&id).cloned()
    }

    pub fn face(&self, id: Id) -> Option<&FaceRes> {
        self.faces.get(&id)
    }
}

/// A dirty region in device pixels, half-open (`x1`/`y1` exclusive) —
/// `paint_delta`'s report to the client, the blit's unit (ADR-0097).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// `paint_delta`'s result: the dirty rects (device pixels, clamped to the
/// framebuffer, one pixel inflated on every side — over-cover blits pixels
/// whose backing and canvas content already agree; under-cover would
/// drift). The pixels live in [`Compositor::backing`], rect-major
/// row-packed in the same order.
#[derive(Clone, Debug, Default)]
pub struct PaintDelta {
    pub rects: Vec<DeviceRect>,
}

/// The slide gesture's live state (ADR-0176): the grabbed slider section and
/// its thumb, the domain and the band's width, the value the thumb showed at
/// the press (the zero-delta comparison's quantity), and the thumb's current
/// parent-relative left edge. Gesture state, never display state; cleared at
/// the release.
#[derive(Clone, Copy, Debug)]
struct SliderGrab {
    grab: Id,
    thumb: Id,
    min: i64,
    max: i64,
    width: f64,
    initial: i64,
    left: f64,
}

/// The value a thumb edge names — `slider_left`'s inverse, the release's
/// arithmetic. The thumb's centre is the pointer, so the press subtracts
/// half the thumb width before mapping.
fn slider_value(left: f64, min: i64, max: i64, width: f64) -> i64 {
    let last = max - 1;
    let travel = (width - SLIDER_THUMB_W).max(0.0);
    if last <= min || travel <= 0.0 {
        return min;
    }
    let t = (left / travel).clamp(0.0, 1.0);
    min + (t * (last - min) as f64).round() as i64
}

/// The browser's display state: a reproducible cache of the message log
/// (ADR-0010 decision 1) — uploaded resources, the current theme, the
/// section tree, and each section's draw-op list. `apply` mutates it one
/// message at a time; `paint` derives a framebuffer from it. Both are
/// deterministic: two compositors fed the same log paint bit-identical
/// frames.
#[derive(Default, Debug)]
pub struct Compositor {
    resources: Resources,
    theme: Option<Theme>,
    sections: HashMap<Id, Section>,
    /// Per-section draw-op lists (the Render category; structure and render
    /// are separate messages, so ops live beside the section, not in it).
    ops: HashMap<Id, Vec<DrawOp>>,
    /// Live sections in insertion order — the root paint order. An upsert of
    /// an existing id replaces in place and keeps its slot.
    order: Vec<Id>,
    warnings: Vec<String>,
    /// Keyboard focus (ADR-0052 decision 4): display state, the last
    /// `SetFocus` in the log. Key events address it; nothing else reads it.
    focus: Option<Id>,
    /// The pointer grab (ADR-0052 decision 3): the section a delivered
    /// `pointer.down` granted the stream to, until the matching release.
    /// Gesture state, not cache state — it never enters the reproducible
    /// display state and never outlives the release. `grab_press` is the
    /// press point the grab was granted at — the move gesture's delta
    /// anchor (ADR-0061).
    grab: Option<Id>,
    grab_press: Point,
    /// The resize classification (ADR-0074): which of the ring's bands the
    /// press landed in, when the grabber itself captures `ui.event.resized`
    /// — the select-mode ring. The bands name the moving edges; anchored
    /// edges stay exact at the commit. `None` for every non-resize grab.
    grab_edges: Option<ResizeEdges>,
    /// The provisional gesture offsets (ADR-0055 decision 6, generalized
    /// by ADR-0061): the section subtrees and logical-pixel offsets pure-
    /// local gestures paint with — browser gesture feedback, never display
    /// state (the drag-ghost precedent, ADR-0010's provisional contracts).
    /// Hit-testing ignores them: the authoritative scene is the routing
    /// truth. Paint translates each named subtree — its bounds and clip
    /// move with it; the ancestors' clip (the viewport) stays put. Usually
    /// one entry (the panning plane); the move gesture ghosts two (a
    /// chrome morph's frame and its ADR-0057 shadow, paired client-side).
    /// Cleared when the commit's authoritative render arrives.
    gesture_pans: Vec<(Id, Point)>,
    /// The provisional scroll translation deltas (ADR-0279): for each armed
    /// scrolling section, an additional content translation applied on top
    /// of its authoritative `Section.scroll.offset` during paint only
    /// (browser wheel feedback; hit-testing ignores it, the established
    /// pure-local shape). Zero clears.
    gesture_scrolls: Vec<(Id, Point)>,
    /// The drag outline (ADR-0061): the section whose bounding box paints
    /// as a 1-logical-pixel foreground outline translated by the offset —
    /// the classic drag outline, floating above the painted scene (the
    /// move gesture's second ghost channel, riding beside the subtree
    /// translation). Browser gesture feedback, never display state; it is
    /// not a section, so routing never sees it. Zero offset clears; NaN
    /// clears (the same JSON-null poison the pans guard).
    gesture_outline: Option<(Id, Point)>,
    /// The select-mode ring's ghost (ADR-0074): the section painting at an
    /// overriding rect — the ring sliding with a move drag or stretching
    /// with a resize — in place of its scene geometry, floating above the
    /// painted scene (the outline form; the ring is the outline). Browser
    /// gesture feedback, never display state; hit-testing ignores it, so
    /// routing never sees it. Zero width or height clears; NaN clears.
    gesture_rects: Vec<(Id, Rect)>,
    /// Delivered events (the browser → Mentaculus direction), drained by
    /// [`Compositor::take_events`] — routing produced them, the environment
    /// runtime delivers them in-language as `use` sends (ADR-0052 decision 5).
    events: Vec<Event>,
    /// The incremental paint's dirty state (ADR-0097): logical rects mutated
    /// since the last `paint_delta` — message ingresses note their bounds
    /// (morph-scoped where the message names them: upsert old ∪ new, draw,
    /// delete, reorder, focus; whole-canvas for reads-unknown uploads, the
    /// theme, and the provisional pan). `dirty_all` collapses the list; the
    /// last paint's overlay forms ride in via `painted_*` so a form erased
    /// or moved under a dirty region repaints exactly.
    dirty: Vec<raster::PlaneRect>,
    dirty_all: bool,
    /// The overlay forms' painted rects (logical, pan-aware) as of the last
    /// `paint_delta` — the regions the backing store may still carry form
    /// pixels in. A scene mutation under them must repaint the band (the
    /// form may no longer cover it); a form move must erase its old band.
    /// `paint` (the full path) never touches these: it does not write the
    /// backing store.
    painted_outline: Option<raster::PlaneRect>,
    painted_rings: Vec<raster::PlaneRect>,
    /// The pressed chrome's painted band (ADR-0139, the overlay forms'
    /// record posture): the subject's band as of the last `paint_delta`, so
    /// a form erased or moved under a dirty region repaints exactly. The
    /// full `paint` path never touches it.
    painted_pressed: Option<raster::PlaneRect>,
    /// The playhead's painted bands (ADR-0183/0185): the declared ephemeral
    /// phase's bars as of the last `paint_delta`, so a phase move or a scene
    /// mutation under a bar repaints exactly. The full `paint` path never
    /// touches it.
    painted_playhead: Vec<raster::PlaneRect>,
    /// The playhead's phase — a **browser paint parameter**, never scene
    /// state (the declared ephemeral-phase tier ADR-0183 fixed): the browser
    /// computes the current song-frame position from its own audio clock and
    /// sets it before painting. `None` = the scene's static origin (the
    /// golden's posture, and a paused transport's).
    playhead_phase: Option<f64>,
    /// The step phase's clock — a **browser paint parameter**, never scene
    /// state (the declared ephemeral-phase tier ADR-0225): the browser's
    /// current time in milliseconds, set before each paint. `None` = the
    /// static final frame (the golden's posture and the reference path).
    step_clock: Option<f64>,
    /// The browser's `prefers-reduced-motion: reduce` state (ADR-0225): the
    /// static final frame, no clock elapsed.
    step_reduced: bool,
    /// Per-section step latch (ADR-0225): `(nonce, first-seen clock ms)`.
    /// The latch rides at first paint of a new nonce, so a re-render with the
    /// same nonce does not restart playback; a changed nonce relatches, and a
    /// section that loses its step prop drops its entry.
    step_latches: HashMap<Id, (i64, f64)>,
    /// Per-section currently visible step index (ADR-0225), the paint walk's
    /// frame child selection and the browser's `stepping` gate.
    step_indices: HashMap<Id, i64>,
    /// Per-section cycle latch (ADR-0234): the first-seen clock ms of a
    /// cycle-stamped section. A cycle has no nonce/restart gesture — it
    /// latches per section at first paint and prunes when the prop drops.
    cycle_latches: HashMap<Id, f64>,
    /// Per-section current palette cycle phase (ADR-0234), the paint walk's
    /// theme2 slot rotation and the browser's `stepping` gate.
    cycle_phases: HashMap<Id, i64>,
    /// The live pointer position (world coordinates, ADR-0139's subject
    /// walk): the press granted it, grabbed moves update it, and the
    /// pressed-subject walk reads it — the TrackControl posture, the hilite
    /// following the cursor for the grab's duration. Gesture state, never
    /// display state.
    pointer: Point,
    /// The pressed subject cache (ADR-0139): the section the last subject
    /// resolution named, kept so press/move/release note exactly the
    /// erase/paint bands on a subject change. The paint path re-resolves
    /// fresh every time — the cache never feeds paint.
    pressed_subject: Option<Id>,
    /// The tear-off grab (ADR-0141): the drag-stamped section the press
    /// grabbed, when the press classified as a tear-off — the commit that
    /// owns the release (one `ui.event.torn` on a non-zero-delta release,
    /// no move commit, no click commit). Gesture state, never display
    /// state; cleared at the release.
    tear_grab: Option<Id>,
    /// The slide gesture's grab (ADR-0176): the grabbed slider's domain and
    /// thumb, set at the press in browse mode and cleared at the release.
    /// The ghost rides the existing gesture-rect channel (the thumb paints at
    /// the overriding rect); the release commits one `ui.event.slid` when the
    /// value differs from the thumb's press value.
    slider_grab: Option<SliderGrab>,
    /// The marquee band grab (ADR-0314): the plane section a press grabbed
    /// when it directly captures `ui.event.selected`; the release commits
    /// one root-space `Selected` rect.
    band_grab: Option<Id>,
    /// The provisional marquee band outline (ADR-0314), root-space rect.
    gesture_band: Option<Rect>,
    /// Held shift modifier for the current pointer gesture (ADR-0314):
    /// gesture-time context, set by the client before press/release, never
    /// stored display state.
    shift: bool,
    /// The thumb-scrub grab (ADR-0317): the compositor-owned pure-local
    /// drag of a machinery thumb, one scrolled commit on release.
    thumb_grab: Option<ThumbGrab>,
    /// Provisional thumb ghost offsets (ADR-0317): delta applied to the
    /// thumb section's own draw ops during a scrub before the commit lands.
    gesture_thumbs: Vec<(Id, Point)>,
    /// The last `paint_delta`'s framebuffer — the client-visible backing
    /// store. Absent until the first incremental paint; a canvas dimension
    /// change rebuilds it (whole-canvas dirty).
    backing: Option<Framebuffer>,
}

impl Compositor {
    pub fn new() -> Self {
        Compositor::default()
    }

    /// Applies one message to the cache.
    pub fn apply(&mut self, msg: &Message) {
        match msg {
            Message::UploadStyle(id, style) => {
                self.resources.styles.insert(*id, style.clone());
                // Readership is unknown without read tracking (ADR-0097):
                // a resource or theme upload repaints the whole canvas.
                self.note_dirty_all();
            }
            Message::UploadPattern(id, pattern) => {
                self.resources.patterns.insert(*id, pattern.clone());
                self.note_dirty_all();
            }
            Message::UploadBitmap(id, bitmap) => {
                self.resources.bitmaps.insert(*id, bitmap.clone());
                self.note_dirty_all();
            }
            Message::UploadFace(id, face) => {
                self.resources.faces.insert(*id, face.clone());
                self.note_dirty_all();
            }
            Message::SetTheme(theme) => {
                self.theme = Some(*theme);
                self.note_dirty_all();
            }
            Message::SetFocus(focus) => {
                // ADR-0052 decision 4: applying a focus change delivers
                // lost/gained to the affected sections, capture-gated — the
                // same single ingress as every event. Focus on a missing
                // section is a warning and a no-op (deterministic either
                // way; the log should not name dead sections).
                if let Some(id) = focus {
                    if !self.sections.contains_key(id) {
                        self.warnings
                            .push(format!("set_focus names missing section {id}; ignored"));
                        return;
                    }
                }
                if *focus != self.focus {
                    // The caret is the visible change (ADR-0097): both
                    // focus bounds note dirty, the old before the swap.
                    if let Some(old) = self.focus.and_then(|id| self.absolute_bounds(id)) {
                        self.note_dirty(old);
                    }
                    if let Some(old_id) = self.focus {
                        if let Some(old_section) = self.sections.get(&old_id) {
                            if old_section.captures(EventKind::FocusLost.ident()) {
                                self.events.push(Event {
                                    section: old_id,
                                    kind: EventKind::FocusLost,
                                });
                            }
                        }
                    }
                    self.focus = *focus;
                    if let Some(new_id) = self.focus {
                        if let Some(bounds) = self.absolute_bounds(new_id) {
                            self.note_dirty(bounds);
                        }
                        if let Some(new_section) = self.sections.get(&new_id) {
                            if new_section.captures(EventKind::FocusGained.ident()) {
                                self.events.push(Event {
                                    section: new_id,
                                    kind: EventKind::FocusGained,
                                });
                            }
                        }
                    }
                }
            }
            Message::UpsertSection(section) => {
                // ADR-0097: a move exposes the old rect and covers the new;
                // both in canvas-plane coordinates (the parent chain
                // translates), noted before and after the insert so a
                // re-parent in the same batch is covered from both chains.
                if let Some(bounds) = self.absolute_bounds(section.id) {
                    self.note_dirty(bounds);
                }
                if self.sections.insert(section.id, section.clone()).is_none() {
                    self.order.push(section.id);
                }
                if let Some(bounds) = self.absolute_bounds(section.id) {
                    self.note_dirty(bounds);
                }
            }
            Message::DeleteSection(id) => {
                if let Some(bounds) = self.absolute_bounds(*id) {
                    self.note_dirty(bounds);
                }
                let mut subtree = vec![*id];
                let mut i = 0;
                while i < subtree.len() {
                    let id = subtree[i];
                    i += 1;
                    if let Some(section) = self.sections.get(&id) {
                        subtree.extend(section.children.iter().copied());
                    }
                }
                for id in &subtree {
                    self.sections.remove(id);
                    self.ops.remove(id);
                }
                self.order.retain(|id| !subtree.contains(id));
                // the grab is gesture state tied to live sections; the focus
                // clears silently — the target is gone, so focus.lost has no
                // receiver (ADR-0052 decisions 3 and 4)
                if self.grab.is_some_and(|g| subtree.contains(&g)) {
                    self.grab = None;
                    self.band_grab = None;
                    self.set_gesture_band(None);
                    self.slider_grab = None;
                    self.thumb_grab = None;
                    // The pressed form dies with the grab (ADR-0139): the
                    // painted band erases, the cache clears.
                    if self.pressed_subject.take().is_some() {
                        if let Some(band) = self.painted_pressed.take() {
                            self.note_dirty(band);
                        }
                    }
                }
                if self.focus.is_some_and(|f| subtree.contains(&f)) {
                    self.focus = None;
                }
                // surviving sections lose their references to deleted ids —
                // the subtree was re-emitted wholesale, so dangling
                // references to it are stale cache state, not content
                for section in self.sections.values_mut() {
                    section.children.retain(|c| !subtree.contains(c));
                }
            }
            Message::ReorderChildren { parent, order } => {
                // Paint order changed underneath the parent's bounds.
                if let Some(bounds) = self.absolute_bounds(*parent) {
                    self.note_dirty(bounds);
                }
                let Some(section) = self.sections.get_mut(parent) else {
                    self.warnings
                        .push(format!("reorder targets missing section {parent}; skipped"));
                    return;
                };
                let current: HashSet<Id> = section.children.iter().copied().collect();
                let mut kept: Vec<Id> = Vec::new();
                let mut seen: HashSet<Id> = HashSet::new();
                for id in order {
                    if current.contains(id) && seen.insert(*id) {
                        kept.push(*id);
                    } else {
                        self.warnings.push(format!(
                            "reorder lists {id}, which is not a child of {parent}; dropped"
                        ));
                    }
                }
                for id in &section.children {
                    if !seen.contains(id) {
                        self.warnings.push(format!(
                            "reorder omits child {id} of {parent}; appended in previous order"
                        ));
                        kept.push(*id);
                    }
                }
                section.children = kept;
            }
            Message::Draw { section, ops } => {
                if let Some(bounds) = self.absolute_bounds(*section) {
                    self.note_dirty(bounds);
                }
                if self.sections.contains_key(section) {
                    self.ops.insert(*section, ops.clone());
                } else {
                    self.warnings
                        .push(format!("draw targets missing section {section}; skipped"));
                }
            }
        }
    }

    /// Applies a message log left to right.
    pub fn apply_log(&mut self, log: &[Message]) {
        for msg in log {
            self.apply(msg);
        }
    }

    #[cfg_attr(not(test), allow(dead_code))] // introspection for tests; the emitter speaks in messages
    pub fn section(&self, id: Id) -> Option<&Section> {
        self.sections.get(&id)
    }

    /// Drains the warnings collected by the last `paint` (missing resources,
    /// dangling child references, cycles — each deterministic, never a
    /// panic).
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// The backing store the incremental paint wrote — the pixels behind
    /// [`PaintDelta`]'s rects (ADR-0097). `None` until the first
    /// `paint_delta`.
    pub fn backing(&self) -> Option<&Framebuffer> {
        self.backing.as_ref()
    }

    /// The section's bounds in canvas-plane coordinates: the parent chain's
    /// positions accumulated — the same translation the paint walk applies
    /// (ADR-0097). The provisional pans are not included: a pan change
    /// dirties the whole canvas anyway.
    pub(crate) fn absolute_bounds(&self, id: Id) -> Option<raster::PlaneRect> {
        let s = self.sections.get(&id)?;
        let mut x = s.position.x;
        let mut y = s.position.y;
        let mut cur = Some(id);
        let mut hops = 0usize;
        while let Some(cid) = cur {
            hops += 1;
            if hops > 64 {
                // A cycle the paint walk would warn about; give up on the
                // chain (the bounds stay the section's own, a superset of
                // nothing painted under a cycle anyway).
                break;
            }
            cur = self
                .sections
                .values()
                .find_map(|p| p.children.contains(&cid).then_some(p.id));
            if let Some(pid) = cur {
                if let Some(ps) = self.sections.get(&pid) {
                    x += ps.position.x;
                    y += ps.position.y;
                }
            }
        }
        Some(raster::PlaneRect {
            x0: x,
            y0: y,
            x1: x + s.size.w,
            y1: y + s.size.h,
        })
    }

    /// Notes a mutated logical rect. Degenerate or non-finite rects are
    /// dropped (nothing to repaint); a pathological spread collapses to
    /// whole-canvas — the cap keeps a never-painting native caller's
    /// accumulator bounded.
    fn note_dirty(&mut self, rect: raster::PlaneRect) {
        if self.dirty_all
            || !rect.x0.is_finite()
            || !rect.y0.is_finite()
            || !rect.x1.is_finite()
            || !rect.y1.is_finite()
            || rect.x0 >= rect.x1
            || rect.y0 >= rect.y1
        {
            return;
        }
        self.dirty.push(rect);
        if self.dirty.len() > 64 {
            self.note_dirty_all();
        }
    }

    fn note_dirty_all(&mut self) {
        self.dirty_all = true;
        self.dirty.clear();
    }

    /// The outline's root-space rect (ADR-0061/0278): a move ghost is the
    /// section's own bounds translated by `off`; a tear ghost is the spawn
    /// rect (the policy `drag_size`, else the section's own bounds) anchored
    /// around the press point — the pointer keeps the same fractional grip on
    /// the grown ghost (`press - local_offset * spawn/source`), then rides
    /// it by `off`. The shared arithmetic the paint, dirty bands, and the
    /// release corner all read.
    fn outline_geometry(&self, id: Id, off: Point) -> Option<(f64, f64, f64, f64)> {
        let s = self.sections.get(&id)?;
        let abs = self.absolute_bounds(id)?;
        if s.drag {
            let spawn = s.drag_size.unwrap_or(s.size);
            let press = self.grab_press;
            let ax = if s.size.w > 0.0 {
                (press.x - abs.x0) * (spawn.w / s.size.w)
            } else {
                0.0
            };
            let ay = if s.size.h > 0.0 {
                (press.y - abs.y0) * (spawn.h / s.size.h)
            } else {
                0.0
            };
            Some((press.x + off.x - ax, press.y + off.y - ay, spawn.w, spawn.h))
        } else {
            Some((abs.x0 + off.x, abs.y0 + off.y, s.size.w, s.size.h))
        }
    }

    /// The drag outline's band (ADR-0061/0278): the outline geometry plus
    /// the ancestors' provisional pans, rounded to the whole logical pixel
    /// the ghost previews — the same geometry [`paint_scene`]'s overlay
    /// paints and the release corner writes.
    fn outline_band(&self, id: Id, off: Point) -> Option<raster::PlaneRect> {
        let (gx, gy, gw, gh) = self.outline_geometry(id, off)?;
        let pan = self.gesture_pan_sum(id);
        let x = (gx + pan.x).round();
        let y = (gy + pan.y).round();
        Some(raster::PlaneRect {
            x0: x,
            y0: y,
            x1: x + gw,
            y1: y + gh,
        })
    }

    /// The provisional pans' sum along `id`'s ancestor chain, `id` itself
    /// included — the ghost-forms' ride-along (a ghost tracks a
    /// mid-gesture pan instead of detaching from its subtree).
    fn gesture_pan_sum(&self, id: Id) -> Point {
        let mut pan = Point::default();
        let mut cur = Some(id);
        let mut hops = 0usize;
        while let Some(cid) = cur {
            hops += 1;
            if hops > 64 {
                break; // the cycle posture `absolute_bounds` takes
            }
            if let Some((_, off)) = self.gesture_pans.iter().find(|(pid, _)| *pid == cid) {
                pan.x += off.x;
                pan.y += off.y;
            }
            cur = self
                .sections
                .values()
                .find_map(|p| p.children.contains(&cid).then_some(p.id));
        }
        pan
    }

    /// The ring ghost's band: the overriding rect translated to the ring's
    /// PARENT's root position — the rect is parent-relative (the commit
    /// payload's space, ADR-0074; the client mirrors `ringRect`'s own
    /// position) — plus the ancestors' provisional pan sum. Under any
    /// ancestor translation (a panned plane, an embed's nested plane,
    /// ADR-0104) the ghost paints where the ring will land, not where the
    /// raw coordinates happen to fall on the screen.
    fn ring_band(&mut self, id: Id, rect: Rect) -> Option<raster::PlaneRect> {
        let s = self.sections.get(&id)?;
        let abs = self.absolute_bounds(id)?;
        // the parent's accumulated origin: the ring's root position minus
        // its own stored position
        let px = abs.x0 - s.position.x;
        let py = abs.y0 - s.position.y;
        let pan = self.gesture_pan_sum(id);
        Some(raster::PlaneRect {
            x0: px + rect.x + pan.x,
            y0: py + rect.y + pan.y,
            x1: px + rect.x + pan.x + rect.w,
            y1: py + rect.y + pan.y + rect.h,
        })
    }

    // (the ring band's arithmetic lives with `outline_band` above — one
    // gesture-chain reading shared by the dirty bands and the overlays)

    // -----------------------------------------------------------------------
    // the event half (7.4, ADR-0052): capture-set routing over the cached
    // tree. Delivery gating is the capture set alone (strict
    // capture-or-nothing — a section that captures nothing is transparent);
    // delivered events queue here, and the environment runtime delivers them
    // in-language as ordinary `use` sends (ADR-0052 decision 5).

    /// Delivers a pointer press at `world` (logical pixels, the root frame's
    /// coordinates). Hit-tested topmost-first (reverse paint order) among
    /// sections capturing `ui.event.pointer.down` and containing the point —
    /// own bounds under the ancestors' clip, the same clip a paint would
    /// apply. The winner is addressed the event — the point translated into
    /// the winner's owning frame's frame-local coordinates (ADR-0111: the
    /// delivered payload space is frame-local, the space view handlers'
    /// arithmetic, the driver tests, and the chrome dispatch are all written
    /// against; routing itself stays world-space) — and granted the pointer
    /// stream through the matching release — the grab. A press that hits
    /// nothing clears the grab: the grab spans exactly one down-to-release
    /// gesture.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn pointer_down(&mut self, world: Point) -> Option<Id> {
        match self.hit_test(world, "ui.event.pointer.down") {
            Some(flat) => {
                self.grab = Some(flat.id);
                self.grab_press = world;
                // The marquee band classification (ADR-0314): a grabber
                // directly capturing `ui.event.selected` is the plane in
                // marquee mode — the press begins a root-space band instead
                // of a pan; the release emits Selected.
                self.band_grab = self
                    .sections
                    .get(&flat.id)
                    .is_some_and(|s| s.captures_directly("ui.event.selected"))
                    .then_some(flat.id);
                // The resize classification (ADR-0074): the grabber itself
                // capturing `ui.event.resized` is the select-mode ring — a
                // resize press. The press's bands within the ring's bounds
                // name the moving edges (a corner band names two).
                self.grab_edges = None;
                self.thumb_grab = None;
                let flats = self.flatten();
                // ADR-0317: a thumb section owns the pure-local scrub
                // gesture — the press inside the expanded thumb band keeps
                // the grab delta, a track press centers the thumb under the
                // pointer. The provisional content translation and thumb
                // ghost update per move; one scrolled commit on release.
                if let Some(desc) = self
                    .sections
                    .get(&flat.id)
                    .and_then(|s| s.scroll_thumb.clone())
                {
                    if let Some((target, vertical, _region)) = self.scroll_thumb_target_for(flat.id)
                    {
                        if let (Some(target_scroll), Some(thumb_size), Some(thumb_flat)) = (
                            self.sections.get(&target).and_then(|s| s.scroll.clone()),
                            self.sections.get(&flat.id).map(|s| s.size),
                            flats.iter().find(|f| f.id == flat.id),
                        ) {
                            let track = if vertical { thumb_size.h } else { thumb_size.w };
                            let extent = if vertical {
                                target_scroll.extent.h
                            } else {
                                target_scroll.extent.w
                            };
                            if track > 0.0 && extent > track + 1e-9 {
                                let thumb_len = (track * track / extent).clamp(0.0, track);
                                let initial = target_scroll.offset;
                                let axis_off = if vertical { initial.y } else { initial.x };
                                let rendered_top = (axis_off.max(0.0) / extent * track)
                                    .clamp(0.0, (track - thumb_len).max(0.0));
                                let pointer_along = if vertical {
                                    world.y - thumb_flat.origin.y
                                } else {
                                    world.x - thumb_flat.origin.x
                                };
                                let min_grab = thumb_len.max(SCROLL_THUMB_MIN_GRAB);
                                let center = rendered_top + thumb_len / 2.0;
                                let in_thumb = pointer_along >= center - min_grab / 2.0
                                    && pointer_along <= center + min_grab / 2.0;
                                let (top, grab_delta) = if in_thumb {
                                    (rendered_top, pointer_along - rendered_top)
                                } else {
                                    (
                                        (pointer_along - thumb_len / 2.0)
                                            .clamp(0.0, (track - thumb_len).max(0.0)),
                                        thumb_len / 2.0,
                                    )
                                };
                                let mut grab = ThumbGrab {
                                    thumb: flat.id,
                                    target,
                                    vertical,
                                    track,
                                    thumb_len,
                                    extent,
                                    initial,
                                    offset: initial,
                                    grab_delta,
                                    track_origin: if vertical {
                                        thumb_flat.origin.y
                                    } else {
                                        thumb_flat.origin.x
                                    },
                                    rendered_top,
                                };
                                self.apply_thumb_offset(&mut grab, top);
                                self.thumb_grab = Some(grab);
                                let _ = desc;
                            }
                        }
                    }
                }
                if self
                    .sections
                    .get(&flat.id)
                    .is_some_and(|s| s.captures_directly("ui.event.resized"))
                {
                    if let Some(frame) = self.drag_frame(&flats, flat.id) {
                        if let Some(f) = flats.iter().find(|f| f.id == frame) {
                            self.grab_edges = Some(ResizeEdges {
                                left: world.x < f.bounds.x0 + RESIZE_RING_STROKE,
                                right: world.x >= f.bounds.x1 - RESIZE_RING_STROKE,
                                top: world.y < f.bounds.y0 + RESIZE_RING_STROKE,
                                bottom: world.y >= f.bounds.y1 - RESIZE_RING_STROKE,
                            });
                        }
                    }
                }
                // The tear-off classification (ADR-0141): the grabber
                // stamping the drag prop begins the tear-off drag — the
                // select-mode press branch that beats the move gesture (a
                // cell press tears content out of the morph, it does not
                // move the morph). The outline ghost rides the stamped
                // section's own bounds; the release commits
                // `ui.event.torn`. A stamp without a capture set is dead
                // data (the press never grabs it) — the assembly opts
                // stamped sections into `pointer.down` in select mode, so
                // a classified grabber is always the assembly's doing.
                self.tear_grab = self
                    .sections
                    .get(&flat.id)
                    .is_some_and(|s| s.drag)
                    .then_some(flat.id);
                // The slide classification (ADR-0176): the grabber carrying
                // the slider prop (the assembly armed it for pointer.down in
                // browse mode) begins the pure-local slide — the thumb jumps
                // to the press, the value it now names read from the scene.
                // The gesture-rect channel ghosts the thumb, the release
                // commits one `slid`, nothing per move.
                self.slider_grab = None;
                if let Some(domain) = self.sections.get(&flat.id).and_then(|s| s.slider) {
                    let thumb = self
                        .sections
                        .get(&flat.id)
                        .and_then(|s| s.children.first().copied());
                    if let (Some(thumb), Some(abs), Some(width)) = (
                        thumb,
                        self.absolute_bounds(flat.id),
                        self.sections.get(&flat.id).map(|s| s.size.w),
                    ) {
                        if let Some((pos, size)) =
                            self.sections.get(&thumb).map(|s| (s.position, s.size))
                        {
                            let initial = slider_value(pos.x, domain.min, domain.max, width);
                            let travel = (width - SLIDER_THUMB_W).max(0.0);
                            let left =
                                ((world.x - abs.x0) - SLIDER_THUMB_W / 2.0).clamp(0.0, travel);
                            self.slider_grab = Some(SliderGrab {
                                grab: flat.id,
                                thumb,
                                min: domain.min,
                                max: domain.max,
                                width,
                                initial,
                                left,
                            });
                            self.set_gesture_rect(thumb, Rect::new(left, pos.y, size.w, size.h));
                        }
                    }
                }
                let frame = self.frame_origin(&flats, flat.id);
                let down = Point::new(world.x - frame.x, world.y - frame.y);
                self.events.push(Event {
                    section: flat.id,
                    kind: if self.shift {
                        EventKind::PointerDownShift(down)
                    } else {
                        EventKind::PointerDown(down)
                    },
                });
                // The pressed chrome's subject resolves at the press (ADR-0139):
                // the walk reads the live pointer, so the cache updates here too.
                self.pointer = world;
                self.note_pressed();
                Some(flat.id)
            }
            None => {
                self.grab = None;
                self.band_grab = None;
                self.grab_edges = None;
                self.tear_grab = None;
                self.slider_grab = None;
                self.thumb_grab = None;
                self.pointer = world;
                self.note_pressed();
                None
            }
        }
    }

    /// Delivers a pointer release at `world`. Under a grab, the release is
    /// addressed to the grabber without re-hit-testing — the grab owns the
    /// stream, so the release delivers unconditionally — and the click
    /// commits iff the release lands inside the grabbing section's bounds,
    /// gated on the grabber capturing `ui.event.click`. Without a grab, the
    /// release hit-tests like a press for `ui.event.pointer.up`.
    ///
    /// The pure-local move gesture's commit (ADR-0061) joins the release: a
    /// grabber that opted in by capturing `ui.event.moved` commits one
    /// `moved` event — the drag frame's new position in the frame's
    /// parent's coordinates (the frame `drag_frame` names; the machine
    /// reads it straight into `ui.morph.position`), snapped to whole
    /// logical pixels: `frame.position + delta` rounds to the nearest
    /// whole number, drag positioning quantizing to the pixel grid while
    /// the floats stay floats (whole-valued `360.0`, never `360.4`). The
    /// client painted the gesture provisionally (`set_gesture_pan`), so this one commit is the
    /// whole drag's semantic payload — nothing streamed mid-gesture, the
    /// pan's shape. A zero-delta release commits nothing: a press-and-
    /// release on the handle is a click, not a move (the no-op resize
    /// precedent).
    ///
    /// The pure-local resize gesture's commit (ADR-0074) takes the release
    /// when the grab itself carries edge bands — the grabber being the
    /// select-mode ring: one `resized` event, the ring's new rect in its
    /// parent's coordinates, the moving edges snapped to whole numbers and
    /// floored (no flip; the delivery insets the stroke to get the frame).
    /// The ring never captures `moved`, so the two commits cannot both
    /// fire.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn pointer_up(&mut self, world: Point) {
        let Some(grab) = self.grab else {
            if let Some(flat) = self.hit_test(world, "ui.event.pointer.up") {
                let flats = self.flatten();
                let frame = self.frame_origin(&flats, flat.id);
                self.events.push(Event {
                    section: flat.id,
                    kind: EventKind::PointerUp(Point::new(world.x - frame.x, world.y - frame.y)),
                });
            }
            self.pointer = world;
            self.note_pressed();
            return;
        };
        self.grab = None;
        if self.band_grab.take().is_some() {
            // The marquee band release (ADR-0314): one Selected commit in
            // root coordinates, snapped to whole logical pixels; shift is
            // gesture-time context captured on this release.
            self.set_gesture_band(None);
            let a = self.grab_press;
            let b = world;
            let x1 = a.x.min(b.x).round();
            let y1 = a.y.min(b.y).round();
            let x2 = a.x.max(b.x).round();
            let y2 = a.y.max(b.y).round();
            self.events.push(Event {
                section: grab,
                kind: EventKind::Selected {
                    rect: Rect::new(x1, y1, x2 - x1, y2 - y1),
                    extend: self.shift,
                },
            });
            self.pointer = world;
            self.note_pressed();
            return;
        }
        // The tear-off grab resolves at the release: take it before any
        // early return so a vanished grabber still clears the state.
        let tear = self.tear_grab.take();
        // The pressed form dies with the grab (ADR-0139): the release ends
        // the gesture — the hilite lifts exactly here, before any commit
        // render, the classic TrackControl posture.
        if self.pressed_subject.take().is_some() {
            if let Some(band) = self.painted_pressed.take() {
                self.note_dirty(band);
            }
        }
        self.pointer = world;
        let flats = self.flatten();
        let Some(flat) = flats.iter().find(|f| f.id == grab) else {
            // the grabber is gone (DeleteSection clears the grab first —
            // this arm is unreachable through apply; defensive)
            return;
        };
        // The up and the click it may commit carry the owning frame's
        // frame-local point (ADR-0111) — the grabber is addressed as the
        // stream's owner, the payload translated like every delivery.
        let frame = self.frame_origin(&flats, grab);
        let local = Point::new(world.x - frame.x, world.y - frame.y);
        self.events.push(Event {
            section: grab,
            kind: if self.shift {
                EventKind::PointerUpShift(local)
            } else {
                EventKind::PointerUp(local)
            },
        });
        // The slide gesture's commit (ADR-0176): one `ui.event.slid` when the
        // released thumb names a value other than the one it showed at the
        // press — the zero-delta rule. No move commit, no click commit; the
        // ghost holds until the client clears it at the commit's batch.
        if let Some(sg) = self.slider_grab.take() {
            let value = slider_value(sg.left, sg.min, sg.max, sg.width);
            if value != sg.initial {
                let tag = self.sections.get(&sg.grab).and_then(|s| s.tag.clone());
                self.events.push(Event {
                    section: sg.grab,
                    kind: EventKind::Slid { value, tag },
                });
            } else {
                // A zero-delta release commits nothing, so no commit render
                // will arrive to clear the ghost: lift it here (the scene's
                // thumb already shows the value, so the ghost was a no-op or
                // a same-value jitter).
                self.set_gesture_rect(sg.thumb, Rect::new(0.0, 0.0, 0.0, 0.0));
            }
            return;
        }
        // The scroll thumb scrub's release (ADR-0317): one scrolled commit
        // addressed to the armed target when the offset changed; unchanged
        // releases commit nothing and clear the provisional ghost here.
        if let Some(tg) = self.thumb_grab.take() {
            if tg.offset != tg.initial {
                self.events.push(Event {
                    section: tg.target,
                    kind: EventKind::Scrolled(tg.offset),
                });
            } else {
                self.set_gesture_scroll(tg.target, Point::default());
                self.set_gesture_thumb_offset(tg.thumb, Point::default());
            }
            return;
        }
        let delta = Point::new(world.x - self.grab_press.x, world.y - self.grab_press.y);
        // The tear-off release (ADR-0141, amended by ADR-0273): the tear
        // owns the grab's release — one `ui.event.torn` commit on a
        // non-zero-delta release, the release point in root coordinates
        // rounded to the whole logical pixel (drag positioning quantizes,
        // the floats staying floats; the spawn the driver writes reads the
        // payload straight in). No move commit and no click commit on a
        // moved release: the stamped section tore out of its frame. A
        // zero-delta release (a click press on the stamped section) now
        // delivers the grabber-addressed click when the grabber captures
        // `ui.event.click` — the ADR-0251 body release-inside precedent
        // generalized — so drag-stamping a clickable cell preserves its
        // click; a stamped section capturing nothing still commits nothing
        // (the table cells' posture). The ghost holds until the commit's
        // authoritative render lands (the move commit's `commitPending`
        // shape).
        if tear == Some(grab) {
            if delta != Point::default() {
                // The ghost's top-left: the tear-off outline's root rect at
                // the release (ADR-0278) — the spawn rect anchored around
                // the press point, translated by the pointer delta, rounded
                // to whole logical pixels. The spawn reads it so the new
                // morph lands exactly where the outline showed.
                let corner = self
                    .outline_geometry(
                        grab,
                        Point::new(world.x - self.grab_press.x, world.y - self.grab_press.y),
                    )
                    .map(|(x, y, _, _)| Point::new(x.round(), y.round()))
                    .unwrap_or_else(|| Point::new(world.x.round(), world.y.round()));
                self.events.push(Event {
                    section: grab,
                    kind: EventKind::Torn {
                        at: Point::new(world.x.round(), world.y.round()),
                        corner,
                    },
                });
            } else if flat.bounds.contains(world.x, world.y)
                && self
                    .sections
                    .get(&grab)
                    .is_some_and(|s| s.captures("ui.event.click"))
            {
                // The zero-delta tear click (ADR-0273): grabber-addressed
                // (no subtree retarget), tag off the grabber, frame-local
                // payload like every click.
                let tag = self.sections.get(&grab).and_then(|s| s.tag.clone());
                self.events.push(Event {
                    section: grab,
                    kind: EventKind::Click { at: local, tag },
                });
            }
            return;
        }
        // The move gesture's opt-in (ADR-0061 decision 1, amended by
        // ADR-0070 decision 4): the grabber capturing `ui.event.moved` —
        // the grip's grabber-exact reading — or its drag frame capturing
        // it (select mode opts plane-child frames in; a press on a view
        // section inside a board morph grabs the inner section, and the
        // modal drag is the morph's). Browse mode is unchanged: frames
        // never carry `moved` there (the union skip stands).
        let frame = self.drag_frame(&flats, grab);
        let moved_opt_in = self
            .sections
            .get(&grab)
            .is_some_and(|s| s.captures("ui.event.moved"))
            || frame.is_some_and(|f| {
                self.sections
                    .get(&f)
                    .is_some_and(|s| s.captures("ui.event.moved"))
            });
        if let Some(edges) = self.grab_edges.take() {
            // The resize commit (ADR-0074): one `resized` event — the ring's
            // new rect in its parent's coordinates, the delivery insetting
            // the stroke to get the frame. The anchored edges stay exact;
            // the moving edges carry the delta, snapped to whole numbers
            // (drag positioning quantizes to the pixel grid, the floats
            // staying floats) and clamped against the 1×1 frame floor in
            // ring space — no flip, the moving edge giving way. A zero-delta
            // release commits nothing: a press on the ring is a select, not
            // a resize (the no-op move precedent).
            if delta != Point::default() {
                if let Some(ring) = self.sections.get(&grab) {
                    // The commit's geometry is the ring's PARENT-RELATIVE
                    // rect (ADR-0074's payload contract; the machine reads
                    // it through the stroke inset straight into the frame's
                    // stored geometry): the section's own position anchors
                    // it, so a panned plane or an embed's nested plane — any
                    // ancestor translation — cancels out exactly. The
                    // anchored edges stay exact; the moving edges carry the
                    // delta, snapped to whole numbers (drag positioning
                    // quantizes to the pixel grid, the floats staying
                    // floats) and clamped against the 1×1 frame floor in
                    // ring space — no flip, the moving edge giving way. A
                    // zero-delta release commits nothing: a press on the
                    // ring is a select, not a resize (the no-op move
                    // precedent).
                    let (mut x1, mut y1) = (ring.position.x, ring.position.y);
                    let (mut x2, mut y2) =
                        (ring.position.x + ring.size.w, ring.position.y + ring.size.h);
                    if edges.left {
                        x1 = (x1 + delta.x).round();
                    }
                    if edges.right {
                        x2 = (x2 + delta.x).round();
                    }
                    if edges.top {
                        y1 = (y1 + delta.y).round();
                    }
                    if edges.bottom {
                        y2 = (y2 + delta.y).round();
                    }
                    if x2 - x1 < RESIZE_RING_MIN {
                        if edges.right {
                            x2 = x1 + RESIZE_RING_MIN;
                        } else {
                            x1 = x2 - RESIZE_RING_MIN;
                        }
                    }
                    if y2 - y1 < RESIZE_RING_MIN {
                        if edges.bottom {
                            y2 = y1 + RESIZE_RING_MIN;
                        } else {
                            y1 = y2 - RESIZE_RING_MIN;
                        }
                    }
                    self.events.push(Event {
                        section: grab,
                        kind: EventKind::Resized(Rect::new(x1, y1, x2 - x1, y2 - y1)),
                    });
                }
            }
        } else if delta != Point::default() && moved_opt_in {
            if let Some(frame) = frame {
                if let Some(frame_section) = self.sections.get(&frame) {
                    // The snap (ADR-0061's commit, amended): the payload
                    // rounds `frame.position + delta` to the nearest whole
                    // logical pixel — fractional pointer coordinates land
                    // whole-valued floats, so every drag places the morph
                    // on the pixel grid. The provisional outline rounds the
                    // same sum at paint, the ghost always previewing the
                    // exact position this commit writes.
                    let moved = Point::new(
                        (frame_section.position.x + delta.x).round(),
                        (frame_section.position.y + delta.y).round(),
                    );
                    self.events.push(Event {
                        section: grab,
                        kind: EventKind::Moved(moved),
                    });
                }
            }
        }
        // A moved-gesture grabber (the window bar, ADR-0250/0315) clicks
        // only on a zero-delta non-shift release: its click is the
        // multi-selection collapse, and a drag or a shift toggle must not
        // collapse the set after moving/toggling it.
        let moved_grab_click = !moved_opt_in || (delta == Point::default() && !self.shift);
        if flat.bounds.contains(world.x, world.y)
            && moved_grab_click
            && self
                .sections
                .get(&grab)
                .is_some_and(|s| s.captures("ui.event.click"))
        {
            // The click commit's retarget (ADR-0127): the click addresses
            // the deepest click-capturing section within the grabber's
            // subtree that contains the release point — the press hit-test's
            // own scan restricted to the subtree, reading the release-time
            // flatten so a button that moved between press and release is
            // found where it now paints. No deeper target (a captureless
            // disabled button's area, the frame's own empty areas): the
            // grabber, exactly the pre-retarget behavior. The tag (ADR-0126)
            // rides off the target; the payload stays frame-local
            // (ADR-0111) — the target's owning frame is the grabber's own,
            // so `local` already names it.
            let target = self.retarget_click(&flats, grab, world);
            let tag = self.sections.get(&target).and_then(|s| s.tag.clone());
            self.events.push(Event {
                section: target,
                kind: EventKind::Click { at: local, tag },
            });
        }
    }

    /// The click commit's re-resolution (ADR-0127): the deepest
    /// click-capturing section within `grabber`'s subtree whose bounds
    /// contain `world` — the press hit-test's own rule (reverse paint
    /// order, ancestor clip, capture set, the ring's band rule) restricted
    /// to the grabber's descendants — falling back to the grabber itself
    /// when the subtree holds no such section containing the point.
    /// `flats` is the release's flatten, the walk the delivery already
    /// paid for; the release-time tree is what the scan reads.
    fn retarget_click(&self, flats: &[FlatSection], grabber: Id, world: Point) -> Id {
        flats
            .iter()
            .rev()
            .find(|f| {
                subtree_holds(flats, f.id, grabber)
                    && f.ancestor_clip.contains(world.x, world.y)
                    && f.bounds.contains(world.x, world.y)
                    && self
                        .sections
                        .get(&f.id)
                        .is_some_and(|s| s.captures("ui.event.click"))
            })
            .map(|f| f.id)
            .unwrap_or(grabber)
    }

    /// The pressed chrome's subject (ADR-0139): during a live grab, the
    /// section a release at the current pointer position would click — the
    /// retarget walk's own scan, minus the grabber fallback (a pointer
    /// outside every candidate inverts nothing) — provided it stamps the
    /// press prop. The subject is the live tree read at the live pointer:
    /// moving off the stamped section un-inverts it, moving back re-inverts
    /// it, the TrackControl posture; a grab that may commit a move (the
    /// select-mode morph drag — the drag frame's `moved` opt-in) silences
    /// the rule entirely, a press that begins a drag is not a click press.
    /// `flats` is the caller's flatten, the walk the paint already paid for.
    fn pressed_subject_with(&self, flats: &[FlatSection]) -> Option<Id> {
        let grab = self.grab?;
        // A tear-off grab is not a click press either (ADR-0141): the
        // stamped section tears, the hilite stays silent — the move-drag
        // decline's posture, the classification beating the click.
        if self.tear_grab.is_some() || self.move_drag_frame_with(flats, grab).is_some() {
            return None;
        }
        let target = flats
            .iter()
            .rev()
            .find(|f| {
                subtree_holds(flats, f.id, grab)
                    && f.ancestor_clip.contains(self.pointer.x, self.pointer.y)
                    && f.bounds.contains(self.pointer.x, self.pointer.y)
                    && self
                        .sections
                        .get(&f.id)
                        .is_some_and(|s| s.captures("ui.event.click"))
            })?
            .id;
        self.sections
            .get(&target)
            .is_some_and(|s| s.pressed.is_some())
            .then_some(target)
    }

    /// The pressed subject at the current cache state — the query the dirty
    /// bookkeeping and the paint path share (each pays its own flatten,
    /// quiet: the paint's own walk re-reports everything the flatten would
    /// warn about, so the query would double every diagnostic).
    fn pressed_subject(&mut self) -> Option<Id> {
        let flats = self.flatten_quiet();
        self.pressed_subject_with(&flats)
    }

    /// The flatten with its diagnostics suppressed: a caller that walks the
    /// same tree afterward (the paint, the event paths' existing flattens)
    /// re-reports every missing section and cycle itself, so this query's
    /// flatten would only double the warnings.
    fn flatten_quiet(&mut self) -> Vec<FlatSection> {
        let before = self.warnings.len();
        let flats = self.flatten();
        self.warnings.truncate(before);
        flats
    }

    /// The pressed subject's paint band, pan-aware (the paint translates
    /// with any ancestor's provisional pan; the erase band must follow).
    fn pressed_band(&self, id: Id) -> Option<raster::PlaneRect> {
        let mut band = self.absolute_bounds(id)?;
        let pan = self.gesture_pan_sum(id);
        band.x0 += pan.x;
        band.y0 += pan.y;
        band.x1 += pan.x;
        band.y1 += pan.y;
        Some(band)
    }

    /// Sets the playhead's phase (ADR-0183/0185) — the browser's computed
    /// song-frame position, a paint-time parameter. The old bar erases and
    /// the new one paints: both bands note dirty (the overlay forms'
    /// discipline, ADR-0097). Non-finite phases read as `None` (the pans'
    /// NaN guard — the phase is client arithmetic, trusted only while
    /// finite).
    #[cfg_attr(not(test), allow(dead_code))] // the JS compositor's per-frame call
    pub fn set_playhead_phase(&mut self, phase: Option<f64>) {
        let phase = phase.filter(|p| p.is_finite());
        if self.playhead_phase == phase {
            return;
        }
        for band in self.playhead_bands(self.playhead_phase) {
            self.note_dirty(band);
        }
        self.playhead_phase = phase;
        for band in self.playhead_bands(self.playhead_phase) {
            self.note_dirty(band);
        }
    }

    #[cfg(test)]
    /// The painted phase, for the tests.
    pub fn playhead_phase(&self) -> Option<f64> {
        self.playhead_phase
    }

    /// Sets the paint clock for the declared ephemeral step phases
    /// (ADR-0225, ADR-0233) — the browser's current time in milliseconds plus
    /// its reduced-motion preference, paint-time parameters exactly like the
    /// playhead's phase. First sight of a section's new step nonce latches the
    /// clock; a changed visible step notes the section's band dirty so the
    /// incremental blit follows the frame change (the playhead's moved-bands
    /// discipline). `now = None` is the static posture (the golden/reference
    /// path: the final frame for clamp steps, the resting frame for wrap
    /// steps); non-finite times read as `None`.
    #[cfg_attr(not(test), allow(dead_code))] // the JS compositor's per-frame call
    pub fn set_step_phase(&mut self, now: Option<f64>, reduced: bool) {
        self.step_clock = now.filter(|n| n.is_finite());
        self.step_reduced = reduced;
        self.refresh_steps();
        self.refresh_cycles();
    }

    #[cfg(test)]
    /// The visible step index for a section, for the tests.
    pub fn step_index(&self, id: Id) -> Option<i64> {
        self.step_indices.get(&id).copied()
    }

    #[cfg(test)]
    /// The active palette cycle phase for a section, for the tests.
    pub fn cycle_phase(&self, id: Id) -> Option<i64> {
        self.cycle_phases.get(&id).copied()
    }

    /// The static posture's step index for a declaration (ADR-0225,
    /// ADR-0233): the final frame for clamp mode, the resting frame (default
    /// 0, clamped to the frame list) for wrap mode.
    fn static_step_index(step: &Step) -> i64 {
        let last = step.steps.max(1) - 1;
        match step.wrap {
            Some(rest) => rest.clamp(0, last),
            None => last,
        }
    }

    /// Whether any step-stamped section still has frames to play at the
    /// current paint clock — the browser's rAF loop gate (ADR-0225,
    /// ADR-0233). False for the static path (no clock), reduced motion, and
    /// every clamp section at its last frame; a wrap step keeps the loop
    /// alive while it has more than one frame.
    #[cfg_attr(not(test), allow(dead_code))] // the JS compositor's per-frame call
    pub fn step_stepping(&mut self) -> bool {
        if self.step_clock.is_none() || self.step_reduced {
            return false;
        }
        self.refresh_steps();
        self.refresh_cycles();
        let ids: Vec<(Id, Step)> = self
            .sections
            .iter()
            .filter_map(|(id, s)| s.step.map(|step| (*id, step)))
            .collect();
        let step_active = ids.iter().any(|(id, step)| match step.wrap {
            Some(_) => step.steps > 1,
            None => {
                let last = step.steps.max(1) - 1;
                self.step_indices.get(id).copied().unwrap_or(last) < last
            }
        });
        let cycle_active = self
            .sections
            .values()
            .any(|s| s.cycle.is_some_and(|c| c.run.clamp(1, THEME_SLOTS) > 1));
        step_active || cycle_active
    }

    /// Recomputes every step-stamped section's visible index from the paint
    /// clock and its latch (ADR-0225, ADR-0233), noting the section's band
    /// dirty when the visible frame changed. Latches are per section id and
    /// nonce: a first paint of a new nonce starts the clock, a re-render with
    /// the same nonce keeps it, and a changed/removed step prop prunes the
    /// old entry. Clamp steps settle on the final frame; wrap steps cycle
    /// forever on the same latched clock.
    fn refresh_steps(&mut self) {
        let entries: Vec<(Id, Step)> = self
            .sections
            .iter()
            .filter_map(|(id, s)| s.step.map(|step| (*id, step)))
            .collect();
        let now = self.step_clock;
        let reduced = self.step_reduced;
        let mut keep = HashSet::with_capacity(entries.len());
        for (id, step) in entries {
            keep.insert(id);
            let new = match now {
                Some(now) => {
                    let t0 = match self.step_latches.get(&id) {
                        Some((nonce, t0)) if *nonce == step.nonce => *t0,
                        _ => {
                            self.step_latches.insert(id, (step.nonce, now));
                            now
                        }
                    };
                    if reduced {
                        Self::static_step_index(&step)
                    } else {
                        let dur = step.duration_ms.max(1) as f64;
                        let elapsed = (now - t0).max(0.0);
                        let tick = (elapsed / dur).floor() as i64;
                        match step.wrap {
                            Some(_) => {
                                let steps = step.steps.max(1);
                                tick.rem_euclid(steps)
                            }
                            None => tick.clamp(0, step.steps.max(1) - 1),
                        }
                    }
                }
                None => Self::static_step_index(&step),
            };
            let old = self.step_indices.insert(id, new);
            if old != Some(new) {
                if let Some(band) = self.step_band(id) {
                    self.note_dirty(band);
                }
            }
        }
        self.step_latches.retain(|id, _| keep.contains(id));
        self.step_indices.retain(|id, _| keep.contains(id));
    }

    /// Recomputes every cycle-stamped section's palette phase from the paint
    /// clock and its per-section latch (ADR-0234), noting the section's band
    /// dirty when the phase changed. A cycle has no nonce: the first paint
    /// latches the clock per section id, later paints keep it, and a
    /// changed/removed cycle prop prunes the entry. Reduced motion and the
    /// static path paint phase 0 (the origin mapping).
    fn refresh_cycles(&mut self) {
        let entries: Vec<(Id, Cycle)> = self
            .sections
            .iter()
            .filter_map(|(id, s)| s.cycle.map(|cycle| (*id, cycle)))
            .collect();
        let now = self.step_clock;
        let reduced = self.step_reduced;
        let mut keep = HashSet::with_capacity(entries.len());
        for (id, cycle) in entries {
            keep.insert(id);
            let new = match now {
                Some(now) => {
                    let t0 = *self.cycle_latches.entry(id).or_insert(now);
                    if reduced {
                        0
                    } else {
                        let dur = cycle.period_ms.max(1) as f64;
                        let elapsed = (now - t0).max(0.0);
                        let run = cycle.run.clamp(1, THEME_SLOTS);
                        ((elapsed / dur).floor() as i64).rem_euclid(run)
                    }
                }
                None => 0,
            };
            let old = self.cycle_phases.insert(id, new);
            if old != Some(new) {
                if let Some(band) = self.step_band(id) {
                    self.note_dirty(band);
                }
            }
        }
        self.cycle_latches.retain(|id, _| keep.contains(id));
        self.cycle_phases.retain(|id, _| keep.contains(id));
    }

    /// A step-stamped section's paint band (pan-aware, like the playhead's
    /// bars): the whole section, since a frame change swaps its child
    /// content within the section's own bounds.
    fn step_band(&self, id: Id) -> Option<raster::PlaneRect> {
        let abs = self.absolute_bounds(id)?;
        let pan = self.gesture_pan_sum(id);
        Some(raster::PlaneRect {
            x0: abs.x0 + pan.x,
            y0: abs.y0 + pan.y,
            x1: abs.x1 + pan.x,
            y1: abs.y1 + pan.y,
        })
    }

    /// Which child section of a step-stamped container is the visible frame
    /// (ADR-0225): the section's child sections are its frames in order, the
    /// current step index clamped at the last child. `None` when the section
    /// carries no step prop (paint every child as usual) or has no children.
    fn step_child_index(&self, section: &Section) -> Option<usize> {
        let step = section.step?;
        if section.children.is_empty() {
            return None;
        }
        let idx = self
            .step_indices
            .get(&section.id)
            .copied()
            .unwrap_or_else(|| Self::static_step_index(&step));
        let idx = idx.clamp(0, step.steps.saturating_sub(1).max(0));
        Some((idx as usize).min(section.children.len() - 1))
    }

    /// The playhead bars' bands at a given phase — every section carrying a
    /// `ui.section.playhead` prop, at `phase / frames` across its own width,
    /// translated by its root position and any ancestor pan.
    fn playhead_bands(&self, phase: Option<f64>) -> Vec<raster::PlaneRect> {
        let mut out = Vec::new();
        for section in self.sections.values() {
            let Some(ph) = section.playhead else { continue };
            if let Some(band) = self.playhead_band(section, ph, phase) {
                out.push(band);
            }
        }
        out
    }

    fn playhead_band(
        &self,
        section: &Section,
        ph: Playhead,
        phase: Option<f64>,
    ) -> Option<raster::PlaneRect> {
        let w = section.size.w;
        if !(w >= 1.0) {
            return None;
        }
        let abs = self.absolute_bounds(section.id)?;
        let pan = self.gesture_pan_sum(section.id);
        let frames = ph.frames.max(1) as f64;
        let frame = phase
            .map(|p| p.clamp(0.0, frames))
            .unwrap_or(ph.origin as f64);
        let x = (frame / frames * w).round().clamp(0.0, w - 1.0);
        Some(raster::PlaneRect {
            x0: abs.x0 + pan.x + x,
            y0: abs.y0 + pan.y,
            x1: abs.x0 + pan.x + x + 1.0,
            y1: abs.y0 + pan.y + section.size.h,
        })
    }

    /// Re-resolves the pressed subject (ADR-0139), noting the erase and
    /// paint bands when it changed — the TrackControl transition points:
    /// press (the subject appears), grabbed move (it follows the pointer),
    /// release (it dies with the grab). The erase band is the last paint's
    /// record, so a subject that never painted erases nothing.
    fn note_pressed(&mut self) {
        let new = self.pressed_subject();
        if new == self.pressed_subject {
            return;
        }
        if let Some(band) = self.painted_pressed {
            self.note_dirty(band);
        }
        if let Some(id) = new {
            if let Some(band) = self.pressed_band(id) {
                self.note_dirty(band);
            }
        }
        self.pressed_subject = new;
    }

    /// Delivers a keyboard event to the focused section — iff it captures
    /// `ui.event.key`; otherwise the key is dropped. Dropped is a normal
    /// outcome: no climb, no fallback (ADR-0052 decision 4). Focus itself
    /// moves only via [`Message::SetFocus`].
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn key(&mut self, text: &str, mods: &[&str]) {
        let Some(id) = self.focus else { return };
        let Some(section) = self.sections.get(&id) else {
            return;
        };
        if section.captures("ui.event.key") {
            self.events.push(Event {
                section: id,
                kind: EventKind::Key {
                    text: text.to_string(),
                    mods: mods.iter().map(|m| m.to_string()).collect(),
                },
            });
        }
    }

    /// Delivers a text event to the focused section — iff it captures
    /// `ui.event.text`; otherwise dropped, the key routing's shape (ADR-0249).
    /// Paste ingress only in v1; the browser normalizes newlines before
    /// calling this.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn text(&mut self, text: &str) {
        let Some(id) = self.focus else { return };
        let Some(section) = self.sections.get(&id) else {
            return;
        };
        if section.captures("ui.event.text") {
            self.events.push(Event {
                section: id,
                kind: EventKind::Text(text.to_string()),
            });
        }
    }

    /// Delivers a pointer move at `world`. View-mediated gesture input
    /// (ADR-0053 decision 2): under a grab, addressed to the grabber without
    /// re-hit-testing — the grab owns the stream — with the point translated
    /// into the grabber's owning frame's frame-local coordinates (ADR-0111),
    /// and gated on the grabber capturing `ui.event.pointer.move`, so a
    /// plain button that never asked for moves is not flooded with them. Coalescing (decision 3): a pending
    /// undelivered move to the same section is replaced *in its queue
    /// position* — moves are absolute, an older pending move is redundant,
    /// and order relative to interleaved keys is preserved; at most one
    /// pending move per section exists under the rule. Without a grab the
    /// move drops: hover tracking stays deferred (cursor styling is 7.7),
    /// and the capture member's non-grab reading joins when hover does.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    /// The move gesture's drag frame (ADR-0061): the grabbed section's
    /// ancestor that the gesture translates — the morph frame, ADR-0054's
    /// "the unit the driver moves on a geometry change". Structural, not
    /// tabulated: the frame is the section on the grabber's ancestor chain
    /// whose parent is the scene root OR a plane — a section capturing
    /// `ui.event.scrolled`, the pan gesture's opt-in, which only the
    /// machinery's planes carry (the base plane and, since ADR-0104's
    /// recursion, every nested plane). Chrome presses name the frame
    /// directly; board presses climb to the plane and step back down; a
    /// press inside an embed climbs to the nested plane and names the
    /// sub-frame — the sub-board's morphs drag within their plane, and the
    /// embed frame itself (parent = the base plane) drags as the window it
    /// is. `flats` is the gesture release's flatten — the walk the delivery
    /// already paid for.
    fn drag_frame(&self, flats: &[FlatSection], grabber: Id) -> Option<Id> {
        let mut chain = vec![grabber];
        loop {
            let Some(&cur) = chain.last() else {
                return None;
            };
            match flats.iter().find(|f| f.id == cur).and_then(|f| f.parent) {
                Some(parent) => chain.push(parent),
                None => break,
            }
        }
        let root = *chain.last()?;
        // The frame boundary: the first chain element (grabber outward)
        // whose parent is the root or a plane. Never the root itself —
        // chain[i+1] indexes the parent.
        for i in 0..chain.len().saturating_sub(1) {
            let parent = chain[i + 1];
            let is_boundary = parent == root
                || self
                    .sections
                    .get(&parent)
                    .is_some_and(|p| p.captures("ui.event.scrolled"));
            if is_boundary {
                let boundary = chain[i];
                // The machinery bar is the sibling immediately before the
                // frame; a grab on the bar names its paired frame, so the
                // move commit stays frame-anchored (ADR-0250). Frames no
                // longer capture moved themselves, so a boundary section
                // capturing it directly is the bar.
                if self
                    .sections
                    .get(&boundary)
                    .is_some_and(|s| s.captures_directly("ui.event.moved"))
                {
                    if let Some(frame) = self.next_sibling(boundary) {
                        return Some(frame);
                    }
                }
                return Some(boundary);
            }
        }
        None
    }

    /// The owning frame's origin for a delivered event's payload
    /// (ADR-0111): the first ancestor-or-self of `id` whose parent is the
    /// scene root or a plane — a section capturing `ui.event.scrolled` —
    /// the same structural boundary [`Self::drag_frame`] walks for the
    /// gestures, so a view section inside a morph frame names the frame, a
    /// plane child names itself, a direct child of the root names itself,
    /// and a press inside an embed names the sub-frame. The delivered
    /// point payloads subtract this origin: one space, one contract —
    /// frame-local — wherever the hit-test's winner sits in the tree.
    fn frame_origin(&self, flats: &[FlatSection], id: Id) -> Point {
        let mut cur = id;
        loop {
            let Some(flat) = flats.iter().find(|f| f.id == cur) else {
                return Point::default(); // not in the flatten: the default origin
            };
            match flat.parent {
                // the winner is the scene root itself: its own frame
                None => return flat.origin,
                Some(parent) => {
                    let parent_is_root = flats
                        .iter()
                        .find(|f| f.id == parent)
                        .is_none_or(|f| f.parent.is_none());
                    let parent_is_plane = self
                        .sections
                        .get(&parent)
                        .is_some_and(|p| p.captures("ui.event.scrolled"));
                    if parent_is_root || parent_is_plane {
                        return flat.origin;
                    }
                    cur = parent;
                }
            }
        }
    }

    /// The public entry the window bindings use: the drag frame for a
    /// grabbed section (the query pays its own flatten).
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn gesture_frame(&mut self, id: Id) -> Option<Id> {
        let flats = self.flatten();
        self.drag_frame(&flats, id)
    }

    /// The press's move-gesture opt-in, generalized (ADR-0070 decision 4's
    /// amendment of ADR-0061 decision 1): the drag frame when the grabbed
    /// section itself captures `ui.event.moved` (the grip — grabber-exact)
    /// or when its drag frame captures it (select mode opts plane-child
    /// frames in, and a press on a view section inside the morph grabs the
    /// inner section). None — no drag begins — otherwise.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn move_drag_frame(&mut self, id: Id) -> Option<Id> {
        let flats = self.flatten();
        self.move_drag_frame_with(&flats, id)
    }

    /// [`Self::move_drag_frame`] over a caller-supplied flatten — the walk
    /// a paint or subject resolution shares (ADR-0139's decline reads it
    /// beside its own subtree scan).
    fn move_drag_frame_with(&self, flats: &[FlatSection], id: Id) -> Option<Id> {
        if self
            .sections
            .get(&id)
            .is_some_and(|s| s.captures("ui.event.moved"))
        {
            return self.drag_frame(flats, id);
        }
        let frame = self.drag_frame(flats, id)?;
        self.sections
            .get(&frame)
            .is_some_and(|s| s.captures("ui.event.moved"))
            .then_some(frame)
    }

    /// The press's tear-off classification (ADR-0141): the grabbed section
    /// itself stamping the `ui.section.drag` prop — the tear-off drag's
    /// subject (the outline ghost paints its bounds, the release commits
    /// `ui.event.torn` under its address). None — not a tear press —
    /// otherwise. The classification beats the move gesture's: the window
    /// bindings ask this first, and the compositor's own `pointer_up`
    /// gives the release to the tear.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn tear_frame(&mut self, id: Id) -> Option<Id> {
        self.sections.get(&id).is_some_and(|s| s.drag).then_some(id)
    }

    /// The press's slide classification (ADR-0176): the grabbed section
    /// carrying the slider prop — the gesture's subject, and the thumb
    /// section it ghosts is the first child section (the component's own
    /// structural rule). None — not a slide press — otherwise. The gesture
    /// itself is compositor-owned: the press jumps the thumb, moves ghost
    /// it, and the release commits `ui.event.slid`.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn slider_frame(&mut self, id: Id) -> Option<Id> {
        if self.sections.get(&id).is_some_and(|s| s.slider.is_some()) {
            self.sections
                .get(&id)
                .and_then(|s| s.children.first().copied())
                .filter(|thumb| self.sections.contains_key(thumb))
        } else {
            None
        }
    }

    /// The press's resize opt-in (ADR-0074): the grabber itself capturing
    /// `ui.event.resized` — the select-mode ring. The walk names the ring
    /// itself (a plane/root child: the plane case hands back the first
    /// chain element), so the returned id is both the commit's gesture
    /// subject and the ghost's target. None — not a resize press —
    /// otherwise.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn resize_frame(&mut self, id: Id) -> Option<Id> {
        if self
            .sections
            .get(&id)
            .is_some_and(|s| s.captures_directly("ui.event.resized"))
        {
            return self.gesture_frame(id);
        }
        None
    }

    /// The resize ring paired to a frame (ADR-0074): the frame's next
    /// sibling in paint order when that sibling itself captures
    /// `ui.event.resized` — the assembly interleaves each ring immediately
    /// after its frame, so the pairing is structural. None when the frame
    /// is not windowed (no ring).
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn ring_for_frame(&mut self, id: Id) -> Option<Id> {
        let flats = self.flatten();
        let flat = flats.iter().find(|f| f.id == id)?;
        let parent = flat.parent?;
        let section = self.sections.get(&parent)?;
        let idx = section.children.iter().position(|c| *c == id)?;
        let ring = *section.children.get(idx + 1)?;
        self.sections
            .get(&ring)
            .is_some_and(|s| s.captures_directly("ui.event.resized"))
            .then_some(ring)
    }

    /// The window bar paired to a frame (ADR-0250): the frame's previous
    /// sibling in paint order when that sibling captures `ui.event.moved`
    /// and `ui.event.pointer.down` directly — the assembly interleaves each
    /// bar immediately before its frame. Structural, mirroring
    /// [`Self::ring_for_frame`].
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn bar_for_frame(&mut self, id: Id) -> Option<Id> {
        self.bar_for_frame_of(id)
    }

    fn bar_for_frame_of(&self, frame: Id) -> Option<Id> {
        let bar = self.prev_sibling(frame)?;
        self.sections
            .get(&bar)
            .is_some_and(|s| {
                s.captures_directly("ui.event.moved")
                    && s.captures_directly("ui.event.pointer.down")
            })
            .then_some(bar)
    }

    /// The bar paired to a ring's frame: the ring's previous sibling is the
    /// frame; that frame's previous sibling, when it captures moved, is the
    /// bar. The client's resize ghost uses it to move and stretch the bar
    /// with the ring.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn bar_for_ring(&mut self, ring: Id) -> Option<Id> {
        let frame = self.prev_sibling(ring)?;
        self.bar_for_frame_of(frame)
    }

    fn prev_sibling(&self, id: Id) -> Option<Id> {
        let parent = self.sections.values().find(|p| p.children.contains(&id))?;
        let idx = parent.children.iter().position(|c| *c == id)?;
        if idx == 0 {
            None
        } else {
            Some(parent.children[idx - 1])
        }
    }

    fn next_sibling(&self, id: Id) -> Option<Id> {
        let parent = self.sections.values().find(|p| p.children.contains(&id))?;
        let idx = parent.children.iter().position(|c| *c == id)?;
        parent.children.get(idx + 1).copied()
    }

    /// Whether a section captures an event kind (or the wildcard
    /// `ui.event.any`). The client's gesture engine reads it off the
    /// press's hit — the pure-local move gesture's opt-in is the grabber
    /// capturing `ui.event.moved` (ADR-0061).
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn captures(&self, id: Id, kind: &str) -> bool {
        self.sections.get(&id).is_some_and(|s| s.captures(kind))
    }

    pub fn pointer_move(&mut self, world: Point) {
        let Some(grab) = self.grab else {
            return;
        };
        if self.band_grab.is_some() {
            let a = self.grab_press;
            let x1 = a.x.min(world.x);
            let y1 = a.y.min(world.y);
            let x2 = a.x.max(world.x);
            let y2 = a.y.max(world.y);
            self.pointer = world;
            self.set_gesture_band(Some(Rect::new(x1, y1, x2 - x1, y2 - y1)));
            return;
        }
        // The tear-off gesture is pure-local (ADR-0141, amended by
        // ADR-0273): the browser paints the provisional ghost and the
        // machine sees nothing mid-gesture — the release commits one
        // `ui.event.torn` (or, on a zero-delta release, its synthesized
        // click). The grabber's capture set is deliberately not consulted:
        // a drag-stamped cell that also captures `ui.event.pointer.move`
        // for text-selection dragging in browse mode still tears under a
        // select-mode drag, and streaming moves to its view during the
        // tear would deliver, render, and mutate the draft per pointer
        // sample — queueing behind the release so the drop appears to take
        // seconds to register.
        if self.tear_grab.is_some() {
            self.pointer = world;
            return;
        }
        // The pressed chrome's live tracking (ADR-0139): the subject
        // re-resolves at every grabbed move, regardless of the grabber's
        // capture set — a click-only button's frame never asked for move
        // deliveries, and the hilite still follows the cursor (the
        // TrackControl posture). Capture-gated delivery is unchanged below.
        self.pointer = world;
        self.note_pressed();
        // The scroll thumb scrub (ADR-0317): the visual thumb and the
        // content paint provisionally; no per-move event reaches the log.
        if let Some(mut tg) = self.thumb_grab {
            let pointer_along = if tg.vertical {
                world.y - tg.track_origin
            } else {
                world.x - tg.track_origin
            };
            let top =
                (pointer_along - tg.grab_delta).clamp(0.0, (tg.track - tg.thumb_len).max(0.0));
            self.apply_thumb_offset(&mut tg, top);
            self.thumb_grab = Some(tg);
            return;
        }
        // The slide gesture's move (ADR-0176): the thumb follows the pointer
        // through the gesture-rect channel, all browser-side — no event is
        // delivered, so nothing per move can reach the log. The thumb's
        // centre is the pointer; the clamp keeps it on the track.
        if let Some(mut sg) = self.slider_grab {
            if let Some(abs) = self.absolute_bounds(sg.grab) {
                let travel = (sg.width - SLIDER_THUMB_W).max(0.0);
                sg.left = ((world.x - abs.x0) - SLIDER_THUMB_W / 2.0).clamp(0.0, travel);
                if let Some(size) = self.sections.get(&sg.thumb).map(|s| s.size) {
                    let y = self
                        .sections
                        .get(&sg.thumb)
                        .map(|s| s.position.y)
                        .unwrap_or(SLIDER_THUMB_Y);
                    self.set_gesture_rect(sg.thumb, Rect::new(sg.left, y, size.w, size.h));
                }
            }
            self.slider_grab = Some(sg);
            return;
        }
        if !self
            .sections
            .get(&grab)
            .is_some_and(|s| s.captures("ui.event.pointer.move"))
        {
            return;
        }
        let flats = self.flatten();
        if !flats.iter().any(|f| f.id == grab) {
            // the grabber is gone (DeleteSection clears the grab first —
            // this arm is unreachable through apply; defensive)
            return;
        };
        let frame = self.frame_origin(&flats, grab);
        let kind = EventKind::PointerMove(Point::new(world.x - frame.x, world.y - frame.y));
        // Coalescing (ADR-0053 decision 3): collapse within the TRAILING
        // contiguous run of moves — a move replaces the queue's last event
        // iff that event is itself a move to this section; once a key
        // intervenes, the older move is order-locked (the key happened
        // after it: dropping or jumping it would reorder the gesture), and
        // the new move appends. Keys never coalesce.
        if let Some(last) = self.events.last_mut() {
            if last.section == grab && matches!(last.kind, EventKind::PointerMove(_)) {
                last.kind = kind;
                return;
            }
        }
        self.events.push(Event {
            section: grab,
            kind,
        });
    }

    /// Delivers a pure-local scroll commit (ADR-0055 decision 6): the
    /// absolute new viewport origin, BOARD coordinates — the browser pans
    /// provisionally during the gesture and commits once. Routing: under a
    /// grab the commit is the grabber's without re-hit-testing (the drag
    /// that started the pan owns the stream), gated on the grabber capturing
    /// `ui.event.scrolled`; without a grab (wheel over the scene),
    /// hit-tested at the pointer topmost-first, capture-gated — strict
    /// capture-or-nothing, so an overlay that captures the wildcard still
    /// blocks; when the hit-test finds nothing at all (the cursor over dead
    /// space beyond the plane's extent — the extent is the content box, the
    /// scroll surface is the viewport), the commit falls to `fallback`, the
    /// caller's plane. Dropped is a normal outcome. The commit is the
    /// gesture's whole semantic payload: the machine clamps again at commit
    /// time (`pan_screen`), so a client racing the extent cannot strand the
    /// origin.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn scroll_commit(&mut self, world: Point, origin: Point, fallback: Option<Id>) {
        let target = match self.grab {
            Some(grab) => self
                .sections
                .get(&grab)
                .is_some_and(|s| s.captures("ui.event.scrolled"))
                .then_some(grab),
            None => self
                .hit_test(world, "ui.event.scrolled")
                .map(|f| f.id)
                .or(fallback),
        };
        if let Some(section) = target {
            self.events.push(Event {
                section,
                kind: EventKind::Scrolled(origin),
            });
        }
    }

    /// Sets the provisional gesture offset for one section's subtree (the
    /// panning plane, a dragged morph's frame): the subtree paints
    /// translated by `offset` (logical pixels) until cleared or superseded
    /// — browser gesture feedback, overwritten by the next authoritative
    /// paint. Hit-testing ignores it. Several subtrees can ghost at once
    /// (a chrome morph's frame and its ADR-0057 shadow, paired by the
    /// client); a repeat call for the same id replaces. A zero offset
    /// clears that id. A non-finite offset (a client's arithmetic gone NaN)
    /// clears too — a NaN translation would glitch the whole subtree's
    /// paint, and a NaN event payload would serialize as JSON null (no NaN
    /// in JSON) and the worker would drop the batch.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn set_gesture_pan(&mut self, id: Id, offset: Point) {
        // Everything under the translated subtree moves (and siblings are
        // exposed or covered): the whole canvas repaints (ADR-0097).
        self.note_dirty_all();
        self.gesture_pans.retain(|(pid, _)| *pid != id);
        if offset != Point::default() && offset.x.is_finite() && offset.y.is_finite() {
            self.gesture_pans.push((id, offset));
        }
    }

    #[cfg(test)]
    /// The provisional gesture offsets, for the tests.
    pub fn gesture_pans(&self) -> &[(Id, Point)] {
        &self.gesture_pans
    }

    /// Sets a provisional scroll translation delta for an armed scrolling
    /// section (ADR-0279): the section's content paints translated by the
    /// authoritative offset plus this delta, paint-time only — hit-testing
    /// ignores it, the pan's pure-local shape. Zero clears; non-finite
    /// clears (the pans' NaN guard).
    #[cfg_attr(not(test), allow(dead_code))] // the JS compositor's wheel call
    pub fn set_gesture_scroll(&mut self, id: Id, delta: Point) {
        self.note_dirty_all();
        self.gesture_scrolls.retain(|(sid, _)| *sid != id);
        if delta != Point::default() && delta.x.is_finite() && delta.y.is_finite() {
            self.gesture_scrolls.push((id, delta));
        }
    }

    /// The scroll state of a section (ADR-0279): `None` for anything not
    /// armed by `ui.section.scrolling`; the ABI exposes the pieces.
    #[cfg_attr(not(test), allow(dead_code))] // the JS compositor's wheel call
    pub fn scroll_section(&self, id: Id) -> Option<crate::render::scene::Scroll> {
        self.sections.get(&id).and_then(|s| s.scroll.clone())
    }

    /// Whether the section is a draggable scroll thumb (ADR-0317).
    #[cfg_attr(not(test), allow(dead_code))] // the JS compositor's press classification
    pub fn scroll_thumb_frame(&self, id: Id) -> Option<Id> {
        self.sections
            .get(&id)
            .is_some_and(|s| s.scroll_thumb.is_some())
            .then_some(id)
    }

    fn armed_in_subtree(&self, id: Id, region: Option<&str>) -> Option<Id> {
        let sec = self.sections.get(&id)?;
        if sec
            .scroll
            .as_ref()
            .is_some_and(|sc| sc.region.as_deref() == region)
        {
            return Some(id);
        }
        for child in &sec.children {
            if let Some(found) = self.armed_in_subtree(*child, region) {
                return Some(found);
            }
        }
        None
    }

    /// Resolve a thumb section's armed target by matching its region key
    /// within the nearest earlier sibling subtree (the frame before it).
    fn scroll_thumb_target_for(&self, thumb: Id) -> Option<(Id, bool, Option<String>)> {
        let desc = self.sections.get(&thumb)?.scroll_thumb.clone()?;
        let parent = self
            .sections
            .values()
            .find(|p| p.children.contains(&thumb))?;
        let idx = parent.children.iter().position(|c| *c == thumb)?;
        for sib in parent.children[..idx].iter().rev() {
            if self
                .sections
                .get(sib)
                .is_some_and(|s| s.scroll_thumb.is_some())
            {
                continue;
            }
            if let Some(target) = self.armed_in_subtree(*sib, desc.region.as_deref()) {
                return Some((target, desc.vertical, desc.region));
            }
        }
        None
    }

    #[cfg_attr(not(test), allow(dead_code))] // the JS client's clearGhost call
    pub fn clear_scroll_thumb_gesture(&mut self, thumb: Id) {
        self.set_gesture_thumb_offset(thumb, Point::default());
        if let Some((target, _, _)) = self.scroll_thumb_target_for(thumb) {
            self.set_gesture_scroll(target, Point::default());
        }
    }

    /// Sets the provisional thumb ghost offset (ADR-0317): a delta applied to
    /// the thumb section's own ops during a scrub.
    fn set_gesture_thumb_offset(&mut self, id: Id, delta: Point) {
        self.gesture_thumbs.retain(|(sid, _)| *sid != id);
        if delta != Point::default() && delta.x.is_finite() && delta.y.is_finite() {
            self.gesture_thumbs.push((id, delta));
            self.note_dirty_all();
        }
    }

    fn apply_thumb_offset(&mut self, grab: &mut ThumbGrab, top: f64) -> Point {
        let max_off = (grab.extent - grab.track).max(0.0);
        let mut axis_off = if grab.track > 0.0 {
            (top / grab.track * grab.extent).clamp(0.0, max_off)
        } else {
            0.0
        };
        let snap = self
            .sections
            .get(&grab.target)
            .and_then(|s| s.scroll.as_ref())
            .and_then(|sc| sc.snap);
        if grab.vertical {
            if let Some(lh) = snap {
                axis_off = quantize_scroll_offset(axis_off, lh).clamp(0.0, max_off);
            }
            grab.offset.y = axis_off;
        } else {
            grab.offset.x = axis_off;
        }
        let visual_top = if grab.extent > 0.0 {
            (axis_off / grab.extent * grab.track).clamp(0.0, (grab.track - grab.thumb_len).max(0.0))
        } else {
            0.0
        };
        let delta = if grab.vertical {
            Point::new(0.0, visual_top - grab.rendered_top)
        } else {
            Point::new(visual_top - grab.rendered_top, 0.0)
        };
        self.set_gesture_thumb_offset(grab.thumb, delta);
        let base = grab.initial;
        let target = grab.target;
        // Provisional content translation: paint delta = authoritative - shown.
        let content_delta = Point::new(0.0, 0.0);
        let paint_delta = if grab.vertical {
            Point::new(content_delta.x, base.y - grab.offset.y)
        } else {
            Point::new(base.x - grab.offset.x, content_delta.y)
        };
        self.set_gesture_scroll(target, paint_delta);
        grab.offset
    }

    #[cfg(test)]
    /// The provisional scroll deltas, for the tests.
    pub fn gesture_scrolls(&self) -> &[(Id, Point)] {
        &self.gesture_scrolls
    }

    /// Sets the held-shift gesture context for the next pointer press or
    /// release (ADR-0314): browser input state, never display state.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_shift(&mut self, shift: bool) {
        self.shift = shift;
    }

    /// Sets the provisional marquee band outline (ADR-0314): root-space
    /// rect, 1-logical-pixel foreground edges, floating above the scene;
    /// hit-testing ignores it. Degenerate/NaN clears.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_gesture_band(&mut self, rect: Option<Rect>) {
        let valid = rect.filter(|r| {
            r.x.is_finite()
                && r.y.is_finite()
                && r.w.is_finite()
                && r.h.is_finite()
                && r.w > 0.0
                && r.h > 0.0
        });
        if self.gesture_band != valid {
            self.gesture_band = valid;
            self.note_dirty_all();
        }
    }

    #[cfg(test)]
    /// The provisional band, for the tests.
    pub fn gesture_band(&self) -> Option<Rect> {
        self.gesture_band
    }

    /// Sets the provisional drag outline (ADR-0061, amended ADR-0278): the
    /// named section's bounding box (a tear-off stamp's spawn rect, anchored
    /// around the press point) paints as a 1-logical-pixel foreground
    /// outline translated by `offset`, floating above the painted scene —
    /// the classic drag feedback, moving with the subtree ghost. Not a
    /// section: hit-testing never sees it, the authoritative bounds are
    /// the only routing truth. A repeat call replaces; a zero offset clears
    /// a non-tear outline; a non-finite offset clears any outline (the
    /// pans' NaN guard — the feedback is client arithmetic, trusted exactly
    /// as far as it stays finite). A tear-off outline accepts a zero offset
    /// so the grown ghost shows at the grab itself.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn set_gesture_outline(&mut self, id: Id, offset: Point) {
        // Old band erases, new band paints — both note dirty (ADR-0097);
        // the last paint's recorded form rect joins at `paint_delta` so a
        // section move under a live outline erases from where it painted.
        if let Some((_, old)) = self.gesture_outline {
            if let Some(band) = self.outline_band(id, old) {
                self.note_dirty(band);
            }
        }
        let zero_clears = !self.sections.get(&id).is_some_and(|s| s.drag);
        self.gesture_outline = if (zero_clears && offset == Point::default())
            || !offset.x.is_finite()
            || !offset.y.is_finite()
        {
            None
        } else {
            Some((id, offset))
        };
        if let Some((_, off)) = self.gesture_outline {
            if let Some(band) = self.outline_band(id, off) {
                self.note_dirty(band);
            }
        }
    }

    #[cfg(test)]
    /// The provisional drag outline, for the tests.
    pub fn gesture_outline(&self) -> Option<(Id, Point)> {
        self.gesture_outline
    }

    /// Sets the select-mode ring's ghost (ADR-0074): the named section
    /// paints at the overriding rect — the ring sliding with a move drag or
    /// stretching with a resize — in place of its scene geometry, floating
    /// above the painted scene (the outline form: the ring is the outline).
    /// Hit-testing ignores it, so routing never wobbles; the section's own
    /// paint suppresses so the ghost is the only ring. Degenerate geometry
    /// (zero width or height) or NaN clears — the pans' JSON-null poison
    /// guard (a NaN payload serializes as null and the worker drops the
    /// batch).
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn set_gesture_rect(&mut self, id: Id, rect: Rect) {
        // The ghosted section's own paint is suppressed while overridden
        // (ADR-0074/0250): its scene bounds note dirty, the old ghost band
        // erases, and the new band paints (ADR-0097). Several sections can
        // ghost together (bar + ring on a windowed move/resize); a repeat
        // call replaces that section's entry.
        if let Some(bounds) = self.absolute_bounds(id) {
            self.note_dirty(bounds);
        }
        if let Some(pos) = self.gesture_rects.iter().position(|(rid, _)| *rid == id) {
            let (rid, old) = self.gesture_rects.remove(pos);
            if let Some(band) = self.ring_band(rid, old) {
                self.note_dirty(band);
            }
        }
        let valid = rect.x.is_finite()
            && rect.y.is_finite()
            && rect.w.is_finite()
            && rect.h.is_finite()
            && rect.w > 0.0
            && rect.h > 0.0;
        if valid {
            self.gesture_rects.push((id, rect));
            if let Some(bounds) = self.absolute_bounds(id) {
                self.note_dirty(bounds);
            }
            if let Some(band) = self.ring_band(id, rect) {
                self.note_dirty(band);
            }
        }
    }

    #[cfg(test)]
    /// The provisional ring ghost, for the tests.
    pub fn gesture_rect(&self) -> Option<(Id, Rect)> {
        self.gesture_rects.first().copied()
    }

    /// Drains the events routed since the last drain — pointer deliveries,
    /// clicks, keys, and the focus.lost/focus.gained pairs [`apply`]
    /// produces for `SetFocus` messages. The queue is order-preserving;
    /// only pending pointer moves collapse (ADR-0053 decision 3). The
    /// backlog is gesture state, not display state: a fresh compositor
    /// replays to the same display, not the same backlog.
    #[cfg_attr(not(test), allow(dead_code))] // the routing surface; the JS compositor + the runtime call it
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    #[cfg(test)]
    /// The currently focused section (the mechanism is ADR-0052 decision 4;
    /// the in-language policy that chooses it is not the compositor's).
    pub fn focus(&self) -> Option<Id> {
        self.focus
    }

    /// The visible tree flattened in paint order — id, world origin, own
    /// bounds, and the accumulated ancestor clip (before own bounds) per
    /// section: the exact frames [`Compositor::paint_section`] walks, so a
    /// hit-test honors the same clip a paint would.
    fn flatten(&mut self) -> Vec<FlatSection> {
        self.refresh_steps();
        self.refresh_cycles();
        let children: HashSet<Id> = self
            .sections
            .values()
            .flat_map(|s| s.children.iter().copied())
            .collect();
        let roots: Vec<Id> = self
            .order
            .iter()
            .copied()
            .filter(|id| !children.contains(id))
            .collect();
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let whole = raster::PlaneRect {
            x0: f64::NEG_INFINITY,
            y0: f64::NEG_INFINITY,
            x1: f64::INFINITY,
            y1: f64::INFINITY,
        };
        for id in roots {
            self.flatten_section(id, None, Point::default(), whole, &mut out, &mut visited);
        }
        out
    }

    fn flatten_section(
        &mut self,
        id: Id,
        parent: Option<Id>,
        origin: Point,
        clip: raster::PlaneRect,
        out: &mut Vec<FlatSection>,
        visited: &mut HashSet<Id>,
    ) {
        let Some(section) = self.sections.get(&id).cloned() else {
            self.warnings.push(format!(
                "section {id} is referenced but not defined; skipped"
            ));
            return;
        };
        if !visited.insert(id) {
            self.warnings
                .push(format!("section {id} re-entered (cycle); subtree skipped"));
            return;
        }
        let pos = Point::new(origin.x + section.position.x, origin.y + section.position.y);
        let bounds = raster::PlaneRect {
            x0: pos.x,
            y0: pos.y,
            x1: pos.x + section.size.w,
            y1: pos.y + section.size.h,
        };
        let inner = raster::PlaneRect {
            x0: clip.x0.max(bounds.x0),
            y0: clip.y0.max(bounds.y0),
            x1: clip.x1.min(bounds.x1),
            y1: clip.y1.min(bounds.y1),
        };
        out.push(FlatSection {
            id,
            parent,
            origin: pos,
            bounds,
            ancestor_clip: clip,
        });
        let child_origin = match section.scroll {
            Some(ref sc) => Point::new(pos.x - sc.offset.x, pos.y - sc.offset.y),
            None => pos,
        };
        if section.step.is_some() {
            if let Some(idx) = self.step_child_index(&section) {
                if let Some(&child) = section.children.get(idx) {
                    self.flatten_section(child, Some(id), child_origin, inner, out, visited);
                }
            }
        } else {
            for child in &section.children {
                self.flatten_section(*child, Some(id), child_origin, inner, out, visited);
            }
        }
    }

    /// ADR-0052 decision 3's routing scan: reverse paint order; the first
    /// section whose own bounds contain the point under its ancestors'
    /// clip and whose capture set includes the kind (directly or via
    /// `ui.event.any`). None — the event vanishes — is a normal outcome.
    /// Crate-visible for the ADR-0067 differential corpus: this is the
    /// implementation the published clauses must agree with.
    pub(crate) fn hit_test(&mut self, world: Point, kind: &str) -> Option<FlatSection> {
        self.flatten().into_iter().rev().find(|f| {
            f.ancestor_clip.contains(world.x, world.y)
                && f.bounds.contains(world.x, world.y)
                && self.sections.get(&f.id).is_some_and(|s| s.captures(kind))
                && self.routes_press(f, world)
        })
    }

    /// The resize ring's band-only hit region (ADR-0074): a section that
    /// itself captures `ui.event.resized` — the select-mode ring, or a
    /// view's grabber-exact opt-in — routes presses on its edge bands only;
    /// its interior falls through to what's beneath. The ring paints above
    /// its own frame, so without this rule every body press would grab the
    /// ring and no morph could ever be moved or clicked. The ring is
    /// full-bounds scene geometry (one section, one rect op); the band is
    /// the hit semantics the capture set declares.
    fn routes_press(&self, flat: &FlatSection, world: Point) -> bool {
        let Some(s) = self.sections.get(&flat.id) else {
            return false;
        };
        if !s.captures_directly("ui.event.resized") {
            return true;
        }
        let inset = RESIZE_RING_STROKE;
        let left = world.x < flat.bounds.x0 + inset;
        let right = world.x >= flat.bounds.x1 - inset;
        let bottom = world.y >= flat.bounds.y1 - inset;
        let top = world.y < flat.bounds.y0 + inset;
        // A bar-paired ring leaves a gap at the top middle where the bar
        // sits (ADR-0250): that span falls through to the plane (pan). The
        // top corner nubs stay resize zones via the left/right bands; a
        // view's grabber-exact resized opt-in without a paired bar keeps
        // the original four-band semantics.
        let bar_paired = self
            .prev_sibling(flat.id)
            .and_then(|frame| self.bar_for_frame_of(frame))
            .is_some();
        if bar_paired {
            left || right || bottom || (top && (left || right))
        } else {
            left || right || bottom || top
        }
    }

    #[cfg(test)]
    /// The live sections in paint order — the flatten's ids. The ADR-0067
    /// differential corpus maps both sides' winners onto this sequence.
    pub fn paint_order(&mut self) -> Vec<Id> {
        self.flatten().into_iter().map(|f| f.id).collect()
    }

    #[cfg(test)]
    /// The current grab, for the wave-2 differential: the clauses thread
    /// the grab as an option path, the machine holds the id.
    pub fn grab(&self) -> Option<Id> {
        self.grab
    }

    #[cfg(test)]
    /// A section's draw-op list, for the ring-style assertions (ADR-0074:
    /// the selected morph's ring carries the tone style, its siblings the
    /// tint).
    pub fn section_ops(&self, id: Id) -> Option<&[DrawOp]> {
        self.ops.get(&id).map(|v| v.as_slice())
    }

    #[cfg(test)]
    /// The current theme (the global selection mechanism is DESIGN.md #28).
    pub fn theme(&self) -> Option<Theme> {
        self.theme
    }

    /// Paints the scene into a fresh `canvas` (logical pixels) at `scale`
    /// device pixels per logical pixel. Roots paint in insertion order;
    /// children in list order, each on top of the last (the painter's
    /// algorithm), translated by their section chain and clipped to every
    /// section bound on the way down (ADR-0010 decision 2). The full-repaint
    /// path — goldens, tests, the native demo renderer; the browser paints
    /// incrementally through [`Compositor::paint_delta`]. Does not touch
    /// the dirty accumulator or the backing store.
    pub fn paint(&mut self, canvas: Size, scale: u32) -> Framebuffer {
        self.refresh_steps();
        self.refresh_cycles();
        let mut fb = Framebuffer::new(
            (canvas.w * scale as f64).round() as u32,
            (canvas.h * scale as f64).round() as u32,
        );
        let clip = raster::PlaneRect {
            x0: 0.0,
            y0: 0.0,
            x1: canvas.w,
            y1: canvas.h,
        };
        let mut visited = HashSet::new();
        self.paint_scene(&mut fb, clip, scale, None, &mut visited);
        fb
    }

    /// The incremental paint (ADR-0097): repaints the dirty union in the
    /// persistent backing store and reports the changed rects in device
    /// pixels. The restrict is the dirty rects joined with the overlay
    /// forms' painted rects (erase) and current rects (repaint): the walk
    /// skips every subtree whose bounds miss it — exact, because paints are
    /// bounds-clipped — and the painter clips to it, so the result equals a
    /// full repaint byte for byte (pinned by test). Zero dirty rects costs
    /// nothing: no raster walk, no report, the caller skips the blit.
    pub fn paint_delta(&mut self, canvas: Size, scale: u32) -> PaintDelta {
        self.refresh_steps();
        self.refresh_cycles();
        let fw = (canvas.w * scale as f64).round() as u32;
        let fh = (canvas.h * scale as f64).round() as u32;
        let rebuild = !self
            .backing
            .as_ref()
            .is_some_and(|fb| fb.width == fw && fb.height == fh);
        if rebuild {
            self.backing = Some(Framebuffer::new(fw, fh));
            self.dirty_all = true;
            self.dirty.clear();
            self.painted_outline = None;
            self.painted_rings.clear();
            self.painted_pressed = None;
            self.painted_playhead.clear();
        }
        if self.dirty.is_empty() && !self.dirty_all {
            return PaintDelta::default();
        }
        let clip = raster::PlaneRect {
            x0: 0.0,
            y0: 0.0,
            x1: canvas.w,
            y1: canvas.h,
        };
        // The report covers everything that may have changed: the scene's
        // dirty rects, the forms' painted rects (a moved or cleared form's
        // old band), and the forms' current rects. Gaps between them were
        // repainted but not dirty — their content is unchanged, so skipping
        // the blit there is exact.
        let mut regions = self.dirty.clone();
        regions.extend(self.painted_outline);
        regions.extend(self.painted_rings.iter().copied());
        regions.extend(self.painted_pressed);
        regions.extend(self.painted_playhead.iter().copied());
        regions.extend(self.playhead_bands(self.playhead_phase));
        if let Some((id, off)) = self.gesture_outline {
            if let Some(band) = self.outline_band(id, off) {
                regions.push(band);
            }
        }
        for (id, rect) in self.gesture_rects.clone() {
            if let Some(band) = self.ring_band(id, rect) {
                regions.push(band);
            }
        }
        let restrict = if self.dirty_all {
            clip
        } else {
            union_rects(&regions).unwrap_or(clip)
        };
        // Clear the restrict, then repaint every intersecting section into
        // it — the fresh-framebuffer posture, region-scoped. The clear is
        // the exact floor/ceil cover (the rasterizer paints exactly the
        // device pixels whose plane-center passes the clip test): clearing
        // beyond it would erase a ring no repaint restores — the repaints
        // clip to the restrict itself. Only the *reported* rects inflate.
        {
            let fb = self
                .backing
                .as_mut()
                .expect("rebuild materialized the backing");
            let dev = device_rect_exact(restrict, scale, fw, fh);
            fb.clear_rect(
                dev.x0.max(0) as u32,
                dev.y0.max(0) as u32,
                dev.x1.max(0) as u32,
                dev.y1.max(0) as u32,
            );
        }
        let mut visited = HashSet::new();
        let mut fb = self
            .backing
            .take()
            .expect("rebuild materialized the backing");
        self.paint_scene(&mut fb, clip, scale, Some(restrict), &mut visited);
        self.backing = Some(fb);
        // The forms as painted this pass — the next delta's erase regions.
        self.painted_outline = self
            .gesture_outline
            .and_then(|(id, off)| self.outline_band(id, off));
        let ghost_rects = self.gesture_rects.clone();
        self.painted_rings = ghost_rects
            .into_iter()
            .filter_map(|(id, rect)| self.ring_band(id, rect))
            .collect();
        self.painted_pressed = self.pressed_subject.and_then(|id| self.pressed_band(id));
        self.painted_playhead = self.playhead_bands(self.playhead_phase);
        let rects = if self.dirty_all {
            vec![DeviceRect {
                x0: 0,
                y0: 0,
                x1: fw as i32,
                y1: fh as i32,
            }]
        } else {
            let mut rects: Vec<DeviceRect> = regions
                .iter()
                .map(|r| device_rect(*r, scale, fw, fh))
                .collect();
            rects.sort_by_key(|r| (r.y0, r.x0));
            rects.dedup();
            if rects.len() > 32 {
                // Pathological dirty spread: collapse to the bounding box.
                let dev = device_rect(restrict, scale, fw, fh);
                vec![dev]
            } else {
                rects
            }
        };
        self.dirty.clear();
        self.dirty_all = false;
        PaintDelta { rects }
    }

    /// The paint walk shared by [`Compositor::paint`] and
    /// [`Compositor::paint_delta`]: roots in insertion order, then the
    /// overlay ghosts. `restrict` scopes the walk (None = full canvas).
    fn paint_scene(
        &mut self,
        fb: &mut Framebuffer,
        clip: raster::PlaneRect,
        scale: u32,
        restrict: Option<raster::PlaneRect>,
        visited: &mut HashSet<Id>,
    ) {
        let children: HashSet<Id> = self
            .sections
            .values()
            .flat_map(|s| s.children.iter().copied())
            .collect();
        let roots: Vec<Id> = self
            .order
            .iter()
            .copied()
            .filter(|id| !children.contains(id))
            .collect();
        // The pressed chrome's subject (ADR-0139), resolved once per paint:
        // the live grab's retarget winner when it stamps the press prop —
        // paint-time substitution on that section's own draw ops, the
        // provisional-pan posture (ADR-0055): routing, hit-testing, and the
        // authoritative scene untouched.
        let pressed = {
            let flats = self.flatten_quiet();
            self.pressed_subject_with(&flats)
        };
        for id in roots {
            self.paint_section(
                &mut *fb,
                id,
                Point::default(),
                clip,
                scale,
                visited,
                restrict,
                pressed,
            );
        }
        // The ring ghost (ADR-0074) paints after the scene: the overridden
        // section's own paint suppressed in the walk, the ghost re-emits
        // its sole full-bounds rect op at the overriding rect — the ring
        // sliding with a move drag or stretching with a resize, above
        // everything (the outline form; the ring is the outline). The
        // overriding rect is PARENT-relative (the commit payload's space;
        // the client mirrors the ring's own position), so the paint
        // translates it to the parent's root position — the ring's root
        // position minus its stored position — and the ancestors'
        // provisional pan offsets ride along, the ghost tracking a
        // mid-gesture pan instead of detaching from its morph. The base
        // plane at the origin is the degenerate chain (the old arithmetic
        // happened to agree); an embed's nested plane is the forcing case
        // (ADR-0104).
        for (gid, rect) in self.gesture_rects.clone() {
            let flat = self.flatten().into_iter().find(|f| f.id == gid);
            if let (Some(section), Some(flat)) = (self.sections.get(&gid).cloned(), flat) {
                let pan = self.gesture_pan_sum(gid);
                let ops = self.ops.get(&gid).cloned().unwrap_or_default();
                let resources = &self.resources;
                let painter_clip = intersect(clip, restrict);
                let mut painter = Painter {
                    fb: &mut *fb,
                    scale,
                    origin: Point::new(
                        flat.origin.x - section.position.x + rect.x + pan.x,
                        flat.origin.y - section.position.y + rect.y + pan.y,
                    ),
                    clip: painter_clip,
                    theme: self.theme,
                    cycle: None,
                    warnings: &mut self.warnings,
                };
                // The ghost re-emits the section's ops at the overriding
                // rect (ADR-0250): full-bounds rects stretch full, edge
                // bands keep their edge offsets, and non-rect ops (the
                // bar label) translate with the section. This covers both
                // the old single-op ghost (a slider thumb, a view ring)
                // and the multi-op machinery ring and bar.
                for op in &ops {
                    let ghost_op = match op {
                        DrawOp::Child { .. } => continue,
                        DrawOp::Rect {
                            position,
                            size,
                            style,
                        } => {
                            let (nx, nw) = map_axis(position.x, size.w, section.size.w, rect.w);
                            let (ny, nh) = map_axis(position.y, size.h, section.size.h, rect.h);
                            DrawOp::Rect {
                                position: Point::new(nx, ny),
                                size: Size::new(nw, nh),
                                style: *style,
                            }
                        }
                        DrawOp::Text {
                            position,
                            style,
                            text,
                        } => DrawOp::Text {
                            position: *position,
                            style: *style,
                            text: text.clone(),
                        },
                        other => other.clone(),
                    };
                    painter.draw(&ghost_op, resources);
                }
            }
        }
        // The drag outline (ADR-0061) paints last: the ghosted frame's
        // bounding box as a 1-logical-pixel foreground outline, floating
        // above the scene — the classic drag feedback translated with the
        // ghost. The outline hugs the section's absolute bounds (the root
        // position — any ancestor translation rides, a panned plane or an
        // embed's nested plane, ADR-0104), theme-resolved at paint like
        // every draw.
        if let Some((id, off)) = self.gesture_outline {
            let Some((gx, gy, w, h)) = self.outline_geometry(id, off) else {
                return; // the ghosted section vanished mid-gesture
            };
            // The outline previews the snapped commit: the same
            // `round(top-left + offset)` the release's corner payload
            // applies, so the ghost sits on the exact whole-number position
            // the drag will write (and the 1-pixel edges stay on the pixel
            // grid). The position is root-space, the provisional pans riding.
            let pan = self.gesture_pan_sum(id);
            let mut painter = Painter {
                fb: &mut *fb,
                scale,
                origin: Point::new((gx + pan.x).round(), (gy + pan.y).round()),
                clip: intersect(clip, restrict),
                theme: self.theme,
                cycle: None,
                warnings: &mut self.warnings,
            };
            for edge in [
                (Point::new(0.0, 0.0), Size::new(w, 1.0)),
                (Point::new(0.0, h - 1.0), Size::new(w, 1.0)),
                (Point::new(0.0, 0.0), Size::new(1.0, h)),
                (Point::new(w - 1.0, 0.0), Size::new(1.0, h)),
            ] {
                painter.fill_rect(edge.0, edge.1, Color::Foreground, None, None);
            }
        }
        // The marquee band ghost (ADR-0314): a root-space 1px outline.
        if let Some(rect) = self.gesture_band {
            let mut painter = Painter {
                fb: &mut *fb,
                scale,
                origin: Point::new(rect.x.round(), rect.y.round()),
                clip: intersect(clip, restrict),
                theme: self.theme,
                cycle: None,
                warnings: &mut self.warnings,
            };
            let w = rect.w;
            let h = rect.h;
            for edge in [
                (Point::new(0.0, 0.0), Size::new(w, 1.0)),
                (Point::new(0.0, h - 1.0), Size::new(w, 1.0)),
                (Point::new(0.0, 0.0), Size::new(1.0, h)),
                (Point::new(w - 1.0, 0.0), Size::new(1.0, h)),
            ] {
                painter.fill_rect(edge.0, edge.1, Color::Foreground, None, None);
            }
        }
    }

    /// Paints one of the section's own primitive ops at its content origin,
    /// applying the pressed-chrome substitution (ADR-0139) and the section's
    /// cycle phase (ADR-0234). Child markers are handled by the ordered walk
    /// in [`Compositor::paint_section`] (ADR-0310).
    #[allow(clippy::too_many_arguments)]
    fn paint_own_op(
        &mut self,
        fb: &mut Framebuffer,
        section: &Section,
        content: Point,
        clip: raster::PlaneRect,
        scale: u32,
        op: &DrawOp,
        chrome: Option<crate::render::scene::PressedChrome>,
    ) {
        let mut painter = Painter {
            fb,
            scale,
            origin: content,
            clip,
            theme: self.theme,
            cycle: section.cycle.map(|c| {
                (
                    c.origin,
                    c.run,
                    self.cycle_phases.get(&section.id).copied().unwrap_or(0),
                )
            }),
            warnings: &mut self.warnings,
        };
        // The substitution is by op kind (ADR-0139): rect ops paint the
        // pressed card, text ops the pressed label; lines and images paint
        // their own styles. Child refs are never substituted (ADR-0310).
        let op = match (op, chrome) {
            (
                DrawOp::Rect {
                    position,
                    size,
                    style: _,
                },
                Some(ch),
            ) => DrawOp::Rect {
                position: *position,
                size: *size,
                style: ch.card,
            },
            (
                DrawOp::Text {
                    position,
                    style: _,
                    text,
                },
                Some(ch),
            ) => DrawOp::Text {
                position: *position,
                style: ch.label,
                text: text.clone(),
            },
            (op, _) => op.clone(),
        };
        painter.draw(&op, &self.resources);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_section(
        &mut self,
        fb: &mut Framebuffer,
        id: Id,
        origin: Point,
        clip: raster::PlaneRect,
        scale: u32,
        visited: &mut HashSet<Id>,
        restrict: Option<raster::PlaneRect>,
        pressed: Option<Id>,
    ) {
        let Some(section) = self.sections.get(&id).cloned() else {
            self.warnings.push(format!(
                "section {id} is referenced but not defined; skipped"
            ));
            return;
        };
        // The ring ghost's suppression (ADR-0074): the overridden section
        // paints only through the ghost (after the roots, at the overriding
        // rect) — its scene paint would be a stale second ring.
        if self.gesture_rects.iter().any(|(gid, _)| *gid == id) {
            return;
        }
        if !visited.insert(id) {
            self.warnings
                .push(format!("section {id} re-entered (cycle); subtree skipped"));
            return;
        }
        let pan = self
            .gesture_pans
            .iter()
            .find(|(pid, _)| *pid == id)
            .map(|(_, off)| *off)
            .unwrap_or_default();
        let pos = Point::new(
            origin.x + section.position.x + pan.x,
            origin.y + section.position.y + pan.y,
        );
        let bounds = raster::PlaneRect {
            x0: pos.x,
            y0: pos.y,
            x1: pos.x + section.size.w,
            y1: pos.y + section.size.h,
        };
        // The incremental walk's skip (ADR-0097): paints are bounds-clipped
        // (every fill's device pixels must pass the clip test), so a section
        // whose bounds miss the dirty union paints nothing inside it — its
        // whole subtree goes with it. Exact, not conservative.
        if restrict.is_some_and(|r| !intersects(bounds, r)) {
            return;
        }
        let mut clip = raster::PlaneRect {
            x0: clip.x0.max(bounds.x0),
            y0: clip.y0.max(bounds.y0),
            x1: clip.x1.min(bounds.x1),
            y1: clip.y1.min(bounds.y1),
        };
        if let Some(r) = restrict {
            clip.x0 = clip.x0.max(r.x0);
            clip.y0 = clip.y0.max(r.y0);
            clip.x1 = clip.x1.min(r.x1);
            clip.y1 = clip.y1.min(r.y1);
        }
        let focused = self.focus == Some(id);
        // The standard scroll translation (ADR-0279): the section's own
        // draws, child sections, and caret translate by its authoritative
        // offset plus any provisional wheel delta; its frame and clip stay
        // put. The section's own ops belong to its content.
        let content = match section.scroll {
            Some(ref sc) => {
                let delta = self
                    .gesture_scrolls
                    .iter()
                    .find(|(sid, _)| *sid == id)
                    .map(|(_, d)| *d)
                    .unwrap_or_default();
                Point::new(pos.x - sc.offset.x + delta.x, pos.y - sc.offset.y + delta.y)
            }
            None => pos,
        };
        // The pressed substitution (ADR-0139): while this section is the
        // live grab's pressed subject, its own draw ops paint through the
        // stamped chrome — every rect op in the pressed card style, every
        // text op in the pressed label style, other kinds unchanged. The
        // scene's op list is untouched (display state in the log is the
        // resting paint); the substitution is the paint walk's, the
        // provisional-pan posture — routing and hit-testing never see it,
        // and the authoritative render the release prompts repaints the
        // rest state exactly.
        let chrome = if pressed == Some(id) {
            section.pressed
        } else {
            None
        };
        let ops = self.ops.get(&id).cloned().unwrap_or_default();
        let thumb_delta = self
            .gesture_thumbs
            .iter()
            .find(|(tid, _)| *tid == id)
            .map(|(_, d)| *d)
            .unwrap_or_default();
        let draw_origin = Point::new(content.x + thumb_delta.x, content.y + thumb_delta.y);
        // ADR-0310: a Draw list containing Child markers is the section's
        // complete ordered paint list; one without keeps the legacy implicit
        // order (all primitives, then Section.children in list order).
        let ordered = ops.iter().any(|op| matches!(op, DrawOp::Child { .. }));
        let step_child = if section.step.is_some() {
            self.step_child_index(&section)
                .and_then(|idx| section.children.get(idx).copied())
        } else {
            None
        };
        if ordered {
            for op in &ops {
                match op {
                    DrawOp::Child { index } => {
                        let Some(&child) = section.children.get(*index) else {
                            self.warnings.push(format!(
                                "section {id} child slot {index} is out of range; skipped"
                            ));
                            continue;
                        };
                        if section.step.is_some() && Some(child) != step_child {
                            continue;
                        }
                        self.paint_section(
                            fb, child, content, clip, scale, visited, restrict, pressed,
                        );
                    }
                    other => {
                        self.paint_own_op(fb, &section, draw_origin, clip, scale, other, chrome);
                    }
                }
            }
        } else {
            for op in &ops {
                self.paint_own_op(fb, &section, draw_origin, clip, scale, op, chrome);
            }
            if section.step.is_some() {
                if let Some(child) = step_child {
                    self.paint_section(fb, child, content, clip, scale, visited, restrict, pressed);
                }
            } else {
                for child in &section.children {
                    // The scroll translation is content space: child sections
                    // ride it exactly as the section's own draws and caret
                    // do, while the section's frame and clip stay fixed.
                    self.paint_section(
                        fb, *child, content, clip, scale, visited, restrict, pressed,
                    );
                }
            }
        }
        // ADR-0053 decision 4: the focused section's caret — position from
        // the section's prop (scene state, in the log), visibility gated on
        // focus (the SetFocus display state). Painted AFTER the subtree, not
        // between the section's draws and its children: the frame's carets
        // are the assembly's hoists (ADR-0053's amendment — the view tree's
        // unique annotation lifted frame-local), and the view's chrome — the
        // input presets' background fills foremost — paints in the children
        // the bar must read over. A caret over chrome is what a caret is:
        // annotation on the composite, not scene content — it is not a
        // section, captures nothing, and hit-testing never sees it. A real
        // browser blinks it at the compositor's own cadence — phase is
        // browser-local time, never in the log (the grab's precedent,
        // decision 1's carve-out); this harness pins the visible phase.
        if focused {
            if let Some(caret) = section.caret {
                let mut painter = Painter {
                    fb,
                    scale,
                    origin: content,
                    clip,
                    theme: self.theme,
                    cycle: None,
                    warnings: &mut self.warnings,
                };
                painter.fill_rect(
                    caret.position,
                    Size::new(1.0, caret.height),
                    Color::Foreground,
                    None,
                    None,
                );
            }
        }
        // The playhead (ADR-0183/0185): the declared ephemeral phase's bar,
        // painted after the subtree like the caret — annotation on the
        // composite, never a section (nothing hit-tests it). The phase is the
        // browser's paint parameter; absent, the bar stands at the scene's
        // static origin (the golden's posture).
        if let Some(ph) = section.playhead {
            let w = section.size.w;
            if w >= 1.0 {
                let frames = ph.frames.max(1) as f64;
                let frame = self
                    .playhead_phase
                    .map(|p| p.clamp(0.0, frames))
                    .unwrap_or(ph.origin as f64);
                let x = (frame / frames * w).round().clamp(0.0, w - 1.0);
                let mut painter = Painter {
                    fb,
                    scale,
                    origin: pos,
                    clip,
                    theme: self.theme,
                    cycle: None,
                    warnings: &mut self.warnings,
                };
                painter.fill_rect(
                    Point::new(x, 0.0),
                    Size::new(1.0, section.size.h),
                    Color::Foreground,
                    None,
                    None,
                );
            }
        }
    }
}

/// A flattened section in paint order — the hit-test's unit.
/// Crate-visible because [`Compositor::hit_test`] returns it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlatSection {
    pub(crate) id: Id,
    parent: Option<Id>,
    origin: Point,
    bounds: raster::PlaneRect,
    /// The accumulated ancestor clip, *before* this section's own bounds
    /// intersect it (the clip the section's own draws paint under).
    ancestor_clip: raster::PlaneRect,
}

/// Whether two logical rects overlap at all (half-open, the same
/// convention as [`raster::PlaneRect`]'s `contains`) — the incremental
/// walk's skip test (ADR-0097).
fn intersects(a: raster::PlaneRect, b: raster::PlaneRect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

/// Whether `id` sits in `ancestor`'s subtree — the ancestor-chain walk the
/// click retarget (ADR-0127) and the pressed subject (ADR-0139) share: the
/// scan cannot escape the grab, so a release inside one morph can never
/// click (or invert) another view's section.
fn subtree_holds(flats: &[FlatSection], id: Id, ancestor: Id) -> bool {
    let mut cur = Some(id);
    while let Some(c) = cur {
        if c == ancestor {
            return true;
        }
        cur = flats.iter().find(|g| g.id == c).and_then(|g| g.parent);
    }
    false
}

/// The intersection clip: both rects' bounds joined — the painter only
/// writes where a section's own clip and the dirty union agree.
fn intersect(a: raster::PlaneRect, b: Option<raster::PlaneRect>) -> raster::PlaneRect {
    match b {
        None => a,
        Some(b) => raster::PlaneRect {
            x0: a.x0.max(b.x0),
            y0: a.y0.max(b.y0),
            x1: a.x1.min(b.x1),
            y1: a.y1.min(b.y1),
        },
    }
}

/// Maps one axis of an op's rect from a section's old size to the
/// overriding ghost rect's size (ADR-0250): a full-bounds op stretches
/// full, an edge-anchored band keeps its leading/trailing offset, and an
/// interior span stretches between its offsets.
fn map_axis(pos: f64, size: f64, old: f64, new: f64) -> (f64, f64) {
    let trailing = old - (pos + size);
    let pos = pos.max(0.0);
    let trailing = trailing.max(0.0);
    if pos == 0.0 && trailing == 0.0 {
        (0.0, new.max(0.0))
    } else if pos == 0.0 {
        (0.0, size.min(new.max(0.0)))
    } else if trailing == 0.0 {
        ((new - size).max(0.0), size.min(new.max(0.0)))
    } else {
        (pos, (new - pos - trailing).max(0.0))
    }
}

/// The bounding box of a non-empty rect list (the incremental paint's
/// raster restrict — one walk clip instead of many).
fn union_rects(rects: &[raster::PlaneRect]) -> Option<raster::PlaneRect> {
    let mut iter = rects.iter().copied();
    let first = iter.next()?;
    Some(iter.fold(first, |acc, r| raster::PlaneRect {
        x0: acc.x0.min(r.x0),
        y0: acc.y0.min(r.y0),
        x1: acc.x1.max(r.x1),
        y1: acc.y1.max(r.y1),
    }))
}

/// Maps a logical rect to the device pixels the rasterizer can paint in
/// it — `[floor(x0·s), ceil(x1·s))`, the exact cover of the plane-center
/// clip rule. The clear step's mapping (ADR-0097).
fn device_rect_exact(r: raster::PlaneRect, scale: u32, fw: u32, fh: u32) -> DeviceRect {
    let s = scale as f64;
    DeviceRect {
        x0: ((r.x0 * s).floor() as i32).max(0),
        y0: ((r.y0 * s).floor() as i32).max(0),
        x1: ((r.x1 * s).ceil() as i32).min(fw as i32),
        y1: ((r.y1 * s).ceil() as i32).min(fh as i32),
    }
}

/// Maps a logical rect to device pixels for the client's blit, inflated
/// one pixel on every side and clamped to the framebuffer (ADR-0097):
/// over-cover blits pixels whose backing and canvas content already agree;
/// under-cover would drift.
fn device_rect(r: raster::PlaneRect, scale: u32, fw: u32, fh: u32) -> DeviceRect {
    let s = scale as f64;
    DeviceRect {
        x0: ((r.x0 * s).floor() as i32 - 1).max(0),
        y0: ((r.y0 * s).floor() as i32 - 1).max(0),
        x1: (((r.x1 * s).ceil() as i32) + 1).min(fw as i32),
        y1: (((r.y1 * s).ceil() as i32) + 1).min(fh as i32),
    }
}

/// Which of the resize ring's bands a press landed in (ADR-0074): the ring
/// is the hit zone, and the press's band names the moving edges — a side
/// band moves one edge, a corner band moves two. Anchored edges stay exact
/// at the commit; the moving edges carry the drag delta, snapped to whole
/// numbers and clamped against the 1×1 frame floor in ring space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResizeEdges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

/// A compositor-stress fixture: one retro card exercising every primitive —
/// theme slots, inset-stroked rounded rect, rule line, the glossary's
/// worked-example outset line, wrapped text through the protocol wrap rule,
/// a classic-Mac 50% pattern fill, and an image — plus a nested clipped
/// section. Test-only: the real demo scene is glossary data, emitted by
/// [`crate::emit`].
#[cfg(test)]
fn fixture_log() -> Vec<Message> {
    use scene::*;
    let card = 1;
    let content = 2;
    let mut log = vec![Message::SetTheme(Theme::classic())];
    // the body face uploads before the styles that reference it (the
    // reconciler's nested-resource order; ADR-0078's paint half)
    let (face_res, face_bitmaps) = font::compiled_face_resources("body", 900);
    for (id, b) in face_bitmaps {
        log.push(Message::UploadBitmap(id, b));
    }
    log.push(Message::UploadFace(900, face_res));
    log.push(Message::UploadStyle(
        10,
        Style::Rect(RectStyle {
            fill_color: Some(Color::Background),
            stroke_color: Some(Color::Tone),
            stroke_width: Some(2.0),
            corner_radius: Some((6.0, 6.0)),
            ..Default::default()
        }),
    ));
    log.push(Message::UploadStyle(
        11,
        Style::Text(TextStyle {
            font_face: 900, // the body face, uploaded above
            font_size: 14.0,
            font_style: vec![],
            text_color: Color::Foreground,
        }),
    ));
    log.push(Message::UploadStyle(
        12,
        Style::Line(LineStyle {
            stroke_color: Some(Color::Tone),
            stroke_width: Some(2.0),
            stroke_pattern: None,
        }),
    ));
    log.push(Message::UploadStyle(
        13,
        Style::Line(LineStyle {
            stroke_color: Some(Color::Foreground),
            stroke_width: Some(3.0),
            stroke_pattern: None,
        }),
    ));
    log.push(Message::UploadStyle(
        14,
        Style::Rect(RectStyle {
            fill_color: Some(Color::Tint),
            fill_pattern: Some(15),
            stroke_color: Some(Color::Foreground),
            stroke_width: Some(1.0),
            ..Default::default()
        }),
    ));
    // the classic Mac 50% gray: alternating bits, 8×8
    log.push(Message::UploadPattern(
        15,
        Pattern::from_bits(
            8,
            &(0..64)
                .map(|i| (i / 8 + i % 8) % 2 == 1)
                .collect::<Vec<_>>(),
        ),
    ));
    log.push(Message::UploadBitmap(16, gradient_bitmap()));
    log.push(Message::UpsertSection(Section {
        id: 100,
        position: Point::new(0.0, 0.0),
        size: Size::new(160.0, 110.0),
        capture: vec![],
        children: vec![card],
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
    log.push(Message::UpsertSection(Section {
        id: card,
        position: Point::new(12.0, 10.0),
        size: Size::new(136.0, 90.0),
        capture: vec!["click".into()],
        children: vec![content],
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
    log.push(Message::UpsertSection(Section {
        id: content,
        position: Point::new(8.0, 8.0),
        size: Size::new(120.0, 72.0),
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
    let body = "Mentaculus sends; the screen obeys.";
    let wrap_width = 112.0;
    let metrics = font::bundled_metrics("body", 14.0);
    let lines = font::wrap(body, &metrics, wrap_width);
    let mut ops = vec![
        DrawOp::Text {
            position: Point::new(4.0, 4.0),
            style: 11,
            text: "Mentaculus".into(),
        },
        DrawOp::Line {
            from: Point::new(4.0, 16.0),
            to: Point::new(116.0, 16.0),
            style: 12,
        },
        // the glossary `ui.line` worked example, in the section's local frame
        DrawOp::Line {
            from: Point::new(4.0, 22.0),
            to: Point::new(14.0, 22.0),
            style: 13,
        },
    ];
    for (i, line) in lines.iter().enumerate() {
        ops.push(DrawOp::Text {
            position: Point::new(4.0, 30.0 + i as f64 * metrics.line_height),
            style: 11,
            text: line.clone(),
        });
    }
    ops.push(DrawOp::Rect {
        position: Point::new(4.0, 58.0),
        size: Size::new(24.0, 12.0),
        style: 14,
    });
    ops.push(DrawOp::Image {
        position: Point::new(40.0, 58.0),
        image: 16,
        scale: 1,
    });
    log.push(Message::Draw {
        section: card,
        ops: vec![DrawOp::Rect {
            position: Point::new(0.0, 0.0),
            size: Size::new(136.0, 90.0),
            style: 10,
        }],
    });
    log.push(Message::Draw {
        section: content,
        ops,
    });
    log
}

/// An 8×6 RGBA gradient for the fixture (the rgba8 encoding, ADR-0075).
#[cfg(test)]
fn gradient_bitmap() -> Bitmap {
    let (w, h) = (8u32, 6u32);
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            data.extend_from_slice(&[
                (x * 255 / (w - 1)) as u8,
                75,
                130 + (y * 100 / (h - 1)) as u8,
                255,
            ]);
        }
    }
    Bitmap {
        width: w,
        height: h,
        encoding: BitmapEncoding::Rgba8,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raster::source_over;
    use scene::*;

    /// Card id constants for the tests.
    const SCREEN: Id = 1;
    const CARD: Id = 2;
    const BADGE: Id = 3;

    const RED: Rgba = Rgba {
        r: 255,
        g: 0,
        b: 0,
        a: 1.0,
    };
    const BLUE: Rgba = Rgba {
        r: 0,
        g: 0,
        b: 255,
        a: 1.0,
    };

    fn solid_rect_style(id: Id, color: Color) -> Message {
        Message::UploadStyle(
            id,
            Style::Rect(RectStyle {
                fill_color: Some(color),
                ..Default::default()
            }),
        )
    }

    fn rect_op(style: Id, x: f64, y: f64, w: f64, h: f64) -> DrawOp {
        DrawOp::Rect {
            position: Point::new(x, y),
            size: Size::new(w, h),
            style,
        }
    }

    fn red_vs_blue(fb: &Framebuffer) -> (u32, u32) {
        let (mut r, mut b) = (0, 0);
        for j in 0..fb.height {
            for i in 0..fb.width {
                match fb.pixel(i, j) {
                    Some([255, 0, 0, 255]) => r += 1,
                    Some([0, 0, 255, 255]) => b += 1,
                    _ => {}
                }
            }
        }
        (r, b)
    }

    fn setup(fb_size: f64) -> (Compositor, Vec<Message>) {
        let log = vec![
            Message::SetTheme(Theme::classic()),
            solid_rect_style(10, Color::Rgba(RED)),
            solid_rect_style(11, Color::Rgba(BLUE)),
            Message::UpsertSection(Section {
                id: SCREEN,
                position: Point::new(0.0, 0.0),
                size: Size::new(fb_size, fb_size),
                capture: vec![],
                children: vec![CARD],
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
            }),
        ];
        let mut comp = Compositor::new();
        comp.apply_log(&log);
        (comp, log)
    }

    /// ADR-0310: an out-of-range `Child` slot is skipped deterministically
    /// (with a warning) and the rest of the ordered list still paints.
    #[test]
    fn ordered_draw_out_of_range_child_slot_warns_and_skips() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::Draw {
            section: SCREEN,
            ops: vec![DrawOp::Child { index: 9 }, rect_op(10, 0.0, 0.0, 4.0, 4.0)],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(
            fb.pixel(1, 1),
            Some([255, 0, 0, 255]),
            "the primitive after the bad slot still paints"
        );
        assert_eq!(
            comp.take_warnings(),
            vec!["section 1 child slot 9 is out of range; skipped".to_string()]
        );
    }

    #[test]
    fn children_paint_on_top_in_list_order() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![
                rect_op(10, 0.0, 0.0, 10.0, 20.0),
                rect_op(11, 5.0, 0.0, 10.0, 20.0),
            ],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        // blue is on top, so it shows everywhere it draws: x 5..15 = 200 px;
        // red shows only x 0..5 = 100 px
        assert_eq!(red_vs_blue(&fb), (100, 200));

        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![],
        });
        // Draw replaces the batch
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (0, 0));
    }

    #[test]
    fn scroll_commits_route_grab_first_then_capture_gated() {
        let (mut comp, _) = setup(20.0);
        // The plane: captures presses (pan drags) and scroll commits.
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![
                "ui.event.pointer.down".to_string(),
                "ui.event.scrolled".to_string(),
            ],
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 0.0, 0.0, 20.0, 20.0)],
        });

        // Drag-pan: the press grabs the plane; the commit is the grabber's
        // without re-hit-testing (it may land off the section entirely).
        assert_eq!(comp.pointer_down(Point::new(5.0, 5.0)), Some(CARD));
        comp.scroll_commit(Point::new(99.0, 99.0), Point::new(40.0, 30.0), None);
        comp.pointer_up(Point::new(6.0, 6.0));
        let evs = comp.take_events();
        assert_eq!(evs.len(), 3, "down, scrolled, up");
        assert_eq!(evs[0].section, CARD);
        assert_eq!(evs[1].section, CARD);
        assert_eq!(evs[1].kind, EventKind::Scrolled(Point::new(40.0, 30.0)));
        assert_eq!(evs[2].section, CARD, "the release rides the grab");

        // Wheel-style: no grab, routed at the pointer, capture-gated.
        comp.scroll_commit(Point::new(5.0, 5.0), Point::new(10.0, 0.0), Some(CARD));
        assert_eq!(comp.take_events().len(), 1, "over the capturing plane");

        // A non-capturing section is transparent (ADR-0052): the wheel over
        // a plain button falls through to the plane below.
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(10.0, 10.0),
            size: Size::new(5.0, 5.0),
            capture: vec!["ui.event.pointer.down".to_string()],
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
        comp.scroll_commit(Point::new(12.0, 12.0), Point::new(10.0, 0.0), Some(CARD));
        assert_eq!(comp.take_events().len(), 1, "through to the plane");

        // An overlay blocks by capturing the wildcard (ADR-0052's spell):
        // the wheel is addressed to the overlay — the plane never sees it.
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(10.0, 10.0),
            size: Size::new(5.0, 5.0),
            capture: vec!["ui.event.any".to_string()],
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
        comp.scroll_commit(Point::new(12.0, 12.0), Point::new(10.0, 0.0), Some(CARD));
        let evs = comp.take_events();
        assert_eq!(evs.len(), 1, "the overlay captured it");
        assert_eq!(evs[0].section, BADGE, "the plane never sees it");

        // Dead space: the wheel past the plane's extent finds no capturing
        // section (the extent is the content box; the scroll surface is the
        // viewport — a short page still scrolls), so the commit falls to the
        // caller's fallback — the plane. No fallback, no event.
        comp.scroll_commit(Point::new(99.0, 99.0), Point::new(10.0, 0.0), None);
        assert_eq!(comp.take_events().len(), 0, "dropped without a fallback");
        comp.scroll_commit(Point::new(99.0, 99.0), Point::new(10.0, 0.0), Some(CARD));
        let evs = comp.take_events();
        assert_eq!(evs.len(), 1, "dead space falls to the plane");
        assert_eq!(evs[0].section, CARD);
        assert_eq!(evs[0].kind, EventKind::Scrolled(Point::new(10.0, 0.0)));
    }

    #[test]
    fn scroll_thumb_scrub_ghosts_and_commits_one_scrolled_event() {
        // ADR-0317: the thumb captures pointer.down, scrubs provisionally
        // (content translation + thumb ghost), and releases one Scrolled
        // addressed to its armed target when the offset changed.
        let mut comp = Compositor::new();
        let base = |id: Id, pos: Point, size: Size| Section {
            id,
            position: pos,
            size,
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
        };
        let mut root = base(1, Point::new(0.0, 0.0), Size::new(100.0, 100.0));
        root.children = vec![2, 3];
        let mut frame = base(2, Point::new(10.0, 10.0), Size::new(60.0, 40.0));
        frame.children = vec![4];
        let mut armed = base(4, Point::new(0.0, 0.0), Size::new(60.0, 40.0));
        armed.scroll = Some(Scroll {
            offset: Point::new(0.0, 0.0),
            extent: Size::new(60.0, 100.0),
            region: None,
            snap: None,
        });
        let mut thumb = base(3, Point::new(74.0, 10.0), Size::new(4.0, 40.0));
        thumb.capture = vec!["ui.event.pointer.down".to_string()];
        thumb.scroll_thumb = Some(ScrollThumb {
            vertical: true,
            region: None,
        });
        for sec in [root, frame, armed, thumb] {
            comp.apply(&Message::UpsertSection(sec));
        }
        assert_eq!(comp.scroll_thumb_frame(3), Some(3));
        assert_eq!(comp.pointer_down(Point::new(76.0, 15.0)), Some(3));
        comp.pointer_move(Point::new(76.0, 30.0));
        // provisional content translation and thumb ghost are live
        assert!(
            comp.gesture_scrolls()
                .iter()
                .any(|(id, delta)| *id == 4 && delta.y < 0.0)
        );
        comp.pointer_up(Point::new(76.0, 30.0));
        let evs = comp.take_events();
        let scrolled: Vec<_> = evs
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Scrolled(_)))
            .collect();
        assert_eq!(scrolled.len(), 1, "one semantic commit on release");
        assert_eq!(scrolled[0].section, 4, "addressed to the armed target");
        match scrolled[0].kind {
            EventKind::Scrolled(p) => {
                assert!(
                    (p.y - 37.5).abs() < 1e-9,
                    "inverse proportional mapping, got {p:?}"
                );
            }
            _ => unreachable!(),
        }
        comp.clear_scroll_thumb_gesture(3);
        assert!(!comp.gesture_scrolls().iter().any(|(id, _)| *id == 4));
    }

    #[test]
    fn scroll_translation_moves_child_sections_with_the_content() {
        // ADR-0279/0281: a scrolling section translates its child sections by
        // the authoritative offset (and any provisional wheel delta) beneath
        // the fixed frame clip — the history view's row sections are children
        // of its armed roster, so they must ride the content translation.
        let (mut comp, _) = setup(20.0);
        let scrolling = Some(Scroll {
            offset: Point::new(0.0, 10.0),
            extent: Size::new(20.0, 20.0),
            region: None,
            snap: None,
        });
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![BADGE],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: scrolling,
            scroll_thumb: None,
        }));
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(0.0, 10.0),
            size: Size::new(20.0, 10.0),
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
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(10, 0.0, 0.0, 20.0, 10.0)],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(
            fb.pixel(0, 5),
            Some([255, 0, 0, 255]),
            "the child section rides the authoritative offset up into the frame"
        );
        assert_ne!(
            fb.pixel(0, 15),
            Some([255, 0, 0, 255]),
            "the child vacates its untranslated band (no blank top)"
        );

        // The provisional wheel delta translates child sections the same way.
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![BADGE],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: Some(Scroll {
                offset: Point::new(0.0, 0.0),
                extent: Size::new(20.0, 20.0),
                region: None,
                snap: None,
            }),
            scroll_thumb: None,
        }));
        comp.set_gesture_scroll(CARD, Point::new(0.0, -10.0));
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(
            fb.pixel(0, 5),
            Some([255, 0, 0, 255]),
            "provisional scroll translates the child section too"
        );
    }

    #[test]
    fn gesture_pan_paints_translated_but_routes_authoritative() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![
                "ui.event.pointer.down".to_string(),
                "ui.event.scrolled".to_string(),
            ],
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 0.0, 0.0, 10.0, 10.0)],
        });
        let before = comp.paint(Size::new(20.0, 20.0), 1);

        comp.set_gesture_pan(CARD, Point::new(5.0, 3.0));
        let after = comp.paint(Size::new(20.0, 20.0), 1);
        // Translation preserves the ink and moves it.
        let count = |fb: &Framebuffer| {
            let mut n = 0;
            for j in 0..fb.height {
                for i in 0..fb.width {
                    if fb.pixel(i, j) == Some([255, 0, 0, 255]) {
                        n += 1;
                    }
                }
            }
            n
        };
        assert_eq!(count(&before), count(&after), "translation preserves ink");
        assert_ne!(before.data, after.data, "moved");

        // A non-finite offset clears: the glitched paint it would produce
        // (and the JSON-null event payload it rides) are worse than no
        // feedback — the gesture feedback is client arithmetic, trusted
        // exactly as far as it stays finite.
        comp.set_gesture_pan(CARD, Point::new(f64::NAN, 3.0));
        assert!(comp.gesture_pans().is_empty());
        comp.set_gesture_pan(CARD, Point::new(5.0, f64::INFINITY));
        assert!(comp.gesture_pans().is_empty());

        // Hit-testing ignores the provisional offset: the authoritative
        // bounds win. The offset would place the subtree at 5..25 × 3..23;
        // (22, 22) is inside the shifted bounds but outside the
        // authoritative ones — it must not hit.
        assert_eq!(
            comp.pointer_down(Point::new(2.0, 2.0)),
            Some(CARD),
            "the authoritative position wins"
        );
        assert_eq!(
            comp.pointer_down(Point::new(22.0, 22.0)),
            None,
            "provisional offsets are not hit-testable"
        );

        // A zero offset clears; the paint returns to authoritative.
        comp.set_gesture_pan(CARD, Point::default());
        let cleared = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(cleared.data, before.data);
        assert!(comp.gesture_pans().is_empty());

        // Two subtrees ghost at once — the move gesture pairs a chrome
        // morph's frame with its ADR-0057 shadow — and a repeat call for
        // the same id replaces, never duplicates.
        comp.set_gesture_pan(CARD, Point::new(1.0, 0.0));
        comp.set_gesture_pan(CARD, Point::new(2.0, 0.0));
        assert_eq!(comp.gesture_pans().len(), 1, "replaced, not duplicated");
        comp.set_gesture_pan(BADGE, Point::new(4.0, 0.0));
        assert_eq!(comp.gesture_pans().len(), 2, "frame and shadow together");
    }

    #[test]
    fn the_chrome_shadow_outset_is_four_pixels() {
        // ADR-0260: the visible outset is 4 logical pixels, independent of
        // the ring stroke's value (the runtime mirrors both constants).
        assert_eq!(CHROME_SHADOW_OUTSET, 4.0);
        assert_eq!(RESIZE_RING_STROKE, 4.0);
    }

    #[test]
    fn the_slide_grab_jumps_ghosts_and_commits_once() {
        // ADR-0176's classification, compositor-side: a grabber carrying the
        // slider prop is the slide gesture — the press jumps the thumb to the
        // pointer through the gesture-rect channel, moves ghost it with no
        // event, and the release commits one `ui.event.slid` only when the
        // value differs from the thumb's press value. The tag rides off the
        // slider section.
        let mut comp = Compositor::new();
        comp.apply(&Message::UpsertSection(Section {
            id: 1,
            position: Point::new(0.0, 0.0),
            size: Size::new(200.0, 20.0),
            capture: vec![],
            children: vec![2],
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
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(0.0, 0.0),
            size: Size::new(160.0, 20.0),
            capture: vec!["ui.event.pointer.down".to_string()],
            children: vec![3],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: Some("r".into()),
            pressed: None,
            drag: false,
            drag_size: None,
            slider: Some(Slider { min: 0, max: 256 }),
            scroll: None,
            scroll_thumb: None,
        }));
        comp.apply(&Message::UpsertSection(Section {
            id: 3,
            position: Point::new(0.0, 2.0),
            size: Size::new(SLIDER_THUMB_W, SLIDER_THUMB_H),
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
        assert_eq!(comp.slider_frame(2), Some(3));
        assert_eq!(comp.slider_frame(1), None);
        // the press jumps the thumb to the pointer: x 80 -> left 76, value
        // round(76/152*255) = 128
        assert_eq!(comp.pointer_down(Point::new(80.0, 10.0)), Some(2));
        assert_eq!(
            comp.gesture_rect(),
            Some((3, Rect::new(76.0, 2.0, SLIDER_THUMB_W, SLIDER_THUMB_H)))
        );
        // a drag back to the start ghosts the thumb there with no event;
        // the release names the value the thumb already showed at the press
        // (0) — zero delta, nothing commits
        comp.pointer_move(Point::new(0.0, 10.0));
        assert_eq!(
            comp.gesture_rect(),
            Some((3, Rect::new(0.0, 2.0, SLIDER_THUMB_W, SLIDER_THUMB_H)))
        );
        comp.pointer_up(Point::new(0.0, 10.0));
        let evs = comp.take_events();
        assert!(!evs.iter().any(|e| matches!(e.kind, EventKind::Slid { .. })));
        assert!(
            evs.iter()
                .any(|e| matches!(e.kind, EventKind::PointerUp(_)))
        );
        // a press-and-release on a new value commits exactly one tagged slid
        comp.pointer_down(Point::new(80.0, 10.0));
        comp.pointer_up(Point::new(80.0, 10.0));
        let evs = comp.take_events();
        let slid: Vec<_> = evs
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Slid { .. }))
            .collect();
        assert_eq!(slid.len(), 1);
        assert_eq!(slid[0].section, 2);
        assert_eq!(
            slid[0].kind,
            EventKind::Slid {
                value: 128,
                tag: Some("r".into())
            }
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e.kind, EventKind::Click { .. }))
        );
        // a zero-delta release on the thumb's own value commits nothing
        comp.pointer_down(Point::new(0.0, 10.0));
        comp.pointer_up(Point::new(0.0, 10.0));
        let evs = comp.take_events();
        assert!(!evs.iter().any(|e| matches!(e.kind, EventKind::Slid { .. })));
    }

    #[test]
    fn the_tear_grab_commits_torn_and_suppresses_move_and_click() {
        // ADR-0141's classification, compositor-side: a drag-stamped
        // grabber owns the release — one ui.event.torn on a non-zero-delta
        // release (the root point, rounded), no moved even though the drag
        // frame captures it, no click; a zero-delta release emits nothing.
        let mut comp = Compositor::new();
        let frame = |id: Id, capture: &[&str], children: &[Id]| Section {
            id,
            position: Point::new(10.0, 10.0),
            size: Size::new(80.0, 60.0),
            capture: capture.iter().map(|s| s.to_string()).collect(),
            children: children.to_vec(),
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
        };
        comp.apply(&Message::UpsertSection(frame(
            1,
            &["ui.event.pointer.down", "ui.event.moved"],
            &[2],
        )));
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(5.0, 5.0),
            size: Size::new(40.0, 20.0),
            capture: vec!["ui.event.pointer.down".to_string()],
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: None,
            pressed: None,
            drag: true,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        // the tear classification beats the move gesture's
        assert_eq!(comp.tear_frame(2), Some(2));
        assert_eq!(comp.tear_frame(1), None);
        comp.pointer_down(Point::new(20.0, 20.0)); // the cell
        comp.pointer_move(Point::new(43.7, 41.2));
        comp.pointer_up(Point::new(43.7, 41.2));
        let evs = comp.take_events();
        assert!(
            !evs.iter()
                .any(|e| matches!(e.kind, EventKind::Moved(_) | EventKind::Click { .. })),
            "the tear owns the release: {evs:?}"
        );
        assert_eq!(
            evs.last().map(|e| e.kind.clone()),
            Some(EventKind::Torn {
                at: Point::new(44.0, 41.0),
                corner: Point::new(39.0, 36.0),
            }),
            "the release point and the ghost's corner, both root coordinates"
        );
        // the zero-delta release commits nothing when the grabber
        // captures no click (the table cells' posture)
        comp.pointer_down(Point::new(20.0, 20.0));
        comp.pointer_up(Point::new(20.0, 20.0));
        let evs = comp.take_events();
        assert!(
            !evs.iter().any(|e| matches!(
                e.kind,
                EventKind::Torn { .. } | EventKind::Moved(_) | EventKind::Click { .. }
            )),
            "a captureless cell click is not a tear: {evs:?}"
        );
    }

    #[test]
    fn the_zero_delta_tear_release_delivers_the_grabber_addressed_click() {
        // ADR-0273: a drag-stamped section that also captures click keeps
        // its click on a zero-delta release — grabber-addressed, its tag
        // riding, frame-local payload — while a moved release still emits
        // only Torn. A captureless drag-stamped section remains silent.
        let mut comp = Compositor::new();
        comp.apply(&Message::UpsertSection(Section {
            id: 1,
            position: Point::new(10.0, 10.0),
            size: Size::new(80.0, 60.0),
            capture: vec!["ui.event.pointer.down".to_string()],
            children: vec![2],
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
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(5.0, 5.0),
            size: Size::new(40.0, 20.0),
            capture: vec![
                "ui.event.pointer.down".to_string(),
                "ui.event.pointer.move".to_string(),
                "ui.event.click".to_string(),
            ],
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: Some("value".to_string()),
            pressed: None,
            drag: true,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        comp.pointer_down(Point::new(20.0, 20.0));
        comp.pointer_up(Point::new(20.0, 20.0));
        let evs = comp.take_events();
        assert!(
            !evs.iter()
                .any(|e| matches!(e.kind, EventKind::Torn { .. } | EventKind::Moved(_))),
            "a zero-delta release is not a tear: {evs:?}"
        );
        let click = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the zero-delta tear release delivers the click");
        assert_eq!(click.section, 2, "grabber-addressed");
        assert_eq!(
            click.kind,
            EventKind::Click {
                at: Point::new(5.0, 5.0),
                tag: Some("value".into()),
            }
        );
        // a moved release still tears and suppresses the click
        comp.pointer_down(Point::new(20.0, 20.0));
        comp.pointer_move(Point::new(30.0, 25.0));
        comp.pointer_up(Point::new(30.0, 25.0));
        let evs = comp.take_events();
        assert!(evs.iter().any(|e| matches!(e.kind, EventKind::Torn { .. })));
        assert!(
            !evs.iter()
                .any(|e| matches!(e.kind, EventKind::PointerMove(_))),
            "the tear suppresses view-bound pointer.move even when the grabber captures it: {evs:?}"
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e.kind, EventKind::Click { .. })),
            "the moved tear suppresses the click: {evs:?}"
        );
    }

    #[test]
    fn tear_ghost_grows_to_the_spawn_rect_and_reanchors_at_the_grab() {
        // ADR-0278: the drag ghost previews the spawn rect (drag_size, else
        // the section bounds), anchored around the press point so the
        // pointer keeps the same fractional grip; the release corner is the
        // ghost's rounded top-left. The outline accepts a zero offset for a
        // stamped section so the grown ghost shows at the grab itself.
        let mut comp = Compositor::new();
        comp.apply(&Message::UpsertSection(Section {
            id: 1,
            position: Point::new(0.0, 0.0),
            size: Size::new(400.0, 300.0),
            capture: vec![],
            children: vec![2],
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
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(10.0, 10.0),
            size: Size::new(40.0, 20.0),
            capture: vec!["ui.event.pointer.down".to_string()],
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: None,
            pressed: None,
            drag: true,
            drag_size: Some(Size::new(120.0, 80.0)),
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        // press at root (20, 15): local (10, 5) of (40, 20) -> scaled grip
        // (30, 20) in the (120, 80) spawn rect.
        assert_eq!(comp.pointer_down(Point::new(20.0, 15.0)), Some(2));
        let _ = comp.take_events();
        comp.set_gesture_outline(2, Point::default());
        assert_eq!(
            comp.gesture_outline(),
            Some((2, Point::default())),
            "a stamped section's outline accepts zero offset (the grab preview)"
        );
        let band = comp.outline_band(2, Point::default()).expect("band");
        assert_eq!(
            (band.x0, band.y0, band.x1, band.y1),
            (-10.0, -5.0, 110.0, 75.0),
            "the ghost grows around the pointer at the grab"
        );
        let band = comp.outline_band(2, Point::new(5.0, 3.0)).expect("band");
        assert_eq!(
            (band.x0, band.y0, band.x1, band.y1),
            (-5.0, -2.0, 115.0, 78.0),
            "the ghost rides the pointer delta"
        );
        comp.pointer_move(Point::new(100.0, 70.0));
        comp.pointer_up(Point::new(100.0, 70.0));
        let torn = comp.take_events();
        assert!(
            torn.iter().any(|e| matches!(
                e.kind,
                EventKind::Torn {
                    at: Point { x: 100.0, y: 70.0 },
                    corner: Point { x: 70.0, y: 50.0 },
                }
            )),
            "the release corner is ghost top-left = release minus scaled grip: {torn:?}"
        );
    }

    #[test]
    fn gesture_outline_paints_the_drag_outline() {
        // ADR-0061's second ghost channel: the frame's bounding box as a
        // 1-logical-pixel foreground outline, floating above the painted
        // scene and translated with the ghost. Not a section — routing
        // never sees it; a zero offset clears it.
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(10.0, 10.0),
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 2.0, 2.0, 6.0, 6.0)],
        });
        let before = comp.paint(Size::new(20.0, 20.0), 1);
        // No outline at (0,0) yet — the frame's outermost row/column is
        // clear (the red card sits at (2,2), inside the bounds).
        assert_eq!(before.pixel(0, 0), Some([0, 0, 0, 0]));

        comp.set_gesture_outline(CARD, Point::new(5.0, 3.0));
        let after = comp.paint(Size::new(20.0, 20.0), 1);
        // The outline hugs the bounds translated by (5, 3): the bounds'
        // outermost pixels (5..15, 3..13) are foreground, the interior is
        // untouched.
        let black = [0, 0, 0, 255];
        assert_eq!(after.pixel(5, 3), Some(black), "top edge");
        assert_eq!(after.pixel(14, 3), Some(black), "top edge, far corner");
        assert_eq!(after.pixel(5, 12), Some(black), "bottom edge");
        assert_eq!(after.pixel(14, 12), Some(black), "bottom edge, far corner");
        assert_eq!(after.pixel(5, 8), Some(black), "left edge");
        assert_eq!(after.pixel(14, 8), Some(black), "right edge");
        assert_eq!(
            after.pixel(6, 6),
            Some([255, 0, 0, 255]),
            "the interior keeps the scene"
        );
        assert_eq!(
            after.pixel(10, 8),
            Some([0, 0, 0, 0]),
            "the untouched interior stays clear"
        );
        assert_eq!(
            after.pixel(1, 1),
            Some([0, 0, 0, 0]),
            "nothing outside the bounds"
        );

        // The outline previews the snapped commit: the paint rounds
        // `position + offset` to the whole-number origin — the same sum the
        // release's moved payload rounds (drag positioning snaps to whole
        // numbers) — so a fractional pointer delta still ghosts on the grid.
        comp.set_gesture_outline(CARD, Point::new(5.5, 3.4));
        let snapped = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(
            snapped.pixel(6, 3),
            Some(black),
            "the fractional offset paints rounded"
        );
        assert_eq!(
            snapped.pixel(5, 3),
            Some([255, 0, 0, 255]),
            "the unrounded position reverts to the scene"
        );

        // A repeat call replaces; a zero offset clears, restoring the
        // authoritative paint.
        comp.set_gesture_outline(CARD, Point::new(1.0, 1.0));
        assert_eq!(comp.gesture_outline(), Some((CARD, Point::new(1.0, 1.0))));
        comp.set_gesture_outline(CARD, Point::default());
        assert_eq!(comp.gesture_outline(), None);
        let cleared = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(cleared.data, before.data);

        // A non-finite offset clears (the pans' NaN guard).
        comp.set_gesture_outline(CARD, Point::new(f64::NAN, 3.0));
        assert_eq!(comp.gesture_outline(), None);
    }

    // -----------------------------------------------------------------------
    // ADR-0074, the pure-local resize gesture: the ring is the hit zone
    // (band-only routing), the walk names it as the commit's subject, the
    // commit snaps the moving edges and floors at the 1×1 frame, and the
    // ghost override slides or stretches the ring above the scene.

    /// The windowed gesture scene (ADR-0250/0252): a plane (the root's
    /// first child, scrolled-captured — the walk's plane recognition), one
    /// morph frame (pointer.down only), its paired window bar before it
    /// (pointer.down + moved) and its paired ring after it (pointer.down +
    /// resized) wrapping the frame by the 4px stroke. World coords: the
    /// frame [50,110)×[50,90), the bar [50,110)×[34,50), the ring
    /// [46,114)×[46,94).
    fn resize_scene() -> (Compositor, Id, Id, Id) {
        let mut comp = Compositor::new();
        let sec =
            |id: Id, x: f64, y: f64, w: f64, h: f64, capture: &[&str], children: &[Id]| Section {
                id,
                position: Point::new(x, y),
                size: Size::new(w, h),
                capture: capture.iter().map(|s| s.to_string()).collect(),
                children: children.to_vec(),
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
            };
        comp.apply(&Message::UpsertSection(sec(
            1,
            0.0,
            0.0,
            200.0,
            200.0,
            &[],
            &[2],
        )));
        comp.apply(&Message::UpsertSection(sec(
            2,
            10.0,
            10.0,
            180.0,
            180.0,
            &["ui.event.pointer.down", "ui.event.scrolled"],
            &[5, 3, 4],
        )));
        comp.apply(&Message::UpsertSection(sec(
            3,
            40.0,
            40.0,
            60.0,
            40.0,
            &["ui.event.pointer.down"],
            &[],
        )));
        comp.apply(&Message::UpsertSection(sec(
            4,
            36.0,
            36.0,
            68.0,
            48.0,
            &["ui.event.pointer.down", "ui.event.resized"],
            &[],
        )));
        comp.apply(&Message::UpsertSection(sec(
            5,
            40.0,
            24.0,
            60.0,
            16.0,
            &["ui.event.pointer.down", "ui.event.moved"],
            &[],
        )));
        (comp, 2, 3, 4)
    }

    #[test]
    fn windowed_gestures_bar_moves_ring_resizes_body_is_dead() {
        // The three windowed press zones (ADR-0250/0252): a body press
        // grabs the frame and a body drag commits nothing (moved dropped);
        // the bar press grabs the bar, whose drag_frame pairing names the
        // frame, and commits one moved of the frame's new position; the
        // ring's edge band commits one resized.
        let (mut comp, _plane, frame, ring) = resize_scene();
        assert_eq!(comp.pointer_down(Point::new(70.0, 70.0)), Some(frame));
        comp.take_events();
        comp.pointer_move(Point::new(77.4, 74.9));
        comp.pointer_up(Point::new(77.4, 74.9));
        let evs = comp.take_events();
        assert!(
            !evs.iter().any(|e| matches!(e.kind, EventKind::Moved(_))),
            "a body drag is the dead window gesture"
        );

        let bar = 5;
        assert_eq!(comp.pointer_down(Point::new(70.0, 40.0)), Some(bar));
        comp.take_events();
        comp.pointer_move(Point::new(77.4, 44.9));
        comp.pointer_up(Point::new(77.4, 44.9));
        let moved = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the bar drag commits the move");
        assert_eq!(moved.section, bar);
        assert_eq!(
            moved.kind,
            EventKind::Moved(Point::new(47.0, 45.0)),
            "frame position + the snapped delta"
        );

        // The right band: the anchored edges stay exact, the moving edge
        // carries the delta snapped to whole numbers.
        assert_eq!(comp.pointer_down(Point::new(111.5, 70.0)), Some(ring));
        comp.take_events();
        comp.pointer_move(Point::new(119.0, 73.0));
        comp.pointer_up(Point::new(119.0, 73.0));
        let resized = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Resized(_)))
            .expect("the band drag commits the resize");
        assert_eq!(resized.section, ring);
        assert_eq!(
            resized.kind,
            EventKind::Resized(Rect::new(36.0, 36.0, 76.0, 48.0)),
            "right edge +7.5 rounds to x2 112; the anchored edges exact, parent-relative"
        );

        // A corner press names two moving edges.
        comp.pointer_down(Point::new(112.0, 91.0));
        comp.take_events();
        comp.pointer_up(Point::new(118.0, 86.5));
        let resized = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Resized(_)))
            .expect("the corner drag commits the resize");
        assert_eq!(
            resized.kind,
            EventKind::Resized(Rect::new(36.0, 36.0, 74.0, 44.0)),
            "x2 rounds 119.5 to 120, y2 rounds 89.5 to 90 (half away from zero)"
        );

        // The bar-paired ring's top-middle gap (ADR-0250): the ring does
        // not win the top-mid span — the overlapping bar does
        // (pointer-down+moved, so a press there moves), while the top
        // corner nub still routes to the ring.
        assert_eq!(
            comp.pointer_down(Point::new(80.0, 48.0)),
            Some(bar),
            "top-mid falls through the ring to the bar"
        );
        comp.take_events();
        assert_eq!(
            comp.pointer_down(Point::new(47.0, 48.0)),
            Some(ring),
            "a top corner nub remains a resize zone"
        );
        comp.take_events();
    }

    #[test]
    fn the_resize_commit_floors_without_flipping() {
        let (mut comp, _plane, _frame, ring) = resize_scene();
        // The right band dragged far past the left edge: the moving edge
        // gives way at the 1×1 frame floor (9 in ring space) — no flip, the
        // anchored edge staying put.
        comp.pointer_down(Point::new(111.0, 70.0));
        comp.take_events();
        comp.pointer_up(Point::new(30.0, 70.0));
        let resized = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Resized(_)))
            .expect("the floor clamps the resize");
        assert_eq!(
            resized.kind,
            EventKind::Resized(Rect::new(36.0, 36.0, 9.0, 48.0)),
            "the moving edge stops at the floor"
        );

        // A zero-delta band press commits nothing: a ring press-release is
        // a select (the press and the release alone).
        comp.pointer_down(Point::new(111.0, 70.0));
        comp.pointer_up(Point::new(111.0, 70.0));
        let evs = comp.take_events();
        assert!(
            !evs.iter().any(|e| matches!(e.kind, EventKind::Resized(_))),
            "zero-delta suppression"
        );
        assert_eq!(
            kinds(&evs),
            vec![
                ("ui.event.pointer.down", ring),
                ("ui.event.pointer.up", ring)
            ],
            "a band press-release is a press and a release, nothing else"
        );
    }

    #[test]
    fn the_ring_ghost_paints_the_override_and_suppresses_the_scene() {
        // The ghost channel (ADR-0074): the overridden section's scene paint
        // suppresses and the ghost re-emits its own op's style at the
        // overriding rect — the ring sliding with a move drag or stretching
        // with a resize, above the scene; hit-testing ignores it; a
        // degenerate rect restores the authoritative paint.
        let (mut comp, _) = setup(30.0);
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(10.0, 10.0),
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 2.0, 2.0, 6.0, 6.0)],
        });
        let before = comp.paint(Size::new(30.0, 30.0), 1);
        assert_eq!(
            before.pixel(4, 4),
            Some([255, 0, 0, 255]),
            "the scene paints"
        );

        comp.set_gesture_rect(CARD, Rect::new(14.0, 6.0, 10.0, 6.0));
        let ghosted = comp.paint(Size::new(30.0, 30.0), 1);
        assert_eq!(
            ghosted.pixel(4, 4),
            Some([0, 0, 0, 0]),
            "the scene paint suppresses — no stale second ring"
        );
        assert_eq!(
            ghosted.pixel(18, 8),
            Some([255, 0, 0, 255]),
            "the ghost paints the op's style at the overriding rect"
        );
        // Hit-testing ignores the ghost: the authoritative bounds win.
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(10.0, 10.0),
            capture: vec!["ui.event.pointer.down".into()],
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
        assert_eq!(
            comp.pointer_down(Point::new(18.0, 8.0)),
            None,
            "the ghost's rect is not hit-testable"
        );
        assert_eq!(
            comp.pointer_down(Point::new(4.0, 4.0)),
            Some(CARD),
            "the authoritative position wins"
        );

        // A degenerate rect clears; the paint returns to authoritative.
        comp.set_gesture_rect(CARD, Rect::new(0.0, 0.0, 0.0, 0.0));
        assert_eq!(comp.gesture_rect(), None);
        let cleared = comp.paint(Size::new(30.0, 30.0), 1);
        assert_eq!(cleared.data, before.data);
        // NaN clears (the JSON-null poison guard).
        comp.set_gesture_rect(CARD, Rect::new(f64::NAN, 0.0, 5.0, 5.0));
        assert_eq!(comp.gesture_rect(), None);
    }

    #[test]
    fn the_ghost_forms_translate_by_the_ancestor_chain() {
        // ADR-0104's forcing case: the overriding rect is the ring's
        // PARENT-relative rect and the outline rides the section's root
        // position — both translate by the accumulated ancestor chain, so
        // a ghost inside a translated plane (the resize_scene's plane sits
        // at (10, 10); an embed's nested plane is the real instance) paints
        // where the ring will land, not where the raw coordinates happen to
        // fall on the screen. At the base plane's origin the old raw
        // arithmetic agreed by coincidence; here it would paint ten pixels
        // up-left of the authoritative paint.
        let (mut comp, _plane, frame, ring) = resize_scene();
        comp.apply(&Message::SetTheme(Theme::classic()));
        // The ring's full-bounds rect op (the assembly contract), solid red
        // so the ghost's placement reads off the pixels.
        comp.apply(&solid_rect_style(10, Color::Rgba(RED)));
        comp.apply(&Message::Draw {
            section: ring,
            ops: vec![rect_op(10, 0.0, 0.0, 68.0, 48.0)],
        });
        comp.paint(Size::new(200.0, 200.0), 1);
        let r = comp.section(ring).expect("ring").clone();
        // The ghost rect equal to the ring's own (parent-relative) rect
        // lands exactly on the authoritative paint: red at (108, 90) —
        // inside the chain-translated placement (root 46..114 × 46..94),
        // outside the raw coordinates the old arithmetic painted
        // (36..104 × 36..84), where the suppressed authoritative paint
        // would leave nothing.
        comp.set_gesture_rect(
            ring,
            Rect::new(r.position.x, r.position.y, r.size.w, r.size.h),
        );
        let ghosted = comp.paint(Size::new(200.0, 200.0), 1);
        let red = [255, 0, 0, 255];
        assert_eq!(
            ghosted.pixel(108, 90),
            Some(red),
            "the ring ghost translates by the ancestor chain"
        );
        comp.set_gesture_rect(ring, Rect::new(0.0, 0.0, 0.0, 0.0));

        // The drag outline: the frame's root bounds (50, 50) plus the
        // offset — the corner at (54, 54), over the ring's red; the old
        // parent-relative arithmetic would have painted (44, 44).
        comp.set_gesture_outline(frame, Point::new(4.0, 4.0));
        let out = comp.paint(Size::new(200.0, 200.0), 1);
        let black = [0, 0, 0, 255];
        assert_eq!(
            out.pixel(54, 54),
            Some(black),
            "the outline hugs the frame's root bounds translated by the offset"
        );
        assert_ne!(
            out.pixel(44, 44),
            Some(black),
            "the old parent-relative arithmetic painted here — wrong under the chain"
        );
    }

    #[test]
    fn reorder_flips_z_order() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: SCREEN,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![CARD, BADGE],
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
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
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
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 0.0, 0.0, 10.0, 20.0)],
        });
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(11, 5.0, 0.0, 10.0, 20.0)],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (100, 200)); // badge (blue) on top
        comp.apply(&Message::ReorderChildren {
            parent: SCREEN,
            order: vec![BADGE, CARD],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (200, 100)); // now card (red) on top: blue shows x 10..15
        assert_eq!(comp.take_warnings().len(), 0);
    }

    #[test]
    fn sections_translate_and_clip_descendants() {
        let (mut comp, _) = setup(20.0);
        // card at (5,5), size 10×10; its ops are in card-local coordinates
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(5.0, 5.0),
            size: Size::new(10.0, 10.0),
            capture: vec![],
            children: vec![BADGE],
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 0.0, 0.0, 10.0, 10.0)],
        });
        // badge local rect pokes out of the card: clipped at the card bound
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(5.0, 5.0),
            size: Size::new(10.0, 10.0),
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
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(11, 0.0, 0.0, 10.0, 10.0)],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (75, 25)); // red 10×10; blue clipped to the 5×5 overlap
        assert_eq!(fb.pixel(14, 14), Some(source_over([0, 0, 0, 0], BLUE)));
        assert_eq!(
            fb.pixel(15, 15),
            Some([0, 0, 0, 0]),
            "just past the clip: untouched, transparent"
        );
        assert_eq!(comp.take_warnings().len(), 0);
    }

    #[test]
    fn upsert_replaces_structure_and_ops() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(2.0, 2.0),
            size: Size::new(8.0, 8.0),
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 0.0, 0.0, 8.0, 8.0)],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (64, 0));
        // replace wholesale: new geometry, empty ops
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(12.0, 2.0),
            size: Size::new(8.0, 8.0),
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (0, 0));
        let card = comp.section(CARD).unwrap();
        assert_eq!((card.position.x, card.position.y), (12.0, 2.0));
    }

    #[test]
    fn delete_removes_the_subtree() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![BADGE],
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
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(0.0, 0.0),
            size: Size::new(10.0, 10.0),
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 0.0, 0.0, 20.0, 20.0)],
        });
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(11, 0.0, 0.0, 10.0, 10.0)],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (300, 100));

        comp.apply(&Message::DeleteSection(CARD));
        assert!(comp.section(CARD).is_none());
        assert!(
            comp.section(BADGE).is_none(),
            "subtree goes with the parent"
        );
        assert_eq!(
            comp.section(SCREEN).unwrap().children,
            Vec::<Id>::new(),
            "stale references swept"
        );
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (0, 0));
        assert_eq!(comp.take_warnings().len(), 0);
    }

    #[test]
    fn dangling_references_warn_and_skip() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![99],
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 0.0, 0.0, 20.0, 20.0)],
        });
        let fb = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(&fb), (400, 0));
        let warns = comp.take_warnings();
        assert_eq!(warns.len(), 1, "dangling child id warns once: {warns:?}");

        // missing style: the op skips with a warning, the rest still paints
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(77, 0.0, 0.0, 5.0, 5.0)],
        });
        comp.paint(Size::new(20.0, 20.0), 1);
        assert!(
            comp.take_warnings()
                .iter()
                .any(|w| w.contains("missing style 77"))
        );
    }

    #[test]
    fn reorder_validates_its_order() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![BADGE],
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
        // unknown id dropped; omitted child appended
        comp.apply(&Message::ReorderChildren {
            parent: CARD,
            order: vec![42],
        });
        assert_eq!(comp.section(CARD).unwrap().children, vec![BADGE]);
        assert_eq!(comp.take_warnings().len(), 2);
        comp.apply(&Message::ReorderChildren {
            parent: 999,
            order: vec![],
        });
        assert_eq!(comp.take_warnings().len(), 1);
    }

    /// The pressed-chrome test scene (ADR-0139): a 20×20 screen (the
    /// frame — it captures the press) with a 10×10 button child at (5, 5)
    /// capturing the click. The button's resting card paints style 10 (the
    /// RED fill) so the pressed substitution to style 11 (BLUE) reads as a
    /// pixel flip; a text op rides so the label arm is exercised.
    fn pressed_scene(pressed: Option<PressedChrome>, button_capture: &[&str]) -> Compositor {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UploadStyle(
            20,
            Style::Text(TextStyle {
                font_face: 1,
                font_size: 8.0,
                font_style: vec![],
                text_color: Color::Foreground,
            }),
        ));
        // the frame captures the press (the union's stand-in): the button
        // captures click-only, so a press on it grabs the frame — the
        // ADR-0127 retarget case the pressed rule must track
        comp.apply(&Message::UpsertSection(Section {
            id: SCREEN,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec!["ui.event.pointer.down".to_string()],
            children: vec![2],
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
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(5.0, 5.0),
            size: Size::new(10.0, 10.0),
            capture: button_capture.iter().map(|s| s.to_string()).collect(),
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: None,
            pressed,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        comp.apply(&Message::Draw {
            section: 2,
            ops: vec![
                rect_op(10, 0.0, 0.0, 10.0, 10.0),
                DrawOp::Text {
                    position: Point::new(1.0, 1.0),
                    style: 20,
                    text: "x".to_string(),
                },
            ],
        });
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        comp
    }

    #[test]
    fn the_pressed_button_inverts_while_grabbed_and_rests_at_release() {
        let mut comp = pressed_scene(
            Some(PressedChrome {
                card: 11,
                label: 20,
            }),
            &["ui.event.click"],
        );
        // rest: the card's own fill (RED) — the prop alone paints nothing
        assert_eq!(red_vs_blue(comp.backing().unwrap()), (100, 0));
        // press: the frame grabs (the button captures click-only, the press
        // rides the subtree union), and the click retarget's winner is the
        // stamped button — the card flips to the pressed fill
        comp.pointer_down(Point::new(10.0, 10.0));
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        assert_eq!(
            red_vs_blue(comp.backing().unwrap()),
            (0, 100),
            "the grab paints the stamped button pressed"
        );
        // release: the form dies with the grab — the rest paint returns
        comp.pointer_up(Point::new(10.0, 10.0));
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(comp.backing().unwrap()), (100, 0));
    }

    #[test]
    fn the_pressed_hilite_follows_the_live_pointer() {
        let mut comp = pressed_scene(
            Some(PressedChrome {
                card: 11,
                label: 20,
            }),
            &["ui.event.click"],
        );
        comp.pointer_down(Point::new(10.0, 10.0));
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(comp.backing().unwrap()), (0, 100));
        // a grabbed move off the stamped section un-inverts it — the frame
        // still owns the stream, and the subject re-resolves at the pointer
        comp.pointer_move(Point::new(2.0, 2.0));
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        assert_eq!(
            red_vs_blue(comp.backing().unwrap()),
            (100, 0),
            "off the section, the hilite lifts"
        );
        // back on, it returns; the TrackControl posture
        comp.pointer_move(Point::new(10.0, 10.0));
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(comp.backing().unwrap()), (0, 100));
    }

    #[test]
    fn a_plain_grab_paints_nothing_pressed() {
        // no stamp anywhere: the grab routes, the paint never changes
        let mut comp = pressed_scene(None, &["ui.event.click"]);
        comp.pointer_down(Point::new(10.0, 10.0));
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        assert!(comp.grab().is_some(), "the press still grabs");
        assert_eq!(
            red_vs_blue(comp.backing().unwrap()),
            (100, 0),
            "an unstamped scene paints no pressed form"
        );
    }

    #[test]
    fn a_press_stamp_without_click_capture_paints_nothing() {
        // the stamp is dead data over a captureless section: the routing
        // scope (the click retarget's winner) never reaches it — the
        // captureless-disabled posture extended to the press
        let mut comp = pressed_scene(
            Some(PressedChrome {
                card: 11,
                label: 20,
            }),
            &[],
        );
        comp.pointer_down(Point::new(10.0, 10.0));
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        assert_eq!(red_vs_blue(comp.backing().unwrap()), (100, 0));
    }

    #[test]
    fn the_move_drag_silences_pressed() {
        // a grab whose drag frame opts into `moved` — the select-mode morph
        // drag — is not a click press: the pressed rule declines entirely,
        // so dragging a morph never leaves its buttons inverted
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![
                "ui.event.pointer.down".to_string(),
                "ui.event.moved".to_string(),
            ],
            children: vec![3],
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
        comp.apply(&Message::UpsertSection(Section {
            id: 3,
            position: Point::new(5.0, 5.0),
            size: Size::new(10.0, 10.0),
            capture: vec!["ui.event.click".to_string()],
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: None,
            pressed: Some(PressedChrome {
                card: 11,
                label: 20,
            }),
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        comp.apply(&Message::Draw {
            section: 3,
            ops: vec![rect_op(10, 0.0, 0.0, 10.0, 10.0)],
        });
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        comp.pointer_down(Point::new(10.0, 10.0));
        comp.paint_delta(Size::new(20.0, 20.0), 1);
        assert_eq!(
            red_vs_blue(comp.backing().unwrap()),
            (100, 0),
            "the move-drag grab paints no pressed form"
        );
    }

    #[test]
    fn delta_messages_converge_to_the_one_shot_scene() {
        // Building the demo scene in one shot vs. arriving via replace +
        // reorder deltas must paint identically.
        let log = fixture_log();
        let mut one_shot = Compositor::new();
        one_shot.apply_log(&log);

        let mut delta = Compositor::new();
        delta.apply_log(&log[..log.len() - 1]);
        // re-emit the content section's ops shuffled (same set), then
        // restored; and re-upsert the screen section — the cache must land
        // in the same state
        let content_ops = match log.last().unwrap() {
            Message::Draw { ops, .. } => ops.clone(),
            _ => unreachable!(),
        };
        let mut shuffled = content_ops.clone();
        shuffled.reverse();
        delta.apply(&Message::Draw {
            section: 2,
            ops: shuffled,
        });
        delta.apply(&Message::Draw {
            section: 2,
            ops: content_ops,
        });
        delta.apply(&Message::ReorderChildren {
            parent: 100,
            order: vec![1],
        });

        let a = one_shot.paint(Size::new(160.0, 110.0), 2);
        let b = delta.paint(Size::new(160.0, 110.0), 2);
        assert_eq!(a, b, "the cache is a reproducible function of the log");
    }

    #[test]
    fn replay_is_deterministic_across_compositors() {
        let log = fixture_log();
        let mut a = Compositor::new();
        let mut b = Compositor::new();
        a.apply_log(&log);
        for msg in &log {
            b.apply(msg);
        }
        assert_eq!(
            a.paint(Size::new(160.0, 110.0), 3),
            b.paint(Size::new(160.0, 110.0), 3)
        );
        // and replaying the log again on top converges (upserts are replaces)
        a.apply_log(&log);
        assert_eq!(
            a.paint(Size::new(160.0, 110.0), 3),
            b.paint(Size::new(160.0, 110.0), 3)
        );
    }

    #[test]
    fn theme_upload_recolors_at_repaint() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UploadStyle(
            12,
            Style::Rect(RectStyle {
                fill_color: Some(Color::Tone), // slot: resolves at draw time
                ..Default::default()
            }),
        ));
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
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
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(12, 0.0, 0.0, 20.0, 20.0)],
        });
        let classic = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(classic.pixel(5, 5), Some([75, 75, 130, 255]));
        comp.apply(&Message::SetTheme(Theme {
            background: Rgba::new(0, 0, 0, 1.0),
            tint: Rgba::new(255, 255, 255, 1.0),
            tone: Rgba::new(200, 10, 10, 1.0),
            foreground: Rgba::new(255, 255, 255, 1.0),
        }));
        let recolored = comp.paint(Size::new(20.0, 20.0), 1);
        assert_eq!(recolored.pixel(5, 5), Some([200, 10, 10, 255]));
    }

    #[test]
    fn fixture_paints_clean() {
        let mut comp = Compositor::new();
        comp.apply_log(&fixture_log());
        let fb = comp.paint(Size::new(160.0, 110.0), 4);
        assert_eq!((fb.width, fb.height), (640, 440));
        assert!(
            comp.take_warnings().is_empty(),
            "the demo scene references only defined resources"
        );
        // the card's fill came from the theme slot (a point above the content
        // section, clear of the border stroke)
        assert_eq!(fb.pixel(120, 56), Some([255, 255, 255, 255]));
        // and the top border is the tone slot, inset 2 logical px at scale 4
        assert_eq!(fb.pixel(120, 44), Some([75, 75, 130, 255]));
    }

    // -----------------------------------------------------------------------
    // ADR-0052: the event half — capture-set routing, the grab, and focus.

    /// The event test scene: a transparent root `100×100`; child A `40×40` at
    /// (10,10) capturing pointer down/up/click; child B `40×40` at (30,30)
    /// capturing `ui.event.any` — overlapping A's bottom-right corner, and
    /// painted after it (on top).
    fn event_scene() -> Compositor {
        let mut comp = Compositor::new();
        let section = |id: Id, x: f64, y: f64, capture: &[&str]| Section {
            id,
            position: Point::new(x, y),
            size: Size::new(40.0, 40.0),
            capture: capture.iter().map(|s| s.to_string()).collect(),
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
        };
        comp.apply(&Message::UpsertSection(Section {
            id: 1,
            position: Point::new(0.0, 0.0),
            size: Size::new(100.0, 100.0),
            capture: vec![],
            children: vec![2, 3],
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
        comp.apply(&Message::UpsertSection(section(
            2,
            10.0,
            10.0,
            &[
                "ui.event.pointer.down",
                "ui.event.pointer.up",
                "ui.event.click",
                "ui.event.key",
            ],
        )));
        comp.apply(&Message::UpsertSection(section(
            3,
            30.0,
            30.0,
            &["ui.event.any"],
        )));
        comp
    }

    fn kinds(events: &[Event]) -> Vec<(&'static str, Id)> {
        events.iter().map(|e| (e.kind.ident(), e.section)).collect()
    }

    #[test]
    fn routing_picks_the_topmost_capturing_section() {
        let mut comp = event_scene();
        // inside both A and B: B is on top and captures any — B wins
        comp.pointer_down(Point::new(35.0, 35.0));
        assert_eq!(comp.take_events().len(), 1);
        assert_eq!(comp.section(3).is_some(), true); // sanity: B exists
        // a point only A covers: A
        comp.pointer_down(Point::new(15.0, 15.0));
        let events = comp.take_events();
        assert_eq!(kinds(&events), vec![("ui.event.pointer.down", 2)]);
        // the delivered point is section-local
        assert_eq!(events[0].kind, EventKind::PointerDown(Point::new(5.0, 5.0)));
        // a point only the transparent root covers: nobody — the event
        // vanishes, and the grab (held by A from the last press) clears
        comp.pointer_down(Point::new(5.0, 5.0));
        assert!(comp.take_events().is_empty());
        comp.pointer_up(Point::new(5.0, 5.0));
        assert!(
            comp.take_events().is_empty(),
            "no grab: the release hit-tests"
        );
    }

    #[test]
    fn transparent_sections_pass_through_to_what_is_beneath() {
        let mut comp = event_scene();
        // B stops capturing: it is transparent, and a press over the overlap
        // passes through to A beneath
        comp.apply(&Message::UpsertSection(Section {
            id: 3,
            position: Point::new(30.0, 30.0),
            size: Size::new(40.0, 40.0),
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
        comp.pointer_down(Point::new(35.0, 35.0));
        assert_eq!(
            kinds(&comp.take_events()),
            vec![("ui.event.pointer.down", 2)]
        );
        // and B capturing any again blocks it — the overlay idiom
        comp.apply(&Message::UpsertSection(Section {
            id: 3,
            position: Point::new(30.0, 30.0),
            size: Size::new(40.0, 40.0),
            capture: vec!["ui.event.any".into()],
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
        comp.pointer_down(Point::new(35.0, 35.0));
        assert_eq!(
            kinds(&comp.take_events()),
            vec![("ui.event.pointer.down", 3)]
        );
    }

    #[test]
    fn hit_testing_honors_the_paint_clip() {
        let mut comp = Compositor::new();
        // the root bounds its child: the child extends past it, and the part
        // outside the root's clip is unpainted and unhit
        comp.apply(&Message::UpsertSection(Section {
            id: 1,
            position: Point::new(10.0, 10.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![2],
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
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(5.0, 5.0),
            size: Size::new(30.0, 30.0),
            capture: vec!["ui.event.pointer.down".into(), "ui.event.click".into()],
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
        // inside the child's bounds but outside the root's (the root covers
        // [10,30), half-open): clipped out — unpainted and unhit
        comp.pointer_down(Point::new(32.0, 32.0));
        assert!(comp.take_events().is_empty());
        // inside both: hits
        comp.pointer_down(Point::new(25.0, 25.0));
        assert_eq!(kinds(&comp.take_events()).len(), 1);
    }

    #[test]
    fn the_grab_owns_the_stream_until_release() {
        let mut comp = event_scene();
        comp.pointer_down(Point::new(15.0, 15.0)); // A grabs
        assert_eq!(comp.take_events().len(), 1);
        // the release wanders far outside A: still addressed to the grabber,
        // delivered unconditionally (the grab granted the stream) — but no
        // click, the release landed outside the grabbing section
        comp.pointer_up(Point::new(95.0, 95.0));
        assert_eq!(kinds(&comp.take_events()), vec![("ui.event.pointer.up", 2)]);
        // a press-release entirely inside A: up plus click, both section-local
        comp.pointer_down(Point::new(12.0, 12.0));
        comp.take_events();
        comp.pointer_up(Point::new(14.0, 16.0));
        assert_eq!(
            kinds(&comp.take_events()),
            vec![("ui.event.pointer.up", 2), ("ui.event.click", 2)]
        );
        // a press-release inside B (any): click gated on B capturing click —
        // any subsumes it
        comp.pointer_down(Point::new(50.0, 50.0));
        comp.take_events();
        comp.pointer_up(Point::new(50.0, 50.0));
        assert_eq!(
            kinds(&comp.take_events()),
            vec![("ui.event.pointer.up", 3), ("ui.event.click", 3)]
        );
    }

    #[test]
    fn the_click_commit_retargets_to_the_deepest_click_capturing_section() {
        // ADR-0127's unit pin: a frame grabbing the press (its subtree union
        // carries it) re-resolves the click to the deepest click-capturing
        // section within its subtree containing the release point; no such
        // section, the frame — exactly the pre-retarget commit.
        let mut comp = Compositor::new();
        // the frame at (0,0) capturing {pointer.down} — the union ride is
        // assembly work; this fixture unions by hand: the frame itself also
        // captures the click so the commit gate holds, the buttons capture
        // click-only beneath it
        comp.apply(&Message::UpsertSection(Section {
            id: 1,
            position: Point::new(0.0, 0.0),
            size: Size::new(100.0, 100.0),
            capture: vec![
                "ui.event.pointer.down".to_string(),
                "ui.event.click".to_string(),
            ],
            children: vec![2, 3, 4],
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
        let button = |id: Id, x: f64, y: f64, capture: bool, tag: Option<&str>| Section {
            id,
            position: Point::new(x, y),
            size: Size::new(30.0, 18.0),
            capture: if capture {
                vec!["ui.event.click".to_string()]
            } else {
                vec![]
            },
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle: None,
            tag: tag.map(str::to_string),
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        };
        comp.apply(&Message::UpsertSection(button(
            2,
            10.0,
            10.0,
            true,
            Some("home"),
        )));
        comp.apply(&Message::UpsertSection(button(3, 10.0, 32.0, true, None)));
        // the captureless tagged section — the disabled shape (ADR-0102's
        // convention; ADR-0127 makes the no-op routing-enforced)
        comp.apply(&Message::UpsertSection(button(
            4,
            10.0,
            54.0,
            false,
            Some("ghost"),
        )));

        // the press on a button area lands on the frame (the buttons capture
        // no pointer.down); the release-inside click re-resolves — button
        // wins over frame, the tag riding verbatim, the payload frame-local
        // (the frame is at (0,0), so the point reads through unchanged)
        comp.pointer_down(Point::new(20.0, 20.0));
        assert_eq!(comp.grab(), Some(1), "the frame grabs the press");
        comp.pointer_up(Point::new(20.0, 20.0));
        let evs = comp.take_events();
        assert_eq!(
            evs.last().map(|e| (e.section, e.kind.clone())),
            Some((
                2,
                EventKind::Click {
                    at: Point::new(20.0, 20.0),
                    tag: Some("home".to_string()),
                }
            )),
            "the tagged button wins over the frame"
        );

        // the untagged button: retargeted the same way, one-slot shape (no
        // tag in the payload — the arity the untagged handlers match)
        comp.pointer_down(Point::new(20.0, 40.0));
        comp.take_events();
        comp.pointer_up(Point::new(20.0, 40.0));
        let evs = comp.take_events();
        assert_eq!(
            evs.last().map(|e| (e.section, e.kind.clone())),
            Some((
                3,
                EventKind::Click {
                    at: Point::new(20.0, 40.0),
                    tag: None,
                }
            )),
            "the untagged button wins, one-slot"
        );

        // the captureless ghost and the frame's own empty areas: no deeper
        // click-capturing section at the point — the frame, untagged (the
        // back-compat floor)
        comp.pointer_down(Point::new(20.0, 60.0));
        comp.take_events();
        comp.pointer_up(Point::new(20.0, 60.0));
        let evs = comp.take_events();
        assert_eq!(
            evs.last().map(|e| (e.section, e.kind.clone())),
            Some((
                1,
                EventKind::Click {
                    at: Point::new(20.0, 60.0),
                    tag: None,
                }
            )),
            "the disabled region drops to the grabber"
        );
        comp.pointer_down(Point::new(80.0, 80.0));
        comp.take_events();
        comp.pointer_up(Point::new(80.0, 80.0));
        let evs = comp.take_events();
        assert_eq!(
            evs.last().map(|e| (e.section, e.kind.clone())),
            Some((
                1,
                EventKind::Click {
                    at: Point::new(80.0, 80.0),
                    tag: None
                }
            )),
            "the frame's own area stays the frame"
        );

        // the moved button: the retarget reads the release-time tree — a
        // button re-rendered between press and release is found where it
        // now paints, not where it was pressed
        comp.apply(&Message::UpsertSection(button(
            2,
            10.0,
            10.0,
            true,
            Some("home"),
        )));
        comp.apply(&Message::Draw {
            section: 2,
            ops: vec![],
        });
        let moved = Section {
            position: Point::new(50.0, 10.0),
            ..button(2, 10.0, 10.0, true, Some("home"))
        };
        comp.apply(&Message::UpsertSection(moved));
        comp.pointer_down(Point::new(20.0, 20.0)); // the button's OLD spot
        comp.take_events();
        comp.pointer_up(Point::new(60.0, 20.0)); // the button's NEW spot
        let evs = comp.take_events();
        assert_eq!(
            evs.last().map(|e| (e.section, e.kind.clone())),
            Some((
                2,
                EventKind::Click {
                    at: Point::new(60.0, 20.0),
                    tag: Some("home".to_string()),
                }
            )),
            "the moved button is found at its release-time position"
        );
    }

    #[test]
    fn set_focus_delivers_lost_and_gained_capture_gated() {
        let mut comp = event_scene();
        // A captures no focus kinds: gaining focus delivers nothing
        comp.apply(&Message::SetFocus(Some(2)));
        assert!(comp.take_events().is_empty());
        assert_eq!(comp.focus(), Some(2));
        // B captures any (gained included): the change delivers lost (to A,
        // gated off — A captures no focus kinds) then gained
        comp.apply(&Message::SetFocus(Some(3)));
        assert_eq!(
            kinds(&comp.take_events()),
            vec![("ui.event.focus.gained", 3)]
        );
        // same focus: no change, no events
        comp.apply(&Message::SetFocus(Some(3)));
        assert!(comp.take_events().is_empty());
        // clearing delivers lost to the section capturing it
        comp.apply(&Message::SetFocus(None));
        assert_eq!(kinds(&comp.take_events()), vec![("ui.event.focus.lost", 3)]);
        // a missing section: warning, no change
        comp.apply(&Message::SetFocus(Some(99)));
        assert_eq!(comp.focus(), None);
        assert!(!comp.take_warnings().is_empty());
    }

    #[test]
    fn keys_address_focus_or_drop() {
        let mut comp = event_scene();
        // no focus: dropped
        comp.key("a", &[]);
        assert!(comp.take_events().is_empty());
        // A captures key: delivered with the payload
        comp.apply(&Message::SetFocus(Some(2)));
        comp.take_events();
        comp.key("escape", &["ui.event.mod.shift"]);
        let events = comp.take_events();
        assert_eq!(
            events,
            vec![Event {
                section: 2,
                kind: EventKind::Key {
                    text: "escape".into(),
                    mods: vec!["ui.event.mod.shift".into()],
                }
            }]
        );
        // B holds focus but captures any (key included) — delivered
        comp.apply(&Message::SetFocus(Some(3)));
        comp.take_events();
        comp.key("a", &[]);
        assert_eq!(comp.take_events().len(), 1);
    }

    // ADR-0053: the text-editing gesture — pointer moves (the view-mediated
    // stream, coalesced) and the focused section's caret.

    #[test]
    fn text_addresses_focus_or_drops() {
        let mut comp = event_scene();
        // no focus: dropped
        comp.text("paste");
        assert!(comp.take_events().is_empty());
        // A captures key but not text: dropped, no climb
        comp.apply(&Message::SetFocus(Some(2)));
        comp.take_events();
        comp.text("paste");
        assert!(comp.take_events().is_empty());
        // B captures any (text included): delivered to the focused section
        comp.apply(&Message::SetFocus(Some(3)));
        comp.take_events();
        comp.text("paste\ntext");
        assert_eq!(
            comp.take_events(),
            vec![Event {
                section: 3,
                kind: EventKind::Text("paste\ntext".into()),
            }]
        );
    }

    #[test]
    fn pointer_moves_address_the_grabber_capture_gated() {
        let mut comp = event_scene();
        // no grab: the move drops — hover tracking stays deferred (7.7)
        comp.pointer_move(Point::new(50.0, 50.0));
        assert!(comp.take_events().is_empty());
        // B (the topmost, any-capturing) grabs: moves deliver to B — the
        // grab owns the stream, and any subsumes pointer.move
        comp.pointer_down(Point::new(50.0, 50.0));
        comp.take_events();
        comp.pointer_move(Point::new(40.0, 40.0));
        let events = comp.take_events();
        assert_eq!(kinds(&events), vec![("ui.event.pointer.move", 3)]);
        // the delivered point is the grabber's local frame
        assert_eq!(
            events[0].kind,
            EventKind::PointerMove(Point::new(10.0, 10.0))
        );
        // A grabber that never asked for moves is not flooded with them:
        // A captures down/up/click/key but not move
        comp.pointer_up(Point::new(50.0, 50.0)); // ends B's grab
        comp.take_events();
        comp.pointer_down(Point::new(15.0, 15.0)); // A grabs
        comp.take_events();
        comp.pointer_move(Point::new(16.0, 16.0));
        assert!(
            comp.take_events().is_empty(),
            "the grabber is capture-gated on ui.event.pointer.move"
        );
        // naming the kind explicitly opts in: add pointer.move to A's set
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(10.0, 10.0),
            size: Size::new(40.0, 40.0),
            capture: vec![
                "ui.event.pointer.down".into(),
                "ui.event.pointer.up".into(),
                "ui.event.click".into(),
                "ui.event.key".into(),
                "ui.event.pointer.move".into(),
            ],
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
        comp.pointer_move(Point::new(16.0, 16.0));
        assert_eq!(
            kinds(&comp.take_events()),
            vec![("ui.event.pointer.move", 2)]
        );
    }

    #[test]
    fn pointer_moves_collapse_in_place_keys_never() {
        let mut comp = event_scene();
        comp.apply(&Message::SetFocus(Some(3))); // B captures key (any)
        comp.pointer_down(Point::new(50.0, 50.0)); // B grabs (captures any)
        comp.take_events();
        // N moves collapse to the latest pending, at its queue position
        comp.pointer_move(Point::new(31.0, 30.0));
        comp.pointer_move(Point::new(32.0, 31.0));
        comp.pointer_move(Point::new(33.0, 32.0));
        // a key interleaves: order preserved, the pending move stays ahead
        comp.key("a", &[]);
        comp.pointer_move(Point::new(34.0, 33.0));
        let events = comp.take_events();
        assert_eq!(
            kinds(&events),
            vec![
                ("ui.event.pointer.move", 3),
                ("ui.event.key", 3),
                ("ui.event.pointer.move", 3),
            ],
            "one pending move ahead of the key, one after: moves collapse in              place, keys never coalesce"
        );
        // the surviving pre-key move is the LATEST value (section-local)
        assert_eq!(events[0].kind, EventKind::PointerMove(Point::new(3.0, 2.0)));
        // and the post-key move is the latest of its run
        assert_eq!(events[2].kind, EventKind::PointerMove(Point::new(4.0, 3.0)));
    }

    #[test]
    fn delivered_payloads_are_owning_frame_local() {
        // ADR-0111: the point payload of a routed event is the winner's
        // OWNING FRAME's frame-local coordinates — the first ancestor-or-self
        // whose parent is the scene root or a plane — not the winner's own
        // section-local space. A section inside a morph frame translates by
        // the frame's origin; a root child (or the plane) is its own frame.
        let mut comp = Compositor::new();
        comp.apply(&Message::UpsertSection(Section {
            id: 1,
            position: Point::new(0.0, 0.0),
            size: Size::new(300.0, 300.0),
            capture: vec![],
            children: vec![2, 5],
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
        // the plane: the root's first child, capturing the pan opt-in
        comp.apply(&Message::UpsertSection(Section {
            id: 2,
            position: Point::new(0.0, 0.0),
            size: Size::new(280.0, 280.0),
            capture: vec!["ui.event.scrolled".into()],
            children: vec![3],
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
        // the morph frame on the plane, carrying the subtree's capture union
        comp.apply(&Message::UpsertSection(Section {
            id: 3,
            position: Point::new(100.0, 50.0),
            size: Size::new(80.0, 60.0),
            capture: vec!["ui.event.pointer.down".into()],
            children: vec![4],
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
        // a field inside the frame, with its own capture set
        comp.apply(&Message::UpsertSection(Section {
            id: 4,
            position: Point::new(10.0, 10.0),
            size: Size::new(20.0, 10.0),
            capture: vec!["ui.event.pointer.down".into()],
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
        // a chrome frame beside the plane: a root child, its own frame
        comp.apply(&Message::UpsertSection(Section {
            id: 5,
            position: Point::new(200.0, 200.0),
            size: Size::new(40.0, 40.0),
            capture: vec!["ui.event.pointer.down".into()],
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
        // the field wins: the payload names the FRAME's coordinates
        comp.pointer_down(Point::new(115.0, 65.0));
        let events = comp.take_events();
        assert_eq!(kinds(&events), vec![("ui.event.pointer.down", 4)]);
        assert_eq!(
            events[0].kind,
            EventKind::PointerDown(Point::new(15.0, 15.0))
        );
        // the chrome frame is its own frame: its own origin translates
        comp.pointer_down(Point::new(210.0, 210.0));
        let events = comp.take_events();
        assert_eq!(kinds(&events), vec![("ui.event.pointer.down", 5)]);
        assert_eq!(
            events[0].kind,
            EventKind::PointerDown(Point::new(10.0, 10.0))
        );
        // the frame itself wins over its empty interior: its own origin
        comp.pointer_down(Point::new(170.0, 100.0));
        let events = comp.take_events();
        assert_eq!(kinds(&events), vec![("ui.event.pointer.down", 3)]);
        assert_eq!(
            events[0].kind,
            EventKind::PointerDown(Point::new(70.0, 50.0))
        );
    }

    #[test]
    fn the_caret_paints_for_the_focused_section_only() {
        let mut comp = Compositor::new();
        comp.apply(&Message::SetTheme(Theme::classic()));
        comp.apply(&Message::UploadStyle(
            7,
            Style::Rect(RectStyle {
                fill_color: Some(Color::Background),
                ..Default::default()
            }),
        ));
        let mut section = Section {
            id: 1,
            position: Point::new(0.0, 0.0),
            size: Size::new(40.0, 20.0),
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
        };
        comp.apply(&Message::UpsertSection(section.clone()));
        comp.apply(&Message::Draw {
            section: 1,
            ops: vec![DrawOp::Rect {
                position: Point::new(0.0, 0.0),
                size: Size::new(40.0, 20.0),
                style: 7,
            }],
        });
        // no caret prop: nothing paints, focused or not
        comp.apply(&Message::SetFocus(Some(1)));
        let fb = comp.paint(Size::new(40.0, 20.0), 2);
        let px = fb.pixel(20, 8).unwrap(); // logical (10, 4) — mid-bar if drawn
        assert_eq!(px, [255, 255, 255, 255], "background: no caret prop");
        // the caret prop at logical (10, 2), 8 tall: a 1-logical-px bar in
        // the foreground slot (classic foreground = black), painted after
        // the section's own draws
        section.caret = Some(Caret {
            position: Point::new(10.0, 2.0),
            height: 8.0,
        });
        comp.apply(&Message::UpsertSection(section));
        let fb = comp.paint(Size::new(40.0, 20.0), 2);
        for j in [8, 12, 19] {
            // device rows inside the bar (logical y 4..10)
            let px = fb.pixel(20, j).unwrap();
            assert_eq!(px, [0, 0, 0, 255], "the bar paints at its column");
            let px = fb.pixel(19, j).unwrap();
            assert_eq!(px, [255, 255, 255, 255], "1 logical px wide: not left");
            let px = fb.pixel(22, j).unwrap();
            assert_eq!(px, [255, 255, 255, 255], "not right");
        }
        let px = fb.pixel(20, 3).unwrap(); // center logical y 1.75: above the bar
        assert_eq!(px, [255, 255, 255, 255], "the bar starts at its position");
        let px = fb.pixel(20, 20).unwrap(); // center logical y 10.25: below it
        assert_eq!(
            px,
            [255, 255, 255, 255],
            "the bar ends at position + height"
        );
        // unfocused: the same scene paints no caret (the focus gate)
        comp.apply(&Message::SetFocus(None));
        let fb = comp.paint(Size::new(40.0, 20.0), 2);
        let px = fb.pixel(20, 8).unwrap();
        assert_eq!(
            px,
            [255, 255, 255, 255],
            "unfocused: the gate is the signal"
        );
    }

    #[test]
    fn the_hoisted_frame_caret_paints_over_the_subtree() {
        // ADR-0053's amendment: the frame's carets are the assembly's hoists
        // — the view tree's unique annotation lifted frame-local — and the
        // view's chrome paints in the children the bar must read over. The
        // caret paints AFTER the subtree: a child's opaque fill over the
        // bar's column leaves the bar visible, the pre-hoist paint order
        // (between the section's draws and its children) buried it.
        let mut comp = Compositor::new();
        comp.apply(&Message::SetTheme(Theme::classic()));
        comp.apply(&Message::UploadStyle(
            7,
            Style::Rect(RectStyle {
                fill_color: Some(Color::Background),
                ..Default::default()
            }),
        ));
        // the frame (focused, the hoisted caret at (4, 3) 16 tall) over an
        // opaque child filling the whole frame
        let frame = Section {
            id: 1,
            position: Point::new(0.0, 0.0),
            size: Size::new(40.0, 22.0),
            capture: vec![],
            children: vec![2],
            caret: Some(Caret {
                position: Point::new(4.0, 3.0),
                height: 16.0,
            }),
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
            playhead: None,
            step: None,
            cycle: None,
        };
        comp.apply(&Message::UpsertSection(frame.clone()));
        let chrome = Section {
            id: 2,
            position: Point::new(0.0, 0.0),
            size: Size::new(40.0, 22.0),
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
        };
        comp.apply(&Message::UpsertSection(chrome));
        comp.apply(&Message::Draw {
            section: 2,
            ops: vec![DrawOp::Rect {
                position: Point::new(0.0, 0.0),
                size: Size::new(40.0, 22.0),
                style: 7,
            }],
        });
        comp.apply(&Message::SetFocus(Some(1)));
        let fb = comp.paint(Size::new(40.0, 22.0), 2);
        for j in 6..38 {
            // device rows inside the bar (logical y 3..19)
            let px = fb.pixel(8, j).unwrap();
            assert_eq!(px, [0, 0, 0, 255], "the bar reads over the child's fill");
        }
        let px = fb.pixel(7, 20).unwrap();
        assert_eq!(px, [255, 255, 255, 255], "1 logical px wide: not left");
    }

    #[test]
    fn deleting_focus_or_grab_clears_silently() {
        let mut comp = event_scene();
        comp.pointer_down(Point::new(15.0, 15.0)); // A grabs
        comp.take_events();
        comp.apply(&Message::SetFocus(Some(3)));
        comp.take_events();
        comp.apply(&Message::DeleteSection(3)); // removes B's subtree
        assert_eq!(comp.focus(), None);
        // the grab is A — untouched; the focus cleared with no lost event:
        // the target is gone, there is no receiver (ADR-0052 decision 4)
        comp.key("a", &[]);
        assert!(comp.take_events().is_empty());
        comp.pointer_up(Point::new(15.0, 15.0));
        assert_eq!(
            kinds(&comp.take_events()),
            vec![("ui.event.pointer.up", 2), ("ui.event.click", 2)]
        );
        // deleting the grabbed section drops the grab silently
        comp.pointer_down(Point::new(15.0, 15.0));
        comp.take_events();
        comp.apply(&Message::DeleteSection(2));
        comp.pointer_up(Point::new(15.0, 15.0));
        assert!(comp.take_events().is_empty());
    }
    // the incremental paint (ADR-0097)

    /// Applies one `paint_delta` and requires the backing store to equal a
    /// fresh full `paint` byte for byte — the restricted walk is exact, not
    /// approximately exact.
    fn check_delta(comp: &mut Compositor, canvas: Size, step: &str) -> PaintDelta {
        let delta = comp.paint_delta(canvas, 3);
        let full = comp.paint(canvas, 3);
        let backing = comp
            .backing()
            .unwrap_or_else(|| panic!("{step}: paint_delta materialized the backing"));
        assert_eq!(backing.width, full.width, "{step}: width");
        assert_eq!(backing.height, full.height, "{step}: height");
        if let Some(i) = backing
            .data
            .iter()
            .zip(full.data.iter())
            .position(|(a, b)| a != b)
        {
            let px = i / 4;
            panic!(
                "{step}: backing diverged at device px ({}, {}) (byte {i}, channel {}): backing {:?} vs full {:?}",
                px % backing.width as usize,
                px / backing.width as usize,
                i % 4,
                &backing.data[i..i + 4],
                &full.data[i..i + 4],
            );
        }
        delta
    }

    #[test]
    fn incremental_paint_equals_full_paint() {
        let canvas = Size::new(40.0, 40.0);
        let (mut comp, _) = setup(40.0);
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(20.0, 20.0),
            size: Size::new(10.0, 10.0),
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
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(11, 0.0, 0.0, 10.0, 10.0)],
        });
        let first = check_delta(&mut comp, canvas, "initial");
        assert_eq!(first.rects.len(), 1, "the first paint is the full canvas");
        assert_eq!(
            first.rects[0],
            DeviceRect {
                x0: 0,
                y0: 0,
                x1: 120,
                y1: 120
            }
        );
        // A no-op paint: nothing dirty, nothing reported.
        let again = comp.paint_delta(canvas, 3);
        assert!(again.rects.is_empty(), "a clean paint reports nothing");

        // A one-morph move (the drag commit's shape).
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(10.0, 10.0),
            size: Size::new(20.0, 20.0),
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
        check_delta(&mut comp, canvas, "morph move");

        // Replaced draw ops on two sections.
        comp.apply(&Message::Draw {
            section: CARD,
            ops: vec![rect_op(10, 2.0, 2.0, 8.0, 8.0)],
        });
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(10, 1.0, 1.0, 5.0, 5.0)],
        });
        check_delta(&mut comp, canvas, "draw replaces");

        // The screen section itself moves (a pan commit's authoritative
        // render).
        comp.apply(&Message::UpsertSection(Section {
            id: SCREEN,
            position: Point::new(2.0, 3.0),
            size: Size::new(40.0, 40.0),
            capture: vec![],
            children: vec![CARD, BADGE],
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
        check_delta(&mut comp, canvas, "screen move");

        // A child reorder, a delete, and a re-add.
        comp.apply(&Message::ReorderChildren {
            parent: SCREEN,
            order: vec![BADGE, CARD],
        });
        check_delta(&mut comp, canvas, "reorder");
        comp.apply(&Message::DeleteSection(BADGE));
        check_delta(&mut comp, canvas, "delete");
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(22.0, 22.0),
            size: Size::new(10.0, 10.0),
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
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(11, 0.0, 0.0, 10.0, 10.0)],
        });
        check_delta(&mut comp, canvas, "re-add");

        // Reads-unknown uploads and the theme: whole-canvas, still exact.
        comp.apply(&solid_rect_style(12, Color::Rgba(BLUE)));
        check_delta(&mut comp, canvas, "style upload");
        comp.apply(&Message::SetTheme(Theme {
            background: Rgba::new(240, 240, 240, 1.0),
            tint: Rgba::new(255, 255, 0, 1.0),
            tone: Rgba::new(0, 0, 139, 1.0),
            foreground: Rgba::new(20, 20, 20, 1.0),
        }));
        check_delta(&mut comp, canvas, "theme change");

        // Focus and the caret.
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(10.0, 10.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![],
            caret: Some(Caret {
                position: Point::new(2.0, 2.0),
                height: 8.0,
            }),
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
            playhead: None,
            step: None,
            cycle: None,
        }));
        comp.apply(&Message::SetFocus(Some(CARD)));
        check_delta(&mut comp, canvas, "focus + caret");
        comp.apply(&Message::SetFocus(None));
        check_delta(&mut comp, canvas, "focus lost");

        // The drag outline: set, moved, cleared.
        comp.set_gesture_outline(CARD, Point::new(5.0, 5.0));
        check_delta(&mut comp, canvas, "outline set");
        comp.set_gesture_outline(CARD, Point::new(12.0, 9.0));
        check_delta(&mut comp, canvas, "outline moved");
        comp.set_gesture_outline(CARD, Point::default());
        check_delta(&mut comp, canvas, "outline cleared");

        // The stale-band scenario: the section moves under a live outline
        // (a commit lands mid-gesture), then the outline clears — the old
        // band must erase from where it was painted, not where the section
        // sits now.
        comp.set_gesture_outline(CARD, Point::new(10.0, 10.0));
        check_delta(&mut comp, canvas, "outline under move: set");
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(4.0, 6.0),
            size: Size::new(20.0, 20.0),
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
        check_delta(&mut comp, canvas, "section moved under live outline");
        comp.set_gesture_outline(CARD, Point::default());
        check_delta(&mut comp, canvas, "outline cleared after move");

        // The ring ghost: set, stretched, cleared.
        comp.set_gesture_rect(BADGE, Rect::new(8.0, 8.0, 14.0, 14.0));
        check_delta(&mut comp, canvas, "ring set");
        comp.set_gesture_rect(BADGE, Rect::new(8.0, 8.0, 20.0, 18.0));
        check_delta(&mut comp, canvas, "ring stretched");
        comp.set_gesture_rect(BADGE, Rect::new(0.0, 0.0, 0.0, 0.0));
        check_delta(&mut comp, canvas, "ring cleared");

        // The provisional pan: everything moves (whole canvas).
        comp.set_gesture_pan(SCREEN, Point::new(3.0, 4.0));
        check_delta(&mut comp, canvas, "pan set");
        comp.set_gesture_pan(SCREEN, Point::new(6.0, 2.0));
        check_delta(&mut comp, canvas, "pan moved");
        comp.set_gesture_pan(SCREEN, Point::default());
        check_delta(&mut comp, canvas, "pan cleared");

        // A canvas dimension change rebuilds the backing store.
        let bigger = Size::new(50.0, 50.0);
        let delta = comp.paint_delta(bigger, 3);
        assert_eq!(delta.rects.len(), 1, "a rebuild is the full canvas");
        let full = comp.paint(bigger, 3);
        assert_eq!(comp.backing().unwrap().data, full.data);
    }

    #[test]
    fn incremental_paint_reports_subcanvas_rects() {
        // The whole point of ADR-0097: a one-morph move must not repaint
        // the whole canvas — the reported area is a small fraction of it.
        let canvas = Size::new(40.0, 40.0);
        let (mut comp, _) = setup(40.0);
        comp.paint_delta(canvas, 3); // materialize the backing (full)
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(10.0, 10.0),
            size: Size::new(10.0, 10.0),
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
        let delta = comp.paint_delta(canvas, 3);
        assert!(!delta.rects.is_empty());
        let area: i64 = delta
            .rects
            .iter()
            .map(|r| ((r.x1 - r.x0) as i64) * ((r.y1 - r.y0) as i64))
            .sum();
        assert!(
            area * 4 < 120 * 120,
            "a 10×10 move reported {area} dirty device px against a 120×120 canvas"
        );
        // And still exact.
        let full = comp.paint(canvas, 3);
        assert_eq!(comp.backing().unwrap().data, full.data);
    }

    #[test]
    fn step_phase_selects_frames_latches_nonces_and_notes_bands() {
        let canvas = Size::new(20.0, 20.0);
        let (mut comp, _) = setup(20.0);
        let frame = |id: Id, _style: Id| Section {
            id,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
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
        };
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![BADGE, 4],
            caret: None,
            playhead: None,
            step: Some(Step {
                nonce: 7,
                steps: 2,
                duration_ms: 100,
                wrap: None,
            }),
            cycle: None,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        comp.apply(&Message::UpsertSection(frame(BADGE, 10)));
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(10, 0.0, 0.0, 20.0, 20.0)],
        });
        comp.apply(&Message::UpsertSection(frame(4, 11)));
        comp.apply(&Message::Draw {
            section: 4,
            ops: vec![rect_op(11, 0.0, 0.0, 20.0, 20.0)],
        });

        // Static reference posture: the final frame (child 4, blue) paints
        // and only it is in the visible tree.
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([0, 0, 255, 255]));
        assert_eq!(comp.paint_order(), vec![SCREEN, CARD, 4]);
        assert!(!comp.step_stepping());

        // First paint of the nonce latches the browser clock at t=0: frame 0
        // (red) is selected, child 4 is hidden from paint and hit-testing.
        comp.set_step_phase(Some(0.0), false);
        assert_eq!(comp.step_index(CARD), Some(0));
        assert!(comp.step_stepping());
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(comp.paint_order(), vec![SCREEN, CARD, BADGE]);

        // The incremental blit follows the moved frame band: full paint
        // first, then the step phase transition notes the section dirty.
        comp.paint_delta(canvas, 1);
        assert!(comp.paint_delta(canvas, 1).rects.is_empty());
        comp.set_step_phase(Some(50.0), false);
        assert_eq!(comp.step_index(CARD), Some(0), "mid-step stays frame 0");
        assert!(comp.paint_delta(canvas, 1).rects.is_empty());
        comp.set_step_phase(Some(100.0), false);
        assert_eq!(comp.step_index(CARD), Some(1), "100ms advances to frame 1");
        assert!(!comp.step_stepping(), "the last frame stops the clock loop");
        assert!(!comp.paint_delta(canvas, 1).rects.is_empty());
        assert_eq!(comp.backing().unwrap().pixel(0, 0), Some([0, 0, 255, 255]));
        let full = comp.paint(canvas, 1);
        assert_eq!(comp.backing().unwrap().data, full.data);
        // Clamped at the last frame; no further ticks dirty anything.
        comp.set_step_phase(Some(9999.0), false);
        assert_eq!(comp.step_index(CARD), Some(1));
        assert!(comp.paint_delta(canvas, 1).rects.is_empty());

        // A new nonce relatches at the clock's current time (replaying from
        // frame 0); an upsert of the same nonce does not restart it.
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![BADGE, 4],
            caret: None,
            playhead: None,
            step: Some(Step {
                nonce: 8,
                steps: 2,
                duration_ms: 100,
                wrap: None,
            }),
            cycle: None,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        comp.set_step_phase(Some(100.0), false);
        assert_eq!(comp.step_index(CARD), Some(0), "new nonce latches at 100");
        assert!(comp.step_stepping());
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![BADGE, 4],
            caret: None,
            playhead: None,
            step: Some(Step {
                nonce: 8,
                steps: 2,
                duration_ms: 100,
                wrap: None,
            }),
            cycle: None,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        comp.set_step_phase(Some(150.0), false);
        assert_eq!(comp.step_index(CARD), Some(0), "same nonce keeps its latch");
        comp.set_step_phase(Some(200.0), false);
        assert_eq!(comp.step_index(CARD), Some(1));

        // Reduced motion pins the final frame with no clock loop.
        comp.set_step_phase(Some(0.0), true);
        assert_eq!(comp.step_index(CARD), Some(1));
        assert!(!comp.step_stepping());
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([0, 0, 255, 255]));
    }

    #[test]
    fn wrap_step_phase_loops_keeps_its_latch_and_rests_on_its_resting_frame() {
        let canvas = Size::new(20.0, 20.0);
        let (mut comp, _) = setup(20.0);
        let frame = |id: Id| Section {
            id,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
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
        };
        let wrap_step = |nonce: i64, rest: i64| Step {
            nonce,
            steps: 3,
            duration_ms: 100,
            wrap: Some(rest),
        };
        let card_step = |step: Step| Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![BADGE, 5, 4],
            caret: None,
            playhead: None,
            step: Some(step),
            cycle: None,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        };
        comp.apply(&Message::UpsertSection(card_step(wrap_step(9, 1))));
        comp.apply(&solid_rect_style(
            12,
            Color::Rgba(Rgba::new(0, 255, 0, 1.0)),
        ));
        for (id, style) in [(BADGE, 10), (5, 11), (4, 12)] {
            comp.apply(&Message::UpsertSection(frame(id)));
            comp.apply(&Message::Draw {
                section: id,
                ops: vec![rect_op(style, 0.0, 0.0, 20.0, 20.0)],
            });
        }

        // Static reference posture: the named resting frame (1, blue in the
        // fixture palette), never the final frame; no clock loop.
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([0, 0, 255, 255]));
        assert_eq!(comp.paint_order(), vec![SCREEN, CARD, 5]);
        assert_eq!(comp.step_index(CARD), Some(1));
        assert!(!comp.step_stepping());

        // First paint latches at t=0: frame 0 (red), stepping stays true
        // forever (the loop has no last frame).
        comp.set_step_phase(Some(0.0), false);
        assert_eq!(comp.step_index(CARD), Some(0));
        assert!(comp.step_stepping());
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([255, 0, 0, 255]));
        comp.paint_delta(canvas, 1);
        assert!(comp.paint_delta(canvas, 1).rects.is_empty());
        comp.set_step_phase(Some(100.0), false);
        assert_eq!(comp.step_index(CARD), Some(1));
        assert!(!comp.paint_delta(canvas, 1).rects.is_empty());
        comp.set_step_phase(Some(200.0), false);
        assert_eq!(comp.step_index(CARD), Some(2));
        comp.set_step_phase(Some(300.0), false);
        assert_eq!(comp.step_index(CARD), Some(0), "300ms wraps to frame 0");
        assert!(comp.step_stepping(), "wrap mode never stops the rAF gate");
        comp.set_step_phase(Some(1000.0), false);
        assert_eq!(comp.step_index(CARD), Some(1), "10 ticks mod 3 = 1");

        // Same nonce keeps its latch across an upsert; a new nonce relatches.
        comp.apply(&Message::UpsertSection(card_step(wrap_step(9, 1))));
        comp.set_step_phase(Some(1100.0), false);
        assert_eq!(
            comp.step_index(CARD),
            Some(2),
            "same nonce does not restart"
        );
        comp.apply(&Message::UpsertSection(card_step(wrap_step(10, 1))));
        comp.set_step_phase(Some(1200.0), false);
        assert_eq!(comp.step_index(CARD), Some(0), "new nonce latches at 1200");
        comp.set_step_phase(Some(1300.0), false);
        assert_eq!(comp.step_index(CARD), Some(1));

        // Reduced motion and the static path both paint the resting frame
        // (1, green), while a first paint under reduced motion still records
        // the latch at the current clock (so toggling back does not replay
        // from zero).
        comp.apply(&Message::UpsertSection(card_step(wrap_step(11, 1))));
        comp.set_step_phase(Some(5000.0), true);
        assert_eq!(comp.step_index(CARD), Some(1));
        assert!(!comp.step_stepping());
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([0, 0, 255, 255]));
        comp.set_step_phase(Some(5000.0), false);
        assert_eq!(comp.step_index(CARD), Some(0), "latch was recorded at 5000");
        assert!(comp.step_stepping());
        comp.set_step_phase(None, false);
        assert_eq!(comp.step_index(CARD), Some(1));
        assert!(!comp.step_stepping());
    }

    #[test]
    fn palette_cycle_rotates_theme2_slots_latches_per_section_and_degrades_the_run() {
        let canvas = Size::new(4.0, 4.0);
        let (mut comp, _) = setup(4.0);
        let theme2 = Bitmap {
            width: 4,
            height: 1,
            encoding: BitmapEncoding::Theme2,
            data: vec![0b00_01_10_11],
        };
        comp.apply(&Message::UploadBitmap(20, theme2));
        let cyc = |period_ms, origin, run| Cycle {
            period_ms,
            origin,
            run,
        };
        let section = |cycle: Option<Cycle>| Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(4.0, 4.0),
            capture: vec![],
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        };
        let draw = |comp: &mut Compositor| {
            comp.apply(&Message::Draw {
                section: CARD,
                ops: vec![DrawOp::Image {
                    position: Point::new(0.0, 0.0),
                    image: 20,
                    scale: 1,
                }],
            });
        };
        let classic = Theme::classic();
        let rgba = |c: Rgba| Some([c.r, c.g, c.b, (c.a * 255.0).round() as u8]);
        let bg = rgba(classic.background);
        let ti = rgba(classic.tint);
        let to = rgba(classic.tone);
        let fg = rgba(classic.foreground);

        // Static posture: origin 0, run 4 is the identity mapping.
        comp.apply(&Message::UpsertSection(section(Some(cyc(100, 0, 4)))));
        draw(&mut comp);
        let fb = comp.paint(canvas, 1);
        assert_eq!(
            [
                fb.pixel(0, 0),
                fb.pixel(1, 0),
                fb.pixel(2, 0),
                fb.pixel(3, 0)
            ],
            [bg, ti, to, fg]
        );
        assert_eq!(comp.cycle_phase(CARD), Some(0));
        assert!(!comp.step_stepping());

        // First paint latches at t=0; the rAF gate stays on while a cycle
        // has more than one palette entry.
        comp.set_step_phase(Some(0.0), false);
        assert_eq!(comp.cycle_phase(CARD), Some(0));
        assert!(comp.step_stepping());
        comp.paint_delta(canvas, 1);
        assert!(comp.paint_delta(canvas, 1).rects.is_empty());
        comp.set_step_phase(Some(100.0), false);
        assert_eq!(comp.cycle_phase(CARD), Some(1));
        assert!(!comp.paint_delta(canvas, 1).rects.is_empty());
        let fb = comp.paint(canvas, 1);
        assert_eq!(
            [
                fb.pixel(0, 0),
                fb.pixel(1, 0),
                fb.pixel(2, 0),
                fb.pixel(3, 0)
            ],
            [ti, to, fg, bg],
            "phase 1 rotates every slot by one"
        );
        comp.set_step_phase(Some(400.0), false);
        assert_eq!(comp.cycle_phase(CARD), Some(0), "4 phases return to origin");

        // Same section id keeps its latch across an upsert; a removed prop
        // prunes the latch, and re-adding restarts it at the current clock.
        comp.apply(&Message::UpsertSection(section(Some(cyc(100, 0, 4)))));
        comp.set_step_phase(Some(500.0), false);
        assert_eq!(
            comp.cycle_phase(CARD),
            Some(1),
            "same section keeps its latch"
        );
        comp.apply(&Message::UpsertSection(section(None)));
        comp.set_step_phase(Some(600.0), false);
        assert_eq!(comp.cycle_phase(CARD), None, "removed cycle prunes");
        assert!(!comp.step_stepping());
        comp.apply(&Message::UpsertSection(section(Some(cyc(100, 0, 4)))));
        comp.set_step_phase(Some(600.0), false);
        assert_eq!(
            comp.cycle_phase(CARD),
            Some(0),
            "re-added cycle latches at 600"
        );
        comp.set_step_phase(Some(700.0), false);
        assert_eq!(comp.cycle_phase(CARD), Some(1));

        // Out-of-contract run: clamped to the four theme2 slots; origin 1
        // maps cell k to slot (1 + k + phase) mod 4.
        comp.apply(&Message::UpsertSection(section(Some(cyc(100, 1, 8)))));
        comp.set_step_phase(None, false);
        let fb = comp.paint(canvas, 1);
        assert_eq!(
            [
                fb.pixel(0, 0),
                fb.pixel(1, 0),
                fb.pixel(2, 0),
                fb.pixel(3, 0)
            ],
            [ti, to, fg, bg],
            "origin 1 run 8 clamps to run 4"
        );

        // Reduced motion paints phase 0 (the origin mapping) and stops the
        // loop, but still records the latch at the current clock.
        comp.apply(&Message::UpsertSection(section(Some(cyc(100, 1, 8)))));
        comp.set_step_phase(Some(1000.0), true);
        assert_eq!(comp.cycle_phase(CARD), Some(0));
        assert!(!comp.step_stepping());
        let fb = comp.paint(canvas, 1);
        assert_eq!(
            [
                fb.pixel(0, 0),
                fb.pixel(1, 0),
                fb.pixel(2, 0),
                fb.pixel(3, 0)
            ],
            [ti, to, fg, bg]
        );
        comp.set_step_phase(Some(1000.0), false);
        assert_eq!(comp.cycle_phase(CARD), Some(0), "latch recorded at 1000");
        comp.set_step_phase(Some(1100.0), false);
        assert_eq!(comp.cycle_phase(CARD), Some(1));
    }

    #[test]
    fn palette_cycle_composes_with_an_ancestor_wrap_step_phase() {
        let canvas = Size::new(4.0, 4.0);
        let (mut comp, _) = setup(4.0);
        let theme2 = Bitmap {
            width: 4,
            height: 1,
            encoding: BitmapEncoding::Theme2,
            data: vec![0b00_01_10_11],
        };
        comp.apply(&Message::UploadBitmap(20, theme2));
        let frame = |id: Id, cycle: Option<Cycle>| Section {
            id,
            position: Point::new(0.0, 0.0),
            size: Size::new(4.0, 4.0),
            capture: vec![],
            children: vec![],
            caret: None,
            playhead: None,
            step: None,
            cycle,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        };
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(4.0, 4.0),
            capture: vec![],
            children: vec![BADGE, 5],
            caret: None,
            playhead: None,
            step: Some(Step {
                nonce: 3,
                steps: 2,
                duration_ms: 100,
                wrap: Some(0),
            }),
            cycle: None,
            tag: None,
            pressed: None,
            drag: false,
            drag_size: None,
            slider: None,
            scroll: None,
            scroll_thumb: None,
        }));
        comp.apply(&Message::UpsertSection(frame(BADGE, None)));
        comp.apply(&Message::Draw {
            section: BADGE,
            ops: vec![rect_op(10, 0.0, 0.0, 4.0, 4.0)],
        });
        comp.apply(&Message::UpsertSection(frame(
            5,
            Some(Cycle {
                period_ms: 100,
                origin: 1,
                run: 8,
            }),
        )));
        comp.apply(&Message::Draw {
            section: 5,
            ops: vec![DrawOp::Image {
                position: Point::new(0.0, 0.0),
                image: 20,
                scale: 1,
            }],
        });

        // Static wrap posture: step frame 0 (the red rect), no cycle visible.
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([255, 0, 0, 255]));
        comp.set_step_phase(Some(0.0), false);
        assert_eq!(comp.step_index(CARD), Some(0));
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([255, 0, 0, 255]));
        // At 100ms the step advances to frame 1 and the cycle is at phase 1:
        // origin 1, run 8 clamped to 4, so cell 0 maps to slot 2 (tone).
        comp.set_step_phase(Some(100.0), false);
        assert_eq!(comp.step_index(CARD), Some(1));
        assert_eq!(comp.cycle_phase(5), Some(1));
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([75, 75, 130, 255]));
        assert_eq!(fb.pixel(1, 0), Some([0, 0, 0, 255]));
        assert_eq!(fb.pixel(2, 0), Some([255, 255, 255, 255]));
        assert_eq!(fb.pixel(3, 0), Some([255, 255, 0, 255]));
        // At 200ms the wrapping step returns to frame 0 while the child's
        // cycle phase keeps advancing independently.
        comp.set_step_phase(Some(200.0), false);
        assert_eq!(comp.step_index(CARD), Some(0));
        assert_eq!(comp.cycle_phase(5), Some(2));
        let fb = comp.paint(canvas, 1);
        assert_eq!(fb.pixel(0, 0), Some([255, 0, 0, 255]));
    }
}
// -------------------------------------------------------------------
/// The ADR-0067 differential corpus: the published `ui.route.hit` clauses
/// and the compositor's `hit_test` must agree on every (tree, point, kind)
/// case — the winner the clauses solve must be the section the scan picks,
/// and dropped must mean dropped on both sides. Fixtures: synthetic stress
/// trees (the rule facets: topmost-first, transparent middles, the wildcard
/// overlay, the ancestor clip, zero sizes, half-open edges, deep nesting,
/// overlapping siblings) and real view-produced trees (`render_isolated`
/// over the demo's morphs — buttons, docs, the editor, the REPL, chrome).
/// Points probe every section's rect corners (both polarities of the
/// half-open edge), centers, and interiors; kinds sweep the whole
/// `ui.event` family. The clause side solves through the loaded glossary
/// (`apply_first`); the compositor side applies `emit_tree`'s messages, so
/// both sides walk the same tree. Neither side is authoritative: a
/// divergence is a defect in whichever restatement drifted.
#[cfg(test)]
mod route_publication {
    use super::scene::{Event, EventKind, Message};
    use super::{Compositor, Id, Point};
    use crate::glossary::fixture_machine;
    use crate::interp::machine::Machine;
    use crate::runtime::{Applied, apply_first, fixture_entities, id, one_attr, render_isolated};
    use crate::value::Value;

    fn head(m: &Machine, name: &str) -> uuid::Uuid {
        id(m, name).expect("glossary ident")
    }

    fn key(m: &Machine, name: &str) -> Value {
        Value::box_(head(m, name), Vec::new())
    }

    fn pair(m: &Machine, name: &str, x: f64, y: f64) -> Value {
        Value::box_(head(m, name), vec![Value::float(x), Value::float(y)])
    }

    /// One `ui.section` value: position, size, optional capture kinds,
    /// children.
    fn section(
        m: &Machine,
        pos: (f64, f64),
        size: (f64, f64),
        captures: &[&str],
        children: Vec<Value>,
    ) -> Value {
        tagged_section(m, pos, size, captures, None, children)
    }

    /// One `ui.section` value with an optional `ui.section.tag` prop
    /// (ADR-0126) — the tagged trees the retarget sweeps exercise.
    fn tagged_section(
        m: &Machine,
        pos: (f64, f64),
        size: (f64, f64),
        captures: &[&str],
        tag: Option<&str>,
        children: Vec<Value>,
    ) -> Value {
        let mut props = im::OrdMap::new();
        props.insert(
            key(m, "ui.section.position"),
            Some(pair(m, "point", pos.0, pos.1)),
        );
        props.insert(
            key(m, "ui.section.size"),
            Some(pair(m, "size", size.0, size.1)),
        );
        if !captures.is_empty() {
            let mut members = im::OrdMap::new();
            for name in captures {
                members.insert(key(m, name), None);
            }
            props.insert(
                key(m, "ui.section.capture"),
                Some(Value::box_(
                    head(m, "ui.capture"),
                    vec![Value::map(members)],
                )),
            );
        }
        if let Some(t) = tag {
            props.insert(key(m, "ui.section.tag"), Some(Value::string(t.to_string())));
        }
        Value::box_(
            head(m, "ui.section"),
            vec![Value::map(props), Value::list(children)],
        )
    }

    fn point(m: &Machine, x: f64, y: f64) -> Value {
        pair(m, "point", x, y)
    }

    fn kind(m: &Machine, name: &str) -> Value {
        key(m, name)
    }

    /// A primitive `ui.rect` for interleaved tree fixtures — invisible to
    /// routing, but occupying a raw child slot in the element tree.
    fn primitive_rect(m: &Machine, x: f64, y: f64, w: f64, h: f64) -> Value {
        let mut props = im::OrdMap::new();
        props.insert(key(m, "ui.rect.position"), Some(pair(m, "point", x, y)));
        props.insert(key(m, "ui.rect.size"), Some(pair(m, "size", w, h)));
        props.insert(key(m, "ui.rect.style"), Some(key(m, "ui.style.card")));
        Value::box_(head(m, "ui.rect"), vec![Value::map(props)])
    }

    /// The clause side: solve `ui.route.hit(path, tree, point, kind)`.
    /// `None` is the dropped event; a throw is a defect.
    fn solve(
        m: &mut Machine,
        clause: &Value,
        tree: &Value,
        at: &Value,
        kind: &Value,
    ) -> Option<Value> {
        match apply_first(
            m,
            clause,
            vec![tree.clone(), at.clone(), kind.clone()],
            "path",
        )
        .unwrap_or_else(|e| panic!("ui.route.hit failed to run: {e}"))
        {
            Applied::Tree(path) => Some(path),
            Applied::Exhausted => None,
            Applied::Threw(thrown) => panic!(
                "ui.route.hit threw: {}",
                crate::interp::printer::render_display(&thrown, &m.idents)
            ),
        }
    }

    /// The clause tree's paint-order walk: pre-order DFS, each section's
    /// path (as a value list) and absolute rect.
    fn walk_tree(
        m: &Machine,
        tree: &Value,
        origin: (f64, f64),
        path: &Value,
        out: &mut Vec<(Value, (f64, f64, f64, f64))>,
    ) {
        let (head_id, sec_items) = tree.resolve_box().expect("section box");
        if head_id != head(m, "ui.section") {
            // a primitive (ui.rect/ui.text/…): not a section, invisible to
            // routing — but it still occupies its child index
            return;
        }
        let props = sec_items[0].resolve_map().expect("section props");
        let get = |name: &str| -> (f64, f64) {
            let v = props
                .get(&key(m, name))
                .and_then(|o| o.as_ref())
                .expect(name);
            let (_, items) = v.resolve_box().expect("pair");
            (
                items[0].resolve_float().expect("x"),
                items[1].resolve_float().expect("y"),
            )
        };
        let (x, y) = get("ui.section.position");
        let (w, h) = get("ui.section.size");
        let ox = origin.0 + x;
        let oy = origin.1 + y;
        out.push((path.clone(), (ox, oy, ox + w, oy + h)));
        let children = sec_items.get(1);
        let child_items = match children {
            Some(c) => c.resolve_box().expect("children list").1,
            None => return,
        };
        // ADR-0311: paths index section children only; primitives are
        // skipped without consuming an index.
        let mut sec_i = 0usize;
        for child in child_items.iter() {
            let (child_head, _) = child.resolve_box().expect("element box");
            if child_head != head(m, "ui.section") {
                continue;
            }
            let child_path = Value::list(
                path.resolve_box()
                    .expect("path list")
                    .1
                    .iter()
                    .cloned()
                    .chain(std::iter::once(Value::int(sec_i as i64)))
                    .collect::<Vec<_>>(),
            );
            sec_i += 1;
            walk_tree(m, child, (ox, oy), &child_path, out);
        }
    }

    /// Probe points for one rect: the four corners (the low corner inside,
    /// the high corner outside — the half-open contract's both edges), the
    /// center, and two interior points.
    fn rect_points(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
        let xm = (x0 + x1) / 2.0;
        let ym = (y0 + y1) / 2.0;
        vec![
            (x0, y0),
            (x1, y0),
            (x0, y1),
            (x1, y1),
            (xm, ym),
            (x0 + 0.5, y0 + 0.5),
            (x1 - 0.5, y1 - 0.5),
        ]
    }

    /// The kinds the corpus sweeps: the whole routed family, including the
    /// pinned/deferred ones (capture-gated the same way).
    const KINDS: &[&str] = &[
        "ui.event.pointer.down",
        "ui.event.pointer.up",
        "ui.event.pointer.move",
        "ui.event.click",
        "ui.event.key",
        "ui.event.text",
        "ui.event.moved",
        "ui.event.resized",
        "ui.event.scrolled",
        "ui.event.selected",
        "ui.event.focus.gained",
        "ui.event.focus.lost",
    ];

    /// One tree's full sweep: every probe point × every kind, both sides.
    fn sweep(m: &mut Machine, clause: &Value, tree: &Value, label: &str) {
        let messages = crate::emit::emit_tree(m, tree).expect("emit_tree");
        let mut comp = Compositor::new();
        for msg in &messages {
            comp.apply(msg);
        }
        let warnings = comp.take_warnings();
        assert!(
            warnings.is_empty(),
            "{label}: compositor warnings {warnings:?}"
        );

        let mut sections = Vec::new();
        walk_tree(m, tree, (0.0, 0.0), &Value::list(Vec::new()), &mut sections);

        let mut points: Vec<(f64, f64)> = Vec::new();
        for (_, rect) in &sections {
            for p in rect_points(rect.0, rect.1, rect.2, rect.3) {
                if !points.contains(&p) {
                    points.push(p);
                }
            }
        }

        let order = comp.paint_order();
        for (px, py) in points {
            for kname in KINDS {
                let kv = kind(m, kname);
                let clause_winner = solve(m, clause, tree, &point(m, px, py), &kv);
                let scan = comp.hit_test(Point::new(px, py), kname);
                match (clause_winner, scan) {
                    (None, None) => {}
                    (Some(path), Some(flat)) => {
                        let clause_index = sections
                            .iter()
                            .position(|(p, _)| *p == path)
                            .unwrap_or_else(|| panic!("{label}: the clause path names no section"));
                        let scan_index = order
                            .iter()
                            .position(|&i| i == flat.id)
                            .expect("the scan's winner is a live section");
                        assert_eq!(
                            clause_index, scan_index,
                            "{label}: ({px}, {py}) {kname} — clauses chose paint index {clause_index}, the scan chose {scan_index}"
                        );
                    }
                    (Some(path), None) => panic!(
                        "{label}: ({px}, {py}) {kname} — the clauses chose {path:?}, the scan dropped"
                    ),
                    (None, Some(flat)) => panic!(
                        "{label}: ({px}, {py}) {kname} — the scan chose section {}, the clauses dropped",
                        flat.id
                    ),
                }
            }
        }
    }

    fn route_clause(m: &Machine) -> Value {
        one_attr(
            m,
            head(m, "ui.route.hit"),
            head(m, "predicate"),
            "ui.route.hit clause",
        )
        .expect("ui.route.hit carries a clause")
    }

    /// The synthetic route corpus: one tree per rule facet, over synthetic
    /// geometry. Shared by the conformance test and the perf probe (ADR-0194).
    fn synthetic_route_corpus(m: &Machine) -> Vec<(&'static str, Value)> {
        let mut corpus = Vec::new();

        // the rule facets in one tree: a capturing root over a transparent
        // middle, a capturing button, a poking child (the ancestor clip),
        // a wildcard overlay, a zero-size section
        let rules = section(
            &m,
            (0.0, 0.0),
            (120.0, 80.0),
            &["ui.event.pointer.down"],
            vec![
                section(
                    &m,
                    (4.0, 4.0),
                    (40.0, 60.0),
                    &[],
                    vec![
                        section(
                            &m,
                            (2.0, 2.0),
                            (20.0, 8.0),
                            &["ui.event.pointer.down", "ui.event.click"],
                            vec![],
                        ),
                        section(&m, (30.0, 50.0), (20.0, 8.0), &["ui.event.click"], vec![]),
                    ],
                ),
                section(&m, (60.0, 0.0), (40.0, 40.0), &["ui.event.any"], vec![]),
                section(&m, (30.0, 20.0), (0.0, 0.0), &["ui.event.click"], vec![]),
            ],
        );
        corpus.push(("rules", rules));

        // deep nesting: the candidate is six levels down, every ancestor
        // containing the point
        let mut nested = section(&m, (3.0, 3.0), (4.0, 4.0), &["ui.event.click"], vec![]);
        for _ in 0..5 {
            nested = section(
                &m,
                (1.0, 1.0),
                (60.0, 60.0),
                &[],
                vec![std::mem::replace(&mut nested, Value::list(Vec::new()))],
            );
        }
        nested = section(
            &m,
            (0.0, 0.0),
            (64.0, 64.0),
            &["ui.event.pointer.down"],
            vec![std::mem::replace(&mut nested, Value::list(Vec::new()))],
        );
        corpus.push(("nested", nested));

        // overlapping siblings: the later one paints on top and wins
        let overlapping = section(
            &m,
            (0.0, 0.0),
            (100.0, 100.0),
            &[],
            vec![
                section(&m, (10.0, 10.0), (50.0, 50.0), &["ui.event.click"], vec![]),
                section(&m, (30.0, 30.0), (50.0, 50.0), &["ui.event.click"], vec![]),
            ],
        );
        corpus.push(("overlapping", overlapping));

        // the assembly shape: a capturing plane, a frame on it, a view
        // section inside the frame, chrome beside it, the root capturing
        // nothing
        let assembled = section(
            &m,
            (0.0, 0.0),
            (200.0, 150.0),
            &[],
            vec![
                section(
                    &m,
                    (0.0, 0.0),
                    (200.0, 150.0),
                    &["ui.event.pointer.down", "ui.event.scrolled"],
                    vec![section(
                        &m,
                        (20.0, 20.0),
                        (60.0, 40.0),
                        &["ui.event.pointer.down", "ui.event.click"],
                        vec![section(
                            &m,
                            (8.0, 8.0),
                            (20.0, 8.0),
                            &["ui.event.pointer.down", "ui.event.click"],
                            vec![],
                        )],
                    )],
                ),
                section(
                    &m,
                    (120.0, 10.0),
                    (70.0, 30.0),
                    &["ui.event.pointer.down", "ui.event.click"],
                    vec![],
                ),
            ],
        );
        corpus.push(("assembled", assembled));

        // tagged: a capturing frame over tagged, untagged, and captureless
        // buttons — the click retargets within the grabber's subtree
        // (ADR-0127) and the tag rides (ADR-0126); both restatements bound.
        // The sweep's press grabs the frame (the buttons capture click-only,
        // the union carries the press), the release-inside click re-resolves
        // — over the tagged button a tagged click, over the untagged one a
        // one-slot click, over the captureless ghost and the frame's own
        // areas the frame itself.
        let tagged = section(
            &m,
            (0.0, 0.0),
            (100.0, 80.0),
            &[],
            vec![section(
                &m,
                (0.0, 0.0),
                (100.0, 80.0),
                &["ui.event.pointer.down"],
                vec![
                    tagged_section(
                        &m,
                        (10.0, 10.0),
                        (30.0, 18.0),
                        &["ui.event.click"],
                        Some("home"),
                        vec![],
                    ),
                    tagged_section(
                        &m,
                        (10.0, 32.0),
                        (30.0, 18.0),
                        &["ui.event.click"],
                        None,
                        vec![],
                    ),
                    tagged_section(&m, (10.0, 54.0), (30.0, 18.0), &[], Some("ghost"), vec![]),
                ],
            )],
        );
        corpus.push(("tagged", tagged));

        // interleaved: primitives before, between, and after capturing
        // sections — exact painter's order with section-only paths
        // (ADR-0310/0311). The overlapping sections and middle primitive
        // probe the same point from both paint and routing sides.
        let interleaved = section(
            &m,
            (0.0, 0.0),
            (160.0, 100.0),
            &[],
            vec![
                primitive_rect(&m, 0.0, 0.0, 160.0, 100.0),
                section(
                    &m,
                    (10.0, 10.0),
                    (80.0, 60.0),
                    &["ui.event.click"],
                    vec![
                        primitive_rect(&m, 0.0, 0.0, 80.0, 60.0),
                        section(&m, (4.0, 4.0), (40.0, 20.0), &["ui.event.click"], vec![]),
                        primitive_rect(&m, 0.0, 0.0, 20.0, 20.0),
                    ],
                ),
                primitive_rect(&m, 40.0, 20.0, 40.0, 20.0),
                section(&m, (30.0, 30.0), (80.0, 60.0), &["ui.event.click"], vec![]),
                primitive_rect(&m, 50.0, 10.0, 10.0, 10.0),
            ],
        );
        corpus.push(("interleaved", interleaved));

        // windowed: the bar/ring pairing row (ADR-0250) — a bar, its
        // frame, and its gapped ring. The sweep's presses hit the bar
        // (top-mid), the ring's corner nubs and side bands, the frame's
        // body, and the ring's top-mid gap falling through to the bar.
        let windowed = section(
            &m,
            (0.0, 0.0),
            (200.0, 150.0),
            &[],
            vec![
                section(
                    &m,
                    (20.0, 24.0),
                    (60.0, 16.0),
                    &["ui.event.pointer.down", "ui.event.moved"],
                    vec![],
                ),
                section(
                    &m,
                    (20.0, 40.0),
                    (60.0, 40.0),
                    &["ui.event.pointer.down"],
                    vec![],
                ),
                section(
                    &m,
                    (16.0, 36.0),
                    (68.0, 48.0),
                    &["ui.event.pointer.down", "ui.event.resized"],
                    vec![],
                ),
            ],
        );
        corpus.push(("windowed", windowed));
        corpus
    }

    /// The stress trees: one per rule facet, over synthetic geometry.
    #[test]
    fn synthetic_trees_conform() {
        let mut m = fixture_machine();
        let clause = route_clause(&m);
        let corpus = synthetic_route_corpus(&m);
        let (_, counts) = crate::perf::count::record(|| {
            for (label, tree) in &corpus {
                sweep(&mut m, &clause, tree, label);
            }
        });
        // ADR-0194's deterministic work budget: read-side solving shares the
        // task view (one deep clone per query entry, none per fork or
        // checkpoint), never replays the log, and stays within the measured
        // step envelope. Wall time is measured only by `bench_route_sweep`.
        assert!(counts.asks > 0, "the sweep must solve: {counts:?}");
        assert!(counts.forks > 0, "the route clauses must fork: {counts:?}");
        assert!(
            counts.view_clones >= counts.forks,
            "every fork must share a view handle: {counts:?}"
        );
        assert_eq!(
            counts.db_checkouts, 0,
            "read-side solving replayed the DB log: {counts:?}"
        );
        assert_eq!(
            counts.disk_loads, 0,
            "the conformance sweep re-loaded the disk machine: {counts:?}"
        );
        assert!(
            counts.checkout_clones <= counts.asks + counts.writes + counts.snapshots + 64,
            "read-side forks/checkpoints deep-cloned the checkout (expected at most one per query entry, own write, or snapshot, with small headroom): {counts:?}"
        );
        assert!(
            counts.solver_steps <= 200_000,
            "the synthetic route sweep exceeded its step budget: {counts:?}"
        );
    }

    /// Perf probe (ADR-0194): the synthetic route sweep per tree with work
    /// counts. Timing is reported here, never asserted.
    #[test]
    #[ignore = "perf probe, not an assertion; run with --ignored"]
    fn bench_route_sweep() {
        let mut m = fixture_machine();
        let clause = route_clause(&m);
        let corpus = synthetic_route_corpus(&m);
        let t_all = std::time::Instant::now();
        let (_, counts) = crate::perf::count::record(|| {
            for (label, tree) in &corpus {
                let t = std::time::Instant::now();
                sweep(&mut m, &clause, tree, label);
                println!("route sweep {label}: {:?}", t.elapsed());
            }
        });
        println!("route sweep total: {:?}", t_all.elapsed());
        println!("route sweep work: {counts:?}");
    }

    /// Real view-produced trees: the fixture roster rendered in isolation,
    /// the same sweep (ADR-0309).
    #[test]
    fn fixture_view_trees_conform() {
        let mut m = fixture_machine();
        let seed = fixture_entities(&m).expect("fixture entities");
        let clause = route_clause(&m);
        for (name, morph) in [
            ("link", seed.link),
            ("doc", seed.doc),
            ("card", seed.card),
            ("editor", seed.editor),
            ("box", seed.box_a),
            ("pane", seed.pane),
            ("repl", seed.repl),
            ("interleaved", seed.interleaved),
        ] {
            let tree =
                render_isolated(&mut m, morph).unwrap_or_else(|e| panic!("{name} renders: {e}"));
            sweep(&mut m, &clause, &tree, name);
        }
    }

    // ---- wave 2: the pointer-stream rules -------------------------------

    /// The delivery shape both sides compare: the kind's ident plus the
    /// payload (a point, or key text + sorted mods).
    #[derive(Debug, Clone, PartialEq)]
    enum Shape {
        Point(String, f64, f64),
        /// The tagged click (ADR-0126): the two-slot `ui.event.click(point,
        /// tag)` value, its own shape so the sweep can tell a tagged
        /// delivery from an untagged one.
        TaggedClick(String, f64, f64, String),
        Key(String, Vec<String>),
        Text(String),
    }

    fn shape_of_event(m: &Machine, ev: &Value) -> Shape {
        let (head, items) = ev.resolve_box().expect("event box");
        let name = m
            .idents
            .name(&head)
            .expect("event head resolves")
            .to_string();
        match name.as_str() {
            "ui.event.click" => {
                let (_, p) = items[0].resolve_box().expect("point");
                let x = p[0].resolve_float().expect("x");
                let y = p[1].resolve_float().expect("y");
                match items.len() {
                    // the one-slot untagged value, the two-slot tagged one
                    // (ADR-0126); other arities are not delivered values
                    1 => Shape::Point(name, x, y),
                    2 => Shape::TaggedClick(
                        name,
                        x,
                        y,
                        items[1].resolve_string().expect("tag").to_string(),
                    ),
                    n => panic!("ui.event.click arity {n} is no delivered value"),
                }
            }
            "ui.event.pointer.down"
            | "ui.event.pointer.up"
            | "ui.event.pointer.move"
            | "ui.event.moved"
            | "ui.event.scrolled" => {
                let (_, p) = items[0].resolve_box().expect("point");
                Shape::Point(
                    name,
                    p[0].resolve_float().expect("x"),
                    p[1].resolve_float().expect("y"),
                )
            }
            "ui.event.key" => {
                let text = items[0].resolve_string().expect("text").to_string();
                let mods = items[1].resolve_map().expect("mods set");
                let mut names: Vec<String> = mods
                    .keys()
                    .map(|k| {
                        m.idents
                            .name(&k.resolve_box().expect("mod box").0)
                            .expect("mod resolves")
                            .to_string()
                    })
                    .collect();
                names.sort();
                Shape::Key(text, names)
            }
            "ui.event.text" => Shape::Text(items[0].resolve_string().expect("text").to_string()),
            other => panic!("unexpected event head {other}"),
        }
    }

    fn shape_of_kind(k: &EventKind) -> Shape {
        match k {
            EventKind::PointerDown(p) | EventKind::PointerDownShift(p) => {
                Shape::Point("ui.event.pointer.down".into(), p.x, p.y)
            }
            EventKind::PointerMove(p) => Shape::Point("ui.event.pointer.move".into(), p.x, p.y),
            EventKind::PointerUp(p) | EventKind::PointerUpShift(p) => {
                Shape::Point("ui.event.pointer.up".into(), p.x, p.y)
            }
            EventKind::Selected { .. } => Shape::Point("ui.event.selected".into(), 0.0, 0.0),
            EventKind::Click { at, tag } => match tag {
                None => Shape::Point("ui.event.click".into(), at.x, at.y),
                Some(t) => Shape::TaggedClick("ui.event.click".into(), at.x, at.y, t.clone()),
            },
            EventKind::Moved(p) => Shape::Point("ui.event.moved".into(), p.x, p.y),
            // The resize commit's machinery routes it before any view sees
            // it (the delivery mask), so the sweeps never produce one; the
            // arm exists for the exhaustive match.
            EventKind::Resized(_) => Shape::Point("ui.event.resized".into(), 0.0, 0.0),
            // The tear-off commit likewise: machinery's (ADR-0141), the
            // sweeps never produce one.
            EventKind::Torn { .. } => Shape::Point("ui.event.torn".into(), 0.0, 0.0),
            // The slide commit is machinery's (ADR-0176); the sweeps never
            // produce one.
            EventKind::Slid { .. } => Shape::Point("ui.event.slid".into(), 0.0, 0.0),
            EventKind::Scrolled(p) => Shape::Point("ui.event.scrolled".into(), p.x, p.y),
            EventKind::Key { text, mods } => {
                let mut names = mods.clone();
                names.sort();
                Shape::Key(text.clone(), names)
            }
            EventKind::Text(text) => Shape::Text(text.clone()),
            EventKind::FocusGained => Shape::Point("ui.event.focus.gained".into(), 0.0, 0.0),
            EventKind::FocusLost => Shape::Point("ui.event.focus.lost".into(), 0.0, 0.0),
        }
    }

    /// One clause delivery: (paint-order index, shape).
    fn delivery_shape(
        m: &Machine,
        sections: &[(Value, (f64, f64, f64, f64))],
        delivery: &Value,
    ) -> (usize, Shape) {
        let (_, items) = delivery.resolve_box().expect("delivery pair");
        let (path, ev) = (&items[0], &items[1]);
        let index = sections
            .iter()
            .position(|(p, _)| *p == *path)
            .unwrap_or_else(|| panic!("delivery path names no section"));
        (index, shape_of_event(m, ev))
    }

    /// The clause deliveries list, normalized.
    fn deliveries_of(
        m: &mut Machine,
        sections: &[(Value, (f64, f64, f64, f64))],
        v: Value,
    ) -> Vec<(usize, Shape)> {
        let (_, items) = v.resolve_box().expect("deliveries list");
        items
            .iter()
            .map(|d| delivery_shape(m, sections, d))
            .collect()
    }

    /// Solve a one-output route arm (`apply([deliveries, …args], clause)`).
    fn arm(
        m: &mut Machine,
        entry: &str,
        args: Vec<Value>,
        sections: &[(Value, (f64, f64, f64, f64))],
    ) -> Vec<(usize, Shape)> {
        let entity = id(m, entry).expect("route entry");
        let clause = one_attr(m, entity, id(m, "predicate").expect("predicate"), "clause")
            .expect("clause attr");
        match apply_first(m, &clause, args, "deliveries").unwrap_or_else(|e| panic!("{entry}: {e}"))
        {
            Applied::Tree(v) => deliveries_of(m, sections, v),
            Applied::Exhausted => {
                panic!("{entry} exhausted — dropped deliveries are a value, never absence")
            }
            Applied::Threw(t) => panic!("{entry} threw: {}", crate::runtime::throw_string(m, &t)),
        }
    }

    /// Solve the press arm — two outputs (deliveries, grab).
    fn arm_press(
        m: &mut Machine,
        tree: &Value,
        at: &Value,
        sections: &[(Value, (f64, f64, f64, f64))],
    ) -> (Vec<(usize, Shape)>, Option<Value>) {
        let entity = id(m, "ui.route.press").expect("route entry");
        let clause = one_attr(m, entity, id(m, "predicate").expect("predicate"), "clause")
            .expect("clause attr");
        let dname = "deliveries";
        let gname = "grab";
        let id1 = crate::value::VarId::fresh();
        let id2 = crate::value::VarId::fresh();
        let mut full = vec![
            Value::var_trail(dname.to_string(), id1.clone()),
            Value::var_trail(gname.to_string(), id2.clone()),
            tree.clone(),
            at.clone(),
        ];
        let goal = crate::interp::ir::Predicate::Call {
            head: "apply".to_string(),
            args: vec![
                crate::runtime::term(m, &Value::list(full.drain(..).collect::<Vec<_>>()))
                    .expect("deliveries/grab list"),
                crate::runtime::term(m, &clause).expect("clause"),
            ],
        };
        let mut sols = m.ask(
            goal,
            vec![(dname.to_string(), id1), (gname.to_string(), id2)],
        );
        let sol = sols.next().expect("press always has a solution");
        let sol = match sol {
            Ok(s) => s,
            Err(t) => panic!("press threw: {}", crate::runtime::throw_string(m, &t)),
        };
        let find = |name: &str| -> Value {
            sol.bindings
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .expect("binding")
        };
        let deliveries = deliveries_of(m, sections, find("deliveries"));
        // the grab option: ok(path) keeps the path; fail() is None
        let grab_v = find("grab");
        let (ghead, gitems) = grab_v.resolve_box().expect("grab option");
        let grab = if ghead == id(m, "ok").expect("ok") {
            Some(gitems[0].clone())
        } else {
            None
        };
        (deliveries, grab)
    }

    fn grab_arg(m: &Machine, g: &Option<Value>) -> Value {
        match g {
            Some(path) => Value::box_(id(m, "ok").expect("ok"), vec![path.clone()]),
            None => Value::box_(id(m, "fail").expect("fail"), Vec::new()),
        }
    }

    /// Compare one gesture's deliveries and the grab state.
    fn compare(
        label: &str,
        step: &str,
        comp_events: Vec<Event>,
        clause_events: Vec<(usize, Shape)>,
        got_grab: Option<Id>,
        want_grab: &Option<Value>,
        order: &[Id],
        sections: &[(Value, (f64, f64, f64, f64))],
    ) {
        let mut got: Vec<(usize, Shape)> = comp_events
            .into_iter()
            .map(|e| {
                let index = order
                    .iter()
                    .position(|&i| i == e.section)
                    .expect("event section live");
                (index, shape_of_kind(&e.kind))
            })
            .collect();
        got.sort_by_key(|(i, _)| *i);
        let mut want = clause_events;
        want.sort_by_key(|(i, _)| *i);
        assert_eq!(got, want, "{label}: {step} deliveries diverge");
        let want_index = want_grab.as_ref().map(|path| {
            sections
                .iter()
                .position(|(p, _)| *p == *path)
                .expect("grab path names a section")
        });
        let got_index = got_grab.map(|g| {
            order
                .iter()
                .position(|&i| i == g)
                .expect("grab section live")
        });
        assert_eq!(got_index, want_index, "{label}: {step} grab diverges");
    }

    fn path_at(sections: &[(Value, (f64, f64, f64, f64))], i: usize) -> Value {
        sections[i].0.clone()
    }

    /// The wave-2 sweep: scripted gesture sequences over one tree, every
    /// arm compared — deliveries and the threaded grab. Each section gets
    /// the full treatment: press, move, drag-release, spot click, scrolls,
    /// a focused key. The fallback path rides the assembled contract's
    /// plane (index 0) for the assembled fixture; real trees get none.
    fn gesture_sweep(m: &mut Machine, tree: &Value, fallback: Option<Value>, label: &str) {
        let messages = crate::emit::emit_tree(m, tree).expect("emit_tree");
        let mut comp = Compositor::new();
        for msg in &messages {
            comp.apply(msg);
        }
        let warnings = comp.take_warnings();
        assert!(
            warnings.is_empty(),
            "{label}: compositor warnings {warnings:?}"
        );

        let mut sections = Vec::new();
        walk_tree(m, tree, (0.0, 0.0), &Value::list(Vec::new()), &mut sections);
        let order = comp.paint_order();
        let fallback_arg = match &fallback {
            Some(p) => Value::box_(id(m, "ok").expect("ok"), vec![p.clone()]),
            None => Value::box_(id(m, "fail").expect("fail"), Vec::new()),
        };

        for (si, (_, rect)) in sections.iter().enumerate() {
            let cx = (rect.0 + rect.2) / 2.0;
            let cy = (rect.1 + rect.3) / 2.0;

            // press + move + drag-release
            comp.pointer_down(Point::new(cx, cy));
            let (d, g) = arm_press(m, tree, &point(m, cx, cy), &sections);
            compare(
                label,
                "press",
                comp.take_events(),
                d,
                comp.grab(),
                &g,
                &order,
                &sections,
            );
            comp.pointer_move(Point::new(cx + 2.0, cy + 1.0));
            let d = arm(
                m,
                "ui.route.move",
                vec![tree.clone(), point(m, cx + 2.0, cy + 1.0), grab_arg(m, &g)],
                &sections,
            );
            compare(
                label,
                "move",
                comp.take_events(),
                d,
                comp.grab(),
                &g,
                &order,
                &sections,
            );
            comp.pointer_up(Point::new(cx + 5.0, cy + 3.0));
            let d = arm(
                m,
                "ui.route.release",
                vec![
                    tree.clone(),
                    point(m, cx + 5.0, cy + 3.0),
                    grab_arg(m, &g),
                    point(m, cx, cy),
                ],
                &sections,
            );
            compare(
                label,
                "drag release",
                comp.take_events(),
                d,
                comp.grab(),
                &None,
                &order,
                &sections,
            );

            // press-and-release on the spot: the click case
            comp.pointer_down(Point::new(cx, cy));
            let (d, g2) = arm_press(m, tree, &point(m, cx, cy), &sections);
            compare(
                label,
                "re-press",
                comp.take_events(),
                d,
                comp.grab(),
                &g2,
                &order,
                &sections,
            );
            comp.pointer_up(Point::new(cx, cy));
            let d = arm(
                m,
                "ui.route.release",
                vec![
                    tree.clone(),
                    point(m, cx, cy),
                    grab_arg(m, &g2),
                    point(m, cx, cy),
                ],
                &sections,
            );
            compare(
                label,
                "click release",
                comp.take_events(),
                d,
                comp.grab(),
                &None,
                &order,
                &sections,
            );

            // scrolls: free arm with and without the fallback
            comp.scroll_commit(Point::new(cx, cy), Point::new(1.0, 1.0), None);
            let d = arm(
                m,
                "ui.route.scroll",
                vec![
                    tree.clone(),
                    point(m, cx, cy),
                    point(m, 1.0, 1.0),
                    grab_arg(m, &None),
                    fallback_arg.clone(),
                ],
                &sections,
            );
            compare(
                label,
                "scroll",
                comp.take_events(),
                d,
                comp.grab(),
                &None,
                &order,
                &sections,
            );

            // key with this section focused
            comp.apply(&Message::SetFocus(Some(order[si])));
            comp.take_events(); // the focus.lost/gained pairs: machinery
            comp.key("x", &[]);
            let d = arm(
                m,
                "ui.route.key",
                vec![
                    tree.clone(),
                    grab_arg(m, &Some(path_at(&sections, si))),
                    Value::string("x".into()),
                    Value::map(im::OrdMap::new()),
                ],
                &sections,
            );
            compare(
                label,
                "key",
                comp.take_events(),
                d,
                comp.grab(),
                &None,
                &order,
                &sections,
            );
        }
    }

    /// The wave-2 fixture: the assembly shape with the capture unions the
    /// driver's frames carry (ADR-0054 decision 6).
    #[test]
    fn wave2_assembled_conforms() {
        let mut m = fixture_machine();
        let board = section(
            &m,
            (0.0, 0.0),
            (200.0, 150.0),
            &[],
            vec![
                section(
                    &m,
                    (0.0, 0.0),
                    (180.0, 140.0),
                    &["ui.event.pointer.down", "ui.event.scrolled"],
                    vec![section(
                        &m,
                        (20.0, 20.0),
                        (60.0, 40.0),
                        &[
                            "ui.event.pointer.down",
                            "ui.event.click",
                            "ui.event.pointer.move",
                            "ui.event.moved",
                        ],
                        vec![section(
                            &m,
                            (8.0, 8.0),
                            (20.0, 8.0),
                            &[
                                "ui.event.pointer.down",
                                "ui.event.click",
                                "ui.event.pointer.move",
                                "ui.event.moved",
                                "ui.event.key",
                            ],
                            vec![],
                        )],
                    )],
                ),
                section(
                    &m,
                    (120.0, 10.0),
                    (70.0, 30.0),
                    &["ui.event.pointer.down", "ui.event.click"],
                    vec![],
                ),
            ],
        );
        let plane = Value::list(vec![Value::int(0)]);
        gesture_sweep(&mut m, &board, Some(plane), "wave2-assembled");
    }

    /// Real view trees under gestures: the fixture pane's nested tagged
    /// controls, the tagged capturing card, and the untagged box (ADR-0309).
    #[test]
    fn wave2_fixture_trees_conform() {
        let mut m = fixture_machine();
        let seed = fixture_entities(&m).expect("fixture entities");
        for (name, morph) in [
            ("pane", seed.pane),
            ("card", seed.card),
            ("box", seed.box_a),
            ("interleaved", seed.interleaved),
        ] {
            let tree =
                render_isolated(&mut m, morph).unwrap_or_else(|e| panic!("{name} renders: {e}"));
            gesture_sweep(&mut m, &tree, None, name);
        }
    }

    /// A non-zero-origin grabbing frame whose deeper click target sits far
    /// enough from the frame's own origin that a subtree-local subtraction
    /// would miss it (ADR-0067's release-click amendment): the published
    /// scan must run at the subtree's parent origin, agreeing with the
    /// compositor's `retarget_click` as the point×kind corpus agrees on hits.
    #[test]
    fn wave2_nonzero_origin_retarget_conforms() {
        let mut m = fixture_machine();
        let tree = section(
            &m,
            (0.0, 0.0),
            (160.0, 140.0),
            &[],
            vec![section(
                &m,
                (40.0, 40.0),
                (80.0, 70.0),
                &["ui.event.pointer.down", "ui.event.click"],
                vec![section(
                    &m,
                    (30.0, 20.0),
                    (40.0, 40.0),
                    &["ui.event.click"],
                    vec![],
                )],
            )],
        );
        gesture_sweep(&mut m, &tree, None, "nonzero-retarget");
    }
}
