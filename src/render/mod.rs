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
//! inset stroke geometry (module [`raster`] docs).
//!
//! Deliberately out of scope here, with their owners:
//! - events back to Mentaculus — the capture-set vocabulary is 7.4 (the
//!   scene type already carries capture sets, unconsumed);
//! - view execution (who *emits* these messages from view code) — 7.3;
//! - transport and wire format — ADR-0001, undecided;
//! - the real browser's pixels — this module is the conformance target the
//!   browser checks against (7.6 golden tests).
//!
//! Nothing under `render/` depends on the interpreter: it consumes protocol
//! messages exactly as the future JS compositor will.

pub mod font;
mod font_data;
pub mod raster;
pub mod scene;

pub use raster::{Framebuffer, Painter};
pub use scene::{DrawOp, Id, Image, Message, Pattern, Point, Section, Size, Style, Theme};
use std::collections::{HashMap, HashSet};

/// The uploaded shared resources a scene references by id.
#[derive(Default, Debug)]
pub struct Resources {
    styles: HashMap<Id, Style>,
    patterns: HashMap<Id, Pattern>,
    images: HashMap<Id, Image>,
}

impl Resources {
    pub fn style(&self, id: Id) -> Option<&Style> {
        self.styles.get(&id)
    }

    pub fn pattern(&self, id: Id) -> Option<Pattern> {
        self.patterns.get(&id).cloned()
    }

    pub fn image(&self, id: Id) -> Option<Image> {
        self.images.get(&id).cloned()
    }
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
            }
            Message::UploadPattern(id, pattern) => {
                self.resources.patterns.insert(*id, pattern.clone());
            }
            Message::UploadImage(id, image) => {
                self.resources.images.insert(*id, image.clone());
            }
            Message::SetTheme(theme) => self.theme = Some(*theme),
            Message::UpsertSection(section) => {
                if self.sections.insert(section.id, section.clone()).is_none() {
                    self.order.push(section.id);
                }
            }
            Message::DeleteSection(id) => {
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
                // surviving sections lose their references to deleted ids —
                // the subtree was re-emitted wholesale, so dangling
                // references to it are stale cache state, not content
                for section in self.sections.values_mut() {
                    section.children.retain(|c| !subtree.contains(c));
                }
            }
            Message::ReorderChildren { parent, order } => {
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

    #[cfg(test)]
    /// The current theme (the global selection mechanism is DESIGN.md #28).
    pub fn theme(&self) -> Option<Theme> {
        self.theme
    }

    /// Paints the scene into a fresh `canvas` (logical pixels) at `scale`
    /// device pixels per logical pixel. Roots paint in insertion order;
    /// children in list order, each on top of the last (the painter's
    /// algorithm), translated by their section chain and clipped to every
    /// section bound on the way down (ADR-0010 decision 2).
    pub fn paint(&mut self, canvas: Size, scale: u32) -> Framebuffer {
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
        let mut visited = HashSet::new();
        for id in roots {
            self.paint_section(&mut fb, id, Point::default(), clip, scale, &mut visited);
        }
        fb
    }

    fn paint_section(
        &mut self,
        fb: &mut Framebuffer,
        id: Id,
        origin: Point,
        clip: raster::PlaneRect,
        scale: u32,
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
        let clip = raster::PlaneRect {
            x0: clip.x0.max(bounds.x0),
            y0: clip.y0.max(bounds.y0),
            x1: clip.x1.min(bounds.x1),
            y1: clip.y1.min(bounds.y1),
        };
        {
            let ops = self.ops.get(&id).cloned().unwrap_or_default();
            let mut painter = Painter {
                fb,
                scale,
                origin: pos,
                clip,
                theme: self.theme,
                warnings: &mut self.warnings,
            };
            for op in &ops {
                painter.draw(op, &self.resources);
            }
        }
        for child in &section.children {
            self.paint_section(fb, *child, pos, clip, scale, visited);
        }
    }
}

/// The demo scene: one retro card exercising every primitive — theme slots,
/// inset-stroked rounded rect, rule line, the glossary's worked-example
/// outset line, wrapped text through the protocol wrap rule, a classic-Mac
/// 50% pattern fill, and an image — plus a nested clipped section.
pub fn demo_scene() -> Vec<Message> {
    use scene::*;
    let card = 1;
    let content = 2;
    let mut log = vec![
        Message::SetTheme(Theme::classic()),
        Message::UploadStyle(
            10,
            Style::Rect(RectStyle {
                fill_color: Some(Color::Background),
                stroke_color: Some(Color::Tone),
                stroke_width: Some(2.0),
                corner_radius: Some((6.0, 6.0)),
                ..Default::default()
            }),
        ),
        Message::UploadStyle(
            11,
            Style::Text(TextStyle {
                font_face: "harness".into(),
                font_size: 8.0,
                font_style: vec![],
                text_color: Color::Foreground,
            }),
        ),
        Message::UploadStyle(
            12,
            Style::Line(LineStyle {
                stroke_color: Some(Color::Tone),
                stroke_width: Some(2.0),
                stroke_pattern: None,
            }),
        ),
        Message::UploadStyle(
            13,
            Style::Line(LineStyle {
                stroke_color: Some(Color::Foreground),
                stroke_width: Some(3.0),
                stroke_pattern: None,
            }),
        ),
        Message::UploadStyle(
            14,
            Style::Rect(RectStyle {
                fill_color: Some(Color::Tint),
                fill_pattern: Some(15),
                stroke_color: Some(Color::Foreground),
                stroke_width: Some(1.0),
                ..Default::default()
            }),
        ),
        // the classic Mac 50% gray: alternating bits, 8×8
        Message::UploadPattern(
            15,
            Pattern::from_bits(
                8,
                &(0..64)
                    .map(|i| (i / 8 + i % 8) % 2 == 1)
                    .collect::<Vec<_>>(),
            ),
        ),
        Message::UploadImage(16, gradient_image()),
        Message::UpsertSection(Section {
            id: 100,
            position: Point::new(0.0, 0.0),
            size: Size::new(160.0, 110.0),
            capture: vec![],
            children: vec![card],
        }),
        Message::UpsertSection(Section {
            id: card,
            position: Point::new(12.0, 10.0),
            size: Size::new(136.0, 90.0),
            capture: vec!["click".into()],
            children: vec![content],
        }),
        Message::UpsertSection(Section {
            id: content,
            position: Point::new(8.0, 8.0),
            size: Size::new(120.0, 72.0),
            capture: vec![],
            children: vec![],
        }),
    ];
    let body = "Mentaculus sends; the screen obeys.";
    let wrap_width = 112.0;
    let metrics = font::bundled_metrics("harness", 8.0);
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
            position: Point::new(4.0, 30.0 + i as f64 * metrics.cell_height),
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

/// An 8×6 RGBA gradient for the demo (provisional image encoding, DESIGN.md
/// #26).
fn gradient_image() -> Image {
    let (w, h) = (8u32, 6u32);
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            pixels.extend_from_slice(&[
                (x * 255 / (w - 1)) as u8,
                75,
                130 + (y * 100 / (h - 1)) as u8,
                255,
            ]);
        }
    }
    Image {
        width: w,
        height: h,
        pixels,
    }
}

/// Paints [`demo_scene`] and writes a BMP — the `render-demo` subcommand, so
/// the harness's output is directly eyeballable.
pub fn render_demo(path: &str) -> Result<(), String> {
    let mut comp = Compositor::new();
    let log = demo_scene();
    comp.apply_log(&log);
    let fb = comp.paint(Size::new(160.0, 110.0), 4);
    let warnings = comp.take_warnings();
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    std::fs::write(path, fb.to_bmp(Theme::classic().background))
        .map_err(|e| format!("writing {path}: {e}"))?;
    println!(
        "wrote {path} ({}×{} device px, {} messages)",
        fb.width,
        fb.height,
        log.len()
    );
    Ok(())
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
            }),
        ];
        let mut comp = Compositor::new();
        comp.apply_log(&log);
        (comp, log)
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
    fn reorder_flips_z_order() {
        let (mut comp, _) = setup(20.0);
        comp.apply(&Message::UpsertSection(Section {
            id: SCREEN,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![CARD, BADGE],
        }));
        comp.apply(&Message::UpsertSection(Section {
            id: CARD,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![],
        }));
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(0.0, 0.0),
            size: Size::new(20.0, 20.0),
            capture: vec![],
            children: vec![],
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
        }));
        comp.apply(&Message::UpsertSection(Section {
            id: BADGE,
            position: Point::new(0.0, 0.0),
            size: Size::new(10.0, 10.0),
            capture: vec![],
            children: vec![],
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

    #[test]
    fn delta_messages_converge_to_the_one_shot_scene() {
        // Building the demo scene in one shot vs. arriving via replace +
        // reorder deltas must paint identically.
        let log = demo_scene();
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
        let log = demo_scene();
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
    fn demo_scene_paints_clean() {
        let mut comp = Compositor::new();
        comp.apply_log(&demo_scene());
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
}
