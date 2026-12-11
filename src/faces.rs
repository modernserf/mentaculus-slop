//! Faces as database content (ADR-0078): the bundled faces' boot seed, the
//! engine-side face table, and its invalidation rule.
//!
//! ADR-0078 decision 2 moves the compiled faces into the database at boot
//! (the seed_demo posture): one [`ui.font.character`] entity per glyph
//! under a glossary-declared [`ui.font.instance`], ids derived
//! deterministically from the instance id and the codepoint so re-seeding
//! is a no-op under the seed-once discipline. The compiled statics stay
//! the build-time source of record (ADR-0056's authoring loop stands) —
//! this module converts them to datoms, in the pinned
//! [`bitmap.encoding.mono1`] packing (row-major, top-left, rows padded to
//! whole bytes, MSB-first).
//!
//! Decision 3's layout half lives here too: the machine maintains a
//! per-instance face table — the derived [`DerivedFace`] — built lazily on
//! first reference from the reading checkout and cached on the session
//! [`Db`]. The log is the source of record; rendering never walks glyph
//! datoms. Invalidation is per transaction, by the subtree rule: a commit
//! touching the instance, any of its cached characters, or any
//! character-link datom drops the entry, and the next reference rebuilds.
//! (Prototype caveat, stated honestly: the cache is shared across tasks,
//! so a task whose read snapshot lags the basis could observe a rebuilt
//! entry early — the display path renders off the session basis, where the
//! two coincide.)
//!
//! The paint half is the resource path (ADR-0078 decision 3): the
//! reconciler uploads the instance summary + codepoint table as one face
//! resource keyed by the instance entity and each glyph's bytes as an
//! ordinary bitmap resource keyed by its character entity — reading the
//! same face table layout reads, so the halves cannot drift.

use crate::db::{Checkout, Datom, Db, Op};
use crate::render::font::{DerivedFace, DerivedGlyph, Face};
use crate::value::{Value, ValueData};
use std::collections::HashMap;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// pinned ids
//
// Every vocabulary entity the seed and the cache touch is a glossary entry
// whose `db.id` is pinned in source; these constants repeat them so the
// programmatic paths need no ident resolution (the seed runs per boot, the
// invalidation hook per commit). The drift test below fails the build's
// test run if the two ever fork.

/// `ui.font` — the family schema and the instance's family-reference attr.
pub const UI_FONT: uuid::Uuid = uuid::uuid!("01a2440a-be3a-7006-bb65-00b95ba02cae");
/// `ui.font.default` — the family's canonical instance (optional, one).
pub const UI_FONT_DEFAULT: uuid::Uuid = uuid::uuid!("01a2440a-be3a-7006-bb65-00baaa39db3d");
/// `ui.font.instance` — the instance schema and the character's
/// instance-reference attr.
pub const UI_FONT_INSTANCE: uuid::Uuid = uuid::uuid!("01a2440a-be3a-7006-bb65-00bb51d9f43b");
pub const UI_FONT_INSTANCE_ASCENT: uuid::Uuid = uuid::uuid!("01a2440a-be3a-7006-bb65-00bcecedaeb4");
pub const UI_FONT_INSTANCE_DESCENT: uuid::Uuid =
    uuid::uuid!("01a2440a-be3a-7006-bb65-00bda50f2b97");
pub const UI_FONT_INSTANCE_LINE_GAP: uuid::Uuid =
    uuid::uuid!("01a2440a-be3a-7006-bb65-00be5f85a086");
pub const UI_FONT_INSTANCE_CAP_HEIGHT: uuid::Uuid =
    uuid::uuid!("01a2440a-be3a-7006-bb65-00bf4cd0ed2a");
pub const UI_FONT_INSTANCE_X_HEIGHT: uuid::Uuid =
    uuid::uuid!("01a2440a-be3a-7006-bb65-00c0fe44cef5");
pub const UI_FONT_INSTANCE_BLANK_ADVANCE: uuid::Uuid =
    uuid::uuid!("01a2440a-be3a-7006-bb65-00c1d2647a01");
/// `ui.font.character` — the glyph schema (extends `bitmap`).
pub const UI_FONT_CHARACTER: uuid::Uuid = uuid::uuid!("01a2440a-be3a-7006-bb65-00c29b2bac07");
pub const UI_FONT_CHARACTER_CODEPOINT: uuid::Uuid =
    uuid::uuid!("01a2440a-be3a-7006-bb65-00c3cdbde251");
pub const UI_FONT_CHARACTER_WIDTH: uuid::Uuid = uuid::uuid!("01a2440a-be3a-7006-bb65-00c4c7b13671");
pub const UI_FONT_CHARACTER_OFFSET: uuid::Uuid =
    uuid::uuid!("01a2440a-be3a-7006-bb65-00c5fdc0d55e");

// Existing bitmap-vocabulary ids the seed writes (ADR-0075's pinned ids).
const BITMAP_SIZE: uuid::Uuid = uuid::uuid!("01a24298-ac53-7531-b0d0-1c65b5e69b3b");
const BITMAP_DATA: uuid::Uuid = uuid::uuid!("01a24299-9318-7176-a05d-848a2d7939b1");
const BITMAP_ENCODING: uuid::Uuid = uuid::uuid!("01a24298-ac53-7531-b0d0-1c661a5e1604");
const BITMAP_ENCODING_MONO1: uuid::Uuid = uuid::uuid!("01a24298-ac53-7531-b0d0-1c67dde195fd");

// The bundled instances (glossary seed entries). The character ids derive
// from these; the paint bridge resolves faces by the ident's family segment.
const FONT_HEADLINE_REGULAR: uuid::Uuid = uuid::uuid!("01a2440a-be3a-7006-bb65-00b428125e60");
const FONT_HEADLINE_LARGE: uuid::Uuid = uuid::uuid!("01a263e2-4e26-724f-a957-29dcc4485bf2");
const FONT_BODY_REGULAR: uuid::Uuid = uuid::uuid!("01a2440a-be3a-7006-bb65-00b6e9e9fa08");

/// The bundled instances (glossary seed entries) with their compiled faces,
/// in seed order. The character ids derive from the instance ids; the
/// faces are the build output the seed converts to datoms.
const BUNDLED: [(uuid::Uuid, &'static str); 3] = [
    (FONT_HEADLINE_REGULAR, "headline"),
    (FONT_HEADLINE_LARGE, "headline_large"),
    (FONT_BODY_REGULAR, "body"),
];

/// The ident name of `entity` — its `db.ident` datom, if it carries one.
fn ident_name(co: &Checkout, entity: uuid::Uuid) -> Option<String> {
    co.attr_values(entity, crate::idents::DB_IDENT)
        .into_iter()
        .find_map(|v| match &*v.0 {
            ValueData::String(s) => Some(s.clone()),
            _ => None,
        })
}

/// The entity a name resolves to, through the checkout's `db.ident` datoms.
fn ident_entity(co: &Checkout, name: &str) -> Option<uuid::Uuid> {
    co.entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string()))
        .into_iter()
        .next()
}

// ---------------------------------------------------------------------------
// the seed

/// The derived entity id of one character: v5 over (instance, codepoint) —
/// deterministic, stable across boots, recomputable from the data.
fn character_id(instance: uuid::Uuid, codepoint: u32) -> uuid::Uuid {
    let mut bytes = Vec::with_capacity(20);
    bytes.extend_from_slice(instance.as_bytes());
    bytes.extend_from_slice(&codepoint.to_be_bytes());
    uuid::Uuid::new_v5(&crate::idents::MENTACULUS_NS, &bytes)
}

/// One glyph's ink in the pinned mono1 packing — [`font::pack_mono1`],
/// re-exported under the seed's name (the single conversion point lives in
/// `render::font`, shared by the DB seed and the fixture bridge).
pub use crate::render::font::pack_mono1;

/// The datoms of one face's character entities: an anonymous entity per
/// glyph (the space never seeds — its advance is the instance's blank
/// advance), schema membership, the instance link, the per-glyph metrics,
/// and the bitmap triple. 9 datoms per glyph.
fn character_datoms(instance: uuid::Uuid, face: &'static Face) -> Vec<Datom> {
    let mut datoms = Vec::new();
    let mut push = |entity: uuid::Uuid, attribute: uuid::Uuid, value: Value| {
        datoms.push(Datom {
            entity,
            attribute,
            op: Op::Assert,
            value,
            tx: uuid::Uuid::nil(), // overwritten by the commit's stamping
        });
    };
    for (c, glyph) in face.glyphs {
        if *c == ' ' {
            continue; // the blank rule: the space's advance is the instance's
        }
        let e = character_id(instance, *c as u32);
        push(
            e,
            crate::idents::DB_SCHEMA,
            Value::box_(UI_FONT_CHARACTER, Vec::new()),
        );
        push(e, UI_FONT_INSTANCE, Value::box_(instance, Vec::new()));
        push(e, UI_FONT_CHARACTER_CODEPOINT, Value::int(*c as u32 as i64));
        push(e, UI_FONT_CHARACTER_WIDTH, Value::int(glyph.advance as i64));
        push(
            e,
            UI_FONT_CHARACTER_OFFSET,
            Value::list(vec![Value::int(glyph.x as i64), Value::int(glyph.y as i64)]),
        );
        push(
            e,
            BITMAP_SIZE,
            // The punned value (ADR-0131): the attr entity is the value
            // constructor, so the box head is the attr's own id.
            Value::box_(
                BITMAP_SIZE,
                vec![
                    Value::int(glyph.width as i64),
                    Value::int(glyph.height as i64),
                ],
            ),
        );
        push(
            e,
            BITMAP_ENCODING,
            Value::box_(BITMAP_ENCODING_MONO1, Vec::new()),
        );
        push(e, BITMAP_DATA, Value::bytes(pack_mono1(glyph)));
    }
    datoms
}

/// The full character seed for the bundled set, in instance order.
pub fn seed_datoms() -> Vec<Datom> {
    let mut datoms = Vec::new();
    for (instance, face_name) in BUNDLED {
        datoms.extend(character_datoms(
            instance,
            crate::render::font::face(face_name),
        ));
    }
    datoms
}

/// The pinned instance id's compiled face — the seed knows its own
/// instances (the inverse of the constants above).
fn compiled_face_of_pinned(instance: uuid::Uuid) -> &'static Face {
    let (_, face_name) = BUNDLED
        .iter()
        .find(|(i, _)| *i == instance)
        .unwrap_or_else(|| panic!("BUNDLED carries only the pinned instances"));
    crate::render::font::face(face_name)
}

/// Seed the bundled characters into a freshly-booted machine — the
/// unconditional form the test loader rides (the glossary's entities are
/// already in `checkout`, so the vocabulary idents resolve). The seed
/// transaction carries no command (the genesis exemption, ADR-0049).
/// A session without the font vocabulary (a non-glossary load) is not an
/// error — there is nothing to seed against.
pub fn seed_faces(db: &mut Db, checkout: &mut Checkout) -> Result<(), String> {
    if ident_entity(checkout, "font.headline.regular").is_none() {
        return Ok(());
    }
    let datoms = seed_datoms();
    db.transact(checkout, None, datoms)
        .map(|_| ())
        .map_err(|e| format!("face seed failed: {e:?}"))
}

/// Load the bundled faces (seed-once, the `load_demo_text` posture): the
/// probe — each bundled instance's first glyph entity present? — seeds only
/// the instances a session lacks (a log from before a cut joined the bundle
/// gains just that cut; a previous boot's frames skip entirely); `force`
/// replaces the whole seed (a retract transaction, then the fresh asserts —
/// same-EAV pairs net to absence in one transaction, the resize precedent).
/// A log whose probe entity exists but is not a character refuses loudly
/// (the demo seed's ident-fork posture).
pub fn load_bundled_faces(
    m: &mut crate::interp::machine::Machine,
    force: bool,
) -> Result<bool, String> {
    if ident_entity(&m.checkout, "font.headline.regular").is_none() {
        // the vocabulary is not in the session — the glossary predates
        // ADR-0078 and its own freshness probe re-lands it first
        m.emit("view runtime: font vocabulary absent — the glossary must load first\n".to_string());
        return Ok(false);
    }
    // per-instance probe: the instance's first glyph entity present?
    let mut missing: Vec<(uuid::Uuid, &'static str)> = Vec::new();
    for (instance, face_name) in BUNDLED {
        let face = crate::render::font::face(face_name);
        let first_cp = face
            .glyphs
            .first()
            .map(|(c, _)| *c as u32)
            .filter(|cp| *cp != ' ' as u32)
            .unwrap_or(b'!' as u32);
        let probe = character_id(instance, first_cp);
        let present = m
            .checkout
            .attr_values(probe, UI_FONT_CHARACTER_CODEPOINT)
            .len();
        if present == 1 {
            continue;
        }
        if present > 0 {
            let shaped = m.checkout.attr_values(probe, UI_FONT_INSTANCE).len();
            if shaped == 0 {
                m.emit(
                    "view runtime: the stored session's face seed predates the bundled seed (probe entity is not a character) — hard reset to re-seed\n"
                        .to_string(),
                );
                return Ok(false);
            }
        }
        missing.push((instance, face_name));
    }
    if force {
        // replace: retract every seeded entity's current datoms first —
        // same-EAV retract/assert in one transaction nets to absence
        let mut retracts = Vec::new();
        for (instance, _) in BUNDLED {
            for (c, _) in compiled_face_of_pinned(instance).glyphs {
                if *c == ' ' {
                    continue;
                }
                let e = character_id(instance, *c as u32);
                for d in m.checkout.datoms(Some(e), None, None) {
                    retracts.push(Datom {
                        entity: d.entity,
                        attribute: d.attribute,
                        op: Op::Retract,
                        value: d.value,
                        tx: uuid::Uuid::nil(),
                    });
                }
            }
        }
        m.db.transact(&mut m.checkout, None, retracts)
            .map_err(|e| format!("face seed replace failed: {e:?}"))?;
        missing = BUNDLED.to_vec();
    }
    if missing.is_empty() {
        return Ok(false);
    }
    let datoms: Vec<Datom> = missing
        .iter()
        .flat_map(|(instance, face_name)| {
            character_datoms(*instance, crate::render::font::face(face_name))
        })
        .collect();
    let count = datoms.len() / 9;
    m.db.transact(&mut m.checkout, None, datoms)
        .map(|_| ())
        .map_err(|e| format!("face seed failed: {e:?}"))?;
    m.sync_ident_datoms();
    m.emit(format!(
        "view runtime: bundled faces seeded ({} character entities)\n",
        count
    ));
    Ok(true)
}

// ---------------------------------------------------------------------------
// the face table

/// The engine-side face table (ADR-0078 decision 3): per-instance derived
/// faces, built lazily from a reading checkout, invalidated per transaction
/// by the subtree rule. Lives on the session `Db` behind a `RefCell` —
/// the reconciler reads through a shared `&Machine`.
#[derive(Default)]
pub struct FaceCache {
    entries: HashMap<uuid::Uuid, Arc<DerivedFace>>,
    /// The character table (ADR-0095): instance → codepoint → the first
    /// character entity per codepoint (the build's or_insert discipline).
    /// Same lifecycle as the face entries: built lazily, dropped with the
    /// instance's entry by the same subtree rule — the members list names
    /// every character entity, so a losing duplicate's codepoint edit
    /// invalidates too (its new codepoint can change the projection).
    characters: HashMap<uuid::Uuid, Arc<std::collections::BTreeMap<u32, uuid::Uuid>>>,
    /// Character entity → instance, for the built entries only — the
    /// invalidation rule's subtree membership.
    members: HashMap<uuid::Uuid, uuid::Uuid>,
    /// Builds since boot; the invalidation suite's no-op pin reads it.
    builds: u64,
}

impl std::fmt::Debug for FaceCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the derived faces would flood the output; the shape is the story
        f.debug_struct("FaceCache")
            .field("entries", &self.entries.len())
            .field("members", &self.members.len())
            .field("builds", &self.builds)
            .finish()
    }
}

impl FaceCache {
    fn get(&self, instance: uuid::Uuid) -> Option<Arc<DerivedFace>> {
        self.entries.get(&instance).cloned()
    }

    fn get_characters(
        &self,
        instance: uuid::Uuid,
    ) -> Option<Arc<std::collections::BTreeMap<u32, uuid::Uuid>>> {
        self.characters.get(&instance).cloned()
    }

    fn insert_characters(
        &mut self,
        instance: uuid::Uuid,
        table: Arc<std::collections::BTreeMap<u32, uuid::Uuid>>,
        members: &[uuid::Uuid],
    ) {
        for m in members {
            self.members.insert(*m, instance);
        }
        self.characters.insert(instance, table);
    }

    fn insert(&mut self, instance: uuid::Uuid, face: Arc<DerivedFace>, members: &[uuid::Uuid]) {
        self.builds += 1;
        for m in members {
            self.members.insert(*m, instance);
        }
        self.entries.insert(instance, face);
    }

    /// Drop the entry `entity`'s touch invalidates: the entity is a cached
    /// instance, a cached character, or — by the link datom's value — a
    /// character of a cached instance being added, removed, or re-linked.
    fn invalidate_datom(&mut self, entity: uuid::Uuid, attribute: uuid::Uuid, value: &Value) {
        let mut drop_instance = None;
        if let Some(instance) = self.members.get(&entity) {
            drop_instance = Some(*instance);
        } else if self.entries.contains_key(&entity) {
            drop_instance = Some(entity);
        } else if attribute == UI_FONT_INSTANCE {
            if let Some(id) = value.ref_id() {
                if self.entries.contains_key(&id) {
                    drop_instance = Some(id);
                }
            }
        }
        if let Some(instance) = drop_instance {
            self.entries.remove(&instance);
            self.characters.remove(&instance);
            self.members.retain(|_, v| *v != instance);
        }
    }

    /// The per-commit invalidation walk (called from the one commit path):
    /// resolves the link attr from the post-commit checkout (absent
    /// vocabulary → nothing cached → nothing to do).
    pub fn invalidate(co: &Checkout, faces: &std::cell::RefCell<FaceCache>, batch: &[Datom]) {
        let mut cache = faces.borrow_mut();
        if cache.entries.is_empty() && cache.characters.is_empty() {
            return;
        }
        let link = ident_entity(co, "ui.font.instance");
        for d in batch {
            // the link datom's attr may resolve differently mid-walk —
            // compare by the resolved id, falling back to the constant for
            // sessions whose vocabulary predates nothing (the constant is
            // pinned; the lookup is belt-and-braces for forks)
            let attr = if Some(d.attribute) == link || d.attribute == UI_FONT_INSTANCE {
                UI_FONT_INSTANCE
            } else {
                d.attribute
            };
            cache.invalidate_datom(d.entity, attr, &d.value);
        }
    }
}

/// The face table lookup (ADR-0078 decision 3): the derived face for
/// `instance`, built from the machine's read checkout on first reference
/// and cached until a commit touches its subtree. A dangling instance — no
/// entity, or a malformed one — is an error: layout rests on requiredness
/// and containment, never on a silent fallback.
pub fn face_table(
    m: &crate::interp::machine::Machine,
    instance: uuid::Uuid,
) -> Result<Arc<DerivedFace>, String> {
    if let Some(face) = m.db.faces.borrow().get(instance) {
        return Ok(face);
    }
    let face = build_derived(&m.view, instance)?;
    let members: Vec<uuid::Uuid> = m
        .view
        .entities_by_value(UI_FONT_INSTANCE, &Value::box_(instance, Vec::new()));
    let arc = Arc::new(face);
    m.db.faces
        .borrow_mut()
        .insert(instance, arc.clone(), &members);
    Ok(arc)
}

/// The character table (ADR-0095): the instance's codepoint → first
/// character entity map, built lazily from the machine's read checkout and
/// cached until a commit touches its subtree — the same posture as
/// [`face_table`], one projection shared by `font.glyph`'s lookup and the
/// reconciler's face-shadow build. A malformed instance throws through the
/// face table (the render-side posture); the map is the or_insert build —
/// first entity per codepoint in entity order, the face shadow's own
/// discipline.
pub fn character_table(
    m: &crate::interp::machine::Machine,
    instance: uuid::Uuid,
) -> Result<Arc<std::collections::BTreeMap<u32, uuid::Uuid>>, String> {
    if let Some(hit) = m.db.faces.borrow().get_characters(instance) {
        return Ok(hit);
    }
    // The face table validates the instance (a malformed one throws) and
    // pins the coherence point: geometry and entity projection derive from
    // the same subtree.
    face_table(m, instance)?;
    let link = Value::box_(instance, Vec::new());
    let mut table = std::collections::BTreeMap::new();
    let mut members = Vec::new();
    for e in m.view.entities_by_value(UI_FONT_INSTANCE, &link) {
        members.push(e);
        if crate::perf::phases_enabled() {
            crate::perf::resolves::GLYPH_SCANNED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(v) = m.view.attr_values(e, UI_FONT_CHARACTER_CODEPOINT).first() {
            if let ValueData::Int(cp) = &*v.0 {
                table.entry(*cp as u32).or_insert(e);
            }
        }
    }
    let arc = Arc::new(table);
    m.db.faces
        .borrow_mut()
        .insert_characters(instance, arc.clone(), &members);
    Ok(arc)
}

/// The app face's instance (ADR-0078 decision 4: omitted `ui.style.font_face`
/// resolves to the app face's instance — headline's regular cut, ADR-0056's
/// stance). Errs when the vocabulary is not in the session.
pub fn app_instance(m: &crate::interp::machine::Machine) -> Result<uuid::Uuid, String> {
    ident_entity(&m.view, "font.headline.regular")
        .ok_or_else(|| "the font vocabulary is not in the session".to_string())
}

/// Decode one instance's derived face from the checkout: the six required
/// metrics plus every linked character's (codepoint, advance, offset).
/// Render tolerance per ADR-0075: a character with an out-of-range
/// codepoint or a malformed offset skips (the blank rule absorbs it); a
/// missing *instance* metric is the caller's contract violation and errs.
fn build_derived(co: &Checkout, instance: uuid::Uuid) -> Result<DerivedFace, String> {
    if co.datoms(Some(instance), None, None).next().is_none() {
        return Err(format!(
            "ui.style.font_face: instance {instance} resolves to no entity — a dangling ref is a render failure (ADR-0078 decision 4)"
        ));
    }
    let u16_of = |attr: uuid::Uuid, name: &str| -> Result<u16, String> {
        match co.attr_values(instance, attr).first() {
            Some(v) => match &*v.0 {
                ValueData::Int(i) if (0..=u16::MAX as i64).contains(i) => Ok(*i as u16),
                _ => Err(format!("ui.font.instance.{name}: not a font-pixel int")),
            },
            None => Err(format!("ui.font.instance.{name}: absent (required)")),
        }
    };
    let face = DerivedFace {
        ascent: u16_of(UI_FONT_INSTANCE_ASCENT, "ascent")?,
        descent: u16_of(UI_FONT_INSTANCE_DESCENT, "descent")?,
        line_gap: u16_of(UI_FONT_INSTANCE_LINE_GAP, "line_gap")?,
        x_height: u16_of(UI_FONT_INSTANCE_X_HEIGHT, "x_height")?,
        cap_height: u16_of(UI_FONT_INSTANCE_CAP_HEIGHT, "cap_height")?,
        blank_advance: u16_of(UI_FONT_INSTANCE_BLANK_ADVANCE, "blank_advance")?,
        glyphs: std::collections::BTreeMap::new(),
    };
    let mut glyphs = std::collections::BTreeMap::new();
    let link = Value::box_(instance, Vec::new());
    for e in co.entities_by_value(UI_FONT_INSTANCE, &link) {
        let cp = match co.attr_values(e, UI_FONT_CHARACTER_CODEPOINT).first() {
            Some(v) => match &*v.0 {
                ValueData::Int(i) if char::from_u32(*i as u32).is_some() => *i as u32,
                _ => continue, // malformed codepoint: the glyph skips
            },
            None => continue,
        };
        let width = match co.attr_values(e, UI_FONT_CHARACTER_WIDTH).first() {
            Some(v) => match &*v.0 {
                ValueData::Int(i) if (0..=u16::MAX as i64).contains(i) => *i as u16,
                _ => continue,
            },
            None => continue,
        };
        let (x, y) = match co.attr_values(e, UI_FONT_CHARACTER_OFFSET).first() {
            Some(v) => match &*v.0 {
                ValueData::Box { id, items } if *id == crate::idents::LIST && items.len() == 2 => {
                    match (&*items[0].0, &*items[1].0) {
                        (ValueData::Int(x), ValueData::Int(y))
                            if (-32768..=32767).contains(x)
                                && (0..=u16::MAX as i64).contains(y) =>
                        {
                            (*x as i16, *y as u16)
                        }
                        _ => continue,
                    }
                }
                _ => continue,
            },
            None => continue,
        };
        if let Some(c) = char::from_u32(cp) {
            glyphs.entry(c).or_insert(DerivedGlyph {
                advance: width,
                x,
                y,
            });
        }
    }
    Ok(DerivedFace { glyphs, ..face })
}

// ---------------------------------------------------------------------------
// tests

#[cfg(test)]
mod tests {
    use super::*;

    /// The datoms of one instance entity — the metrics the glossary seed
    /// entry carries. The character seed rides beside these in a real boot.
    fn instance_metric_datoms(instance: uuid::Uuid, face: &'static Face) -> Vec<Datom> {
        let mut push = |attribute: uuid::Uuid, value: Value| Datom {
            entity: instance,
            attribute,
            op: Op::Assert,
            value,
            tx: uuid::Uuid::nil(),
        };
        vec![
            Datom {
                entity: instance,
                attribute: crate::idents::DB_SCHEMA,
                op: Op::Assert,
                value: Value::box_(UI_FONT_INSTANCE, Vec::new()),
                tx: uuid::Uuid::nil(),
            },
            push(UI_FONT_INSTANCE_ASCENT, Value::int(face.ascent as i64)),
            push(UI_FONT_INSTANCE_DESCENT, Value::int(face.descent as i64)),
            push(UI_FONT_INSTANCE_LINE_GAP, Value::int(face.line_gap as i64)),
            push(
                UI_FONT_INSTANCE_CAP_HEIGHT,
                Value::int(face.cap_height as i64),
            ),
            push(UI_FONT_INSTANCE_X_HEIGHT, Value::int(face.x_height as i64)),
            push(
                UI_FONT_INSTANCE_BLANK_ADVANCE,
                Value::int(face.blank_advance as i64),
            ),
        ]
    }

    /// The seed decodes back to exactly the compiled face: per-glyph
    /// metrics and the blank rule, for every bundled instance — the
    /// byte-identity acceptance criterion's data half.
    #[test]
    fn seed_decodes_to_the_compiled_faces() {
        for (instance, face_name) in BUNDLED {
            let compiled = crate::render::font::face(face_name);
            let mut datoms = instance_metric_datoms(instance, compiled);
            datoms.extend(character_datoms(instance, compiled));
            let name = face_name;
            let mut db = Db::new();
            let mut co = db.checkout();
            db.transact(&mut co, None, datoms).expect("seed commits");

            let derived = build_derived(&co, instance).expect("decodes");
            assert_eq!(derived.ascent, compiled.ascent, "{name} ascent");
            assert_eq!(derived.descent, compiled.descent, "{name} descent");
            assert_eq!(derived.line_gap, compiled.line_gap, "{name} line_gap");
            assert_eq!(derived.x_height, compiled.x_height, "{name} x_height");
            assert_eq!(derived.cap_height, compiled.cap_height, "{name} cap_height");
            assert_eq!(
                derived.blank_advance, compiled.blank_advance,
                "{name} blank_advance"
            );
            assert_eq!(derived.native_size(), compiled.native_size());
            assert_eq!(
                derived.glyphs.len(),
                compiled.glyphs.len() - 1,
                "{name}: every glyph but the space seeds"
            );
            for (c, glyph) in compiled.glyphs {
                if *c == ' ' {
                    continue;
                }
                let g = derived.glyph(*c).expect("glyph present");
                assert_eq!(g.advance, glyph.advance, "{name} {c:?} advance");
                assert_eq!(g.x, glyph.x, "{name} {c:?} left bearing");
                assert_eq!(g.y, glyph.y, "{name} {c:?} baseline offset");
            }
            assert!(
                derived.glyph(' ').is_none(),
                "{name}: the space never seeds"
            );
        }
    }

    /// The packed bytes are the pinned mono1 packing of the compiled rows:
    /// row-major, MSB-first, stride-padded — decode the `!` glyph of the
    /// body face bit by bit.
    #[test]
    fn packing_is_the_pinned_mono1_shape() {
        let face = crate::render::font::face("body");
        let g = face.glyph('!').expect("the body face has !");
        let packed = pack_mono1(g);
        assert_eq!(
            packed.len(),
            ((g.width as usize + 7) / 8) * g.height as usize
        );
        for r in 0..g.height as usize {
            for c in 0..g.width as usize {
                let word_bit = (g.rows[r] >> c) & 1;
                let byte = packed[r * ((g.width as usize + 7) / 8) + c / 8];
                let packed_bit = (byte >> (7 - c % 8)) & 1;
                assert_eq!(packed_bit as u32, word_bit, "body ! ({r},{c})");
            }
        }
    }

    /// Character ids are deterministic and keyed by (instance, codepoint).
    #[test]
    fn character_ids_are_deterministic() {
        let a = character_id(FONT_HEADLINE_REGULAR, 'a' as u32);
        let b = character_id(FONT_HEADLINE_REGULAR, 'a' as u32);
        let c = character_id(FONT_BODY_REGULAR, 'a' as u32);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    /// The painted bits agree with the seed bytes — decode a packed glyph
    /// back through the seed datoms and compare against the compiled rows.
    #[test]
    fn seed_bytes_round_trip_through_the_packing() {
        let face = crate::render::font::face("headline");
        for (c, g) in face.glyphs.iter().take(12) {
            if *c == ' ' {
                continue;
            }
            let packed = pack_mono1(g);
            let stride = (g.width as usize + 7) / 8;
            for r in 0..g.height as usize {
                for c in 0..g.width as usize {
                    let want = (g.rows[r] >> c) & 1;
                    let got = (packed[r * stride + c / 8] >> (7 - c % 8)) & 1;
                    assert_eq!(got as u32, want, "headline glyph ({r},{c})");
                }
            }
        }
    }

    // -- the invalidation suite (the reconciler's resource-refresh
    //    discipline: every touch shape pinned) --

    /// A test rig: seeded machine + the headline instance's cached entry.
    fn seeded() -> (Db, Checkout, uuid::Uuid) {
        let mut db = Db::new();
        let mut co = db.checkout();
        // minimal vocabulary + the headline instance, as the glossary seed
        // declares it (the idents ride db.ident datoms so the cache's
        // invalidation resolves the link attr the way a real boot does)
        let ident = |name: &str, id: uuid::Uuid| Datom {
            entity: id,
            attribute: crate::idents::DB_IDENT,
            op: Op::Assert,
            value: Value::string(name.to_string()),
            tx: uuid::Uuid::nil(),
        };
        let instance = FONT_HEADLINE_REGULAR;
        let vocab = [
            ident("ui.font.instance", UI_FONT_INSTANCE),
            ident("ui.font.character.codepoint", UI_FONT_CHARACTER_CODEPOINT),
            ident("ui.font.character.width", UI_FONT_CHARACTER_WIDTH),
            ident("ui.font.character.offset", UI_FONT_CHARACTER_OFFSET),
            ident("ui.font.instance.ascent", UI_FONT_INSTANCE_ASCENT),
            ident("ui.font.instance.descent", UI_FONT_INSTANCE_DESCENT),
            ident("ui.font.instance.line_gap", UI_FONT_INSTANCE_LINE_GAP),
            ident("ui.font.instance.cap_height", UI_FONT_INSTANCE_CAP_HEIGHT),
            ident("ui.font.instance.x_height", UI_FONT_INSTANCE_X_HEIGHT),
            ident(
                "ui.font.instance.blank_advance",
                UI_FONT_INSTANCE_BLANK_ADVANCE,
            ),
        ]
        .to_vec();
        let mut datoms = vocab;
        let schema = |entity: uuid::Uuid, schema: uuid::Uuid| Datom {
            entity,
            attribute: crate::idents::DB_SCHEMA,
            op: Op::Assert,
            value: Value::box_(schema, Vec::new()),
            tx: uuid::Uuid::nil(),
        };
        let attr = |entity: uuid::Uuid, attr: uuid::Uuid, value: Value| Datom {
            entity,
            attribute: attr,
            op: Op::Assert,
            value,
            tx: uuid::Uuid::nil(),
        };
        datoms.push(schema(instance, UI_FONT_INSTANCE));
        datoms.push(attr(instance, UI_FONT_INSTANCE_ASCENT, Value::int(12)));
        datoms.push(attr(instance, UI_FONT_INSTANCE_DESCENT, Value::int(3)));
        datoms.push(attr(instance, UI_FONT_INSTANCE_LINE_GAP, Value::int(1)));
        datoms.push(attr(instance, UI_FONT_INSTANCE_CAP_HEIGHT, Value::int(9)));
        datoms.push(attr(instance, UI_FONT_INSTANCE_X_HEIGHT, Value::int(5)));
        datoms.push(attr(
            instance,
            UI_FONT_INSTANCE_BLANK_ADVANCE,
            Value::int(5),
        ));
        datoms.extend(character_datoms(
            instance,
            crate::render::font::face("headline"),
        ));
        db.transact(&mut co, None, datoms).expect("rig commits");
        (db, co, instance)
    }

    fn cache_face(db: &Db, co: &Checkout, instance: uuid::Uuid) -> Arc<DerivedFace> {
        let face = Arc::new(build_derived(co, instance).expect("builds"));
        let members = co.entities_by_value(UI_FONT_INSTANCE, &Value::box_(instance, Vec::new()));
        db.faces
            .borrow_mut()
            .insert(instance, face.clone(), &members);
        face
    }

    #[test]
    fn unrelated_commits_keep_the_entry() {
        let (mut db, mut co, instance) = seeded();
        let face = cache_face(&db, &co, instance);
        let builds = db.faces.borrow().builds;
        // an unrelated entity's unrelated attr
        db.transact(
            &mut co,
            None,
            vec![Datom {
                entity: uuid::Uuid::now_v7(),
                attribute: UI_FONT_CHARACTER_CODEPOINT,
                op: Op::Assert,
                value: Value::int(1),
                tx: uuid::Uuid::nil(),
            }],
        )
        .expect("commits");
        assert!(
            std::ptr::eq(
                Arc::as_ptr(&face),
                Arc::as_ptr(&db.faces.borrow().get(instance).unwrap())
            ),
            "the entry survives"
        );
        assert_eq!(db.faces.borrow().builds, builds, "no rebuild");
    }

    #[test]
    fn instance_metric_edits_invalidate() {
        let (mut db, mut co, instance) = seeded();
        cache_face(&db, &co, instance);
        let builds = db.faces.borrow().builds;
        db.transact(
            &mut co,
            None,
            vec![
                Datom {
                    entity: instance,
                    attribute: UI_FONT_INSTANCE_ASCENT,
                    op: Op::Retract,
                    value: Value::int(12),
                    tx: uuid::Uuid::nil(),
                },
                Datom {
                    entity: instance,
                    attribute: UI_FONT_INSTANCE_ASCENT,
                    op: Op::Assert,
                    value: Value::int(11),
                    tx: uuid::Uuid::nil(),
                },
            ],
        )
        .expect("commits");
        // the entry dropped; the next reference rebuilds through the cache
        assert!(
            db.faces.borrow().get(instance).is_none(),
            "invalidated, not stale"
        );
        let rebuilt = cache_face(&db, &co, instance);
        assert_eq!(rebuilt.ascent, 11);
        assert!(db.faces.borrow().builds > builds);
    }

    #[test]
    fn character_adds_and_edits_invalidate() {
        let (mut db, mut co, instance) = seeded();
        cache_face(&db, &co, instance);
        // add a character for a codepoint the compiled face lacks (é, U+00E9)
        let e = uuid::Uuid::now_v7();
        let link = Value::box_(instance, Vec::new());
        db.transact(
            &mut co,
            None,
            vec![
                Datom {
                    entity: e,
                    attribute: UI_FONT_INSTANCE,
                    op: Op::Assert,
                    value: link.clone(),
                    tx: uuid::Uuid::nil(),
                },
                Datom {
                    entity: e,
                    attribute: UI_FONT_CHARACTER_CODEPOINT,
                    op: Op::Assert,
                    value: Value::int(0xE9),
                    tx: uuid::Uuid::nil(),
                },
                Datom {
                    entity: e,
                    attribute: UI_FONT_CHARACTER_WIDTH,
                    op: Op::Assert,
                    value: Value::int(6),
                    tx: uuid::Uuid::nil(),
                },
                Datom {
                    entity: e,
                    attribute: UI_FONT_CHARACTER_OFFSET,
                    op: Op::Assert,
                    value: Value::list(vec![Value::int(1), Value::int(11)]),
                    tx: uuid::Uuid::nil(),
                },
            ],
        )
        .expect("commits");
        assert!(
            db.faces.borrow().get(instance).is_none(),
            "the add invalidated"
        );
        let face = build_derived(&co, instance).expect("rebuilds");
        assert_eq!(face.glyph('\u{E9}').expect("added").advance, 6);

        // edit the added character's width
        cache_face(&db, &co, instance);
        db.transact(
            &mut co,
            None,
            vec![
                Datom {
                    entity: e,
                    attribute: UI_FONT_CHARACTER_WIDTH,
                    op: Op::Retract,
                    value: Value::int(6),
                    tx: uuid::Uuid::nil(),
                },
                Datom {
                    entity: e,
                    attribute: UI_FONT_CHARACTER_WIDTH,
                    op: Op::Assert,
                    value: Value::int(7),
                    tx: uuid::Uuid::nil(),
                },
            ],
        )
        .expect("commits");
        assert!(
            db.faces.borrow().get(instance).is_none(),
            "the width edit invalidated"
        );
        let face = build_derived(&co, instance).expect("rebuilds");
        assert_eq!(face.glyph('\u{E9}').expect("still there").advance, 7);
    }

    #[test]
    fn bitmap_edits_invalidate_the_entry() {
        let (mut db, mut co, instance) = seeded();
        cache_face(&db, &co, instance);
        // a glyph's bitmap data changes (the paint half's concern, but the
        // subtree rule covers it: the character entity was touched)
        let e = co
            .entities_by_value(UI_FONT_INSTANCE, &Value::box_(instance, Vec::new()))
            .into_iter()
            .next()
            .expect("a character exists");
        let old = co
            .attr_values(e, BITMAP_DATA)
            .into_iter()
            .next()
            .expect("bytes");
        db.transact(
            &mut co,
            None,
            vec![
                Datom {
                    entity: e,
                    attribute: BITMAP_DATA,
                    op: Op::Retract,
                    value: old.clone(),
                    tx: uuid::Uuid::nil(),
                },
                Datom {
                    entity: e,
                    attribute: BITMAP_DATA,
                    op: Op::Assert,
                    value: Value::bytes(vec![0xAA]),
                    tx: uuid::Uuid::nil(),
                },
            ],
        )
        .expect("commits");
        assert!(
            db.faces.borrow().get(instance).is_none(),
            "the bitmap edit invalidated"
        );
    }

    #[test]
    fn retracted_characters_leave_the_table() {
        let (mut db, mut co, instance) = seeded();
        cache_face(&db, &co, instance);
        let e = co
            .entities_by_value(UI_FONT_INSTANCE, &Value::box_(instance, Vec::new()))
            .into_iter()
            .next()
            .expect("a character exists");
        let retracts: Vec<Datom> = co
            .datoms(Some(e), None, None)
            .map(|d| Datom {
                entity: d.entity,
                attribute: d.attribute,
                op: Op::Retract,
                value: d.value,
                tx: uuid::Uuid::nil(),
            })
            .collect();
        db.transact(&mut co, None, retracts).expect("commits");
        assert!(
            db.faces.borrow().get(instance).is_none(),
            "the retraction invalidated"
        );
        let before = crate::render::font::face("headline").glyphs.len() - 1;
        let face = build_derived(&co, instance).expect("rebuilds");
        assert_eq!(face.glyphs.len(), before - 1, "one glyph gone");
    }

    #[test]
    fn dangling_instances_err_not_fallback() {
        let (db, co, _instance) = seeded();
        let _ = db;
        let ghost = uuid::Uuid::now_v7();
        assert!(build_derived(&co, ghost).is_err(), "a dangling ref errs");
    }

    /// The pinned constants match the glossary's `db.id`s — the drift guard
    /// for the two-sources-of-one-truth (the programmatic seed and cache
    /// need the ids without ident resolution; the glossary pins them in
    /// source). A re-mint or an edited id fails here, loudly.
    #[test]
    fn pinned_ids_match_the_glossary() {
        let source = std::fs::read_to_string(crate::validator::GLOSSARY_PATH)
            .expect("the glossary readable from disk");
        let entries = crate::validator::parse_entries(&source).expect("the glossary parses");
        let want: [(&str, uuid::Uuid); 17] = [
            ("ui.font", UI_FONT),
            ("ui.font.default", UI_FONT_DEFAULT),
            ("ui.font.instance", UI_FONT_INSTANCE),
            ("ui.font.instance.ascent", UI_FONT_INSTANCE_ASCENT),
            ("ui.font.instance.descent", UI_FONT_INSTANCE_DESCENT),
            ("ui.font.instance.line_gap", UI_FONT_INSTANCE_LINE_GAP),
            ("ui.font.instance.cap_height", UI_FONT_INSTANCE_CAP_HEIGHT),
            ("ui.font.instance.x_height", UI_FONT_INSTANCE_X_HEIGHT),
            (
                "ui.font.instance.blank_advance",
                UI_FONT_INSTANCE_BLANK_ADVANCE,
            ),
            ("ui.font.character", UI_FONT_CHARACTER),
            ("ui.font.character.codepoint", UI_FONT_CHARACTER_CODEPOINT),
            ("ui.font.character.width", UI_FONT_CHARACTER_WIDTH),
            ("ui.font.character.offset", UI_FONT_CHARACTER_OFFSET),
            ("font.headline.regular", FONT_HEADLINE_REGULAR),
            ("font.headline.large", FONT_HEADLINE_LARGE),
            ("font.body.regular", FONT_BODY_REGULAR),
            // the bitmap vocabulary the seed writes (ADR-0075's pinned ids)
            ("bitmap.encoding.mono1", BITMAP_ENCODING_MONO1),
        ];
        for (head, id) in want {
            let entry = entries
                .iter()
                .find(|e| e.head.as_deref() == Some(head))
                .unwrap_or_else(|| panic!("glossary entry {head} missing"));
            let (source, _) = crate::glossary::extract_db_id(&entry.items)
                .expect("db.id well-formed")
                .expect("the entry pins its id");
            assert_eq!(
                source, id,
                "pinned constant drifted from glossary for {head}"
            );
        }
    }

    /// The compiled-face fixture bridge covers the bundled faces by name:
    /// the fixtures upload faces exactly as the reconciler uploads DB
    /// instances — the raster's one text path (ADR-0078's paint half).
    #[test]
    fn compiled_face_resources_bridge_the_fixtures() {
        for name in ["headline", "body"] {
            let (res, bitmaps) = crate::render::font::compiled_face_resources(name, 900);
            let compiled = crate::render::font::face(name);
            assert_eq!(res.ascent, compiled.ascent);
            assert_eq!(res.native_size(), compiled.native_size());
            assert_eq!(
                res.glyphs.len(),
                compiled.glyphs.len() - 1,
                "{name}: no space"
            );
            assert_eq!(bitmaps.len(), res.glyphs.len());
            // ascending codepoints, deterministic ids (the enumerate index
            // includes the skipped space, so ids skip it too), ink equal to
            // the compiled rows through the packing
            let mut prev = 0u32;
            for (i, g) in res.glyphs.iter().enumerate() {
                assert!(g.codepoint > prev, "{name} ascending");
                prev = g.codepoint;
                let compiled_index = compiled
                    .glyphs
                    .iter()
                    .position(|(c, _)| *c as u32 == g.codepoint)
                    .expect("compiled glyph");
                assert_eq!(g.bitmap, 901 + compiled_index as u64);
                let c = char::from_u32(g.codepoint).unwrap();
                let cg = compiled.glyph(c).expect("compiled glyph");
                assert_eq!((g.advance, g.offset), (cg.advance, (cg.x, cg.y)));
                let (_, bm) = bitmaps.iter().find(|(id, _)| *id == g.bitmap).unwrap();
                assert_eq!(bm.data, pack_mono1(cg), "{name} {c:?} ink");
            }
        }
    }
}
