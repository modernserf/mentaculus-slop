//! The display driver (ADR-0054): the machine-side view runtime that turns
//! database state into protocol messages and routed events back into `use`
//! sends. This is the loop the ADR-0051 browser shell will host in-worker —
//! the harness proves it here, against the same reconciler and compositor
//! the goldens pin.
//!
//! The contract, per ADR-0054:
//!
//! **Assemble** — the scene root is the screen's (the boot-seeded
//! `screen.root` singleton: `screen.size` the viewport, `screen.board` the
//! presented board). Each morph presented on the plane gets a
//! machinery-made **frame section** — position/size converted from the
//! morph's stored stdlib `point`/`size` geometry, capturing nothing — and
//! the view invocation's tree spliced as its child. Views render
//! frame-local: content coordinates are relative to the frame's top-left,
//! clipped to `morph.size`.
//!
//! **Invoke** — a view is an entity implementing the predicate-typed
//! `view.render` attr (the `db.error.message` interface-method pattern): the
//! driver reads the stored clause value and applies it —
//! `apply([tree, morph], clause)` — taking the **first solution** (views are
//! pure, so the first solution is deterministic, ADR-0045). Failure or throw
//! is contained per morph: the frame drops from that emission and the error
//! reports through the log channel; the rest of the plane renders.
//!
//! **Render once per quiescent batch** — drain the event backlog (one
//! `provide` extent per event), then re-invoke every view on the plane and
//! reconcile: whole-plane re-invocation with reconciler diffing, no
//! dependency tracking (the ADR-0040 stance). The driver's returned messages
//! are the reconciler's deltas plus the drained `ui.focus`/`ui.unfocus`
//! display sends, translated into `SetFocus` on the owning frame (a morph
//! with no rendered frame is a no-op, the ADR-0052 deleted-section
//! precedent).
//!
//! **Deliver** — a routed event arrives addressed to a section id the
//! runtime itself assigned (ADR-0052 decision 5's envelope rule). The driver
//! resolves the owning frame through its assembly table → (morph, view); if
//! the view implements `view.handle`, the driver delivers **one provide
//! extent per event** over the stored clause — structurally the ADR-0053
//! drift test's shape: `provide(evt:: apply([morph, evt], clause) end,
//! [use(event)])` — a fresh pattern scope per delivery. No handle attr, or a
//! section the driver did not emit: the event drops (undelivered is a normal
//! outcome). A handler throw surfaces to the caller as the thrown value
//! (batch-abort policy is the caller's).
//!
//! Morph enumeration is attr-driven for v1: an entity with a `morph.parent`
//! datom parented to the screen or the presented board is presented. Schema
//! membership (`db.schema(morph())`) is declaration data; the requiredness
//! machinery (ADR-0020) enforces the five attrs on members at commit, and
//! tightening the enumeration to membership lands with it.

use crate::interp::ir::Predicate;
use crate::interp::machine::Machine;
use crate::interp::{builtins, printer};
use crate::reconcile::Reconciler;
use crate::render::{self, Message};
use crate::value::{Value, ValueData, VarId};

/// The demo seed's handles: the entities later steps (tests, the REPL, the
/// browser shell) address by name — `screen.root` and `demo.board` for the
/// planes, `demo.editor`/`demo.card` for the seeded morphs.
pub struct DemoSeed {
    pub screen: uuid::Uuid,
    pub board: uuid::Uuid,
    pub editor: uuid::Uuid,
    pub card: uuid::Uuid,
}

/// The glossary source, bundled into the binary. The browser shell's
/// vocabulary ships with the core — there is no filesystem to `:load` from
/// (ADR-0051); the native harness reads the same file from disk, and the
/// drift tests keep the bundle honest by construction (it IS the file).
pub const GLOSSARY_SOURCE: &str = include_str!("../docs/glossary.mnt");

/// Load the bundled glossary as one transaction plus the ident sync — the
/// REPL's `:load` mechanics minus the file IO, the web session's vocabulary
/// boot. Returns whether it loaded: a correctness-mode reload over a log
/// whose replayed frames already carry the vocabulary skips (no churn — one
/// probe, no transaction); `force` re-lands definitions regardless (the
/// dev-mode edit-and-keep-state loop: rebuild the core, boot with force,
/// the carried retracts re-land the edited source over the old frames).
pub fn load_bundled_glossary(m: &mut Machine, force: bool) -> Result<bool, String> {
    if !force && id(m, "ui.section").is_ok() {
        return Ok(false);
    }
    let provenance = crate::value::Value::string("the bundled glossary".to_string());
    let summary = crate::glossary::load_glossary_into(
        &mut m.db,
        &mut m.checkout,
        GLOSSARY_SOURCE,
        Some(provenance),
        crate::db::TxStamp::Fresh,
    )
    .map_err(|e| match e {
        crate::glossary::LoadError::Parse(errors) => {
            let first = &errors[0];
            format!("bundled glossary failed to parse: {}", first.message)
        }
        e => e.message(),
    })?;
    m.sync_ident_datoms();
    m.emit(format!(
        "view runtime: bundled glossary loaded ({} entries minted, {} registered)\n",
        summary.entities_minted, summary.entities_registered
    ));
    Ok(true)
}

/// The outcome of one delivery (ADR-0054 decision 5/7).
#[derive(Debug)]
pub enum Delivery {
    /// No owning morph, or the view implements no `view.handle` — the event
    /// drops; undelivered is a normal outcome.
    Dropped,
    /// The handler ran. The count is its solution count — one by
    /// construction (the single-clause try-chain discipline); more is an
    /// authoring bug the driver warns about (the extra solutions' writes
    /// commit — enumeration is a generator, ADR-0048 stage 2).
    Delivered(usize),
    /// The handler threw — cancellation at the send boundary; the thrown
    /// value surfaces for the caller's batch policy. Commands already
    /// committed stand committed.
    Failed(Value),
}

/// The machine-side display driver: owns the machine and the reconciler,
/// maintains the section-id → morph envelope table (ADR-0054 decision 3/5).
pub struct Driver {
    pub machine: Machine,
    reconciler: Reconciler,
    /// The presented morphs in frame order (the assembly's child list).
    frame_order: Vec<uuid::Uuid>,
    /// Protocol section id → owning morph (frames and their subtrees; the
    /// root resolves to nothing — screen-level events drop unless a view
    /// owns them).
    owners: std::collections::HashMap<u64, uuid::Uuid>,
    /// Morph entity → its frame's protocol id (the focus-send translation).
    frame_of: std::collections::HashMap<uuid::Uuid, u64>,
}

impl Driver {
    pub fn new(machine: Machine) -> Self {
        Driver {
            machine,
            reconciler: Reconciler::new(),
            frame_order: Vec::new(),
            owners: std::collections::HashMap::new(),
            frame_of: std::collections::HashMap::new(),
        }
    }

    /// The screen root's protocol id (the empty shadow path) — the canvas
    /// size for a paint, the multi-window catch-up anchor.
    pub fn root_id(&self) -> Option<u64> {
        self.reconciler
            .shadow_paths()?
            .into_iter()
            .find(|(path, _)| path.is_empty())
            .map(|(_, id)| id)
    }

    /// The full message log so far — first emission plus deltas. A new
    /// display client catches up by replaying it (ADR-0051).
    pub fn log(&self) -> &[Message] {
        self.reconciler.log()
    }

    /// One batch: assemble the plane, invoke the views, reconcile, translate
    /// the display sends. Returns the batch's delta messages (empty when
    /// nothing changed).
    pub fn render(&mut self) -> Result<Vec<Message>, String> {
        let m = &mut self.machine;
        let ids = Ids::resolve(m)?;

        // The screen: the root section — position (0,0), viewport from
        // screen.size, theme from the presented board (absent board: an
        // empty scene; absent theme: the compositor's default, #28 open).
        let screen = id(m, "screen.root")?;
        let size = one_attr(m, screen, ids.screen_size, "screen.size")?;
        let mut root_props = PropBuilder::new();
        root_props.set(ids.sec_position, geometry(ids.ui_position, 0.0, 0.0));
        root_props.set(ids.sec_size, convert(&ids, ids.ui_size, size)?);
        let mut children = Vec::new();

        // The presented plane: the board's morphs (board origin at screen
        // origin, unframed — board chrome is deferred) plus the screen's own
        // morphs, in id order (deterministic; stable for the reconciler's
        // index matching). Morph-parented morphs wait for the gesture work.
        let board = m
            .checkout
            .attr_values(screen, ids.screen_board)
            .into_iter()
            .next();
        if let Some(board) = &board {
            let theme = m.checkout.attr_values(ref_of(board), ids.board_theme);
            if let Some(theme) = theme.into_iter().next() {
                root_props.set(ids.sec_theme, theme);
            }
        }
        let planes: Vec<uuid::Uuid> = board
            .iter()
            .map(|b| ref_of(b))
            .chain(std::iter::once(screen))
            .collect();
        let mut morphs: Vec<uuid::Uuid> = m
            .checkout
            .entities_with(ids.morph_parent)
            .into_iter()
            .filter(|e| {
                m.checkout
                    .attr_values(*e, ids.morph_parent)
                    .iter()
                    .any(|p| planes.contains(&ref_of(p)))
            })
            .collect();
        morphs.sort_unstable();
        self.frame_order = morphs.clone();

        for morph in &morphs {
            match invoke_view(m, &ids, *morph) {
                Ok(tree) => children.push(tree),
                Err(why) => {
                    // Per-morph containment (ADR-0054 decision 7): the frame
                    // drops, the plane renders, the machine survives.
                    m.emit(format!(
                        "view runtime: morph {morph} render failed ({why}); its frame is dropped\n"
                    ));
                }
            }
        }

        let root = Value::box_(
            ids.ui_section,
            vec![root_props.into_map(), Value::list(children)],
        );
        let mut msgs = self.reconciler.reconcile(m, &root)?;

        // The envelope table: the driver built the frames, so the
        // section-id → morph mapping is its own assembly walked through the
        // shadow (ADR-0054 decision 3/5). Frames are the root's children —
        // all sections — so frame i is path [i]; everything under it owns to
        // the same morph.
        self.owners.clear();
        self.frame_of.clear();
        if let Some(paths) = self.reconciler.shadow_paths() {
            for (path, id) in paths {
                let owner = match path.as_slice() {
                    [] => None,
                    [i] => self.frame_order.get(*i),
                    [i, ..] => self.frame_order.get(*i),
                };
                if let Some(morph) = owner {
                    if path.len() == 1 {
                        self.frame_of.insert(*morph, id);
                    }
                    self.owners.insert(id, *morph);
                }
            }
        }

        // The display-state sends (decision 6): translate morph refs into
        // SetFocus on the owning frame; unrendered targets are no-ops.
        for send in std::mem::take(&mut self.machine.display_sends) {
            match send {
                None => msgs.push(Message::SetFocus(None)),
                Some(morph) => {
                    if let Some(frame) = self.frame_of.get(&morph) {
                        msgs.push(Message::SetFocus(Some(*frame)));
                    }
                }
            }
        }
        Ok(msgs)
    }

    /// Deliver one routed event (ADR-0054 decision 5): resolve the owning
    /// frame, establish the provide extent, send. The caller batches:
    /// deliver to quiescence, then `render`.
    pub fn deliver(&mut self, ev: &render::Event) -> Result<Delivery, String> {
        use render::EventKind;
        let m = &mut self.machine;
        let ids = Ids::resolve(m)?;
        let Some(morph) = self.owners.get(&ev.section).copied() else {
            return Ok(Delivery::Dropped); // a section the driver did not emit
        };
        let Some(view) = m
            .checkout
            .attr_values(morph, ids.morph_view)
            .into_iter()
            .next()
        else {
            return Ok(Delivery::Dropped); // not a morph / no view
        };
        let Some(clause) = m
            .checkout
            .attr_values(ref_of(&view), ids.view_handle)
            .into_iter()
            .next()
        else {
            return Ok(Delivery::Dropped); // no handler: undelivered is normal
        };
        let event = match &ev.kind {
            EventKind::PointerDown(p) => event_box(m, "ui.event.pointer.down", p)?,
            EventKind::PointerMove(p) => event_box(m, "ui.event.pointer.move", p)?,
            EventKind::PointerUp(p) => event_box(m, "ui.event.pointer.up", p)?,
            EventKind::Click(p) => event_box(m, "ui.event.click", p)?,
            EventKind::Key { text, mods } => {
                let mut set = im::OrdMap::new();
                for name in mods {
                    let mid = id(m, name)?;
                    set.insert(Value::box_(mid, Vec::new()), None);
                }
                Value::box_(
                    id(m, "ui.event.key")?,
                    vec![Value::string(text.clone()), Value::map(set)],
                )
            }
            EventKind::FocusGained => Value::box_(id(m, "ui.event.focus.gained")?, Vec::new()),
            EventKind::FocusLost => Value::box_(id(m, "ui.event.focus.lost")?, Vec::new()),
        };

        // One provide extent per event — a fresh pattern scope per delivery,
        // the handler body the stored clause applied to the morph (the
        // ADR-0053 drift test's shape, mechanized).
        let evt_id = VarId::fresh();
        let evt = Value::var_trail("evt".to_string(), evt_id);
        let goal = Predicate::Provide {
            pattern: term(m, &evt)?,
            handler_body: vec![Predicate::Call {
                head: "apply".to_string(),
                args: vec![
                    term(m, &Value::list(vec![Value::box_(morph, Vec::new()), evt]))?,
                    term(m, &clause)?,
                ],
            }],
            body: vec![Predicate::Call {
                head: "use".to_string(),
                args: vec![term(m, &event)?],
            }],
        };
        let mut sols = m.ask(goal, Vec::new());
        let outcome = match sols.next() {
            None => Delivery::Delivered(0), // the handler failed: a no-op
            Some(Err(thrown)) => Delivery::Failed(thrown),
            Some(Ok(_)) => {
                let mut count = 1;
                for s in sols.by_ref() {
                    if s.is_ok() {
                        count += 1;
                    }
                }
                Delivery::Delivered(count)
            }
        };
        if let Delivery::Delivered(n) = &outcome {
            if *n > 1 {
                m.emit(format!(
                    "view runtime: morph {morph} handler yielded {n} solutions — effectful \
                     dispatch is single-solution by construction (ADR-0053); the extra \
                     solutions' writes committed\n"
                ));
            }
        }
        Ok(outcome)
    }
}

// ---------------------------------------------------------------------------
// the idents (resolved per call through the db.ident records; the hot set
// cached once per batch)

struct Ids {
    ui_section: uuid::Uuid,
    ui_position: uuid::Uuid,
    ui_size: uuid::Uuid,
    point: uuid::Uuid,
    size: uuid::Uuid,
    sec_position: uuid::Uuid,
    sec_size: uuid::Uuid,
    sec_theme: uuid::Uuid,
    sec_capture: uuid::Uuid,
    ui_capture: uuid::Uuid,
    screen_size: uuid::Uuid,
    screen_board: uuid::Uuid,
    board_theme: uuid::Uuid,
    morph_value: uuid::Uuid,
    morph_position: uuid::Uuid,
    morph_size: uuid::Uuid,
    morph_view: uuid::Uuid,
    morph_parent: uuid::Uuid,
    view_handle: uuid::Uuid,
}

impl Ids {
    fn resolve(m: &Machine) -> Result<Ids, String> {
        Ok(Ids {
            ui_section: id(m, "ui.section")?,
            ui_position: id(m, "ui.position")?,
            ui_size: id(m, "ui.size")?,
            point: id(m, "point")?,
            size: id(m, "size")?,
            sec_position: id(m, "ui.section.position")?,
            sec_size: id(m, "ui.section.size")?,
            sec_theme: id(m, "ui.section.theme")?,
            sec_capture: id(m, "ui.section.capture")?,
            ui_capture: id(m, "ui.capture")?,
            screen_size: id(m, "screen.size")?,
            screen_board: id(m, "screen.board")?,
            board_theme: id(m, "board.theme")?,
            morph_value: id(m, "morph.value")?,
            morph_position: id(m, "morph.position")?,
            morph_size: id(m, "morph.size")?,
            morph_view: id(m, "morph.view")?,
            morph_parent: id(m, "morph.parent")?,
            view_handle: id(m, "view.handle")?,
        })
    }
}

fn id(m: &Machine, name: &str) -> Result<uuid::Uuid, String> {
    crate::emit::ident_of(m, name)
}

// ---------------------------------------------------------------------------
// value construction

/// A props map under construction: property attr refs as keys, values
/// optional per the element form (`attr() => value`).
struct PropBuilder {
    props: im::OrdMap<Value, Option<Value>>,
}

impl PropBuilder {
    fn new() -> PropBuilder {
        PropBuilder {
            props: im::OrdMap::new(),
        }
    }
    fn set(&mut self, attr: uuid::Uuid, value: Value) {
        self.props
            .insert(Value::box_(attr, Vec::new()), Some(value));
    }
    fn into_map(self) -> Value {
        Value::map(self.props)
    }
}

/// A protocol geometry value: `ui.position.of`/`ui.size.of`'s structural
/// copy, spelled at the frame boundary (ADR-0054 decision 1 — stored
/// geometry is stdlib point/size; the protocol boxes are the identical
/// `[float, float]` shape under the protocol entity's head).
pub(crate) fn geometry(head: uuid::Uuid, x: f64, y: f64) -> Value {
    Value::box_(head, vec![Value::float(x), Value::float(y)])
}

/// The stored stdlib geometry box → the same-shaped protocol box.
fn convert(ids: &Ids, head: uuid::Uuid, stored: Value) -> Result<Value, String> {
    let (box_id, items) = stored
        .resolve_box()
        .map_err(|_| "stored geometry is not a box".to_string())?;
    if box_id != ids.point && box_id != ids.size {
        return Err("stored geometry is not a point/size value".into());
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(match &*item.0 {
            ValueData::Float(f) => Value::float(*f),
            ValueData::Int(i) => Value::float(*i as f64),
            _ => return Err("stored geometry carries a non-numeric slot".into()),
        });
    }
    Ok(Value::box_(head, out))
}

fn ref_of(v: &Value) -> uuid::Uuid {
    v.resolve_box()
        .map(|(id, _)| id)
        .unwrap_or(uuid::Uuid::nil())
}

fn event_box(m: &Machine, name: &str, p: &render::Point) -> Result<Value, String> {
    Ok(Value::box_(
        id(m, name)?,
        vec![geometry(id(m, "ui.position")?, p.x, p.y)],
    ))
}

fn term(m: &Machine, v: &Value) -> Result<crate::interp::ir::Term, String> {
    builtins::value_to_term(v).map_err(|e| printer::render_display(&e, &m.idents))
}

pub(crate) fn throw_string(m: &mut Machine, v: &Value) -> String {
    match m.standard_error_message(v) {
        Some(s) => s,
        None => printer::render_display(v, &m.idents),
    }
}

fn one_attr(m: &Machine, e: uuid::Uuid, attr: uuid::Uuid, what: &str) -> Result<Value, String> {
    m.checkout
        .attr_values(e, attr)
        .into_iter()
        .next()
        .ok_or_else(|| format!("{what}: no value on the entity"))
}

// ---------------------------------------------------------------------------
// the view invocation (ADR-0054 decision 2)

enum Applied {
    Tree(Value),
    Exhausted,
    Threw(Value),
}

/// The `standard_error_message` seam generalized: read the attr clause, run
/// `apply([out, args…], clause)`, first solution. Views are pure, so the
/// first solution is deterministic (ADR-0045).
fn apply_first(
    m: &mut Machine,
    clause: &Value,
    args: Vec<Value>,
    out_name: &str,
) -> Result<Applied, String> {
    let out_id = VarId::fresh();
    let out_var = Value::var_trail(out_name.to_string(), out_id.clone());
    let mut full = Vec::with_capacity(args.len() + 1);
    full.push(out_var);
    full.extend(args);
    let goal = Predicate::Call {
        head: "apply".to_string(),
        args: vec![term(m, &Value::list(full))?, term(m, clause)?],
    };
    let mut sols = m.ask(goal, vec![(out_name.to_string(), out_id)]);
    match sols.next() {
        None => Ok(Applied::Exhausted),
        Some(Err(thrown)) => Ok(Applied::Threw(thrown)),
        Some(Ok(sol)) => {
            let bound = sol
                .bindings
                .iter()
                .find(|(n, _)| n == out_name)
                .map(|(_, v)| v.clone())
                .ok_or_else(|| format!("the view clause bound no {out_name}"))?;
            Ok(Applied::Tree(bound))
        }
    }
}

fn is_element(m: &Machine, tree: &Value) -> bool {
    let Ok((head, _)) = tree.resolve_box() else {
        return false;
    };
    ["ui.section", "ui.rect", "ui.text", "ui.line", "ui.image"]
        .iter()
        .any(|name| id(m, name).is_ok_and(|h| h == head))
}

/// Invoke one morph's view and wrap it in its frame (ADR-0054 decision 3):
/// the frame is machinery's — position/size from the morph entity, capturing
/// nothing — and the view's tree is frame-local content.
fn invoke_view(m: &mut Machine, ids: &Ids, morph: uuid::Uuid) -> Result<Value, String> {
    let position = one_attr(m, morph, ids.morph_position, "morph.position")?;
    let size = one_attr(m, morph, ids.morph_size, "morph.size")?;
    let view = one_attr(m, morph, ids.morph_view, "morph.view")?;
    let view = ref_of(&view);
    let clause = one_attr(m, view, id(m, "view.render")?, "view.render")
        .map_err(|_| "the view entity carries no view.render clause".to_string())?;
    let tree = match apply_first(m, &clause, vec![Value::box_(morph, Vec::new())], "tree")? {
        Applied::Tree(tree) => tree,
        Applied::Exhausted => return Err("the render clause has no solutions".into()),
        Applied::Threw(thrown) => return Err(throw_string(m, &thrown)),
    };
    // Light shape check: the frame's child must be an element value, so a
    // malformed view fails its own containment, not the whole emission.
    if !is_element(m, &tree) {
        return Err("the render clause did not bind an element value".into());
    }
    let mut props = PropBuilder::new();
    props.set(ids.sec_position, convert(ids, ids.ui_position, position)?);
    props.set(ids.sec_size, convert(ids, ids.ui_size, size)?);
    // The frame carries the subtree's capture union: focus targets frames
    // (ADR-0054 decision 6), and keys route through the focused section's
    // capture set (ADR-0052) — without the union the focused frame captures
    // nothing and every key drops. Topmost-first routing is unaffected: the
    // view's own sections sit on top of the frame and win where they
    // capture; the frame catches only what leaks (the morph's empty areas),
    // which is what morph-granular handlers want.
    let mut captures = Vec::new();
    subtree_captures(m, ids, &tree, &mut captures)?;
    if !captures.is_empty() {
        let mut members = im::OrdMap::new();
        for name in &captures {
            let kind = id(m, name)?;
            members.insert(Value::box_(kind, Vec::new()), None);
        }
        props.set(
            ids.sec_capture,
            Value::box_(ids.ui_capture, vec![Value::map(members)]),
        );
    }
    Ok(Value::box_(
        ids.ui_section,
        vec![props.into_map(), Value::list(vec![tree])],
    ))
}

/// The union of the `ui.event` kind names a view's element subtree captures:
/// each `ui.section` value's `ui.section.capture` prop is a `ui.capture`
/// value (a set of 0-item kind boxes, ADR-0052); members resolve to their
/// ident names for the frame's protocol capture list. Primitives contribute
/// nothing.
fn subtree_captures(
    m: &Machine,
    ids: &Ids,
    tree: &Value,
    out: &mut Vec<String>,
) -> Result<(), String> {
    let (box_id, items) = tree
        .resolve_box()
        .map_err(|_| "element tree node is not a box".to_string())?;
    if box_id != ids.ui_section {
        return Ok(()); // a primitive: nothing to capture
    }
    let props = items
        .get(0)
        .ok_or("ui.section value is missing its props map")?;
    let children = items
        .get(1)
        .ok_or("ui.section value is missing its children")?;
    if let Ok(map) = props.resolve_map() {
        for (key, value) in map.iter() {
            let (attr, _) = key
                .resolve_box()
                .map_err(|_| "a props key is not a box".to_string())?;
            if attr != ids.sec_capture {
                continue;
            }
            let Some(value) = value else {
                continue; // a key-only prop entry carries no set
            };
            let (capture_head, capture_items) = value
                .resolve_box()
                .map_err(|_| "ui.capture value is not a box".to_string())?;
            if capture_head != ids.ui_capture {
                return Err("the capture prop is not a ui.capture value".into());
            }
            let set = capture_items
                .get(0)
                .ok_or("ui.capture value is missing its set")?;
            if let Ok(kinds) = set.resolve_map() {
                for (kind, _) in kinds.iter() {
                    let (kind_head, _) = kind
                        .resolve_box()
                        .map_err(|_| "a capture member is not a box".to_string())?;
                    if let Some(name) = m.idents.name(&kind_head) {
                        if !out.iter().any(|n| n == name) {
                            out.push(name.to_string());
                        }
                    }
                }
            }
        }
    }
    let (children_head, children_items) = children
        .resolve_box()
        .map_err(|_| "ui.section children are not a list".to_string())?;
    if children_head != crate::idents::LIST {
        return Err("ui.section children are not a list".into());
    }
    for child in children_items {
        subtree_captures(m, ids, &child, out)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// the demo seed (ADR-0054 follow-up: seeded by an ordinary transaction, not
// a boot schema frame)

/// Seeds the screen, a board, and two morphs — the reference editor (its
/// buffer as `morph.value`, caret/anchor/cell as extra data) and a card (a
/// minimal value-driven view) — so a fresh session has a board to show. One
/// transaction, the command stamped; entities named for source-level
/// addressing (`screen.root`, `demo.board`, `demo.editor`, `demo.card`).
pub fn seed_demo(m: &mut Machine) -> Result<DemoSeed, String> {
    let ids = Ids::resolve(m)?;
    let screen = crate::ids::now_v7();
    let board = crate::ids::now_v7();
    let editor = crate::ids::now_v7();
    let card = crate::ids::now_v7();
    let editor_view = id(m, "demo.editor.view")?;
    let card_view = id(m, "demo.card")?;
    let theme = id(m, "demo.theme.classic")?;
    let editor_cell = id(m, "demo.editor.cell")?;
    let editor_caret = id(m, "demo.editor.caret")?;
    let editor_anchor = id(m, "demo.editor.anchor")?;
    let str_val = |s: &str| Value::string(s.to_string());
    let mut batch: Vec<(crate::db::Op, uuid::Uuid, uuid::Uuid, Value)> = Vec::new();
    macro_rules! assert {
        ($e:expr, $a:expr, $v:expr) => {
            batch.push((crate::db::Op::Assert, $e, $a, $v))
        };
    }

    // The screen singleton + the presented board.
    assert!(screen, crate::idents::DB_IDENT, str_val("screen.root"));
    assert!(screen, ids.screen_size, geometry(ids.size, 280.0, 140.0));
    assert!(screen, ids.screen_board, Value::box_(board, Vec::new()));
    assert!(board, crate::idents::DB_IDENT, str_val("demo.board"));
    assert!(board, ids.board_theme, Value::box_(theme, Vec::new()));

    // The reference editor morph: buffer as morph.value, caret/anchor/cell
    // as extra data (ADR-0054's demo fold-in).
    let buffer = "morphs!";
    let caret = buffer.chars().count() as i64;
    assert!(editor, crate::idents::DB_IDENT, str_val("demo.editor"));
    assert!(editor, ids.morph_view, Value::box_(editor_view, Vec::new()));
    assert!(editor, ids.morph_position, geometry(ids.point, 24.0, 24.0));
    assert!(editor, ids.morph_size, geometry(ids.size, 248.0, 16.0));
    assert!(editor, ids.morph_parent, Value::box_(board, Vec::new()));
    assert!(editor, ids.morph_value, str_val(buffer));
    assert!(editor, editor_cell, Value::float(8.0));
    assert!(editor, editor_caret, Value::int(caret));
    assert!(editor, editor_anchor, Value::int(caret));

    // The card morph: a minimal value-driven view.
    assert!(card, crate::idents::DB_IDENT, str_val("demo.card"));
    assert!(card, ids.morph_view, Value::box_(card_view, Vec::new()));
    assert!(card, ids.morph_position, geometry(ids.point, 24.0, 64.0));
    assert!(card, ids.morph_size, geometry(ids.size, 96.0, 40.0));
    assert!(card, ids.morph_parent, Value::box_(board, Vec::new()));
    assert!(card, ids.morph_value, str_val("a morph"));

    m.transact(batch, Value::string("demo seed".to_string()))
        .map_err(|e| throw_string(m, &builtins::write_tx_error(e)))?;
    Ok(DemoSeed {
        screen,
        board,
        editor,
        card,
    })
}

/// The eyeball board: seed, render once, paint to a BMP — the harness's
/// `board-demo` subcommand. The vertical slice's answer to "what does the
/// machine see": one board, its morphs, one message log.
pub fn board_demo(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(crate::validator::GLOSSARY_PATH)
        .map_err(|e| format!("reading the glossary: {e}"))?;
    let mut driver = Driver::new(crate::glossary::load_glossary_machine(&text));
    seed_demo(&mut driver.machine)?;
    let msgs = driver.render()?;
    for line in driver.machine.drain_emitted() {
        eprint!("{line}");
    }
    let mut comp = crate::render::Compositor::new();
    comp.apply_log(&msgs);
    for w in comp.take_warnings() {
        eprintln!("warning: {w}");
    }
    let root = driver
        .root_id()
        .ok_or("the driver emitted no root section")?;
    let canvas = comp
        .section(root)
        .ok_or("the compositor lost the root section")?
        .size;
    let scale = 3;
    let fb = comp.paint(canvas, scale);
    std::fs::write(
        path,
        fb.to_bmp(crate::render::scene::Rgba::new(0, 0, 0, 1.0)),
    )
    .map_err(|e| format!("writing {path}: {e}"))?;
    println!(
        "wrote {path} ({}×{} device px, {} messages, scale {scale})",
        fb.width,
        fb.height,
        msgs.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::machine::Solution;
    use crate::render::{Compositor, Event, EventKind};

    fn driver() -> Driver {
        let text =
            std::fs::read_to_string(crate::validator::GLOSSARY_PATH).expect("glossary readable");
        Driver::new(crate::glossary::load_glossary_machine(&text))
    }

    fn run(m: &mut Machine, src: &str) -> Vec<Result<Solution, Value>> {
        let items = crate::parser::parse_top(src).expect("source parses");
        let (p, named) = crate::interp::lower::lower(&items, &mut m.idents).expect("source lowers");
        m.ask(p, named).by_ref().collect()
    }

    fn buffer(m: &Machine, editor: uuid::Uuid) -> String {
        let v = m
            .checkout
            .attr_values(editor, id(m, "morph.value").expect("morph.value ident"))
            .into_iter()
            .next()
            .expect("the editor carries a buffer");
        v.resolve_string()
            .expect("the buffer is a string")
            .to_string()
    }

    #[test]
    fn seeds_and_renders_the_board() {
        let mut d = driver();
        let seed = seed_demo(&mut d.machine).expect("seed commits");
        let first = d.render().expect("the first render");
        for line in d.machine.drain_emitted() {
            println!("{line}");
        }
        assert!(!first.is_empty(), "the first emission is the full log");

        // The frames: two morphs on the board, both owned, plus the root.
        assert_eq!(d.frame_order.len(), 2, "the editor and the card");
        assert!(d.frame_of.contains_key(&seed.editor));
        assert!(d.frame_of.contains_key(&seed.card));
        assert!(d.root_id().is_some());

        // The scene paints clean.
        let mut comp = Compositor::new();
        comp.apply_log(&first);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");

        // A quiet batch: nothing changed, no deltas.
        let second = d.render().expect("the second render");
        assert!(second.is_empty(), "no changes → no deltas");
    }

    #[test]
    fn first_emission_plus_deltas_paints_bit_identically() {
        // The reconciler's equivalence criterion, through the driver: a
        // warm compositor fed the first emission plus the delta after an
        // edit paints exactly what a fresh full emission paints.
        let mut warm = driver();
        let seed_w = seed_demo(&mut warm.machine).expect("seed commits");
        let first = warm.render().expect("first");
        let frame = warm.frame_of[&seed_w.editor];
        warm.deliver(&Event {
            section: frame,
            kind: EventKind::Key {
                text: "!".into(),
                mods: vec![],
            },
        })
        .expect("delivers")
        .delivered_or_panic();
        let deltas = warm.render().expect("deltas");

        let mut comp_warm = Compositor::new();
        comp_warm.apply_log(&first);
        comp_warm.apply_log(&deltas);

        let mut fresh = driver();
        let seed_f = seed_demo(&mut fresh.machine).expect("seed commits");
        // Same edit, replayed through the same delivery path: a warm render
        // first (the envelope table needs it), the key, then the machine
        // moves into a fresh driver whose first emission is the full log of
        // the post-edit state — the equivalence criterion's right side.
        let warm_full = fresh.render().expect("warm");
        let _ = warm_full;
        fresh
            .deliver(&Event {
                section: fresh.frame_of[&seed_f.editor],
                kind: EventKind::Key {
                    text: "!".into(),
                    mods: vec![],
                },
            })
            .expect("delivers");
        let mut fresh_driver = Driver::new(fresh.machine);
        let full = fresh_driver.render().expect("full");
        let mut comp_fresh = Compositor::new();
        comp_fresh.apply_log(&full);

        let canvas = comp_fresh
            .section(fresh_driver.root_id().expect("root"))
            .expect("root section")
            .size;
        let a = comp_warm.paint(canvas, 2);
        let b = comp_fresh.paint(canvas, 2);
        assert_eq!(a.width, b.width);
        assert_eq!(a.height, b.height);
        assert_eq!(a.data, b.data, "warm == fresh, bit-identical");
    }

    #[test]
    fn delivers_keys_through_the_handler() {
        let mut d = driver();
        let seed = seed_demo(&mut d.machine).expect("seed commits");
        let warm = d.render().expect("warm render");
        assert!(!warm.is_empty());
        let frame = d.frame_of[&seed.editor];

        // A printable key: the handler inserts through the command flow.
        let delivered = d
            .deliver(&Event {
                section: frame,
                kind: EventKind::Key {
                    text: "x".into(),
                    mods: vec![],
                },
            })
            .expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(1)), "{delivered:?}");
        assert_eq!(buffer(&d.machine, seed.editor), "morphs!x");

        // The re-render carries the damage-tracked delta.
        let deltas = d.render().expect("deltas");
        assert!(!deltas.is_empty(), "the edit produced deltas");

        // A chord the field's policy ignores: delivered, changed nothing.
        d.deliver(&Event {
            section: frame,
            kind: EventKind::Key {
                text: "c".into(),
                mods: vec!["ui.event.mod.control".into()],
            },
        })
        .expect("delivery runs");
        assert_eq!(buffer(&d.machine, seed.editor), "morphs!x");

        // Click-to-focus, the whole loop: the press handler sends
        // ui.focus(morph) (skip-self reaches the base handler), the driver
        // translates it into SetFocus on the frame at the next render.
        d.deliver(&Event {
            section: frame,
            kind: EventKind::PointerDown(render::Point::new(20.0, 4.0)),
        })
        .expect("delivery runs");
        let deltas = d.render().expect("render");
        assert!(
            deltas
                .iter()
                .any(|msg| matches!(msg, Message::SetFocus(Some(f)) if *f == frame)),
            "the press focused the field: {deltas:?}"
        );
    }

    #[test]
    fn drops_events_outside_the_scene() {
        let mut d = driver();
        seed_demo(&mut d.machine).expect("seed commits");
        d.render().expect("warm render");
        let dropped = d
            .deliver(&Event {
                section: 99_999,
                kind: EventKind::Click(render::Point::new(1.0, 1.0)),
            })
            .expect("delivery runs");
        assert!(matches!(dropped, Delivery::Dropped));
    }

    #[test]
    fn focus_sends_translate_to_set_focus_on_the_frame() {
        let mut d = driver();
        let seed = seed_demo(&mut d.machine).expect("seed commits");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.editor];

        // Click-to-focus is in-language policy: the handler sends
        // ui.focus(morph); the base handler records, the driver translates.
        let sols = run(&mut d.machine, "ui.focus(demo.editor())");
        assert_eq!(sols.len(), 1, "the send has exactly one solution");
        let msgs = d.render().expect("render");
        assert!(
            msgs.iter()
                .any(|msg| matches!(msg, Message::SetFocus(Some(f)) if *f == frame)),
            "the batch carries SetFocus on the editor's frame: {msgs:?}"
        );

        // ui.unfocus() clears.
        let sols = run(&mut d.machine, "ui.unfocus()");
        assert_eq!(sols.len(), 1);
        let msgs = d.render().expect("render");
        assert!(
            msgs.iter()
                .any(|msg| matches!(msg, Message::SetFocus(None))),
            "the batch carries the clear: {msgs:?}"
        );

        // A morph with no rendered frame: no-op success, no message.
        let sols = run(&mut d.machine, "uuid.now(m), ui.focus(m)");
        assert_eq!(sols.len(), 1);
        let msgs = d.render().expect("render");
        assert!(
            !msgs.iter().any(|msg| matches!(msg, Message::SetFocus(_))),
            "the unrendered target is a no-op: {msgs:?}"
        );
    }

    #[test]
    fn failed_render_is_contained_per_morph() {
        let mut d = driver();
        seed_demo(&mut d.machine).expect("seed commits");
        // A morph whose view entity has no view.render clause: the frame
        // drops, the plane renders, the machine survives, and the failure
        // reports through the log channel.
        let board = id(&d.machine, "demo.board").expect("demo.board ident");
        let broken = uuid::Uuid::now_v7();
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        broken,
                        crate::idents::DB_IDENT,
                        Value::string("demo.broken".into()),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "morph.view").expect("ident"),
                        Value::box_(board, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "morph.position").expect("ident"),
                        geometry(id(&d.machine, "point").expect("ident"), 150.0, 24.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "morph.size").expect("ident"),
                        geometry(id(&d.machine, "size").expect("ident"), 40.0, 40.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "morph.parent").expect("ident"),
                        Value::box_(board, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "morph.value").expect("ident"),
                        Value::string("broken".into()),
                    ),
                ],
                Value::string("broken morph".into()),
            )
            .expect("the broken morph commits");
        let msgs = d.render().expect("the plane still renders");
        assert_eq!(d.frame_order.len(), 3, "three morphs presented");
        let frames: Vec<_> = d.frame_of.values().copied().collect();
        assert_eq!(frames.len(), 2, "only the two healthy frames rendered");
        for f in frames {
            assert!(d.owners.contains_key(&f));
        }
        assert!(!msgs.is_empty());
        let emitted = d.machine.drain_emitted();
        assert!(
            emitted.iter().any(|l| l.contains("render failed")),
            "the failure reports through the log channel: {emitted:?}"
        );
    }

    impl Delivery {
        fn delivered_or_panic(&self) {
            assert!(matches!(self, Delivery::Delivered(_)), "{self:?}");
        }
    }
}

#[cfg(test)]
mod wire_integration_tests {
    use super::*;
    use crate::wire::messages_json;

    /// The demo boot's message log must serialize — the wasm shell's first
    /// act is exactly this (ment_messages over a fresh session's log), and
    /// a corrupted Message (garbage Vec headers) traps there.
    #[test]
    fn demo_boot_log_serializes() {
        let text =
            std::fs::read_to_string(crate::validator::GLOSSARY_PATH).expect("glossary readable");
        let mut driver = Driver::new(crate::glossary::load_glossary_machine(&text));
        seed_demo(&mut driver.machine).expect("seed commits");
        let msgs = driver.render().expect("first render");
        let json = messages_json(&msgs);
        assert!(json.len() > 1000);
    }

    /// The wasm shell's reload: boot a durable session, drop it, reopen over
    /// the stored bytes, re-render, and serialize — the replayed machine's
    /// log must serialize exactly like the fresh one.
    #[test]
    fn durable_reload_log_serializes() {
        let dir = std::env::temp_dir().join(format!(
            "mentaculus-wire-reload-{}",
            crate::ids::now_v7().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.mntlog");

        // Boot 1: fresh durable session over the file log, the web shell's
        // exact sequence (open → glossary → seed → render).
        let (frames, log) = crate::storage::FrameLog::open(&path).unwrap();
        assert!(frames.is_empty());
        let mut machine = Machine::open_bytes(&[], false, log, "reload test").unwrap();
        crate::runtime::load_bundled_glossary(&mut machine, false).unwrap();
        seed_demo(&mut machine).unwrap();
        let mut driver = Driver::new(machine);
        let first = driver.render().unwrap();
        let first_json = messages_json(&first);
        drop(driver);

        // Boot 2: reopen over the stored bytes (correctness mode), re-render.
        let stored = std::fs::read(&path).unwrap();
        assert!(!stored.is_empty(), "the log must carry the boot");
        let (frames2, log2) = crate::storage::FrameLog::open(&path).unwrap();
        assert!(!frames2.is_empty(), "the parsed frames must carry the boot");
        let machine2 = Machine::open_bytes(&stored, false, log2, "reload test 2").unwrap();
        let mut driver2 = Driver::new(machine2);
        let second = driver2.render().unwrap();
        let second_json = messages_json(&second);
        assert_eq!(
            first_json, second_json,
            "the replayed emission must match the fresh one bit-for-bit"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
