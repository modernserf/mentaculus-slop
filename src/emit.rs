//! The display-server seam — the Mentaculus side of ADR-0010: an element
//! tree (a view's solution value) is emitted as protocol messages, which the
//! reference compositor ([`crate::render`]) paints. This is the translation
//! the real display server performs; it is also the static half of the view
//! runtime (7.3's reconciler assigns these same ids by tree position and
//! diffs against the previous emission).
//!
//! The demo scene lives in `docs/glossary.mnt` as a *view*: the
//! `demo.scene(out)` clause's solution is one nested element value —
//! `ui.section(props, children)` per ADR-0036's per-arity shapes, props
//! maps keyed by property attrs (`ui.section.position() => ui.position(...)`),
//! children in painter's order. Shared resources (styles, patterns, themes,
//! images) stay entities, referenced by ref from the tree; the element
//! themselves are values, never stored per-element.
//!
//! The manifest is the `test.screenshot(scene, file_path)` clauses: one
//! clause per golden screenshot, solved here through the ordinary dispatch
//! path (builtins → session → the DB-resident ordered search), never
//! re-implemented. For each solution the runner solves the named view,
//! emits the tree, paints at the pinned golden scale, and byte-compares
//! against the tracked file under `docs/screenshots/`.
//!
//! Ids cross the seam by translation, not identity: the element tree is
//! anonymous (values have no identity), so the emitter assigns sequential
//! protocol ids in walk order — root first — exactly the reconciler's
//! tree-position rule. A given emission is fully determined by the tree.
//!
//! One authoring constraint, checked at emission: within one section's
//! children, primitives must precede child sections. The harness paints a
//! section's own draws before its child sections, so the constraint is what
//! makes the children list's painter's order exact; interleaved draws are a
//! compositor refinement (7.3's territory).
//!
//! Churn discipline (the screenshot-suite failure mode): goldens are few,
//! updates are explicit (`render-demo --bless`), failures write the actual
//! bytes to target/screenshots/ and say where, and the renderer is
//! bit-deterministic — pure IEEE arithmetic, integer pattern ops, a
//! checked-in font — so a diff always means a real change.

use crate::interp::machine::Machine;
use crate::interp::printer;
use crate::render::Compositor;
use crate::render::scene::{
    Color, DrawOp, Image, LineStyle, Message, Pattern, Point, RectStyle, Rgba, Section, Size,
    Style, TextStyle, Theme,
};
use crate::value::Value;
use std::collections::{HashMap, HashSet};

/// Device pixels per logical pixel for the tracked goldens. Pinned here (not
/// in the manifest) so a golden is a pure function of the scene; bumping it
/// re-blesss every golden.
pub const GOLDEN_SCALE: u32 = 2;

/// Device pixels per logical pixel for `render-demo`'s eyeball output —
/// prettier than the golden, never compared.
pub const EYEBALL_SCALE: u32 = 4;

/// The manifest predicate, solved as an ordinary goal through dispatch.
const MANIFEST_GOAL: &str = "test.screenshot(scene, file_path)";

/// One manifest solution: the scene view (an entity whose clause's solution
/// is the element tree) and the repository-relative path its rendered bytes
/// are blessed at.
pub struct Golden {
    pub scene: uuid::Uuid,
    pub path: String,
}

/// Loads the real glossary and solves the manifest through the ordinary
/// dispatch path (builtins → session → DB-resident ordered search, ADR-0048).
pub fn manifest(m: &mut Machine) -> Result<Vec<Golden>, String> {
    let items = crate::parser::parse_top(MANIFEST_GOAL)
        .map_err(|e| format!("manifest goal does not parse: {e:?}"))?;
    let (predicate, named) = crate::interp::lower::lower(&items, &mut m.idents)
        .map_err(|e| format!("manifest goal does not lower: {e}"))?;
    let mut goldens = Vec::new();
    let mut sols = m.ask(predicate, named);
    loop {
        match sols.next() {
            Some(Ok(sol)) => {
                let mut scene = None;
                let mut path = None;
                for (name, v) in &sol.bindings {
                    if name == "scene" {
                        scene = Some(v.clone());
                    }
                    if name == "file_path" {
                        path = Some(v.clone());
                    }
                }
                let scene = scene.ok_or("manifest solution binds no scene")?;
                let path = path.ok_or("manifest solution binds no file_path")?;
                let (id, items) = scene
                    .resolve_box()
                    .map_err(|_| "manifest scene is not a view ref (a 0-item box)")?;
                if !items.is_empty() {
                    return Err("manifest scene ref carries items".into());
                }
                let p = path
                    .resolve_string()
                    .map_err(|_| "manifest file_path is not a string")?
                    .to_string();
                goldens.push(Golden { scene: id, path: p });
            }
            Some(Err(v)) => {
                let detail = printer::render(&v, sols.idents());
                return Err(format!("manifest goal threw: {detail}"));
            }
            None => break,
        }
    }
    if goldens.is_empty() {
        return Err("test.screenshot has no solutions — the manifest is empty".into());
    }
    Ok(goldens)
}

/// Solves the named view through dispatch and returns its first solution —
/// the element tree. The view's name renders through the printer's
/// canonical form (ADR-0030(7)) so stropped names still parse as goals.
fn solve_scene(m: &mut Machine, view: uuid::Uuid) -> Result<Value, String> {
    let name = m
        .idents
        .name(&view)
        .ok_or_else(|| format!("scene ref {view} names no entity"))?
        .to_string();
    let canonical = printer::render_ident_name(&name).unwrap_or_else(|| name.clone());
    let goal = format!("{canonical}(scene_tree)");
    let items = crate::parser::parse_top(&goal)
        .map_err(|e| format!("scene goal `{goal}` does not parse: {e:?}"))?;
    let (predicate, named) = crate::interp::lower::lower(&items, &mut m.idents)
        .map_err(|e| format!("scene goal `{goal}` does not lower: {e}"))?;
    let mut first = None;
    let mut sols = m.ask(predicate, named);
    loop {
        match sols.next() {
            Some(Ok(sol)) => {
                if first.is_none() {
                    for (n, v) in &sol.bindings {
                        if n == "scene_tree" {
                            first = Some(v.clone());
                        }
                    }
                }
            }
            Some(Err(v)) => {
                let detail = printer::render(&v, sols.idents());
                return Err(format!("scene goal `{goal}` threw: {detail}"));
            }
            None => break,
        }
    }
    first.ok_or_else(|| format!("the scene view `{name}` has no solutions"))
}

// ---------------------------------------------------------------------------
// entity reads (shared resources stay entities)

fn ident_of(m: &Machine, name: &str) -> Result<uuid::Uuid, String> {
    m.checkout
        .entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string()))
        .first()
        .copied()
        .ok_or_else(|| format!("no db.ident record for {name:?} — the glossary must define it"))
}

fn one(
    m: &Machine,
    entity: uuid::Uuid,
    attr: uuid::Uuid,
    what: &str,
) -> Result<Option<Value>, String> {
    let mut it = m.checkout.datoms(Some(entity), Some(attr), None);
    match (it.next(), it.next()) {
        (Some(d), None) => Ok(Some(d.value)),
        (None, _) => Ok(None),
        _ => Err(format!("{what}: expected one value, found several")),
    }
}

fn require(m: &Machine, entity: uuid::Uuid, attr: &str, what: &str) -> Result<Value, String> {
    one(m, entity, ident_of(m, attr)?, what)?
        .ok_or_else(|| format!("{what}: entity {entity} has no {attr}"))
}

fn box_parts(v: &Value) -> Result<(uuid::Uuid, Vec<Value>), String> {
    let (id, items) = v
        .resolve_box()
        .map_err(|_| format!("expected a box, found {}", v.type_name()))?;
    Ok((id, items.into_iter().collect()))
}

/// A reference value: a 0-item box naming an entity.
fn ref_id(v: &Value, what: &str) -> Result<uuid::Uuid, String> {
    let (id, items) = box_parts(v)?;
    if !items.is_empty() {
        return Err(format!("{what}: reference carries items"));
    }
    Ok(id)
}

fn float_of(v: &Value, what: &str) -> Result<f64, String> {
    v.resolve_float()
        .map_err(|_| format!("{what}: expected a float"))
}

fn int_of(v: &Value, what: &str) -> Result<i64, String> {
    v.resolve_int()
        .map_err(|_| format!("{what}: expected an int"))
}

fn string_of(v: &Value, what: &str) -> Result<String, String> {
    v.resolve_string()
        .map_err(|_| format!("{what}: expected a string"))
        .map(str::to_string)
}

/// A `ui.position`/`ui.size`-shaped value: a 2-item box of floats.
fn pair_of(m: &Machine, v: &Value, head: &str, what: &str) -> Result<[f64; 2], String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, head)? || items.len() != 2 {
        return Err(format!("{what}: expected a {head} with two items"));
    }
    Ok([float_of(&items[0], what)?, float_of(&items[1], what)?])
}

fn point_of(m: &Machine, v: &Value, what: &str) -> Result<Point, String> {
    let [x, y] = pair_of(m, v, "ui.position", what)?;
    Ok(Point::new(x, y))
}

fn size_of(m: &Machine, v: &Value, what: &str) -> Result<Size, String> {
    let [w, h] = pair_of(m, v, "ui.size", what)?;
    Ok(Size::new(w, h))
}

/// A plain two-int list (`[width, height]`) — `pattern.size`, `image.size`.
fn ints2(v: &Value, what: &str) -> Result<[i64; 2], String> {
    let (id, items) = box_parts(v)?;
    if id != crate::idents::LIST || items.len() != 2 {
        return Err(format!("{what}: expected a two-item list"));
    }
    Ok([int_of(&items[0], what)?, int_of(&items[1], what)?])
}

/// A plain two-float list (`[rx, ry]`) — `ui.style.corner_radius`.
fn floats2(v: &Value, what: &str) -> Result<[f64; 2], String> {
    let (id, items) = box_parts(v)?;
    if id != crate::idents::LIST || items.len() != 2 {
        return Err(format!("{what}: expected a two-item list"));
    }
    Ok([float_of(&items[0], what)?, float_of(&items[1], what)?])
}

fn list_of(v: &Value, what: &str) -> Result<Vec<Value>, String> {
    let (id, items) = box_parts(v)?;
    if id != crate::idents::LIST {
        return Err(format!("{what}: expected a list"));
    }
    Ok(items)
}

/// A `color` value (ADR-0002): `color.rgba(...)`, `color.transparent()`, or
/// a theme slot selector.
fn color_of(m: &Machine, v: &Value) -> Result<Color, String> {
    let (id, items) = box_parts(v)?;
    let is = |name: &str| ident_of(m, name) == Ok(id);
    if is("color.rgba") {
        if items.len() != 4 {
            return Err("color.rgba needs four items".into());
        }
        let r = int_of(&items[0], "color.rgba")? as u8;
        let g = int_of(&items[1], "color.rgba")? as u8;
        let b = int_of(&items[2], "color.rgba")? as u8;
        let a = float_of(&items[3], "color.rgba")?;
        Ok(Color::Rgba(Rgba::new(r, g, b, a)))
    } else if is("color.transparent") {
        Ok(Color::Transparent)
    } else if is("color.background") {
        Ok(Color::Background)
    } else if is("color.tint") {
        Ok(Color::Tint)
    } else if is("color.tone") {
        Ok(Color::Tone)
    } else if is("color.foreground") {
        Ok(Color::Foreground)
    } else {
        Err("not a color value: unknown box head".into())
    }
}

// ---------------------------------------------------------------------------
// the emitter: element values → protocol messages

/// A props map: property attr refs (`ui.section.position()`) as keys, each
/// carrying its value.
fn prop(
    m: &Machine,
    props: &im::OrdMap<Value, Option<Value>>,
    name: &str,
) -> Result<Option<Value>, String> {
    let key = ident_of(m, name)?;
    for (k, v) in props.iter() {
        let (head, items) = box_parts(k)?;
        if !items.is_empty() {
            return Err(format!(
                "props contain a key that is not a property ref — write property() => value"
            ));
        }
        if head == key {
            return match v {
                Some(v) => Ok(Some(v.clone())),
                None => Err(format!(
                    "{name}: prop key without a value — write {name}() => value"
                )),
            };
        }
    }
    Ok(None)
}

fn require_prop(
    m: &Machine,
    props: &im::OrdMap<Value, Option<Value>>,
    name: &str,
) -> Result<Value, String> {
    prop(m, props, name)?.ok_or_else(|| format!("missing required prop {name}()"))
}

struct Emitter<'a> {
    m: &'a Machine,
    msgs: Vec<Message>,
    /// Resource uploads already emitted, by protocol id.
    seen: HashSet<u64>,
    /// Shared-resource entity id → protocol id, assigned on first reference.
    ids: HashMap<uuid::Uuid, u64>,
    /// The next protocol id. Sections take theirs at entry (pre-order, root
    /// first — the reconciler's tree-position rule).
    next_id: u64,
    /// Sections on the walk stack, by protocol id — the cycle guard (a value
    /// tree cannot cycle, but emit_section is re-entrant on shared values).
    walking: HashSet<u64>,
}

impl<'a> Emitter<'a> {
    fn upload_pattern(&mut self, db: uuid::Uuid) -> Result<u64, String> {
        let id = match self.ids.get(&db) {
            Some(&id) => return Ok(id),
            None => {
                let id = self.next_id;
                self.next_id += 1;
                self.ids.insert(db, id);
                id
            }
        };
        let m = self.m;
        let [w, h] = ints2(&require(m, db, "pattern.size", "pattern")?, "pattern size")?;
        if w != h || w <= 0 {
            return Err(format!(
                "pattern grid must be square and positive, got {w}×{h}"
            ));
        }
        let data = require(m, db, "pattern.data", "pattern")?
            .resolve_bytes()
            .map_err(|_| "pattern data must be bytes")?
            .to_vec();
        self.msgs.push(Message::UploadPattern(
            id,
            Pattern {
                size: w as u32,
                data,
            },
        ));
        Ok(id)
    }

    fn upload_image(&mut self, db: uuid::Uuid) -> Result<u64, String> {
        let id = match self.ids.get(&db) {
            Some(&id) => return Ok(id),
            None => {
                let id = self.next_id;
                self.next_id += 1;
                self.ids.insert(db, id);
                id
            }
        };
        let m = self.m;
        let [width, height] = ints2(&require(m, db, "image.size", "image")?, "image size")?;
        let width = width as u32;
        let height = height as u32;
        let pixels = require(m, db, "image.data", "image")?
            .resolve_bytes()
            .map_err(|_| "image data must be bytes")?
            .to_vec();
        let need = width as usize * height as usize * 4;
        if pixels.len() != need {
            return Err(format!(
                "image data is {} bytes, expected {need} ({width}×{height} RGBA8)",
                pixels.len()
            ));
        }
        self.msgs.push(Message::UploadImage(
            id,
            Image {
                width,
                height,
                pixels,
            },
        ));
        Ok(id)
    }

    fn opt_color(&self, db: uuid::Uuid, attr: &str) -> Result<Option<Color>, String> {
        match one(self.m, db, ident_of(self.m, attr)?, attr)? {
            Some(v) => Ok(Some(color_of(self.m, &v)?)),
            None => Ok(None),
        }
    }

    fn opt_pattern(&mut self, db: uuid::Uuid, attr: &str) -> Result<Option<u64>, String> {
        match one(self.m, db, ident_of(self.m, attr)?, attr)? {
            Some(v) => {
                let pid = ref_id(&v, attr)?;
                let id = self.upload_pattern(pid)?;
                Ok(Some(id))
            }
            None => Ok(None),
        }
    }

    fn opt_width(&self, db: uuid::Uuid, attr: &str) -> Result<Option<f64>, String> {
        match one(self.m, db, ident_of(self.m, attr)?, attr)? {
            Some(v) => Ok(Some(float_of(&v, attr)?)),
            None => Ok(None),
        }
    }

    fn upload_style(&mut self, db: uuid::Uuid) -> Result<u64, String> {
        let id = match self.ids.get(&db) {
            Some(&id) => return Ok(id),
            None => {
                let id = self.next_id;
                self.next_id += 1;
                self.ids.insert(db, id);
                id
            }
        };
        let m = self.m;
        let schema_kind = |wanted: &[&str]| -> Result<Option<String>, String> {
            for d in m
                .checkout
                .datoms(Some(db), Some(crate::idents::DB_SCHEMA), None)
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
        let kind = schema_kind(&["ui.text.style", "ui.line.style", "ui.rect.style"])?
            .ok_or_else(|| format!("style entity {db} declares no ui.*.style schema"))?;
        let style = match kind.as_str() {
            "ui.text.style" => Style::Text(TextStyle {
                font_face: match one(m, db, ident_of(m, "ui.style.font_face")?, "font face")? {
                    Some(v) => string_of(&v, "ui.style.font_face")?,
                    None => "harness".into(),
                },
                font_size: self.opt_width(db, "ui.style.font_size")?.unwrap_or(8.0),
                // the flags' representation is open (DESIGN.md #23); the
                // bundled face ignores them anyway
                font_style: Vec::new(),
                text_color: self
                    .opt_color(db, "ui.style.text_color")?
                    .unwrap_or(Color::Foreground),
            }),
            "ui.line.style" => Style::Line(LineStyle {
                stroke_color: self.opt_color(db, "ui.style.stroke_color")?,
                stroke_width: self.opt_width(db, "ui.style.stroke_width")?,
                stroke_pattern: self.opt_pattern(db, "ui.style.stroke_pattern")?,
            }),
            _ => {
                let fill_pattern = self.opt_pattern(db, "ui.style.fill_pattern")?;
                Style::Rect(RectStyle {
                    stroke_color: self.opt_color(db, "ui.style.stroke_color")?,
                    stroke_width: self.opt_width(db, "ui.style.stroke_width")?,
                    stroke_pattern: self.opt_pattern(db, "ui.style.stroke_pattern")?,
                    fill_color: self.opt_color(db, "ui.style.fill_color")?,
                    fill_pattern,
                    corner_radius: match one(
                        m,
                        db,
                        ident_of(m, "ui.style.corner_radius")?,
                        "corner radius",
                    )? {
                        Some(v) => {
                            let [rx, ry] = floats2(&v, "corner radius")?;
                            Some((rx, ry))
                        }
                        None => None,
                    },
                })
            }
        };
        self.msgs.push(Message::UploadStyle(id, style));
        Ok(id)
    }

    fn theme_of(&self, db: uuid::Uuid) -> Result<Theme, String> {
        let slot = |name: &str| -> Result<Rgba, String> {
            let v = require(self.m, db, name, "theme")?;
            match color_of(self.m, &v)? {
                Color::Rgba(c) => Ok(c),
                _ => Err(format!(
                    "{name}: theme slots must be color.rgba values (ADR-0002: no slot→slot nesting)"
                )),
            }
        };
        Ok(Theme {
            background: slot("color.background")?,
            tint: slot("color.tint")?,
            tone: slot("color.tone")?,
            foreground: slot("color.foreground")?,
        })
    }

    /// A style prop value (`demo.style.card()`) → upload + protocol id.
    fn style_prop(&mut self, v: &Value, what: &str) -> Result<u64, String> {
        let db = ref_id(v, what)?;
        self.upload_style(db)
    }

    fn emit_op(&mut self, v: &Value) -> Result<DrawOp, String> {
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
                &require_prop(m, &props, "ui.text.position")?,
                "ui.text.position",
            )?;
            let style =
                self.style_prop(&require_prop(m, &props, "ui.text.style")?, "ui.text.style")?;
            let text = string_of(&items[1], "ui.text string")?;
            Ok(DrawOp::Text {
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
                self.style_prop(&require_prop(m, &props, "ui.line.style")?, "ui.line.style")?;
            Ok(DrawOp::Line { from, to, style })
        } else if is("ui.rect") {
            if items.len() != 1 {
                return Err("ui.rect takes (props)".into());
            }
            let props = props(&items)?;
            let position = point_of(
                m,
                &require_prop(m, &props, "ui.rect.position")?,
                "ui.rect.position",
            )?;
            let size = size_of(m, &require_prop(m, &props, "ui.rect.size")?, "ui.rect.size")?;
            let style =
                self.style_prop(&require_prop(m, &props, "ui.rect.style")?, "ui.rect.style")?;
            Ok(DrawOp::Rect {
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
                &require_prop(m, &props, "ui.image.position")?,
                "ui.image.position",
            )?;
            let idb = ref_id(
                &require_prop(m, &props, "ui.image.image")?,
                "ui.image.image",
            )?;
            let image = self.upload_image(idb)?;
            Ok(DrawOp::Image { position, image })
        } else {
            Err(format!(
                "children must be ui.section or ui.primitive members; unknown element head {head}"
            ))
        }
    }

    fn is_section(&self, v: &Value) -> Result<bool, String> {
        let (head, _) = box_parts(v)?;
        Ok(ident_of(self.m, "ui.section")? == head)
    }

    fn emit_section(&mut self, v: &Value, id: u64, is_root: bool) -> Result<(), String> {
        if !self.walking.insert(id) {
            return Err(format!("section {id} re-entered"));
        }
        let m = self.m;
        let (head, items) = box_parts(v)?;
        if ident_of(m, "ui.section")? != head {
            return Err("the scene root must be a ui.section".into());
        }
        if items.len() != 2 {
            return Err("ui.section takes (props, children)".into());
        }
        let props = items[0]
            .resolve_map()
            .map_err(|_| "ui.section props must be a map".to_string())?;
        let children = list_of(&items[1], "ui.section children")?;
        let position = point_of(
            m,
            &require_prop(m, &props, "ui.section.position")?,
            "ui.section.position",
        )?;
        let size = size_of(
            m,
            &require_prop(m, &props, "ui.section.size")?,
            "ui.section.size",
        )?;
        if !is_root && prop(m, &props, "ui.section.theme")?.is_some() {
            return Err("ui.section.theme is only honored on the scene root".into());
        }

        // pre-assign child-section ids so the parent's UpsertSection carries
        // them (pre-order: root first, children in list order)
        let mut child_ids: Vec<Option<u64>> = Vec::new();
        for c in &children {
            if self.is_section(c)? {
                let cid = self.next_id;
                self.next_id += 1;
                child_ids.push(Some(cid));
            } else {
                child_ids.push(None);
            }
        }
        self.msgs.push(Message::UpsertSection(Section {
            id,
            position,
            size,
            capture: Vec::new(), // the capture-set vocabulary is open (DESIGN.md #12/#39)
            children: child_ids.iter().filter_map(|c| *c).collect(),
        }));

        // one walk in list order: primitives accumulate into this section's
        // draws; child sections recurse. A primitive after a section child
        // would paint under it despite its later list position — rejected.
        let mut ops: Vec<DrawOp> = Vec::new();
        let mut saw_section = false;
        for (c, cid) in children.iter().zip(&child_ids) {
            if let Some(cid) = cid {
                saw_section = true;
                self.emit_section(c, *cid, false)?;
            } else {
                if saw_section {
                    return Err(
                        "a primitive follows a child section in the children list — within one \
                         section, primitives must precede child sections (the harness paints a \
                         section's draws before its child sections)"
                            .into(),
                    );
                }
                ops.push(self.emit_op(c)?);
            }
        }
        if !ops.is_empty() {
            self.msgs.push(Message::Draw { section: id, ops });
        }
        self.walking.remove(&id);
        Ok(())
    }
}

/// Emits the element tree produced by the named scene view as the ADR-0010
/// message log: theme first (draw-time slot resolution reads it at paint,
/// but the log reads better with the theme up front), then sections
/// pre-order with their draws.
pub fn emit_scene(m: &mut Machine, view: uuid::Uuid) -> Result<Vec<Message>, String> {
    let tree = solve_scene(m, view)?;
    emit_tree(m, &tree)
}

/// Emits an element tree directly — the walk half of [`emit_scene`], and
/// the seam tests feed hand-built trees through.
pub fn emit_tree(m: &Machine, tree: &Value) -> Result<Vec<Message>, String> {
    let mut em = Emitter {
        m,
        msgs: Vec::new(),
        seen: HashSet::new(),
        ids: HashMap::new(),
        next_id: 1,
        walking: HashSet::new(),
    };
    // the root names the theme, up front
    {
        let (head, items) = box_parts(tree)?;
        if ident_of(m, "ui.section")? != head {
            return Err("the scene root must be a ui.section".into());
        }
        if items.is_empty() {
            return Err("the scene root carries no props".into());
        }
        let props = items[0]
            .resolve_map()
            .map_err(|_| "the scene root's props must be a map".to_string())?;
        if let Some(t) = prop(m, &props, "ui.section.theme")? {
            let tid = ref_id(&t, "ui.section.theme")?;
            let theme = em.theme_of(tid)?;
            em.msgs.push(Message::SetTheme(theme));
        }
    }
    let root_id = em.next_id;
    em.next_id += 1;
    em.emit_section(tree, root_id, true)?;
    Ok(em.msgs)
}

// ---------------------------------------------------------------------------
// the runners

fn repo_path(manifest_path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(manifest_path)
}

/// The protocol id the emitter assigned to the scene root — the first
/// section in the log.
fn root_section(msgs: &[Message]) -> Result<u64, String> {
    match msgs.iter().find_map(|msg| match msg {
        Message::UpsertSection(s) => Some(s.id),
        _ => None,
    }) {
        Some(id) => Ok(id),
        None => Err("the emitted log has no sections".into()),
    }
}

/// Checks (or, with `bless`, rewrites) every manifest golden: solve the view
/// → emit → paint at [`GOLDEN_SCALE`] → byte-compare. Never called with
/// `bless` from a test — blessing is a human decision made through the
/// `render-demo --bless` subcommand.
pub fn check_goldens(bless: bool) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(crate::validator::GLOSSARY_PATH)
        .map_err(|e| format!("reading the glossary: {e}"))?;
    let mut m = crate::glossary::load_glossary_machine(&text);
    let goldens = manifest(&mut m)?;
    let mut report = Vec::new();
    for g in &goldens {
        let msgs = emit_scene(&mut m, g.scene)?;
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        for w in comp.take_warnings() {
            report.push(format!("{}: paint warning: {w}", g.path));
        }
        let canvas = comp
            .section(root_section(&msgs)?)
            .ok_or_else(|| format!("{}: the emitted log lost the root section", g.path))?
            .size;
        let fb = comp.paint(canvas, GOLDEN_SCALE);
        let bytes = fb.to_bmp(Rgba::new(0, 0, 0, 1.0));
        let path = repo_path(&g.path);
        if bless {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("creating {}: {e}", dir.display()))?;
            }
            std::fs::write(&path, &bytes)
                .map_err(|e| format!("writing {}: {e}", path.display()))?;
            report.push(format!(
                "blessed {} ({}×{} px, {} bytes)",
                g.path,
                fb.width,
                fb.height,
                bytes.len()
            ));
        } else {
            let expected = std::fs::read(&path).map_err(|_| {
                format!(
                    "{}: golden missing — write it with `cargo run -- render-demo --bless`",
                    g.path
                )
            })?;
            if expected != bytes {
                let actual_dir =
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/screenshots");
                std::fs::create_dir_all(&actual_dir).ok();
                let actual = actual_dir.join(
                    std::path::Path::new(&g.path)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .replace(".bmp", ".actual.bmp"),
                );
                std::fs::write(&actual, &bytes)
                    .map_err(|e| format!("writing {}: {e}", actual.display()))?;
                return Err(format!(
                    "{}: rendered bytes differ from the blessed golden\n  blessed: {}\n  actual:  {}\n  if the change is intended, re-bless with `cargo run -- render-demo --bless`",
                    g.path,
                    path.display(),
                    actual.display()
                ));
            }
            report.push(format!("{}: ok ({}×{} px)", g.path, fb.width, fb.height));
        }
    }
    Ok(report)
}

/// Renders the manifest's first golden at the eyeball scale and writes it to
/// `path` (relative to the working directory) — never read by any test.
pub fn render_eyeball(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(crate::validator::GLOSSARY_PATH)
        .map_err(|e| format!("reading the glossary: {e}"))?;
    let mut m = crate::glossary::load_glossary_machine(&text);
    let golden = manifest(&mut m)?
        .into_iter()
        .next()
        .ok_or("the manifest is empty")?;
    let msgs = emit_scene(&mut m, golden.scene)?;
    let mut comp = Compositor::new();
    comp.apply_log(&msgs);
    for w in comp.take_warnings() {
        eprintln!("warning: {w}");
    }
    let canvas = comp
        .section(root_section(&msgs)?)
        .ok_or("the emitted log lost the root section")?
        .size;
    let fb = comp.paint(canvas, EYEBALL_SCALE);
    std::fs::write(path, fb.to_bmp(Rgba::new(0, 0, 0, 1.0)))
        .map_err(|e| format!("writing {path}: {e}"))?;
    println!(
        "wrote {path} ({}×{} device px, {} messages, scale {EYEBALL_SCALE}; goldens are scale {GOLDEN_SCALE})",
        fb.width,
        fb.height,
        msgs.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_machine() -> Machine {
        let text =
            std::fs::read_to_string(crate::validator::GLOSSARY_PATH).expect("glossary readable");
        crate::glossary::load_glossary_machine(&text)
    }

    #[test]
    fn manifest_solves_through_dispatch() {
        let mut m = demo_machine();
        let goldens = manifest(&mut m).expect("manifest solves");
        assert_eq!(
            goldens.iter().map(|g| g.path.as_str()).collect::<Vec<_>>(),
            vec!["docs/screenshots/demo.bmp", "docs/screenshots/doc.bmp"]
        );
        // each scene ref names a real entity: it carries the named ident
        for (golden, name) in goldens.iter().zip(["demo.scene", "demo.doc.scene"]) {
            assert_eq!(
                m.checkout
                    .entities_by_value(crate::idents::DB_IDENT, &Value::string(name.into())),
                vec![golden.scene]
            );
        }
    }

    #[test]
    fn emitted_scene_paints_clean() {
        let mut m = demo_machine();
        let golden = manifest(&mut m).expect("manifest solves").remove(0);
        let msgs = emit_scene(&mut m, golden.scene).expect("scene emits");
        // theme first, then the root section as the first translation (id 1)
        assert!(matches!(msgs.first(), Some(Message::SetTheme(_))));
        assert!(matches!(msgs.get(1), Some(Message::UpsertSection(s)) if s.id == 1));

        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let canvas = comp.section(1).unwrap().size;
        let fb = comp.paint(canvas, GOLDEN_SCALE);
        assert_eq!(comp.take_warnings(), Vec::<String>::new());
        assert_eq!((fb.width, fb.height), (320, 220));

        // the card's top border is the tone slot: card at logical (12,10),
        // 2px inset stroke → device rows 20..24
        assert_eq!(fb.pixel(100, 21), Some([75, 75, 130, 255]));
        // the swatch's pattern: interior logical pixels either side of the
        // 50% gray mask — (44,78) is mask-0 → card background, (45,78) is
        // mask-1 → tint (pattern sampled at the section-local grid)
        assert_eq!(fb.pixel(89, 157), Some([255, 255, 255, 255]));
        assert_eq!(fb.pixel(91, 157), Some([255, 255, 0, 255]));
    }

    #[test]
    fn emission_and_paint_are_deterministic() {
        let mut m1 = demo_machine();
        let mut m2 = demo_machine();
        let a = manifest(&mut m1).expect("manifest solves").remove(0);
        let b = manifest(&mut m2).expect("manifest solves").remove(0);
        let msgs_a = emit_scene(&mut m1, a.scene).expect("emits");
        let msgs_b = emit_scene(&mut m2, b.scene).expect("emits");
        assert_eq!(msgs_a, msgs_b, "ids are per-load, but two loads agree");

        let paint = |msgs: &[Message]| {
            let mut comp = Compositor::new();
            comp.apply_log(msgs);
            comp.paint(Size::new(160.0, 110.0), GOLDEN_SCALE)
        };
        assert_eq!(paint(&msgs_a), paint(&msgs_b));
        assert_eq!(paint(&msgs_a), paint(&msgs_a), "re-painting is stable");
    }

    /// The authoring constraint: within one section, primitives precede
    /// child sections — the harness paints a section's draws before its
    /// child sections, so a later primitive would paint under the section
    /// despite its later list position.
    #[test]
    fn primitives_after_sections_are_rejected() {
        let m = demo_machine();
        let pos = |x: f64, y: f64| {
            Value::box_(
                ident_of(&m, "ui.position").expect("ui.position defined"),
                vec![Value::float(x), Value::float(y)],
            )
        };
        let size = |w: f64, h: f64| {
            Value::box_(
                ident_of(&m, "ui.size").expect("ui.size defined"),
                vec![Value::float(w), Value::float(h)],
            )
        };
        let key = |name: &str| Value::box_(ident_of(&m, name).expect("defined"), vec![]);
        let props = |entries: Vec<(Value, Value)>| {
            Value::map(
                entries
                    .into_iter()
                    .fold(im::OrdMap::new(), |acc, (k, v)| acc.update(k, Some(v))),
            )
        };
        let section = |props: Value, children: Vec<Value>| {
            Value::box_(
                ident_of(&m, "ui.section").expect("defined"),
                vec![props, Value::list(children)],
            )
        };
        let rect = || {
            Value::box_(
                ident_of(&m, "ui.rect").expect("defined"),
                vec![props(vec![
                    (key("ui.rect.position"), pos(0.0, 0.0)),
                    (key("ui.rect.size"), size(1.0, 1.0)),
                    (key("ui.rect.style"), key("demo.style.card")),
                ])],
            )
        };
        let root_props = props(vec![
            (key("ui.section.position"), pos(0.0, 0.0)),
            (key("ui.section.size"), size(10.0, 10.0)),
        ]);

        // well-ordered: rect then section — accepted
        let good = section(
            root_props.clone(),
            vec![
                rect(),
                section(
                    props(vec![
                        (key("ui.section.position"), pos(0.0, 0.0)),
                        (key("ui.section.size"), size(5.0, 5.0)),
                    ]),
                    vec![],
                ),
            ],
        );
        assert!(emit_tree(&m, &good).is_ok());

        // section child first, primitive after — rejected
        let bad = section(
            root_props,
            vec![
                section(
                    props(vec![
                        (key("ui.section.position"), pos(0.0, 0.0)),
                        (key("ui.section.size"), size(5.0, 5.0)),
                    ]),
                    vec![],
                ),
                rect(),
            ],
        );
        let err = emit_tree(&m, &bad).expect_err("mis-ordered children rejected");
        assert!(err.contains("primitives must precede"), "{err}");
    }

    /// The golden drift test: the tracked file under docs/screenshots/ must
    /// equal today's render of the glossary scene. A failure means the demo
    /// scene, the vocabulary, or the renderer moved — review the actual
    /// bytes (written to target/screenshots/), then re-bless deliberately.
    #[test]
    fn screenshot_goldens_match() {
        let report = check_goldens(false).expect("goldens match");
        assert!(!report.is_empty());
    }
}
