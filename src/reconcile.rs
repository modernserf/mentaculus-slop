//! The view runtime's diff half (wave 4 item 7.3) — the persistent emitter
//! behind ADR-0010's "the view runtime assigns stable section ids by tree
//! position" rule ([`crate::emit`] is the static half: one anonymous walk,
//! no memory). A [`Reconciler`] re-solves a view, resolves the fresh element
//! tree into a *shadow* (protocol shapes with entity refs still unresolved
//! to protocol ids), diffs it against the previous emission, and appends
//! only the delta messages to its log. Execution is in-worker per
//! ADR-0051's decision 4 — the harness runs the same code in-process; the
//! deployment binds it in the machine's SharedWorker, where the log is also
//! the new-client catch-up replay ([`Reconciler::log`]).
//!
//! ## The contract
//!
//! **Ids are stable by tree position.** The root keeps its id across
//! emissions; section children match pairwise by index among their kind —
//! sections among sections, primitives among primitives, so primitive churn
//! never disturbs section identity. New nodes take fresh ids from a
//! monotonic counter (never reused — a deleted subtree's id is retired);
//! on first emission the counter reproduces the static emitter's discipline
//! exactly (root 1, sections pre-assigned pre-order at parent entry,
//! resources at reference time). Section paths are section-only indices at
//! every level (the primitives-precede constraint is lifted; ADR-0311), so
//! a primitive insertion never shifts a section's path. The position rule's
//! honest consequence: inserting a section before existing ones shifts every
//! later sibling's position — each inherits its predecessor's id and
//! re-upserts; removing a prefix lets the survivor inherit the dropped id.
//! Matching by element keys would avoid the churn; elements are anonymous
//! values, so keys would be a vocabulary extension, not a reconciler fix.
//!
//! **A pure permutation of section children is a reorder.** When every
//! section child's own props (position, size, capture, caret) match a
//! previous sibling's — a multiset match with a different sequence —
//! children match by props instead of by index and the parent emits
//! [`Message::ReorderChildren`]. Any add/remove/edit breaks the permutation
//! and the lists align pairwise by index again, so the common
//! gesture-commit delta (one section moved) re-upserts only that section.
//! The same holds inside an interleaved section: `DrawOp::Child { index }`
//! names a slot in `Section.children`, so a section-only permutation needs
//! no `Draw` replacement (ADR-0310/0311).
//!
//! **Delta shapes**, per node: own props changed or the section-children
//! set changed → [`Message::UpsertSection`] (the protocol's replace-whole
//! node, children list included); same ids reordered →
//! `ReorderChildren`; the paint pattern changed (primitive content/count or
//! an interleaving crossing) → [`Message::Draw`], empty ops clearing the
//! section's draws; children with no new partner → [`Message::DeleteSection`]
//! (the compositor removes the descendant subtree). A well-ordered section
//! (all primitives before all child sections) emits the legacy primitives-
//! only `Draw`; only an interleaved section emits the ordered list with
//! `DrawOp::Child` slots, so well-ordered logs stay byte-identical
//! (ADR-0310). Parents emit their structural message first, then deletes,
//! then walk children — the log reads pre-order like a fresh emission.
//!
//! **Resources refresh every emission.** The shadow resolves each
//! referenced style/pattern/image/theme entity's content up front (all
//! decode errors land before any state changes — a rejected emission leaves
//! the reconciler untouched). At emission each referenced resource is
//! compared against the last uploaded content: equal → reuse the protocol
//! id, changed → re-upload *the same id* (upload-over-id replaces), fresh →
//! upload. The theme rides `SetTheme` (id-less) and is compared against the
//! last `SetTheme` in the log, not against a per-entity upload: a switch back
//! to an unchanged theme must re-emit it or the page keeps the old palette
//! while the data and the toggles update. `Some` → `None` has no unset
//! message, so it emits nothing and records a warning.
//!
//! **The equivalence criterion**: applying a reconciler's first emission
//! plus deltas paints bit-identically to a fresh full emission of the final
//! tree, with no compositor warnings. The delta tests enforce it per
//! mutation shape; [`Reconciler::log`] makes a fresh client's catch-up
//! exactly this replay.
//!
//! **v1 scope**: one root per `Reconciler` — one view invocation. The
//! machine's real runtime holds one per live view invocation of the same
//! type. Capture sets ride the props (`ui.section.capture`, ADR-0052) and
//! diff like any own-prop — a changed set is one upsert; the field is part
//! of the reorder signature, so a capture-only change never reorders.

use crate::emit::{
    box_parts, capture_of, caret_of, color_of, dims2, float_of, floats2, ident_of, int_of, list_of,
    one, point_of, press_of, prop, ref_id, require, size_of, string_of,
};
use crate::interp::machine::Machine;
use crate::render::scene::{
    Bitmap, BitmapEncoding, Caret, Color, DrawOp, FaceGlyph, FaceRes, Id, LineStyle, Message,
    Pattern, Point, PressedChrome, RectStyle, Section, Size, Style, TextStyle, Theme,
};
use crate::value::Value;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// the shadow: the element tree resolved to protocol shapes, entity refs
// still unresolved to protocol ids

/// A referenced shared resource's identity.
///
/// `Entity` is the ordinary case (ADR-0163): the resource came from a stored
/// entity, and that entity is what keeps the protocol id stable across
/// emissions. `Content` is the **inline style**'s case: a props-map style
/// slot has no entity to hold onto, so its content is its identity — identical
/// contents share one row (and one protocol id), and a content change is a
/// different resource (the damage-rule asymmetry the ADR states).
#[derive(Clone, Debug)]
pub(crate) enum ResKey {
    Entity(uuid::Uuid),
    Content,
}

/// A referenced shared resource: its key plus the resolved content the upload
/// carries. The key is what keeps the protocol id stable across emissions; the
/// content is what the resource refresh compares. Equality is content-only —
/// ops match by key (via [`ShadowOp::same`]), the refresh compares what would
/// be uploaded.
#[derive(Clone, Debug)]
pub(crate) struct ShadowRes {
    pub(crate) key: ResKey,
    pub(crate) content: Resource,
}

impl ShadowRes {
    /// The stored entity behind the resource, when there is one.
    pub(crate) fn entity(&self) -> Option<uuid::Uuid> {
        match self.key {
            ResKey::Entity(e) => Some(e),
            ResKey::Content => None,
        }
    }

    /// Two ops' resources are the same content when they name the same entity
    /// (an edited style entity re-uploads in place, never redrawing the ops
    /// that name it) or carry identical inline content (an inline style has no
    /// identity past its bytes, so a change redraws — ADR-0163's damage rule).
    pub(crate) fn same(&self, other: &Self) -> bool {
        match (&self.key, &other.key) {
            (ResKey::Entity(a), ResKey::Entity(b)) => a == b,
            (ResKey::Content, ResKey::Content) => self.content == other.content,
            _ => false,
        }
    }
}

impl PartialEq for ShadowRes {
    fn eq(&self, other: &Self) -> bool {
        self.content == other.content
    }
}

/// Resolved resource contents. Styles keep their nested pattern/face refs
/// as [`ShadowRes`]s (protocol ids do not exist until the walk uploads); the
/// other three are protocol-final.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Resource {
    Style(ShadowStyle),
    Pattern(Pattern),
    Bitmap(Bitmap),
    Face(FaceRes),
    Theme(Theme),
}

/// A text style resource, unresolved form of [`Style`]: the face is the
/// instance entity's shadow — summary metrics plus per-glyph entries whose
/// inks are nested bitmap resources (uploaded keyed by the character
/// entity), the protocol ids existing only after the walk uploads.
#[derive(Clone, Debug)]
pub(crate) struct TextShadow {
    pub(crate) face: FaceShadow,
    pub(crate) font_size: f64,
    pub(crate) font_style: Vec<String>,
    pub(crate) text_color: Color,
}

impl PartialEq for TextShadow {
    /// The face compares by the instance entity it references — the
    /// per-entity keying rule (as for [`FaceGlyphShadow`]): a metric edit
    /// re-uploads the face resource itself, never the styles that name it.
    fn eq(&self, other: &Self) -> bool {
        self.face.entity == other.face.entity
            && self.font_size == other.font_size
            && self.font_style == other.font_style
            && self.text_color == other.text_color
    }
}

/// One `ui.font.instance`'s shadow (ADR-0078's paint half): the summary
/// metrics plus the codepoint table, ascending by codepoint.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct FaceShadow {
    pub(crate) entity: uuid::Uuid,
    pub(crate) ascent: u16,
    pub(crate) descent: u16,
    pub(crate) line_gap: u16,
    pub(crate) blank_advance: u16,
    pub(crate) glyphs: Vec<FaceGlyphShadow>,
}

/// One glyph's shadow: the paint geometry plus the ink as a nested bitmap
/// resource (the character entity; content-keyed, so one glyph's edit
/// re-uploads one glyph).
#[derive(Clone, Debug)]
pub(crate) struct FaceGlyphShadow {
    pub(crate) codepoint: u32,
    pub(crate) advance: u16,
    pub(crate) offset: (i16, u16),
    pub(crate) bitmap: ShadowRes,
}

impl PartialEq for FaceGlyphShadow {
    /// The ink compares by the entity it references — the per-entity keying
    /// rule (an op's identity being the entity it references, extended to
    /// nested resources): a glyph's byte edit re-uploads the bitmap itself
    /// (its own tracked content changed), never the style or face that
    /// reference it — the granularity a face-wide reload would lack
    /// (ADR-0078 decision 3).
    fn eq(&self, other: &Self) -> bool {
        self.codepoint == other.codepoint
            && self.advance == other.advance
            && self.offset == other.offset
            && self.bitmap.entity() == other.bitmap.entity()
    }
}

/// A style resource, unresolved form of [`Style`] (patterns and faces are
/// entity refs here, protocol ids in the upload).
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum ShadowStyle {
    Text(TextShadow),
    Line {
        stroke_color: Option<Color>,
        stroke_width: Option<f64>,
        stroke_pattern: Option<Box<ShadowRes>>,
    },
    Rect {
        stroke_color: Option<Color>,
        stroke_width: Option<f64>,
        stroke_pattern: Option<Box<ShadowRes>>,
        fill_color: Option<Color>,
        fill_pattern: Option<Box<ShadowRes>>,
        corner_radius: Option<(f64, f64)>,
    },
}

/// One draw op with the referenced style/image still an unresolved resource.
/// Equality is `same`, not derived — an entity-backed resource compares by the
/// entity it names, an inline one by its content — see [`ShadowRes`].
#[derive(Clone, Debug)]
pub(crate) enum ShadowOp {
    Text {
        position: Point,
        style: ShadowRes,
        text: String,
    },
    Line {
        from: Point,
        to: Point,
        style: ShadowRes,
    },
    Rect {
        position: Point,
        size: Size,
        style: ShadowRes,
    },
    Image {
        position: Point,
        image: ShadowRes,
        scale: u32,
    },
}

impl ShadowOp {
    /// Content identity, resources compared by the entity they reference —
    /// an edited style entity re-uploads through the resource refresh
    /// without redrawing the sections that reference it.
    fn same(&self, prev: &Self) -> bool {
        let res = |a: &ShadowRes, b: &ShadowRes| a.same(b);
        match (self, prev) {
            (
                ShadowOp::Text {
                    position,
                    style,
                    text,
                },
                ShadowOp::Text {
                    position: p,
                    style: s,
                    text: t,
                },
            ) => position == p && res(style, s) && text == t,
            (
                ShadowOp::Line { from, to, style },
                ShadowOp::Line {
                    from: f,
                    to: t2,
                    style: s,
                },
            ) => from == f && to == t2 && res(style, s),
            (
                ShadowOp::Rect {
                    position,
                    size,
                    style,
                },
                ShadowOp::Rect {
                    position: p,
                    size: s,
                    style: st,
                },
            ) => position == p && size == s && res(style, st),
            (
                ShadowOp::Image {
                    position,
                    image,
                    scale,
                },
                ShadowOp::Image {
                    position: p,
                    image: i,
                    scale: s,
                },
            ) => position == p && scale == s && res(image, i),
            _ => false,
        }
    }
}

/// A section's pressed chrome (ADR-0139), unresolved form of
/// [`PressedChrome`]: the card and label styles are entity refs here,
/// protocol ids in the upsert — the same shape the draw ops' styles ride,
/// so the pressed styles upload at reference like every referenced
/// resource and re-upload on edit through the tracked refresh.
#[derive(Clone, Debug)]
pub(crate) struct ShadowPress {
    pub(crate) card: ShadowRes,
    pub(crate) label: ShadowRes,
}

impl PartialEq for ShadowPress {
    /// Content equality through the resources (entity-ref identity is
    /// [`ShadowRes`]'s own comparison — an edited pressed style re-uploads
    /// through the refresh without touching the section that names it).
    fn eq(&self, other: &Self) -> bool {
        self.card == other.card && self.label == other.label
    }
}

/// A `ui.section` node, resolved. `id` is the protocol id the last emission
/// assigned (0 while unassigned — resolution is anonymous, the walk
/// assigns); it is excluded from every content comparison.
#[derive(Clone, Debug)]
pub(crate) struct ShadowSection {
    pub(crate) id: Id,
    pub(crate) position: Point,
    pub(crate) size: Size,
    pub(crate) capture: Vec<String>,
    /// The text caret (ADR-0053): protocol-final content, part of the
    /// section's own props — a caret-only change is one upsert.
    pub(crate) caret: Option<Caret>,
    /// The section's tag (ADR-0126): protocol-final content like the
    /// caret — a tag-only change is one upsert. Absent = untagged.
    pub(crate) tag: Option<String>,
    /// The section's pressed chrome (ADR-0139): the unresolved card/label
    /// style pair — a press-only change is one upsert, like the tag.
    /// Absent = the section never paints pressed.
    pub(crate) press: Option<ShadowPress>,
    /// The tear-off stamp (ADR-0141): presence of the `ui.section.drag`
    /// prop — a stamp-only change is one upsert, like the tag. The wire
    /// carries the flag (the compositor's classification bit) and the
    /// resolved spawn size (ADR-0278) the ghost paints; the stamped value
    /// and view stay driver-side — the assembly records them beside the
    /// paths, machine Values never entering the wire.
    pub(crate) drag: bool,
    /// The resolved tear-off spawn size (ADR-0278): the stamp's override,
    /// the view's declared `ui.view.tear.size`, or the section bounds.
    pub(crate) drag_size: Option<Size>,
    /// The slide gesture's domain (ADR-0176): presence of the
    /// `ui.section.slider` prop, decoded to its two bounds — protocol-final
    /// content like the tag (a domain-only change is one upsert). Absent =
    /// the section is not a slider.
    pub(crate) slider: Option<(i64, i64)>,
    /// The inner-scroll state (ADR-0279): presence of the
    /// `ui.section.scrolling` prop, carrying the morph's `ui.morph.scroll`
    /// offset and the assembly-derived content extent. Absent = not armed.
    pub(crate) scroll: Option<crate::render::scene::Scroll>,
    /// The draggable scroll thumb marker (ADR-0317): presence of
    /// `ui.section.scroll.thumb`. Absent = not a thumb.
    pub(crate) scroll_thumb: Option<crate::render::scene::ScrollThumb>,
    /// The playhead's mapping (ADR-0183/0185): presence of the
    /// `ui.section.playhead` prop, decoded to its origin frame and length —
    /// protocol-final content like the tag (a mapping-only change is one
    /// upsert). The phase is browser-local and never rides this.
    pub(crate) playhead: Option<crate::render::scene::Playhead>,
    /// The step phase's declaration (ADR-0225): presence of the
    /// `ui.section.step` prop, decoded to its nonce, step count, and
    /// per-step duration — protocol-final content like the tag (a
    /// declaration-only change is one upsert). The active step is
    /// browser-local and never rides this.
    pub(crate) step: Option<crate::render::scene::Step>,
    /// The palette cycle phase's declaration (ADR-0234): presence of the
    /// `ui.section.cycle` prop, decoded to its period, origin, and run —
    /// protocol-final content; the phase itself is browser-local.
    pub(crate) cycle: Option<crate::render::scene::Cycle>,
    /// Root-only (`ui.section.theme`): resolved slots; refreshed like any
    /// resource, riding `SetTheme`.
    pub(crate) theme: Option<ShadowRes>,
    pub(crate) children: Vec<ShadowNode>,
}

#[derive(Clone, Debug)]
pub(crate) enum ShadowNode {
    Section(ShadowSection),
    Op(ShadowOp),
}

impl ShadowSection {
    fn sections(&self) -> Vec<&ShadowSection> {
        self.children
            .iter()
            .filter_map(|c| match c {
                ShadowNode::Section(s) => Some(s),
                _ => None,
            })
            .collect()
    }
}

/// A node's identity anchor for reorder detection: the props that name the
/// section itself (children and draws are diffed, not matched, on top of
/// this).
fn sig(s: &ShadowSection) -> (Point, Size, Vec<String>, Option<Caret>) {
    (s.position, s.size, s.capture.clone(), s.caret)
}

/// Is the new section-children list a pure permutation of the previous
/// one (same multiset of self-props, different sequence)? Only then does
/// the parent match children by props and emit `ReorderChildren`; any
/// add/remove/edit falls back to pairwise index matching.
fn is_reorder(prev_secs: &[&ShadowSection], new_secs: &[&ShadowSection]) -> bool {
    if prev_secs.is_empty() || prev_secs.len() != new_secs.len() {
        return false;
    }
    let prev_sigs: Vec<_> = prev_secs.iter().map(|s| sig(s)).collect();
    let new_sigs: Vec<_> = new_secs.iter().map(|s| sig(s)).collect();
    if prev_sigs == new_sigs {
        return false; // same order — nothing moved
    }
    let mut unused = prev_sigs;
    new_sigs
        .into_iter()
        .all(|n| match unused.iter().position(|p| *p == n) {
            Some(k) => {
                unused.remove(k);
                true
            }
            None => false,
        })
}

/// Whether a section's children interleave primitives and child sections —
/// at least one primitive appears after a child section (ADR-0310). A
/// well-ordered list keeps the legacy primitives-only `Draw`; only a mixed
/// list emits the ordered `Child`-slot form.
fn is_mixed_children(children: &[ShadowNode]) -> bool {
    let mut saw_section = false;
    for child in children {
        match child {
            ShadowNode::Section(_) => saw_section = true,
            ShadowNode::Op(_) if saw_section => return true,
            ShadowNode::Op(_) => {}
        }
    }
    false
}

/// One entry of the emitted paint pattern comparison (ADR-0310): a primitive
/// op compared by content, or a child slot. Legacy sections compare only
/// their primitive ops (children are implicit after them); mixed sections
/// compare the full ordered op + child-slot pattern.
#[derive(Clone, Copy)]
enum PaintEntry<'a> {
    Op(&'a ShadowOp),
    Child(usize),
}

fn paint_pattern(children: &[ShadowNode], mixed: bool) -> Vec<PaintEntry<'_>> {
    let mut out = Vec::new();
    let mut slot = 0usize;
    for child in children {
        match child {
            ShadowNode::Op(op) => out.push(PaintEntry::Op(op)),
            ShadowNode::Section(_) => {
                if mixed {
                    out.push(PaintEntry::Child(slot));
                }
                slot += 1;
            }
        }
    }
    out
}

/// Whether the emitted `Draw` list must be replaced: legacy/mixed mode
/// switch, primitive content/count change, or (in mixed mode) a child-slot
/// pattern change. A section-only permutation in mixed mode leaves the slot
/// pattern identical, so it stays a `ReorderChildren` alone (ADR-0311).
fn paint_pattern_changed(prev: &ShadowSection, new: &ShadowSection) -> bool {
    let prev_mixed = is_mixed_children(&prev.children);
    let new_mixed = is_mixed_children(&new.children);
    if prev_mixed != new_mixed {
        return true;
    }
    let a = paint_pattern(&prev.children, prev_mixed);
    let b = paint_pattern(&new.children, new_mixed);
    if a.len() != b.len() {
        return true;
    }
    a.iter().zip(b.iter()).any(|(x, y)| match (x, y) {
        (PaintEntry::Op(p), PaintEntry::Op(n)) => !n.same(p),
        (PaintEntry::Child(i), PaintEntry::Child(j)) => i != j,
        _ => true,
    })
}

// ---------------------------------------------------------------------------
// resolution: element value → shadow (the decode half of the old emitter;
// every decode error lands here, before any emission state changes)

/// The three style families, in the order the membership check reads them.
const STYLE_FAMILIES: [&str; 3] = ["ui.text.style", "ui.line.style", "ui.rect.style"];

/// Where a style's attributes are read from (ADR-0163): a stored style
/// entity's datoms, or an inline props map on a primitive's style slot.
#[derive(Clone, Copy)]
enum StyleAttrs<'a> {
    Entity(uuid::Uuid),
    Inline(&'a im::OrdMap<Value, Option<Value>>),
}

/// The per-emission resolve context (ADR-0094): the machine read through —
/// immutable for the whole walk, so resolution is a pure function of it —
/// plus the within-emission memo. Every op's style resolution re-decodes
/// the style entity and the face shadow behind it; on a gallery board that
/// repeated ~190 distinct resources ~12.4k times per emission (~180 ms
/// native). One emission resolves each distinct style/pattern/bitmap/theme
/// entity — and each face shadow — exactly once; the memo dies with the
/// walk, so there is no invalidation question and the walk's resource
/// refresh semantics are untouched (every referenced entity is still
/// compared against the last upload, now via shared clones).
struct Resolver<'m> {
    m: &'m Machine,
    res: HashMap<uuid::Uuid, ShadowRes>,
    faces: HashMap<uuid::Uuid, FaceShadow>,
    /// The assembly's per-path scrolling metadata (ADR-0279): armed section
    /// shadow paths (section-index paths from the root) to wire scroll state.
    /// Empty for direct tree emissions (tests, isolated renders).
    scroll: &'m HashMap<Vec<usize>, crate::render::scene::Scroll>,
}

/// A props map entry by property-attr name, erroring with the emitter's
/// message when the map carries a key that is not a property ref.
fn props_key(
    props: &im::OrdMap<Value, Option<Value>>,
    m: &Machine,
    name: &str,
) -> Result<Value, String> {
    prop(m, props, name)?.ok_or_else(|| format!("missing required prop {name}()"))
}

fn is_section(m: &Machine, v: &Value) -> Result<bool, String> {
    let (head, _) = box_parts(v)?;
    Ok(ident_of(m, "ui.section")? == head)
}

impl<'m> Resolver<'m> {
    fn new(m: &'m Machine, scroll: &'m HashMap<Vec<usize>, crate::render::scene::Scroll>) -> Self {
        Self {
            m,
            res: HashMap::new(),
            faces: HashMap::new(),
            scroll,
        }
    }

    fn tree(&mut self, tree: &Value) -> Result<ShadowSection, String> {
        let m = self.m;
        let (head, items) = box_parts(tree)?;
        if ident_of(m, "ui.section")? != head {
            return Err("the scene root must be a ui.section".into());
        }
        if items.is_empty() {
            return Err("the scene root carries no props".into());
        }
        let mut root = self.section(tree, true, &[])?;
        // the root names the theme, up front
        {
            let props = items[0]
                .resolve_map()
                .map_err(|_| "the scene root's props must be a map".to_string())?;
            root.theme = match prop(m, &props, "ui.section.theme")? {
                Some(t) => Some(self.theme(ref_id(&t, "ui.section.theme")?)?),
                None => None,
            };
        }
        Ok(root)
    }

    fn section(
        &mut self,
        tree: &Value,
        is_root: bool,
        path: &[usize],
    ) -> Result<ShadowSection, String> {
        let m = self.m;
        let (head, items) = box_parts(tree)?;
        if ident_of(m, "ui.section")? != head {
            return Err("the scene root must be a ui.section".into());
        }
        if items.len() != 2 {
            return Err("ui.section takes (props, children)".into());
        }
        let props = items[0].resolve_map().map_err(|_| {
            if is_root {
                "the scene root's props must be a map".to_string()
            } else {
                "ui.section props must be a map".to_string()
            }
        })?;
        let position = point_of(
            m,
            &props_key(&props, m, "ui.section.position")?,
            "ui.section.position",
        )?;
        let size = size_of(
            m,
            &props_key(&props, m, "ui.section.size")?,
            "ui.section.size",
        )?;
        if !is_root && prop(m, &props, "ui.section.theme")?.is_some() {
            return Err("ui.section.theme is only honored on the scene root".into());
        }
        // ADR-0052: the capture set rides the props as ui.section.capture —
        // decoded to kind-ident names, the routing predicate the compositor
        // scans. Absent = captures nothing (event-transparent), the default.
        let capture = match prop(m, &props, "ui.section.capture")? {
            Some(v) => capture_of(m, &v, "ui.section.capture")?,
            None => Vec::new(),
        };
        // ADR-0053: the text caret rides the props as ui.section.caret — the
        // compositor paints it iff the section holds keyboard focus. Absent =
        // no caret, the default.
        let caret = match prop(m, &props, "ui.section.caret")? {
            Some(v) => Some(caret_of(m, &v, "ui.section.caret")?),
            None => None,
        };
        // ADR-0126: the section's identity rides the props as ui.section.tag —
        // an opaque string the compositor carries verbatim and the click
        // commit reports. Absent = untagged, the default.
        let tag = match prop(m, &props, "ui.section.tag")? {
            Some(v) => Some(string_of(&v, "ui.section.tag")?),
            None => None,
        };
        // ADR-0139: the section's pressed chrome rides the props as
        // ui.section.press — a ui.press(card, label) naming the style
        // entities the compositor paints the section's rect and text ops
        // through while the live grab's pressed subject. Absent = the
        // section never paints pressed, the default.
        let press = match prop(m, &props, "ui.section.press")? {
            Some(v) => {
                let (card, label) = press_of(m, &v, "ui.section.press")?;
                Some(ShadowPress {
                    card: self.style(card)?,
                    label: self.style(label)?,
                })
            }
            None => None,
        };
        // ADR-0141/0278: the tear-off stamp rides the props as
        // ui.section.drag — a ui.drag(value, view[, size]) bundle,
        // validated here like the press. The wire carries the presence
        // flag and the resolved spawn size; the value and view stay the
        // driver's (its own assembly records). Absent = unstamped.
        let (drag, drag_size) = match prop(m, &props, "ui.section.drag")? {
            Some(v) => {
                let (_value, view, explicit) = crate::emit::drag_of(m, &v, "ui.section.drag")?;
                let resolved =
                    crate::emit::tear_size_of(m, &view, explicit, size, "ui.section.drag")?;
                (true, Some(resolved))
            }
            None => (false, None),
        };
        // ADR-0176: the slide gesture's domain rides the props as
        // ui.section.slider — the component's range() value, decoded to its
        // two bounds. The wire carries the bounds (the compositor's mapping
        // needs them); absent = not a slider, the default.
        let slider = match prop(m, &props, "ui.section.slider")? {
            Some(v) => Some(crate::emit::slider_of(m, &v, "ui.section.slider")?),
            None => None,
        };
        // ADR-0279/0320/0321: presence of `ui.section.scrolling` marks an
        // armed section; the assembly's side table carries the morph offset
        // and derived extent, while the prop names its region key and the
        // optional `ui.section.scroll.snap` supplies the line height.
        let scrolling = match prop(m, &props, "ui.section.scrolling")? {
            Some(v) => Some(crate::emit::scroll_key_of(m, &v, "ui.section.scrolling")?),
            None => None,
        };
        let scroll = match (&scrolling, self.scroll.get(path)) {
            (Some(region), Some(sc)) => {
                let mut out = sc.clone();
                out.region = region.clone();
                out.snap = match prop(m, &props, "ui.section.scroll.snap")? {
                    Some(v) => Some(crate::emit::float_of(&v, "ui.section.scroll.snap")?),
                    None => None,
                };
                Some(out)
            }
            _ => None,
        };
        let scroll_thumb = match prop(m, &props, "ui.section.scroll.thumb")? {
            Some(v) => Some(crate::emit::scroll_thumb_of(
                m,
                &v,
                "ui.section.scroll.thumb",
            )?),
            None => None,
        };
        // ADR-0183/0185: the playhead's mapping rides the props as
        // ui.section.playhead — a ui.playhead(origin, frames) value. Absent =
        // no playhead, the default; the phase is browser-local paint state.
        let playhead = match prop(m, &props, "ui.section.playhead")? {
            Some(v) => Some(crate::emit::playhead_of(m, &v, "ui.section.playhead")?),
            None => None,
        };
        // ADR-0225: the step phase's declaration rides the props as
        // ui.section.step — a ui.step(nonce, steps, duration_ms) value.
        // Absent = no step phase, the default; the active step is
        // browser-local paint state and its frames are the child sections.
        let step = match prop(m, &props, "ui.section.step")? {
            Some(v) => Some(crate::emit::step_of(m, &v, "ui.section.step")?),
            None => None,
        };
        // ADR-0234: the palette cycle's declaration rides the props as
        // ui.section.cycle — a ui.cycle(period_ms, origin, run) value.
        let cycle = match prop(m, &props, "ui.section.cycle")? {
            Some(v) => Some(crate::emit::cycle_of(m, &v, "ui.section.cycle")?),
            None => None,
        };
        let children = list_of(&items[1], "ui.section children")?;
        let mut out = ShadowSection {
            id: 0,
            position,
            size,
            capture,
            caret,
            tag,
            press,
            drag,
            drag_size,
            slider,
            scroll,
            scroll_thumb,
            playhead,
            step,
            cycle,
            theme: None,
            children: Vec::with_capacity(children.len()),
        };
        let mut sec_i = 0usize;
        for c in &children {
            if is_section(m, c)? {
                let mut child_path = path.to_vec();
                child_path.push(sec_i);
                sec_i += 1;
                out.children
                    .push(ShadowNode::Section(self.section(c, false, &child_path)?));
            } else {
                out.children.push(ShadowNode::Op(self.op(c)?));
            }
        }
        Ok(out)
    }

    fn op(&mut self, v: &Value) -> Result<ShadowOp, String> {
        let m = self.m;
        let (head, items) = box_parts(v)?;
        let is = |name: &str| ident_of(m, name) == Ok(head);
        let props = |items: &[Value]| -> Result<im::OrdMap<Value, Option<Value>>, String> {
            items[0]
                .resolve_map()
                .map_err(|_| "the props slot must be a map".into())
        };
        if is("ui.text") {
            if items.len() != 2 {
                return Err("ui.text takes (props, string)".into());
            }
            let props = props(&items)?;
            let position = point_of(
                m,
                &props_key(&props, m, "ui.text.position")?,
                "ui.text.position",
            )?;
            let style =
                self.style_slot(&props_key(&props, m, "ui.text.style")?, "ui.text.style")?;
            let text = string_of(&items[1], "ui.text string")?;
            Ok(ShadowOp::Text {
                position,
                style,
                text,
            })
        } else if is("ui.line") {
            if items.len() != 3 {
                return Err("ui.line takes (props, from, to)".into());
            }
            let props = props(&items)?;
            let from = point_of(m, &items[1], "ui.line from")?;
            let to = point_of(m, &items[2], "ui.line to")?;
            let style =
                self.style_slot(&props_key(&props, m, "ui.line.style")?, "ui.line.style")?;
            Ok(ShadowOp::Line { from, to, style })
        } else if is("ui.rect") {
            if items.len() != 1 {
                return Err("ui.rect takes (props)".into());
            }
            let props = props(&items)?;
            let position = point_of(
                m,
                &props_key(&props, m, "ui.rect.position")?,
                "ui.rect.position",
            )?;
            let size = size_of(m, &props_key(&props, m, "ui.rect.size")?, "ui.rect.size")?;
            let style =
                self.style_slot(&props_key(&props, m, "ui.rect.style")?, "ui.rect.style")?;
            Ok(ShadowOp::Rect {
                position,
                size,
                style,
            })
        } else if is("ui.image") {
            if items.len() != 1 {
                return Err("ui.image takes (props)".into());
            }
            let props = props(&items)?;
            let position = point_of(
                m,
                &props_key(&props, m, "ui.image.position")?,
                "ui.image.position",
            )?;
            let image = self.bitmap(ref_id(
                &props_key(&props, m, "ui.image.image")?,
                "ui.image.image",
            )?)?;
            // The zoom is optional: absent = 1 (ADR-0075 decision 6).
            let scale = match prop(m, &props, "ui.image.scale")? {
                Some(v) => {
                    let s = int_of(&v, "ui.image.scale")?;
                    if s < 1 {
                        return Err(format!("ui.image.scale must be ≥ 1, got {s}"));
                    }
                    s as u32
                }
                None => 1,
            };
            Ok(ShadowOp::Image {
                position,
                image,
                scale,
            })
        } else {
            Err(format!(
                "children must be ui.section or ui.primitive members; unknown element head {head}"
            ))
        }
    }

    fn pattern(&mut self, entity: uuid::Uuid) -> Result<ShadowRes, String> {
        if let Some(hit) = self.res.get(&entity) {
            return Ok(hit.clone());
        }
        let r = self.pattern_uncached(entity)?;
        self.res.insert(entity, r.clone());
        Ok(r)
    }

    fn pattern_uncached(&self, entity: uuid::Uuid) -> Result<ShadowRes, String> {
        let m = self.m;
        let [w, h] = dims2(
            m,
            &require(m, entity, "pattern.size", "pattern")?,
            "pattern size",
        )?;
        if w != h || w <= 0 {
            return Err(format!(
                "pattern grid must be square and positive, got {w}×{h}"
            ));
        }
        let data = require(m, entity, "pattern.data", "pattern")?
            .resolve_bytes()
            .map_err(|_| "pattern data must be bytes")?
            .to_vec();
        Ok(ShadowRes {
            key: ResKey::Entity(entity),
            content: Resource::Pattern(Pattern {
                size: w as u32,
                data,
            }),
        })
    }

    /// One `ui.font.instance`'s shadow (ADR-0078's paint half): the summary
    /// metrics and codepoint table from the face table (the same derived state
    /// layout reads — the coherence point), each glyph's ink resolved as a
    /// bitmap resource keyed by its character entity. Glyph order is ascending
    /// codepoint; the space never appears (the blank rule). Memoized per
    /// emission (ADR-0094): every text style naming the instance shares one
    /// build.
    fn face(&mut self, instance: uuid::Uuid) -> Result<FaceShadow, String> {
        if let Some(hit) = self.faces.get(&instance) {
            return Ok(hit.clone());
        }
        let f = self.face_uncached(instance)?;
        self.faces.insert(instance, f.clone());
        Ok(f)
    }

    fn face_uncached(&mut self, instance: uuid::Uuid) -> Result<FaceShadow, String> {
        let m = self.m;
        if crate::perf::phases_enabled() {
            crate::perf::resolves::FACE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let table = crate::faces::face_table(m, instance)?;
        // codepoint → character entity, first entity per codepoint (the same
        // or_insert discipline the table's build rides) — the engine-side
        // character table (ADR-0095), one projection shared with font.glyph
        let by_cp = crate::faces::character_table(m, instance)?;
        let mut glyphs = Vec::with_capacity(table.glyphs.len());
        for (c, g) in &table.glyphs {
            let Some(entity) = by_cp.get(&(*c as u32)) else {
                continue; // unreachable for a coherent table; skip, not err
            };
            glyphs.push(FaceGlyphShadow {
                codepoint: *c as u32,
                advance: g.advance,
                offset: (g.x, g.y),
                bitmap: self.bitmap(*entity)?,
            });
        }
        Ok(FaceShadow {
            entity: instance,
            ascent: table.ascent,
            descent: table.descent,
            line_gap: table.line_gap,
            blank_advance: table.blank_advance,
            glyphs,
        })
    }

    /// Memoized per emission (ADR-0094): glyph swatches, image ops, and every
    /// face build share one decode per bitmap entity.
    fn bitmap(&mut self, entity: uuid::Uuid) -> Result<ShadowRes, String> {
        if let Some(hit) = self.res.get(&entity) {
            return Ok(hit.clone());
        }
        let r = self.bitmap_uncached(entity)?;
        self.res.insert(entity, r.clone());
        Ok(r)
    }

    fn bitmap_uncached(&self, entity: uuid::Uuid) -> Result<ShadowRes, String> {
        let m = self.m;
        if crate::perf::phases_enabled() {
            crate::perf::resolves::BITMAP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let [width, height] = dims2(
            m,
            &require(m, entity, "bitmap.size", "bitmap size")?,
            "bitmap size",
        )?;
        let width = width as u32;
        let height = height as u32;
        let (head, items) = box_parts(&require(m, entity, "bitmap.encoding", "bitmap encoding")?)?;
        if !items.is_empty() {
            return Err("bitmap encoding: expected a 0-item bitmap.encoding case box".into());
        }
        let encoding = match m.idents.name(&head) {
            Some("bitmap.encoding.mono1") => BitmapEncoding::Mono1,
            Some("bitmap.encoding.theme2") => BitmapEncoding::Theme2,
            Some("bitmap.encoding.rgba8") => BitmapEncoding::Rgba8,
            _ => {
                return Err(
                    "bitmap encoding: the case is not a debuting bitmap.encoding member".into(),
                );
            }
        };
        let data = require(m, entity, "bitmap.data", "bitmap")?
            .resolve_bytes()
            .map_err(|_| "bitmap data must be bytes")?
            .to_vec();
        let need = match encoding {
            BitmapEncoding::Mono1 => (width as usize).div_ceil(8) * height as usize,
            BitmapEncoding::Theme2 => (width as usize * 2).div_ceil(8) * height as usize,
            BitmapEncoding::Rgba8 => width as usize * height as usize * 4,
        };
        if data.len() != need {
            return Err(format!(
                "bitmap data is {} bytes, expected {need} ({width}×{height}, {encoding:?})",
                data.len()
            ));
        }
        Ok(ShadowRes {
            key: ResKey::Entity(entity),
            content: Resource::Bitmap(Bitmap {
                width,
                height,
                encoding,
                data,
            }),
        })
    }

    /// The attribute source of a style (ADR-0163's refactor): the entity's
    /// datoms, or an inline props map carried on a primitive's style slot.
    /// Both feed the one style constructor below, so the inline spelling can
    /// never drift from the stored spelling.
    fn attr_source(&self, src: &StyleAttrs<'_>, attr: &str) -> Result<Option<Value>, String> {
        let m = self.m;
        match src {
            StyleAttrs::Entity(entity) => one(m, *entity, ident_of(m, attr)?, attr),
            StyleAttrs::Inline(props) => prop(m, props, attr),
        }
    }

    fn opt_color(&self, src: &StyleAttrs<'_>, attr: &str) -> Result<Option<Color>, String> {
        let m = self.m;
        match self.attr_source(src, attr)? {
            Some(v) => Ok(Some(color_of(m, &v)?)),
            None => Ok(None),
        }
    }

    fn opt_width(&self, src: &StyleAttrs<'_>, attr: &str) -> Result<Option<f64>, String> {
        match self.attr_source(src, attr)? {
            Some(v) => Ok(Some(float_of(&v, attr)?)),
            None => Ok(None),
        }
    }

    fn opt_pattern(
        &mut self,
        src: &StyleAttrs<'_>,
        attr: &str,
    ) -> Result<Option<Box<ShadowRes>>, String> {
        match self.attr_source(src, attr)? {
            Some(v) => Ok(Some(Box::new(self.pattern(ref_id(&v, attr)?)?))),
            None => Ok(None),
        }
    }

    /// Memoized per emission (ADR-0094): the board's ops name a handful of
    /// style entities hundreds of times.
    fn style(&mut self, entity: uuid::Uuid) -> Result<ShadowRes, String> {
        if let Some(hit) = self.res.get(&entity) {
            return Ok(hit.clone());
        }
        let r = self.style_uncached(entity)?;
        self.res.insert(entity, r.clone());
        Ok(r)
    }

    fn style_uncached(&mut self, entity: uuid::Uuid) -> Result<ShadowRes, String> {
        let m = self.m;
        if crate::perf::phases_enabled() {
            crate::perf::resolves::STYLE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let schema_kind = |wanted: &[&str]| -> Result<Option<String>, String> {
            for d in m
                .checkout
                .datoms(Some(entity), Some(crate::idents::DB_SCHEMA), None)
            {
                let (head, _) = box_parts(&d.value)?;
                for w in wanted {
                    if ident_of(m, w)? == head {
                        return Ok(Some((*w).to_string()));
                    }
                }
            }
            Ok(None)
        };
        let kind = schema_kind(&STYLE_FAMILIES)?
            .ok_or_else(|| format!("style entity {entity} declares no ui.*.style schema"))?;
        let content = Resource::Style(self.style_of(&kind, &StyleAttrs::Entity(entity))?);
        Ok(ShadowRes {
            key: ResKey::Entity(entity),
            content,
        })
    }

    /// An **inline style** (ADR-0163): a props map in a primitive's style slot
    /// carrying the family's `ui.style.*` attrs, resolved through the same
    /// constructor the stored form uses. No schema guards the keys here, so the
    /// attribute set is validated against the family's declared `db.schema.attr`
    /// list up front — `prop` deliberately ignores keys it does not recognize,
    /// so a typo would otherwise vanish silently. The failure is a rejected
    /// emission (resolution runs before any emission state, so the previous
    /// scene stands), like every other decode error in a view's tree — not a
    /// per-morph render containment; ADR-0163 decision 5 states why.
    fn inline_style(
        &mut self,
        family: &str,
        props: &im::OrdMap<Value, Option<Value>>,
    ) -> Result<ShadowRes, String> {
        let m = self.m;
        let schema = ident_of(m, family)?;
        let mut legal: Vec<(uuid::Uuid, String)> = Vec::new();
        for d in m
            .checkout
            .datoms(Some(schema), Some(ident_of(m, "db.schema.attr")?), None)
        {
            let attr = ref_id(&d.value, family)?;
            legal.push((attr, m.idents.name(&attr).unwrap_or("?").to_string()));
        }
        for (k, v) in props.iter() {
            let (head, items) = box_parts(k)?;
            if !items.is_empty() {
                return Err(format!(
                    "{family}: inline style keys must be style attr refs — write {}() => value",
                    family
                ));
            }
            if !legal.iter().any(|(attr, _)| *attr == head) {
                let mut names: Vec<&str> = legal.iter().map(|(_, n)| n.as_str()).collect();
                names.sort_unstable();
                let written = m
                    .idents
                    .name(&head)
                    .unwrap_or("an attr with no db.ident record")
                    .to_string();
                return Err(format!(
                    "{family}: inline style carries an unknown attr {written}; legal keys are {}",
                    names.join(", ")
                ));
            }
            if v.is_none() {
                let name = m.idents.name(&head).unwrap_or("?").to_string();
                return Err(format!(
                    "{family}: inline style key {name} carries no value — write {name}() => value"
                ));
            }
        }
        let content = Resource::Style(self.style_of(family, &StyleAttrs::Inline(props))?);
        Ok(ShadowRes {
            key: ResKey::Content,
            content,
        })
    }

    /// The one style constructor (ADR-0163): every attribute read goes through
    /// the source, so an entity style and its inline twin decode through
    /// identical code with identical defaults.
    fn style_of(&mut self, kind: &str, src: &StyleAttrs<'_>) -> Result<ShadowStyle, String> {
        let m = self.m;
        Ok(match kind {
            "ui.text.style" => ShadowStyle::Text(TextShadow {
                // the face resolves through the face table (ADR-0078): the attr
                // names an ui.font.instance entity, and the resource half
                // uploads from the same table layout reads — omitted, the app
                // face's instance (decision 4)
                face: {
                    let instance = match self.attr_source(src, "ui.style.font_face")? {
                        Some(v) => ref_id(&v, "ui.style.font_face")?,
                        None => crate::faces::app_instance(m)?,
                    };
                    self.face(instance)?
                },
                font_size: self.opt_width(src, "ui.style.font_size")?.unwrap_or(16.0),
                // the flags' representation is open (DESIGN.md #23); the bitmap
                // faces ignore them anyway
                font_style: Vec::new(),
                text_color: self
                    .opt_color(src, "ui.style.text_color")?
                    .unwrap_or(Color::Foreground),
            }),
            "ui.line.style" => ShadowStyle::Line {
                stroke_color: self.opt_color(src, "ui.style.stroke_color")?,
                stroke_width: self.opt_width(src, "ui.style.stroke_width")?,
                stroke_pattern: self.opt_pattern(src, "ui.style.stroke_pattern")?,
            },
            _ => ShadowStyle::Rect {
                stroke_color: self.opt_color(src, "ui.style.stroke_color")?,
                stroke_width: self.opt_width(src, "ui.style.stroke_width")?,
                stroke_pattern: self.opt_pattern(src, "ui.style.stroke_pattern")?,
                fill_color: self.opt_color(src, "ui.style.fill_color")?,
                fill_pattern: self.opt_pattern(src, "ui.style.fill_pattern")?,
                corner_radius: match self.attr_source(src, "ui.style.corner_radius")? {
                    Some(v) => {
                        let [rx, ry] = floats2(&v, "corner radius")?;
                        Some((rx, ry))
                    }
                    None => None,
                },
            },
        })
    }

    /// A primitive's style slot (ADR-0163): either a ref to a stored style
    /// entity (unchanged) or a props map literal carrying that family's
    /// `ui.style.*` attrs — the style slot's own attr name is the family
    /// (attr and schema are one punning ident). No sugar: a bare color is not
    /// a fill-only style.
    fn style_slot(&mut self, v: &Value, what: &str) -> Result<ShadowRes, String> {
        match v.resolve_map() {
            Ok(map) => self.inline_style(what, &map),
            Err(_) => self.style(ref_id(v, what)?),
        }
    }

    /// Memoized per emission (ADR-0094): the root theme, once.
    fn theme(&mut self, entity: uuid::Uuid) -> Result<ShadowRes, String> {
        if let Some(hit) = self.res.get(&entity) {
            return Ok(hit.clone());
        }
        let r = self.theme_uncached(entity)?;
        self.res.insert(entity, r.clone());
        Ok(r)
    }

    fn theme_uncached(&self, entity: uuid::Uuid) -> Result<ShadowRes, String> {
        let m = self.m;
        let slot = |name: &str| -> Result<crate::render::scene::Rgba, String> {
            let v = require(m, entity, name, "theme")?;
            match color_of(m, &v)? {
                Color::Rgba(c) => Ok(c),
                _ => Err(format!(
                    "{name}: theme slots must be color.rgba values (ADR-0002: no slot→slot nesting)"
                )),
            }
        };
        Ok(ShadowRes {
            key: ResKey::Entity(entity),
            content: Resource::Theme(Theme {
                background: slot("color.background")?,
                tint: slot("color.tint")?,
                tone: slot("color.tone")?,
                foreground: slot("color.foreground")?,
            }),
        })
    }
}

// ---------------------------------------------------------------------------
// the walk: shadow → delta messages (infallible — resolution already decoded
// everything; the walk only tracks, uploads, and emits)

/// What the reconciler last uploaded for an entity. Theme resources carry
/// no protocol id (SetTheme is id-less).
struct Tracked {
    id: Option<Id>,
    content: Resource,
}

struct Walk<'a> {
    resources: &'a mut HashMap<uuid::Uuid, Tracked>,
    /// The theme the log last carried (the compositor's current palette).
    theme: &'a mut Option<crate::render::scene::Theme>,
    /// The content-keyed rows (ADR-0163): the row's content is its key, so the
    /// scan is exact value equality, no hashing.
    inline: &'a mut Vec<Tracked>,
    /// Which inline rows this emission touched — the sweep's keep list.
    seen: &'a mut Vec<usize>,
    next_id: &'a mut Id,
    msgs: &'a mut Vec<Message>,
    warnings: &'a mut Vec<String>,
}

impl<'a> Walk<'a> {
    fn fresh_id(&mut self) -> Id {
        let id = *self.next_id;
        *self.next_id += 1;
        id
    }

    fn warn(&mut self, msg: String) {
        self.warnings.push(msg);
    }

    /// Refreshes one referenced resource: unchanged content reuses the
    /// protocol id; changed or first-seen content re-uploads (the same id
    /// for a known entity — upload-over-id replaces). Returns the id, None
    /// for the theme.
    ///
    /// The protocol form's computation IS the nested refresh — it runs
    /// before the equality short-circuit so a style's patterns and face
    /// glyph bitmaps refresh every emission even when the style itself is
    /// unchanged (each nested resource's own content compare decides whether
    /// its bytes moved; ADR-0078's per-glyph granularity rides this).
    fn refresh(&mut self, res: &ShadowRes) -> Option<Id> {
        // The theme is the one resource whose truth is the last message,
        // not the last upload for an entity: `SetTheme` is id-less and
        // global. Per-entity tracking would suppress a switch back to a
        // theme this entity already carried while the compositor is
        // wearing a different one — the click changes the datom and the
        // toggle, but the page keeps the old palette until a fresh render.
        if let Resource::Theme(t) = &res.content {
            if *self.theme != Some(*t) {
                *self.theme = Some(*t);
                self.upload(res, None, None);
            }
            return None;
        }
        let protocol = match &res.content {
            Resource::Style(s) => Some(self.protocol_style(s)),
            _ => None,
        };
        let id = match &res.key {
            ResKey::Entity(entity) => {
                if let Some(t) = self.resources.get(entity) {
                    if t.content == res.content {
                        return t.id;
                    }
                }
                let prior = self.resources.get(entity).and_then(|t| t.id);
                let id = match &res.content {
                    Resource::Theme(_) => None,
                    _ => Some(prior.unwrap_or_else(|| self.fresh_id())),
                };
                self.resources.insert(
                    *entity,
                    Tracked {
                        id,
                        content: res.content.clone(),
                    },
                );
                id
            }
            // Inline styles are content-keyed (ADR-0163): equal content is the
            // same resource and reuses its row — and its id — while different
            // content is a different resource with a fresh id, so the ops that
            // name it re-emit rather than the style re-uploading in place.
            ResKey::Content => {
                if let Some(i) = self.inline.iter().position(|t| t.content == res.content) {
                    if !self.seen.contains(&i) {
                        self.seen.push(i);
                    }
                    return self.inline[i].id;
                }
                let id = self.fresh_id();
                self.inline.push(Tracked {
                    id: Some(id),
                    content: res.content.clone(),
                });
                self.seen.push(self.inline.len() - 1);
                Some(id)
            }
        };
        self.upload(res, id, protocol);
        id
    }

    /// Appends the upload message for a resource whose row is already tracked.
    fn upload(&mut self, res: &ShadowRes, id: Option<Id>, protocol: Option<Style>) {
        match &res.content {
            Resource::Style(_) => {
                self.msgs.push(Message::UploadStyle(
                    id.expect("styles carry ids"),
                    protocol.expect("the style computed its protocol form"),
                ));
            }
            Resource::Pattern(p) => self.msgs.push(Message::UploadPattern(
                id.expect("patterns carry ids"),
                p.clone(),
            )),
            Resource::Bitmap(b) => self.msgs.push(Message::UploadBitmap(
                id.expect("bitmaps carry ids"),
                b.clone(),
            )),
            Resource::Face(f) => self
                .msgs
                .push(Message::UploadFace(id.expect("faces carry ids"), f.clone())),
            Resource::Theme(t) => self.msgs.push(Message::SetTheme(*t)),
        }
    }

    /// Drops the content-keyed rows the emission no longer carries (ADR-0163's
    /// bounded-growth rule). Entity rows are never swept: they are bounded by
    /// the database, and their stability across scenes is the feature — a style
    /// reused after a scene change re-uploads in place rather than churning a
    /// fresh id.
    fn sweep(&mut self) {
        self.seen.sort_unstable();
        self.seen.dedup();
        let mut rows = std::mem::take(self.inline);
        let mut kept = Vec::with_capacity(self.seen.len());
        let mut next = 0;
        for (i, row) in rows.drain(..).enumerate() {
            if next < self.seen.len() && self.seen[next] == i {
                kept.push(row);
                next += 1;
            }
        }
        *self.inline = kept;
        self.seen.clear();
    }

    /// The protocol form of a shadow style, uploading nested resources
    /// first (the static emitter's order: a style's pattern uploads before
    /// the style itself; a rect's fill pattern before its stroke pattern;
    /// a face's glyph bitmaps before the face).
    fn protocol_style(&mut self, s: &ShadowStyle) -> Style {
        match s {
            ShadowStyle::Text(ts) => Style::Text(TextStyle {
                font_face: self.id_of_face(&ts.face),
                font_size: ts.font_size,
                font_style: ts.font_style.clone(),
                text_color: ts.text_color,
            }),
            ShadowStyle::Line {
                stroke_color,
                stroke_width,
                stroke_pattern,
            } => Style::Line(LineStyle {
                stroke_color: *stroke_color,
                stroke_width: *stroke_width,
                stroke_pattern: stroke_pattern.as_ref().map(|p| self.id_of(p)),
            }),
            ShadowStyle::Rect {
                stroke_color,
                stroke_width,
                stroke_pattern,
                fill_color,
                fill_pattern,
                corner_radius,
            } => {
                let fill = fill_pattern.as_ref().map(|p| self.id_of(p));
                let stroke = stroke_pattern.as_ref().map(|p| self.id_of(p));
                Style::Rect(RectStyle {
                    stroke_color: *stroke_color,
                    stroke_width: *stroke_width,
                    stroke_pattern: stroke,
                    fill_color: *fill_color,
                    fill_pattern: fill,
                    corner_radius: *corner_radius,
                })
            }
        }
    }

    fn id_of(&mut self, res: &ShadowRes) -> Id {
        self.refresh(res).unwrap_or_else(|| match res.key {
            ResKey::Entity(entity) => panic!("resource {entity} carries no protocol id"),
            ResKey::Content => panic!("an inline style carries no protocol id"),
        })
    }

    /// Uploads a face shadow: each glyph's ink bitmap first (the nested
    /// resource order), then the face itself — tracked keyed by the
    /// instance entity, so a re-pointed face re-uploads while a glyph edit
    /// re-uploads only that glyph's bitmap (the per-entity keying the ADR
    /// names as the granularity a face-wide reload would lack).
    fn id_of_face(&mut self, f: &FaceShadow) -> Id {
        let glyphs = f
            .glyphs
            .iter()
            .map(|g| FaceGlyph {
                codepoint: g.codepoint,
                advance: g.advance,
                offset: g.offset,
                bitmap: self.id_of(&g.bitmap),
            })
            .collect();
        let res = ShadowRes {
            key: ResKey::Entity(f.entity),
            content: Resource::Face(FaceRes {
                ascent: f.ascent,
                descent: f.descent,
                line_gap: f.line_gap,
                blank_advance: f.blank_advance,
                glyphs,
            }),
        };
        self.id_of(&res)
    }

    fn draw_op(&mut self, op: &ShadowOp) -> DrawOp {
        match op {
            ShadowOp::Text {
                position,
                style,
                text,
            } => DrawOp::Text {
                position: *position,
                style: self.id_of(style),
                text: text.clone(),
            },
            ShadowOp::Line { from, to, style } => DrawOp::Line {
                from: *from,
                to: *to,
                style: self.id_of(style),
            },
            ShadowOp::Rect {
                position,
                size,
                style,
            } => DrawOp::Rect {
                position: *position,
                size: *size,
                style: self.id_of(style),
            },
            ShadowOp::Image {
                position,
                image,
                scale,
            } => DrawOp::Image {
                position: *position,
                image: self.id_of(image),
                scale: *scale,
            },
        }
    }

    /// Diffs one section against its previous self (None = a new subtree:
    /// full translation). Emits, in order: the structural message, the
    /// dropped children's deletes, the children's walk (uploads at
    /// reference, child subtrees pre-order), then the Draw replacement.
    fn section(&mut self, prev: Option<&ShadowSection>, new: &mut ShadowSection) {
        let prev_secs: Vec<&ShadowSection> = prev.map(ShadowSection::sections).unwrap_or_default();

        // child-section indexes in list order
        let sec_idx: Vec<usize> = (0..new.children.len())
            .filter(|&i| matches!(new.children[i], ShadowNode::Section(_)))
            .collect();

        // match children: a pure permutation of self-props is a reorder
        // (match by props); otherwise pairwise by index. Matched children
        // keep their ids; the rest pre-assign fresh ids now, at entry —
        // the parent's structural message carries them (pre-order, the
        // static emitter's discipline).
        let new_secs: Vec<&ShadowSection> = sec_idx
            .iter()
            .map(|&i| match &new.children[i] {
                ShadowNode::Section(s) => s,
                _ => unreachable!("sec_idx indexes sections"),
            })
            .collect();
        let reorder = is_reorder(&prev_secs, &new_secs);
        let mut partner: Vec<Option<usize>> = vec![None; sec_idx.len()];
        if reorder {
            let mut unused: Vec<usize> = (0..prev_secs.len()).collect();
            for (k, ns) in new_secs.iter().enumerate() {
                let s = sig(ns);
                let j = unused
                    .iter()
                    .position(|&j| sig(prev_secs[j]) == s)
                    .expect("is_reorder guarantees a signature match");
                unused.remove(j);
                partner[k] = Some(j);
            }
        } else {
            for k in 0..new_secs.len() {
                if k < prev_secs.len() {
                    partner[k] = Some(k);
                }
            }
        }
        let new_ids: Vec<Id> = partner
            .iter()
            .zip(&sec_idx)
            .map(|(p, &i)| {
                let id = match p {
                    Some(j) => prev_secs[*j].id,
                    None => self.fresh_id(),
                };
                if let ShadowNode::Section(s) = &mut new.children[i] {
                    s.id = id;
                }
                id
            })
            .collect();
        let dropped: Vec<Id> = (0..prev_secs.len())
            .filter(|j| !partner.iter().any(|p| *p == Some(*j)))
            .map(|j| prev_secs[j].id)
            .collect();

        // structural decision: replace the node wholesale when its own
        // props changed or its section-children set changed; a pure
        // permutation with unchanged props is a reorder; otherwise the
        // children's own deltas carry everything
        let own_changed = match prev {
            Some(p) => {
                new.position != p.position
                    || new.size != p.size
                    || new.capture != p.capture
                    || new.caret != p.caret
                    || new.tag != p.tag
                    || new.press != p.press
                    || new.drag != p.drag
                    || new.drag_size != p.drag_size
                    || new.slider != p.slider
                    || new.scroll != p.scroll
                    || new.scroll_thumb != p.scroll_thumb
                    || new.playhead != p.playhead
                    || new.step != p.step
                    || new.cycle != p.cycle
            }
            None => true,
        };
        let set_changed = !dropped.is_empty() || new_ids.len() > prev_secs.len();
        if own_changed || set_changed {
            // The pressed chrome's protocol ids resolve here, at the upsert:
            // id_of refreshes through the tracked resources, so the pressed
            // styles upload at reference exactly like the draw ops' styles
            // (an edited pressed style re-uploads without redrawing the
            // section that names it).
            let pressed = new.press.as_ref().map(|p| PressedChrome {
                card: self.id_of(&p.card),
                label: self.id_of(&p.label),
            });
            self.msgs.push(Message::UpsertSection(Section {
                id: new.id,
                position: new.position,
                size: new.size,
                capture: new.capture.clone(),
                children: new_ids.clone(),
                caret: new.caret,
                tag: new.tag.clone(),
                pressed,
                drag: new.drag,
                drag_size: new.drag_size,
                slider: new
                    .slider
                    .map(|(min, max)| crate::render::scene::Slider { min, max }),
                scroll: new.scroll.clone(),
                scroll_thumb: new.scroll_thumb.clone(),
                playhead: new.playhead,
                step: new.step,
                cycle: new.cycle,
            }));
        } else if reorder {
            self.msgs.push(Message::ReorderChildren {
                parent: new.id,
                order: new_ids,
            });
        }
        for id in dropped {
            self.msgs.push(Message::DeleteSection(id));
        }

        // the op list's delta decision (compared before the walk, whose
        // recursion needs the children mutably; ops compare by
        // entity-reference identity — see ShadowOp::same)
        let ops_changed = match prev {
            None => false, // a fresh subtree draws below iff it has ops
            Some(p) => paint_pattern_changed(p, new),
        };
        let mixed = is_mixed_children(&new.children);

        // one walk in list order: primitives accumulate into this
        // section's draws (uploads happen at reference); child sections
        // recurse against their matched partner. An interleaved section's
        // ordered list carries a Child slot at each child's paint position;
        // a well-ordered section keeps the legacy primitives-only Draw.
        let mut ops: Vec<DrawOp> = Vec::new();
        let mut k = 0usize;
        for i in 0..new.children.len() {
            match &mut new.children[i] {
                ShadowNode::Op(op) => ops.push(self.draw_op(op)),
                ShadowNode::Section(s) => {
                    if mixed {
                        ops.push(DrawOp::Child { index: k });
                    }
                    let p = partner[k].map(|j| prev_secs[j]);
                    k += 1;
                    self.section(p, s);
                }
            }
        }

        // the section is the unit of re-render: replacement, not append —
        // an empty op list clears the section's draws
        let draw = match prev {
            None => !ops.is_empty(),
            Some(_) => ops_changed,
        };
        if draw {
            self.msgs.push(Message::Draw {
                section: new.id,
                ops,
            });
        }
    }
}

// ---------------------------------------------------------------------------
// the reconciler

/// The view runtime's diff half: holds the previous emission's shadow, the
/// protocol id counter, the last-uploaded resource contents, and the full
/// message log. See the [module contract](self).
pub struct Reconciler {
    prev: Option<ShadowSection>,
    resources: HashMap<uuid::Uuid, Tracked>,
    /// The last theme this log carried. `SetTheme` is id-less and global:
    /// what the compositor wears is the last message, not what some entity
    /// last uploaded, so a switch back to an unchanged theme must re-emit.
    theme: Option<crate::render::scene::Theme>,
    /// The content-keyed resource rows — inline styles (ADR-0163). Swept each
    /// emission: a row the scene no longer carries is dropped, so memory stays
    /// a function of the scene, not of how many style spellings it has ever
    /// worn.
    inline: Vec<Tracked>,
    /// The current emission's touched inline rows, the sweep's keep list.
    seen: Vec<usize>,
    next_id: Id,
    log: Vec<Message>,
    warnings: Vec<String>,
}

impl Default for Reconciler {
    fn default() -> Self {
        Reconciler {
            prev: None,
            resources: HashMap::new(),
            theme: None,
            inline: Vec::new(),
            seen: Vec::new(),
            // ids start at 1 — the static emitter's discipline (root first)
            next_id: 1,
            log: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

impl Reconciler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Re-solves the named scene view through ordinary dispatch (the same
    /// path [`crate::emit::emit_scene`] uses) and reconciles the fresh
    /// tree against the previous emission.
    #[cfg_attr(not(test), allow(dead_code))] // the machine's view runtime consumes it; tests exercise it today
    pub fn reconcile_view(
        &mut self,
        m: &mut Machine,
        morph: uuid::Uuid,
    ) -> Result<Vec<Message>, String> {
        let tree = crate::runtime::render_isolated(m, morph)?;
        self.reconcile(m, &tree)
    }

    /// Reconciles an element tree against the previous emission, returning
    /// the delta messages (the log's new tail; empty when nothing changed).
    /// Resolution fully decodes the tree first, so a rejected emission
    /// leaves the reconciler untouched.
    pub fn reconcile(&mut self, m: &Machine, tree: &Value) -> Result<Vec<Message>, String> {
        self.reconcile_with_scroll(m, tree, &HashMap::new())
    }

    /// [`Self::reconcile`] with the assembly's scrolling side table (ADR-0279):
    /// armed-section shadow paths to their wire scroll state. Direct tree
    /// emissions pass an empty map.
    pub fn reconcile_with_scroll(
        &mut self,
        m: &Machine,
        tree: &Value,
        scroll: &HashMap<Vec<usize>, crate::render::scene::Scroll>,
    ) -> Result<Vec<Message>, String> {
        // Phase timers are fully gated: on wasm32-unknown-unknown an
        // ungated `Instant::now()` has no platform backing and traps, so
        // every clock read sits behind the enabled check.
        let enabled = crate::perf::phases_enabled();
        let resolve_t0 = enabled.then(std::time::Instant::now);
        let mut root = Resolver::new(m, scroll).tree(tree)?;
        let resolve_t = resolve_t0.map(|t| t.elapsed());
        let walk_t0 = enabled.then(std::time::Instant::now);
        let start = self.log.len();
        let prev = self.prev.take();
        let mut walk = Walk {
            resources: &mut self.resources,
            theme: &mut self.theme,
            inline: &mut self.inline,
            seen: &mut self.seen,
            next_id: &mut self.next_id,
            msgs: &mut self.log,
            warnings: &mut self.warnings,
        };
        // the root corresponds to the previous root by position — it keeps
        // its id (id 1 on first emission, the static emitter's discipline)
        root.id = match &prev {
            Some(p) => p.id,
            None => walk.fresh_id(),
        };
        // theme first, matching a fresh emission's SetTheme-first order
        match (&prev, &root.theme) {
            (_, Some(res)) => {
                walk.refresh(res);
            }
            (Some(p), None) if p.theme.is_some() => {
                walk.warn(
                    "the root's ui.section.theme prop disappeared — there is no unset-theme \
                     message; the previous theme stays active"
                        .into(),
                );
            }
            _ => {}
        }
        walk.section(prev.as_ref(), &mut root);
        walk.sweep();
        let walk_t = walk_t0.map(|t| t.elapsed()).unwrap_or_default();
        self.prev = Some(root);
        if let Some(res) = resolve_t {
            let (style, face, bitmap) = crate::perf::resolves::take();
            let (scanned, lookups) = crate::perf::resolves::take_glyphs();
            crate::perf::phase_line(
                "reconcile",
                &[
                    ("total", crate::perf::us(res + walk_t)),
                    ("resolve_tree", crate::perf::us(res)),
                    ("diff_walk", crate::perf::us(walk_t)),
                    ("style_resolves", style.to_string()),
                    ("face_resolves", face.to_string()),
                    ("bitmap_resolves", bitmap.to_string()),
                    ("glyph_scanned", scanned.to_string()),
                    ("glyph_lookups", lookups.to_string()),
                ],
            );
        }
        Ok(self.log[start..].to_vec())
    }

    /// The full message log so far — first emission plus deltas. A new
    /// display client catches up by replaying it (ADR-0051 decision 1:
    /// multi-window catch-up is exactly a log replay).
    #[cfg_attr(not(test), allow(dead_code))] // the catch-up seam; tests prove the replay property today
    pub fn log(&self) -> &[Message] {
        &self.log
    }

    /// Drains the warnings collected by the last `reconcile` (currently
    /// only the unexpressible theme removal).
    #[cfg_attr(not(test), allow(dead_code))] // introspection for tests, like Compositor::take_warnings
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// The last emission's section ids by tree path — pre-order
    /// (path-of-section-indices, id), the root as the empty path. The path
    /// indexes **sections among sections** at each level, matching the
    /// reconciler's own correspondence rule (children match pairwise by
    /// index among their kind). This is the display driver's envelope table
    /// (ADR-0054 decision 3/5): the runtime assembled the frames, so the
    /// section-id → morph mapping is its own assembly walked through the
    /// shadow. `None` before the first emission.
    pub fn shadow_paths(&self) -> Option<Vec<(Vec<usize>, u64)>> {
        let prev = self.prev.as_ref()?;
        let mut out = Vec::new();
        fn walk(s: &ShadowSection, path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, u64)>) {
            out.push((path.clone(), s.id));
            for (i, child) in s.sections().into_iter().enumerate() {
                path.push(i);
                walk(child, path, out);
                path.pop();
            }
        }
        let mut path = Vec::new();
        walk(prev, &mut path, &mut out);
        Some(out)
    }

    #[cfg(test)]
    /// The protocol id a shared-resource entity last uploaded under, for
    /// the ring-style assertions (ADR-0074: the selected morph's ring
    /// carries the tone style, its siblings the tint).
    pub fn resource_id(&self, entity: uuid::Uuid) -> Option<Id> {
        self.resources.get(&entity).and_then(|t| t.id)
    }
}

/// Emits an element tree as a full message log — a fresh reconciler's
/// first emission, which reproduces the static emitter's log exactly (the
/// id discipline and message order are pinned by [`crate::emit`]'s tests
/// and the screenshot goldens).
pub fn emit_fresh(m: &Machine, tree: &Value) -> Result<Vec<Message>, String> {
    Reconciler::new().reconcile(m, tree)
}

// ---------------------------------------------------------------------------
// tests

#[cfg(test)]
pub(crate) mod builders {
    //! Hand-built element trees for the seam and reconciler tests. Styles,
    //! patterns, and themes reference the demo scene's real glossary
    //! entities so every tree paints through the ordinary resource path.

    use crate::emit::ident_of;
    use crate::interp::machine::Machine;
    use crate::value::Value;

    pub(crate) fn pos(m: &Machine, x: f64, y: f64) -> Value {
        Value::box_(
            ident_of(m, "point").expect("point defined"),
            vec![Value::float(x), Value::float(y)],
        )
    }

    pub(crate) fn size(m: &Machine, w: f64, h: f64) -> Value {
        Value::box_(
            ident_of(m, "size").expect("size defined"),
            vec![Value::float(w), Value::float(h)],
        )
    }

    /// A property ref: a 0-item box naming the property attr.
    pub(crate) fn key(m: &Machine, name: &str) -> Value {
        Value::box_(ident_of(m, name).expect("defined"), vec![])
    }

    pub(crate) fn props(_m: &Machine, entries: Vec<(Value, Value)>) -> Value {
        Value::map(
            entries
                .into_iter()
                .fold(im::OrdMap::new(), |acc, (k, v)| acc.update(k, Some(v))),
        )
    }

    /// A `ui.capture` value over kind names (ADR-0052): 0-item `ui.event`
    /// case boxes as key-only set members.
    pub(crate) fn capture(m: &Machine, kinds: &[&str]) -> Value {
        let members: Vec<Value> = kinds
            .iter()
            .map(|k| Value::box_(ident_of(m, k).expect("defined"), vec![]))
            .collect();
        Value::box_(
            ident_of(m, "ui.capture").expect("defined"),
            vec![Value::map(
                members
                    .into_iter()
                    .fold(im::OrdMap::new(), |acc, k| acc.update(k, None)),
            )],
        )
    }

    pub(crate) fn section(m: &Machine, props: Value, children: Vec<Value>) -> Value {
        Value::box_(
            ident_of(m, "ui.section").expect("defined"),
            vec![props, Value::list(children)],
        )
    }

    pub(crate) fn rect(m: &Machine, x: f64, y: f64, w: f64, h: f64) -> Value {
        Value::box_(
            ident_of(m, "ui.rect").expect("defined"),
            vec![props(
                m,
                vec![
                    (key(m, "ui.rect.position"), pos(m, x, y)),
                    (key(m, "ui.rect.size"), size(m, w, h)),
                    (key(m, "ui.rect.style"), key(m, "demo.style.card")),
                ],
            )],
        )
    }

    pub(crate) fn text(m: &Machine, x: f64, y: f64, s: &str) -> Value {
        Value::box_(
            ident_of(m, "ui.text").expect("defined"),
            vec![
                props(
                    m,
                    vec![
                        (key(m, "ui.text.position"), pos(m, x, y)),
                        (key(m, "ui.text.style"), key(m, "demo.style.body")),
                    ],
                ),
                Value::string(s.into()),
            ],
        )
    }

    /// An `ui.image` element over `entity` at `(x, y)`, the zoom optional
    /// (absent = 1, ADR-0075 decision 6).
    pub(crate) fn image(m: &Machine, x: f64, y: f64, entity: &str, scale: Option<i64>) -> Value {
        let mut items = vec![
            (key(m, "ui.image.position"), pos(m, x, y)),
            (key(m, "ui.image.image"), key(m, entity)),
        ];
        if let Some(s) = scale {
            items.push((key(m, "ui.image.scale"), Value::int(s)));
        }
        Value::box_(
            ident_of(m, "ui.image").expect("defined"),
            vec![props(m, items)],
        )
    }

    /// A plain sub-section at `(x, y)`, `40×30`.
    pub(crate) fn sub(m: &Machine, x: f64, y: f64, children: Vec<Value>) -> Value {
        section(
            m,
            props(
                m,
                vec![
                    (key(m, "ui.section.position"), pos(m, x, y)),
                    (key(m, "ui.section.size"), size(m, 40.0, 30.0)),
                ],
            ),
            children,
        )
    }

    /// The standard test root: `100×80` at the origin, themed classic.
    pub(crate) fn tree(m: &Machine, children: Vec<Value>) -> Value {
        section(
            m,
            props(
                m,
                vec![
                    (key(m, "ui.section.position"), pos(m, 0.0, 0.0)),
                    (key(m, "ui.section.size"), size(m, 100.0, 80.0)),
                    (key(m, "ui.section.theme"), key(m, "demo.theme.classic")),
                ],
            ),
            children,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::{GOLDEN_SCALE, emit_scene};
    use crate::interp::machine::Machine;
    use crate::render::Compositor;
    use crate::render::scene::Rgba;
    use builders::*;

    fn demo_machine() -> Machine {
        crate::glossary::template_machine()
    }

    /// ADR-0310: an interleaved section's `Draw` names every child section
    /// exactly once, in ascending slot order; a legacy `Draw` names none.
    fn assert_ordered_draw_slots(msgs: &[Message], section: Id, children: usize) {
        let ops = msgs
            .iter()
            .find_map(|msg| match msg {
                Message::Draw { section: s, ops } if *s == section => Some(ops),
                _ => None,
            })
            .expect("the section emits a Draw");
        let slots: Vec<usize> = ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Child { index } => Some(*index),
                _ => None,
            })
            .collect();
        assert_eq!(
            slots,
            (0..children).collect::<Vec<_>>(),
            "one Child slot per Section.children entry, in order"
        );
    }

    /// Solves one goal, returning the named output's first binding.
    fn solve_goal(m: &mut Machine, goal: &str, out: &str) -> Value {
        let items = crate::parser::parse_top(goal).expect("parse failed");
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut m.idents).expect("lower failed");
        let mut sols = m.ask(predicate, named);
        match sols.next() {
            Some(Ok(sol)) => sol
                .bindings
                .iter()
                .find(|(n, _)| n == out)
                .unwrap_or_else(|| panic!("solution binds no {out}"))
                .1
                .clone(),
            Some(Err(v)) => {
                let detail = crate::interp::printer::render(&v, sols.idents());
                panic!("{goal} threw: {detail}");
            }
            None => panic!("{goal} has no solutions"),
        }
    }

    /// Paints a message log at the golden scale, asserting a clean
    /// application (no compositor warnings — no dangling references, no
    /// draws on missing sections).
    fn paint_bytes(msgs: &[Message]) -> Vec<u8> {
        let mut comp = Compositor::new();
        comp.apply_log(msgs);
        let canvas = comp
            .section(1)
            .unwrap_or_else(|| panic!("no root section — first emission ids start at 1"))
            .size;
        let fb = comp.paint(canvas, GOLDEN_SCALE);
        assert_eq!(
            comp.take_warnings(),
            Vec::<String>::new(),
            "delta application must paint clean"
        );
        fb.to_png(Rgba::new(0, 0, 0, 1.0))
    }

    /// The equivalence criterion: the incremental path (first emission +
    /// deltas through one reconciler) paints bit-identically to a fresh
    /// full emission of the final tree.
    fn assert_paint_equal(incremental: &[Message], fresh_final: &[Message]) {
        assert_eq!(
            paint_bytes(incremental),
            paint_bytes(fresh_final),
            "the delta path must paint exactly what a fresh emission paints"
        );
    }

    /// The sequence of (message kind, section id touched) — a readable
    /// shape assertion for delta minimality.
    fn shape(msgs: &[Message]) -> Vec<(&'static str, Id)> {
        msgs.iter()
            .map(|m| match m {
                Message::UploadStyle(id, _) => ("upload_style", *id),
                Message::UploadPattern(id, _) => ("upload_pattern", *id),
                Message::UploadBitmap(id, _) => ("upload_bitmap", *id),
                Message::UploadFace(id, _) => ("upload_face", *id),
                Message::SetTheme(_) => ("set_theme", 0),
                Message::SetFocus(_) => ("set_focus", 0),
                Message::UpsertSection(s) => ("upsert", s.id),
                Message::DeleteSection(id) => ("delete", *id),
                Message::ReorderChildren { parent, .. } => ("reorder", *parent),
                Message::Draw { section, .. } => ("draw", *section),
            })
            .collect()
    }

    #[test]
    fn first_emission_is_the_full_log() {
        // the reconciler's first emission must reproduce the static
        // emitter's log exactly — the id discipline and message order are
        // the pinned seam contract
        let mut m = demo_machine();
        let scene = crate::emit::ident_of(&m, "demo.morph.graphics.gallery").expect("defined");
        let fresh = emit_scene(&mut m, scene).expect("golden emits");
        let mut rec = Reconciler::new();
        let delta = rec.reconcile_view(&mut m, scene).expect("reconciles");
        assert_eq!(delta, fresh, "first emission == the static emitter's log");
        assert_eq!(rec.log(), fresh);
        assert_paint_equal(&delta, &fresh);
    }

    #[test]
    fn unchanged_reemission_emits_nothing() {
        let mut m = demo_machine();
        let scene = crate::emit::ident_of(&m, "demo.morph.graphics.gallery").expect("defined");
        let mut rec = Reconciler::new();
        let first = rec.reconcile_view(&mut m, scene).expect("reconciles");
        assert!(!first.is_empty());
        let second = rec.reconcile_view(&mut m, scene).expect("reconciles");
        assert!(
            second.is_empty(),
            "an unchanged view's delta is empty, got {}",
            second.len()
        );
        assert_eq!(rec.log(), first, "the log is unchanged");
        assert_eq!(rec.take_warnings(), Vec::<String>::new());
    }

    #[test]
    fn op_change_redraws_only_that_section() {
        let m = demo_machine();
        let a = tree(
            &m,
            vec![
                text(&m, 2.0, 2.0, "hello"),
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
            ],
        );
        let b = tree(
            &m,
            vec![
                text(&m, 2.0, 2.0, "HELLO"),
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
            ],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // the root's op list changed → one Draw for the root; the sub's
        // op is unchanged → nothing else (ids: root 1, sub 2, text style 3 —
        // sections pre-assign before the parent's upsert, uploads come at
        // reference time)
        assert_eq!(shape(&delta), vec![("draw", 1)]);
        assert_eq!(
            delta,
            vec![Message::Draw {
                section: 1,
                ops: vec![DrawOp::Text {
                    position: Point::new(2.0, 2.0),
                    style: 98,
                    text: "HELLO".into()
                }]
            }]
        );
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    #[test]
    fn appending_a_section_keeps_sibling_ids() {
        let m = demo_machine();
        let a = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
            ],
        );
        let b = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
                sub(&m, 4.0, 55.0, vec![]),
            ],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // ids across the two emissions: root 1, sections 2/3, then the
        // text style's face resources (the body face's glyph bitmaps, the
        // face, the style — ADR-0078's paint half rides the same counter),
        // the rect styles — so the appended tail takes the next fresh id
        // 101. The root's children list grew → one upsert; the new section
        // → one upsert (op-less, so no Draw); the untouched siblings →
        // nothing.
        assert_eq!(shape(&delta), vec![("upsert", 1), ("upsert", 101)]);
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
        // ADR-0051's catch-up property: replaying the log paints the same
        assert_paint_equal(rec.log(), &fresh_b);
    }

    #[test]
    fn removing_the_last_section_deletes_its_subtree() {
        let m = demo_machine();
        let a = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
            ],
        );
        let b = tree(&m, vec![sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")])]);
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // the root's children list shrank → upsert; the dropped tail →
        // delete (the compositor removes the descendant subtree); the
        // survivor keeps its id and emits nothing
        assert_eq!(shape(&delta), vec![("upsert", 1), ("delete", 3)]);
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    #[test]
    fn prefix_insertion_shifts_positions_by_the_tree_position_rule() {
        let m = demo_machine();
        let a = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
            ],
        );
        let b = tree(
            &m,
            vec![
                sub(&m, 4.0, 55.0, vec![]),
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
            ],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // every later sibling's position shifted: each inherits its
        // predecessor's id and re-upserts (the tree-position rule's honest
        // consequence), the inserted tail takes a fresh id (101 — the face
        // resources consumed 2..100, the ADR-0078 paint half riding the
        // same counter). The moved-in partner mismatches also re-draw
        // sections 2 and 3 — section 2's cleared (the inserted section has
        // no ops), section 3's re-emitted.
        assert_eq!(
            shape(&delta),
            vec![
                ("upsert", 1),
                ("upsert", 2),
                ("draw", 2),
                ("upsert", 3),
                ("draw", 3),
                ("upsert", 101),
                ("draw", 101)
            ]
        );
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    #[test]
    fn moving_one_section_upserts_only_it() {
        let m = demo_machine();
        let a = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
            ],
        );
        let b = tree(
            &m,
            vec![
                sub(&m, 10.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
            ],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // the gesture-commit delta: one section moved, one upsert
        assert_eq!(shape(&delta), vec![("upsert", 2)]);
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    #[test]
    fn capture_sets_ride_the_props_and_diff() {
        let m = demo_machine();
        let captured = |kinds: &[&str]| -> Value {
            section(
                &m,
                props(
                    &m,
                    vec![
                        (key(&m, "ui.section.position"), pos(&m, 4.0, 20.0)),
                        (key(&m, "ui.section.size"), size(&m, 40.0, 30.0)),
                        (key(&m, "ui.section.capture"), capture(&m, kinds)),
                    ],
                ),
                vec![text(&m, 1.0, 1.0, "a")],
            )
        };
        let a = tree(&m, vec![captured(&["ui.event.click"])]);
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        // the capture set decoded to kind-ident names on the protocol section
        let child = first
            .iter()
            .find_map(|msg| match msg {
                Message::UpsertSection(s) if s.id == 2 => Some(s),
                _ => None,
            })
            .expect("the child section is emitted");
        assert_eq!(child.capture, vec!["ui.event.click"]);
        // a changed capture set is an own-props change: one upsert, nothing
        // else — and the equivalence criterion holds through it
        let b = tree(&m, vec![captured(&["ui.event.any"])]);
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        assert_eq!(shape(&delta), vec![("upsert", 2)]);
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    #[test]
    fn pressed_chrome_rides_the_props_and_diffs() {
        let m = demo_machine();
        let stamped = |card: &str| -> Value {
            section(
                &m,
                props(
                    &m,
                    vec![
                        (key(&m, "ui.section.position"), pos(&m, 4.0, 20.0)),
                        (key(&m, "ui.section.size"), size(&m, 40.0, 30.0)),
                        (
                            key(&m, "ui.section.press"),
                            Value::box_(
                                ident_of(&m, "ui.press").expect("defined"),
                                vec![key(&m, card), key(&m, "demo.style.body")],
                            ),
                        ),
                    ],
                ),
                vec![text(&m, 1.0, 1.0, "a")],
            )
        };
        let plain = || -> Value {
            section(
                &m,
                props(
                    &m,
                    vec![
                        (key(&m, "ui.section.position"), pos(&m, 4.0, 20.0)),
                        (key(&m, "ui.section.size"), size(&m, 40.0, 30.0)),
                    ],
                ),
                vec![text(&m, 1.0, 1.0, "a")],
            )
        };
        let a = tree(&m, vec![stamped("demo.style.card")]);
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        // the bundle decoded onto the protocol section: the card and label
        // styles resolved to protocol ids (uploaded at reference, like the
        // draw ops' styles)
        let child = first
            .iter()
            .find_map(|msg| match msg {
                Message::UpsertSection(s) if s.id == 2 => Some(s),
                _ => None,
            })
            .expect("the child section is emitted");
        let chrome = child.pressed.expect("the press prop rides");
        assert_ne!(chrome.card, 0);
        assert_ne!(chrome.label, 0);
        assert_ne!(chrome.card, chrome.label);
        // a press-only change is an own-props change: one upsert, the op
        // list untouched — and the equivalence criterion holds through it
        let b = tree(&m, vec![stamped("ui.style.panel")]);
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // the newly-referenced pressed card style uploads beside the upsert
        assert_eq!(shape(&delta), vec![("upload_style", 100), ("upsert", 2)]);
        assert_paint_equal(&[first.clone(), delta].concat(), &fresh_b);
        // the stamp lifting is the same shape: one upsert, pressed None
        let c = tree(&m, vec![plain()]);
        let fresh_c = emit_fresh(&m, &c).expect("fresh");
        let delta = rec.reconcile(&m, &c).expect("delta");
        assert_eq!(shape(&delta), vec![("upsert", 2)]);
        assert_paint_equal(&[first.clone(), delta].concat(), &fresh_c);
    }

    #[test]
    fn swapping_sections_reorders() {
        let m = demo_machine();
        let a = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
            ],
        );
        let b = tree(
            &m,
            vec![
                sub(&m, 50.0, 20.0, vec![rect(&m, 0.0, 0.0, 10.0, 10.0)]),
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
            ],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // a pure permutation of self-props: children match by props, the
        // parent reorders, nothing else changes
        assert_eq!(shape(&delta), vec![("reorder", 1)]);
        assert_eq!(
            delta,
            vec![Message::ReorderChildren {
                parent: 1,
                order: vec![3, 2]
            }]
        );
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    #[test]
    fn clearing_ops_emits_an_empty_draw() {
        let m = demo_machine();
        let a = tree(
            &m,
            vec![text(&m, 2.0, 2.0, "hello"), text(&m, 2.0, 12.0, "world")],
        );
        let b = tree(&m, vec![]);
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // the op list emptied → one replacement Draw with no ops (which
        // clears the section's draws); no structural message (the
        // children list holds section ids only — primitives are invisible
        // to it)
        assert_eq!(shape(&delta), vec![("draw", 1)]);
        assert_eq!(
            delta,
            vec![Message::Draw {
                section: 1,
                ops: vec![]
            }]
        );
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    /// The face resource's per-entity granularity (ADR-0078 decision 3's
    /// acceptance shape): editing ONE glyph's ink re-uploads exactly that
    /// glyph's bitmap — same protocol id, no face re-upload, no redraws —
    /// and editing an instance metric re-uploads the face, no bitmaps.
    #[test]
    fn glyph_edit_reuploads_one_bitmap_instance_edit_reuploads_the_face() {
        let mut m = demo_machine();
        let tree_v = tree(&m, vec![text(&m, 2.0, 2.0, "hello")]);
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &tree_v).expect("first emission");
        // the first emission: the body face's glyph bitmaps, the face, the
        // style — every upload keyed by its entity
        let uploads: Vec<(&str, u64)> = first
            .iter()
            .filter_map(|msg| match msg {
                Message::UploadBitmap(id, _) => Some(("bitmap", *id)),
                Message::UploadFace(id, _) => Some(("face", *id)),
                _ => None,
            })
            .collect();
        assert!(
            uploads.iter().filter(|(k, _)| *k == "bitmap").count() > 90,
            "the bundled face's glyphs upload as bitmaps"
        );

        // edit one glyph's ink through the ordinary write path — the body
        // instance's, the face the demo text style references
        let instance = crate::emit::ident_of(&m, "font.body.regular").expect("defined");
        let link = crate::value::Value::box_(instance, Vec::new());
        let character = m
            .view
            .entities_by_value(crate::faces::UI_FONT_INSTANCE, &link)
            .into_iter()
            .next()
            .expect("a character exists");
        let data_attr = crate::emit::ident_of(&m, "bitmap.data").expect("defined");
        let old = m
            .view
            .attr_values(character, data_attr)
            .into_iter()
            .next()
            .expect("glyph bytes");
        // the protocol id the first emission assigned this character's ink:
        // the one uploaded bitmap carrying exactly these bytes
        let old_bytes = old.resolve_bytes().expect("bytes").to_vec();
        let ink_id = first
            .iter()
            .find_map(|msg| match msg {
                Message::UploadBitmap(id, b) if b.data == old_bytes => Some(*id),
                _ => None,
            })
            .expect("the character's ink uploaded");
        let mut bytes = old_bytes.clone();
        bytes[0] ^= 0x01;
        // explicit retraction (ADR-0009): retract the old value, assert the
        // new — distinct datoms (the value changed), so one transaction
        // carries both and the one()/required() checks see the final state
        m.transact(
            vec![
                (crate::db::Op::Retract, character, data_attr, old.clone()),
                (
                    crate::db::Op::Assert,
                    character,
                    data_attr,
                    crate::value::Value::bytes(bytes),
                ),
            ],
            crate::value::Value::string("redraw a glyph".into()),
        )
        .expect("the edit commits");
        m.view = std::sync::Arc::new(m.checkout.clone());

        let delta = rec.reconcile(&m, &tree_v).expect("delta");
        let shape: Vec<(&str, u64)> = delta
            .iter()
            .map(|msg| match msg {
                Message::UploadBitmap(id, _) => ("bitmap", *id),
                Message::UploadFace(id, _) => ("face", *id),
                Message::UploadStyle(id, _) => ("style", *id),
                Message::Draw { section, .. } => ("draw", *section),
                Message::UpsertSection(s) => ("upsert", s.id),
                _ => ("other", 0),
            })
            .collect();
        assert_eq!(
            shape,
            vec![("bitmap", ink_id)],
            "one glyph's bitmap re-uploads (same id); the face, style, and draws stand"
        );

        // an instance metric edit: the face re-uploads, no bitmaps
        let ascent = crate::faces::UI_FONT_INSTANCE_ASCENT;
        let old = m
            .view
            .attr_values(instance, ascent)
            .into_iter()
            .next()
            .expect("ascent");
        // explicit retraction (ADR-0009) — the old and new values are
        // distinct datoms, so one transaction carries both
        m.transact(
            vec![
                (crate::db::Op::Retract, instance, ascent, old),
                (
                    crate::db::Op::Assert,
                    instance,
                    ascent,
                    crate::value::Value::int(11),
                ),
            ],
            crate::value::Value::string("retune the face".into()),
        )
        .expect("the edit commits");
        m.view = std::sync::Arc::new(m.checkout.clone());
        let delta = rec.reconcile(&m, &tree_v).expect("delta");
        let kinds: Vec<&str> = delta
            .iter()
            .filter_map(|msg| match msg {
                Message::UploadFace(..) => Some("face"),
                Message::UploadBitmap(..) => Some("bitmap"),
                Message::UploadStyle(..) => Some("style"),
                _ => None,
            })
            .collect();
        assert_eq!(kinds, vec!["face"], "only the face re-uploads");
    }

    #[test]
    fn op_count_change_replaces_the_op_list() {
        let m = demo_machine();
        let a = tree(&m, vec![text(&m, 2.0, 2.0, "hello")]);
        let b = tree(
            &m,
            vec![text(&m, 2.0, 2.0, "hello"), rect(&m, 0.0, 0.0, 5.0, 5.0)],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh");
        let delta = rec.reconcile(&m, &b).expect("delta");
        // the op list grew → replacement Draw carrying both ops (the
        // protocol has no per-op delta); the fresh rect's style upload
        // rides the walk (the first emission uploaded the text style's
        // face resources first — ADR-0078's paint half — then the text
        // style at 97 and the card rect style at 98)
        assert_eq!(shape(&delta), vec![("upload_style", 98), ("draw", 1)]);
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    #[test]
    fn style_entity_edit_reuploads_in_place() {
        let mut m = demo_machine();
        let tree = tree(&m, vec![rect(&m, 0.0, 0.0, 20.0, 10.0)]);
        let card = crate::emit::ident_of(&m, "demo.style.card").expect("defined");
        let width_attr = crate::emit::ident_of(&m, "ui.style.stroke_width").expect("defined");
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &tree).expect("first emission");
        let pid = match first.iter().find_map(|msg| match msg {
            Message::UploadStyle(id, Style::Rect(_)) => Some(*id),
            _ => None,
        }) {
            Some(id) => id,
            None => panic!("first emission uploads the card style"),
        };
        // edit the shared style entity through the ordinary write path
        let old = crate::emit::one(&m, card, width_attr, "stroke width")
            .expect("read")
            .expect("card has a stroke width");
        let new = Value::float(4.0);
        m.db.transact(
            &mut m.checkout,
            None,
            vec![
                crate::db::Datom {
                    entity: card,
                    attribute: width_attr,
                    op: crate::db::Op::Retract,
                    value: old,
                    tx: uuid::Uuid::nil(),
                },
                crate::db::Datom {
                    entity: card,
                    attribute: width_attr,
                    op: crate::db::Op::Assert,
                    value: new,
                    tx: uuid::Uuid::nil(),
                },
            ],
        )
        .expect("style edit commits");
        let fresh_m = emit_fresh(&m, &tree).expect("fresh");
        let delta = rec.reconcile(&m, &tree).expect("delta");
        // the op list is unchanged (the entity ref is the same) — the
        // resource refresh alone catches the edit: one in-place re-upload,
        // no Draw
        assert_eq!(shape(&delta), vec![("upload_style", pid)]);
        match &delta[0] {
            Message::UploadStyle(_, Style::Rect(rs)) => {
                assert_eq!(rs.stroke_width, Some(4.0));
            }
            other => panic!("expected a rect style re-upload, got {other:?}"),
        }
        assert_paint_equal(&[first, delta].concat(), &fresh_m);
    }

    #[test]
    fn image_scale_change_redraws_without_reupload() {
        let m = demo_machine();
        let mut rec = Reconciler::new();
        let a = tree(&m, vec![image(&m, 2.0, 2.0, "demo.gradient", None)]);
        let first = rec.reconcile(&m, &a).expect("first emission");
        // the absent scale resolves to 1; the first emission uploads the
        // bitmap resource once (theme, the structural upsert, the resource
        // upload at reference, the draw)
        assert_eq!(
            shape(&first),
            vec![
                ("set_theme", 0),
                ("upsert", 1),
                ("upload_bitmap", 2),
                ("draw", 1)
            ]
        );
        // the explicit same scale is content-identical: no delta at all —
        // the op matches (position + scale + entity ref) and the resource
        // refresh reuses the upload
        let b = tree(&m, vec![image(&m, 2.0, 2.0, "demo.gradient", Some(1))]);
        let delta = rec.reconcile(&m, &b).expect("delta");
        assert_eq!(shape(&delta), vec![]);
        // a scale change redraws the op — the resource content is unchanged,
        // so no re-upload rides it (ADR-0075 decision 6: a scale change is
        // an op replacement, not a resource event)
        let c = tree(&m, vec![image(&m, 2.0, 2.0, "demo.gradient", Some(2))]);
        let delta = rec.reconcile(&m, &c).expect("delta");
        assert_eq!(shape(&delta), vec![("draw", 1)]);
    }

    #[test]
    fn switching_theme_away_and_back_emits_set_theme_each_time() {
        // `SetTheme` is id-less and global: the compositor wears the last
        // message, not the last upload for a theme entity. Switching back
        // to a previously worn, unchanged palette must re-emit it, or the
        // data and the toggles update while the page keeps the old colors
        // until a fresh render (a reload) rebuilds the log.
        let m = demo_machine();
        let classic = tree(&m, vec![]);
        let dark = section(
            &m,
            props(
                &m,
                vec![
                    (key(&m, "ui.section.position"), pos(&m, 0.0, 0.0)),
                    (key(&m, "ui.section.size"), size(&m, 100.0, 80.0)),
                    (key(&m, "ui.section.theme"), key(&m, "demo.theme.dark")),
                ],
            ),
            vec![],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &classic).expect("first emission");
        assert!(shape(&first).contains(&("set_theme", 0)));
        let away = rec.reconcile(&m, &dark).expect("switch away");
        assert_eq!(shape(&away), vec![("set_theme", 0)]);
        let back = rec.reconcile(&m, &classic).expect("switch back");
        assert_eq!(shape(&back), vec![("set_theme", 0)]);
        // The whole delta chain paints like a fresh emission of the final
        // tree — the equivalence criterion that the missing SetTheme broke.
        let fresh = emit_fresh(&m, &classic).expect("fresh emission");
        assert_paint_equal(&[first, away, back].concat(), &fresh);
    }

    #[test]
    fn theme_entity_edit_emits_set_theme() {
        let mut m = demo_machine();
        let tree = tree(&m, vec![rect(&m, 0.0, 0.0, 20.0, 10.0)]);
        let theme = crate::emit::ident_of(&m, "demo.theme.classic").expect("defined");
        let tone_attr = crate::emit::ident_of(&m, "color.tone").expect("defined");
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &tree).expect("first emission");
        let old = crate::emit::one(&m, theme, tone_attr, "tone")
            .expect("read")
            .expect("theme has a tone slot");
        let new = Value::box_(
            crate::emit::ident_of(&m, "color.rgba").expect("defined"),
            vec![
                Value::int(75),
                Value::int(75),
                Value::int(140),
                Value::float(1.0),
            ],
        );
        m.db.transact(
            &mut m.checkout,
            None,
            vec![
                crate::db::Datom {
                    entity: theme,
                    attribute: tone_attr,
                    op: crate::db::Op::Retract,
                    value: old,
                    tx: uuid::Uuid::nil(),
                },
                crate::db::Datom {
                    entity: theme,
                    attribute: tone_attr,
                    op: crate::db::Op::Assert,
                    value: new,
                    tx: uuid::Uuid::nil(),
                },
            ],
        )
        .expect("theme edit commits");
        let fresh_m = emit_fresh(&m, &tree).expect("fresh");
        let delta = rec.reconcile(&m, &tree).expect("delta");
        // the theme entity's content changed → the id-less SetTheme
        // replacement, nothing else
        assert_eq!(shape(&delta), vec![("set_theme", 0)]);
        assert_paint_equal(&[first, delta].concat(), &fresh_m);
    }

    #[test]
    fn doc_view_rerun_rewraps_at_a_new_width() {
        let mut m = demo_machine();
        let para = "the quick brown fox jumps over the lazy dog and keeps \
                    running through the meadow beyond the old stone wall";
        // the raw ui.doc.view output carries no theme — frame it like the
        // doc golden's carrier is (a themed root; the view's own root is
        // the frame's one section child)
        let frame = |m: &Machine, rendered: Value| {
            section(
                m,
                props(
                    m,
                    vec![
                        (key(m, "ui.section.position"), pos(m, 0.0, 0.0)),
                        (key(m, "ui.section.size"), size(m, 400.0, 300.0)),
                        (key(m, "ui.section.theme"), key(m, "demo.theme.classic")),
                    ],
                ),
                vec![rendered],
            )
        };
        let rendered_wide = solve_goal(
            &mut m,
            &format!("ui.doc.view(rendered, [text.para([\"{para}\"])], 200.0)"),
            "rendered",
        );
        let rendered_narrow = solve_goal(
            &mut m,
            &format!("ui.doc.view(rendered, [text.para([\"{para}\"])], 120.0)"),
            "rendered",
        );
        let at_wide = frame(&m, rendered_wide);
        let at_narrow = frame(&m, rendered_narrow);
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &at_wide).expect("first emission");
        let fresh_narrow = emit_fresh(&m, &at_narrow).expect("fresh");
        let delta = rec.reconcile(&m, &at_narrow).expect("delta");
        // the doc view re-ran at a new width: the frame is untouched, the
        // doc root re-sizes (upsert), the block section re-wrapped and
        // re-drew (its column width changed, so it upserts too)
        assert_eq!(
            shape(&delta),
            vec![("upsert", 2), ("upsert", 3), ("draw", 3)]
        );
        assert_paint_equal(&[first, delta].concat(), &fresh_narrow);
    }

    #[test]
    fn doc_view_appended_paragraph_is_a_minimal_delta() {
        let mut m = demo_machine();
        let frame = |m: &Machine, rendered: Value| {
            section(
                m,
                props(
                    m,
                    vec![
                        (key(m, "ui.section.position"), pos(m, 0.0, 0.0)),
                        (key(m, "ui.section.size"), size(m, 400.0, 300.0)),
                        (key(m, "ui.section.theme"), key(m, "demo.theme.classic")),
                    ],
                ),
                vec![rendered],
            )
        };
        let rendered_one = solve_goal(
            &mut m,
            "ui.doc.view(rendered, [text.para([\"first paragraph\"])], 200.0)",
            "rendered",
        );
        let rendered_two = solve_goal(
            &mut m,
            "ui.doc.view(rendered, [text.para([\"first paragraph\"]), \
             text.para([\"second paragraph arrives at the end\"])], 200.0)",
            "rendered",
        );
        let at_one = frame(&m, rendered_one);
        let at_two = frame(&m, rendered_two);
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &at_one).expect("first emission");
        let fresh_two = emit_fresh(&m, &at_two).expect("fresh");
        let delta = rec.reconcile(&m, &at_two).expect("delta");
        // a paragraph appended at the end: the doc root's children list
        // grew (upsert), the new block section upserts and draws, the
        // existing block keeps its id and its wrapping → nothing. The
        // frame is untouched. (The new block's id rides the counter past
        // the styles the first emission uploaded, so assert the shape.)
        let s = shape(&delta);
        assert_eq!(s.len(), 3, "{delta:?}");
        assert_eq!(s[0], ("upsert", 2));
        assert!(matches!(s[1], ("upsert", x) if x > 3), "{s:?}");
        assert_eq!(s[2], ("draw", s[1].1));
        assert_paint_equal(&[first, delta].concat(), &fresh_two);
    }

    #[test]
    fn replacing_the_scene_entirely_paints_the_same() {
        // the stress case: reconciling a different morph's tree against the
        // gallery's — one reconciler, wholesale churn, identical paint
        let mut m = demo_machine();
        let demo = crate::emit::ident_of(&m, "demo.morph.graphics.gallery").expect("defined");
        let doc = crate::emit::ident_of(&m, "demo.morph.text.specimen.roles").expect("defined");
        let mut rec = Reconciler::new();
        let first = rec.reconcile_view(&mut m, demo).expect("first emission");
        rec.reconcile_view(&mut m, doc).expect("replacement");
        let fresh_doc = emit_scene(&mut m, doc).expect("fresh");
        assert_paint_equal(rec.log(), &fresh_doc);
        assert_eq!(rec.take_warnings(), Vec::<String>::new());
        let _ = first;
    }

    #[test]
    fn interleaved_children_are_accepted_and_emit_ordered_draw() {
        // ADR-0310/0312: a primitive after a child section is accepted, and
        // the containing section's Draw carries the child slot at its paint
        // position.
        let m = demo_machine();
        let mixed = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![]),
                rect(&m, 0.0, 0.0, 5.0, 5.0), // a primitive after a section
            ],
        );
        let msgs = emit_fresh(&m, &mixed).expect("interleaved tree emits");
        let root_draw = msgs
            .iter()
            .find_map(|msg| match msg {
                Message::Draw { section: 1, ops } => Some(ops.clone()),
                _ => None,
            })
            .expect("the root emits a Draw");
        assert_eq!(
            root_draw.len(),
            2,
            "child slot then primitive: {root_draw:?}"
        );
        assert!(
            matches!(root_draw[0], DrawOp::Child { index: 0 }),
            "the child section paints first: {root_draw:?}"
        );
        assert!(matches!(root_draw[1], DrawOp::Rect { .. }));
        assert_ordered_draw_slots(&msgs, 1, 1);
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &mixed).expect("first emission");
        assert_eq!(first, msgs, "static and incremental emission agree");
        assert_paint_equal(&first, &msgs);
    }

    #[test]
    fn interleaving_primitive_crosses_a_section_as_one_draw() {
        // ADR-0311: moving a primitive from before to after a child section
        // changes only the containing section's ordered paint pattern; the
        // child keeps its id and subtree, and the delta paints exactly what
        // a fresh emission of the final tree paints.
        let m = demo_machine();
        let before = tree(
            &m,
            vec![rect(&m, 0.0, 0.0, 5.0, 5.0), sub(&m, 4.0, 20.0, vec![])],
        );
        let after = tree(
            &m,
            vec![sub(&m, 4.0, 20.0, vec![]), rect(&m, 0.0, 0.0, 5.0, 5.0)],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &before).expect("first emission");
        let fresh_after = emit_fresh(&m, &after).expect("fresh emission");
        let delta = rec.reconcile(&m, &after).expect("crossing delta");
        assert_eq!(shape(&delta), vec![("draw", 1)]);
        assert!(matches!(
            &delta[0],
            Message::Draw { section: 1, ops }
                if matches!(ops.first(), Some(DrawOp::Child { index: 0 }))
        ));
        assert_paint_equal(&[first, delta].concat(), &fresh_after);
    }

    #[test]
    fn interleaving_pure_section_permutation_stays_a_reorder() {
        // ADR-0311: in an ordered section, child slots name indices into
        // Section.children — a pure section permutation needs ReorderChildren
        // alone, no Draw replacement.
        let m = demo_machine();
        let a = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![]),
                rect(&m, 0.0, 0.0, 5.0, 5.0),
                sub(&m, 50.0, 20.0, vec![]),
            ],
        );
        let b = tree(
            &m,
            vec![
                sub(&m, 50.0, 20.0, vec![]),
                rect(&m, 0.0, 0.0, 5.0, 5.0),
                sub(&m, 4.0, 20.0, vec![]),
            ],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh emission");
        let delta = rec.reconcile(&m, &b).expect("permutation delta");
        assert_eq!(shape(&delta), vec![("reorder", 1)]);
        assert_eq!(
            delta,
            vec![Message::ReorderChildren {
                parent: 1,
                order: vec![3, 2]
            }]
        );
        assert_paint_equal(&[first, delta].concat(), &fresh_b);
    }

    #[test]
    fn ordered_tree_delta_and_fresh_paint_identically() {
        // ADR-0097's equivalence over the ordered form: a mixed tree's first
        // emission plus a mixed mutation paints byte-identically to a fresh
        // emission, with no compositor warnings, and the incremental backing
        // store agrees with full paint.
        let m = demo_machine();
        let a = tree(
            &m,
            vec![
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "a")]),
                rect(&m, 0.0, 0.0, 10.0, 10.0),
            ],
        );
        let b = tree(
            &m,
            vec![
                rect(&m, 0.0, 0.0, 10.0, 10.0),
                sub(&m, 4.0, 20.0, vec![text(&m, 1.0, 1.0, "b")]),
            ],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &a).expect("first emission");
        let fresh_b = emit_fresh(&m, &b).expect("fresh emission");
        let delta = rec.reconcile(&m, &b).expect("delta");
        assert_paint_equal(&[first.clone(), delta.clone()].concat(), &fresh_b);
        assert_ordered_draw_slots(&[first.clone(), delta.clone()].concat(), 1, 1);
        // incremental paint (ADR-0097) agrees with full paint for the same log
        let canvas = crate::render::scene::Size::new(100.0, 80.0);
        let mut inc = Compositor::new();
        for msg in first.iter().chain(delta.iter()) {
            inc.apply(msg);
        }
        let full = inc.paint(canvas, GOLDEN_SCALE);
        let mut delta_comp = Compositor::new();
        for msg in &first {
            delta_comp.apply(msg);
        }
        delta_comp.paint_delta(canvas, GOLDEN_SCALE);
        for msg in &delta {
            delta_comp.apply(msg);
        }
        delta_comp.paint_delta(canvas, GOLDEN_SCALE);
        assert_eq!(delta_comp.backing(), Some(&full));
        assert_eq!(delta_comp.take_warnings(), Vec::<String>::new());
    }

    // -- inline styles (ADR-0163) ------------------------------------------

    /// A rect whose style slot carries a value of the caller's choosing: a
    /// stored style ref, or an inline props map.
    fn styled_rect(m: &Machine, x: f64, y: f64, w: f64, h: f64, style: Value) -> Value {
        Value::box_(
            ident_of(m, "ui.rect").expect("defined"),
            vec![props(
                m,
                vec![
                    (key(m, "ui.rect.position"), pos(m, x, y)),
                    (key(m, "ui.rect.size"), size(m, w, h)),
                    (key(m, "ui.rect.style"), style),
                ],
            )],
        )
    }

    /// Every style the log uploaded, in upload order.
    fn uploaded_styles(msgs: &[Message]) -> Vec<Style> {
        msgs.iter()
            .filter_map(|m| match m {
                Message::UploadStyle(_, s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_inline_style_and_its_entity_twin_paint_identically() {
        // the capability's whole claim: the inline spelling is the stored
        // spelling, same constructor, same defaults -- so the bytes match.
        // ui.style.selected is fill=tint and nothing else; the inline twin
        // says exactly that.
        let m = demo_machine();
        let stored = tree(
            &m,
            vec![styled_rect(
                &m,
                4.0,
                4.0,
                20.0,
                20.0,
                key(&m, "ui.style.selected"),
            )],
        );
        let inline = tree(
            &m,
            vec![styled_rect(
                &m,
                4.0,
                4.0,
                20.0,
                20.0,
                props(
                    &m,
                    vec![(key(&m, "ui.style.fill_color"), key(&m, "color.tint"))],
                ),
            )],
        );
        let a = emit_fresh(&m, &stored).expect("stored style emits");
        let b = emit_fresh(&m, &inline).expect("inline style emits");
        assert_eq!(
            uploaded_styles(&a),
            uploaded_styles(&b),
            "the twin decodes to the same style resource"
        );
        assert_eq!(
            paint_bytes(&a),
            paint_bytes(&b),
            "and paints the same pixels"
        );
    }

    #[test]
    fn identical_inline_contents_share_one_row() {
        let m = demo_machine();
        let style = || {
            props(
                &m,
                vec![
                    (key(&m, "ui.style.fill_color"), key(&m, "color.tint")),
                    (
                        key(&m, "ui.style.stroke_color"),
                        key(&m, "color.foreground"),
                    ),
                    (key(&m, "ui.style.stroke_width"), Value::float(1.0)),
                ],
            )
        };
        let t = tree(
            &m,
            vec![
                styled_rect(&m, 0.0, 0.0, 10.0, 10.0, style()),
                styled_rect(&m, 20.0, 0.0, 10.0, 10.0, style()),
            ],
        );
        let msgs = emit_fresh(&m, &t).expect("emits");
        assert_eq!(
            uploaded_styles(&msgs).len(),
            1,
            "one row for identical content"
        );
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let styles: Vec<Id> = comp
            .section_ops(1)
            .expect("the root's ops")
            .iter()
            .filter_map(|d| match d {
                DrawOp::Rect { style, .. } => Some(*style),
                _ => None,
            })
            .collect();
        assert_eq!(styles.len(), 2, "two rects draw");
        assert_eq!(styles[0], styles[1], "both ops name the one style id");
    }

    #[test]
    fn an_inline_content_change_redraws_and_the_stale_row_is_swept() {
        // ADR-0163's damage rule, honestly: an inline style has no identity to
        // hold onto, so changing its content is a different resource -- a fresh
        // id, an upload, and the section's op list re-emitted -- where an
        // edited style entity would re-upload in place.
        let m = demo_machine();
        let before = tree(
            &m,
            vec![styled_rect(
                &m,
                0.0,
                0.0,
                10.0,
                10.0,
                props(
                    &m,
                    vec![(key(&m, "ui.style.fill_color"), key(&m, "color.tint"))],
                ),
            )],
        );
        let after = tree(
            &m,
            vec![styled_rect(
                &m,
                0.0,
                0.0,
                10.0,
                10.0,
                props(
                    &m,
                    vec![(key(&m, "ui.style.fill_color"), key(&m, "color.tone"))],
                ),
            )],
        );
        let mut rec = Reconciler::new();
        let first = rec.reconcile(&m, &before).expect("first emission");
        let id_before = uploaded_styles(&first).len();
        assert_eq!(id_before, 1);
        let delta = rec.reconcile(&m, &after).expect("second emission");
        assert_eq!(shape(&delta), vec![("upload_style", 3), ("draw", 1)]);
        assert_eq!(rec.inline.len(), 1, "the stale row was swept");
        assert_paint_equal(rec.log(), &emit_fresh(&m, &after).expect("fresh"));
    }

    #[test]
    fn a_dropped_inline_style_sweeps_its_row() {
        let m = demo_machine();
        let styled = tree(
            &m,
            vec![styled_rect(
                &m,
                0.0,
                0.0,
                10.0,
                10.0,
                props(
                    &m,
                    vec![(key(&m, "ui.style.fill_color"), key(&m, "color.tint"))],
                ),
            )],
        );
        let plain = tree(&m, vec![]);
        let mut rec = Reconciler::new();
        rec.reconcile(&m, &styled).expect("first emission");
        assert_eq!(rec.inline.len(), 1);
        rec.reconcile(&m, &plain).expect("second emission");
        assert_eq!(rec.inline.len(), 0, "an unreferenced inline row is dropped");
        assert_paint_equal(rec.log(), &emit_fresh(&m, &plain).expect("fresh"));
    }

    #[test]
    fn an_unknown_inline_style_attr_is_named_against_the_legal_set() {
        // prop ignores unrecognized keys by design, so the inline path checks
        // the family's declared attr set -- silently vanishing is worse than a
        // loud decode error.
        let m = demo_machine();
        let bad = tree(
            &m,
            vec![styled_rect(
                &m,
                0.0,
                0.0,
                10.0,
                10.0,
                props(
                    &m,
                    vec![
                        (key(&m, "ui.style.fill_color"), key(&m, "color.tint")),
                        (key(&m, "ui.text.position"), pos(&m, 0.0, 0.0)),
                    ],
                ),
            )],
        );
        let mut rec = Reconciler::new();
        // a recorded attr of another family names itself
        let err = rec.reconcile(&m, &bad).expect_err("foreign key rejected");
        assert!(err.contains("ui.rect.style: inline style carries"), "{err}");
        assert!(err.contains("unknown attr ui.text.position"), "{err}");
        assert!(err.contains("legal keys are"), "{err}");
        assert!(err.contains("ui.style.fill_color"), "{err}");
        assert!(rec.log().is_empty(), "nothing was emitted");
        // a typo is an unrecorded name -- the derived id has no db.ident, so
        // the message says so rather than inventing a name
        let typo = tree(
            &m,
            vec![styled_rect(
                &m,
                0.0,
                0.0,
                10.0,
                10.0,
                Value::map(
                    vec![
                        (key(&m, "ui.style.fill_color"), Some(key(&m, "color.tint"))),
                        (
                            Value::box_(crate::idents::id("ui.style.fill_colour"), vec![]),
                            Some(key(&m, "color.tint")),
                        ),
                    ]
                    .into_iter()
                    .fold(im::OrdMap::new(), |acc, (k, v)| acc.update(k, v)),
                ),
            )],
        );
        let err = rec.reconcile(&m, &typo).expect_err("typo rejected");
        assert!(err.contains("no db.ident record"), "{err}");
    }

    /// Mints a morph presenting the `color` view over `v`, and reconciles it
    /// once — the color swatch is the inline-style path's real consumer, so
    /// this pins what the view emits and what the resource keeps symbolic.
    fn color_swatch(m: &mut Machine, v: &str) -> Vec<Message> {
        let goal = format!(
            "test.screen(s, b, 200.0, 100.0), uuid.now(mm), \
             db.transact(_, [[mm, ui.morph.view(), color()], \
             [mm, ui.morph.position(), point(0.0, 0.0)], \
             [mm, ui.morph.size(), size(40.0, 24.0)], \
             [mm, ui.morph.parent(), b], \
             [mm, ui.morph.value(), {v}]])"
        );
        let morph = solve_goal(m, &goal, "mm")
            .ref_id()
            .expect("a morph entity ref");
        Reconciler::new()
            .reconcile_view(m, morph)
            .expect("the color view renders")
    }

    /// The one rect style a swatch emission uploaded.
    fn swatch_style(msgs: &[Message]) -> crate::render::scene::RectStyle {
        let styles = uploaded_styles(msgs);
        match styles.as_slice() {
            [Style::Rect(rs)] => rs.clone(),
            other => panic!("expected one rect style, got {other:?}"),
        }
    }

    #[test]
    fn the_color_view_keeps_theme_slots_symbolic_and_borders_every_swatch() {
        // a symbolic slot stays symbolic in the resource: resolution is the
        // compositor's, at draw time, so a theme switch recolors the swatch
        let mut m = demo_machine();
        let msgs = color_swatch(&mut m, "color.tint()");
        let rs = swatch_style(&msgs);
        assert_eq!(rs.fill_color, Some(Color::Tint), "the slot stays a slot");
        assert_eq!(rs.stroke_color, Some(Color::Foreground), "the border");
        assert_eq!(rs.stroke_width, Some(1.0), "one logical pixel");
        // a literal rgba is a value too -- the first real-render producer of
        // one, with no stored style entity behind it
        let msgs = color_swatch(&mut m, "color.rgba(20, 40, 60, 1.0)");
        let rs = swatch_style(&msgs);
        assert_eq!(rs.fill_color, Some(Color::Rgba(Rgba::new(20, 40, 60, 1.0))));
        // transparent still carries the border, so the swatch is not nothing
        let msgs = color_swatch(&mut m, "color.transparent()");
        let rs = swatch_style(&msgs);
        assert_eq!(rs.fill_color, Some(Color::Transparent));
        assert_eq!(rs.stroke_color, Some(Color::Foreground));
    }

    #[test]
    fn a_non_color_value_degrades_to_the_empty_card() {
        let mut m = demo_machine();
        let msgs = color_swatch(&mut m, "7");
        let rs = swatch_style(&msgs);
        assert_eq!(rs.fill_color, Some(Color::Background), "the card backdrop");
        assert_eq!(rs.stroke_color, None, "no border on the empty card");
    }

    #[test]
    fn a_keyless_inline_style_attr_is_rejected() {
        let m = demo_machine();
        let bad = tree(
            &m,
            vec![styled_rect(
                &m,
                0.0,
                0.0,
                10.0,
                10.0,
                Value::map(
                    vec![key(&m, "ui.style.fill_color")]
                        .into_iter()
                        .fold(im::OrdMap::new(), |acc, k| acc.update(k, None)),
                ),
            )],
        );
        let err = Reconciler::new()
            .reconcile(&m, &bad)
            .expect_err("a missing value is rejected");
        assert!(err.contains("ui.style.fill_color"), "{err}");
        assert!(err.contains("carries no value"), "{err}");
    }
}
