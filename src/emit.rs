//! The display-server seam — the Mentaculus side of ADR-0010: an element
//! tree (a view's solution value) is emitted as protocol messages, which the
//! reference compositor ([`crate::render`]) paints. This module is the
//! static half of the view runtime: one anonymous walk from a tree to a
//! full message log ([`emit_tree`], delegated to a fresh
//! [`crate::reconcile::Reconciler`]); the diff half — stable ids by tree
//! position across emissions, deltas instead of full logs — lives in
//! [`crate::reconcile`] (7.3).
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
//! bit-deterministic — pure IEEE arithmetic, integer pattern ops, font
//! sources compiled in at build (ADR-0056) — so a diff always means a real
//! change.

use crate::interp::machine::Machine;
use crate::interp::printer;
use crate::render::Compositor;
use crate::render::scene::{Caret, Color, Message, Point, Rgba, Size};
use crate::value::Value;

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
pub(crate) fn solve_scene(m: &mut Machine, view: uuid::Uuid) -> Result<Value, String> {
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

pub(crate) fn ident_of(m: &Machine, name: &str) -> Result<uuid::Uuid, String> {
    m.checkout
        .entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string()))
        .first()
        .copied()
        .ok_or_else(|| format!("no db.ident record for {name:?} — the glossary must define it"))
}

pub(crate) fn one(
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

pub(crate) fn require(
    m: &Machine,
    entity: uuid::Uuid,
    attr: &str,
    what: &str,
) -> Result<Value, String> {
    one(m, entity, ident_of(m, attr)?, what)?
        .ok_or_else(|| format!("{what}: entity {entity} has no {attr}"))
}

pub(crate) fn box_parts(v: &Value) -> Result<(uuid::Uuid, Vec<Value>), String> {
    let (id, items) = v
        .resolve_box()
        .map_err(|_| format!("expected a box, found {}", v.type_name()))?;
    Ok((id, items.into_iter().collect()))
}

/// A reference value: a 0-item box naming an entity.
pub(crate) fn ref_id(v: &Value, what: &str) -> Result<uuid::Uuid, String> {
    let (id, items) = box_parts(v)?;
    if !items.is_empty() {
        return Err(format!("{what}: reference carries items"));
    }
    Ok(id)
}

pub(crate) fn float_of(v: &Value, what: &str) -> Result<f64, String> {
    v.resolve_float()
        .map_err(|_| format!("{what}: expected a float"))
}

pub(crate) fn int_of(v: &Value, what: &str) -> Result<i64, String> {
    v.resolve_int()
        .map_err(|_| format!("{what}: expected an int"))
}

pub(crate) fn string_of(v: &Value, what: &str) -> Result<String, String> {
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

pub(crate) fn point_of(m: &Machine, v: &Value, what: &str) -> Result<Point, String> {
    let [x, y] = pair_of(m, v, "ui.position", what)?;
    Ok(Point::new(x, y))
}

pub(crate) fn size_of(m: &Machine, v: &Value, what: &str) -> Result<Size, String> {
    let [w, h] = pair_of(m, v, "ui.size", what)?;
    Ok(Size::new(w, h))
}

/// A `ui.capture` value (ADR-0052): one slot holding a set of 0-item
/// `ui.event` kind boxes — the ident names become the protocol capture set
/// the compositor routes against. `ui.event.any` rides verbatim; the
/// compositor knows it as the wildcard.
pub(crate) fn capture_of(m: &Machine, v: &Value, what: &str) -> Result<Vec<String>, String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.capture")? || items.len() != 1 {
        return Err(format!("{what}: expected a ui.capture with one slot"));
    }
    let kinds = items[0]
        .resolve_map()
        .map_err(|_| format!("{what}: the kinds slot must be a set"))?;
    let mut out = Vec::new();
    for (k, val) in kinds.iter() {
        if val.is_some() {
            return Err(format!("{what}: capture kinds are key-only set members"));
        }
        let (head, kind_items) = box_parts(k)?;
        if !kind_items.is_empty() {
            return Err(format!(
                "{what}: capture kinds are 0-item ui.event kind boxes"
            ));
        }
        let name = m
            .idents
            .name(&head)
            .ok_or_else(|| format!("{what}: a capture kind's ident has no name"))?
            .to_string();
        if !name.starts_with("ui.event.") {
            return Err(format!("{what}: {name} is not a ui.event kind"));
        }
        out.push(name);
    }
    Ok(out)
}

/// A `ui.caret` value (ADR-0053 decision 4): the caret bar's top-left in the
/// section's local coordinates and its height in logical pixels. Width and
/// color are protocol-pinned (1 logical pixel, the theme's foreground slot).
pub(crate) fn caret_of(m: &Machine, v: &Value, what: &str) -> Result<Caret, String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.caret")? || items.len() != 2 {
        return Err(format!("{what}: expected a ui.caret(position, height)"));
    }
    Ok(Caret {
        position: point_of(m, &items[0], what)?,
        height: float_of(&items[1], what)?,
    })
}

/// A plain two-int list (`[width, height]`) — `pattern.size`, `image.size`.
pub(crate) fn ints2(v: &Value, what: &str) -> Result<[i64; 2], String> {
    let (id, items) = box_parts(v)?;
    if id != crate::idents::LIST || items.len() != 2 {
        return Err(format!("{what}: expected a two-item list"));
    }
    Ok([int_of(&items[0], what)?, int_of(&items[1], what)?])
}

/// A plain two-float list (`[rx, ry]`) — `ui.style.corner_radius`.
pub(crate) fn floats2(v: &Value, what: &str) -> Result<[f64; 2], String> {
    let (id, items) = box_parts(v)?;
    if id != crate::idents::LIST || items.len() != 2 {
        return Err(format!("{what}: expected a two-item list"));
    }
    Ok([float_of(&items[0], what)?, float_of(&items[1], what)?])
}

pub(crate) fn list_of(v: &Value, what: &str) -> Result<Vec<Value>, String> {
    let (id, items) = box_parts(v)?;
    if id != crate::idents::LIST {
        return Err(format!("{what}: expected a list"));
    }
    Ok(items)
}

/// A `color` value (ADR-0002): `color.rgba(...)`, `color.transparent()`, or
/// a theme slot selector.
pub(crate) fn color_of(m: &Machine, v: &Value) -> Result<Color, String> {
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
// the emitter's decode layer: element values → protocol shapes (the walk
// itself lives in crate::reconcile — this module owns the value-decoding
// helpers both halves share)

/// A props map: property attr refs (`ui.section.position()`) as keys, each
/// carrying its value.
pub(crate) fn prop(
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

/// Emits the element tree produced by the named scene view as the ADR-0010
/// message log: theme first (draw-time slot resolution reads it at paint,
/// but the log reads better with the theme up front), then sections
/// pre-order with their draws.
pub fn emit_scene(m: &mut Machine, view: uuid::Uuid) -> Result<Vec<Message>, String> {
    let tree = solve_scene(m, view)?;
    emit_tree(m, &tree)
}

/// Emits an element tree directly — the walk half of [`emit_scene`], and
/// the seam tests feed hand-built trees through. A fresh reconciler's
/// first emission **is** the full log (see [`crate::reconcile`]).
pub fn emit_tree(m: &Machine, tree: &Value) -> Result<Vec<Message>, String> {
    crate::reconcile::emit_fresh(m, tree)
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
        assert_eq!((fb.width, fb.height), (320, 264));

        // the card's top border is the tone slot: card at logical (12,10),
        // 2px inset stroke → device rows 20..24
        assert_eq!(fb.pixel(100, 21), Some([75, 75, 130, 255]));
        // the swatch's pattern: interior logical pixels either side of the
        // 50% gray mask — (44,110) is mask-0 → card background, (45,110) is
        // mask-1 → tint (pattern sampled at the section-local grid)
        assert_eq!(fb.pixel(89, 221), Some([255, 255, 255, 255]));
        assert_eq!(fb.pixel(91, 221), Some([255, 255, 0, 255]));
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
        use crate::reconcile::builders::{key, pos, props, rect, section, size};

        // well-ordered: rect then section — accepted
        let good = section(
            &m,
            props(
                &m,
                vec![
                    (key(&m, "ui.section.position"), pos(&m, 0.0, 0.0)),
                    (key(&m, "ui.section.size"), size(&m, 10.0, 10.0)),
                ],
            ),
            vec![
                rect(&m, 0.0, 0.0, 1.0, 1.0),
                section(
                    &m,
                    props(
                        &m,
                        vec![
                            (key(&m, "ui.section.position"), pos(&m, 0.0, 0.0)),
                            (key(&m, "ui.section.size"), size(&m, 5.0, 5.0)),
                        ],
                    ),
                    vec![],
                ),
            ],
        );
        assert!(emit_tree(&m, &good).is_ok());

        // section child first, primitive after — rejected
        let bad = section(
            &m,
            props(
                &m,
                vec![
                    (key(&m, "ui.section.position"), pos(&m, 0.0, 0.0)),
                    (key(&m, "ui.section.size"), size(&m, 10.0, 10.0)),
                ],
            ),
            vec![
                section(
                    &m,
                    props(
                        &m,
                        vec![
                            (key(&m, "ui.section.position"), pos(&m, 0.0, 0.0)),
                            (key(&m, "ui.section.size"), size(&m, 5.0, 5.0)),
                        ],
                    ),
                    vec![],
                ),
                rect(&m, 0.0, 0.0, 1.0, 1.0),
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
