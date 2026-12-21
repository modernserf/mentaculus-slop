//! The display-server seam — the Mentaculus side of ADR-0010: an element
//! tree (a view's solution value) is emitted as protocol messages, which the
//! reference compositor ([`crate::render`]) paints. This module is the
//! static half of the view runtime: one anonymous walk from a tree to a
//! full message log ([`emit_tree`], delegated to a fresh
//! [`crate::reconcile::Reconciler`]); the diff half — stable ids by tree
//! position across emissions, deltas instead of full logs — lives in
//! [`crate::reconcile`] (7.3).
//!
//! The demo views live in `mnt/demo.mnt`: a view entry's clause solution
//! is one nested element value — `ui.section(props, children)` per
//! ADR-0036's per-arity shapes, props maps keyed by property attrs
//! (`ui.section.position() => point(...)`), children in painter's
//! order. Shared resources (styles, patterns, themes, images) stay
//! entities, referenced by ref from the tree; the elements themselves are
//! values, never stored per-element. Geometry is the core vocabulary's
//! (`ui.section.position() => point(...)`, ADR-0131's merge).
//!
//! The manifest is the `test.screenshot` datoms: an entity carrying the
//! attr is one golden screenshot — the value is the repository-relative
//! path its rendered bytes are blessed at (the demo blesses at
//! `docs/screenshots/<carrier ident>.png`). Three carriers: a demo morph
//! whose view renders in isolation (the view invocation's tree in a root
//! section at the morph's size, themed from the screen singleton — the
//! frameless frame content), a gallery board presented and rendered
//! through the driver assembly path with the chrome suppressed (the board
//! page alone — ADR-0065), or a screen entity rendered whole (chrome and
//! presented board both, at the stored viewport — the `ui.screen.root`
//! singleton, or an alternate screen such as `ui.screen.root.dark`, the
//! dark-theme carrier). The runner scans the
//! datoms, renders each carrier, emits the tree, paints at the pinned
//! golden scale, and byte-compares against the tracked file under
//! `docs/screenshots/`.
//!
//! Ids cross the seam by translation, not identity: the element tree is
//! anonymous (values have no identity), so the emitter assigns sequential
//! protocol ids in walk order — root first — exactly the reconciler's
//! tree-position rule. A given emission is fully determined by the tree.
//!
//! Within one section's children, primitives and child sections share one
//! ordered list in exact painter's order (ADR-0310): a primitive after a
//! child section paints over that section's subtree. Well-ordered children
//! (primitives before all child sections) emit the legacy primitives-only
//! `Draw`; an interleaved section emits an ordered `Draw` whose child
//! references ride `DrawOp::Child` slots.
//!
//! Churn discipline (the screenshot-suite failure mode): goldens are few,
//! updates are explicit (`render-demo --bless`), failures write the actual
//! bytes to target/screenshots/ and say where, and the renderer is
//! bit-deterministic — pure IEEE arithmetic, integer pattern ops, font
//! sources compiled in at build (ADR-0056) — so a diff always means a real
//! change.

use crate::interp::builtins::value_to_term;
use crate::interp::machine::Machine;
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

/// Which kind of manifest carrier a golden renders. A **morph** carrier
/// renders its view invocation in isolation (the frameless frame content);
/// a **board** carrier renders the presented board through the driver
/// assembly path with the chrome suppressed — the golden canvas is the
/// board plane's derived extent, the board page alone (ADR-0065); a
/// **screen** carrier renders the whole presented screen — chrome and
/// board both — at the stored viewport. The discriminator is structural
/// schema (ADR-0100): screens carry `ui.screen.size`, morphs carry
/// `ui.morph.parent`, boards neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carrier {
    Morph,
    Board,
    Screen,
}

/// One manifest solution: the golden's carrier (rendered per [`Carrier`])
/// and the repository-relative path its rendered bytes are blessed at.
pub struct Golden {
    pub scene: uuid::Uuid,
    pub path: String,
    pub carrier: Carrier,
}

/// Scans the `test.screenshot` datoms for the manifest: an entity carrying
/// the attr is one golden — the value is the repository-relative path; the
/// carrier is a demo morph rendered in isolation, a gallery board rendered
/// through the driver assembly path ([`Carrier::Board`]), or a screen entity
/// rendered whole ([`Carrier::Screen`]). Sorted by path so the
/// report order and the eyeball render's pick are stable regardless of
/// entity-id order.
pub fn manifest(m: &mut Machine) -> Result<Vec<Golden>, String> {
    let attr = ident_of(m, "test.screenshot")?;
    let morph_parent = ident_of(m, "ui.morph.parent")?;
    let screen_size = ident_of(m, "ui.screen.size")?;
    let mut goldens = Vec::new();
    for scene in m.checkout.entities_with(attr) {
        let vals = m.checkout.attr_values(scene, attr);
        let value = match vals.as_slice() {
            [value] => value,
            _ => {
                let name = m.idents.name(&scene).unwrap_or("?");
                return Err(format!(
                    "manifest carrier `{name}` carries several test.screenshot values"
                ));
            }
        };
        let path = value
            .resolve_string()
            .map_err(|_| "manifest path value is not a string")?
            .to_string();
        let carrier = if !m.checkout.attr_values(scene, screen_size).is_empty() {
            Carrier::Screen
        } else if !m.checkout.attr_values(scene, morph_parent).is_empty() {
            Carrier::Morph
        } else {
            Carrier::Board
        };
        goldens.push(Golden {
            scene,
            path,
            carrier,
        });
    }
    if goldens.is_empty() {
        return Err("no test.screenshot datoms — the manifest is empty".into());
    }
    goldens.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(goldens)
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

/// A geometry-shaped value: a 2-item box of floats — `point()`/`size()`, the
/// one coordinate spelling (ADR-0131's merge).
fn pair_of(m: &Machine, v: &Value, head: &str, what: &str) -> Result<[f64; 2], String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, head)? || items.len() != 2 {
        return Err(format!("{what}: expected a {head} with two items"));
    }
    Ok([float_of(&items[0], what)?, float_of(&items[1], what)?])
}

pub(crate) fn point_of(m: &Machine, v: &Value, what: &str) -> Result<Point, String> {
    let [x, y] = pair_of(m, v, "point", what)?;
    Ok(Point::new(x, y))
}

pub(crate) fn size_of(m: &Machine, v: &Value, what: &str) -> Result<Size, String> {
    let [w, h] = pair_of(m, v, "size", what)?;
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

/// The pressed chrome value (ADR-0139): `ui.press(card, label)` — the two
/// style entities the compositor paints the pressed section's rect ops (the
/// card) and text ops (the label) through while the live grab's pressed
/// subject. The bundle rides the `ui.section.press` prop; absent = the
/// section never paints pressed.
pub(crate) fn press_of(
    m: &Machine,
    v: &Value,
    what: &str,
) -> Result<(uuid::Uuid, uuid::Uuid), String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.press")? || items.len() != 2 {
        return Err(format!("{what}: expected a ui.press(card, label)"));
    }
    Ok((ref_id(&items[0], what)?, ref_id(&items[1], what)?))
}

/// The tear-off bundle value (ADR-0141): `ui.drag(value, view)` or
/// `ui.drag(value, view, size)` — the dropped value, the resolved tear-off
/// view, and the optional per-stamp spawn size (ADR-0278). The bundle rides
/// the `ui.section.drag` prop; the view slot names a `ui.view()` entity by
/// ref, the value slot any value (derived per render — it rides the stamp,
/// never a datom read).
pub(crate) fn drag_of(
    m: &Machine,
    v: &Value,
    what: &str,
) -> Result<(Value, Value, Option<Size>), String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.drag")? || !(items.len() == 2 || items.len() == 3) {
        return Err(format!(
            "{what}: expected a ui.drag(value, view) or ui.drag(value, view, size)"
        ));
    }
    // the view slot names a view entity by ref — a 0-item box whose head
    // carries `ui.view.render`. The ADR-0141 decode posture: a malformed
    // stamp is a render failure here, not a misfire at the release — the
    // slot is written into a stored morph at the spawn, so a non-view ref
    // must never survive the decode.
    let (view_head, view_items) = box_parts(&items[1])?;
    if !view_items.is_empty() {
        return Err(format!("{what}: the view slot must be a view ref"));
    }
    let renders = ident_of(m, "ui.view.render")?;
    if m.checkout.attr_values(view_head, renders).is_empty() {
        return Err(format!("{what}: the view slot does not name a view"));
    }
    let size = match items.get(2) {
        Some(sz) => Some(size_of(m, sz, what)?),
        None => None,
    };
    Ok((items[0].clone(), items[1].clone(), size))
}

/// Resolve the spawn size of a tear-off stamp (ADR-0278): the explicit
/// bundle slot wins, else the view's `ui.view.tear.size` declaration, else
/// the stamped section's own bounds.
pub(crate) fn tear_size_of(
    m: &Machine,
    view: &Value,
    explicit: Option<Size>,
    bounds: Size,
    what: &str,
) -> Result<Size, String> {
    if let Some(sz) = explicit {
        return Ok(sz);
    }
    let (view_head, _) = box_parts(view)?;
    let attr = ident_of(m, "ui.view.tear.size")?;
    match one(m, view_head, attr, what)? {
        Some(declared) => size_of(m, &declared, what),
        None => Ok(bounds),
    }
}

/// The scrolling prop's region key (ADR-0320): `ui.section.scrolling()` is
/// the default region (None); `ui.section.scrolling("name")` names a region.
pub(crate) fn scroll_key_of(m: &Machine, v: &Value, what: &str) -> Result<Option<String>, String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.section.scrolling")? {
        return Err(format!("{what}: expected a ui.section.scrolling value"));
    }
    match items.as_slice() {
        [] => Ok(None),
        [one] => {
            let key = string_of(one, what)?;
            if key.is_empty() {
                return Err(format!("{what}: a named scroll region cannot be empty"));
            }
            Ok(Some(key))
        }
        _ => Err(format!(
            "{what}: expected ui.section.scrolling() or ui.section.scrolling(region)"
        )),
    }
}

/// The scroll thumb marker value (ADR-0317): `ui.scroll.thumb(axis, region)`
/// — axis "vertical" or "horizontal", region "" for the default region.
pub(crate) fn scroll_thumb_of(
    m: &Machine,
    v: &Value,
    what: &str,
) -> Result<crate::render::scene::ScrollThumb, String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.scroll.thumb")? || items.len() != 2 {
        return Err(format!(
            "{what}: expected a ui.scroll.thumb(axis, region) value"
        ));
    }
    let axis = string_of(&items[0], what)?;
    let vertical = match axis.as_str() {
        "vertical" => true,
        "horizontal" => false,
        _ => return Err(format!("{what}: unknown scroll thumb axis {axis:?}")),
    };
    let region_text = string_of(&items[1], what)?;
    let region = if region_text.is_empty() {
        None
    } else {
        Some(region_text)
    };
    Ok(crate::render::scene::ScrollThumb { vertical, region })
}

/// The slider's domain value (ADR-0176): `ui.section.slider` carries the
/// component's range — a `range()` value box, decoded to its two integer
/// bounds. The domain is half-open (`[min, max)`), the track's arithmetic
/// reading `min` and `max - 1` only; a single-member domain (`max = min + 1`)
/// pins the thumb at the track's start.
pub(crate) fn slider_of(m: &Machine, v: &Value, what: &str) -> Result<(i64, i64), String> {
    let (id, items) = box_parts(v)?;
    if items.len() != 2 {
        return Err(format!("{what}: expected a range(min, max) value"));
    }
    let range = ident_of(m, "range")?;
    let schema = ident_of(m, "db.schema")?;
    let is_range = m
        .checkout
        .attr_values(id, schema)
        .iter()
        .filter_map(|parent| ref_id(parent, what).ok())
        .any(|parent| parent == range);
    if !is_range {
        return Err(format!("{what}: expected a range(min, max) value"));
    }
    Ok((int_of(&items[0], what)?, int_of(&items[1], what)?))
}

/// The playhead's mapping value (ADR-0183/0185): `ui.section.playhead`
/// carries a `ui.playhead(origin, frames)` value — the frame the static bar
/// sits at and the timeline's length. The phase is a browser-local paint
/// parameter, so the scene declares the scale and never the position.
pub(crate) fn playhead_of(
    m: &Machine,
    v: &Value,
    what: &str,
) -> Result<crate::render::scene::Playhead, String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.playhead")? || items.len() != 2 {
        return Err(format!(
            "{what}: expected a ui.playhead(origin, frames) value"
        ));
    }
    let origin = int_of(&items[0], what)?;
    let frames = int_of(&items[1], what)?;
    if frames < 1 {
        return Err(format!("{what}: frames must be positive"));
    }
    Ok(crate::render::scene::Playhead { origin, frames })
}

/// The step-phase declaration (ADR-0225, ADR-0233): `ui.section.step`
/// carries a `ui.step(nonce, steps, duration_ms)` value (clamp) or the
/// 4-slot form with a `ui.step.mode()` selector (`ui.step.clamp()` or
/// `ui.step.wrap()` / `ui.step.wrap(rest)`). The active step is a
/// browser-local paint parameter, so the scene declares the clock scale,
/// frame count, and playback mode, never the position.
pub(crate) fn step_of(
    m: &Machine,
    v: &Value,
    what: &str,
) -> Result<crate::render::scene::Step, String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.step")? || !(items.len() == 3 || items.len() == 4) {
        return Err(format!(
            "{what}: expected a ui.step(nonce, steps, duration_ms[, mode]) value"
        ));
    }
    let nonce = int_of(&items[0], what)?;
    let steps = int_of(&items[1], what)?;
    let duration_ms = int_of(&items[2], what)?;
    if steps < 1 {
        return Err(format!("{what}: steps must be positive"));
    }
    if duration_ms < 1 {
        return Err(format!("{what}: duration_ms must be positive"));
    }
    let wrap = if items.len() == 4 {
        let (mode_id, mode_items) = box_parts(&items[3])?;
        if mode_id == ident_of(m, "ui.step.clamp")? && mode_items.is_empty() {
            None
        } else if mode_id == ident_of(m, "ui.step.wrap")? {
            match mode_items.as_slice() {
                [] => Some(0),
                [rest] => Some(int_of(rest, what)?),
                _ => {
                    return Err(format!(
                        "{what}: ui.step.wrap takes zero or one resting-frame integer"
                    ));
                }
            }
        } else {
            return Err(format!(
                "{what}: expected ui.step.clamp() or ui.step.wrap([rest]) as the step mode"
            ));
        }
    } else {
        None
    };
    Ok(crate::render::scene::Step {
        nonce,
        steps,
        duration_ms,
        wrap,
    })
}

/// The palette cycle declaration (ADR-0234): `ui.section.cycle` carries a
/// `ui.cycle(period_ms, origin, run)` value. The phase is a browser-local
/// paint parameter, so the scene declares the rotation recipe and never the
/// phase; the compositor clamps the run to the four theme2 slots.
pub(crate) fn cycle_of(
    m: &Machine,
    v: &Value,
    what: &str,
) -> Result<crate::render::scene::Cycle, String> {
    let (id, items) = box_parts(v)?;
    if id != ident_of(m, "ui.cycle")? || items.len() != 3 {
        return Err(format!(
            "{what}: expected a ui.cycle(period_ms, origin, run) value"
        ));
    }
    let period_ms = int_of(&items[0], what)?;
    let origin = int_of(&items[1], what)?;
    let run = int_of(&items[2], what)?;
    if period_ms < 1 {
        return Err(format!("{what}: period_ms must be positive"));
    }
    if origin < 0 {
        return Err(format!("{what}: origin must be non-negative"));
    }
    if run < 1 {
        return Err(format!("{what}: run must be positive"));
    }
    Ok(crate::render::scene::Cycle {
        period_ms,
        origin,
        run,
    })
}

/// The pixel dims value — the punned `bitmap.size(w, h)` box (ADR-0131; the
/// canonical spelling) or the legacy two-int list the bare-attr data may
/// still hold — `bitmap.size`, `pattern.size`.
pub(crate) fn dims2(m: &Machine, v: &Value, what: &str) -> Result<[i64; 2], String> {
    let (id, items) = box_parts(v)?;
    let pun = ident_of(m, "bitmap.size")?;
    if id != crate::idents::LIST && id != pun {
        return Err(format!("{what}: expected a bitmap.size(w, h) value"));
    }
    if items.len() != 2 {
        return Err(format!("{what}: expected a bitmap.size(w, h) value"));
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

/// Emits the element tree of the manifest's golden carrier — a morph
/// rendered in isolation (its view invocation, wrapped at the morph's size
/// and themed from the screen singleton) — as the ADR-0010 message log: theme
/// first (draw-time slot resolution reads it at paint, but the log reads
/// better with the theme up front), then sections pre-order with their
/// draws.
pub fn emit_scene(m: &mut Machine, morph: uuid::Uuid) -> Result<Vec<Message>, String> {
    let tree = crate::runtime::render_isolated(m, morph)?;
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

/// Runs the carrier's setup clauses for golden `g` on the render session —
/// the presentation context the golden renders under (ADR-0101). Every
/// `test.setup` clause on the carrier whose head path equals `g.path`
/// applies: the runner unifies the head's slots with the golden's path and
/// the carrier itself, then drives the body to quiescence — database state
/// the subsequent render reads. The head path is a ground string (the
/// unification the runner applies is equality), so a multi-golden carrier
/// keys one setup per golden and none leaks into another's; the second slot
/// binds the carrier, so a body completes any subject-open command against
/// it — the `db.command` gesture-context precedent, the runner the click.
fn run_setups(m: &mut Machine, g: &Golden) -> Result<(), String> {
    let attr = ident_of(m, "test.setup")?;
    let clauses: Vec<Value> = m.checkout.attr_values(g.scene, attr);
    for clause in clauses {
        let (params, body, ..) =
            crate::interp::builtins::stored_clause_body(m, &clause).map_err(|v| {
                format!(
                    "test.setup clause on {} is not runnable: {}",
                    g.path,
                    crate::interp::builtins::test_throw_detail(m, &v)
                )
            })?;
        if params.len() != 2 {
            return Err(format!(
                "test.setup clause on {} has {} parameters (expected the golden path and the carrier)",
                g.path,
                params.len()
            ));
        }
        // The path key: the head's first slot is a ground string, so the
        // unification the runner applies is equality — a variable or
        // non-string slot would match every golden of the carrier (the
        // leak the path key exists to prevent), so it is rejected loudly.
        let crate::interp::ir::Term::Str(key) = &params[0] else {
            return Err(format!(
                "test.setup clause on {} has a non-ground-string head path (a variable would match every golden of the carrier)",
                g.path
            ));
        };
        if *key != g.path {
            continue; // sets up another golden of this carrier
        }
        // The carrier slot: unify params[1] with the carrier ref, then the
        // body — one program, driven to quiescence. Zero solutions now is a
        // real failure (the path matched; the body or the carrier bind
        // failed), never a silent skip.
        let carrier = value_to_term(&Value::box_(g.scene, Vec::new()))
            .map_err(|v| format!("the carrier ref does not lower: {v:?}"))?;
        let mut program = vec![crate::interp::ir::Predicate::Call {
            head: "=".to_string(),
            args: vec![params[1].clone(), carrier],
        }];
        program.extend(body);
        match m.for_each_solution(program, Vec::new()) {
            Err(thrown) => {
                return Err(format!(
                    "setup for {} failed: {}",
                    g.path,
                    crate::interp::builtins::test_throw_detail(m, &thrown)
                ));
            }
            Ok(entries) if entries.is_empty() => {
                return Err(format!("setup for {} had no solutions", g.path));
            }
            Ok(_) => {}
        }
    }
    Ok(())
}

/// Renders one manifest golden on the **caller-supplied fresh session**
/// (ADR-0193): callers clone the template machine once per golden, so setup
/// mutations can never leak into another golden's session (ADR-0101) and no
/// golden path pays a second disk load. The carrier's setups for this golden
/// apply first, then the render. Morph carriers go through [`emit_scene`]
/// (canvas section: the isolated root); board carriers through
/// [`crate::runtime::render_board`] (canvas section: the board plane, whose
/// size is the board's derived extent); screen carriers through
/// [`crate::runtime::render_screen`] (canvas section: the screen root, at the
/// stored viewport). Returns the message log, the protocol id of the section
/// whose size is the canvas, and the render's diagnostics (empty for the
/// morph path).
fn golden_scene(
    g: &Golden,
    mut session: Machine,
) -> Result<(Vec<Message>, u64, Vec<String>), String> {
    run_setups(&mut session, g)?;
    match g.carrier {
        Carrier::Morph => {
            let msgs = emit_scene(&mut session, g.scene)?;
            let root = root_section(&msgs)?;
            Ok((msgs, root, Vec::new()))
        }
        Carrier::Board => crate::runtime::render_board(session, g.scene),
        Carrier::Screen => crate::runtime::render_screen(session, g.scene),
    }
}

/// Checks (or, with `bless`, rewrites) every manifest golden: render the
/// carrier ([`golden_scene`]) → emit → paint at [`GOLDEN_SCALE`] →
/// byte-compare. Never called with
/// `bless` from a test — blessing is a human decision made through the
/// `render-demo --bless` subcommand.
pub fn check_goldens(bless: bool) -> Result<Vec<String>, String> {
    let mut m = crate::glossary::template_machine();
    let goldens = manifest(&mut m)?;
    let mut report = Vec::new();
    for g in &goldens {
        let (msgs, canvas_section, diagnostics) = golden_scene(g, m.clone())?;
        for line in diagnostics {
            report.push(format!("{}: view runtime: {}", g.path, line.trim_end()));
        }
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        for w in comp.take_warnings() {
            report.push(format!("{}: paint warning: {w}", g.path));
        }
        let canvas = comp
            .section(canvas_section)
            .ok_or_else(|| format!("{}: the render lost its canvas section", g.path))?
            .size;
        let fb = comp.paint(canvas, GOLDEN_SCALE);
        let bytes = fb.to_png(Rgba::new(0, 0, 0, 1.0));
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
                        .replace(".png", ".actual.png"),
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

/// Renders the manifest's first golden at the eyeball scale and writes it
/// to `path` (relative to the working directory) — never read by any test.
pub fn render_eyeball(path: &str) -> Result<(), String> {
    let mut m = crate::glossary::load_disk_machine();
    let golden = manifest(&mut m)?
        .into_iter()
        .next()
        .ok_or("the manifest is empty")?;
    let (msgs, canvas_section, diagnostics) = golden_scene(&golden, m.clone())?;
    let mut comp = Compositor::new();
    comp.apply_log(&msgs);
    for w in comp.take_warnings() {
        eprintln!("warning: {w}");
    }
    for line in diagnostics {
        eprint!("{line}");
    }
    let canvas = comp
        .section(canvas_section)
        .ok_or("the render lost its canvas section")?
        .size;
    let fb = comp.paint(canvas, EYEBALL_SCALE);
    std::fs::write(path, fb.to_png(Rgba::new(0, 0, 0, 1.0)))
        .map_err(|e| format!("writing {path}: {e}"))?;
    println!(
        "wrote {path} ({}×{} device px, {} messages, scale {EYEBALL_SCALE}; goldens are scale {GOLDEN_SCALE})",
        fb.width,
        fb.height,
        msgs.len()
    );
    Ok(())
}

/// Test-support readers that derive expected render values from the
/// database instead of transcribing demo data into Rust. A theme recolor,
/// a demo reflow, or an added morph updates the DB and these follow —
/// the assertions still fail when the machinery mis-renders (the bug
/// class they exist for), never when the demo content merely moved.
#[cfg(test)]
pub(crate) mod expect {
    use super::*;

    /// A screen entity's theme — the palette its render resolves color
    /// slots against (ADR-0100). The singleton or an alternate screen
    /// (`ui.screen.root.dark`).
    pub(crate) fn screen_theme(m: &Machine, screen: uuid::Uuid) -> uuid::Uuid {
        let attr = ident_of(m, "ui.screen.theme").expect("ui.screen.theme ident");
        m.checkout
            .attr_values(screen, attr)
            .into_iter()
            .next()
            .map(|v| ref_id(&v, "ui.screen.theme").expect("the theme is a ref"))
            .expect("the screen carries a theme")
    }

    /// The screen singleton's presented board.
    pub(crate) fn presented_board(m: &Machine) -> uuid::Uuid {
        let screen = ident_of(m, "ui.screen.root").expect("ui.screen.root ident");
        let attr = ident_of(m, "ui.screen.board").expect("ui.screen.board ident");
        m.checkout
            .attr_values(screen, attr)
            .into_iter()
            .next()
            .map(|v| ref_id(&v, "ui.screen.board").expect("the board is a ref"))
            .expect("a board is presented")
    }

    /// A theme entity's resolved slot color (`color.background`,
    /// `color.tint`, …): the RGBA the rasterizer paints when a style
    /// names that slot.
    pub(crate) fn theme_slot(m: &Machine, theme: uuid::Uuid, slot: &str) -> Rgba {
        let attr = ident_of(m, slot).unwrap_or_else(|e| panic!("{slot}: {e}"));
        let v = m
            .checkout
            .attr_values(theme, attr)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("the theme carries no {slot} datom"));
        match color_of(m, &v).unwrap_or_else(|e| panic!("{slot}: {e}")) {
            Color::Rgba(c) => c,
            other => panic!("{slot} is not an rgba color: {other:?}"),
        }
    }

    /// A morph's stored geometry (`ui.morph.size`, `ui.morph.position`, …).
    pub(crate) fn morph_geometry(m: &Machine, morph: uuid::Uuid, attr: &str) -> (f64, f64) {
        let attr = ident_of(m, attr).unwrap_or_else(|e| panic!("{attr}: {e}"));
        let v = m
            .checkout
            .attr_values(morph, attr)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("the morph carries no {attr} datom"));
        let (head, items) = box_parts(&v).unwrap_or_else(|e| panic!("{attr}: {e}"));
        let point = ident_of(m, "point").expect("point ident");
        let size = ident_of(m, "size").expect("size ident");
        assert!(
            head == point || head == size,
            "{attr}: not a point or size box"
        );
        let [x, y] = [items[0].clone(), items[1].clone()];
        (
            float_of(&x, "the x component").expect("the x component"),
            float_of(&y, "the y component").expect("the y component"),
        )
    }

    /// How many morphs are parented to `parent` — the enumeration the
    /// driver presents from, read straight from the checkout.
    pub(crate) fn child_morph_count(m: &Machine, parent: uuid::Uuid) -> usize {
        let attr = ident_of(m, "ui.morph.parent").expect("ui.morph.parent ident");
        m.checkout
            .entities_with(attr)
            .into_iter()
            .filter(|e| {
                m.checkout
                    .attr_values(*e, attr)
                    .into_iter()
                    .next()
                    .map(|v| ref_id(&v, "ui.morph.parent").expect("the parent is a ref") == parent)
                    .unwrap_or(false)
            })
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_machine() -> Machine {
        crate::glossary::template_machine()
    }

    /// ADR-0310: an interleaved section's `Draw` names every child section
    /// exactly once, in ascending slot order; a legacy `Draw` names none.
    fn assert_ordered_draw_slots(msgs: &[Message], section: u64, children: usize) {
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
                crate::render::scene::DrawOp::Child { index } => Some(*index),
                _ => None,
            })
            .collect();
        assert_eq!(
            slots,
            (0..children).collect::<Vec<_>>(),
            "one Child slot per Section.children entry, in order"
        );
    }

    #[test]
    fn manifest_scans_screenshot_attrs() {
        let mut m = demo_machine();
        let goldens = manifest(&mut m).expect("manifest solves");
        assert_eq!(
            goldens.iter().map(|g| g.path.as_str()).collect::<Vec<_>>(),
            vec![
                "docs/screenshots/demo.board.animation.png",
                "docs/screenshots/demo.board.bitmap.png",
                "docs/screenshots/demo.board.branch.png",
                "docs/screenshots/demo.board.clock.png",
                "docs/screenshots/demo.board.color.png",
                "docs/screenshots/demo.board.command.png",
                "docs/screenshots/demo.board.drops.png",
                "docs/screenshots/demo.board.embeds.png",
                "docs/screenshots/demo.board.entity.png",
                "docs/screenshots/demo.board.font.png",
                "docs/screenshots/demo.board.frame.png",
                "docs/screenshots/demo.board.games.png",
                "docs/screenshots/demo.board.log.png",
                "docs/screenshots/demo.board.morph.png",
                "docs/screenshots/demo.board.pattern.png",
                "docs/screenshots/demo.board.query.png",
                "docs/screenshots/demo.board.repl.png",
                "docs/screenshots/demo.board.schema.png",
                "docs/screenshots/demo.board.screen.png",
                "docs/screenshots/demo.board.slideshow.png",
                "docs/screenshots/demo.board.song.png",
                "docs/screenshots/demo.board.sound.png",
                "docs/screenshots/demo.board.style.png",
                "docs/screenshots/demo.board.test.png",
                "docs/screenshots/demo.board.text.png",
                "docs/screenshots/demo.board.theme.png",
                "docs/screenshots/demo.board.value.png",
                "docs/screenshots/demo.board.view.png",
                "docs/screenshots/demo.morph.clock.png",
                "docs/screenshots/demo.morph.games.match3.png",
                "docs/screenshots/demo.morph.graphics.gallery.png",
                "docs/screenshots/demo.morph.pattern.editor.png",
                "docs/screenshots/demo.morph.pattern.form.png",
                "docs/screenshots/demo.morph.pattern.specimen.png",
                "docs/screenshots/ui.screen.root.dark.png",
                "docs/screenshots/ui.screen.root.png",
            ]
        );
        // each carrier is the named entity, with the right kind: the card
        // view's morph golden — the suite's reserved isolated view-contract
        // pin (the pattern-fill and chrome pixel probes) — and the gallery
        // boards (ADR-0065; the pretty board ADR-0077's, the font board
        // ADR-0078's)
        let names = [
            ("demo.board.animation", Carrier::Board),
            ("demo.board.bitmap", Carrier::Board),
            ("demo.board.branch", Carrier::Board),
            ("demo.board.clock", Carrier::Board),
            ("demo.board.color", Carrier::Board),
            ("demo.board.command", Carrier::Board),
            ("demo.board.drops", Carrier::Board),
            ("demo.board.embeds", Carrier::Board),
            ("demo.board.entity", Carrier::Board),
            ("demo.board.font", Carrier::Board),
            ("demo.board.frame", Carrier::Board),
            ("demo.board.games", Carrier::Board),
            ("demo.board.log", Carrier::Board),
            ("demo.board.morph", Carrier::Board),
            ("demo.board.pattern", Carrier::Board),
            ("demo.board.query", Carrier::Board),
            ("demo.board.repl", Carrier::Board),
            ("demo.board.schema", Carrier::Board),
            ("demo.board.screen", Carrier::Board),
            ("demo.board.slideshow", Carrier::Board),
            ("demo.board.song", Carrier::Board),
            ("demo.board.sound", Carrier::Board),
            ("demo.board.style", Carrier::Board),
            ("demo.board.test", Carrier::Board),
            ("demo.board.text", Carrier::Board),
            ("demo.board.theme", Carrier::Board),
            ("demo.board.value", Carrier::Board),
            ("demo.board.view", Carrier::Board),
            ("demo.morph.clock", Carrier::Morph),
            ("demo.morph.games.match3", Carrier::Morph),
            ("demo.morph.graphics.gallery", Carrier::Morph),
            ("demo.morph.pattern.editor", Carrier::Morph),
            ("demo.morph.pattern.form", Carrier::Morph),
            ("demo.morph.pattern.specimen", Carrier::Morph),
            ("ui.screen.root.dark", Carrier::Screen),
            ("ui.screen.root", Carrier::Screen),
        ];
        assert_eq!(goldens.len(), names.len());
        for (golden, (name, kind)) in goldens.iter().zip(names) {
            assert_eq!(golden.carrier, kind);
            assert_eq!(
                m.checkout
                    .entities_by_value(crate::idents::DB_IDENT, &Value::string(name.into())),
                vec![golden.scene]
            );
        }
    }

    #[test]
    fn board_golden_presents_and_paints_clean() {
        // the ADR-0065 board-carrier path end to end: the gallery board
        // presented on a fresh session, one driver render, the plane the
        // canvas — no warnings, no containment diagnostics, a nonempty
        // extent (the byte comparison rides check_goldens' drift test)
        let mut m = demo_machine();
        let golden = manifest(&mut m)
            .expect("manifest solves")
            .into_iter()
            .find(|g| g.carrier == Carrier::Board)
            .expect("the manifest carries the gallery board");
        let (msgs, plane, diagnostics) =
            golden_scene(&golden, demo_machine()).expect("board renders");
        assert!(
            diagnostics.is_empty(),
            "board render diagnostics: {diagnostics:?}"
        );
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let warnings = comp.take_warnings();
        assert!(warnings.is_empty(), "board render warnings: {warnings:?}");
        let canvas = comp.section(plane).expect("the plane survives").size;
        assert!(
            canvas.w > 0.0 && canvas.h > 0.0,
            "derived extent {canvas:?}"
        );
        // chrome suppression (ADR-0065): the root's only child is the board
        // plane — no shadow/frame pairs over the page, the inspector out of
        // the frame
        let root = root_section(&msgs).expect("the log has a root");
        assert_eq!(
            comp.section(root).expect("root section").children.len(),
            1,
            "the plane alone over the page"
        );
    }

    #[test]
    fn screen_carriers_render_the_whole_screen() {
        // the manifest's screen carriers (ADR-0065's kind): the root
        // singleton and the dark root — the discriminator is
        // ui.screen.size, a screen attr no morph or board carries — and
        // each render is the whole screen at the stored viewport, the
        // canvas the stored ui.screen.size, the backdrop the stored
        // theme's background slot. The dark theme is stored data
        // (`ui.screen.root.dark`, the root's data with the dark theme) —
        // no setup clause flips it, the golden renders what is stored
        let mut m = demo_machine();
        let root = ident_of(&m, "ui.screen.root").expect("ui.screen.root ident");
        let dark = ident_of(&m, "ui.screen.root.dark").expect("ui.screen.root.dark ident");
        // the root singleton presents the inspector chrome (plane, the
        // inspector's shadow, its window bar, its frame, its ring — the
        // screen layer is always windowed, ADR-0251); the dark root presents
        // its own inspector (`demo.morph.chrome.dark`, the chrome
        // re-parented), so both goldens are the whole screen — chrome and
        // board — under their stored themes
        for (screen, name, children) in [
            (root, "ui.screen.root", 5),
            (dark, "ui.screen.root.dark", 5),
        ] {
            let golden = manifest(&mut m)
                .expect("manifest solves")
                .into_iter()
                .find(|g| g.scene == screen)
                .expect("the screen carrier is scanned");
            assert_eq!(golden.carrier, Carrier::Screen);
            assert_eq!(golden.path, format!("docs/screenshots/{name}.png"));
            let (msgs, root_section, diagnostics) =
                golden_scene(&golden, demo_machine()).expect("the screen renders");
            assert!(
                diagnostics.is_empty(),
                "screen render diagnostics: {diagnostics:?}"
            );
            let mut comp = Compositor::new();
            comp.apply_log(&msgs);
            let canvas = comp.section(root_section).expect("the root survives").size;
            let (vw, vh) = expect::morph_geometry(&m, screen, "ui.screen.size");
            assert_eq!(
                (canvas.w, canvas.h),
                (vw, vh),
                "the canvas is the stored ui.screen.size, not the board extent"
            );
            assert_eq!(
                comp.section(root_section)
                    .expect("root section")
                    .children
                    .len(),
                children,
                "{name}: the presented layers"
            );
            comp.paint(canvas, GOLDEN_SCALE);
            assert!(comp.take_warnings().is_empty(), "no compositor warnings");
            // the stored theme rides: the backdrop is the screen theme's
            // background slot (an exposed device pixel in the viewport's
            // top-left — no morph, no chrome, backdrop only). The expected
            // color is read from the same session the render ran on, not
            // transcribed here.
            let bg = expect::theme_slot(&m, expect::screen_theme(&m, screen), "color.background");
            let fb = comp.paint(canvas, GOLDEN_SCALE);
            assert_eq!(
                fb.pixel(2, 2),
                Some([bg.r, bg.g, bg.b, (bg.a * 255.0).round() as u8]),
                "{name}: the backdrop is the stored theme's background slot"
            );
        }
    }

    #[test]
    fn emitted_golden_paints_clean() {
        let mut m = demo_machine();
        let golden = manifest(&mut m)
            .expect("manifest solves")
            .into_iter()
            .find(|g| g.path == "docs/screenshots/demo.morph.graphics.gallery.png")
            .expect("the manifest carries the gallery morph");
        let msgs = emit_scene(&mut m, golden.scene).expect("golden emits");
        // theme first, then the root section as the first translation (id 1)
        assert!(matches!(msgs.first(), Some(Message::SetTheme(_))));
        assert!(matches!(msgs.get(1), Some(Message::UpsertSection(s)) if s.id == 1));

        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let canvas = comp.section(1).unwrap().size;
        let fb = comp.paint(canvas, GOLDEN_SCALE);
        assert_eq!(comp.take_warnings(), Vec::<String>::new());
        // the gallery morph: its stored ui.morph.size at the golden scale
        let (mw, mh) = expect::morph_geometry(&m, golden.scene, "ui.morph.size");
        assert_eq!(
            (fb.width, fb.height),
            (mw as u32 * GOLDEN_SCALE, mh as u32 * GOLDEN_SCALE)
        );

        // every probed color comes from the screen singleton's theme — the
        // palette the isolated render resolves slots against — never transcribed
        let theme = expect::screen_theme(&m, ident_of(&m, "ui.screen.root").expect("root ident"));
        let tone = expect::theme_slot(&m, theme, "color.tone");
        let background = expect::theme_slot(&m, theme, "color.background");
        let tint = expect::theme_slot(&m, theme, "color.tint");
        let rgba = |c: Rgba| [c.r, c.g, c.b, (c.a * 255.0).round() as u8];

        // the card's top border is the tone slot: card at logical (4,4),
        // 2px inset stroke → device rows 8..12
        assert_eq!(fb.pixel(100, 9), Some(rgba(tone)));
        // the swatch's pattern: interior logical pixels either side of the
        // 50% gray mask — (20,60) is mask-0 → card background, (21,60) is
        // mask-1 → tint (pattern sampled at the section-local grid)
        assert_eq!(fb.pixel(40, 120), Some(rgba(background)));
        assert_eq!(fb.pixel(42, 120), Some(rgba(tint)));
    }

    #[test]
    fn emission_and_paint_are_deterministic() {
        let mut m1 = demo_machine();
        let mut m2 = demo_machine();
        let pick = |g: &mut Vec<Golden>| {
            g.retain(|g| g.carrier == Carrier::Morph);
            g.remove(0)
        };
        let a = pick(&mut manifest(&mut m1).expect("manifest solves"));
        let b = pick(&mut manifest(&mut m2).expect("manifest solves"));
        assert_eq!(a.scene, b.scene, "the same morph golden, both loads");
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

    /// ADR-0310/0312 acceptance: within one section, primitives and child
    /// sections share one painter's-order list — a primitive after a child
    /// section paints over that section's subtree.
    #[test]
    fn primitives_after_sections_are_accepted() {
        let m = demo_machine();
        use crate::reconcile::builders::{key, pos, props, section, size};

        let color = |r: i64, g: i64, b: i64| {
            Value::box_(
                crate::emit::ident_of(&m, "color.rgba").expect("color.rgba"),
                vec![
                    Value::int(r),
                    Value::int(g),
                    Value::int(b),
                    Value::float(1.0),
                ],
            )
        };
        let filled_rect = |x: f64, y: f64, w: f64, h: f64, c: Value| {
            Value::box_(
                crate::emit::ident_of(&m, "ui.rect").expect("ui.rect"),
                vec![props(
                    &m,
                    vec![
                        (key(&m, "ui.rect.position"), pos(&m, x, y)),
                        (key(&m, "ui.rect.size"), size(&m, w, h)),
                        (
                            key(&m, "ui.rect.style"),
                            props(&m, vec![(key(&m, "ui.style.fill_color"), c)]),
                        ),
                    ],
                )],
            )
        };
        // well-ordered: rect then section — still accepted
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
                filled_rect(0.0, 0.0, 1.0, 1.0, color(0, 255, 0)),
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

        // section child first, overlapping primitive after — accepted, and
        // the later primitive paints on top of the child's subtree.
        let mixed = section(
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
                            (key(&m, "ui.section.size"), size(&m, 10.0, 10.0)),
                        ],
                    ),
                    vec![filled_rect(0.0, 0.0, 10.0, 10.0, color(255, 0, 0))],
                ),
                filled_rect(0.0, 0.0, 5.0, 5.0, color(0, 0, 255)),
            ],
        );
        let msgs = emit_tree(&m, &mixed).expect("interleaved children accepted");
        let root_draw = msgs
            .iter()
            .find_map(|msg| match msg {
                Message::Draw { section: 1, ops } => Some(ops.clone()),
                _ => None,
            })
            .expect("root draw");
        assert!(
            matches!(
                root_draw.first(),
                Some(crate::render::scene::DrawOp::Child { index: 0 })
            ),
            "child slot precedes the later primitive: {root_draw:?}"
        );
        assert_ordered_draw_slots(&msgs, 1, 1);
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let fb = comp.paint(Size::new(10.0, 10.0), 1);
        assert_eq!(
            fb.pixel(1, 1),
            Some([0, 0, 255, 255]),
            "later primitive on top"
        );
        assert_eq!(
            fb.pixel(7, 7),
            Some([255, 0, 0, 255]),
            "child subtree exposed elsewhere"
        );
        assert_eq!(comp.take_warnings(), Vec::<String>::new());
    }

    /// The golden drift test: the tracked file under docs/screenshots/ must
    /// equal today's render of the glossary scene. A failure means the demo
    /// scene, the vocabulary, or the renderer moved — review the actual
    /// bytes (written to target/screenshots/), then re-bless deliberately.
    #[test]
    fn screenshot_goldens_match() {
        // Warm the run-shared template first so the recorded load count is
        // order-independent (ADR-0194).
        let _ = crate::glossary::template_machine();
        let (result, counts) = crate::perf::count::record(|| check_goldens(false));
        let report = result.expect("goldens match");
        assert!(!report.is_empty());
        assert_eq!(
            counts.disk_loads, 0,
            "check_goldens must clone the shared template, never reload the disk machine: {counts:?}"
        );
    }

    /// Perf probe (ADR-0194): the full golden check (every scene's render,
    /// emit, and paint) average wall and work counts.
    #[test]
    #[ignore = "perf probe, not an assertion; run with --ignored"]
    fn bench_check_goldens() {
        let _ = crate::glossary::template_machine();
        let n: u32 = 2;
        let (report_len, counts) = crate::perf::count::record(|| {
            let t0 = std::time::Instant::now();
            let mut report_len = 0;
            for _ in 0..n {
                report_len = check_goldens(false).expect("goldens match").len();
            }
            println!(
                "check_goldens: {:?}/run ({report_len} goldens)",
                t0.elapsed() / n
            );
            report_len
        });
        println!("check_goldens work (total, {n} runs): {counts:?} ({report_len} goldens/run)");
    }

    #[test]
    fn tmp_render_font_gallery() {
        let mut m = crate::glossary::template_machine();
        let g = manifest(&mut m)
            .expect("manifest")
            .into_iter()
            .find(|g| g.path == "docs/screenshots/demo.board.font.png")
            .expect("font golden in manifest");
        let (msgs, canvas_section, diagnostics) = golden_scene(&g, m.clone()).expect("scene");
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        for w in comp.take_warnings() {
            eprintln!("warning: {w}");
        }
        for line in diagnostics {
            eprint!("{line}");
        }
        let canvas = comp.section(canvas_section).expect("canvas").size;
        let fb = comp.paint(canvas, GOLDEN_SCALE);
        std::fs::write("/tmp/font-golden.png", fb.to_png(Rgba::new(0, 0, 0, 1.0))).expect("write");
        println!("canvas {canvas:?} logical");
    }
}
