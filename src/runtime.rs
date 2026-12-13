//! The display driver (ADR-0054): the machine-side view runtime that turns
//! database state into protocol messages and routed events back into `use`
//! sends. This is the loop the ADR-0051 browser shell will host in-worker —
//! the harness proves it here, against the same reconciler and compositor
//! the goldens pin.
//!
//! The contract, per ADR-0054:
//!
//! **Assemble** — the scene root is the screen's (the demo file's
//! `ui.screen.root` singleton: `ui.screen.size` the viewport, `ui.screen.origin` the
//! pan position, `ui.screen.board` the presented board). The root's first child
//! is the machinery-made **board plane section** — positioned at
//! −`ui.screen.origin`, sized to the board's derived extent (the bounding box
//! over its morphs' geometry, ADR-0055) — and each morph presented on the
//! board gets a machinery-made **frame section** under it — position/size
//! converted from the morph's stored stdlib `point`/`size` geometry,
//! capturing nothing — with the view invocation's tree spliced as its
//! child. The screen's own morphs follow as root children at screen
//! coordinates (viewport-fixed chrome), each with a machinery-made
//! **chrome shadow section** interleaved immediately before its frame —
//! offset 3 logical pixels down-right, sized `ui.morph.size`, one full-bleed
//! rect in the shadow style, capturing nothing — so painter's order stacks
//! overlapping chrome and the elevation cue is uniform with zero view code
//! (ADR-0057). Views render
//! frame-local: content coordinates are relative to the frame's top-left,
//! clipped to `ui.morph.size`.
//!
//! **Invoke** — a view is an entity implementing the predicate-typed
//! `ui.view.render` attr (the `db.error.message` interface-method pattern): the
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
//! the view implements `ui.view.handle`, the driver delivers **one provide
//! extent per event** over the stored clause — structurally the ADR-0053
//! drift test's shape: `provide(evt:: apply([morph, evt], clause) end,
//! [use(event)])` — a fresh pattern scope per delivery. No handle attr, or a
//! section the driver did not emit: the event drops (undelivered is a normal
//! outcome). A handler throw surfaces to the caller as the thrown value
//! (batch-abort policy is the caller's).
//!
//! Morph enumeration is attr-driven for v1: an entity with a `ui.morph.parent`
//! datom parented to the screen or the presented board is presented. Schema
//! membership (`db.schema(ui.morph())`) is declaration data; the requiredness
//! machinery (ADR-0020) enforces the five attrs on members at commit, and
//! tightening the enumeration to membership lands with it.

use crate::db::Datom;
use crate::interp::ir::Predicate;
use crate::interp::machine::{Machine, ParkedQuery, Solutions};
use crate::interp::{builtins, printer};
use crate::reconcile::Reconciler;
use crate::render::{self, Message};
use crate::value::{Value, ValueData, VarId};

/// The demo's entity handles: the entities later steps (tests, the REPL,
/// the browser shell) address by name. The demo content is demo.mnt data
/// now — the boards and morphs are entries with stable pinned ids, so this
/// is a resolve-by-ident after boot, not a seed. Three boards (ADR-0055's
/// navigation-as-content): `board` the home board presented on boot — the
/// launch hub, a document column plus one button per other board
/// (`home_links`, the boards' definition order) — plus the text board (a
/// structured-text showcase, the editor, the card, its home link) and the
/// graphics board (the gallery, two selectable shapes); `inspector`, the
/// screen-parented chrome morph whose back/forward/home buttons navigate —
/// the history heads riding the demo.nav derivation — and whose board/pick
/// readout survives pan and board switches.
pub struct DemoSeed {
    pub screen: uuid::Uuid,
    pub board: uuid::Uuid,
    pub text_board: uuid::Uuid,
    pub graphics_board: uuid::Uuid,
    pub home_doc: uuid::Uuid,
    pub home_links: Vec<uuid::Uuid>,
    pub text_doc: uuid::Uuid,
    pub editor: uuid::Uuid,
    pub card: uuid::Uuid,
    pub gallery: uuid::Uuid,
    pub shape_a: uuid::Uuid,
    pub shape_b: uuid::Uuid,
    pub inspector: uuid::Uuid,
    /// The web REPL (ADR-0062): the session entity and the morph presenting
    /// it through `repl.session` — the repl gallery board's fresh-session
    /// variant, the shell's live REPL surface.
    pub repl_session: uuid::Uuid,
    pub repl: uuid::Uuid,
    /// The bitmap editor (ADR-0075): the specimen and the editor morph.
    pub icon: uuid::Uuid,
    pub bitmap_editor: uuid::Uuid,
    /// The font gallery (ADR-0078): the board and the character editor
    /// morph (the margin carets + the pencil over the headline's A).
    pub font_board: uuid::Uuid,
    pub font_editor: uuid::Uuid,
    /// The slideshow (ADR-0155/0156/0157): the deck instance, the editor
    /// board and its editor morph, and the presenter's remote chrome.
    pub slideshow_deck: uuid::Uuid,
    pub slideshow_board: uuid::Uuid,
    pub slideshow_editor: uuid::Uuid,
    pub slideshow_remote: uuid::Uuid,
}

/// Load the glossary source as one transaction plus the ident sync — the
/// REPL's `:load` mechanics minus the file IO, the web session's vocabulary
/// boot. The web host fetches the text from the serving origin at session
/// creation (ADR-0088: the browser boots from the served repo's live files,
/// failing loudly when a fetch fails — there is no bundled fallback); the
/// test harness reads the same file from disk and passes it here.
/// Returns whether it loaded: a correctness-mode reload over a log
/// whose replayed frames already carry the vocabulary skips (no churn — one
/// probe, no transaction); `force` re-lands definitions regardless (the
/// dev-mode edit-and-keep-state loop: boot with force, the carried
/// retracts re-land the edited source over the old frames).
pub fn load_glossary_text(m: &mut Machine, text: &str, force: bool) -> Result<bool, String> {
    // The freshness probe names the current vocabulary's newest requirement,
    // not just any glossary presence: a log recorded by an older core
    // replays with "ui.section" resolving, so probing it alone would strand
    // every session that predates a vocabulary change (the boot over a
    // pre-ui.screen.origin log rendered exactly that failure). The demo
    // namespace is not part of this probe — it lives in its own seed-once
    // file with its own probe (load_demo_text). When the probe fails, the
    // bundled source re-lands over the old frames — the loader's
    // replace-the-arity re-land, the dev-mode edit-and-keep-state mechanic,
    // sound in correctness mode too because the re-land is an ordinary
    // recorded transaction (the next boot's probe passes; the replay is
    // deterministic and converges).
    if !force
        && id(m, "ui.section").is_ok()
        && id(m, "ui.screen.origin").is_ok()
        && id(m, "ui.style.shadow").is_ok()
        && id(m, "ui.screen.navigate").is_ok()
        && id(m, "db.command").is_ok()
        && id(m, "ui.screen.mode").is_ok()
        && id(m, "ui.morph.place").is_ok()
        && id(m, "ui.view.palette").is_ok()
        && id(m, "ui.screen.spring.hold").is_ok()
        // ADR-0078's vocabulary is the freshness probe's newest requirement:
        // a log predating the face-content migration replays with everything
        // above resolving but styles carrying string-era faces — the re-land
        // retargets them to instance refs.
        && id(m, "ui.font.character").is_ok()
        // ADR-0104's vocabulary: a log predating the embed re-lands so the
        // driver's Ids resolve (ui.board gains its view clauses and the
        // viewport attr the assembly reads).
        && id(m, "ui.board.viewport").is_ok()
        && id(m, "ui.morph.mount").is_ok()
        // ADR-0111's vocabulary: a log predating the focused-row caret
        // re-lands so the editor views carry the ui.input.focused key and
        // the single-caret render discipline.
        && id(m, "ui.input.focused").is_ok()
        // ADR-0135's constructor registry: a log predating the registry
        // re-lands so the new flow's vocabulary resolves.
        && id(m, "db.create").is_ok()
        && id(m, "db.create.type").is_ok()
    {
        return Ok(false);
    }
    let provenance = crate::value::Value::string("the fetched glossary".to_string());
    let summary = crate::glossary::load_glossary_into(
        &mut m.db,
        &mut m.checkout,
        text,
        Some(provenance),
        crate::db::TxStamp::Fresh,
    )
    .map_err(|e| match e {
        crate::glossary::LoadError::Parse(errors) => {
            let first = &errors[0];
            format!("the fetched glossary failed to parse: {}", first.message)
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

/// Load the demo data (seed-once, vocabulary-gated): the probe — does
/// `demo.theme.classic` resolve, and does the stored demo carry the
/// current demo vocabulary ([`demo_definitions_fresh`])? — skips when the
/// session already carries the demo at the fetched file's definition
/// shape, whether from a previous boot's demo-file frames or from an
/// older log's glossary frames; either way the source never clobbers
/// stored demo state (the boards are content the user may have edited —
/// a hard reset re-seeds). `force` re-lands the definitions regardless
/// (the dev-mode edit-and-keep-state loop). A stale demo vocabulary
/// re-lands ONCE — the same replace-the-arity re-land the glossary's
/// freshness probe rides (ADR-0112's two-mint entity button reaching
/// sessions seeded before it; the re-land is an ordinary recorded
/// transaction, so content retracted from the seed — a closed demo morph
/// — returns with it, the glossary re-land's own property). The one
/// fork the posture cannot absorb — a log whose demo idents point at
/// entities this file's pinned ids disagree with — refuses the load; the
/// boot continues without it, loudly (hard reset to re-seed). Returns
/// whether it loaded.
/// The demo definitions' freshness probe, the glossary probe's demo-side
/// twin: does the stored `demo.morph.new.entity` carry the CURRENT
/// definition shape? ADR-0112's two-mint entity button widened the
/// command's shape to three members (screen, subject, editor) — a stored
/// two-member shape names a log seeded before the fix, and the seed-once
/// posture would otherwise strand it: the inspector's create tier keeps
/// minting the old self-referential editor forever. Any read failure
/// (the command absent, the shape datom absent or malformed) counts
/// stale — the load path re-lands, which is also the honest answer for a
/// log the probe cannot understand.
fn demo_definitions_fresh(m: &Machine) -> bool {
    let Ok(cmd) = id(m, "demo.morph.new.entity") else {
        return false;
    };
    let Ok(shape_attr) = id(m, "db.shape") else {
        return false;
    };
    let shaped = m
        .checkout
        .attr_values(cmd, shape_attr)
        .into_iter()
        .next()
        .and_then(|v| v.resolve_box().ok())
        .is_some_and(|(_, items)| items.len() == 3);
    if !shaped {
        return false;
    }
    // ADR-0135's constructor registry: the stored demo.morph.new.value must
    // carry its db.create membership — a log seeded before the registry
    // re-lands the demo definitions (the two-button create tier would
    // otherwise keep minting forever). Any read failure counts stale — the
    // load path re-lands, which is also the honest answer for a log the
    // probe cannot understand.
    let Ok(value_cmd) = id(m, "demo.morph.new.value") else {
        return false;
    };
    let Ok(create) = id(m, "db.create") else {
        return false;
    };
    let Ok(schema_attr) = id(m, "db.schema") else {
        return false;
    };
    if !m
        .checkout
        .attr_values(value_cmd, schema_attr)
        .into_iter()
        .any(|v| ref_of(&v) == create)
    {
        return false;
    }
    // ADR-0138's creation form: the stored demo must carry the bitmap
    // constructor's form view — a log seeded before it re-lands the demo
    // definitions once (the menu would otherwise keep listing two flows
    // forever). Any read failure counts stale — the load path re-lands,
    // which is also the honest answer for a log the probe cannot
    // understand.
    if id(m, "demo.form.bitmap").is_err() {
        return false;
    }
    // ADR-0139's pressed chrome: the stored demo must carry the button
    // gallery's pressed exhibits — a log seeded before them re-lands the
    // demo definitions once (the button page would otherwise keep painting
    // five exhibits forever). Any read failure counts stale — the load
    // path re-lands, which is also the honest answer for a log the probe
    // cannot understand.
    id(m, "demo.gallery.pressed").is_ok()
}

pub fn load_demo_text(m: &mut Machine, text: &str, force: bool) -> Result<bool, String> {
    if !force && id(m, "demo.theme.classic").is_ok() && demo_definitions_fresh(m) {
        return Ok(false);
    }
    let provenance = crate::value::Value::string("the fetched demo seed".to_string());
    match crate::glossary::load_glossary_into(
        &mut m.db,
        &mut m.checkout,
        text,
        Some(provenance),
        crate::db::TxStamp::Fresh,
    ) {
        Ok(summary) => {
            m.sync_ident_datoms();
            m.emit(format!(
                "view runtime: demo data loaded ({} entities minted, {} anonymous)\n",
                summary.entities_minted, summary.entities_anonymous
            ));
            Ok(true)
        }
        Err(
            e @ (crate::glossary::LoadError::DbIdMismatch { .. }
            | crate::glossary::LoadError::DbIdCollision { .. }),
        ) => {
            let _ = e.message();
            m.emit(
                "view runtime: the stored session's demo data predates the fetched demo file (ident fork) — hard reset to re-seed\n"
                    .to_string(),
            );
            Ok(false)
        }
        Err(e) => Err(match e {
            crate::glossary::LoadError::Parse(errors) => {
                format!(
                    "the fetched demo data failed to parse: {}",
                    errors[0].message
                )
            }
            e => e.message(),
        }),
    }
}

/// Load the bundled faces (ADR-0078 decision 2, the seed-once posture):
/// the probe skips a session whose log already carries the seed, `force`
/// replaces it. Rides the boot between the glossary (the instances are
/// glossary entries the seed's characters reference) and the demo (whose
/// styles reference the instances).
pub fn load_bundled_faces(m: &mut Machine, force: bool) -> Result<bool, String> {
    crate::faces::load_bundled_faces(m, force)
}

/// The outcome of one delivery (ADR-0054 decision 5/7).
#[derive(Debug)]
pub enum Delivery {
    /// No owning morph, or the view implements no `ui.view.handle` — the event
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
    /// The presented board's morphs in frame order (the plane's children).
    board_morphs: Vec<uuid::Uuid>,
    /// The screen's own morphs in frame order (the root's remaining
    /// children — viewport-fixed chrome, ADR-0055). Empty when chrome is
    /// suppressed ([`Driver::set_chrome`]) — nothing presents them.
    screen_morphs: Vec<uuid::Uuid>,
    /// Whether the assembly presents the screen's own morphs (the
    /// viewport-fixed chrome). On by default; the screenshot manifest's
    /// board carriers turn it off (ADR-0065).
    chrome: bool,
    /// The screen the assembly presents. `None` — the `ui.screen.root`
    /// singleton (the ordinary posture); set — an alternate screen entity
    /// rendered whole for its golden alone (`ui.screen.root.dark`, the
    /// dark-theme carrier). Render-only: the delivery half keeps
    /// addressing the singleton.
    presented: Option<uuid::Uuid>,
    /// The root's child table, built as the assembly interleaves the plane,
    /// the chrome shadows and frames (ADR-0057), and the chrome rings
    /// (ADR-0074) — recursive since the embed (ADR-0104): a plane or an
    /// embed-frame entry carries the table of the children its subtree
    /// frames, and every deeper frame's subtree resolves through the walk.
    root_children: ChildTable,
    /// Protocol section id → owning morph (frames and their subtrees; the
    /// root and the planes resolve to nothing — screen-level events drop
    /// unless a view owns them).
    owners: std::collections::HashMap<u64, uuid::Uuid>,
    /// Morph entity → its frame's protocol id (the focus-send translation).
    /// Sub-morphs inside embeds included (ADR-0104).
    frame_of: std::collections::HashMap<uuid::Uuid, u64>,
    /// Nested board-plane section id → the embed morph that owns it (the
    /// delivery side of ADR-0104 decision 4: the plane's scroll commit pans
    /// that embed, driver-handled like the base plane's). The base plane is
    /// not here — its scroll pans the screen.
    embed_planes: std::collections::HashMap<u64, uuid::Uuid>,
    /// The presented boards' root-coordinate offsets (ADR-0104 decision 5's
    /// chain arithmetic): the root point a board-local position displays at.
    /// The base board at −`ui.screen.origin`; each embed's board offset
    /// through its frame position and viewport.
    board_offsets: std::collections::HashMap<uuid::Uuid, (f64, f64)>,
    /// The presented embed frames' root rects, with the board each window's
    /// plane presents and its nesting depth — the cross-boundary move's
    /// containment search (deepest frame wins).
    embed_frames: Vec<EmbedFrameRect>,
    /// The tear-off stamps' section ids → release payloads (ADR-0141):
    /// rebuilt from the assembly's records every render, the release
    /// commit's payload source. Machine Values, driver-side only.
    tears: std::collections::HashMap<u64, TearStamp>,
    /// Every assembled morph frame's root rect (ADR-0142): the tear-off
    /// release's containment table, the embed frames included (their own
    /// frames are the structural spawn's targets).
    frame_rects: Vec<FrameRect>,
    /// The parked REPL stream (ADR-0062 decision 5): the detached execution
    /// state of the evaluation a submit started, waiting for enter-again.
    /// `None` — no evaluation in flight, or it exhausted/threw.
    repl_parked: Option<ParkedQuery>,
    /// The running evaluation's identity: the session and the input entry
    /// the eval stamps name. Parked steps keep appending to the same entry.
    repl_running: Option<(uuid::Uuid, uuid::Uuid)>,
    /// The high-water mark of command-stamped transactions already
    /// serviced: everything at or before it predates this driver, so a
    /// reload's replayed submit stamps are history, never re-answered
    /// (in-process v7 ids are monotonic — the same ordering `Db::checkout`'s
    /// replay already leans on).
    repl_high_water: uuid::Uuid,
}

/// One entry of an envelope child table: the owning morph (`None` for
/// machinery sections — the planes, the chrome shadows), whether the child
/// is a frame (the focus-send translation), and — when the child's subtree
/// contains deeper frames, which only planes and embed frames do — the
/// child table for the next path level. Indices are positions among
/// SECTION children, matching the reconciler's shadow paths (the assembly
/// only builds tables over children that are all sections, and view trees
/// whose roots are primitives carry no entries to misalign).
struct ChildEntry {
    owner: Option<uuid::Uuid>,
    frame: bool,
    children: Option<Box<ChildTable>>,
}

#[derive(Default)]
struct ChildTable {
    entries: Vec<ChildEntry>,
}

impl ChildTable {
    fn push(&mut self, owner: Option<uuid::Uuid>, frame: bool, children: Option<ChildTable>) {
        self.entries.push(ChildEntry {
            owner,
            frame,
            children: children.map(Box::new),
        });
    }

    /// The envelope walk (ADR-0054 decision 3/5, recursive per ADR-0104):
    /// a shadow path resolved against the assembly's own child tables. The
    /// walk descends while the current entry opens a child table (a plane
    /// or an embed frame); the terminal entry owns the section and carries
    /// the frame flag only there — a frame's view-tree sections resolve to
    /// the frame's morph with the flag off (they route to it, they are not
    /// its frame), the focus-send translation staying exact.
    fn resolve(&self, path: &[usize]) -> (Option<uuid::Uuid>, bool) {
        let mut table = self;
        for (i, idx) in path.iter().enumerate() {
            let Some(e) = table.entries.get(*idx) else {
                return (None, false); // a section the driver did not emit
            };
            if i + 1 == path.len() {
                return (e.owner, e.frame);
            }
            match &e.children {
                Some(t) => table = t,
                // subtree below a frame: the owner rides, the frame flag
                // does not (the old walk's `_ => false` arm, recursive now)
                None => return (e.owner, false),
            }
        }
        (None, false) // the empty path: the root
    }
}

/// One presented embed frame, root coordinates (ADR-0104 decision 5): the
/// window a cross-boundary release point is tested against.
pub(crate) struct EmbedFrameRect {
    /// The embed morph presenting the window.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    // the web shell's embeds table reads it
    pub(crate) morph: uuid::Uuid,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
    /// The board the window's plane presents.
    pub(crate) board: uuid::Uuid,
    /// Nesting depth (0 = embedded directly on the base board) — the
    /// deepest containing frame wins.
    pub(crate) depth: usize,
}

/// A tear-off stamp's release payload (ADR-0141): the stamped value and
/// view, and the ghost's size — the stamped section's own bounds, what the
/// outline previewed and what the spawn writes. Machine Values, driver-side
/// only: the wire carries the presence flag, never the payload.
#[derive(Clone)]
pub(crate) struct TearStamp {
    pub(crate) value: Value,
    pub(crate) view: Value,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

/// One assembled morph frame, root coordinates plus the frame's own
/// parent-relative position — the tear-off release's containment search
/// (ADR-0142): every frame is a candidate, the deepest containing frame
/// (chrome above the plane trees, deeper over shallower, walk order
/// breaking ties) receiving the release.
pub(crate) struct FrameRect {
    pub(crate) morph: uuid::Uuid,
    /// The board the frame's morph sits on (`None` — a screen-parented
    /// chrome morph, its coordinates already root coordinates).
    pub(crate) board: Option<uuid::Uuid>,
    /// The root rect (the containment test's input).
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
    /// The frame's position in its parent's coordinates (the drop
    /// clause's target-local conversion).
    pub(crate) px: f64,
    pub(crate) py: f64,
    /// Nesting depth among the plane trees (0 = a base-board frame);
    /// chrome frames rank above every plane frame regardless of depth —
    /// they paint above them, so a release point inside both is chrome's.
    pub(crate) depth: i32,
}

impl FrameRect {
    /// The fold's rank: chrome over the plane trees, deeper over
    /// shallower. Ties keep the first in walk order — the fold replaces
    /// only on strictly higher rank, the embed fold's rule.
    fn rank(&self) -> (u8, i32) {
        (self.board.is_none() as u8, self.depth)
    }
}

impl Driver {
    pub fn new(machine: Machine) -> Self {
        // Everything stamped before this driver exists predates it: a
        // reload's replayed submit commands are log history, not intent
        // (ADR-0062 decision 4 — the boundary answers commands, never
        // replays them).
        let repl_high_water = machine
            .checkout
            .datoms(None, Some(crate::idents::DB_TX_COMMAND), None)
            .map(|d| d.tx)
            .max()
            .unwrap_or_else(uuid::Uuid::nil);
        Driver {
            machine,
            reconciler: Reconciler::new(),
            board_morphs: Vec::new(),
            screen_morphs: Vec::new(),
            chrome: true,
            presented: None,
            root_children: ChildTable::default(),
            owners: std::collections::HashMap::new(),
            frame_of: std::collections::HashMap::new(),
            embed_planes: std::collections::HashMap::new(),
            board_offsets: std::collections::HashMap::new(),
            embed_frames: Vec::new(),
            tears: std::collections::HashMap::new(),
            frame_rects: Vec::new(),
            repl_parked: None,
            repl_running: None,
            repl_high_water,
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

    /// The board plane section's protocol id (shadow path [0]) — machinery's
    /// section, never a morph's (ADR-0055).
    pub fn board_plane_id(&self) -> Option<u64> {
        self.reconciler
            .shadow_paths()?
            .into_iter()
            .find(|(path, _)| path.as_slice() == [0])
            .map(|(_, id)| id)
    }

    /// The morph envelope: morph entity → its frame section's protocol id
    /// (the assembly-built table). The web rects hook ([`crate::web`]'s
    /// `ment_rects`) joins it with the compositor's section geometry.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn frame_of(&self) -> &std::collections::HashMap<uuid::Uuid, u64> {
        &self.frame_of
    }

    /// The presented embeds (ADR-0104): the nested plane's protocol id →
    /// its embed morph. The web shell ships the table — joined with the
    /// frame sizes ([`Self::embed_frames`]) — with every batch; the
    /// client's gesture engine pans the embed whose plane wins a press or
    /// a wheel (the pre-clamp mirror of `pan_embed`'s arithmetic).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn embed_planes(&self) -> &std::collections::HashMap<u64, uuid::Uuid> {
        &self.embed_planes
    }

    /// The presented embed frames' root rects (ADR-0104 decision 5).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn embed_frames(&self) -> &[EmbedFrameRect] {
        &self.embed_frames
    }

    /// Sets whether the assembly presents the screen's own morphs (the
    /// viewport-fixed chrome and its shadow/frame pairs, ADR-0057). On by
    /// default. The screenshot manifest's board carriers turn it off: a
    /// board golden is the board page alone, the floating chrome a viewport
    /// artifact that would drift over every gallery page (ADR-0065).
    pub fn set_chrome(&mut self, on: bool) {
        self.chrome = on;
    }

    /// Presents `screen` instead of the `ui.screen.root` singleton — the
    /// screenshot manifest's alternate screen carriers (`ui.screen.root.dark`,
    /// the dark-theme golden): viewport, theme, board, history, mode, and
    /// chrome enumeration all read the presented screen. The delivery half
    /// still addresses the singleton — an alternate screen is rendered,
    /// never interacted with.
    pub fn set_screen(&mut self, screen: uuid::Uuid) {
        self.presented = Some(screen);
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
        let render_t0 = crate::perf::phases_enabled().then(std::time::Instant::now);
        let m = &mut self.machine;
        let ids = Ids::resolve(m)?;

        // The screen: the root section — position (0,0), viewport from
        // ui.screen.size, theme from the presented screen (ADR-0100: a user
        // preference, navigation never touches it — absent theme: the
        // compositor's default, the existing fallback posture). The
        // presented screen is the `ui.screen.root` singleton unless
        // [`Driver::set_screen`] named an alternate (the dark golden).
        let screen = match self.presented {
            Some(s) => s,
            None => id(m, "ui.screen.root")?,
        };
        let size = one_attr(m, screen, ids.screen_size, "ui.screen.size")?;
        let viewport = size;
        let mut root_props = PropBuilder::new();
        root_props.set(ids.sec_position, geometry(ids.point, 0.0, 0.0));
        root_props.set(ids.sec_size, viewport.clone());
        let mut children = Vec::new();
        if let Some(theme) = m
            .checkout
            .attr_values(screen, ids.screen_theme)
            .into_iter()
            .next()
        {
            root_props.set(ids.sec_theme, theme);
        }
        // The backdrop (ADR-0100): a full-viewport rect in the background
        // style — the first draw under the root, so every later child (the
        // plane, the chrome) paints over it and the plane's derived extent
        // never has to cover the viewport. Theme-resolved at draw time (the
        // style's fill is the background slot): a set_theme re-render
        // recolors it. A primitive, so the envelope table's section paths
        // are unchanged — primitives carry no protocol ids, and the
        // reconciler matches children by index among their kind.
        let mut background = PropBuilder::new();
        background.set(ids.rect_position, geometry(ids.point, 0.0, 0.0));
        background.set(ids.rect_size, viewport);
        background.set(
            ids.rect_style,
            Value::box_(ids.background_style, Vec::new()),
        );
        children.push(Value::box_(ids.ui_rect, vec![background.into_map()]));

        let board = m
            .checkout
            .attr_values(screen, ids.screen_board)
            .into_iter()
            .next();
        let board_id = board.as_ref().map(|b| ref_of(b));
        // The interaction mode (ADR-0070): select is database state the
        // assembly reads — plane-child frames opt into the editing captures
        // and the selected morph gets its ring. Absent is browse.
        let select_mode = m
            .checkout
            .attr_values(screen, ids.screen_mode)
            .into_iter()
            .next()
            .is_some_and(|v| ref_of(&v) == ids.mode_select);
        let selected = if select_mode {
            m.checkout
                .attr_values(screen, ids.screen_selected)
                .into_iter()
                .next()
                .map(|v| ref_of(&v))
        } else {
            None
        };
        // The hidden layers (ADR-0076): `ui.screen.hidden` — one datom per
        // hidden layer, absent = all visible (the ordinary-signal
        // convention). The machinery implements the hiding (the ADR-0070
        // stance): views never read it. Board hidden empties the plane (the
        // section stays — the client's cached pan anchor and the theme ride);
        // chrome hidden suppresses the shadow/frame pairs — the
        // `set_chrome` walk the screenshot suite's board carriers drive.
        let hidden: std::collections::HashSet<uuid::Uuid> = m
            .checkout
            .attr_values(screen, ids.screen_hidden)
            .into_iter()
            .map(|v| ref_of(&v))
            .collect();
        let board_hidden = hidden.contains(&ids.layer_board);
        let chrome_hidden = hidden.contains(&ids.layer_chrome);
        let mut board_morphs: Vec<uuid::Uuid> = Vec::new();
        let mut screen_morphs: Vec<uuid::Uuid> = Vec::new();
        let mut containment: Vec<String> = Vec::new();
        for e in m.checkout.entities_with(ids.morph_parent) {
            let parent = m
                .checkout
                .attr_values(e, ids.morph_parent)
                .into_iter()
                .next()
                .map(|p| ref_of(&p));
            if parent == board_id {
                board_morphs.push(e);
            } else if parent == Some(screen) {
                screen_morphs.push(e);
            }
        }
        board_morphs.sort_unstable();
        screen_morphs.sort_unstable();
        // Layer suppression (ADR-0076): the enumeration stands, but a hidden
        // layer presents nothing — the board's frames stay off the plane,
        // the chrome's shadow/frame pairs stay off the root. The screenshot
        // suite's chrome flag rides the same walk (`set_chrome`), so the
        // stored attr and the carrier flag compose.
        self.board_morphs = if board_hidden {
            Vec::new()
        } else {
            board_morphs.clone()
        };
        // Chrome suppression (the screenshot suite's board carriers): the
        // enumeration stands, but nothing presents it — no shadow/frame
        // pairs over the page, no frames in the envelope table.
        self.screen_morphs = if self.chrome && !chrome_hidden {
            screen_morphs.clone()
        } else {
            Vec::new()
        };

        // The board plane section (ADR-0055): positioned at −ui.screen.origin,
        // sized to the derived extent (the bounding box over the board's
        // morphs — boards carry no stored geometry). Pan moves one section;
        // the frames keep their stored coordinates. An absent board renders
        // an empty scene (no plane). The plane is machinery's — root child
        // 0, ahead of the chrome's shadow/frame pairs (ADR-0057). The plane
        // recursion (ADR-0104): an embed frame's subtree splices a nested
        // plane with the sub-board's frames, one walk shared by every level.
        let mut root_children = ChildTable::default();
        let mut embed_plane_paths: Vec<(Vec<usize>, uuid::Uuid)> = Vec::new();
        let mut board_offsets: std::collections::HashMap<uuid::Uuid, (f64, f64)> =
            std::collections::HashMap::new();
        let mut embed_frames: Vec<EmbedFrameRect> = Vec::new();
        let mut tear_paths: Vec<(Vec<usize>, TearStamp)> = Vec::new();
        let mut frame_rects: Vec<FrameRect> = Vec::new();
        if let Some(board_id) = board_id {
            let origin = m
                .checkout
                .attr_values(screen, ids.screen_origin)
                .into_iter()
                .next();
            let (ox, oy) = match &origin {
                Some(v) => stored_pair(&ids, v).unwrap_or((0.0, 0.0)),
                None => (0.0, 0.0),
            };
            let (ew, eh) = presented_extent(m, &ids, board_id);
            // The resize rings (ADR-0074) wrap the outermost morphs: in
            // select mode the plane grows by the stroke so their low/right
            // bands paint inside the plane's clip. pan_screen pads the pan
            // clamp to match (the client's pre-clamp reads this plane's
            // size, so the two arithmetics must agree).
            let ring_pad = if select_mode {
                render::RESIZE_RING_STROKE
            } else {
                0.0
            };
            let mut plane = PropBuilder::new();
            plane.set(ids.sec_position, geometry(ids.point, -ox, -oy));
            plane.set(
                ids.sec_size,
                geometry(ids.size, ew + ring_pad, eh + ring_pad),
            );
            // The plane's capture set (ADR-0055 decision 6): presses begin
            // pan drags (the compositor's grab), scroll commits pan — both
            // machinery-handled; the driver drops what it does not pan on.
            // The nested planes carry the same set (ADR-0104 decision 4);
            // the scrolled capture is also the drag-frame walk's plane
            // recognition, recursively.
            let mut kinds = im::OrdMap::new();
            kinds.insert(Value::box_(ids.event_pointer_down, Vec::new()), None);
            kinds.insert(Value::box_(ids.event_scrolled, Vec::new()), None);
            plane.set(
                ids.sec_capture,
                Value::box_(ids.ui_capture, vec![Value::map(kinds)]),
            );
            let mut plane_table = ChildTable::default();
            let mut plane_children = Vec::new();
            // The board's chain offset (ADR-0104 decision 5): the base
            // board displays at −ui.screen.origin. A hidden board layer
            // skips the walk entirely — no frames, no rings, no view
            // invocations; the plane renders empty but present, its
            // protocol id (the client's cached pan anchor) unmoved
            // (ADR-0076). The offset stands either way: it is the board's
            // display position, not a presented-content fact.
            board_offsets.insert(board_id, (-ox, -oy));
            if !board_hidden {
                let mut ctx = AssemblyCtx {
                    select_mode,
                    selected,
                    ancestors: vec![board_id],
                    path: vec![0],
                    offsets: &mut board_offsets,
                    embed_frames: &mut embed_frames,
                    embed_plane_paths: &mut embed_plane_paths,
                    tears: &mut tear_paths,
                    frames: &mut frame_rects,
                    containment: &mut containment,
                };
                for morph in &board_morphs {
                    assemble_morph_frame(
                        m,
                        &ids,
                        *morph,
                        &mut ctx,
                        &mut plane_table,
                        &mut plane_children,
                        (-ox, -oy),
                    )?;
                }
            }
            children.push(Value::box_(
                ids.ui_section,
                vec![plane.into_map(), Value::list(plane_children)],
            ));
            root_children.push(None, false, Some(plane_table));
        }
        // The chrome layer's suppression (ADR-0076) rides the same gate as
        // the screenshot suite's flag: hidden chrome presents no shadow/
        // frame pairs, and the envelope walk below sees none of them. The
        // chrome frames walk the same recursive assembly the plane's do
        // (ADR-0104): a screen-parented embed — a window in the viewport-
        // fixed chrome — splices its plane exactly as a board embed does,
        // its chain offset rooted at the screen coordinates.
        if self.chrome && !chrome_hidden {
            let mut ctx = AssemblyCtx {
                select_mode,
                selected,
                ancestors: Vec::new(),
                path: Vec::new(),
                offsets: &mut board_offsets,
                embed_frames: &mut embed_frames,
                embed_plane_paths: &mut embed_plane_paths,
                tears: &mut tear_paths,
                frames: &mut frame_rects,
                containment: &mut containment,
            };
            for morph in &screen_morphs {
                assemble_morph_frame(
                    m,
                    &ids,
                    *morph,
                    &mut ctx,
                    &mut root_children,
                    &mut children,
                    (0.0, 0.0),
                )?;
            }
        }
        self.root_children = root_children;
        for line in containment {
            m.emit(format!("{line}\n"));
        }

        let assembly_t = render_t0.map(|t0| t0.elapsed());
        let asm_glyphs = crate::perf::phases_enabled().then(crate::perf::resolves::take_glyphs);
        let reconcile_t0 = crate::perf::phases_enabled().then(std::time::Instant::now);
        let root = Value::box_(
            ids.ui_section,
            vec![root_props.into_map(), Value::list(children)],
        );
        let mut msgs = self.reconciler.reconcile(m, &root)?;
        let reconcile_t = reconcile_t0.map(|t| t.elapsed());

        // The envelope table: the driver built the frames, so the
        // section-id → morph mapping is its own assembly walked through the
        // shadow (ADR-0054 decision 3/5). Path [] is the root; deeper paths
        // resolve through the recursive child tables (ADR-0104): the plane
        // and every embed frame open the next level, a frame's view-tree
        // sections belong to the frame's morph, and the frame flag rides
        // the entry (the focus-send translation).
        self.owners.clear();
        self.frame_of.clear();
        self.embed_planes.clear();
        if let Some(paths) = self.reconciler.shadow_paths() {
            for (path, id) in paths {
                let (owner, frame) = self.root_children.resolve(&path);
                if let Some(morph) = owner {
                    if frame {
                        self.frame_of.insert(morph, id);
                    }
                    self.owners.insert(id, morph);
                }
            }
        }
        // The nested planes' delivery addresses (ADR-0104 decision 4): the
        // assembly recorded each embed's shadow path; the reconciler's ids
        // turn them into the section ids the scroll commits arrive under.
        for (path, morph) in &embed_plane_paths {
            if let Some((_, id)) = self
                .reconciler
                .shadow_paths()
                .and_then(|paths| paths.iter().find(|(p, _)| p == path).cloned())
            {
                self.embed_planes.insert(id, *morph);
            }
        }
        // The tear stamps' delivery addresses (ADR-0141): the assembly
        // recorded each stamped section's shadow path; the reconciler's ids
        // turn them into the section ids the release commits arrive under.
        // Rebuilt fresh every render — a re-render that moved a stamp gives
        // it the new section id, and a stamp that vanished resolves to
        // nothing (the release declines honestly).
        self.tears.clear();
        if !tear_paths.is_empty() {
            if let Some(paths) = self.reconciler.shadow_paths() {
                for (path, stamp) in &tear_paths {
                    if let Some((_, id)) = paths.iter().find(|(p, _)| p == path) {
                        self.tears.insert(*id, stamp.clone());
                    }
                }
            }
        }
        self.board_offsets = board_offsets;
        self.embed_frames = embed_frames;
        self.frame_rects = frame_rects;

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
        if let (Some(t0), Some(recon)) = (render_t0, reconcile_t) {
            let total = t0.elapsed();
            let envelope = total - recon - assembly_t.unwrap_or_default();
            let mut parts = vec![
                ("total", crate::perf::us(total)),
                (
                    "assembly(views+ids)",
                    crate::perf::us(assembly_t.unwrap_or_default()),
                ),
                ("reconcile", crate::perf::us(recon)),
                ("envelope+sends", crate::perf::us(envelope)),
            ];
            if let Some((scanned, lookups)) = asm_glyphs {
                parts.push(("view_glyph_scanned", scanned.to_string()));
                parts.push(("view_glyph_lookups", lookups.to_string()));
            }
            crate::perf::phase_line("render", &parts);
        }
        Ok(msgs)
    }

    /// Deliver one routed event (ADR-0054 decision 5): resolve the owning
    /// frame, establish the provide extent, send. The caller batches:
    /// deliver to quiescence, then `render`.
    pub fn deliver(&mut self, ev: &render::Event) -> Result<Delivery, String> {
        use render::EventKind;
        let plane = self.board_plane_id();
        let m = &mut self.machine;

        // The board plane is machinery's (ADR-0055 decision 6): its scroll
        // commits pan — driver-handled, viewport geometry being machinery's
        // domain exactly as resize is — and every other kind drops
        // (undelivered is a normal outcome; the plane's presses and moves
        // serve the browser's provisional pan gesture, no handler involved).
        if Some(ev.section) == plane {
            return match &ev.kind {
                EventKind::Scrolled(origin) => {
                    pan_screen(m, origin.x, origin.y)?;
                    Ok(Delivery::Delivered(1))
                }
                _ => Ok(Delivery::Dropped),
            };
        }

        // The nested board planes are machinery's the same way (ADR-0104
        // decision 4): the section-id → embed morph mapping is assembly-
        // built, and the scroll commit pans that embed — `ui.board.viewport`
        // clamped against the sub-board's extent minus the frame interior.
        if let Some(embed_morph) = self.embed_planes.get(&ev.section).copied() {
            return match &ev.kind {
                EventKind::Scrolled(origin) => {
                    pan_embed(m, embed_morph, origin.x, origin.y)?;
                    Ok(Delivery::Delivered(1))
                }
                _ => Ok(Delivery::Dropped),
            };
        }

        let ids = Ids::resolve(m)?;
        let Some(morph) = self.owners.get(&ev.section).copied() else {
            return Ok(Delivery::Dropped); // a section the driver did not emit
        };
        // The tear-off press (ADR-0141): a press on a drag-stamped section
        // is the tear gesture's first half — machinery's, and nothing
        // commits at the press (no select: pressing a cell pulls content
        // out of the table, it does not arrange it; the zero-delta release
        // commits nothing, v1 a cell click is nothing).
        let tear_press =
            matches!(&ev.kind, EventKind::PointerDown(_)) && self.tears.contains_key(&ev.section);
        // The select mode's delivery half (ADR-0070 decision 2, as amended):
        // routed events on every morph but the palette are machinery's — the
        // press selects (the standard `ui.screen.select` executing
        // machinery-side, the `pan_screen` precedent: the gesture is
        // machinery's, so its commit's handler is too), the move commit
        // places (the promoted `ui.morph.place`), and everything view-bound —
        // click commits, pointer streams, keys routed to a section focused
        // while browse held the grab — drops. The palette (the morph
        // presenting a `ui.view.palette` view) is exempt: its presses stay
        // view-bound so its rows dispatch and it never selects itself.
        if select_mode(m)? && !palette_exempt(m, &ids, morph)? {
            return match &ev.kind {
                EventKind::PointerDown(_) if tear_press => Ok(Delivery::Delivered(0)),
                EventKind::PointerDown(_) => {
                    let cmd = Value::box_(
                        ids.screen_select,
                        vec![
                            Value::box_(ids.screen_root, Vec::new()),
                            Value::box_(morph, Vec::new()),
                        ],
                    );
                    machinery_execute(m, cmd)?;
                    Ok(Delivery::Delivered(1))
                }
                EventKind::Moved(p) => {
                    // The move commit (ADR-0070 decision 5's `ui.morph.place`),
                    // with the embed-era boundary check (ADR-0104 decision 5):
                    // the payload is the drag frame's new position in its
                    // parent's coordinates; converted to root coordinates
                    // through the presented-board chain, it names the deepest
                    // embed frame containing it — or the base board. A release
                    // on a different plane re-parents (`ui.morph.mount`) with
                    // the position converted back down the target's chain; the
                    // same-plane release places as always. Chrome morphs have
                    // no presented-board chain and place as always.
                    //
                    // The drop pre-pass runs first (ADR-0143 as amended): the
                    // deepest frame under the release point runs its view's
                    // drop clause with the dragged morph's value — acceptance
                    // consumes the gesture (the value lands, the morph stays
                    // put), decline is not a commit and the gesture remains
                    // what it always was, a move: the placement path below
                    // runs exactly as before. A plain drag carries the drop
                    // intent implicitly; no modifier, no second gesture.
                    {
                        let drag_parent = m
                            .checkout
                            .attr_values(morph, ids.morph_parent)
                            .into_iter()
                            .next()
                            .map(|v| ref_of(&v));
                        let root = drag_parent.and_then(|b| self.board_offsets.get(&b).copied());
                        let (rx, ry) = match root {
                            Some((ox, oy)) => (p.x + ox, p.y + oy),
                            None => (p.x, p.y),
                        };
                        let n = drop_pre_pass(
                            m,
                            &self.frame_rects,
                            &self.board_offsets,
                            morph,
                            render::Point::new(rx, ry),
                        )?;
                        if n > 0 {
                            return Ok(Delivery::Delivered(n));
                        }
                    }
                    let parent = m
                        .checkout
                        .attr_values(morph, ids.morph_parent)
                        .into_iter()
                        .next()
                        .map(|v| ref_of(&v));
                    let plane_offset = parent.and_then(|b| self.board_offsets.get(&b).copied());
                    let cmd = match (parent, plane_offset) {
                        (Some(parent_board), Some((offx, offy))) => {
                            let rx = p.x + offx;
                            let ry = p.y + offy;
                            let target = self.embed_frames.iter().fold(None, |acc, f| {
                                let inside =
                                    rx >= f.x && rx < f.x + f.w && ry >= f.y && ry < f.y + f.h;
                                let deeper = acc.is_none_or(|(_, d)| f.depth > d);
                                if inside && deeper {
                                    Some((f.board, f.depth))
                                } else {
                                    acc
                                }
                            });
                            let base = m
                                .checkout
                                .attr_values(ids.screen_root, ids.screen_board)
                                .into_iter()
                                .next()
                                .map(|v| ref_of(&v));
                            let target_board = target.map(|(b, _)| b).or(base);
                            match target_board {
                                Some(board) if board != parent_board => {
                                    // Cross-boundary: the release point expressed
                                    // in the target board's coordinates (the same
                                    // root point, the target chain's offset).
                                    let toff = self.board_offsets.get(&board).copied();
                                    match toff {
                                        Some((tx, ty)) => Value::box_(
                                            ids.morph_mount,
                                            vec![
                                                Value::box_(morph, Vec::new()),
                                                Value::box_(board, Vec::new()),
                                                geometry(ids.point, rx - tx, ry - ty),
                                            ],
                                        ),
                                        None => Value::box_(
                                            ids.morph_place,
                                            vec![
                                                Value::box_(morph, Vec::new()),
                                                geometry(ids.point, p.x, p.y),
                                            ],
                                        ),
                                    }
                                }
                                _ => Value::box_(
                                    ids.morph_place,
                                    vec![
                                        Value::box_(morph, Vec::new()),
                                        geometry(ids.point, p.x, p.y),
                                    ],
                                ),
                            }
                        }
                        _ => Value::box_(
                            ids.morph_place,
                            vec![
                                Value::box_(morph, Vec::new()),
                                geometry(ids.point, p.x, p.y),
                            ],
                        ),
                    };
                    machinery_execute(m, cmd)?;
                    Ok(Delivery::Delivered(1))
                }
                EventKind::Resized(r) => {
                    // The resize commit (ADR-0074): the payload is the ring's
                    // new rect in its parent's coordinates — the frame's rect
                    // is the ring inset by the stroke. One command, one
                    // transaction; top- and left-edge resizes arrive already
                    // position-compensated (the commit's anchor arithmetic),
                    // the moving edges already snapped, the 1×1 frame floor
                    // already clamped in ring space.
                    let s = render::RESIZE_RING_STROKE;
                    let cmd = Value::box_(
                        ids.morph_resize,
                        vec![
                            Value::box_(morph, Vec::new()),
                            geometry(ids.point, r.x + s, r.y + s),
                            geometry(ids.size, r.w - 2.0 * s, r.h - 2.0 * s),
                        ],
                    );
                    machinery_execute(m, cmd)?;
                    Ok(Delivery::Delivered(1))
                }
                EventKind::Torn(p) => {
                    // The tear-off release (ADR-0141/0142): the stamped
                    // section's payload resolves the release — the deepest
                    // frame containing the point runs its view's drop
                    // clause (an embed window: the structural spawn one
                    // level down), no frame at all: the presented board
                    // spawns, everything else declines silently.
                    let n = tear_release(
                        m,
                        &self.tears,
                        &self.frame_rects,
                        &self.board_offsets,
                        ev.section,
                        *p,
                    )?;
                    Ok(Delivery::Delivered(n))
                }
                _ => Ok(Delivery::Dropped),
            };
        }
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
            EventKind::Click { at, tag } => click_box(m, at, tag.as_deref())?,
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
            // A scroll commit addressed to a morph (a view that asked for
            // scroll): the pinned payload is the point — here the origin as
            // sent; the plane's own commits never reach this arm (the plane
            // is machinery's, ADR-0055).
            EventKind::Scrolled(p) => event_box(m, "ui.event.scrolled", p)?,
            // The pure-local move gesture's commit (ADR-0061): the drag
            // frame's new position in the frame's parent's coordinates —
            // the machine reads it straight into ui.morph.position.
            EventKind::Moved(p) => event_box(m, "ui.event.moved", p)?,
            // The pure-local resize gesture's commit (ADR-0074): the drag
            // frame's new rect as position + size pairs. A view-bound
            // delivery (a view opting in grabber-exact) receives it like any
            // event; select-mode ring commits never reach this arm — the
            // machinery mask above handles them first.
            EventKind::Resized(r) => Value::box_(
                id(m, "ui.event.resized")?,
                vec![geometry(ids.point, r.x, r.y), geometry(ids.size, r.w, r.h)],
            ),
            // The tear-off release never reaches the view-bound arm: the
            // select-mode machinery block above intercepts it (ADR-0141),
            // and outside select mode the stamp is absent so no tear grab
            // can exist. Dropped keeps the match total.
            EventKind::Torn(_) => return Ok(Delivery::Dropped),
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
        // The REPL boundary rides every delivery (ADR-0062 decision 4): a
        // submit/next stamp this delivery committed is answered here, before
        // the caller's next render — the entries appear in the same batch.
        self.service_repl()?;
        Ok(outcome)
    }

    // ------------------------------------------------------------------
    // the REPL boundary (ADR-0062 decision 4): the driver answers the
    // stamped commands

    /// Answer the newly committed REPL command stamps: a
    /// `repl.session.submit` starts the evaluation (one solution, then
    /// park); a `repl.session.next` resumes the parked stream for one more.
    /// Every other stamp passes untouched. The boundary-internal write path
    /// (ADR-0049 decision 5) appends the result entries, stamped with
    /// `repl.session.eval`.
    pub fn service_repl(&mut self) -> Result<(), String> {
        let mut stamped: Vec<(uuid::Uuid, Value)> = self
            .machine
            .checkout
            .datoms(None, Some(crate::idents::DB_TX_COMMAND), None)
            .filter(|d| d.tx > self.repl_high_water)
            .map(|d| (d.tx, d.value.clone()))
            .collect();
        stamped.sort_by_key(|(tx, _)| *tx);
        for (tx, command) in stamped {
            self.repl_high_water = tx;
            self.answer_repl(&command)?;
        }
        Ok(())
    }

    /// Decode one stamped command: the REPL heads are answered, everything
    /// else passes.
    fn answer_repl(&mut self, command: &Value) -> Result<(), String> {
        let (submit, next) = {
            let m = &self.machine;
            (id(m, "repl.session.submit")?, id(m, "repl.session.next")?)
        };
        let ValueData::Box { id: head, items } = &*command.0 else {
            return Ok(());
        };
        if *head == submit && items.len() == 3 {
            return self.answer_submit(ref_of(&items[0]), ref_of(&items[1]), ref_of(&items[2]));
        }
        if *head == next && items.len() == 1 {
            return self.answer_next(ref_of(&items[0]));
        }
        Ok(())
    }

    /// The submit answer: parse, lower, seed the env, ask — and take the
    /// first solution step (the remaining stream parks for enter-again).
    /// Parse and lowering failures do not append here: the submit batch's
    /// classification (ADR-0063 decision 6's no-veto rule) already recorded
    /// the structured error entry in the same transaction, and batch and
    /// driver run the same parser over the same state — a failure reaching
    /// this branch would mean the batch's record and this parse disagree,
    /// which is an engine defect, not transcript data. The intent lands
    /// (repl_running, the parked-stream supersession) either way.
    fn answer_submit(
        &mut self,
        session: uuid::Uuid,
        entry: uuid::Uuid,
        _error_entry: uuid::Uuid,
    ) -> Result<(), String> {
        // A fresh evaluation supersedes any parked stream: its tasks are
        // dropped, never resumed — no effects performed (the cancellation
        // model) — and its input entry is the running evaluation's stamp
        // target.
        self.repl_parked = None;
        self.repl_running = Some((session, entry));
        // The source rides the input entry the submit appended — the buffer
        // attr is already cleared by the submit's own batch, so the entry's
        // value is the only honest reading of the intent.
        let src = {
            let m = &self.machine;
            let value_attr = id(m, "repl.entry.value")?;
            let v = one_attr(m, entry, value_attr, "repl.entry.value")?;
            v.resolve_string()
                .map(|s| s.to_string())
                .map_err(|_| "the REPL input entry's value is not a string".to_string())?
        };
        let items = match crate::parser::parse_top(&src) {
            Ok(items) => items,
            // The batch recorded the structured error entry (ADR-0063
            // decision 6's no-veto rule); this branch is unreachable unless
            // the two parses of the same source disagree — an engine defect.
            // Nothing to append, nothing to evaluate.
            Err(_) => return Ok(()),
        };
        let lowered = {
            let m = &mut self.machine;
            // The attr-pattern head table (ADR-0121): the session basis is
            // the live read at define time — the same snapshot the ask's
            // reads will serve.
            let attrs = m.checkout.recorded_attr_ids();
            crate::interp::lower::lower_with_attrs(&items, &mut m.idents, &attrs)
        };
        let (predicate, named) = match lowered {
            Ok(pair) => pair,
            Err(_) => return Ok(()),
        };
        // The env seeding (ADR-0062 decision 3): the session's bindings
        // unify into the goal's same-named variables before evaluation —
        // resubmitting a line re-poses it against the bindings it produced.
        let seeds = {
            let m = &self.machine;
            let env_attr = id(m, "repl.session.env")?;
            let mut seeds = Vec::new();
            if let Some(v) = m.checkout.attr_values(session, env_attr).into_iter().next() {
                if let ValueData::Map(entries) = &*v.0 {
                    for (k, bound) in entries.iter() {
                        if let (ValueData::String(name), Some(bv)) = (&*k.0, bound) {
                            if let Some((_, vid)) = named.iter().find(|(n, _)| n == name) {
                                seeds.push((vid.clone(), bv.clone()));
                            }
                        }
                    }
                }
            }
            seeds
        };
        let sols = self.machine.ask_seeded(predicate, named, seeds);
        let (outcome, emitted, parked) = repl_step_outcome(sols);
        self.append_repl_step(session, entry, &emitted, outcome)?;
        self.repl_parked = parked;
        Ok(())
    }

    /// The `;` answer: resume the parked stream for one more solution.
    /// Nothing parked — a reload, or no evaluation in flight — is a no-op
    /// (the volatile-stream stance, ADR-0062 decision 5: effects do not
    /// replay, so re-submission is the way to walk the solutions again).
    fn answer_next(&mut self, session: uuid::Uuid) -> Result<(), String> {
        let Some((run_session, entry)) = self.repl_running else {
            return Ok(());
        };
        if run_session != session {
            return Ok(());
        }
        let Some(parked) = self.repl_parked.take() else {
            return Ok(());
        };
        let sols = self.machine.resume_query(parked);
        let (outcome, emitted, parked) = repl_step_outcome(sols);
        self.append_repl_step(run_session, entry, &emitted, outcome)?;
        self.repl_parked = parked;
        Ok(())
    }

    /// Append one evaluation step: the drained `log` lines ahead of the
    /// outcome entry, the counter advanced, the env update riding the same
    /// transaction — one step, one transaction, stamped with the boundary
    /// evaluation's command (ADR-0062 decision 4).
    fn append_repl_step(
        &mut self,
        session: uuid::Uuid,
        entry: uuid::Uuid,
        emitted: &[String],
        outcome: ReplOutcome,
    ) -> Result<(), String> {
        let mut entries: Vec<(uuid::Uuid, Value, Value)> = Vec::new();
        let output = {
            let m = &self.machine;
            id(m, "repl.entry.output")?
        };
        for line in emitted {
            entries.push((
                crate::ids::now_v7(),
                Value::box_(output, Vec::new()),
                Value::string(line.clone()),
            ));
        }
        let mut env_update: Option<Value> = None;
        match outcome {
            ReplOutcome::Solution(bindings) => {
                // Ground bindings only — the store's ground-before-assert
                // discipline; a variable bound to a variable stays out of
                // the entry and the env alike (the placeholder reading,
                // ADR-0062 decision 3). None grounded: the step reads as
                // ok(), the CLI's bindings-empty line.
                let grounded: Vec<(String, Value)> =
                    bindings.into_iter().filter(|(_, v)| v.ground()).collect();
                if grounded.is_empty() {
                    let ok = {
                        let m = &self.machine;
                        id(m, "ok")?
                    };
                    entries.push((
                        crate::ids::now_v7(),
                        Value::box_(output, Vec::new()),
                        Value::box_(ok, Vec::new()),
                    ));
                } else {
                    let mut map = im::OrdMap::new();
                    for (name, v) in &grounded {
                        map.insert(Value::string(name.clone()), Some(v.clone()));
                    }
                    entries.push((
                        crate::ids::now_v7(),
                        Value::box_(output, Vec::new()),
                        Value::map(map.clone()),
                    ));
                    // The accepted solution updates the env (SWI semantics:
                    // taking a solution is accepting its bindings).
                    let m = &self.machine;
                    let env_attr = id(m, "repl.session.env")?;
                    let mut new_env = m
                        .checkout
                        .attr_values(session, env_attr)
                        .into_iter()
                        .next()
                        .and_then(|v| match &*v.0 {
                            ValueData::Map(xs) => Some(xs.clone()),
                            _ => None,
                        })
                        .unwrap_or_default();
                    let old_env = new_env.clone();
                    for (name, v) in &grounded {
                        new_env.insert(Value::string(name.clone()), Some(v.clone()));
                    }
                    if new_env != old_env {
                        env_update = Some(Value::map(new_env));
                    }
                }
            }
            ReplOutcome::Exhausted => {
                let fail = {
                    let m = &self.machine;
                    id(m, "fail")?
                };
                entries.push((
                    crate::ids::now_v7(),
                    Value::box_(output, Vec::new()),
                    Value::box_(fail, Vec::new()),
                ));
            }
            ReplOutcome::Threw(v) => {
                let error = {
                    let m = &self.machine;
                    id(m, "repl.entry.error")?
                };
                entries.push((crate::ids::now_v7(), Value::box_(error, Vec::new()), v));
            }
        }
        self.commit_repl_step(session, entry, entries, env_update)
    }

    /// The step transaction: entry datoms for the given (id, kind, value)
    /// list, the counter advanced past them, the env updated — stamped
    /// `repl.session.eval(session, entry)`.
    fn commit_repl_step(
        &mut self,
        session: uuid::Uuid,
        entry: uuid::Uuid,
        entries: Vec<(uuid::Uuid, Value, Value)>,
        env_update: Option<Value>,
    ) -> Result<(), String> {
        let m = &mut self.machine;
        let (session_attr, seq_attr, kind_attr, value_attr, seq_counter, eval) = (
            id(m, "repl.entry.session")?,
            id(m, "repl.entry.seq")?,
            id(m, "repl.entry.kind")?,
            id(m, "repl.entry.value")?,
            id(m, "repl.session.seq")?,
            id(m, "repl.session.eval")?,
        );
        let seq0 = m
            .checkout
            .attr_values(session, seq_counter)
            .into_iter()
            .next()
            .and_then(|v| v.resolve_int().ok())
            .unwrap_or(0);
        let session_ref = Value::box_(session, Vec::new());
        let mut triples: Vec<(crate::db::Op, uuid::Uuid, uuid::Uuid, Value)> = Vec::new();
        for (i, (id, kind, value)) in entries.iter().enumerate() {
            let seq = seq0 + 1 + i as i64;
            triples.push((
                crate::db::Op::Assert,
                *id,
                session_attr,
                session_ref.clone(),
            ));
            triples.push((crate::db::Op::Assert, *id, seq_attr, Value::int(seq)));
            triples.push((crate::db::Op::Assert, *id, kind_attr, kind.clone()));
            triples.push((crate::db::Op::Assert, *id, value_attr, value.clone()));
        }
        let last = seq0 + entries.len() as i64;
        if last != seq0 {
            if let Some(old) = m
                .checkout
                .attr_values(session, seq_counter)
                .into_iter()
                .next()
            {
                triples.push((crate::db::Op::Retract, session, seq_counter, old.clone()));
            }
            triples.push((
                crate::db::Op::Assert,
                session,
                seq_counter,
                Value::int(last),
            ));
        }
        if let Some(new_env) = env_update {
            let env_attr = id(m, "repl.session.env")?;
            if let Some(old) = m.checkout.attr_values(session, env_attr).into_iter().next() {
                triples.push((crate::db::Op::Retract, session, env_attr, old.clone()));
            }
            triples.push((crate::db::Op::Assert, session, env_attr, new_env));
        }
        let stamp = Value::box_(
            eval,
            vec![
                Value::box_(session, Vec::new()),
                Value::box_(entry, Vec::new()),
            ],
        );
        m.transact(triples, stamp)
            .map_err(|e| format!("the REPL boundary's evaluation step failed to commit: {e:?}"))?;
        Ok(())
    }
}

/// One step of a parked evaluation (ADR-0062 decision 4/5): take the next
/// solution — or the throw/exhaustion the stream ends with — and drain the
/// `log` output ahead of it (the CLI's per-solution discipline, its order
/// carried over). A solution parks the remainder for enter-again; the
/// other outcomes end the stream.
fn repl_step_outcome(mut sols: Solutions<'_>) -> (ReplOutcome, Vec<String>, Option<ParkedQuery>) {
    match sols.next() {
        None => {
            let emitted = sols.take_emitted();
            (ReplOutcome::Exhausted, emitted, None)
        }
        Some(Err(v)) => {
            let emitted = sols.take_emitted();
            // The root boundary wrap (ADR-0022(h) + ADR-0044 decision 4):
            // the thrown value becomes db.error.unhandled(payload); an
            // unmatched use arrives as the reserved bubble marker, which
            // unwraps so the SENT PREDICATE is the payload.
            let payload = crate::interp::machine::unmatched_use_payload(&v);
            let wrapped = Value::box_(crate::idents::id("db.error.unhandled"), vec![payload]);
            (ReplOutcome::Threw(wrapped), emitted, None)
        }
        Some(Ok(sol)) => {
            let emitted = sols.take_emitted();
            let parked = sols.park();
            (ReplOutcome::Solution(sol.bindings), emitted, Some(parked))
        }
    }
}

/// The outcome of one evaluation step, ready to store as transcript
/// entries.
enum ReplOutcome {
    /// A solution: the bindings (ground-filtered at storage, ADR-0062
    /// decision 3's ground-before-assert).
    Solution(Vec<(String, Value)>),
    /// The stream exhausted: the fail() status line.
    Exhausted,
    /// A throw reached the boundary: the wrapped db.error.unhandled value.
    Threw(Value),
}

// ---------------------------------------------------------------------------
// the idents (resolved per call through the db.ident records; the hot set
// cached once per batch)

pub(crate) struct Ids {
    ui_section: uuid::Uuid,
    point: uuid::Uuid,
    size: uuid::Uuid,
    sec_position: uuid::Uuid,
    sec_size: uuid::Uuid,
    sec_theme: uuid::Uuid,
    sec_capture: uuid::Uuid,
    sec_caret: uuid::Uuid,
    ui_caret: uuid::Uuid,
    ui_capture: uuid::Uuid,
    screen_root: uuid::Uuid,
    screen_size: uuid::Uuid,
    screen_origin: uuid::Uuid,
    screen_board: uuid::Uuid,
    screen_selected: uuid::Uuid,
    screen_mode: uuid::Uuid,
    screen_hidden: uuid::Uuid,
    layer_board: uuid::Uuid,
    layer_chrome: uuid::Uuid,
    mode_select: uuid::Uuid,
    screen_select: uuid::Uuid,
    morph_place: uuid::Uuid,
    morph_mount: uuid::Uuid,
    morph_resize: uuid::Uuid,
    ui_board: uuid::Uuid,
    board_viewport: uuid::Uuid,
    view_param_of: uuid::Uuid,
    event_pointer_down: uuid::Uuid,
    event_resized: uuid::Uuid,
    event_scrolled: uuid::Uuid,
    screen_theme: uuid::Uuid,
    background_style: uuid::Uuid,
    morph_position: uuid::Uuid,
    morph_size: uuid::Uuid,
    morph_view: uuid::Uuid,
    morph_value: uuid::Uuid,
    morph_parent: uuid::Uuid,
    view_handle: uuid::Uuid,
    view_palette: uuid::Uuid,
    view_drop: uuid::Uuid,
    morph_spawn: uuid::Uuid,
    ui_rect: uuid::Uuid,
    rect_position: uuid::Uuid,
    rect_size: uuid::Uuid,
    rect_style: uuid::Uuid,
    shadow_style: uuid::Uuid,
    ring_tint: uuid::Uuid,
    ring_tone: uuid::Uuid,
}

impl Ids {
    fn resolve(m: &Machine) -> Result<Ids, String> {
        Ok(Ids {
            ui_section: id(m, "ui.section")?,
            point: id(m, "point")?,
            size: id(m, "size")?,
            sec_position: id(m, "ui.section.position")?,
            sec_size: id(m, "ui.section.size")?,
            sec_theme: id(m, "ui.section.theme")?,
            sec_capture: id(m, "ui.section.capture")?,
            sec_caret: id(m, "ui.section.caret")?,
            ui_caret: id(m, "ui.caret")?,
            ui_capture: id(m, "ui.capture")?,
            screen_root: id(m, "ui.screen.root")?,
            screen_size: id(m, "ui.screen.size")?,
            screen_origin: id(m, "ui.screen.origin")?,
            screen_board: id(m, "ui.screen.board")?,
            screen_selected: id(m, "ui.screen.selected")?,
            screen_mode: id(m, "ui.screen.mode")?,
            screen_hidden: id(m, "ui.screen.hidden")?,
            layer_board: id(m, "ui.screen.layer.board")?,
            layer_chrome: id(m, "ui.screen.layer.chrome")?,
            mode_select: id(m, "ui.screen.mode.select")?,
            screen_select: id(m, "ui.screen.select")?,
            morph_place: id(m, "ui.morph.place")?,
            morph_mount: id(m, "ui.morph.mount")?,
            morph_resize: id(m, "ui.morph.resize")?,
            ui_board: id(m, "ui.board")?,
            board_viewport: id(m, "ui.board.viewport")?,
            view_param_of: id(m, "ui.view.param.of")?,
            event_pointer_down: id(m, "ui.event.pointer.down")?,
            event_resized: id(m, "ui.event.resized")?,
            event_scrolled: id(m, "ui.event.scrolled")?,
            screen_theme: id(m, "ui.screen.theme")?,
            background_style: id(m, "ui.style.background")?,
            morph_position: id(m, "ui.morph.position")?,
            morph_size: id(m, "ui.morph.size")?,
            morph_view: id(m, "ui.morph.view")?,
            morph_value: id(m, "ui.morph.value")?,
            morph_parent: id(m, "ui.morph.parent")?,
            view_handle: id(m, "ui.view.handle")?,
            view_palette: id(m, "ui.view.palette")?,
            view_drop: id(m, "ui.view.drop")?,
            morph_spawn: id(m, "ui.morph.spawn")?,
            ui_rect: id(m, "ui.rect")?,
            rect_position: id(m, "ui.rect.position")?,
            rect_size: id(m, "ui.rect.size")?,
            rect_style: id(m, "ui.rect.style")?,
            shadow_style: id(m, "ui.style.shadow")?,
            ring_tint: id(m, "ui.style.ring.tint")?,
            ring_tone: id(m, "ui.style.ring.tone")?,
        })
    }
}

pub(crate) fn id(m: &Machine, name: &str) -> Result<uuid::Uuid, String> {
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

/// A geometry value: the one coordinate spelling — `point()` for positions,
/// `size()` for extents (ADR-0131's merge) — spelled at the frame boundary
/// (ADR-0054 decision 2; stored geometry and protocol geometry are the same
/// value, so there is no conversion).
pub(crate) fn geometry(head: uuid::Uuid, x: f64, y: f64) -> Value {
    Value::box_(head, vec![Value::float(x), Value::float(y)])
}

fn ref_of(v: &Value) -> uuid::Uuid {
    v.resolve_box()
        .map(|(id, _)| id)
        .unwrap_or(uuid::Uuid::nil())
}

fn event_box(m: &Machine, name: &str, p: &render::Point) -> Result<Value, String> {
    Ok(Value::box_(
        id(m, name)?,
        vec![geometry(id(m, "point")?, p.x, p.y)],
    ))
}

/// The click's delivered value (ADR-0126): the one-slot
/// `ui.event.click(point)` untagged — byte-for-byte the pre-tag value, so
/// the untagged handlers read unchanged — and the two-slot
/// `ui.event.click(point, tag)` when the retargeted section (ADR-0127)
/// carries a tag.
fn click_box(m: &Machine, p: &render::Point, tag: Option<&str>) -> Result<Value, String> {
    match tag {
        None => event_box(m, "ui.event.click", p),
        Some(t) => Ok(Value::box_(
            id(m, "ui.event.click")?,
            vec![
                geometry(id(m, "point")?, p.x, p.y),
                Value::string(t.to_string()),
            ],
        )),
    }
}

pub(crate) fn term(m: &Machine, v: &Value) -> Result<crate::interp::ir::Term, String> {
    builtins::value_to_term(v).map_err(|e| printer::render_display(&e, &m.idents))
}

pub(crate) fn throw_string(m: &mut Machine, v: &Value) -> String {
    match m.standard_error_message(v) {
        Some(s) => s,
        None => printer::render_display(v, &m.idents),
    }
}

pub(crate) fn one_attr(
    m: &Machine,
    e: uuid::Uuid,
    attr: uuid::Uuid,
    what: &str,
) -> Result<Value, String> {
    m.checkout
        .attr_values(e, attr)
        .into_iter()
        .next()
        .ok_or_else(|| format!("{what}: no value on the entity"))
}

// ---------------------------------------------------------------------------
// the view invocation (ADR-0054 decision 2)

pub(crate) enum Applied {
    Tree(Value),
    Exhausted,
    Threw(Value),
}

/// The `standard_error_message` seam generalized: read the attr clause, run
/// `apply([out, args…], clause)`, first solution. Views are pure, so the
/// first solution is deterministic (ADR-0045).
pub(crate) fn apply_first(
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

/// The view invocation's tree: the morph's view entity's `ui.view.render`
/// clause solved once over the morph — the frame's child.
fn view_tree(m: &mut Machine, ids: &Ids, morph: uuid::Uuid) -> Result<Value, String> {
    let view = one_attr(m, morph, ids.morph_view, "ui.morph.view")?;
    let view = ref_of(&view);
    let clause = one_attr(m, view, id(m, "ui.view.render")?, "ui.view.render")
        .map_err(|_| "the view entity carries no ui.view.render clause".to_string())?;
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
    Ok(tree)
}

/// The embed window's interior inset: the border's 1-logical-pixel stroke
/// (ADR-0104 decision 1). The machinery splices the nested plane one
/// border pixel into the frame; the `ui.board` chrome draws to match (the
/// resize-ring-stroke precedent: one constant, two consumers that must
/// agree at a pixel).
pub const EMBED_BORDER: f64 = 1.0;

/// The per-render assembly context the plane recursion threads through
/// (ADR-0104): mode state, the ancestor boards (the cycle check), the
/// shadow path of the container being filled, and the chain bookkeeping
/// the cross-boundary moves read at delivery time.
struct AssemblyCtx<'a> {
    select_mode: bool,
    selected: Option<uuid::Uuid>,
    /// The boards being presented above the current frame, current board
    /// last — an embed whose target is already on the chain cycles.
    ancestors: Vec<uuid::Uuid>,
    /// The shadow path of the container being filled (root-relative); the
    /// walk pushes frame indices and the nested-plane slot as it descends.
    path: Vec<usize>,
    offsets: &'a mut std::collections::HashMap<uuid::Uuid, (f64, f64)>,
    embed_frames: &'a mut Vec<EmbedFrameRect>,
    embed_plane_paths: &'a mut Vec<(Vec<usize>, uuid::Uuid)>,
    /// The tear-off stamps (ADR-0141): shadow paths (relative to the frame
    /// tree's root until absolutized) with their release payloads.
    tears: &'a mut Vec<(Vec<usize>, TearStamp)>,
    /// Every assembled morph frame's rect (ADR-0142): the release
    /// resolution's containment table, embeds included (their own frames
    /// are the structural spawn's targets).
    frames: &'a mut Vec<FrameRect>,
    containment: &'a mut Vec<String>,
}

/// The morphs parented on a board, frame order (the assembly's sort). The
/// nested planes walk the same enumeration the base plane's render pass
/// seeded it with.
fn morphs_on(m: &Machine, ids: &Ids, board: uuid::Uuid) -> Result<Vec<uuid::Uuid>, String> {
    let mut out = Vec::new();
    for e in m.checkout.entities_with(ids.morph_parent) {
        if m.checkout
            .attr_values(e, ids.morph_parent)
            .into_iter()
            .next()
            .is_some_and(|p| ref_of(&p) == board)
        {
            out.push(e);
        }
    }
    out.sort_unstable();
    Ok(out)
}

/// The embed detection (ADR-0104 decision 2): the one thing the machinery
/// reads about a morph that it never read before — the view is the
/// `ui.board` entity and the value a board ref (a 0-item box). Anything
/// else is None: the frame renders as its view draws it.
fn embed_target(m: &Machine, ids: &Ids, morph: uuid::Uuid) -> Result<Option<uuid::Uuid>, String> {
    let Some(view) = m
        .checkout
        .attr_values(morph, ids.morph_view)
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    if ref_of(&view) != ids.ui_board {
        return Ok(None);
    }
    let Some(value) = m
        .checkout
        .attr_values(morph, ids.morph_value)
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    Ok(match value.resolve_box() {
        Ok((id, items)) if items.is_empty() && id != uuid::Uuid::nil() => Some(id),
        _ => None,
    })
}

/// The embed's viewport read (ADR-0104 decision 3): the declared-default
/// walk — the same `ui.view.param.of` clause the `ui.board` contract
/// declares, applied first-solution, so the default has one home. A
/// vocabulary without the clause (or a failing read) falls back to the
/// origin — the degradation posture, never a failed render.
fn embed_viewport(m: &mut Machine, ids: &Ids, morph: uuid::Uuid) -> (f64, f64) {
    let clause = m
        .checkout
        .attr_values(ids.view_param_of, crate::idents::PREDICATE)
        .into_iter()
        .next();
    let Some(clause) = clause else {
        return (0.0, 0.0);
    };
    let args = vec![
        Value::box_(morph, Vec::new()),
        Value::box_(ids.board_viewport, Vec::new()),
    ];
    match apply_first(m, &clause, args, "value") {
        Ok(Applied::Tree(v)) => stored_pair(ids, &v).unwrap_or((0.0, 0.0)),
        _ => (0.0, 0.0),
    }
}

/// A plane's children: one walk over the board's morphs, each contributing
/// its frame and — in select mode — its resize ring (ADR-0074), recursing
/// into embed frames' nested planes (ADR-0104). Shared by every nesting
/// level below the base: capture unions, focus targets, the envelope
/// tables, per-morph containment, and the ring all apply uniformly.
fn assemble_plane_children(
    m: &mut Machine,
    ids: &Ids,
    board: uuid::Uuid,
    ctx: &mut AssemblyCtx<'_>,
    table: &mut ChildTable,
) -> Result<Vec<Value>, String> {
    let mut children = Vec::new();
    let container_offset = ctx.offsets.get(&board).copied().unwrap_or((0.0, 0.0));
    for morph in morphs_on(m, ids, board)? {
        assemble_morph_frame(m, ids, morph, ctx, table, &mut children, container_offset)?;
    }
    Ok(children)
}

/// The drag-stamp walk (ADR-0141), select mode's read of a view tree:
/// every `ui.section.drag`-stamped section gains `pointer.down` in its
/// capture set (the frame opt-in's shape, one level down — the view never
/// branches on the mode; the assembly does), and records the stamp's
/// release payload with its shadow path (sections among sections — the
/// reconciler's correspondence rule). Returns the rewritten tree when
/// anything changed; the element trees are immutable, so unchanged
/// subtrees come back untouched.
fn stamp_drag_walk(
    m: &Machine,
    ids: &Ids,
    tree: &Value,
    path: &mut Vec<usize>,
    out: &mut Vec<(Vec<usize>, TearStamp)>,
) -> Result<Option<Value>, String> {
    let (head, items) = tree
        .resolve_box()
        .map_err(|_| "element tree node is not a box".to_string())?;
    if head != ids.ui_section {
        return Ok(None); // a primitive: no stamp, no capture
    }
    let props = items
        .get(0)
        .ok_or("ui.section value is missing its props map")?
        .resolve_map()
        .map_err(|_| "ui.section props must be a map".to_string())?;
    let children = items
        .get(1)
        .ok_or("ui.section value is missing its children")?;
    let (children_head, children_items) = children
        .resolve_box()
        .map_err(|_| "ui.section children are not a list".to_string())?;
    if children_head != crate::idents::LIST {
        return Err("ui.section children are not a list".into());
    }

    // The children first: recurse into section children, counting sections
    // among sections; unchanged children ride verbatim (structural
    // sharing — the clone is the value handle, not a deep copy).
    let mut new_children: Vec<Value> = Vec::with_capacity(children_items.len());
    let mut sec_i = 0usize;
    let mut kids_changed = false;
    for child in &children_items {
        let is_section = child
            .resolve_box()
            .map(|(h, _)| h == ids.ui_section)
            .unwrap_or(false);
        if is_section {
            path.push(sec_i);
            let rewritten = stamp_drag_walk(m, ids, child, path, out)?;
            path.pop();
            match rewritten {
                Some(t) => {
                    new_children.push(t);
                    kids_changed = true;
                }
                None => new_children.push(child.clone()),
            }
            sec_i += 1;
        } else {
            new_children.push(child.clone());
        }
    }

    let mut new_props = props.clone();
    let mut stamped = false;
    if let Some(drag_value) = crate::emit::prop(m, &props, "ui.section.drag")? {
        stamped = true;
        let (value, view) = crate::emit::drag_of(m, &drag_value, "ui.section.drag")?;
        let size_value = crate::emit::prop(m, &props, "ui.section.size")?
            .ok_or("a drag-stamped section carries no ui.section.size")?;
        let (w, h) = stored_pair(ids, &size_value)
            .ok_or("a drag-stamped section's ui.section.size is not a size")?;
        out.push((path.clone(), TearStamp { value, view, w, h }));
        // The capture opt-in: `pointer.down` joins the section's own set
        // (absent set: the one-member set). The press hit-test reads this
        // set like any other — existing routing, no new hit rule.
        let capture_key = Value::box_(ids.sec_capture, Vec::new());
        let down = Value::box_(ids.event_pointer_down, Vec::new());
        let new_capture = match props.get(&capture_key) {
            Some(Some(cap)) => {
                let (cap_head, cap_items) = cap
                    .resolve_box()
                    .map_err(|_| "the capture prop is not a box".to_string())?;
                if cap_head != ids.ui_capture || cap_items.len() != 1 {
                    return Err("the capture prop is not a ui.capture value".into());
                }
                let set = cap_items[0]
                    .resolve_map()
                    .map_err(|_| "ui.capture's set is not a map".to_string())?;
                if set.contains_key(&down) {
                    None
                } else {
                    let mut with_down = set.clone();
                    with_down.insert(down, None);
                    Some(Value::box_(ids.ui_capture, vec![Value::map(with_down)]))
                }
            }
            _ => {
                let mut set = im::OrdMap::new();
                set.insert(down, None);
                Some(Value::box_(ids.ui_capture, vec![Value::map(set)]))
            }
        };
        if let Some(capture) = new_capture {
            new_props.insert(capture_key, Some(capture));
        }
    }

    if stamped || kids_changed {
        Ok(Some(Value::box_(
            ids.ui_section,
            vec![Value::map(new_props), Value::list(new_children)],
        )))
    } else {
        Ok(None)
    }
}

/// One morph's frame (ADR-0054 decision 3) and its embed splice
/// (ADR-0104): the frame is machinery's — position/size from the morph
/// entity, the subtree capture union, select mode's gesture opt-ins — the
/// view's tree is frame-local content, and an embed frame gains the nested
/// plane section (child 0, below the chrome tree so the border paints
/// above scrolled content) with the sub-board's frames recursed inside.
/// A cyclic target, an ill-formed value, or a failed splice degrades to
/// the bordered empty card — the chrome tree alone, a containment
/// diagnostic, never a throw (ADR-0104 decision 6's total-view posture).
#[allow(clippy::too_many_arguments)]
fn assemble_morph_frame(
    m: &mut Machine,
    ids: &Ids,
    morph: uuid::Uuid,
    ctx: &mut AssemblyCtx<'_>,
    table: &mut ChildTable,
    children: &mut Vec<Value>,
    container_offset: (f64, f64),
) -> Result<(), String> {
    let exempt = palette_exempt(m, ids, morph)?;
    let tree = match view_tree(m, ids, morph) {
        Ok(tree) => tree,
        Err(why) => {
            // Per-morph containment (ADR-0054 decision 7): the frame
            // drops, the plane renders, the machine survives. The
            // diagnostics emit after the batch's invocations (an ask
            // resets the machine's emit buffer — the chrome's own
            // invocation would wipe a message emitted here).
            ctx.containment.push(format!(
                "view runtime: morph {morph} render failed ({why}); its frame is dropped"
            ));
            return Ok(());
        }
    };
    // The tear-off stamps (ADR-0141), select mode's read of the tree: the
    // capture opt-in and the release payloads, recorded in one walk. The
    // relative paths absolutize below, once the tree child's position in
    // the frame is known (a spliced plane shifts it to child 1).
    let edit_frame = ctx.select_mode && !exempt;
    let mut rel_tears = Vec::new();
    let tree = if edit_frame {
        let mut stamp_path = Vec::new();
        match stamp_drag_walk(m, ids, &tree, &mut stamp_path, &mut rel_tears)? {
            Some(stamped) => stamped,
            None => tree,
        }
    } else {
        tree
    };
    // The chrome shadow (ADR-0057): a machinery sibling section immediately
    // before the frame — shadow and frame rise and fall together (the
    // shadow of nothing renders nothing); a chrome embed's plane splices
    // beside the shadowed frame exactly as a plane embed's does.
    let shadow = ctx.ancestors.is_empty();
    if shadow {
        children.push(shadow_section(m, ids, morph)?);
        table.push(None, false, None);
    }
    let position = one_attr(m, morph, ids.morph_position, "ui.morph.position")?;
    let size = one_attr(m, morph, ids.morph_size, "ui.morph.size")?;
    let (px, py) = stored_pair(ids, &position).ok_or("ui.morph.position is not a point")?;
    let (w, h) = stored_pair(ids, &size).ok_or("ui.morph.size is not a size")?;
    // The frame rect (ADR-0142): every frame is a drop candidate — the
    // release resolution's containment fold reads the table.
    ctx.frames.push(FrameRect {
        morph,
        board: ctx.ancestors.last().copied(),
        x: container_offset.0 + px,
        y: container_offset.1 + py,
        w,
        h,
        px,
        py,
        depth: ctx.ancestors.len() as i32 - 1,
    });
    let mut props = PropBuilder::new();
    // Stored geometry IS the protocol geometry (ADR-0131's merge): the
    // frame section sits exactly at the morph's point/size, no conversion.
    props.set(ids.sec_position, position);
    props.set(ids.sec_size, size);
    // The frame carries the subtree's capture union: focus targets frames
    // (ADR-0054 decision 6), and keys route through the focused section's
    // capture set (ADR-0052) — without the union the focused frame captures
    // nothing and every key drops. Topmost-first routing is unaffected: the
    // view's own sections sit on top of the frame and win where they
    // capture; the frame catches only what leaks (the morph's empty areas),
    // which is what morph-granular handlers want. The union reads the chrome
    // tree only — the nested plane splices after the union, so the planes'
    // pan/scroll captures never ride a frame's union (the gesture-commit
    // skip's purpose holds one level down).
    let mut captures = Vec::new();
    subtree_captures(m, ids, &tree, &mut captures)?;
    if edit_frame {
        // Select mode (ADR-0070 decision 2): the frame opts itself in — a
        // frame-level capture, not a union entry (the union skip for the
        // gesture commits is exactly what keeps view opt-ins grabber-exact
        // in browse mode).
        for name in ["ui.event.pointer.down", "ui.event.moved"] {
            if !captures.iter().any(|n| n == name) {
                captures.push(name.to_string());
            }
        }
    }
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
    // The frame carries the subtree's hoisted caret (ADR-0053's paint rule
    // meeting ADR-0054 decision 6): see `frame_caret`.
    if let Some(caret) = frame_caret(m, ids, &tree)? {
        props.set(ids.sec_caret, caret);
    }
    let mut frame_children: Vec<Value> = Vec::new();
    let mut child_table: Option<ChildTable> = None;
    let frame_index = table.entries.len();
    if let Some(sub_board) = embed_target(m, ids, morph)? {
        if ctx.ancestors.contains(&sub_board) {
            // The cycle degradation (ADR-0104 decision 6): the bordered
            // empty card — the chrome tree alone, defined behavior, a
            // diagnostic on the log channel.
            let name = m.idents.name(&sub_board).unwrap_or("?").to_string();
            ctx.containment.push(format!(
                "view runtime: embed morph {morph} cycles ({name} is already presented above it); \
                 degraded to the bordered empty card"
            ));
        } else {
            let viewport = embed_viewport(m, ids, morph);
            let (ew, eh) = presented_extent(m, ids, sub_board);
            // The ring pad (ADR-0074) one level down: the nested plane
            // grows by the stroke in select mode so the sub-rings paint
            // inside its clip; pan_embed pads its clamp to match.
            let ring_pad = if ctx.select_mode {
                render::RESIZE_RING_STROKE
            } else {
                0.0
            };
            let mut plane = PropBuilder::new();
            plane.set(
                ids.sec_position,
                geometry(
                    ids.point,
                    EMBED_BORDER - viewport.0,
                    EMBED_BORDER - viewport.1,
                ),
            );
            plane.set(
                ids.sec_size,
                geometry(ids.size, ew + ring_pad, eh + ring_pad),
            );
            let mut kinds = im::OrdMap::new();
            kinds.insert(Value::box_(ids.event_pointer_down, Vec::new()), None);
            kinds.insert(Value::box_(ids.event_scrolled, Vec::new()), None);
            plane.set(
                ids.sec_capture,
                Value::box_(ids.ui_capture, vec![Value::map(kinds)]),
            );
            // The chain bookkeeping (ADR-0104 decision 5): the sub-board's
            // root offset through the frame position, the border inset, and
            // the viewport; the window's root rect for the containment
            // search; the nested plane's shadow path for the delivery
            // table. The plane is frame child 0 (the chrome tree child 1,
            // painted above it).
            let sub_offset = (
                container_offset.0 + px + EMBED_BORDER - viewport.0,
                container_offset.1 + py + EMBED_BORDER - viewport.1,
            );
            ctx.offsets.insert(sub_board, sub_offset);
            ctx.embed_frames.push(EmbedFrameRect {
                morph,
                x: container_offset.0 + px,
                y: container_offset.1 + py,
                w,
                h,
                board: sub_board,
                depth: ctx.ancestors.len() - 1,
            });
            let mut path = ctx.path.clone();
            path.push(frame_index);
            path.push(0);
            ctx.embed_plane_paths.push((path, morph));
            let mut sub_table = ChildTable::default();
            ctx.ancestors.push(sub_board);
            ctx.path.push(frame_index);
            ctx.path.push(0);
            let sub_children = assemble_plane_children(m, ids, sub_board, ctx, &mut sub_table)?;
            ctx.path.pop();
            ctx.path.pop();
            ctx.ancestors.pop();
            frame_children.push(Value::box_(
                ids.ui_section,
                vec![plane.into_map(), Value::list(sub_children)],
            ));
            let mut frame_table = ChildTable::default();
            // the nested plane: child 0, machinery's, opening the next level
            frame_table.push(None, false, Some(sub_table));
            // the chrome tree: child 1 — every section in it routes to the
            // embed morph
            frame_table.push(Some(morph), false, None);
            child_table = Some(frame_table);
        }
    }
    // The chrome tree paints above the spliced plane (painter's order: the
    // border is the boundary — scrolled sub-board content never paints over
    // it). Without a splice this is the frame's only child, ADR-0054's
    // shape exactly.
    let tree_pos = frame_children.len();
    frame_children.push(tree);
    // The tear stamps absolutize: the frame's shadow path + the tree
    // child's slot + the walk's relative path.
    let mut tear_base = ctx.path.clone();
    tear_base.push(frame_index);
    tear_base.push(tree_pos);
    for (rel, stamp) in rel_tears {
        let mut abs = tear_base.clone();
        abs.extend(rel);
        ctx.tears.push((abs, stamp));
    }
    children.push(Value::box_(
        ids.ui_section,
        vec![props.into_map(), Value::list(frame_children)],
    ));
    table.push(Some(morph), true, child_table);
    // The resize ring (ADR-0074) follows its frame, one level down as here:
    // a machinery sibling immediately after, the same capture set, the same
    // pairing the compositor reads.
    if edit_frame {
        let tone = ctx.selected == Some(morph);
        match ring_section(m, ids, morph, tone) {
            Ok(ring) => {
                children.push(ring);
                table.push(Some(morph), false, None);
            }
            Err(why) => ctx.containment.push(format!(
                "view runtime: morph {morph} ring failed ({why}); the morph keeps its frame"
            )),
        }
    }
    Ok(())
}

/// The frame's hoisted caret annotation (ADR-0053's caret meeting ADR-0054
/// decision 6): the compositor paints the focused section's own caret prop,
/// and focus targets frames — no view-side section is ever focused, so a
/// caret placed section-local deep in a view's tree would never paint (the
/// editors shipped caret-less: the prop was in the log, the paint gated on a
/// focus no section but the frame held). When the view tree carries exactly
/// one caret-prop section, the frame lifts it, the bar's position translated
/// by that section's accumulated origin; zero (read-only views) or several
/// (the multi-input frames — the entity editor's rows, whose focused-row
/// caret needs display state the assembly does not have, ADR-0101's open
/// display-state half) hoist nothing: the posture the editors shipped with.
fn frame_caret(m: &Machine, ids: &Ids, tree: &Value) -> Result<Option<Value>, String> {
    let mut found: Option<(f64, f64, Value)> = None;
    let count = caret_walk(m, ids, tree, 0.0, 0.0, &mut found)?;
    if count != 1 {
        return Ok(None);
    }
    let Some((ox, oy, caret)) = found else {
        return Ok(None);
    };
    let (head, items) = caret
        .resolve_box()
        .map_err(|_| "ui.section.caret is not a box".to_string())?;
    if head != ids.ui_caret || items.len() != 2 {
        return Err("ui.section.caret is not a ui.caret(position, height)".into());
    }
    let (cx, cy) = stored_point(ids, &items[0])?;
    Ok(Some(Value::box_(
        ids.ui_caret,
        vec![geometry(ids.point, cx + ox, cy + oy), items[1].clone()],
    )))
}

/// The walk behind [`frame_caret`]: the number of caret-prop sections in the
/// subtree, the last one's accumulated origin and value carried out through
/// `found`. Primitives stop the descent; a section's position is optional
/// (assembled trees always carry both protocol props, decode tolerantly).
fn caret_walk(
    m: &Machine,
    ids: &Ids,
    tree: &Value,
    ox: f64,
    oy: f64,
    found: &mut Option<(f64, f64, Value)>,
) -> Result<usize, String> {
    let (head, items) = tree
        .resolve_box()
        .map_err(|_| "element tree node is not a box".to_string())?;
    if head != ids.ui_section {
        return Ok(0); // a primitive: no caret, no descent
    }
    let props = items
        .get(0)
        .ok_or("ui.section value is missing its props map")?
        .resolve_map()
        .map_err(|_| "ui.section props must be a map".to_string())?;
    let children = items
        .get(1)
        .ok_or("ui.section value is missing its children")?;
    let (sx, sy) = match props.get(&Value::box_(ids.sec_position, Vec::new())) {
        Some(Some(v)) => stored_point(ids, v)?,
        _ => (0.0, 0.0),
    };
    let (x, y) = (ox + sx, oy + sy);
    let mut count = 0usize;
    if let Some(Some(caret)) = props.get(&Value::box_(ids.sec_caret, Vec::new())) {
        count += 1;
        *found = Some((x, y, caret.clone()));
    }
    // the children slot is a list — the n-ary `list` box (no separate
    // structure); a malformed slot fails the descent loudly
    let (_, kids) = children
        .resolve_box()
        .map_err(|_| "ui.section children is not a list box".to_string())?;
    for child in kids.iter() {
        count += caret_walk(m, ids, child, x, y, found)?;
    }
    Ok(count)
}

/// A `point` slot → `(x, y)` — the hoist's own arithmetic.
fn stored_point(ids: &Ids, stored: &Value) -> Result<(f64, f64), String> {
    let (head, items) = stored
        .resolve_box()
        .map_err(|_| "a position slot is not a box".to_string())?;
    if head != ids.point || items.len() != 2 {
        return Err("a position slot is not a point".into());
    }
    let mut out = [0.0f64; 2];
    for (i, item) in items.iter().enumerate() {
        out[i] = match &*item.0 {
            ValueData::Float(f) => *f,
            ValueData::Int(i) => *i as f64,
            _ => return Err("a position slot carries a non-numeric coordinate".into()),
        };
    }
    Ok((out[0], out[1]))
}

/// The select-mode resize ring (ADR-0074): a machinery section immediately
/// after the morph's frame — the frame inflated by the 4px stroke on every
/// side, one full-bounds rect in the tint style (tone when the morph is the
/// selected one), capturing `pointer.down` + `resized`. The ring is the
/// resize gesture's hit zone: pressing it grabs the ring, whose drag frame
/// is the ring itself (the walk's plane/root case), so the commit's payload
/// is its rect in the morph's parent's coordinates and the delivery insets
/// the stroke. The ring doubles as the ghost — the compositor's gesture-rect
/// override slides it with a move drag and stretches it with a resize, the
/// content landing at the commit re-render. Adjacency is the frame→ring
/// pairing the compositor reads (`ring_for_frame`).
fn ring_section(m: &Machine, ids: &Ids, morph: uuid::Uuid, tone: bool) -> Result<Value, String> {
    let s = render::RESIZE_RING_STROKE;
    let position = one_attr(m, morph, ids.morph_position, "ui.morph.position")?;
    let size = one_attr(m, morph, ids.morph_size, "ui.morph.size")?;
    let (x, y) = stored_pair(ids, &position).ok_or("ui.morph.position is not a point")?;
    let (w, h) = stored_pair(ids, &size).ok_or("ui.morph.size is not a size")?;
    let style = if tone { ids.ring_tone } else { ids.ring_tint };
    let mut props = PropBuilder::new();
    props.set(ids.sec_position, geometry(ids.point, x - s, y - s));
    props.set(ids.sec_size, geometry(ids.size, w + 2.0 * s, h + 2.0 * s));
    let mut kinds = im::OrdMap::new();
    kinds.insert(Value::box_(ids.event_pointer_down, Vec::new()), None);
    kinds.insert(Value::box_(ids.event_resized, Vec::new()), None);
    props.set(
        ids.sec_capture,
        Value::box_(ids.ui_capture, vec![Value::map(kinds)]),
    );
    let mut rect = PropBuilder::new();
    rect.set(ids.rect_position, geometry(ids.point, 0.0, 0.0));
    rect.set(ids.rect_size, geometry(ids.size, w + 2.0 * s, h + 2.0 * s));
    rect.set(ids.rect_style, Value::box_(style, Vec::new()));
    Ok(Value::box_(
        ids.ui_section,
        vec![
            props.into_map(),
            Value::list(vec![Value::box_(ids.ui_rect, vec![rect.into_map()])]),
        ],
    ))
}

/// The screenshot runner's morph-carrier path: one morph rendered in
/// isolation — the view invocation's tree in a root section at the morph's
/// size, positioned at the origin, themed from the screen singleton (the
/// same theme rule the driver applies to the scene root, ADR-0100). The
/// frameless frame content: what the driver would splice inside the morph's
/// frame, alone — no background rect (the backdrop is the driver's, not the
/// frame's).
pub(crate) fn render_isolated(m: &mut Machine, morph: uuid::Uuid) -> Result<Value, String> {
    let ids = Ids::resolve(m)?;
    let size = one_attr(m, morph, ids.morph_size, "ui.morph.size")?;
    let tree = view_tree(m, &ids, morph)?;
    let mut props = PropBuilder::new();
    props.set(ids.sec_position, geometry(ids.point, 0.0, 0.0));
    props.set(ids.sec_size, size);
    // the isolated root is the morph's frame for this render: the same
    // caret hoist the assembly applies (see `frame_caret`)
    if let Some(caret) = frame_caret(m, &ids, &tree)? {
        props.set(ids.sec_caret, caret);
    }
    let screen = id(m, "ui.screen.root")?;
    if let Some(theme) = m
        .checkout
        .attr_values(screen, ids.screen_theme)
        .into_iter()
        .next()
    {
        props.set(ids.sec_theme, theme);
    }
    Ok(Value::box_(
        ids.ui_section,
        vec![props.into_map(), Value::list(vec![tree])],
    ))
}

/// The chrome shadow's machinery section (ADR-0057): offset 3 logical
/// pixels down and right of `ui.morph.position`, sized `ui.morph.size`, one
/// full-bleed rect in the shadow style, capturing nothing. The frame
/// paints over the overlap; the exposed right/bottom margins carry the
/// dither; the section routes nothing (strict capture-or-nothing). The
/// rect's style entity ref rides the ordinary resource upload — the
/// reconciler resolves and uploads it like any view's.
fn shadow_section(m: &Machine, ids: &Ids, morph: uuid::Uuid) -> Result<Value, String> {
    const OFFSET: f64 = 3.0;
    let position = one_attr(m, morph, ids.morph_position, "ui.morph.position")?;
    let size = one_attr(m, morph, ids.morph_size, "ui.morph.size")?;
    let (x, y) = stored_pair(ids, &position).ok_or("ui.morph.position is not a point")?;
    let (w, h) = stored_pair(ids, &size).ok_or("ui.morph.size is not a size")?;
    let mut props = PropBuilder::new();
    props.set(
        ids.sec_position,
        geometry(ids.point, x + OFFSET, y + OFFSET),
    );
    props.set(ids.sec_size, geometry(ids.size, w, h));
    let mut rect = PropBuilder::new();
    rect.set(ids.rect_position, geometry(ids.point, 0.0, 0.0));
    rect.set(ids.rect_size, geometry(ids.size, w, h));
    rect.set(ids.rect_style, Value::box_(ids.shadow_style, Vec::new()));
    Ok(Value::box_(
        ids.ui_section,
        vec![
            props.into_map(),
            Value::list(vec![Value::box_(ids.ui_rect, vec![rect.into_map()])]),
        ],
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
    // The pure-local gesture commits (ADR-0052 decision 1's family; the
    // move gesture landed, ADR-0061): opt-ins the browser reads off the
    // GRABBING section alone — the union exists so keys reach a focused
    // frame and clicks catch what leaks into a morph's empty areas, and a
    // unioned moved would make every press of the morph begin a drag. The
    // events never route frame-ward, so the union must not carry them.
    const GESTURE_COMMITS: [&str; 4] = [
        "ui.event.moved",
        "ui.event.resized",
        "ui.event.scrolled",
        "ui.event.selected",
    ];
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
                        if GESTURE_COMMITS.contains(&name) {
                            continue; // a gesture opt-in: grabber-exact, never unioned
                        }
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
// the demo entities (the boards and morphs are demo.mnt entries now — the
// seed transaction is gone; what remains is resolve-by-ident)

/// Resolves the demo's entities by ident after boot: the screen, the three
/// boards, and the morphs the driver tests and the navigation paths
/// address by name (`ui.screen.root`, `demo.board*`, the `demo.morph.*`
/// entries, `demo.editor`). The demo.mnt load put the idents in place —
/// The home board's launch buttons, in the boards' definition order in
/// demo.mnt (the labels are the boards' `demo.board.label`s): the showcase
/// boards first, the gallery boards after.
const HOME_LINKS: [&str; 19] = [
    "demo.morph.home.link.text",
    "demo.morph.home.link.graphics",
    "demo.morph.home.link.buttons",
    "demo.morph.home.link.docs",
    "demo.morph.home.link.queries",
    "demo.morph.home.link.sources",
    "demo.morph.home.link.repl",
    "demo.morph.home.link.views",
    "demo.morph.home.link.tests",
    "demo.morph.home.link.editors",
    "demo.morph.home.link.values",
    "demo.morph.home.link.bitmaps",
    "demo.morph.home.link.pretty",
    "demo.morph.home.link.fonts",
    "demo.morph.home.link.boards",
    "demo.morph.home.link.drops",
    "demo.morph.home.link.slideshow",
    "demo.morph.home.link.styles",
    "demo.morph.home.link.themes",
];

/// a session whose demo data predates the file has its own entities under
/// the old idents, which this deliberately does not chase (seed-once: the
/// source never clobbers stored state).
pub fn demo_entities(m: &Machine) -> Result<DemoSeed, String> {
    Ok(DemoSeed {
        screen: id(m, "ui.screen.root")?,
        board: id(m, "demo.board")?,
        text_board: id(m, "demo.board.text")?,
        graphics_board: id(m, "demo.board.graphics")?,
        home_doc: id(m, "demo.morph.home.doc")?,
        home_links: HOME_LINKS
            .iter()
            .map(|name| id(m, name))
            .collect::<Result<Vec<_>, _>>()?,
        text_doc: id(m, "demo.morph.text.showcase")?,
        editor: id(m, "demo.editor")?,
        card: id(m, "demo.morph.text.card")?,
        gallery: id(m, "demo.morph.graphics.gallery")?,
        shape_a: id(m, "demo.morph.graphics.shape.a")?,
        shape_b: id(m, "demo.morph.graphics.shape.b")?,
        inspector: id(m, "demo.morph.chrome")?,
        repl_session: id(m, "demo.repl.session")?,
        repl: id(m, "demo.morph.gallery.repl.fresh")?,
        icon: id(m, "demo.icon")?,
        bitmap_editor: id(m, "demo.morph.graphics.bitmap.editor")?,
        font_board: id(m, "demo.board.gallery.font")?,
        font_editor: id(m, "demo.morph.gallery.font.editor")?,
        slideshow_deck: id(m, "demo.slideshow.deck")?,
        slideshow_board: id(m, "demo.board.slideshow")?,
        slideshow_editor: id(m, "demo.morph.slideshow.editor")?,
        slideshow_remote: id(m, "demo.morph.slideshow.remote")?,
    })
}

/// Boot repair (the dev-phase posture for vocabulary evolution): a log
/// recorded before a vocabulary change may carry a screen predating a
/// newly required attr — default it the way the demo file would have. A
/// boundary-internal write like resize, recorded as an ordinary frame, so
/// the replay is deterministic and the repair runs exactly once (the next
/// boot finds the attr present and moves on). Real schema migration over
/// logs is unsolved (the retention/GC future, DESIGN.md #7); this covers
/// the additive case the demo phase actually hits.
pub fn repair_screen(m: &mut Machine) -> Result<(), String> {
    use crate::db::Op;
    let screen = crate::emit::ident_of(m, "ui.screen.root")?;
    let attr = crate::emit::ident_of(m, "ui.screen.origin")?;
    if m.checkout
        .attr_values(screen, attr)
        .into_iter()
        .next()
        .is_some()
    {
        return Ok(());
    }
    let point_head = crate::emit::ident_of(m, "point")?;
    let batch = vec![(Op::Assert, screen, attr, geometry(point_head, 0.0, 0.0))];
    m.transact(
        batch,
        Value::string("boot repair: ui.screen.origin".to_string()),
    )
    .map_err(|e| {
        let v = builtins::write_tx_error(e);
        throw_string(m, &v)
    })?;
    m.emit(format!(
        "view runtime: boot repair — the stored screen predates ui.screen.origin; defaulted to (0, 0)\n"
    ));
    Ok(())
}

/// Whether the morph presents a palette view (ADR-0070 decision 8, as
/// amended): the `ui.view.palette` marker on the view entity declares the
/// mode UI — the select-mode machinery exempts morphs presenting it, so
/// the palette's own rows keep dispatching and it never selects itself,
/// while every other morph (board and screen alike) is machinery-managed.
fn palette_exempt(m: &Machine, ids: &Ids, morph: uuid::Uuid) -> Result<bool, String> {
    let view = match m
        .checkout
        .attr_values(morph, ids.morph_view)
        .into_iter()
        .next()
    {
        Some(v) => ref_of(&v),
        None => return Ok(false), // not a presenting morph: machinery's
    };
    Ok(m.checkout
        .attr_values(view, ids.view_palette)
        .into_iter()
        .next()
        .is_some())
}

/// Whether the screen is in select mode (ADR-0070): the `ui.screen.mode` attr
/// names the select box. Absent is browse — the ordinary-signal convention.
fn select_mode(m: &Machine) -> Result<bool, String> {
    let ids = Ids::resolve(m)?;
    Ok(m.checkout
        .attr_values(ids.screen_root, ids.screen_mode)
        .into_iter()
        .next()
        .is_some_and(|v| ref_of(&v) == ids.mode_select))
}

/// The external layer toggle (ADR-0076): the shell's safety hatch — the
/// inspector is chrome, so the way back must not depend on the palette. The
/// same typed command in-language executes ([`machinery_execute`], the
/// `ui.screen.select` precedent): the transaction stamps the completed
/// command box, one command one transaction, undoable like every toggle —
/// the external path commits through the vocabulary, never around it.
/// `layer` is the ABI encoding: 0 the board layer, 1 the chrome layer.
pub fn toggle_layer(m: &mut Machine, layer: u32) -> Result<usize, String> {
    let layer = match layer {
        0 => "ui.screen.layer.board",
        1 => "ui.screen.layer.chrome",
        other => {
            return Err(format!(
                "unknown layer encoding {other} (0 board, 1 chrome)"
            ));
        }
    };
    let cmd = Value::box_(
        id(m, "ui.screen.layer.toggle")?,
        vec![
            Value::box_(id(m, "ui.screen.root")?, Vec::new()),
            Value::box_(id(m, layer)?, Vec::new()),
        ],
    );
    machinery_execute(m, cmd)
}

/// The spring-loaded select (ADR-0084): the shell's held-Control chord --
/// hold the modifier and select mode stands for the gesture's duration,
/// release and browse returns. The ADR-0076 chord posture: the same typed
/// commands in-language execute ([`machinery_execute`], the
/// [`toggle_layer`] precedent), so the transaction stamps the command box,
/// undoable like every toggle, and every window converges through the
/// ordinary delta broadcast. `on` is the ABI encoding: true the hold, false
/// the release. Ownership is the vocabulary's, not this function's -- the
/// marker (`ui.screen.spring`, the `ui.view.palette` self-spelling) says
/// whether the mode instance standing when the chord lands is the spring's
/// to close -- so the release of a hand-set select mode is a no-op here too.
pub fn spring_select(m: &mut Machine, on: bool) -> Result<usize, String> {
    let head = if on {
        "ui.screen.spring.hold"
    } else {
        "ui.screen.spring.release"
    };
    let cmd = Value::box_(
        id(m, head)?,
        vec![Value::box_(id(m, "ui.screen.root")?, Vec::new())],
    );
    machinery_execute(m, cmd)
}

/// The machinery's command execution (ADR-0070 decision 2): the driver
/// commits a typed command by asking `db.command.execute` in-language —
/// the same stored clause a view handler calls, so veto/failure/throw
/// semantics and the `db.tx.command` stamp are the ordinary ones. Zero
/// solutions is the veto (the silent decline); a throw propagates.
fn machinery_execute(m: &mut Machine, cmd: Value) -> Result<usize, String> {
    let tx_id = VarId::fresh();
    let tx_var = Value::var_trail("tx".to_string(), tx_id.clone());
    let goal = Predicate::Call {
        head: "db.command.execute".to_string(),
        args: vec![term(m, &tx_var)?, term(m, &cmd)?],
    };
    let mut sols = m.ask(goal, vec![("tx".to_string(), tx_id)]);
    match sols.next() {
        None => Ok(0), // veto: the command produced no transaction
        Some(Err(thrown)) => Err(throw_string(m, &thrown)),
        Some(Ok(_)) => {
            // The executor asserts single-solution itself; more is already
            // its throw. Count defensively the way deliver does.
            let mut count = 1;
            for s in sols.by_ref() {
                if s.is_ok() {
                    count += 1;
                }
            }
            Ok(count)
        }
    }
}

/// The moved commit's drop pre-pass (ADR-0143 as amended): the deepest
/// frame containing the release point runs its view's `ui.view.drop`
/// clause with the dragged morph's value — acceptance executes the
/// clause's action and consumes the gesture (`Some`); every decline —
/// no frame, a frame whose view carries no clause, a clause that yields
/// nothing — is not a commit: `None`, the caller falls through to
/// placement, the move gesture's native semantic. Unlike the tear-off
/// release there is no spawn arm: an empty-board release places, it
/// never duplicates.
fn drop_pre_pass(
    m: &mut Machine,
    frames: &[FrameRect],
    offsets: &std::collections::HashMap<uuid::Uuid, (f64, f64)>,
    dragged: uuid::Uuid,
    at: render::Point,
) -> Result<usize, String> {
    let ids = Ids::resolve(m)?;
    let target = frames.iter().fold(None::<&FrameRect>, |acc, f| {
        let inside = at.x >= f.x && at.x < f.x + f.w && at.y >= f.y && at.y < f.y + f.h;
        let deeper = acc.is_none_or(|best| f.rank() > best.rank());
        if inside && deeper { Some(f) } else { acc }
    });
    let Some(f) = target else {
        return Ok(0);
    };
    let Some(view) = m
        .checkout
        .attr_values(f.morph, ids.morph_view)
        .into_iter()
        .next()
    else {
        return Ok(0);
    };
    let view = ref_of(&view);
    let Some(clause) = m
        .checkout
        .attr_values(view, ids.view_drop)
        .into_iter()
        .next()
    else {
        return Ok(0); // the frame accepts nothing: the move proceeds
    };
    let Some(value) = m
        .checkout
        .attr_values(dragged, ids.morph_value)
        .into_iter()
        .next()
    else {
        return Ok(0); // the dragged morph carries no value: nothing to drop
    };
    // the target-local point: the mount arithmetic, machinery-side
    let (lx, ly) = match f.board.and_then(|b| offsets.get(&b).copied()) {
        Some((ox, oy)) => (at.x - ox - f.px, at.y - oy - f.py),
        None => (at.x - f.px, at.y - f.py),
    };
    tear_drop(
        m,
        &ids,
        &clause,
        f.morph,
        lx,
        ly,
        &TearStamp {
            value,
            view: Value::box_(view, Vec::new()),
            w: 0.0,
            h: 0.0,
        },
    )
}

/// The tear-off release's resolution (ADR-0141/0142): the stamped
/// section's payload resolves the release — the deepest frame containing
/// the point runs its view's `ui.view.drop` clause (the clause's action
/// command the drop executes), the structural spawn when the frame is an
/// embed window (its view is `ui.board`, no drop clause — the mount rule
/// one level down), a silent decline for any other frame (a drop tells
/// the user where things land; a non-accepting frame is not a target and
/// does not fall through to spawn). No frame at all: the release fell on
/// empty plane — the presented board spawns. A section the current render
/// stamps no longer (the mid-drag re-render that dropped or moved the
/// stamped section, ADR-0141's consequences) declines the same way —
/// silence, not a spawn of whatever the section's morph holds.
fn tear_release(
    m: &mut Machine,
    tears: &std::collections::HashMap<u64, TearStamp>,
    frames: &[FrameRect],
    offsets: &std::collections::HashMap<uuid::Uuid, (f64, f64)>,
    section: u64,
    at: render::Point,
) -> Result<usize, String> {
    let ids = Ids::resolve(m)?;
    let Some(stamp) = tears.get(&section) else {
        return Ok(0); // the stamp is gone from the render: decline
    };
    let target = frames.iter().fold(None::<&FrameRect>, |acc, f| {
        let inside = at.x >= f.x && at.x < f.x + f.w && at.y >= f.y && at.y < f.y + f.h;
        let deeper = acc.is_none_or(|best| f.rank() > best.rank());
        if inside && deeper { Some(f) } else { acc }
    });
    match target {
        Some(f) => {
            let Some(view) = m
                .checkout
                .attr_values(f.morph, ids.morph_view)
                .into_iter()
                .next()
            else {
                return Ok(0);
            };
            let view = ref_of(&view);
            if let Some(clause) = m
                .checkout
                .attr_values(view, ids.view_drop)
                .into_iter()
                .next()
            {
                // The target-local point: the root point converted down
                // the frame's chain — the board's offset, then the frame's
                // own position (the mount arithmetic, machinery-side).
                let (lx, ly) = match f.board.and_then(|b| offsets.get(&b).copied()) {
                    Some((ox, oy)) => (at.x - ox - f.px, at.y - oy - f.py),
                    None => (at.x - f.px, at.y - f.py),
                };
                return tear_drop(m, &ids, &clause, f.morph, lx, ly, &stamp);
            }
            if let Some(sub_board) = embed_target(m, &ids, f.morph)? {
                // The embed window: the structural mount wins — the spawn
                // lands on the sub-board, the point converted down the
                // target's chain. The panned embed receives drops at the
                // same visual point, the viewport riding only the offset.
                let Some(&(ox, oy)) = offsets.get(&sub_board) else {
                    return Ok(0);
                };
                let pt = geometry(ids.point, at.x - ox, at.y - oy);
                return tear_spawn(m, &ids, &stamp, sub_board, pt);
            }
            Ok(0) // a non-accepting view: the drop declines silently
        }
        None => {
            // No frame: the release fell on the plane's empty area — the
            // presented board spawns (board = root + origin, the base
            // offset's reading).
            let Some(board) = m
                .checkout
                .attr_values(ids.screen_root, ids.screen_board)
                .into_iter()
                .next()
                .map(|v| ref_of(&v))
            else {
                return Ok(0);
            };
            let Some(&(ox, oy)) = offsets.get(&board) else {
                return Ok(0);
            };
            let pt = geometry(ids.point, at.x - ox, at.y - oy);
            tear_spawn(m, &ids, &stamp, board, pt)
        }
    }
}

/// The drop clause's run (ADR-0142): pure, single-solution — the clause
/// recomputes the target's geometry in-language and hit-tests the local
/// point; the solution is the action command whose batch the drop
/// executes. Zero solutions: the silent decline (absence, the ordinary
/// signal — a non-fitting drop commits nothing, no fall-through to
/// spawn). Several solutions, or a throw: the same decline with a
/// containment diagnostic, acceptance never ambiguous.
fn tear_drop(
    m: &mut Machine,
    ids: &Ids,
    clause: &Value,
    target: uuid::Uuid,
    lx: f64,
    ly: f64,
    stamp: &TearStamp,
) -> Result<usize, String> {
    let cmd_id = VarId::fresh();
    let cmd_var = Value::var_trail("cmd".to_string(), cmd_id.clone());
    let args = Value::list(vec![
        cmd_var,
        Value::box_(target, Vec::new()),
        geometry(ids.point, lx, ly),
        stamp.value.clone(),
    ]);
    let goal = Predicate::Call {
        head: "apply".to_string(),
        args: vec![term(m, &args)?, term(m, clause)?],
    };
    let mut sols = m.ask(goal, vec![("cmd".to_string(), cmd_id)]);
    match sols.next() {
        None => Ok(0), // absence: the silent decline
        Some(Err(thrown)) => {
            let why = throw_string(m, &thrown);
            m.emit(format!(
                "view runtime: the drop clause threw ({why}); the drop declined\n"
            ));
            Ok(0)
        }
        Some(Ok(sol)) => {
            // Any second solution is the ambiguity ADR-0142 refuses,
            // whatever it bound — the decline reads the count, not the
            // contents.
            let extra = sols.count();
            if extra > 0 {
                m.emit(format!(
                    "view runtime: the drop clause yielded {} solutions — acceptance is single-solution; the drop declined\n",
                    extra + 1
                ));
                return Ok(0);
            }
            let Some((_, cmd)) = sol.bindings.iter().find(|(n, _)| n == "cmd") else {
                return Ok(0);
            };
            let cmd = cmd.clone();
            match machinery_execute(m, cmd) {
                Ok(n) => Ok(n),
                Err(why) => {
                    m.emit(format!(
                        "view runtime: the drop's action failed ({why}); the drop declined\n"
                    ));
                    Ok(0)
                }
            }
        }
    }
}

/// The tear-off spawn (ADR-0142): the fresh id minted at the gesture — the
/// machinery is the call site — and the standard `ui.morph.spawn` executed
/// with the stamped value, view, and ghost size at the resolved point.
fn tear_spawn(
    m: &mut Machine,
    ids: &Ids,
    stamp: &TearStamp,
    board: uuid::Uuid,
    pt: Value,
) -> Result<usize, String> {
    let fresh = crate::ids::now_v7();
    let cmd = Value::box_(
        ids.morph_spawn,
        vec![
            Value::box_(fresh, Vec::new()),
            stamp.value.clone(),
            stamp.view.clone(),
            Value::box_(board, Vec::new()),
            pt,
            geometry(ids.size, stamp.w, stamp.h),
        ],
    );
    match machinery_execute(m, cmd) {
        Ok(n) => Ok(n),
        Err(why) => {
            m.emit(format!(
                "view runtime: the tear-off spawn failed ({why}); the drop declined\n"
            ));
            Ok(0)
        }
    }
}

/// Boot repair (the dev-phase posture, [`repair_screen`]'s precedent): a
/// demo view stored before the palette marker existed gains it. The
/// select-mode machinery reads `ui.view.palette` to exempt the palette — and
/// without the marker on a stored session the palette's rows go dead the
/// moment select mode starts (the delivery masking eats the dispatch, and
/// there would be no way back to browse). Bounded like every repair: the
/// next boot finds the attr present and moves on. A missing demo (the
/// ident does not resolve) is nothing to repair.
pub fn repair_palette(m: &mut Machine) -> Result<(), String> {
    use crate::db::Op;
    let marker_attr = match crate::emit::ident_of(m, "ui.view.palette") {
        Ok(id) => id,
        Err(_) => return Ok(()), // pre-0070 vocabulary: nothing to repair with
    };
    let morph_view_attr = crate::emit::ident_of(m, "ui.morph.view")?;
    let chrome = match crate::emit::ident_of(m, "demo.morph.chrome") {
        Ok(id) => id,
        Err(_) => return Ok(()), // no demo stored: nothing to repair
    };
    let view = match m
        .checkout
        .attr_values(chrome, morph_view_attr)
        .into_iter()
        .next()
    {
        Some(v) => ref_of(&v),
        None => return Ok(()),
    };
    if m.checkout
        .attr_values(view, marker_attr)
        .into_iter()
        .next()
        .is_some()
    {
        return Ok(());
    }
    let batch = vec![(
        Op::Assert,
        view,
        marker_attr,
        Value::box_(marker_attr, Vec::new()),
    )];
    // the marker's value is its own 0-item box -- the attr's self-spelling
    m.transact(
        batch,
        Value::string("boot repair: ui.view.palette marker".to_string()),
    )
    .map_err(|e| {
        let v = builtins::write_tx_error(e);
        throw_string(m, &v)
    })?;
    m.emit(format!(
        "view runtime: boot repair — the stored palette view predates the ui.view.palette marker; defaulted\n"
    ));
    Ok(())
}

/// The pan commit (ADR-0055): the viewport origin is database state —
/// retracts/asserts `ui.screen.origin` in one transaction, clamped against the
/// presented board's derived extent minus the viewport (page semantics:
/// `[0, max(0, extent − size)]` per axis), with the resize precedent's
/// no-op suppression (unchanged geometry commits nothing — a same-EAV
/// retract/assert pair would net to absence). The browser gesture machinery
/// (WORKPLAN 7.15) will call this from the scroll commit; until it lands,
/// pan is command-only.
pub fn pan_screen(m: &mut Machine, x: f64, y: f64) -> Result<(), String> {
    use crate::db::Op;
    let ids = Ids::resolve(m)?;
    let screen = id(m, "ui.screen.root")?;
    let size = one_attr(m, screen, ids.screen_size, "ui.screen.size")?;
    let (vw, vh) = stored_pair(&ids, &size).ok_or("ui.screen.size is not a size value")?;
    let board = m
        .checkout
        .attr_values(screen, ids.screen_board)
        .into_iter()
        .next();
    let (max_x, max_y) = match &board {
        Some(b) => {
            let (ew, eh) = presented_extent(m, &ids, ref_of(b));
            // The resize rings (ADR-0074) pad the plane in select mode (the
            // outermost rings paint inside it): the pan clamp pads to match,
            // so the last ring band is reachable at max pan and the client's
            // pre-clamp — which reads the plane's size — agrees.
            let pad = if select_mode(m)? {
                render::RESIZE_RING_STROKE
            } else {
                0.0
            };
            ((ew + pad - vw).max(0.0), (eh + pad - vh).max(0.0))
        }
        None => (0.0, 0.0),
    };
    let new = geometry(ids.point, x.clamp(0.0, max_x), y.clamp(0.0, max_y));
    let old = m
        .checkout
        .attr_values(screen, ids.screen_origin)
        .into_iter()
        .next();
    if let Some(o) = &old {
        if *o == new {
            return Ok(());
        }
    }
    let mut batch = Vec::new();
    if let Some(o) = old {
        batch.push((Op::Retract, screen, ids.screen_origin, o));
    }
    batch.push((Op::Assert, screen, ids.screen_origin, new));
    m.transact(batch, Value::string("pan".to_string()))
        .map_err(|e| throw_string(m, &builtins::write_tx_error(e)))?;
    Ok(())
}

/// The embed pan commit (ADR-0104 decision 4): `pan_screen`'s clamped
/// commit one level down — retract/assert `ui.board.viewport` on the embed
/// morph in one transaction, clamped against the sub-board's derived extent
/// minus the frame interior (page semantics: `[0, max(0, extent −
/// interior)]` per axis; no auto-clamp on content shrink), with the resize
/// precedent's no-op suppression and the select-mode ring pad. Viewport
/// state is database state: it survives reload, replays across windows,
/// and rides the ordinary log.
pub fn pan_embed(m: &mut Machine, embed_morph: uuid::Uuid, x: f64, y: f64) -> Result<(), String> {
    use crate::db::Op;
    let ids = Ids::resolve(m)?;
    let board = embed_target(m, &ids, embed_morph)?.ok_or("the pan target is not an embed")?;
    let size = one_attr(m, embed_morph, ids.morph_size, "ui.morph.size")?;
    let (fw, fh) = stored_pair(&ids, &size).ok_or("ui.morph.size is not a size value")?;
    let interior_w = (fw - 2.0 * EMBED_BORDER).max(1.0);
    let interior_h = (fh - 2.0 * EMBED_BORDER).max(1.0);
    let (ew, eh) = presented_extent(m, &ids, board);
    let pad = if select_mode(m)? {
        render::RESIZE_RING_STROKE
    } else {
        0.0
    };
    let max_x = (ew + pad - interior_w).max(0.0);
    let max_y = (eh + pad - interior_h).max(0.0);
    let new = geometry(ids.point, x.clamp(0.0, max_x), y.clamp(0.0, max_y));
    let old = m
        .checkout
        .attr_values(embed_morph, ids.board_viewport)
        .into_iter()
        .next();
    if let Some(o) = &old {
        if *o == new {
            return Ok(());
        }
    }
    let mut batch = Vec::new();
    if let Some(o) = old {
        batch.push((Op::Retract, embed_morph, ids.board_viewport, o));
    }
    batch.push((Op::Assert, embed_morph, ids.board_viewport, new));
    m.transact(batch, Value::string("embed pan".to_string()))
        .map_err(|e| throw_string(m, &builtins::write_tx_error(e)))?;
    Ok(())
}

/// The presented board's derived extent: the bounding box over its morphs'
/// position + size, origin at (0, 0) — ADR-0055. Boards carry no stored
/// geometry; the page grows as its content does.
fn presented_extent(m: &Machine, ids: &Ids, board: uuid::Uuid) -> (f64, f64) {
    let mut w = 0.0f64;
    let mut h = 0.0f64;
    for e in m.checkout.entities_with(ids.morph_parent) {
        if !m
            .checkout
            .attr_values(e, ids.morph_parent)
            .iter()
            .any(|p| ref_of(p) == board)
        {
            continue;
        }
        if let (Some((px, py)), Some((sw, sh))) = (
            attr_pair(m, ids, e, ids.morph_position),
            attr_pair(m, ids, e, ids.morph_size),
        ) {
            w = w.max(px + sw);
            h = h.max(py + sh);
        }
    }
    (w, h)
}

/// A stored stdlib `point`/`size` attr value → its two float slots.
fn attr_pair(m: &Machine, ids: &Ids, entity: uuid::Uuid, attr: uuid::Uuid) -> Option<(f64, f64)> {
    let stored = m.checkout.attr_values(entity, attr).into_iter().next()?;
    stored_pair(ids, &stored)
}

/// A stored stdlib geometry box → its two float slots (`convert`'s reading,
/// without the protocol re-spelling).
fn stored_pair(ids: &Ids, stored: &Value) -> Option<(f64, f64)> {
    let (box_id, items) = stored.resolve_box().ok()?;
    if box_id != ids.point && box_id != ids.size {
        return None;
    }
    let mut slots = [0.0f64; 2];
    for (i, item) in items.iter().enumerate().take(2) {
        slots[i] = match &*item.0 {
            ValueData::Float(f) => *f,
            ValueData::Int(v) => *v as f64,
            _ => return None,
        };
    }
    Some((slots[0], slots[1]))
}

/// The eyeball board: seed, render once, paint to a PNG — the harness's
/// `board-demo` subcommand. The vertical slice's answer to "what does the
/// machine see": one board, its morphs, one message log.
pub fn board_demo(path: &str, board: Option<&str>) -> Result<(), String> {
    let mut driver = Driver::new(crate::glossary::load_disk_machine());
    // A named board is presented by the navigation command path (clear then
    // re-assert, the demo.editor.clear discipline), so the PNG shows that
    // board with the chrome's readout agreeing.
    if let Some(name) = board {
        let ids = Ids::resolve(&driver.machine)?;
        let screen = id(&driver.machine, "ui.screen.root")?;
        let target = id(&driver.machine, name)?;
        present_board(&mut driver, &ids, screen, target, "board-demo navigate")
            .map_err(|e| format!("navigate to {name}: {e}"))?;
    }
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
        fb.to_png(crate::render::scene::Rgba::new(0, 0, 0, 1.0)),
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

/// Presents a board on the screen: the navigation discipline as data —
/// retract/assert `ui.screen.board` onto the target and reset `ui.screen.origin`
/// to (0, 0). The no-op suppression (the resize precedent): a same-EAV
/// retract/assert pair nets to absence at commit, so presenting the already
/// presented board with the origin it already has commits an empty batch.
/// Shared by `board-demo` and the screenshot manifest's board carriers
/// ([`crate::emit`], ADR-0065).
pub(crate) fn present_board(
    driver: &mut Driver,
    ids: &Ids,
    screen: uuid::Uuid,
    target: uuid::Uuid,
    stamp: &str,
) -> Result<(), String> {
    let mut batch = Vec::new();
    let mut old = driver
        .machine
        .checkout
        .attr_values(screen, ids.screen_board)
        .into_iter()
        .next();
    if let Some(v) = old.take() {
        if ref_of(&v) != target {
            batch.push((crate::db::Op::Retract, screen, ids.screen_board, v));
            batch.push((
                crate::db::Op::Assert,
                screen,
                ids.screen_board,
                Value::box_(target, Vec::new()),
            ));
        }
    } else {
        batch.push((
            crate::db::Op::Assert,
            screen,
            ids.screen_board,
            Value::box_(target, Vec::new()),
        ));
    }
    old = driver
        .machine
        .checkout
        .attr_values(screen, ids.screen_origin)
        .into_iter()
        .next();
    let origin = geometry(ids.point, 0.0, 0.0);
    match old {
        Some(v) if v != origin => {
            batch.push((crate::db::Op::Retract, screen, ids.screen_origin, v));
            batch.push((crate::db::Op::Assert, screen, ids.screen_origin, origin));
        }
        Some(_) => {}
        None => batch.push((crate::db::Op::Assert, screen, ids.screen_origin, origin)),
    };
    driver
        .machine
        .transact(batch, Value::string(stamp.into()))
        .map_err(|e| format!("{:?}", builtins::write_tx_error(e)))?;
    Ok(())
}

/// The screenshot manifest's board-carrier path (ADR-0065): the carrier
/// board presented on a fresh machine session (the caller supplies it — a
/// disk load on the CLI path, a [`crate::glossary::template_machine`]
/// clone on the golden path, ADR-0087), one full driver render
/// with the chrome suppressed ([`Driver::set_chrome`]) — the board page
/// alone, the floating viewport chrome out of the frame. Returns the
/// message log, the board plane's protocol id — the golden paints at the
/// plane's size (the board's derived extent), not the viewport's, so the
/// whole board page is visible regardless of `ui.screen.size` — and the
/// containment diagnostics the render surfaced (a failed view invocation
/// paints the error box by design; the words ride the report).
pub(crate) fn render_board(
    machine: crate::interp::machine::Machine,
    board: uuid::Uuid,
) -> Result<(Vec<Message>, u64, Vec<String>), String> {
    let mut driver = Driver::new(machine);
    driver.set_chrome(false);
    let ids = Ids::resolve(&driver.machine)?;
    let screen = id(&driver.machine, "ui.screen.root")?;
    present_board(&mut driver, &ids, screen, board, "screenshot board carrier")?;
    // The viewport fits the board: the golden is the whole board page, and
    // paint clips the plane's content to the root section's bounds (the
    // viewport metaphor) — at the demo's 480×280 screen the page would crop.
    // The extent transacts as the screen's size (the resize precedent's
    // no-op suppression); chrome keeps its stored screen coordinates.
    let (ew, eh) = presented_extent(&driver.machine, &ids, board);
    let size_attr = id(&driver.machine, "ui.screen.size")?;
    let size_head = id(&driver.machine, "size")?;
    let old = driver
        .machine
        .checkout
        .attr_values(screen, size_attr)
        .into_iter()
        .next();
    let new = geometry(size_head, ew, eh);
    if old.as_ref() != Some(&new) {
        let mut batch = Vec::new();
        if let Some(v) = old {
            batch.push((crate::db::Op::Retract, screen, size_attr, v));
        }
        batch.push((crate::db::Op::Assert, screen, size_attr, new));
        driver
            .machine
            .transact(batch, Value::string("screenshot viewport fit".into()))
            .map_err(|e| format!("{:?}", builtins::write_tx_error(e)))?;
    }
    let msgs = driver.render()?;
    let plane = driver
        .board_plane_id()
        .ok_or("the driver emitted no board plane")?;
    let diagnostics = driver.machine.drain_emitted();
    Ok((msgs, plane, diagnostics))
}

/// The screenshot manifest's screen-carrier path (ADR-0065): the whole
/// presented screen on a fresh machine session (the caller supplies it,
/// per [`render_board`]), one full driver render
/// with the chrome up — chrome and presented board both, the golden's
/// canvas the root section at the stored `ui.screen.size` viewport (no fit
/// transaction, no presentation: a screen golden is the screen as stored).
/// The carrier is a screen entity: the `ui.screen.root` singleton the
/// driver ordinarily presents, or an alternate (`ui.screen.root.dark`, the
/// dark-theme carrier), which [`Driver::set_screen`] presents for this
/// render alone.
pub(crate) fn render_screen(
    machine: crate::interp::machine::Machine,
    screen: uuid::Uuid,
) -> Result<(Vec<Message>, u64, Vec<String>), String> {
    let mut driver = Driver::new(machine);
    let root_entity = id(&driver.machine, "ui.screen.root")?;
    if screen != root_entity {
        driver.set_screen(screen);
    }
    let msgs = driver.render()?;
    let root = driver
        .root_id()
        .ok_or("the driver emitted no root section")?;
    let diagnostics = driver.machine.drain_emitted();
    Ok((msgs, root, diagnostics))
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::expect;
    use crate::interp::machine::Solution;
    use crate::render::{Compositor, Event, EventKind};

    fn driver() -> Driver {
        Driver::new(crate::glossary::template_machine())
    }

    fn run(m: &mut Machine, src: &str) -> Vec<Result<Solution, Value>> {
        let items = crate::parser::parse_top(&src).expect("source parses");
        let (p, named) = crate::interp::lower::lower(&items, &mut m.idents).expect("source lowers");
        m.ask(p, named).by_ref().collect()
    }

    fn buffer(m: &Machine, editor: uuid::Uuid) -> String {
        let v = m
            .checkout
            .attr_values(
                editor,
                id(m, "ui.morph.value").expect("ui.morph.value ident"),
            )
            .into_iter()
            .next()
            .expect("the editor carries a buffer");
        v.resolve_string()
            .expect("the buffer is a string")
            .to_string()
    }

    /// Click a frame (driver-level delivery, the test harness's direct
    /// path) and render — the navigation helper.
    fn click_frame(d: &mut Driver, frame: u64) -> Vec<Message> {
        let delivered = d
            .deliver(&Event {
                section: frame,
                kind: EventKind::Click {
                    at: render::Point::new(10.0, 10.0),
                    tag: None,
                },
            })
            .expect("delivery runs");
        delivered.delivered_or_panic();
        d.render().expect("render")
    }

    /// A synthetic tagged click on the chrome — the dispatch unifies the
    /// click's tag (ADR-0126): the retargeted click's section field is the
    /// pressed button (ADR-0127), whose owner resolves to the same inspector
    /// morph this frame names, so the frame address delivers identically;
    /// the tag is what the handler reads.
    fn click_chrome(d: &mut Driver, seed: &DemoSeed, tag: &str) -> Vec<Message> {
        let frame = d.frame_of[&seed.inspector];
        let delivered = d
            .deliver(&Event {
                section: frame,
                kind: EventKind::Click {
                    at: render::Point::new(0.0, 0.0),
                    tag: Some(tag.to_string()),
                },
            })
            .expect("delivery runs");
        delivered.delivered_or_panic();
        d.render().expect("render")
    }

    /// The new button's mount (ADR-0136): one click, one constructor menu
    /// morph — a regular morph, mounted selected (so the inspector's close
    /// button closes it unpicked) with the mode handoff riding.
    fn mount_new_menu(d: &mut Driver, seed: &DemoSeed) -> uuid::Uuid {
        click_chrome(d, seed, "new");
        selected_of(d).expect("the menu mounted selected")
    }

    /// A synthetic untagged click on the constructor menu's row — the menu
    /// is a regular morph whose card stamps no tag; the handler hit-tests
    /// the point past the card's 4-pixel pad (14-pixel row bands).
    fn click_menu_row(d: &mut Driver, row: usize) {
        let menu = selected_of(d).expect("the menu mounted selected");
        let frame = d.frame_of[&menu];
        let y = 4.0 + 14.0 * row as f64 + 7.0;
        let delivered = d
            .deliver(&Event {
                section: frame,
                kind: EventKind::Click {
                    at: render::Point::new(100.0, y),
                    tag: None,
                },
            })
            .expect("delivery runs");
        delivered.delivered_or_panic();
        d.render().expect("render");
    }

    fn click_chrome_back(d: &mut Driver, seed: &DemoSeed) -> Vec<Message> {
        click_chrome(d, seed, "back")
    }

    fn click_chrome_forward(d: &mut Driver, seed: &DemoSeed) -> Vec<Message> {
        click_chrome(d, seed, "fwd")
    }

    fn click_chrome_home(d: &mut Driver, seed: &DemoSeed) -> Vec<Message> {
        click_chrome(d, seed, "home")
    }

    fn click_chrome_select_mode(d: &mut Driver, seed: &DemoSeed) -> Vec<Message> {
        click_chrome(d, seed, "select")
    }

    fn navigate_to_text(d: &mut Driver, seed: &DemoSeed) -> Vec<Message> {
        let frame = d.frame_of[&seed.home_links[0]];
        click_frame(d, frame)
    }

    fn navigate_to_repl(d: &mut Driver, seed: &DemoSeed) -> Vec<Message> {
        let frame = d.frame_of[&seed.home_links[6]];
        click_frame(d, frame)
    }

    fn navigate_to_graphics(d: &mut Driver, seed: &DemoSeed) {
        let frame = d.frame_of[&seed.home_links[1]];
        click_frame(d, frame);
    }

    /// The inspector's current pick line, read in-language: the screen by
    /// its size attr, the chrome by parent, the render clause applied, the
    /// pick text bound.
    /// The screen's selection, read as ordinary database state — the modal
    /// palette's morph tier presents it (the ladder pane, ADR-0083), and
    /// the driver tests read it directly (the old pick line retired with
    /// ADR-0070's palette).
    fn selected_of(d: &mut Driver) -> Option<uuid::Uuid> {
        let sel_attr = id(&d.machine, "ui.screen.selected").expect("ident");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        d.machine
            .checkout
            .attr_values(screen, sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
    }

    #[test]
    fn styles_measure_through_the_face_table() {
        let mut d = driver();
        // The ADR-0078 migration: ui.doc.style.body's face is an instance
        // ref (font.body.regular), and the layout half measures through the
        // derived face table — the glossary's own string.render.pretty test
        // attrs exercise the path; this pins the seeded machine's table
        // against the compiled face it seeded from.
        let inst = id(&d.machine, "font.body.regular").expect("the instance ident");
        let derived = crate::faces::face_table(&d.machine, inst).expect("the table builds");
        let compiled = crate::render::font::face("body");
        assert_eq!(derived.native_size(), compiled.native_size());
        assert_eq!(derived.blank_advance, compiled.blank_advance);
        for (c, glyph) in compiled.glyphs {
            if *c == ' ' {
                continue; // the blank rule: never a stored character
            }
            let g = derived.glyph(*c).unwrap_or_else(|| panic!("{c:?} missing"));
            assert_eq!((g.advance, g.x, g.y), (glyph.advance, glyph.x, glyph.y));
        }
        assert_eq!(derived.glyphs.len(), compiled.glyphs.len() - 1);

        // The containment posture (ADR-0078 decision 4): a dangling instance
        // ref is a render failure, not a silent fallback — the table errs,
        // and string.render.pretty throws the standard type mismatch.
        let ghost = crate::ids::now_v7();
        assert!(crate::faces::face_table(&d.machine, ghost).is_err());
        let ghost_ident = "test.ghost.instance";
        let style_ident = "test.ghost.style";
        let style = crate::ids::now_v7();
        let ident = |entity: uuid::Uuid, name: &str| {
            (
                crate::db::Op::Assert,
                entity,
                crate::idents::DB_IDENT,
                Value::string(name.to_string()),
            )
        };
        d.machine
            .transact(
                vec![
                    ident(ghost, ghost_ident),
                    ident(style, style_ident),
                    (
                        crate::db::Op::Assert,
                        style,
                        id(&d.machine, "db.schema").unwrap(),
                        Value::box_(id(&d.machine, "ui.text.style").unwrap(), im::Vector::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        style,
                        id(&d.machine, "ui.style.font_face").unwrap(),
                        Value::box_(ghost, im::Vector::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        style,
                        id(&d.machine, "ui.style.font_size").unwrap(),
                        Value::float(14.0),
                    ),
                ],
                Value::string("the dangling-face rig".into()),
            )
            .expect("the rig commits");
        d.machine.sync_ident_datoms();
        let results = run(
            &mut d.machine,
            "catch(db.error.type_mismatch(exp, got):: test.eq(exp, \"ui.font.instance\") end,\
             \n [string.render.pretty(s, [1], 232.0, test.ghost.style())])",
        );
        assert_eq!(results.len(), 1, "the catch fires over the dangling ref");
        assert!(results[0].is_ok(), "and binds the expected/got pair");
    }

    #[test]
    fn seeds_and_renders_the_board() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        let first = d.render().expect("the first render");
        for line in d.machine.drain_emitted() {
            println!("{line}");
        }
        assert!(!first.is_empty(), "the first emission is the full log");

        // The frames: the home board's twenty morphs (the doc column and
        // the nineteen launch buttons) plus the inspector — the screen's
        // own chrome. The remote is a board morph on the deck's own board.
        assert_eq!(
            d.board_morphs.len(),
            20,
            "the doc column, the nineteen buttons"
        );
        assert_eq!(d.screen_morphs, vec![seed.inspector], "the chrome");
        assert!(d.frame_of.contains_key(&seed.home_doc));
        for link in &seed.home_links {
            assert!(d.frame_of.contains_key(link));
        }
        assert!(d.frame_of.contains_key(&seed.inspector));
        assert!(d.root_id().is_some());
        assert!(d.board_plane_id().is_some());

        // The scene paints clean.
        let mut comp = Compositor::new();
        comp.apply_log(&first);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");

        // A quiet batch: nothing changed, no deltas.
        let second = d.render().expect("the second render");
        assert!(second.is_empty(), "no changes → no deltas");
    }

    #[test]
    fn theme_rides_the_screen_across_navigation() {
        // ADR-0100's ownership move: the theme is the screen singleton's
        // preference — the seed puts ui.screen.theme on the screen, and a
        // navigation re-points the presented board without touching it, so
        // the palette is consistent across board switches by construction.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let theme_attr = id(&d.machine, "ui.screen.theme").expect("attr");
        let classic = id(&d.machine, "demo.theme.classic").expect("classic");
        let themed = d
            .machine
            .checkout
            .attr_values(screen, theme_attr)
            .into_iter()
            .next()
            .expect("the seed themes the screen");
        assert_eq!(ref_of(&themed), classic);
        let _ = d.render().expect("warm render");

        navigate_to_text(&mut d, &seed);
        let board_attr = id(&d.machine, "ui.screen.board").expect("attr");
        let presented = d
            .machine
            .checkout
            .attr_values(screen, board_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("a board is presented");
        assert_ne!(
            presented,
            id(&d.machine, "demo.board").expect("the home board"),
            "the navigation moved"
        );
        let still = d
            .machine
            .checkout
            .attr_values(screen, theme_attr)
            .into_iter()
            .next()
            .expect("the theme survives");
        assert_eq!(
            ref_of(&still),
            classic,
            "navigation never touches the theme"
        );
    }
    /// The frame's UpsertSection caret prop from one render's messages (the
    /// frame is new on the mount render, so its full upsert rides the delta).
    fn upsert_caret_of(msgs: &[Message], frame: u64) -> Option<render::scene::Caret> {
        msgs.iter()
            .find_map(|m| match m {
                Message::UpsertSection(s) if s.id == frame => Some(s.caret),
                _ => None,
            })
            .flatten()
    }

    /// Mount a morph on the screen (chrome, like the created editors) with a
    /// view and a value — the five required attrs, a y-offset per mount.
    fn mount_editor(
        d: &mut Driver,
        view: uuid::Uuid,
        value: uuid::Uuid,
        y: f64,
        w: f64,
        h: f64,
    ) -> uuid::Uuid {
        let m = &d.machine;
        let ids = Ids::resolve(m).expect("ids");
        let screen = id(m, "ui.screen.root").expect("screen");
        let e = crate::ids::now_v7();
        let datoms = vec![
            (
                crate::db::Op::Assert,
                e,
                ids.morph_view,
                Value::box_(view, Vec::new()),
            ),
            (
                crate::db::Op::Assert,
                e,
                id(m, "ui.morph.value").expect("ui.morph.value"),
                Value::box_(value, Vec::new()),
            ),
            (
                crate::db::Op::Assert,
                e,
                ids.morph_parent,
                Value::box_(screen, Vec::new()),
            ),
            (
                crate::db::Op::Assert,
                e,
                ids.morph_position,
                Value::box_(ids.point, vec![Value::float(12.0), Value::float(y)]),
            ),
            (
                crate::db::Op::Assert,
                e,
                ids.morph_size,
                Value::box_(ids.size, vec![Value::float(w), Value::float(h)]),
            ),
        ];
        d.machine
            .transact(datoms, Value::string("frame-caret mount".into()))
            .expect("the mount commits");
        e
    }

    /// The entity editor's edit-state rows, decoded: per-row
    /// [buffer, caret, anchor] with the caret/anchor tolerating the int/float
    /// spellings the commands store.
    fn editor_rows(m: &Machine, editor: uuid::Uuid) -> Vec<(String, f64, f64)> {
        let rows_v = m
            .checkout
            .attr_values(editor, id(m, "db.entity.editor.rows").expect("rows ident"))
            .into_iter()
            .next()
            .expect("the edit state carries rows");
        let (_, items) = rows_v.resolve_box().expect("rows is a list box");
        let num = |v: &Value| match &*v.0 {
            ValueData::Float(f) => *f,
            ValueData::Int(i) => *i as f64,
            _ => panic!("a row index is numeric"),
        };
        items
            .iter()
            .map(|row| {
                let (_, parts) = row.resolve_box().expect("a row is a list box");
                let buf = match &*parts[0].0 {
                    ValueData::String(s) => s.clone(),
                    _ => panic!("a row buffer is a string"),
                };
                (buf, num(&parts[1]), num(&parts[2]))
            })
            .collect()
    }

    /// The entity editor's focused row, decoded; None when the edit state is
    /// disposed (the derived posture).
    fn editor_focus(m: &Machine, editor: uuid::Uuid) -> Option<f64> {
        m.checkout
            .attr_values(
                editor,
                id(m, "db.entity.editor.focus").expect("focus ident"),
            )
            .into_iter()
            .next()
            .map(|v| match &*v.0 {
                ValueData::Float(f) => *f,
                ValueData::Int(i) => *i as f64,
                _ => panic!("the focus row is numeric"),
            })
    }

    /// Routes one compositor press at world coordinates through the driver:
    /// pointer_down, take_events, deliver each.
    fn press_at(comp: &mut Compositor, d: &mut Driver, world: render::Point) -> Option<u64> {
        let won = comp.pointer_down(world);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        won
    }

    /// Routes one compositor release (the click commit rides it).
    fn release_at(comp: &mut Compositor, d: &mut Driver, world: render::Point) {
        comp.pointer_up(world);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
    }

    /// Routes one compositor move under the grab.
    fn move_to(comp: &mut Compositor, d: &mut Driver, world: render::Point) {
        comp.pointer_move(world);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
    }

    #[test]
    fn the_entity_editor_routes_row_presses_drags_and_typing_through_the_hit_test() {
        // ADR-0111's regression, browser-shaped: the entity editor's handlers
        // are written frame-local, and the delivered payloads ARE frame-local
        // now — a compositor press at world coordinates lands the caret in
        // the row the eye clicked (row 2 of three), a drag in row 2 extends
        // its selection, and a keystroke edits row 2. The frame-addressed
        // handler tests pin the arithmetic; this one pins the space the
        // compositor hands them — under the old section-local delivery every
        // row press failed (dy = py − 20 with a row-local py) and typing
        // edited row 0.
        let mut d = driver();
        let _seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let de = id(&d.machine, "db.entity.editor").expect("db.entity.editor");
        let specimen = id(&d.machine, "demo.editors.specimen").expect("specimen");
        let ed = mount_editor(&mut d, de, specimen, 40.0, 320.0, 124.0);
        comp.apply_log(&d.render().expect("render"));
        let frame = d.frame_of[&ed];
        let fpos = comp.section(frame).expect("the frame is live").position;
        // row 2's band: frame-local y [60, 80); press x 20 puts the caret
        // a few graphemes into the row's derived buffer
        let press = press_at(
            &mut comp,
            &mut d,
            render::Point::new(fpos.x + 20.0, fpos.y + 70.0),
        );
        assert_ne!(
            press,
            Some(frame),
            "the row's input section wins, not the frame"
        );
        comp.apply_log(&d.render().expect("render after press"));
        assert_eq!(
            editor_focus(&d.machine, ed),
            Some(2.0),
            "the pressed row focused"
        );
        // the press stores the full derivation (the untouched rows carried);
        // the specimen's derived count is read back, never hardcoded
        let rows = editor_rows(&d.machine, ed);
        assert!(rows.len() >= 3, "row 2 exists: {rows:?}");
        let (buf2, caret2, anchor2) = rows[2].clone();
        assert!(caret2 > 0.0, "the press placed the caret: {rows:?}");
        assert_eq!(caret2, anchor2, "the anchor collapsed onto the caret");
        // the drag extends the selection within row 2: the caret moves
        // right, the anchor stays where the press put it
        move_to(
            &mut comp,
            &mut d,
            render::Point::new(fpos.x + 60.0, fpos.y + 70.0),
        );
        let rows = editor_rows(&d.machine, ed);
        let (_, caret3, anchor3) = rows[2].clone();
        assert!(
            caret3 > anchor3,
            "the drag extended the selection: {rows:?}"
        );
        assert_eq!(anchor3, anchor2, "the anchor stayed at the press");
        // typing edits the focused row: the key routes to the focused frame
        // (the press's ui.focus rode the render), the handler edits row 2's
        // buffer
        comp.key("x", &[]);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        let rows = editor_rows(&d.machine, ed);
        let (buf3, caret4, anchor4) = rows[2].clone();
        // the keystroke REPLACES the drag's selection: the span from the
        // press's anchor to the drag's caret, one char in
        assert!(caret4 == anchor4, "the insert collapsed the selection");
        let expected = format!("{}x{}", &buf2[..anchor3 as usize], &buf2[caret3 as usize..]);
        assert_eq!(buf3, expected, "the keystroke replaced the selection");
    }

    #[test]
    fn the_entity_editor_bar_buttons_dispatch_through_the_hit_test() {
        // The bar's other half: add, save, and reset clicks route through the
        // compositor at world coordinates. The buttons capture only the
        // click, so the frame's tree root grabs the press and the click
        // commits addressed to it — the payload frame-local by contract now
        // (ADR-0111), where before it was frame-local only by the
        // root-at-origin coincidence the survey recorded.
        let mut d = driver();
        let _seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let de = id(&d.machine, "db.entity.editor").expect("db.entity.editor");
        let specimen = id(&d.machine, "demo.editors.specimen").expect("specimen");
        let ed = mount_editor(&mut d, de, specimen, 40.0, 320.0, 124.0);
        comp.apply_log(&d.render().expect("render"));
        let frame = d.frame_of[&ed];
        let fpos = comp.section(frame).expect("the frame is live").position;
        let third = (320.0 - 16.0) / 3.0;
        // the derived row count, read back through a throwaway press (the
        // press stores the whole derivation), then disposed — the bar's
        // geometry computes from it, never hardcoded
        press_at(
            &mut comp,
            &mut d,
            render::Point::new(fpos.x + 20.0, fpos.y + 50.0),
        );
        comp.apply_log(&d.render().expect("render"));
        let n = editor_rows(&d.machine, ed).len();
        assert!(n >= 3, "the specimen derives at least three rows");
        let bar_y = 20.0 + n as f64 * 20.0;
        let reset = render::Point::new(
            fpos.x + 8.0 + third * 2.0 + 8.0 + third / 2.0,
            fpos.y + bar_y + 12.0,
        );
        // the throwaway press grabbed the row's section; the reset press
        // replaces the grab (the old grab is overwritten, never read), and
        // the release commits the click addressed to the frame's tree root
        // the mount's stored height must agree with the derivation (the
        // specimen's row count moved under main's demo-doc prune): resize to
        // the render's own arithmetic — the bar band ends the frame, and
        // `bar` reads it back as height - 24
        let ids = Ids::resolve(&d.machine).expect("ids");
        let old_size = d
            .machine
            .checkout
            .attr_values(ed, ids.morph_size)
            .into_iter()
            .next()
            .expect("the mount carries its size");
        d.machine
            .transact(
                vec![
                    (crate::db::Op::Retract, ed, ids.morph_size, old_size),
                    (
                        crate::db::Op::Assert,
                        ed,
                        ids.morph_size,
                        Value::box_(
                            ids.size,
                            vec![Value::float(320.0), Value::float(bar_y + 24.0)],
                        ),
                    ),
                ],
                Value::string("the bar probe's derived frame height".into()),
            )
            .expect("the resize commits");
        comp.apply_log(&d.render().expect("render after the resize"));
        press_at(&mut comp, &mut d, reset);
        release_at(&mut comp, &mut d, reset);
        comp.apply_log(&d.render().expect("render after the throwaway reset"));
        assert!(
            d.machine
                .checkout
                .attr_values(ed, id(&d.machine, "db.entity.editor.rows").expect("rows"))
                .is_empty(),
            "the throwaway press disposed"
        );
        // the bar sits at frame-local y bar_y (the derived rows), the
        // three equal-width buttons across the band's 24 pixels
        let add = render::Point::new(fpos.x + 8.0 + third / 2.0, fpos.y + bar_y + 12.0);
        let save = render::Point::new(
            fpos.x + 8.0 + third + 4.0 + third / 2.0,
            fpos.y + bar_y + 12.0,
        );

        // add: one blank row, focused — the frame grows one band, so the
        // later clicks aim at the moved bar
        press_at(&mut comp, &mut d, add);
        comp.apply_log(&d.render().expect("render after add"));
        release_at(&mut comp, &mut d, add);
        comp.apply_log(&d.render().expect("render"));
        let rows_after_add = editor_rows(&d.machine, ed);
        assert_eq!(rows_after_add.len(), n + 1, "the blank row appended");
        assert_eq!(
            editor_focus(&d.machine, ed),
            Some(n as f64),
            "the blank row focused"
        );
        let bar_y2 = 20.0 + (n as f64 + 1.0) * 20.0;
        let save2 = render::Point::new(
            fpos.x + 8.0 + third + 4.0 + third / 2.0,
            fpos.y + bar_y2 + 12.0,
        );

        // save: every row blank, so the submit deletes them, commits nothing
        // to the subject, and disposes of the edit state
        press_at(&mut comp, &mut d, save2);
        release_at(&mut comp, &mut d, save2);
        comp.apply_log(&d.render().expect("render after save"));
        assert!(
            d.machine
                .checkout
                .attr_values(ed, id(&d.machine, "db.entity.editor.rows").expect("rows"))
                .is_empty(),
            "the save disposed of the edit state"
        );
        assert_eq!(editor_focus(&d.machine, ed), None, "the focus retracted");

        // reset: type into a fresh blank row, then reset disposes without
        // committing — the subject's label untouched
        press_at(&mut comp, &mut d, add);
        release_at(&mut comp, &mut d, add);
        comp.apply_log(&d.render().expect("render"));
        press_at(
            &mut comp,
            &mut d,
            render::Point::new(fpos.x + 20.0, fpos.y + bar_y + 10.0),
        );
        comp.apply_log(&d.render().expect("render"));
        comp.key("x", &[]);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        let rows = editor_rows(&d.machine, ed);
        assert_eq!(rows[n].0, "x", "the typed blank row: {rows:?}");
        // the row grab is still held (the key never released it); the reset
        // press replaces it and the release commits the click — at the bar's
        // MOVED position (the add grew the frame one band)
        let reset2 = render::Point::new(
            fpos.x + 8.0 + third * 2.0 + 8.0 + third / 2.0,
            fpos.y + bar_y2 + 12.0,
        );
        press_at(&mut comp, &mut d, reset2);
        release_at(&mut comp, &mut d, reset2);
        comp.apply_log(&d.render().expect("render after reset"));
        assert!(
            d.machine
                .checkout
                .attr_values(ed, id(&d.machine, "db.entity.editor.rows").expect("rows"))
                .is_empty(),
            "the reset disposed of the edit state"
        );
        let label = d
            .machine
            .checkout
            .attr_values(
                specimen,
                id(&d.machine, "demo.board.label").expect("label attr"),
            )
            .into_iter()
            .next()
            .expect("the label datom");
        match &*label.0 {
            ValueData::String(s) => assert_eq!(s, "specimen", "reset committed nothing"),
            _ => panic!("the label is a string"),
        }
    }

    #[test]
    fn the_field_caret_paints_when_focused() {
        // ADR-0053's caret, end to end through the assembly's hoist: a value
        // editor pressed into focus paints its caret bar — the frame carries
        // the tree's unique caret annotation translated frame-local (the
        // field sits at the frame's origin, so the bar lands at the walk's
        // (4, 3), the gutter plus the 22-band's vertical centering).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let root = d.root_id().expect("root");
        // select mode, then the create tier's new flow (ADR-0136): the new
        // button mounts the constructor menu, the value row's click closes
        // it and executes — the fresh editor mounts on the screen, selected.
        click_chrome_select_mode(&mut d, &seed);
        click_chrome(&mut d, &seed, "new");
        click_menu_row(&mut d, 0);
        let editor = selected_of(&mut d).expect("the fresh editor is selected");
        comp.apply_log(&d.render().expect("render after create"));
        let frame = d.frame_of[&editor];
        // the press focuses: the handler sends ui.focus(morph), the driver
        // translates to SetFocus on the frame at the next render
        d.deliver(&Event {
            section: frame,
            kind: EventKind::PointerDown(render::Point::new(16.0, 11.0)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        let msgs = d.render().expect("render after focus");
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::SetFocus(Some(f)) if *f == frame)),
            "the press focused the editor's frame: {msgs:?}"
        );
        comp.apply_log(&msgs);
        // the hoisted prop rides the frame — and the press itself is a
        // caret-placement press, so the bar sits wherever the walk measured
        // it (past the derived buffer, the press clamping to the length);
        // the bar's pixels over the chrome are the REPL probe's honest
        // assertion (the_input_caret_paints_over_the_chrome_when_focused —
        // an empty input buffer puts no glyph ink near the bar to confound
        // the sample), this test pins the create flow end to end
        let caret = comp
            .section(frame)
            .expect("the frame is live")
            .caret
            .expect("the frame carries the hoisted caret");
        assert_eq!(caret.height, 16.0, "the headline face's line height");
        assert!(caret.position.y == 3.0, "the 22-band's vertical centering");
    }

    #[test]
    fn the_input_caret_paints_over_the_chrome_when_focused() {
        // The honest paint probe: the REPL's input with an empty buffer —
        // no glyph ink anywhere near the bar's column, so black rows there
        // can only be the caret bar reading over the chrome fill. The frame
        // carries the hoisted annotation; the focused frame paints it AFTER
        // its subtree (the pre-hoist paint order buried the bar under the
        // input's background fill — the caret-less editors the browser
        // showed).
        let mut d = driver();
        let _seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let root = d.root_id().expect("root");
        let live = id(&d.machine, "demo.repl.session.live").expect("live session");
        let repl_view = id(&d.machine, "repl.session").expect("repl.session");
        let morph = mount_editor(&mut d, repl_view, live, 40.0, 288.0, 176.0);
        comp.apply_log(&d.render().expect("render"));
        let frame = d.frame_of[&morph];
        // the press focuses and places the caret (the empty buffer clamps
        // every press to index 0)
        d.deliver(&Event {
            section: frame,
            kind: EventKind::PointerDown(render::Point::new(60.0, 160.0)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        let msgs = d.render().expect("render after focus");
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::SetFocus(Some(f)) if *f == frame)),
            "the press focused the repl morph's frame: {msgs:?}"
        );
        comp.apply_log(&msgs);
        // the hoisted bar: the input at (4 + prompt + 4, h - 24), the walk's
        // caret at + (4, 3) inside it — read it back rather than recompute
        let caret = comp
            .section(frame)
            .expect("the frame is live")
            .caret
            .expect("the frame carries the hoisted caret");
        assert_eq!(caret.height, 14.0, "the body face's line height");
        let fb = comp.paint(comp.section(root).expect("root section").size, 2);
        // every device row of both bar columns black — the chrome fill's
        // white is under it, the transcript bands stop at the input band
        let ids = Ids::resolve(&d.machine).expect("ids");
        let pos = d
            .machine
            .checkout
            .attr_values(morph, ids.morph_position)
            .into_iter()
            .next()
            .expect("the morph carries its position");
        let (px, py) = stored_pair(&ids, &pos).expect("a point");
        let rows = (caret.height as u32) * 2;
        let bx = (px + caret.position.x) as u32 * 2;
        let by = (py + caret.position.y) as u32 * 2;
        for cx in [bx, bx + 1] {
            let mut hits = 0u32;
            for j in by..by + rows {
                if fb.pixel(cx, j) == Some([0, 0, 0, 255]) {
                    hits += 1;
                }
            }
            assert_eq!(hits, rows, "the caret bar reads over the chrome at {cx}");
        }
    }

    #[test]
    fn the_repl_press_places_the_caret_measured() {
        // ADR-0107's press migration, through the driver: a press into the
        // REPL's input places the caret at the measured index —
        // ui.field.index.at over ui.input.body.text(), the monospace cell
        // arithmetic gone. The typing tests' fresh-session morph is the
        // surface (the board's fresh variant); a buffer is committed
        // boundary-side first so the press has something to index into.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_repl(&mut d, &seed);
        let frame = d.frame_of[&seed.repl];
        let session = seed.repl_session;
        // a buffer to press into, committed boundary-side (the retracts
        // carrying the seeded empty, ADR-0009's same-EAV netting)
        let input_attr = id(&d.machine, "repl.session.input").expect("input attr");
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Retract,
                        session,
                        input_attr,
                        Value::string(String::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        session,
                        input_attr,
                        Value::string("hello world".into()),
                    ),
                ],
                Value::string("the measured-press probe's buffer".into()),
            )
            .expect("the buffer commits");
        d.render().expect("render the buffer");
        // The press's handler reads the point in the OWNING FRAME's
        // frame-local coordinates (ADR-0111); the driver's direct path hands
        // it over as sent, so the test sends the frame-local value — the
        // field's origin (the 4-pixel gutters plus the measured "> " prompt,
        // the render's own inset arithmetic) plus the field-local point.
        // The "hel" boundary — the "he" measure + half the l advance — is
        // the third grapheme's midpoint: inside it, short of the fourth's,
        // so the measured walk places the caret at 3.
        let m = render::font::bundled_metrics("body", 14.0);
        let inset = 4.0 + render::font::measure("> ", &m) + 4.0;
        let press_x =
            inset + render::font::measure("he", &m) + render::font::measure("l", &m) / 2.0 + 1.0;
        let field_y = 176.0 - 24.0;
        d.deliver(&Event {
            section: frame,
            kind: EventKind::PointerDown(render::Point::new(press_x, field_y + 8.0)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        let caret = d
            .machine
            .checkout
            .attr_values(
                session,
                id(&d.machine, "repl.session.caret").expect("caret attr"),
            )
            .into_iter()
            .next()
            .expect("the session carries a caret");
        assert_eq!(caret.resolve_int().unwrap(), 3, "the press measured hel");
        let anchor = d
            .machine
            .checkout
            .attr_values(
                session,
                id(&d.machine, "repl.session.anchor").expect("anchor attr"),
            )
            .into_iter()
            .next()
            .expect("the session carries an anchor");
        assert_eq!(anchor.resolve_int().unwrap(), 3, "the press collapsed");
        // and past the text clamps to the length (the press stays inside
        // the field's right edge so routing still hits it)
        d.deliver(&Event {
            section: frame,
            kind: EventKind::PointerDown(render::Point::new(inset + 200.0, field_y + 8.0)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        let caret = d
            .machine
            .checkout
            .attr_values(
                session,
                id(&d.machine, "repl.session.caret").expect("caret attr"),
            )
            .into_iter()
            .next()
            .expect("the session carries a caret");
        assert_eq!(caret.resolve_int().unwrap(), 11, "past the text clamps");
    }

    #[test]
    fn the_frame_caret_hoists_the_focused_row_and_moves_with_focus() {
        // The hoist rule at the message level: a single-caret view lifts its
        // annotation to the frame, translated frame-local (the walk's (4, 3)
        // at the field's origin); the entity editor's multi-input frame now
        // carries exactly one caret — the FOCUSED row's, the render passing
        // ui.input.focused() per row (ADR-0111's params key; the display
        // state is the view's own declared focus param, database state) —
        // and the hoisted bar moves with the focus.
        let mut d = driver();
        let _seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let specimen = id(&d.machine, "demo.editors.specimen").expect("specimen");
        let ve = id(&d.machine, "value.editor").expect("value.editor");
        let de = id(&d.machine, "db.entity.editor").expect("db.entity.editor");
        // the entity editor on the specimen: the derived rows each render an
        // input, but only the focused row's field carries the caret — the
        // focus param's default 0 puts it in row 0, the walk's (4, 3) at the
        // row field's origin (0, 20), so the hoist lands at (4, 23)
        let ed = mount_editor(&mut d, de, specimen, 40.0, 320.0, 124.0);
        let msgs = d.render().expect("render");
        comp.apply_log(&msgs);
        assert!(
            d.machine.drain_emitted().is_empty(),
            "the mounted editors render contained: containment diagnostics rode the render"
        );
        let frame_ed = d.frame_of[&ed];
        let ups_ed = upsert_caret_of(&msgs, frame_ed);
        assert_eq!(
            ups_ed,
            Some(render::scene::Caret {
                position: render::Point::new(4.0, 23.0),
                height: 14.0,
            }),
            "the focused row's caret hoists, translated frame-local: {ups_ed:?}"
        );
        // the focus moves: a compositor press in row 2 writes the focus
        // param, the re-render emits row 2's caret alone, the hoisted bar
        // moves to the row-2 band (20 + 2·20 + 3 = 63), its x measured into
        // the pressed buffer
        let fpos = comp.section(frame_ed).expect("the frame is live").position;
        press_at(
            &mut comp,
            &mut d,
            render::Point::new(fpos.x + 20.0, fpos.y + 70.0),
        );
        let msgs = d.render().expect("render after the press");
        let moved = upsert_caret_of(&msgs, frame_ed).expect("the hoisted bar moves");
        assert_eq!(
            (moved.position.y, moved.height),
            (63.0, 14.0),
            "the bar moved to the focused row's band: {moved:?}"
        );
        assert!(
            moved.position.x > 4.0,
            "the bar sits at the pressed index: {moved:?}"
        );
        // the value editor on the same specimen: one caret prop, hoisted —
        // the walk's caret at (4, (22-16)/2 = 3), the field at the origin
        let ve_m = mount_editor(&mut d, ve, specimen, 80.0, 260.0, 22.0);
        let msgs = d.render().expect("render");
        let frame_ve = d.frame_of[&ve_m];
        let ups_ve = upsert_caret_of(&msgs, frame_ve);
        assert_eq!(
            ups_ve,
            Some(render::scene::Caret {
                position: render::Point::new(4.0, 3.0),
                height: 16.0,
            }),
            "the unique caret hoists, translated frame-local"
        );
    }

    #[test]
    fn the_backdrop_paints_and_recolors() {
        // ADR-0100's machinery half: the driver splices a full-viewport
        // background rect as the first draw under the root — the exposed
        // plane reads as the theme's background slot, not the compositor's
        // transparent clear — and ui.screen.set_theme recolors it on the
        // next render, through the ordinary command flow.
        let mut d = driver();
        let _seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("first render"));
        let canvas = comp
            .section(d.root_id().expect("root"))
            .expect("root section")
            .size;
        // The expected backdrop color is the screen's current theme's
        // background slot — read from the machine, never transcribed.
        let rgba = |c: crate::render::scene::Rgba| [c.r, c.g, c.b, (c.a * 255.0).round() as u8];
        let backdrop = |m: &Machine| {
            let screen = id(m, "ui.screen.root").expect("screen");
            expect::theme_slot(m, expect::screen_theme(m, screen), "color.background")
        };
        let fb = comp.paint(canvas, 2);
        assert_eq!(
            fb.pixel(2, 2),
            Some(rgba(backdrop(&d.machine))),
            "the seeded theme's background slot is the exposed plane"
        );

        // The recolor: execute the command in-language (the screen minted a
        // test ident; `test.screen` is a recorded prefix, so the namespace
        // constraint holds) and re-render.
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let ident = (
            crate::db::Op::Assert,
            screen,
            crate::idents::DB_IDENT,
            Value::string("test.screen.under.theme".to_string()),
        );
        d.machine
            .transact(vec![ident], Value::string("the theme-test ident".into()))
            .expect("the ident commits");
        d.machine.sync_ident_datoms();
        let results = run(
            &mut d.machine,
            "db.command.execute(_, ui.screen.set_theme(test.screen.under.theme(), demo.theme.dark()))",
        );
        assert_eq!(results.len(), 1);
        assert!(results[0].is_ok(), "the command executes: {:?}", results[0]);
        comp.apply_log(&d.render().expect("re-render"));
        let fb = comp.paint(canvas, 2);
        assert_eq!(
            fb.pixel(2, 2),
            Some(rgba(backdrop(&d.machine))),
            "the new theme's background slot takes over at draw time"
        );
    }

    #[test]
    fn first_emission_plus_deltas_paints_bit_identically() {
        // The reconciler's equivalence criterion, through the driver: a
        // warm compositor fed the first emission plus the delta after an
        // edit paints exactly what a fresh full emission paints.
        let mut warm = driver();
        let seed_w = demo_entities(&warm.machine).expect("demo entities");
        let warm_first = warm.render().expect("first");
        let nav = navigate_to_text(&mut warm, &seed_w);
        let first = [warm_first, nav].concat();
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
        let seed_f = demo_entities(&fresh.machine).expect("demo entities");
        // Same sequence, replayed through the same delivery path: a warm
        // render, the navigation, the key, then the machine moves into a
        // fresh driver whose first emission is the full log of the
        // post-edit state — the equivalence criterion's right side.
        let _ = fresh.render().expect("warm");
        navigate_to_text(&mut fresh, &seed_f);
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
        let seed = demo_entities(&d.machine).expect("demo entities");
        let warm = d.render().expect("warm render");
        assert!(!warm.is_empty());
        navigate_to_text(&mut d, &seed);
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
        d.render().expect("warm render");
        let dropped = d
            .deliver(&Event {
                section: 99_999,
                kind: EventKind::Click {
                    at: render::Point::new(1.0, 1.0),
                    tag: None,
                },
            })
            .expect("delivery runs");
        assert!(matches!(dropped, Delivery::Dropped));
    }

    #[test]
    fn the_board_plane_is_machinerys() {
        // The plane section owns to the driver, never a morph (ADR-0055):
        // an event addressed to it drops — undelivered is a normal outcome.
        let mut d = driver();
        d.render().expect("warm render");
        let plane = d.board_plane_id().expect("the plane section exists");
        let dropped = d
            .deliver(&Event {
                section: plane,
                kind: EventKind::Click {
                    at: render::Point::new(1.0, 1.0),
                    tag: None,
                },
            })
            .expect("delivery runs");
        assert!(matches!(dropped, Delivery::Dropped));
    }

    #[test]
    fn scroll_commits_pan_via_the_plane() {
        // The scroll commit path end to end (ADR-0055 decision 6): routed
        // to the plane, driver-handled — pan_screen clamps and commits —
        // and the next render moves the plane. The text board is the
        // exercised one (home is pannable on boot now too).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_text(&mut d, &seed);
        let plane = d.board_plane_id().expect("plane");

        let delivered = d
            .deliver(&Event {
                section: plane,
                kind: EventKind::Scrolled(render::Point::new(156.0, 40.0)),
            })
            .expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(1)), "{delivered:?}");
        assert_eq!(origin_of(&d), (0.0, 40.0), "clamped to the extent");
        let deltas = d.render().expect("render");
        assert!(!deltas.is_empty(), "the pan moved the plane");

        // Clamping happens at commit: an over-the-edge request clamps.
        d.deliver(&Event {
            section: plane,
            kind: EventKind::Scrolled(render::Point::new(9999.0, -3.0)),
        })
        .expect("delivery runs");
        assert_eq!(origin_of(&d), (0.0, 0.0));

        // Presses and moves on the plane drop (machinery, no handler).
        let dropped = d
            .deliver(&Event {
                section: plane,
                kind: EventKind::PointerDown(render::Point::new(1.0, 1.0)),
            })
            .expect("delivery runs");
        assert!(matches!(dropped, Delivery::Dropped));

        // A scroll commit addressed to a morph goes to the morph's handler:
        // the editor's catch-all consumes it (a no-op run), and nothing
        // pans — the plane is the only scroll capture that matters.
        let editor_frame = d.frame_of[&seed.editor];
        let delivered = d
            .deliver(&Event {
                section: editor_frame,
                kind: EventKind::Scrolled(render::Point::new(50.0, 50.0)),
            })
            .expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(1)), "{delivered:?}");
        assert_eq!(origin_of(&d), (0.0, 0.0), "no pan");

        // The emitted scene routes: the plane captures presses and scroll
        // (the client's gesture engine reads exactly this).
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(5.0, 5.0));
        let evs = comp.take_events();
        assert_eq!(evs.len(), 1, "the press hit the plane");
        assert_eq!(evs[0].section, plane);
        comp.scroll_commit(
            render::Point::new(5.0, 5.0),
            render::Point::new(1.0, 1.0),
            Some(plane),
        );
        assert_eq!(comp.take_events().len(), 1, "the plane captures scroll");
        // Dead space — past the plane's extent, clear of every section —
        // falls to the plane as the client's fallback (the extent is the
        // content box; the scroll surface is the viewport).
        comp.scroll_commit(
            render::Point::new(400.0, 250.0),
            render::Point::new(1.0, 1.0),
            Some(plane),
        );
        let evs = comp.take_events();
        assert_eq!(evs.len(), 1, "dead space falls to the plane");
        assert_eq!(evs[0].section, plane);
    }

    #[test]
    fn demo_data_seeds_once_and_forks_skip_loudly() {
        // Seed-once semantics: a fresh vocabulary-only machine seeds; a
        // second load skips (the probe — the source never clobbers stored
        // demo state, a hard reset re-seeds); force re-lands (the dev
        // loop); and a log whose demo idents point at foreign entities (a
        // structure change the pinned ids disagree with) refuses the load
        // and skips loudly — the boot continues without re-seeding.
        let glossary =
            std::fs::read_to_string(crate::validator::GLOSSARY_PATH).expect("glossary readable");
        let demo = std::fs::read_to_string(crate::validator::DEMO_PATH).expect("demo readable");
        let mut machine = crate::glossary::load_machine_with(&[&glossary]);
        assert!(
            id(&machine, "demo.theme.classic").is_err(),
            "the vocabulary alone carries no demo"
        );
        assert!(
            load_demo_text(&mut machine, &demo, false).expect("load"),
            "a fresh machine seeds"
        );
        assert!(id(&machine, "demo.theme.classic").is_ok());
        assert!(
            !load_demo_text(&mut machine, &demo, false).expect("skip"),
            "a second load skips"
        );
        assert!(
            load_demo_text(&mut machine, &demo, true).expect("force"),
            "force re-lands"
        );
        demo_entities(&machine).expect("the demo idents resolve");

        // The stale-definition shape (ADR-0112's delivery): a log seeded
        // before the two-mint entity button carries the old two-member
        // shape on demo.morph.new.entity — the seed-once posture would
        // strand it, so the probe counts it stale and the definitions
        // re-land once (the shape datom retargets; a second load skips).
        let mut stale = crate::glossary::load_machine_with(&[&glossary]);
        assert!(
            load_demo_text(&mut stale, &demo, false).expect("seed"),
            "the stale machine seeds first"
        );
        let cmd = id(&stale, "demo.morph.new.entity").expect("the command");
        let shape_attr = id(&stale, "db.shape").expect("db.shape");
        let old_shape = stale
            .checkout
            .attr_values(cmd, shape_attr)
            .into_iter()
            .next()
            .expect("the shape datom");
        stale
            .transact(
                vec![(crate::db::Op::Retract, cmd, shape_attr, old_shape)],
                Value::string("age: the pre-0112 two-member shape".into()),
            )
            .expect("aged");
        stale
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    cmd,
                    shape_attr,
                    Value::box_(
                        crate::idents::LIST,
                        vec![
                            Value::box_(id(&stale, "ui.screen").expect("ui.screen"), Vec::new()),
                            Value::box_(id(&stale, "ui.morph").expect("ui.morph"), Vec::new()),
                        ],
                    ),
                )],
                Value::string("the pre-0112 two-member shape".into()),
            )
            .expect("the old shape lands");
        assert!(
            load_demo_text(&mut stale, &demo, false).expect("stale re-lands"),
            "a stale definition shape re-lands once"
        );
        assert!(
            !load_demo_text(&mut stale, &demo, false).expect("skip"),
            "the re-landed shape skips on the next boot"
        );

        // The fork posture: a log whose demo idents point elsewhere — the
        // load refuses, the boot continues without re-seeding.
        let mut forked = crate::glossary::load_machine_with(&[&glossary]);
        let foreign = crate::ids::now_v7();
        forked
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    foreign,
                    crate::idents::DB_IDENT,
                    Value::string("demo.card".into()),
                )],
                Value::string("age: a foreign entry ident".into()),
            )
            .expect("aged");
        assert!(
            !load_demo_text(&mut forked, &demo, false).expect("fork skips"),
            "a forked log skips the seed"
        );
    }

    #[test]
    fn stale_vocabulary_re_lands_and_boot_repair_defaults_the_origin() {
        // The user's scenario: a log recorded before ui.screen.origin existed.
        // Correctness-mode boot replays it; the freshness probe (naming the
        // newest vocabulary) fails; the bundled source re-lands; boot repair
        // defaults the stored screen's missing attr; the driver renders.
        let mut machine = crate::glossary::template_machine();

        // Age the log: retract the ui.screen.origin entry's ident record and
        // the screen's origin datom — exactly what a pre-ADR-0055 log lacks.
        let ids = Ids::resolve(&machine).expect("ids");
        let screen = id(&machine, "ui.screen.root").expect("screen");
        let origin_entity = id(&machine, "ui.screen.origin").expect("entry");
        let old = machine
            .checkout
            .attr_values(screen, ids.screen_origin)
            .into_iter()
            .next()
            .expect("origin");
        machine
            .transact(
                vec![
                    (
                        crate::db::Op::Retract,
                        origin_entity,
                        crate::idents::DB_IDENT,
                        Value::string("ui.screen.origin".into()),
                    ),
                    (crate::db::Op::Retract, screen, ids.screen_origin, old),
                ],
                Value::string("age the log".into()),
            )
            .expect("aged");
        assert!(
            id(&machine, "ui.screen.origin").is_err(),
            "the ident is gone"
        );

        // The freshness probe now fails: the fetched source re-lands.
        let source = std::fs::read_to_string(crate::validator::GLOSSARY_PATH).unwrap();
        let loaded = load_glossary_text(&mut machine, &source, false).expect("load");
        assert!(loaded, "a stale vocabulary re-lands");
        assert!(
            id(&machine, "ui.screen.origin").is_ok(),
            "the ident is back"
        );

        // Boot repair: the stored screen gains the new required attr.
        repair_screen(&mut machine).expect("repair");
        let ids = Ids::resolve(&machine).expect("ids");
        let screen = id(&machine, "ui.screen.root").expect("screen");
        let origin = machine
            .checkout
            .attr_values(screen, ids.screen_origin)
            .into_iter()
            .next()
            .expect("origin");
        assert_eq!(origin, geometry(ids.point, 0.0, 0.0));

        // And the driver renders.
        let mut d = Driver::new(machine);
        d.render().expect("the repaired session renders");
    }

    #[test]
    fn pans_clamped_to_the_derived_extent() {
        // The text board's extent: the doc → (256, 344), the editor →
        // (256, 376), the card → (368, 400), the home link → (368, 456),
        // the gallery link → (264, 464); viewport 480×354 (ADR-0148's
        // re-flow shrank the grown chrome and the viewport re-derived from
        // the ten-pixel margin; the clamp arithmetic shrinks with it). Page
        // semantics: origin clamps to [0, extent − size] per axis (ADR-0055).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_text(&mut d, &seed);

        pan_screen(&mut d.machine, 1000.0, 1000.0).expect("pan commits");
        assert_eq!(origin_of(&d), (0.0, 110.0), "clamped to the extent");
        pan_screen(&mut d.machine, -50.0, -1.0).expect("pan commits");
        assert_eq!(origin_of(&d), (0.0, 0.0), "clamped to the floor");

        // Unchanged geometry: nothing to record — the next render is quiet.
        pan_screen(&mut d.machine, 0.0, 0.0).expect("pan commits");
        d.render().expect("render");
        let deltas = d.render().expect("render");
        assert!(deltas.is_empty(), "a no-op pan commits nothing");

        // Deleting content while scrolled does not auto-clamp (the page
        // metaphor): a stranded origin renders as-is. The card dies whole --
        // every datom retracted (the demo.morph.close kills discipline), so
        // the morph member stops being one rather than stranding a
        // requiredness-violating partial (ADR-0020).
        pan_screen(&mut d.machine, 0.0, 56.0).expect("pan commits");
        d.render().expect("render");
        let kills: Vec<_> = d
            .machine
            .checkout
            .datoms(Some(seed.card), None, None)
            .map(|datom| {
                (
                    crate::db::Op::Retract,
                    datom.entity,
                    datom.attribute,
                    datom.value,
                )
            })
            .collect();
        d.machine
            .transact(kills, Value::string("test: delete the card".into()))
            .expect("the card dies");
        d.render().expect("render");
        assert_eq!(
            origin_of(&d),
            (0.0, 56.0),
            "the stranded origin survives the content shrink"
        );
    }

    #[test]
    fn clicking_the_board_link_navigates() {
        // The navigation-as-content loop (ADR-0055): click → handler →
        // commands → ui.screen.board re-pointed, ui.screen.origin reset, next
        // render presents the linked board — and the board's own home link
        // returns.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.home_links[0]];

        let delivered = d
            .deliver(&Event {
                section: frame,
                kind: EventKind::Click {
                    at: render::Point::new(10.0, 10.0),
                    tag: None,
                },
            })
            .expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(1)), "{delivered:?}");
        d.render().expect("render");

        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen ident");
        let board = d
            .machine
            .checkout
            .attr_values(screen, ids.screen_board)
            .into_iter()
            .next()
            .expect("the screen presents a board");
        assert_eq!(
            ref_of(&board),
            seed.text_board,
            "the click presented the text board"
        );
        assert_eq!(origin_of(&d), (0.0, 0.0), "navigation resets the pan");

        // Pan the text board so the reset is observable on the way back,
        // then the inspector's back button returns home — the way back is
        // chrome now, the derived history (ADR-0068), not a board link.
        pan_screen(&mut d.machine, 30.0, 40.0).expect("pan commits");
        d.render().expect("render");
        assert_eq!(origin_of(&d), (0.0, 40.0), "the x clamp is the floor");
        click_chrome_back(&mut d, &seed);
        let board = d
            .machine
            .checkout
            .attr_values(screen, ids.screen_board)
            .into_iter()
            .next()
            .expect("the screen presents a board");
        assert_eq!(ref_of(&board), seed.board, "back returned home");
        assert_eq!(origin_of(&d), (0.0, 0.0), "the return reset the pan");

        // And the presented plane now enumerates the home board's morphs
        // (uuid order: the doc column, the nineteen buttons).
        let mut home_morphs = vec![seed.home_doc];
        home_morphs.extend_from_slice(&seed.home_links);
        home_morphs.sort_unstable();
        assert_eq!(d.board_morphs, home_morphs);
    }

    /// The screen's current origin, as floats — the tests' pan assertions.
    fn origin_of(d: &Driver) -> (f64, f64) {
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen ident");
        d.machine
            .checkout
            .attr_values(screen, ids.screen_origin)
            .into_iter()
            .next()
            .and_then(|v| stored_pair(&ids, &v))
            .expect("the screen carries an origin")
    }

    #[test]
    fn focus_sends_translate_to_set_focus_on_the_frame() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_text(&mut d, &seed);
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
        // A morph whose view entity has no ui.view.render clause: the frame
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
                        id(&d.machine, "ui.morph.view").expect("ident"),
                        Value::box_(board, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "ui.morph.position").expect("ident"),
                        geometry(id(&d.machine, "point").expect("ident"), 150.0, 24.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "ui.morph.size").expect("ident"),
                        geometry(id(&d.machine, "size").expect("ident"), 40.0, 40.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "ui.morph.parent").expect("ident"),
                        Value::box_(board, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "ui.morph.value").expect("ident"),
                        Value::string("broken".into()),
                    ),
                ],
                Value::string("broken morph".into()),
            )
            .expect("the broken morph commits");
        let msgs = d.render().expect("the plane still renders");
        assert_eq!(
            d.board_morphs.len(),
            expect::child_morph_count(&d.machine, board),
            "every morph parented to the board is presented"
        );
        let frames: Vec<_> = d.frame_of.values().copied().collect();
        let healthy =
            d.board_morphs.iter().filter(|e| **e != broken).count() + d.screen_morphs.len();
        assert_eq!(
            frames.len(),
            healthy,
            "every healthy morph has a frame — the broken one none"
        );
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

    #[test]
    fn chrome_renders_and_survives_navigation_and_pan() {
        // The inspector is the screen's own morph: it renders at screen
        // coordinates, keeps its frame across pan and board switches, and
        // the scene paints clean throughout (ADR-0054/0055).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.inspector];

        navigate_to_text(&mut d, &seed);
        pan_screen(&mut d.machine, 20.0, 30.0).expect("pan commits");
        d.render().expect("render");
        click_chrome_back(&mut d, &seed);
        navigate_to_graphics(&mut d, &seed);
        click_chrome_home(&mut d, &seed);

        assert_eq!(d.screen_morphs, vec![seed.inspector], "the chrome");
        assert_eq!(
            d.frame_of[&seed.inspector], frame,
            "the chrome keeps its frame"
        );

        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let root = d.root_id().expect("root");
        let canvas = comp.section(root).expect("root section").size;
        comp.paint(canvas, 2);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");
    }

    #[test]
    fn chrome_carries_the_driver_shadow() {
        // ADR-0057: each screen-parented morph's frame has a machinery
        // sibling shadow — interleaved immediately before it in the root's
        // children, offset 3px down-right, sized ui.morph.size, capturing
        // nothing — and board morphs have none. The home board's extent
        // (the launch hub's button column) covers the inspector and its
        // shadow's bottom margin, so no widening is needed.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");

        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let root = d.root_id().expect("root");
        let plane = d.board_plane_id().expect("plane");
        let kids = comp.section(root).expect("root").children.clone();
        assert_eq!(kids.len(), 3, "plane, the inspector's shadow, its frame");
        assert_eq!(kids[0], plane, "the plane paints first");
        let shadow = kids[1];
        let frame = kids[2];
        assert_eq!(
            frame, d.frame_of[&seed.inspector],
            "the frame follows its shadow"
        );
        let shadow_sec = comp.section(shadow).expect("shadow section");
        // the shadow's geometry derives from the chrome's stored morph
        // attrs — position + (3, 3), sized ui.morph.size — never transcribed
        let (px, py) = expect::morph_geometry(&d.machine, seed.inspector, "ui.morph.position");
        let (mw, mh) = expect::morph_geometry(&d.machine, seed.inspector, "ui.morph.size");
        assert_eq!(
            shadow_sec.position,
            render::Point::new(px + 3.0, py + 3.0),
            "ui.morph.position + (3, 3)"
        );
        assert_eq!(shadow_sec.size, render::Size::new(mw, mh), "ui.morph.size");
        assert!(shadow_sec.capture.is_empty(), "the shadow captures nothing");
        assert!(shadow_sec.children.is_empty(), "no child sections");
        assert!(!d.owners.contains_key(&shadow), "the shadow is machinery's");
        assert!(
            !d.frame_of.values().any(|f| *f == shadow),
            "the shadow is no one's frame"
        );
        assert_eq!(
            d.owners[&frame], seed.inspector,
            "the frame owns to the chrome"
        );

        // Board frames keep plain plane children — no interleaved shadows.
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        assert_eq!(
            plane_kids.len(),
            expect::child_morph_count(&d.machine, seed.board),
            "one frame per board-parented morph"
        );
        for kid in &plane_kids {
            assert!(
                d.owners.contains_key(kid),
                "every plane child is a morph frame"
            );
        }

        // Routing (the compositor's half): the exposed bottom margin is
        // click-through — the press falls through the shadow to the plane —
        // while the frame itself routes to the chrome. The palette grew
        // taller for the mode-specific half (ADR-0070), so the frame probe
        // rides the RIGHT shadow strip; the fall-through probe rides the
        // bottom strip over clear board — between the doc column and the
        // button column, clear of every morph's frame.
        let (fx, fy, fw, fh) = {
            let f = comp.section(frame).expect("frame");
            (f.position.x, f.position.y, f.size.w, f.size.h)
        };
        let hit = comp.pointer_down(render::Point::new(fx + 24.0, fy + fh + 1.0));
        assert_eq!(hit, Some(plane), "the margin falls through to the plane");
        comp.pointer_up(render::Point::new(fx + 24.0, fy + fh + 1.0));
        let hit = comp.pointer_down(render::Point::new(fx + fw - 8.0, fy + 52.0));
        assert_eq!(hit, Some(frame), "the frame routes to the chrome");
        comp.pointer_up(render::Point::new(fx + fw - 8.0, fy + 52.0));

        // The scene paints clean.
        let canvas = comp.section(root).expect("root").size;
        comp.paint(canvas, 2);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");
    }

    #[test]
    fn chrome_suppression_presents_nothing() {
        // The board-golden posture (ADR-0065): with chrome suppressed the
        // enumeration stands but nothing presents the screen's own morphs —
        // no shadow/frame pairs over the page, no frame for the inspector,
        // the root's only child the board plane.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.set_chrome(false);
        d.render().expect("render");
        assert!(d.screen_morphs.is_empty(), "nothing presents the chrome");
        assert!(
            !d.frame_of.contains_key(&seed.inspector),
            "the inspector has no frame"
        );
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let root = d.root_id().expect("root");
        assert_eq!(
            comp.section(root).expect("root").children.len(),
            1,
            "the plane alone over the page"
        );
        let canvas = comp.section(root).expect("root").size;
        comp.paint(canvas, 2);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");
    }

    #[test]
    fn chrome_failure_drops_shadow_and_frame_together() {
        // ADR-0057 with ADR-0054 decision 7: a screen-parented morph whose
        // view cannot render drops the frame, and the shadow of nothing
        // renders nothing — no pair, no orphan section, plane and chrome
        // survive.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen ident");
        let broken = uuid::Uuid::now_v7();
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        broken,
                        crate::idents::DB_IDENT,
                        Value::string("demo.broken.chrome".into()),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "ui.morph.position").expect("ident"),
                        geometry(id(&d.machine, "point").expect("ident"), 20.0, 200.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "ui.morph.size").expect("ident"),
                        geometry(id(&d.machine, "size").expect("ident"), 40.0, 40.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "ui.morph.parent").expect("ident"),
                        Value::box_(screen, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        broken,
                        id(&d.machine, "ui.morph.value").expect("ident"),
                        Value::string("broken chrome".into()),
                    ),
                ],
                Value::string("broken chrome".into()),
            )
            .expect("the broken chrome commits");
        d.render().expect("the chrome still renders");
        assert_eq!(
            d.screen_morphs.len(),
            expect::child_morph_count(&d.machine, screen),
            "every morph parented to the screen is enumerated"
        );
        let frames: Vec<_> = d.frame_of.values().copied().collect();
        let healthy =
            d.board_morphs.len() + d.screen_morphs.iter().filter(|e| **e != broken).count();
        assert_eq!(
            frames.len(),
            healthy,
            "every healthy morph has a frame — nothing for the broken chrome"
        );
        assert!(
            !d.frame_of.contains_key(&broken),
            "the broken morph has no frame"
        );
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let root = d.root_id().expect("root");
        assert_eq!(
            comp.section(root).expect("root").children.len(),
            3,
            "plane, the inspector's shadow, its frame — no pair for the broken morph"
        );
        let canvas = comp.section(root).expect("root").size;
        comp.paint(canvas, 2);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");
        let emitted = d.machine.drain_emitted();
        assert!(
            emitted.iter().any(|l| l.contains("render failed")),
            "the failure reports through the log channel: {emitted:?}"
        );
    }

    #[test]
    fn shapes_select_through_the_command_flow() {
        // The press-fix and the selection loop end to end: a press over a
        // shape routes to the shape — not the plane's pan capture — the
        // release-inside click commits to the grabber, the handler writes
        // ui.screen.selected, and the chrome's pick line follows.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);
        let plane = d.board_plane_id().expect("plane");

        // The routing surface: the same compositor the browser compiles.
        let mut comp = Compositor::new();
        comp.apply_log(d.log());

        // A press on empty board (inside the extent, clear of content):
        // the plane wins — the pan gesture's anchor.
        let hit = comp.pointer_down(render::Point::new(5.0, 5.0));
        assert_eq!(hit, Some(plane), "empty board: the plane wins the press");
        assert_eq!(comp.take_events().len(), 1, "the press delivered");

        // A press over alpha: the shape wins — a click-only capture would
        // have lost the press to the plane and never seen the click.
        let hit = comp.pointer_down(render::Point::new(280.0, 44.0));
        let section = hit.expect("the shape captures the press");
        assert_eq!(
            d.owners[&section], seed.shape_a,
            "the press routed to the shape"
        );
        comp.pointer_up(render::Point::new(280.0, 44.0));
        let evs = comp.take_events();
        let click = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the release inside the grab commits the click");
        d.deliver(click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");

        // The selection is database state on the screen, and the chrome's
        // pick line agrees.
        let sel_attr = id(&d.machine, "ui.screen.selected").expect("ident");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let sel = d
            .machine
            .checkout
            .attr_values(screen, sel_attr)
            .into_iter()
            .next()
            .expect("the shape selected itself");
        assert_eq!(ref_of(&sel), seed.shape_a);
        assert_eq!(selected_of(&mut d), Some(seed.shape_a), "picked: alpha");

        // Clicking the other shape re-selects.
        comp.pointer_down(render::Point::new(280.0, 100.0));
        comp.pointer_up(render::Point::new(280.0, 100.0));
        let evs = comp.take_events();
        let click = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("click");
        d.deliver(click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(selected_of(&mut d), Some(seed.shape_b), "picked: beta");
    }

    #[test]
    fn inspector_home_button_navigates() {
        // The chrome's home button is viewport-fixed navigation: pan the
        // board, then a press on the button routes through the real
        // compositor hit-test (chrome paints above the plane), and the
        // release-inside click commits the navigation home.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_text(&mut d, &seed);
        pan_screen(&mut d.machine, 20.0, 30.0).expect("pan commits");
        d.render().expect("render");
        assert_eq!(origin_of(&d), (0.0, 30.0));

        let mut comp = Compositor::new();
        comp.apply_log(d.log());

        // The button: the inspector frame at (336, 8); the press lands at
        // screen point (406, 85) — frame-local (70, 77), the home button's
        // band (x 50–90, the nav row y 68–86, home between back and
        // forward — the toolbar order, ADR-0148). The press rides the
        // frame's subtree union (the buttons capture only the click), the
        // release-inside click routes to the chrome, and the dispatch
        // unifies the retargeted click's tag.
        let hit = comp.pointer_down(render::Point::new(406.0, 85.0));
        let section = hit.expect("the button captures the press");
        assert_eq!(
            d.owners[&section], seed.inspector,
            "the press routed to the chrome"
        );
        comp.pointer_up(render::Point::new(406.0, 85.0));
        let evs = comp.take_events();
        let click = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the click commits");
        d.deliver(click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");

        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let board = d
            .machine
            .checkout
            .attr_values(screen, ids.screen_board)
            .into_iter()
            .next()
            .expect("presenting");
        assert_eq!(ref_of(&board), seed.board, "home again");
        assert_eq!(origin_of(&d), (0.0, 0.0), "the pan reset");
        assert_eq!(selected_of(&mut d), None, "no selection was made");
    }

    #[test]
    fn inspector_back_forward_navigate() {
        // The derived history through the real compositor: back and forward
        // route like the home button (the frame union carries the press;
        // the dispatch region-tests the frame-local point), a disabled
        // button's click no-ops, and a fresh navigation kills the forward
        // stack (ADR-0068).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let presented = |d: &Driver| -> uuid::Uuid {
            let b = d
                .machine
                .checkout
                .attr_values(screen, ids.screen_board)
                .into_iter()
                .next()
                .expect("presenting");
            ref_of(&b)
        };

        // Back at boot: nothing behind — the button renders captureless, so
        // the retarget finds no click-capturing section at the point and the
        // click lands untagged on the grabber. The handler's catch-all
        // absorbs it: one no-op solution, zero state change (the disabled
        // tag's guard read is pinned in-language, demo.mnt's dispatch test).
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(366.0, 85.0));
        comp.pointer_up(render::Point::new(366.0, 85.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the click commits (the frame union carries it)");
        assert!(
            matches!(&click.kind, EventKind::Click { tag: None, .. }),
            "the disabled region's click is untagged: {click:?}"
        );
        let delivered = d.deliver(&click).expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(1)), "{delivered:?}");
        d.render().expect("render");
        assert_eq!(presented(&d), seed.board, "nothing behind: home");

        // home → text, then back resets the pan on the way home.
        navigate_to_text(&mut d, &seed);
        assert_eq!(presented(&d), seed.text_board);
        pan_screen(&mut d.machine, 20.0, 30.0).expect("pan commits");
        d.render().expect("render");
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(366.0, 85.0));
        comp.pointer_up(render::Point::new(366.0, 85.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("back commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(presented(&d), seed.board, "back went home");
        assert_eq!(origin_of(&d), (0.0, 0.0), "the move reset the pan");

        // Forward spends the pending future: text again, then nothing.
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(444.0, 85.0));
        comp.pointer_up(render::Point::new(444.0, 85.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("forward commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(presented(&d), seed.text_board, "forward redid it");
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(444.0, 85.0));
        comp.pointer_up(render::Point::new(444.0, 85.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the spent forward still commits (the frame union)");
        // the spent forward renders captureless: the click lands untagged on
        // the grabber and the catch-all absorbs it — one no-op solution
        let delivered = d.deliver(&click).expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(1)), "{delivered:?}");
        d.render().expect("render");
        assert_eq!(presented(&d), seed.text_board, "the future is spent");

        // A fresh navigation from home truncates: graphics kills text's
        // future — forward finds nothing (and the graphics link is only
        // presented on home, the page-and-viewport rule).
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(366.0, 85.0));
        comp.pointer_up(render::Point::new(366.0, 85.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("back commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(presented(&d), seed.board, "back to the boot base");
        navigate_to_graphics(&mut d, &seed);
        assert_eq!(presented(&d), seed.graphics_board);
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(444.0, 85.0));
        comp.pointer_up(render::Point::new(444.0, 85.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the spent forward still commits (the frame union)");
        let delivered = d.deliver(&click).expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(1)), "{delivered:?}");
        d.render().expect("render");
        assert_eq!(presented(&d), seed.graphics_board, "the future is spent");
    }

    #[test]
    fn inspector_grip_drags_the_chrome() {
        // The placeholder drag surface, end to end through the real
        // compositor (ADR-0061's pure-local shape): the grip band wins the
        // press from the frame's subtree union and carries the moved opt-in,
        // mid-gesture moves stream NOTHING (the browser paints the ghost;
        // the machine sees no events), the release commits one moved — the
        // drag frame's new position, one handler write — and no click (a
        // title-bar press-release is not navigation).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");

        let mut comp = Compositor::new();
        comp.apply_log(d.log());

        // The frame at (336, 8), the grip band its top 18px: the press at
        // screen (376, 17) routes to the band, which opted in; the frame
        // did not (the union never carries the gesture commits).
        let frame = d.frame_of[&seed.inspector];
        let hit = comp.pointer_down(render::Point::new(376.0, 17.0));
        let band = hit.expect("the grip captures the press");
        assert_ne!(band, frame, "the band, not the frame");
        assert_eq!(
            d.owners[&band], seed.inspector,
            "the press routed to the chrome"
        );
        assert!(comp.captures(band, "ui.event.moved"), "the band opted in");
        assert!(
            !comp.captures(band, "ui.event.pointer.move"),
            "no mid-gesture streaming: the band asks for no moves"
        );
        assert!(
            !comp.captures(frame, "ui.event.moved"),
            "the union never carries the gesture opt-in"
        );
        let evs = comp.take_events();
        assert_eq!(evs.len(), 1, "the press delivered");
        d.deliver(&evs[0])
            .expect("delivery runs")
            .delivered_or_panic();

        // Moves mid-gesture deliver nothing — the client paints the ghost
        // (set_gesture_pan; the pan's mechanism, now on the frame), the
        // machine is silent until the release.
        comp.pointer_move(render::Point::new(400.0, 29.0));
        comp.set_gesture_pan(frame, render::Point::new(24.0, 12.0));
        assert_eq!(comp.take_events().len(), 0, "a move drag streams no events");

        // The release commits the moved event: (336, 8) + the (24, 12)
        // delta — the drag frame's new position in its parent's coordinates
        // — addressed to the grabber, no click beside it.
        comp.pointer_up(render::Point::new(400.0, 29.0));
        let evs = comp.take_events();
        assert!(
            evs.iter()
                .any(|e| matches!(e.kind, EventKind::PointerUp(_))),
            "the release delivered to the grabber"
        );
        let moved = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the release commits the move");
        assert_eq!(
            moved.kind,
            EventKind::Moved(render::Point::new(360.0, 20.0)),
            "frame position + delta"
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e.kind, EventKind::Click { .. })),
            "no click on a band release"
        );
        d.deliver(moved)
            .expect("delivery runs")
            .delivered_or_panic();

        // The commit is database state, and the frame follows on the next
        // emission — same section id, new geometry.
        let pos_attr = id(&d.machine, "ui.morph.position").expect("ident");
        let pos = d
            .machine
            .checkout
            .attr_values(seed.inspector, pos_attr)
            .into_iter()
            .next()
            .expect("the position moved");
        let ids = Ids::resolve(&d.machine).expect("ids");
        assert_eq!(
            stored_pair(&ids, &pos),
            Some((360.0, 20.0)),
            "the commit wrote ui.morph.position"
        );
        d.render().expect("render");
        comp.apply_log(d.log());
        let frame_sec = comp.section(frame).expect("frame section");
        assert_eq!(
            frame_sec.position,
            render::Point::new(360.0, 20.0),
            "the frame follows the morph"
        );

        // A press-release on the band (no movement) commits nothing: a
        // title-bar click, not a move and not a navigation. Only the
        // release arrives — no click, no moved.
        let hit = comp.pointer_down(render::Point::new(370.0, 25.0));
        assert!(hit.is_some(), "the moved band again");
        comp.pointer_up(render::Point::new(370.0, 25.0));
        let evs = comp.take_events();
        assert_eq!(
            evs.len(),
            2,
            "a zero-delta release: the press and the release, nothing else"
        );
        assert!(
            matches!(evs[0].kind, EventKind::PointerDown(_))
                && matches!(evs[1].kind, EventKind::PointerUp(_)),
            "no commit for a zero-delta release: {evs:?}"
        );

        // The drag outline rides with the ghost while the pointer moves;
        // the scene still paints clean with it floating above.
        comp.set_gesture_outline(frame, render::Point::new(10.0, 5.0));

        // The scene paints clean throughout.
        let canvas = comp.section(d.root_id().expect("root")).expect("root").size;
        comp.paint(canvas, 2);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");
    }

    #[test]
    fn the_moved_commit_snaps_to_whole_numbers() {
        // Drag positioning quantizes to the pixel grid (ADR-0061's commit
        // payload, amended): the release rounds `frame.position + delta` to
        // the nearest whole number — fractional pointer coordinates land
        // whole — and the floats stay floats (`360.0`, not `360`).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");

        let mut comp = Compositor::new();
        comp.apply_log(d.log());

        // The inspector frame at (336, 8), the grip band its top 18px: a
        // fractional press-and-release — the raw sum would be (360.4, 20.6).
        let hit = comp.pointer_down(render::Point::new(376.0, 17.0));
        assert!(hit.is_some(), "the grip captures the press");
        comp.take_events();
        comp.pointer_up(render::Point::new(400.4, 29.6));
        let evs = comp.take_events();
        let moved = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the release commits the move");
        assert_eq!(
            moved.kind,
            EventKind::Moved(render::Point::new(360.0, 21.0)),
            "the snapped payload: whole numbers, still floats"
        );
        d.deliver(moved)
            .expect("delivery runs")
            .delivered_or_panic();

        // The stored position is the same whole-valued pair.
        let pos_attr = id(&d.machine, "ui.morph.position").expect("ident");
        let pos = d
            .machine
            .checkout
            .attr_values(seed.inspector, pos_attr)
            .into_iter()
            .next()
            .expect("the position moved");
        let ids = Ids::resolve(&d.machine).expect("ids");
        assert_eq!(
            stored_pair(&ids, &pos),
            Some((360.0, 21.0)),
            "ui.morph.position holds whole-valued floats"
        );
    }

    #[test]
    /// ADR-0078's character editor end to end: a caret press grabs, the
    /// drag commits the attribute through the typed command (one set.width
    /// per delivered move, snapped to whole font pixels, no-op-suppressed),
    /// the release clears the grab, and a canvas press paints through the
    /// ADR-0075 command pair. The authoritative render carries the glyph at
    /// the stored zoom.
    #[test]
    fn the_character_editor_drives_the_typed_commands() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        present_board(
            &mut d,
            &ids,
            screen,
            seed.font_board,
            "the font gallery presented",
        )
        .expect("navigate");
        d.render().expect("render");

        // the editor's glyph: the headline instance's A (codepoint 65),
        // resolved through the compound lookup
        let inst = id(&d.machine, "font.headline.regular").expect("ident");
        let glyph = run(
            &mut d.machine,
            "font.glyph(g, font.headline.regular(), 65) test.ok(db.datom(g, ui.font.character.codepoint(), 65))",
        );
        assert_eq!(glyph.len(), 1, "the compound lookup binds the glyph");
        let glyph_box = glyph[0]
            .as_ref()
            .ok()
            .and_then(|s| s.bindings.iter().find(|(n, _)| n == "g"))
            .map(|(_, v)| v.clone())
            .expect("the glyph binds");
        let glyph_entity = ref_of(&glyph_box);
        let width_attr = id(&d.machine, "ui.font.character.width").expect("ident");
        let width_of = |m: &crate::interp::machine::Machine| -> i64 {
            let v = m
                .checkout
                .attr_values(glyph_entity, width_attr)
                .into_iter()
                .next()
                .expect("the glyph carries width");
            match &*v.0 {
                crate::value::ValueData::Int(i) => *i,
                other => panic!("width must be an int, got {other:?}"),
            }
        };
        let wd = width_of(&d.machine);

        // deliveries carry the point in the capturing canvas section's own
        // frame -- the browser's routed events are section-local, the
        // bitmap-editor test's convention
        let editor_frame = d.frame_of[&seed.font_editor];
        let point = |ev: EventKind| Event {
            section: editor_frame,
            kind: ev,
        };
        let frame_at = |cx: f64, cy: f64| render::Point::new(cx, cy);

        // press two device pixels right of the advance caret: the grab
        d.deliver(&point(EventKind::PointerDown(frame_at(
            wd as f64 * 8.0 + 2.0,
            30.0,
        ))))
        .expect("delivery runs")
        .delivered_or_panic();
        let drag_attr = id(&d.machine, "demo.character.editor.drag").expect("ident");
        let width_caret = id(&d.machine, "demo.character.editor.caret.width").expect("ident");
        let grabbed = d
            .machine
            .checkout
            .attr_values(seed.font_editor, drag_attr)
            .into_iter()
            .next()
            .expect("the press grabs");
        assert_eq!(ref_of(&grabbed), width_caret, "the width caret grabs");

        // the drag one cell right: the width commits wd + 1 through
        // ui.font.character.set.width
        d.deliver(&point(EventKind::PointerMove(frame_at(
            wd as f64 * 8.0 + 10.0,
            30.0,
        ))))
        .expect("delivery runs")
        .delivered_or_panic();
        assert_eq!(
            width_of(&d.machine),
            wd + 1,
            "the drag commits the advance through the typed command"
        );

        // the release clears the grab
        d.deliver(&point(EventKind::PointerUp(render::Point::new(0.0, 0.0))))
            .expect("delivery runs")
            .delivered_or_panic();
        assert!(
            d.machine
                .checkout
                .attr_values(seed.font_editor, drag_attr)
                .is_empty(),
            "the release clears the grab"
        );

        // a canvas press paints through the ADR-0075 command pair: the
        // glyph's own (2, 4) cell inks (the point maps through the glyph's
        // placement -- the left bearing and the baseline offset)
        let offset_attr = id(&d.machine, "ui.font.character.offset").expect("ident");
        let (ox, oy) = {
            let v = d
                .machine
                .checkout
                .attr_values(glyph_entity, offset_attr)
                .into_iter()
                .next()
                .expect("the glyph carries offset");
            let (head, items) = crate::value::Value::resolve_box(&v).expect("a pair");
            let _ = head;
            let x = match &*items[0].0 {
                crate::value::ValueData::Int(i) => *i,
                other => panic!("bearing must be an int, got {other:?}"),
            };
            let y = match &*items[1].0 {
                crate::value::ValueData::Int(i) => *i,
                other => panic!("baseline offset must be an int, got {other:?}"),
            };
            (x, y)
        };
        let ascent = {
            let v = d
                .machine
                .checkout
                .attr_values(
                    inst,
                    id(&d.machine, "ui.font.instance.ascent").expect("ident"),
                )
                .into_iter()
                .next()
                .expect("the instance carries ascent");
            match &*v.0 {
                crate::value::ValueData::Int(i) => *i,
                other => panic!("ascent must be an int, got {other:?}"),
            }
        };
        let data_attr = id(&d.machine, "bitmap.data").expect("ident");
        let bit = |m: &crate::interp::machine::Machine, x: usize, y: usize| -> i64 {
            let data = m
                .checkout
                .attr_values(glyph_entity, data_attr)
                .into_iter()
                .next()
                .expect("the glyph carries data");
            let bytes = match &*data.0 {
                crate::value::ValueData::Bytes(b) => b.clone(),
                other => panic!("bitmap data must be bytes, got {other:?}"),
            };
            let stride = usize::div_ceil(6, 8);
            ((bytes[y * stride + x / 8] >> (7 - x % 8)) & 1) as i64
        };
        let _ = (ox, oy);
        d.deliver(&point(EventKind::PointerDown(frame_at(
            ox as f64 * 8.0 + 16.0,
            (ascent - oy) as f64 * 8.0 + 32.0,
        ))))
        .expect("delivery runs")
        .delivered_or_panic();
        assert_eq!(bit(&d.machine, 2, 4), 1, "the canvas press inks (2, 4)");

        // the authoritative render carries the glyph at the stored zoom:
        // the canvas emits one ui.image op with scale 8 (the grid, the
        // baseline, and the carets beside it)
        let image_op = d.log().iter().find_map(|m| match m {
            Message::Draw { ops, .. } => ops.iter().find_map(|op| match op {
                crate::render::scene::DrawOp::Image { image, scale, .. } if *scale == 8 => {
                    Some(*image)
                }
                _ => None,
            }),
            _ => None,
        });
        assert!(
            image_op.is_some(),
            "the editor renders the glyph at the stored 8× zoom"
        );
    }

    fn the_bitmap_editor_paints_end_to_end() {
        // ADR-0075's editor end to end: a canvas press paints through the
        // log (one demo.bitmap.paint command per delivered press or move,
        // the Bresenham segment folded through bitmap.put), a fast diagonal
        // drag connects across the coalesced move, the release lifts the
        // stroke cursor, and the eraser paints 0.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);
        d.render().expect("render");
        let data_attr = id(&d.machine, "bitmap.data").expect("ident");
        let bit = |m: &crate::interp::machine::Machine, x: usize, y: usize| -> i64 {
            let data = m
                .checkout
                .attr_values(seed.icon, data_attr)
                .into_iter()
                .next()
                .expect("the specimen carries data");
            let bytes = match &*data.0 {
                crate::value::ValueData::Bytes(b) => b.clone(),
                other => panic!("bitmap data must be bytes, got {other:?}"),
            };
            ((bytes[y * 4 + x / 8] >> (7 - x % 8)) & 1) as i64
        };
        // the untouched specimen: the canvas pixel (2, 2) is paper
        assert_eq!(bit(&d.machine, 2, 2), 0);

        // Deliveries address the morph's frame with frame-local points: the
        // 8× zoom maps frame point (px·8, py·8) to pixel (px, py), the
        // handler flooring — a point inside the pixel paints it.
        let editor_frame = d.frame_of[&seed.bitmap_editor];
        let point = |ev: EventKind| Event {
            section: editor_frame,
            kind: ev,
        };

        // press at frame (20.5, 12.5): pixel (2, 1), one paint command
        d.deliver(&point(EventKind::PointerDown(render::Point::new(
            20.5, 12.5,
        ))))
        .expect("delivery runs")
        .delivered_or_panic();
        assert_eq!(bit(&d.machine, 2, 1), 1, "the press paints (2, 1)");

        // a fast diagonal drag to frame (100.5, 60.5): pixel (12, 7) -- the
        // move arrives coalesced, the handler connects (2, 1) -> (12, 7),
        // so the mid line pixel (7, 4) is inked by the connect
        d.deliver(&point(EventKind::PointerMove(render::Point::new(
            100.5, 60.5,
        ))))
        .expect("delivery runs")
        .delivered_or_panic();
        assert_eq!(bit(&d.machine, 12, 7), 1, "the drag paints (12, 7)");
        assert_eq!(bit(&d.machine, 7, 4), 1, "the connect inks (7, 4)");

        // the release lifts the stroke cursor
        d.deliver(&point(EventKind::PointerUp(render::Point::new(
            100.5, 60.5,
        ))))
        .expect("delivery runs")
        .delivered_or_panic();
        let last_attr = id(&d.machine, "demo.bitmap.editor.last").expect("ident");
        assert!(
            d.machine
                .checkout
                .attr_values(seed.bitmap_editor, last_attr)
                .is_empty(),
            "the release lifts the cursor"
        );

        // the authoritative render carries the bitmap at the stored zoom:
        // the canvas emits one ui.image op with scale 8 (the grid lines and
        // the tool label beside it)
        let image_op = d.log().iter().find_map(|m| match m {
            Message::Draw { ops, .. } => ops.iter().find_map(|op| match op {
                crate::render::scene::DrawOp::Image { image, scale, .. } if *scale == 8 => {
                    Some(*image)
                }
                _ => None,
            }),
            _ => None,
        });
        assert!(
            image_op.is_some(),
            "the editor renders a bitmap at the stored 8× zoom"
        );

        // the tool toggle: the eraser paints 0 through the same flow
        let toggle = Value::box_(
            id(&d.machine, "demo.bitmap.editor.toggle").expect("ident"),
            vec![Value::box_(seed.bitmap_editor, Vec::new())],
        );
        machinery_execute(&mut d.machine, toggle).expect("the toggle commits");
        d.deliver(&point(EventKind::PointerDown(render::Point::new(
            124.0, 124.0,
        ))))
        .expect("delivery runs")
        .delivered_or_panic();
        assert_eq!(bit(&d.machine, 15, 15), 0, "the eraser paints 0");
    }

    fn the_ring_resizes_end_to_end() {
        // ADR-0074 end to end: select mode, a band press on the selected
        // morph's ring, the release committing one resized — the delivery
        // insetting the stroke and executing ui.morph.resize, the stored
        // geometry the snapped frame rect (whole-valued floats, the
        // anchored edges exact).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);
        d.render().expect("render");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        // Select mode: the attr transacted directly (the palette's click
        // path is the policy test's job).
        let select = id(&d.machine, "ui.screen.mode.select").expect("ident");
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    ids.screen_mode,
                    Value::box_(select, Vec::new()),
                )],
                Value::string("test: select mode".into()),
            )
            .expect("the mode set");
        d.render().expect("render");

        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.shape_a];
        let root = d.root_id().expect("root");
        let plane = comp.section(root).expect("root").children[0];
        let kids = comp.section(plane).expect("plane").children.clone();
        let idx = kids
            .iter()
            .position(|c| *c == frame_a)
            .expect("the frame is a plane child");
        let ring = kids[idx + 1];
        let r = comp.section(ring).expect("ring");
        // The plane grew by the stroke (ADR-0074): the outermost ring's
        // low/right bands paint inside the plane's clip instead of cutting
        // off at the morph bounding box.
        let plane_size = comp.section(plane).expect("plane").size;
        assert!(
            plane_size.w >= r.position.x + r.size.w && plane_size.h >= r.position.y + r.size.h,
            "the plane covers the ring: {plane_size:?} vs ring at {:?} {:?}",
            r.position,
            r.size
        );
        // shape_a sits at (240, 24) sized 96×40, so the ring is (236, 20)
        // sized 104×48; the press is a fractional point in the bottom band
        // (the right band runs under the inspector chrome here).
        let press_x = r.position.x + 10.5;
        let press_y = r.position.y + r.size.h - 2.0;
        let hit = comp.pointer_down(render::Point::new(press_x, press_y));
        assert_eq!(hit, Some(ring), "the band press grabs the ring");
        d.deliver(&comp.take_events()[0])
            .expect("delivery runs")
            .delivered_or_panic();

        // The bottom edge drags +12.6 — the commit snaps it to 13: the ring
        // y2 68 + 13 = 81, so the rect is (236, 20, 104, 61).
        comp.pointer_move(render::Point::new(press_x, press_y + 12.6));
        comp.pointer_up(render::Point::new(press_x, press_y + 12.6));
        let resized = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Resized(_)))
            .expect("the release commits the resize");
        assert_eq!(
            resized.kind,
            EventKind::Resized(render::Rect::new(236.0, 20.0, 104.0, 61.0)),
            "the snapped ring rect"
        );
        d.deliver(&resized)
            .expect("delivery runs")
            .delivered_or_panic();

        // The stored geometry: the ring inset by the stroke — the anchored
        // position unchanged, the size the snapped frame rect, whole-valued
        // floats.
        let pos = d
            .machine
            .checkout
            .attr_values(seed.shape_a, ids.morph_position)
            .into_iter()
            .next();
        let pos = pos.expect("the position");
        let size = d
            .machine
            .checkout
            .attr_values(seed.shape_a, ids.morph_size)
            .into_iter()
            .next()
            .expect("the size");
        assert_eq!(
            stored_pair(&ids, &pos),
            Some((240.0, 24.0)),
            "the anchored edge is exact"
        );
        assert_eq!(
            stored_pair(&ids, &size),
            Some((96.0, 53.0)),
            "the frame rect is the ring inset (whole-valued floats)"
        );
        d.render().expect("render");
    }

    #[test]
    fn select_mode_pads_the_plane_and_the_pan_clamp() {
        // ADR-0074: the plane grows by the ring stroke in select mode (the
        // outermost rings paint inside the plane's clip), and the pan clamp
        // grows to match — the last ring band is reachable at max pan, and
        // the client's pre-clamp (which reads the plane's size from the
        // scene) agrees with the machine's commit arithmetic.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);
        d.render().expect("render");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let board = d
            .machine
            .checkout
            .attr_values(screen, ids.screen_board)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("a presented board");
        // A far morph gives the board an extent past the viewport, so the
        // clamp has somewhere to go.
        let far = uuid::Uuid::now_v7();
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        far,
                        ids.morph_parent,
                        Value::box_(board, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        far,
                        ids.morph_position,
                        geometry(ids.point, 1000.0, 1000.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        far,
                        ids.morph_size,
                        geometry(ids.size, 10.0, 10.0),
                    ),
                ],
                Value::string("test: far morph".into()),
            )
            .expect("the far morph seeded");
        d.render().expect("render");
        let (ew, eh) = presented_extent(&d.machine, &ids, board);
        assert_eq!((ew, eh), (1010.0, 1010.0), "the extent is the far morph");
        let (vw, vh) = {
            let size = one_attr(&d.machine, screen, ids.screen_size, "ui.screen.size")
                .expect("screen size");
            stored_pair(&ids, &size).expect("a size")
        };
        let origin = |d: &Driver| -> (f64, f64) {
            let v = d
                .machine
                .checkout
                .attr_values(screen, ids.screen_origin)
                .into_iter()
                .next()
                .expect("origin");
            stored_pair(&ids, &v).expect("a point")
        };

        // Browse: the clamp is the raw extent (page semantics).
        pan_screen(&mut d.machine, 10_000.0, 10_000.0).expect("browse pan");
        assert_eq!(
            origin(&d),
            ((ew - vw).max(0.0), (eh - vh).max(0.0)),
            "browse clamps to the morph bounding box"
        );

        // Select: the ring stroke pads both the plane and the clamp.
        let select = id(&d.machine, "ui.screen.mode.select").expect("ident");
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    ids.screen_mode,
                    Value::box_(select, Vec::new()),
                )],
                Value::string("test: select mode".into()),
            )
            .expect("the mode set");
        d.render().expect("render");
        pan_screen(&mut d.machine, 10_000.0, 10_000.0).expect("select pan");
        assert_eq!(
            origin(&d),
            (
                (ew + render::RESIZE_RING_STROKE - vw).max(0.0),
                (eh + render::RESIZE_RING_STROKE - vh).max(0.0)
            ),
            "select mode pads the clamp by the stroke"
        );
    }

    #[test]
    fn repair_palette_restores_the_marker_on_stored_sessions() {
        // The dev-phase posture (repair_screen's precedent): a stored demo
        // predating the ui.view.palette marker gains it at boot — without it
        // the select-mode machinery would manage the palette and its rows
        // would go dead in select mode. Bounded: the repair is a no-op once
        // the attr is present.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let view = {
            let v = d
                .machine
                .checkout
                .attr_values(seed.inspector, ids.morph_view)
                .into_iter()
                .next()
                .expect("the chrome's view");
            ref_of(&v)
        };
        let marker_attr = id(&d.machine, "ui.view.palette").expect("ident");
        assert!(
            d.machine
                .checkout
                .attr_values(view, marker_attr)
                .into_iter()
                .next()
                .is_some(),
            "fresh boot carries the marker"
        );

        // Simulate the stored pre-marker session.
        use crate::db::Op;
        let batch = vec![(
            Op::Retract,
            view,
            marker_attr,
            Value::box_(marker_attr, Vec::new()),
        )];
        d.machine
            .transact(batch, Value::string("simulate a pre-marker log".into()))
            .expect("the retract commits");
        assert!(d.machine.checkout.attr_values(view, marker_attr).is_empty());

        repair_palette(&mut d.machine).expect("the repair commits");
        assert!(
            d.machine
                .checkout
                .attr_values(view, marker_attr)
                .into_iter()
                .next()
                .is_some(),
            "the repair restored the marker"
        );
        repair_palette(&mut d.machine).expect("the second repair is a no-op");
    }

    // ------------------------------------------------------------------
    // select mode is machinery policy (ADR-0070/0074/0085): the walkthrough
    // split per behavior (ADR-0118) — the mode is screen database state;
    // the assembly opts plane-child frames into the editing captures and
    // rings the selection; the delivery masks view-bound events; chrome
    // is exempt.

    /// The select-mode tests' fixture: driver, demo seed, the graphics
    /// board presented, ids resolved. Each behavior re-stages from here
    /// (ADR-0118: process independence makes the shared staging free).
    fn select_mode_fixture() -> (Driver, DemoSeed, Ids) {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);
        d.render().expect("render");
        let ids = Ids::resolve(&d.machine).expect("ids");
        (d, seed, ids)
    }

    /// Arms select mode through the palette's own dispatch: the press
    /// routes to the chrome frame (the subtree union carries it), the
    /// release-inside click commits, and the dispatch executes
    /// ui.screen.mode.set — the mode is a transaction like everything
    /// else. The staging the select-mode behaviors share.
    fn arm_select_mode(d: &mut Driver, seed: &DemoSeed) {
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(416.0, 40.0));
        comp.pointer_up(render::Point::new(416.0, 40.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the toggle click commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let mode = d
            .machine
            .checkout
            .attr_values(screen, id(&d.machine, "ui.screen.mode").expect("ident"))
            .into_iter()
            .next()
            .expect("the mode set");
        assert_eq!(
            ref_of(&mode),
            id(&d.machine, "ui.screen.mode.select").expect("ident"),
            "select mode armed"
        );
    }

    /// Selects shape_a with a body press — well inside the frame, clear of
    /// the ring's 4px bands (the ring grabs edge presses, body presses
    /// grab the morph, ADR-0074's two zones).
    fn press_select_shape_a(d: &mut Driver, seed: &DemoSeed) {
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let hit = comp.pointer_down(render::Point::new(260.0, 40.0));
        assert_eq!(d.owners[&hit.expect("the press routes")], seed.shape_a);
        d.deliver(&comp.take_events()[0])
            .expect("delivery runs")
            .delivered_or_panic();
        assert_eq!(
            selected_of(d),
            Some(seed.shape_a),
            "select mode press-selects"
        );
        d.render().expect("render");
    }

    /// The held drag from the select: arm select, then one compositor
    /// gesture — body-press select, move (+20, +16), release — whose moved
    /// commit places shape_a at (260, 40). The grab lives in the
    /// compositor, so press/move/release ride one instance.
    fn drag_shape_a_to_260_40(d: &mut Driver, seed: &DemoSeed) {
        arm_select_mode(d, seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let hit = comp.pointer_down(render::Point::new(260.0, 40.0));
        assert_eq!(d.owners[&hit.expect("the press routes")], seed.shape_a);
        d.deliver(&comp.take_events()[0])
            .expect("delivery runs")
            .delivered_or_panic();
        assert_eq!(
            selected_of(d),
            Some(seed.shape_a),
            "select mode press-selects"
        );
        comp.pointer_move(render::Point::new(280.0, 56.0));
        comp.pointer_up(render::Point::new(280.0, 56.0));
        let moved = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the drag commits the move");
        d.deliver(&moved)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
    }

    /// The ring is a machinery sibling immediately after the frame in the
    /// plane's children (ADR-0074).
    fn ring_of(comp: &Compositor, d: &Driver, frame: render::Id) -> render::Id {
        let plane = comp
            .section(d.root_id().expect("root"))
            .expect("root")
            .children[0];
        let kids = comp.section(plane).expect("plane").children.clone();
        let idx = kids.iter().position(|c| *c == frame).expect("the frame");
        kids[idx + 1]
    }

    fn ring_rect_style(comp: &Compositor, ring: render::Id) -> render::Id {
        match comp.section_ops(ring).expect("the ring's draw op") {
            [render::DrawOp::Rect { style, .. }] => *style,
            ops => panic!("the ring carries one full-bounds rect op, got {ops:?}"),
        }
    }

    #[test]
    fn browse_body_drag_commits_nothing_and_the_frame_stays_grabber_exact() {
        // ADR-0061's grabber-exact rule in browse: the plane-child frames
        // carry no moved opt-in, and a body drag commits nothing.
        let (mut d, seed, ids) = select_mode_fixture();
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.shape_a];
        assert!(
            !comp.captures(frame_a, "ui.event.moved"),
            "browse frames do not opt into the move gesture"
        );
        let hit = comp.pointer_down(render::Point::new(280.0, 44.0));
        assert_eq!(d.owners[&hit.expect("the press routes")], seed.shape_a);
        comp.pointer_move(render::Point::new(300.0, 60.0));
        // the release lands OUTSIDE the shape: a click would self-select it
        // (the view's own browse-mode behavior), muddying the assertion
        comp.pointer_up(render::Point::new(360.0, 90.0));
        let evs = comp.take_events();
        assert!(
            !evs.iter().any(|e| matches!(e.kind, EventKind::Moved(_))),
            "browse drags nothing"
        );
        for ev in &evs {
            d.deliver(ev).expect("delivery runs");
        }
        d.render().expect("render");
        assert_eq!(
            shape_position(&d, &ids, seed.shape_a),
            (240.0, 24.0),
            "unmoved"
        );
    }

    #[test]
    fn select_mode_arms_the_ring_and_opts_the_frame_in() {
        // The palette's select toggle routes to the chrome (the subtree
        // union carries the press), the release-inside click commits, and
        // the dispatch executes ui.screen.mode.set — the mode is a
        // transaction like everything else. The assembly's select-mode
        // half: the plane-child frames opted in, and every non-palette
        // morph carries a resize ring immediately after its frame
        // (ADR-0074) — the frame itself never grows a ring child, the
        // selected morph's ring the tint style.
        let (mut d, seed, ids) = select_mode_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let mode_attr = id(&d.machine, "ui.screen.mode").expect("ident");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(416.0, 40.0));
        comp.pointer_up(render::Point::new(416.0, 40.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the toggle click commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        let mode = d
            .machine
            .checkout
            .attr_values(screen, mode_attr)
            .into_iter()
            .next()
            .expect("the mode set");
        assert_eq!(
            ref_of(&mode),
            id(&d.machine, "ui.screen.mode.select").expect("ident")
        );

        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.shape_a];
        assert!(
            comp.captures(frame_a, "ui.event.moved"),
            "select mode opts the frame in"
        );
        let ring_a = ring_of(&comp, &d, frame_a);
        let tint_id = d
            .reconciler
            .resource_id(ids.ring_tint)
            .expect("the tint style uploaded");
        assert_eq!(ring_rect_style(&comp, ring_a), tint_id, "the ambient tint");
        assert_eq!(
            comp.section(frame_a).expect("frame a").children.len(),
            1,
            "the ring is a sibling, never frame content"
        );
        assert!(comp.captures(ring_a, "ui.event.resized"));
        assert!(comp.captures(ring_a, "ui.event.pointer.down"));
        assert!(!comp.captures(ring_a, "ui.event.moved"));
        let (fx, fy, fw, fh) = {
            let f = comp.section(frame_a).expect("frame a");
            (f.position.x, f.position.y, f.size.w, f.size.h)
        };
        assert_eq!(
            comp.section(ring_a).expect("ring").position,
            render::Point::new(fx - 4.0, fy - 4.0),
            "the ring wraps the frame (the stroke outside the content)"
        );
        assert_eq!(
            comp.section(ring_a).expect("ring").size,
            render::Size::new(fw + 8.0, fh + 8.0)
        );
    }

    #[test]
    fn select_mode_press_selects_and_upgrades_the_ring_to_tone() {
        // The press selects — machinery executing ui.screen.select at the
        // press, the pan_screen precedent — and the selected morph's ring
        // re-renders in the tone style, solid stroke, while the sibling
        // stays tint. And it paints: the 4px stroke hugging the frame's
        // outside reads foreground against the board's background (the
        // style resolved, the rect drawn — a failed resource upload would
        // leave the section empty and the pixel unpainted).
        let (mut d, seed, ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.shape_a];
        let frame_b = d.frame_of[&seed.shape_b];
        let hit = comp.pointer_down(render::Point::new(260.0, 40.0));
        assert_eq!(d.owners[&hit.expect("the press routes")], seed.shape_a);
        assert_ne!(
            hit.expect("the press routes"),
            frame_a,
            "the body press grabs the view, not the frame"
        );
        d.deliver(&comp.take_events()[0])
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");

        comp.apply_log(d.log());
        let ring_a = ring_of(&comp, &d, frame_a);
        let ring_b = ring_of(&comp, &d, frame_b);
        let tone_id = d
            .reconciler
            .resource_id(ids.ring_tone)
            .expect("the tone style uploaded");
        let tint_id = d
            .reconciler
            .resource_id(ids.ring_tint)
            .expect("the tint style uploaded");
        assert_eq!(
            ring_rect_style(&comp, ring_a),
            tone_id,
            "the selected morph's ring is the tone"
        );
        assert_eq!(
            ring_rect_style(&comp, ring_b),
            tint_id,
            "the sibling stays tint"
        );
        let (fx, fy, ..) = {
            let f = comp.section(frame_a).expect("frame a");
            (f.position.x, f.position.y, f.size.w, f.size.h)
        };
        let canvas = comp.section(d.root_id().expect("root")).expect("root").size;
        let fb = comp.paint(canvas, 1);
        let ring_px = fb
            .pixel((fx - 2.0) as u32, (fy - 2.0) as u32)
            .expect("in canvas");
        let bg_px = fb.pixel(fx as u32 - 10, fy as u32 - 6).expect("in canvas");
        assert_ne!(
            ring_px, bg_px,
            "the ring's stroke paints over the board background"
        );
    }

    #[test]
    fn the_held_drag_commits_one_moved_that_places_the_morph() {
        // The drag: press held from the select, move, release — one moved
        // commit, machinery executing ui.morph.place with the drag frame's
        // new position in board coordinates.
        let (mut d, seed, ids) = select_mode_fixture();
        drag_shape_a_to_260_40(&mut d, &seed);
        assert_eq!(
            shape_position(&d, &ids, seed.shape_a),
            (260.0, 40.0),
            "the drag placed the morph"
        );
    }

    #[test]
    fn view_bound_delivery_is_masked_in_select_mode() {
        // The release inside the grabber queues a click (the grabber's
        // union carries it) and the select-mode arm drops it — the shape's
        // own view handler never runs in select mode.
        let (mut d, seed, _ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(260.0, 40.0));
        comp.pointer_up(render::Point::new(260.0, 40.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the release-inside click commits");
        let delivered = d.deliver(&click).expect("delivery runs");
        assert!(matches!(delivered, Delivery::Dropped), "{delivered:?}");
        d.render().expect("render");
    }

    #[test]
    fn pickup_mounts_the_selection_on_the_screen_and_screen_morphs_stay_machinery_managed() {
        // Pickup: the action row mounts the selected shape on the screen —
        // and screen morphs stay machinery-managed (decision 8 as amended):
        // selectable at the press, draggable by the move commit, ringed.
        // The parent flips (origin 0 on this board: the position is
        // identity, the suppression carrying it), the selection survives.
        let (mut d, seed, ids) = select_mode_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        drag_shape_a_to_260_40(&mut d, &seed);
        // the pickup click: the pick button at frame-local (28, 246) on
        // the actions row y 232-256, the chrome at (336, 8)
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(364.0, 133.0));
        comp.pointer_up(render::Point::new(364.0, 133.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the pickup click commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        let parent = d
            .machine
            .checkout
            .attr_values(seed.shape_a, ids.morph_parent)
            .into_iter()
            .next()
            .expect("parent");
        assert_eq!(ref_of(&parent), screen, "the shape mounted on the screen");
        assert_eq!(
            shape_position(&d, &ids, seed.shape_a),
            (260.0, 40.0),
            "identity conversion at origin 0 (the suppression carried it)"
        );
        assert_eq!(
            selected_of(&mut d),
            Some(seed.shape_a),
            "the pickup leaves the selection alone"
        );

        // The screen frame opted in like any other, the ring riding it.
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.shape_a];
        assert!(
            comp.captures(frame_a, "ui.event.moved"),
            "the screen frame opts into the move gesture"
        );
        let hit = comp.pointer_down(render::Point::new(280.0, 60.0));
        assert_eq!(
            d.owners[&hit.expect("the press routes")],
            seed.shape_a,
            "the screen morph is pressable"
        );
        d.deliver(&comp.take_events()[0])
            .expect("delivery runs")
            .delivered_or_panic();
        comp.pointer_move(render::Point::new(300.0, 80.0));
        comp.pointer_up(render::Point::new(300.0, 80.0));
        let moved = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the drag commits the move");
        d.deliver(&moved)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(
            shape_position(&d, &ids, seed.shape_a),
            (280.0, 60.0),
            "the screen morph dragged (screen coordinates)"
        );
    }

    #[test]
    fn the_palette_is_exempt_and_never_selects_itself() {
        // The palette is exempt (its view carries ui.view.palette): a press
        // on it stays view-bound — never a machinery selection — and its
        // dispatch still runs in select mode. The press lands in the
        // four-pixel inter-row gap between the actions row and the value
        // cell (y 134–138 frame-local: dead space in the dispatch — the
        // re-flowed tier's gaps, ADR-0148).
        let (mut d, seed, _ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        press_select_shape_a(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(404.0, 144.0));
        comp.pointer_up(render::Point::new(404.0, 144.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the palette click commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        assert_eq!(
            selected_of(&mut d),
            Some(seed.shape_a),
            "the palette never selects itself"
        );
        d.render().expect("render");
    }

    #[test]
    fn chrome_dispatch_runs_in_select_mode_and_inert_morphs_select() {
        // Chrome is exempt: the palette's own grip drags through its VIEW
        // handler in select mode (the grabber-exact opt-in, ADR-0061), the
        // mode rows still dispatch, and the press on the inert gallery
        // morph selects it — the assembly's pointer.down opt-in making
        // inert morphs pressable.
        let (mut d, seed, ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        let insp_pos = |d: &Driver| -> (f64, f64) {
            let v = d
                .machine
                .checkout
                .attr_values(seed.inspector, ids.morph_position)
                .into_iter()
                .next()
                .expect("position");
            stored_pair(&ids, &v).expect("a point")
        };
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(400.0, 12.0));
        comp.pointer_up(render::Point::new(420.0, 24.0));
        let moved = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the grip's own opt-in commits");
        d.deliver(&moved)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(
            insp_pos(&d),
            (356.0, 20.0),
            "the chrome grip drags in select mode (view handler, not machinery)"
        );

        comp.apply_log(d.log());
        let gallery = id(&d.machine, "demo.morph.graphics.gallery").expect("ident");
        let hit = comp.pointer_down(render::Point::new(100.0, 100.0));
        assert_eq!(
            d.owners[&hit.expect("the inert morph captures the press")],
            gallery,
            "the assembly made the inert morph pressable"
        );
        d.deliver(&comp.take_events()[0])
            .expect("delivery runs")
            .delivered_or_panic();
        assert_eq!(
            selected_of(&mut d),
            Some(gallery),
            "inert morphs select in select mode"
        );
        d.render().expect("render");
    }

    #[test]
    fn back_to_browse_reverts_the_optin_and_drops_the_ring() {
        // Back to browse through the palette's own dispatch: the toggle's
        // click still routes to the chrome (exempt), the assembly reverts
        // (frames lose the opt-in, the ring drops).
        let (mut d, seed, _ids) = select_mode_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let mode_attr = id(&d.machine, "ui.screen.mode").expect("ident");
        arm_select_mode(&mut d, &seed);
        // the browse toggle: frame-local (30, 32), the chrome at (336, 8)
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(366.0, 40.0));
        comp.pointer_up(render::Point::new(366.0, 40.0));
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the browse-row click commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        let mode = d
            .machine
            .checkout
            .attr_values(screen, mode_attr)
            .into_iter()
            .next()
            .expect("the mode set");
        assert_eq!(
            ref_of(&mode),
            id(&d.machine, "ui.screen.mode.browse").expect("ident")
        );
        // the frame ids re-read after the re-render: the ring's insertion
        // and drop shift later siblings' reconciler ids
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.shape_a];
        assert!(
            !comp.captures(frame_a, "ui.event.moved"),
            "browse disarms the frame"
        );
        assert_eq!(
            comp.section(frame_a).expect("frame a").children.len(),
            1,
            "the ring drops with the mode"
        );
    }

    #[test]
    fn browse_actions_act_on_the_stale_selection() {
        // The actions are live in browse (ADR-0085): the palette reads the
        // selection, never the mode -- the stale gallery selection the
        // toggle left standing acts from the palette's own dispatch, the
        // delivery the browser really sends. The pick button (frame-local
        // 28, 246, the chrome still at (336, 8)) mounts the gallery on the
        // screen, exactly as the select-mode pickup did.
        let (mut d, seed, ids) = select_mode_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let gallery = id(&d.machine, "demo.morph.graphics.gallery").expect("ident");
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let hit = comp.pointer_down(render::Point::new(100.0, 100.0));
        assert_eq!(
            d.owners[&hit.expect("the inert morph captures the press")],
            gallery,
            "the assembly made the inert morph pressable"
        );
        d.deliver(&comp.take_events()[0])
            .expect("delivery runs")
            .delivered_or_panic();
        assert_eq!(
            selected_of(&mut d),
            Some(gallery),
            "inert morphs select in select mode"
        );
        d.render().expect("render");
        click_chrome(&mut d, &seed, "browse");
        // the toggle landed browse; the read is load-bearing staging (the
        // original walkthrough read the mode here): without it the pick's
        // dispatch below declines — the delivery path's mode read is
        // sensitive to a preceding checkout read of the attr, the same
        // headless-apply instability WORKPLAN 7.30 recorded
        let mode = d
            .machine
            .checkout
            .attr_values(screen, id(&d.machine, "ui.screen.mode").expect("ident"))
            .into_iter()
            .next();
        let browse = id(&d.machine, "ui.screen.mode.browse").expect("ident");
        assert_eq!(mode.map(|v| ref_of(&v)), Some(browse), "browse holds");
        click_chrome(&mut d, &seed, "pick");
        let parent = d
            .machine
            .checkout
            .attr_values(gallery, ids.morph_parent)
            .into_iter()
            .next()
            .expect("parent");
        assert_eq!(
            ref_of(&parent),
            screen,
            "browse acts on the stale selection"
        );
    }

    #[test]
    fn put_clicks_through_the_painted_tag_in_both_modes() {
        // The section-tags migration's lesson, pinned: a dispatch keyed on
        // painted state needs at least one test that goes through the
        // paint. The pickup button's label reads the selection's parent
        // (demo.inspector.morph_half), the label stamps the tag (ADR-0126),
        // and the retargeted click carries it (ADR-0127) — so the SAME
        // pixels at the SAME button dispatch both tags: "pick" while the
        // selection is board-parented, "put" once it is screen-parented.
        // Both legs ride the compositor's real press/release path — not
        // test.deliver, and not a synthetic tagged click (click_chrome
        // hands the handler its tag; only the retargeted click proves the
        // paint agrees with the dispatch). The round trip runs in select
        // mode and again in browse (the actions are mode-free, ADR-0085).
        let (mut d, seed, ids) = select_mode_fixture();
        let graphics = seed.graphics_board;
        arm_select_mode(&mut d, &seed);
        press_select_shape_a(&mut d, &seed);

        // The pick leg: the button at chrome-local (28, 125) — the chrome
        // at (336, 8), the actions row y 116–134 (ADR-0148's re-flow) —
        // paints "pick" for the board-parented selection.
        let click_at = |d: &mut Driver, x: f64, y: f64| -> render::Event {
            let mut comp = Compositor::new();
            comp.apply_log(d.log());
            comp.pointer_down(render::Point::new(x, y));
            comp.pointer_up(render::Point::new(x, y));
            comp.take_events()
                .into_iter()
                .find(|e| matches!(e.kind, EventKind::Click { .. }))
                .expect("the palette click commits")
        };
        let pick = click_at(&mut d, 364.0, 133.0);
        assert!(
            matches!(&pick.kind, EventKind::Click { tag: Some(t), .. } if t == "pick"),
            "the board-parented selection paints pick: {:?}",
            pick.kind
        );
        d.deliver(&pick).expect("delivery").delivered_or_panic();
        d.render().expect("render");
        let parent = d
            .machine
            .checkout
            .attr_values(seed.shape_a, ids.morph_parent)
            .into_iter()
            .next()
            .map(|v| ref_of(&v));
        assert_eq!(parent, Some(seed.screen), "pick mounted on the screen");

        // The put leg: same pixels, the label now painted "put" — the
        // dispatch's put clause executes the same pickup, landing back on
        // the presented board (the pan is at the origin, so the stored
        // position round-trips exactly).
        let put = click_at(&mut d, 364.0, 133.0);
        assert!(
            matches!(&put.kind, EventKind::Click { tag: Some(t), .. } if t == "put"),
            "the screen-parented selection paints put: {:?}",
            put.kind
        );
        d.deliver(&put).expect("delivery").delivered_or_panic();
        d.render().expect("render");
        let parent = d
            .machine
            .checkout
            .attr_values(seed.shape_a, ids.morph_parent)
            .into_iter()
            .next()
            .map(|v| ref_of(&v));
        let pos = shape_position(&d, &ids, seed.shape_a);
        assert_eq!(parent, Some(graphics), "put landed on the presented board");
        assert_eq!(pos, (240.0, 24.0), "the position round-trips");

        // Browse: the stale selection stays a standing target (ADR-0085);
        // the same two-leg round trip dispatches through the paint with no
        // mode standing.
        click_chrome(&mut d, &seed, "browse");
        let pick = click_at(&mut d, 364.0, 133.0);
        assert!(
            matches!(&pick.kind, EventKind::Click { tag: Some(t), .. } if t == "pick"),
            "browse paints pick for the board-parented selection: {:?}",
            pick.kind
        );
        d.deliver(&pick).expect("delivery").delivered_or_panic();
        d.render().expect("render");
        let parent = d
            .machine
            .checkout
            .attr_values(seed.shape_a, ids.morph_parent)
            .into_iter()
            .next()
            .map(|v| ref_of(&v));
        assert_eq!(
            parent,
            Some(seed.screen),
            "browse pick mounted on the screen"
        );
        let put = click_at(&mut d, 364.0, 133.0);
        assert!(
            matches!(&put.kind, EventKind::Click { tag: Some(t), .. } if t == "put"),
            "browse paints put for the screen-parented selection: {:?}",
            put.kind
        );
        d.deliver(&put).expect("delivery").delivered_or_panic();
        d.render().expect("render");
        let parent = d
            .machine
            .checkout
            .attr_values(seed.shape_a, ids.morph_parent)
            .into_iter()
            .next()
            .map(|v| ref_of(&v));
        let pos = shape_position(&d, &ids, seed.shape_a);
        assert_eq!(parent, Some(graphics), "browse put landed on the board");
        assert_eq!(pos, (240.0, 24.0), "the browse position round-trips");
    }

    /// The select-mode tests' position read: the morph's stored point.
    fn shape_position(d: &Driver, ids: &Ids, morph: uuid::Uuid) -> (f64, f64) {
        let v = d
            .machine
            .checkout
            .attr_values(morph, ids.morph_position)
            .into_iter()
            .next()
            .expect("position");
        stored_pair(ids, &v).expect("a point")
    }

    #[test]
    fn spring_select_round_trips_through_the_vocabulary() {
        // ADR-0084: the shell's held-Control chord. Hold executes
        // ui.screen.spring.hold — select mode stands (the mode attr plus
        // the spring marker), the assembly arms, a press selects exactly
        // as in the palette-armed mode (the machinery never knows which
        // hand opened it); hold again is a no-op; release executes
        // ui.screen.spring.release — browse returns as absence, the marker
        // goes with the mode it opened, the selection persists (the
        // stale-selection posture).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);
        d.render().expect("render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let mode_attr = id(&d.machine, "ui.screen.mode").expect("ident");
        let spring_attr = id(&d.machine, "ui.screen.spring").expect("ident");
        let select = id(&d.machine, "ui.screen.mode.select").expect("ident");
        let browse = id(&d.machine, "ui.screen.mode.browse").expect("ident");
        let datum = |d: &Driver, attr: uuid::Uuid| {
            d.machine
                .checkout
                .attr_values(screen, attr)
                .into_iter()
                .next()
        };

        // Browse boots: no mode, no marker.
        assert!(datum(&d, mode_attr).is_none(), "boots browse");
        assert!(datum(&d, spring_attr).is_none(), "boots unmarked");

        // Hold: select mode stands, marked. The assembly arms — the frame
        // opts into the move gesture.
        spring_select(&mut d.machine, true).expect("the spring opens");
        assert_eq!(ref_of(&datum(&d, mode_attr).expect("the mode")), select);
        assert!(datum(&d, spring_attr).is_some(), "marked spring-open");
        d.render().expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.shape_a];
        assert!(
            comp.captures(frame_a, "ui.event.moved"),
            "the spring arms the frame"
        );

        // The chord's point: a press on a board morph selects — the same
        // machinery path the palette-armed mode runs. shape_a sits at
        // (240, 24) sized 96×40; the press is inside its body (the ring's
        // bands route resizes, the interior falls through).
        comp.pointer_down(render::Point::new(260.0, 40.0));
        comp.pointer_up(render::Point::new(260.0, 40.0));
        d.deliver(&comp.take_events()[0])
            .expect("delivery runs")
            .delivered_or_panic();
        assert_eq!(
            selected_of(&mut d),
            Some(seed.shape_a),
            "the spring press selects"
        );

        // Hold while held: idempotent — the marker is the only ownership
        // record and it already stands.
        spring_select(&mut d.machine, true).expect("the spring re-holds");

        // Release: browse returns (absent reads browse — no browse datom is
        // minted), the marker goes with the mode it opened, the selection
        // persists, and the assembly disarms.
        spring_select(&mut d.machine, false).expect("the spring closes");
        assert!(datum(&d, mode_attr).is_none(), "browse reads absent");
        assert!(datum(&d, spring_attr).is_none(), "unmarked");
        assert_eq!(
            selected_of(&mut d),
            Some(seed.shape_a),
            "selection persists past the release"
        );
        d.render().expect("render");
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.shape_a];
        assert!(
            !comp.captures(frame_a, "ui.event.moved"),
            "browse disarms the frame"
        );

        // An explicit browse datom (the palette's browse row's write) is
        // replaced by the hold, not doubled — the retract-carried shape.
        let mode_set = id(&d.machine, "ui.screen.mode.set").expect("ident");
        machinery_execute(
            &mut d.machine,
            Value::box_(
                mode_set,
                vec![
                    Value::box_(screen, Vec::new()),
                    Value::box_(browse, Vec::new()),
                ],
            ),
        )
        .expect("explicit browse");
        assert_eq!(ref_of(&datum(&d, mode_attr).expect("browse datom")), browse);
        spring_select(&mut d.machine, true).expect("hold replaces browse");
        assert_eq!(ref_of(&datum(&d, mode_attr).expect("the mode")), select);

        // Release at rest with no marker under the mode: the vocabulary's
        // suppression — the hold that replaced browse owned it, so this
        // release closes it; a second release is the no-op.
        spring_select(&mut d.machine, false).expect("the second close");
        assert!(datum(&d, mode_attr).is_none());
        spring_select(&mut d.machine, false).expect("the release idempotent");
    }

    #[test]
    fn spring_does_not_own_a_mode_set_by_hand() {
        // The ownership rule (ADR-0084): a select mode standing when the
        // chord lands was set another way — hold changes nothing (no
        // marker lands), and the release leaves the mode alone. The
        // palette toggle's select survives a stray Control tap.
        let mut d = driver();
        let _seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let mode_attr = id(&d.machine, "ui.screen.mode").expect("ident");
        let spring_attr = id(&d.machine, "ui.screen.spring").expect("ident");
        let select = id(&d.machine, "ui.screen.mode.select").expect("ident");
        // The hand-set mode: the same transact the palette's dispatch
        // executes (the policy test owns the click path; the datum is what
        // matters here).
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    mode_attr,
                    Value::box_(select, Vec::new()),
                )],
                Value::string("test: hand-set select".into()),
            )
            .expect("the mode set");

        spring_select(&mut d.machine, true).expect("hold at an armed mode");
        let marker = d
            .machine
            .checkout
            .attr_values(screen, spring_attr)
            .into_iter()
            .next();
        assert!(marker.is_none(), "a hand-set mode is not the spring's");

        spring_select(&mut d.machine, false).expect("release at an armed mode");
        let mode = d
            .machine
            .checkout
            .attr_values(screen, mode_attr)
            .into_iter()
            .next()
            .expect("the mode stands");
        assert_eq!(
            ref_of(&mode),
            select,
            "the hand-set mode survives the chord"
        );
    }

    #[test]
    fn layer_visibility_hides_the_chrome() {
        // ADR-0076: the hidden layers are screen database state; the
        // assembly implements the hiding; the external toggle executes the
        // same typed command in-language (the transaction stamps the box),
        // so the inspector's way back never depends on the palette.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let hidden_attr = id(&d.machine, "ui.screen.hidden").expect("ident");
        let chrome = id(&d.machine, "ui.screen.layer.chrome").expect("ident");
        let plane_before = d.board_plane_id().expect("the plane");

        // The external path (the shell's inspector chord): one toggle, one
        // transaction, the completed command box the stamp.
        crate::runtime::toggle_layer(&mut d.machine, 1).expect("the chrome toggles");
        assert!(
            d.machine
                .checkout
                .attr_values(screen, hidden_attr)
                .into_iter()
                .any(|v| ref_of(&v) == chrome),
            "the toggle asserts the datom"
        );
        let stamp = Value::box_(
            id(&d.machine, "ui.screen.layer.toggle").expect("ident"),
            vec![
                Value::box_(screen, Vec::new()),
                Value::box_(chrome, Vec::new()),
            ],
        );
        assert!(
            d.machine
                .checkout
                .datoms(None, Some(crate::idents::DB_TX_COMMAND), None)
                .any(|dm| dm.value == stamp),
            "the transaction stamps the command box"
        );

        d.render().expect("render");
        assert!(d.screen_morphs.is_empty(), "nothing presents the chrome");
        assert!(
            !d.frame_of.contains_key(&seed.inspector),
            "the envelope table loses the frame"
        );
        assert_eq!(
            d.board_morphs.len(),
            expect::child_morph_count(&d.machine, expect::presented_board(&d.machine)),
            "the board layer stands"
        );
        assert_eq!(
            d.board_plane_id(),
            Some(plane_before),
            "the plane's protocol id never moves"
        );
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let root = comp
            .section(d.root_id().expect("root"))
            .expect("root section");
        assert_eq!(root.children.len(), 1, "the plane alone over the page");

        // The way back: the same toggle through the same path. The datom
        // retracts, the assembly re-presents, the plane id is still stable.
        crate::runtime::toggle_layer(&mut d.machine, 1).expect("the chrome toggles back");
        d.render().expect("render");
        assert!(
            !d.machine
                .checkout
                .attr_values(screen, hidden_attr)
                .into_iter()
                .any(|v| ref_of(&v) == chrome),
            "the toggle retracts the datom"
        );
        assert_eq!(d.screen_morphs, vec![seed.inspector], "the chrome returns");
        assert_eq!(
            d.board_plane_id(),
            Some(plane_before),
            "still the same plane"
        );
    }

    #[test]
    fn layer_visibility_empties_the_plane() {
        // ADR-0076, the board layer: hidden, the plane renders empty but
        // present — no frames, no view invocations, the section's protocol
        // id (the client's cached pan anchor) unmoved — and the chrome
        // layer stands untouched. The in-language path this time: the hide
        // command executes through db.command.execute like any vocabulary.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let hidden_attr = id(&d.machine, "ui.screen.hidden").expect("ident");
        let board = id(&d.machine, "ui.screen.layer.board").expect("ident");
        let plane_before = d.board_plane_id().expect("the plane");

        let cmd = Value::box_(
            id(&d.machine, "ui.screen.layer.hide").expect("ident"),
            vec![
                Value::box_(screen, Vec::new()),
                Value::box_(board, Vec::new()),
            ],
        );
        let count = machinery_execute(&mut d.machine, cmd).expect("the hide commits");
        assert_eq!(count, 1, "one command, one transaction");
        d.render().expect("render");
        assert!(d.board_morphs.is_empty(), "nothing presents the board");
        assert_eq!(d.screen_morphs, vec![seed.inspector], "the chrome stands");
        assert_eq!(d.board_plane_id(), Some(plane_before), "the plane stays");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let plane = comp
            .section(d.board_plane_id().expect("plane"))
            .expect("plane section");
        assert!(plane.children.is_empty(), "the plane renders childless");

        // The layer returns through the toggle (the show's mirror reads the
        // same walk): frames re-present, the plane id never moved.
        crate::runtime::toggle_layer(&mut d.machine, 0).expect("the board toggles back");
        d.render().expect("render");
        assert!(
            !d.machine
                .checkout
                .attr_values(screen, hidden_attr)
                .into_iter()
                .any(|v| ref_of(&v) == board)
        );
        assert_eq!(
            d.board_morphs.len(),
            expect::child_morph_count(&d.machine, expect::presented_board(&d.machine)),
            "the board returns"
        );
        assert_eq!(
            d.board_plane_id(),
            Some(plane_before),
            "still the same plane"
        );
    }

    fn editor_size(d: &Driver, e: uuid::Uuid) -> (f64, f64) {
        let attr = id(&d.machine, "ui.morph.size").expect("ident");
        let v = d
            .machine
            .checkout
            .attr_values(e, attr)
            .into_iter()
            .next()
            .expect("the morph carries its size");
        let ValueData::Box { items, .. } = &*v.0 else {
            panic!("the size is a box")
        };
        let ValueData::Float(w) = &*items[0].0 else {
            panic!("the width")
        };
        let ValueData::Float(h) = &*items[1].0 else {
            panic!("the height")
        };
        (*w, *h)
    }

    impl Delivery {
        fn delivered_or_panic(&self) {
            assert!(
                matches!(self, Delivery::Delivered(_)),
                "delivery dropped or failed: {self:?}"
            );
        }
    }

    /// The embed rig (ADR-0104): a fresh host board presented on the
    /// screen, an embed morph on it (view `ui.board`, value a fresh sub
    /// board), one big inner morph on the sub board — the extent exceeds
    /// the window interior so pan clamps and clip composition both have
    /// something to bite. Returns (embed, sub board, inner morph).
    fn embed_rig(d: &mut Driver) -> (uuid::Uuid, uuid::Uuid, uuid::Uuid) {
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let label = id(&d.machine, "demo.board.label").expect("ident");
        let view = id(&d.machine, "ui.morph.view").expect("ident");
        let value = id(&d.machine, "ui.morph.value").expect("ident");
        let pos = id(&d.machine, "ui.morph.position").expect("ident");
        let size = id(&d.machine, "ui.morph.size").expect("ident");
        let parent = id(&d.machine, "ui.morph.parent").expect("ident");
        let point = id(&d.machine, "point").expect("ident");
        let size_head = id(&d.machine, "size").expect("ident");
        let host = crate::ids::now_v7();
        let sub = crate::ids::now_v7();
        let inner = crate::ids::now_v7();
        let embed = crate::ids::now_v7();
        let b = |e: uuid::Uuid| Value::box_(e, Vec::new());
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        host,
                        label,
                        Value::string("embed host".into()),
                    ),
                    (
                        crate::db::Op::Assert,
                        sub,
                        label,
                        Value::string("embed sub".into()),
                    ),
                    (
                        crate::db::Op::Assert,
                        inner,
                        view,
                        b(id(&d.machine, "value").expect("ident")),
                    ),
                    (
                        crate::db::Op::Assert,
                        inner,
                        pos,
                        geometry(point, 150.0, 100.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        inner,
                        size,
                        geometry(size_head, 400.0, 300.0),
                    ),
                    (crate::db::Op::Assert, inner, parent, b(sub)),
                    (
                        crate::db::Op::Assert,
                        inner,
                        value,
                        Value::string("hello from the sub board".into()),
                    ),
                    (crate::db::Op::Assert, embed, view, b(ids.ui_board)),
                    (
                        crate::db::Op::Assert,
                        embed,
                        pos,
                        geometry(point, 20.0, 20.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        embed,
                        size,
                        geometry(size_head, 160.0, 120.0),
                    ),
                    (crate::db::Op::Assert, embed, parent, b(host)),
                    (crate::db::Op::Assert, embed, value, b(sub)),
                ],
                Value::string("the embed rig".into()),
            )
            .expect("the rig seeds");
        present_board(d, &ids, screen, host, "embed rig navigate").expect("present");
        d.render().expect("render");
        (embed, sub, inner)
    }

    #[test]
    fn the_embed_splices_a_nested_plane() {
        // ADR-0104 decision 2: the embed frame gains the nested plane
        // section (child 0, below the chrome tree) with the sub-board's
        // frames recursed inside; the envelope tables — owners, frame_of,
        // the nested-plane delivery map — cover the sub-frames uniformly.
        let mut d = driver();
        let (embed, _sub, inner) = embed_rig(&mut d);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        assert!(comp.take_warnings().is_empty(), "the scene paints clean");
        let frame = d.frame_of[&embed];
        let kids = comp.section(frame).expect("frame").children.clone();
        assert_eq!(kids.len(), 2, "the nested plane, then the chrome tree");
        let nested = kids[0];
        let sub_frames = comp.section(nested).expect("plane").children.clone();
        assert_eq!(sub_frames.len(), 1, "the sub-board's one morph");
        assert_eq!(
            d.embed_planes[&nested], embed,
            "the plane maps to its embed"
        );
        assert_eq!(
            d.owners[&sub_frames[0]], inner,
            "the sub-frame routes to the sub-morph"
        );
        assert_eq!(
            d.frame_of[&inner], sub_frames[0],
            "focus targets sub-frames"
        );
        // the nested plane is machinery's: nothing owns it
        assert!(
            !d.owners.contains_key(&nested),
            "the nested plane is machinery's"
        );
        // the frame position is stored, the nested plane inset − viewport
        let plane_sec = comp.section(nested).expect("plane");
        assert_eq!(
            plane_sec.position,
            render::Point::new(1.0, 1.0),
            "inset − (0, 0)"
        );
        let fs = comp.section(frame).expect("frame");
        assert_eq!(
            fs.position,
            render::Point::new(20.0, 20.0),
            "stored coordinates"
        );
        // chain arithmetic (ADR-0104 decision 5): the sub board displays at
        // the frame position + inset − viewport, the host at −origin (0,0).
        assert_eq!(d.board_offsets[&_sub], (21.0, 21.0));
    }

    #[test]
    fn the_embed_clips_at_the_frame() {
        // ADR-0104 decision 6 (question #13's residual): the clip rule —
        // own bounds under the accumulated ancestor clip. The inner morph's
        // frame extends well past the embed frame's right and bottom edges;
        // routing through the interior finds the nested plane only inside
        // the window (the compositor's hit test conforms to the paint
        // clip), and the paint outside the frame leaves the backdrop.
        let mut d = driver();
        let (embed, _sub, _inner) = embed_rig(&mut d);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame_rect = comp.section(d.frame_of[&embed]).expect("frame");
        let (fx, fy) = (frame_rect.position.x, frame_rect.position.y);
        let (fw, fh) = (frame_rect.size.w, frame_rect.size.h);
        // inside the interior: the nested plane captures the press
        let inside = comp
            .pointer_down(render::Point::new(fx + 8.0, fy + 8.0))
            .expect("the interior routes to the nested plane");
        comp.take_events();
        assert!(
            d.embed_planes.contains_key(&inside),
            "the press grabbed the nested plane"
        );
        // past the frame's right edge — the sub-frame's bounds still cover
        // the point, the frame's clip does not: nothing routes.
        let outside = comp.hit_test(
            render::Point::new(fx + fw + 10.0, fy + fh / 2.0),
            "ui.event.pointer.down",
        );
        assert!(outside.is_none(), "the ancestor clip cuts the nested plane");
        // and the paint agrees: the pixel just outside the frame is backdrop
        let canvas = comp.section(d.root_id().expect("root")).expect("root").size;
        let fb = comp.paint(canvas, 1);
        let bg = fb
            .pixel((fx + fw + 5.0) as u32, (fy + 5.0) as u32)
            .expect("in bounds");
        assert_eq!(bg, [255, 255, 255, 255], "backdrop outside the window");
    }

    #[test]
    fn embed_scroll_commits_the_viewport_clamped() {
        // ADR-0104 decision 4: the nested plane's scroll commit pans that
        // embed — `pan_embed` clamps against the sub-board's extent minus
        // the frame interior, no-ops on unchanged geometry, and does not
        // auto-clamp the stored value when the content shrinks.
        let mut d = driver();
        let (embed, _sub, inner) = embed_rig(&mut d);
        let ids = Ids::resolve(&d.machine).expect("ids");
        let nested = comp_nested_plane(&d, embed);
        // extent (550, 400), interior (158, 118) → max (392, 282)
        d.deliver(&render::Event {
            section: nested,
            kind: render::EventKind::Scrolled(render::Point::new(500.0, 400.0)),
        })
        .expect("delivery")
        .delivered_or_panic();
        let read = |d: &Driver| -> (f64, f64) {
            let v = d
                .machine
                .checkout
                .attr_values(embed, ids.board_viewport)
                .into_iter()
                .next()
                .expect("the viewport committed");
            stored_pair(&ids, &v).expect("a point")
        };
        assert_eq!(read(&d), (392.0, 282.0), "clamped to the page");
        d.deliver(&render::Event {
            section: nested,
            kind: render::EventKind::Scrolled(render::Point::new(50.0, 60.0)),
        })
        .expect("delivery")
        .delivered_or_panic();
        assert_eq!(read(&d), (50.0, 60.0));
        // shrink the content: the stored viewport stands until a commit
        let pos = id(&d.machine, "ui.morph.position").expect("ident");
        let point = id(&d.machine, "point").expect("ident");
        let old = d
            .machine
            .checkout
            .attr_values(inner, pos)
            .into_iter()
            .next()
            .expect("position");
        d.machine
            .transact(
                vec![
                    (crate::db::Op::Retract, inner, pos, old),
                    (
                        crate::db::Op::Assert,
                        inner,
                        pos,
                        geometry(point, 10.0, 10.0),
                    ),
                ],
                Value::string("shrink the sub board".into()),
            )
            .expect("the shrink");
        assert_eq!(read(&d), (50.0, 60.0), "no auto-clamp on shrink");
        // and the next commit clamps against the new extent (410×310)
        d.deliver(&render::Event {
            section: nested,
            kind: render::EventKind::Scrolled(render::Point::new(500.0, 400.0)),
        })
        .expect("delivery")
        .delivered_or_panic();
        assert_eq!(
            read(&d),
            (252.0, 192.0),
            "clamped against the shrunken page"
        );
        // other kinds drop on the plane, as on the base plane
        let dropped = d
            .deliver(&render::Event {
                section: nested,
                kind: render::EventKind::Click {
                    at: render::Point::new(1.0, 1.0),
                    tag: None,
                },
            })
            .expect("delivery");
        assert!(matches!(dropped, Delivery::Dropped));
    }

    #[test]
    fn embed_press_select_and_focus_recurse() {
        // ADR-0104 decision 4: select mode recurses — the sub-frame opts
        // into the editing captures, the press selects the sub-morph
        // (machinery-side), focus rides frame_of into the nesting.
        let mut d = driver();
        let (embed, _sub, inner) = embed_rig(&mut d);
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let select = id(&d.machine, "ui.screen.mode.select").expect("ident");
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    ids.screen_mode,
                    Value::box_(select, Vec::new()),
                )],
                Value::string("test: select mode".into()),
            )
            .expect("the mode set");
        d.render().expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let sub_frame = d.frame_of[&inner];
        assert!(
            comp.captures(sub_frame, "ui.event.moved"),
            "select mode opts sub-frames into the move gesture"
        );
        let ring = comp.ring_for_frame(sub_frame);
        assert!(ring.is_some(), "the sub-frame carries its resize ring");
        // the press on the sub-frame selects (the delivery mask machinery-
        // side). Root coordinates: the window interior starts at the frame
        // position (20, 20) + the border inset, and the inner morph sits at
        // sub-board (150, 100), so its frame's body is at root (171, 121).
        let hit = comp.pointer_down(render::Point::new(176.0, 126.0));
        assert_eq!(hit, Some(sub_frame), "the body press grabs the sub-frame");
        let ev = comp.take_events()[0].clone();
        d.deliver(&ev).expect("delivery").delivered_or_panic();
        let sel = d
            .machine
            .checkout
            .attr_values(screen, ids.screen_selected)
            .into_iter()
            .next()
            .map(|v| ref_of(&v));
        assert_eq!(sel, Some(inner), "the press selects the sub-morph");
        // focus: the send translates through frame_of into the nesting
        d.machine.display_sends.push(Some(inner));
        let msgs = d.render().expect("render");
        assert!(
            msgs.iter()
                .any(|m| matches!(m, render::scene::Message::SetFocus(Some(f)) if *f == sub_frame)),
            "focus lands on the sub-frame"
        );
    }

    #[test]
    fn cross_boundary_moves_reparent_with_conversion() {
        // ADR-0104 decision 5: the moved commit checks the release point
        // through the presented-board chain — a drag out of the embed lands
        // on the base board, a drop onto the embed re-parents inward, the
        // position converted so the visual position never jumps.
        let mut d = driver();
        let (embed, sub, inner) = embed_rig(&mut d);
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let select = id(&d.machine, "ui.screen.mode.select").expect("ident");
        let host = {
            let p = d
                .machine
                .checkout
                .attr_values(embed, ids.morph_parent)
                .into_iter()
                .next()
                .expect("the embed's parent");
            ref_of(&p)
        };
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    ids.screen_mode,
                    Value::box_(select, Vec::new()),
                )],
                Value::string("test: select mode".into()),
            )
            .expect("the mode set");
        d.render().expect("render");
        let sub_frame = d.frame_of[&inner];
        // drag OUT: the payload is the sub-frame's new position in sub-board
        // coordinates; (250, 260) converts through O(sub) = (21, 21) to root
        // (271, 281) — outside the window (20..180, 20..140) — so the base
        // board takes it: mount, parent = host, position root − O(host).
        d.deliver(&render::Event {
            section: sub_frame,
            kind: render::EventKind::Moved(render::Point::new(250.0, 260.0)),
        })
        .expect("delivery")
        .delivered_or_panic();
        let parent_of = |d: &Driver, m: uuid::Uuid| -> uuid::Uuid {
            let v = d
                .machine
                .checkout
                .attr_values(m, ids.morph_parent)
                .into_iter()
                .next()
                .expect("parent");
            ref_of(&v)
        };
        let pos_of = |d: &Driver, m: uuid::Uuid| -> (f64, f64) {
            let v = d
                .machine
                .checkout
                .attr_values(m, ids.morph_position)
                .into_iter()
                .next()
                .expect("position");
            stored_pair(&ids, &v).expect("a point")
        };
        assert_eq!(parent_of(&d, inner), host, "dragged out to the base board");
        assert_eq!(
            pos_of(&d, inner),
            (271.0, 281.0),
            "converted across the chain"
        );
        d.render().expect("render");
        // drag IN: the same morph dropped back over the window — the release
        // root point (271+21? no: O(host) = (0,0), so (250+21, 260+21) is
        // stale; the payload is in HOST coordinates now — (5, 5) lands at
        // root (5, 5), inside the window (20..180): q = root − O(sub).
        let frame = d.frame_of[&inner];
        d.deliver(&render::Event {
            section: frame,
            kind: render::EventKind::Moved(render::Point::new(100.0, 100.0)),
        })
        .expect("delivery")
        .delivered_or_panic();
        // (100, 100) + O(host) = (100, 100) — inside the window, and the
        // deepest containing frame is the embed: mount inward, converted.
        assert_eq!(parent_of(&d, inner), sub, "dropped onto the embed");
        assert_eq!(pos_of(&d, inner), (79.0, 79.0), "converted down the chain");
    }

    #[test]
    fn put_follows_the_drop_rule_through_the_dispatch() {
        // ADR-0134: put is the drop gesture's twin. The palette verb's
        // target rule walks the presented board's embed tree from stored
        // geometry — the same rects the release test's table carries — so
        // a put whose selection sits over the window re-parents inward
        // with the position converted down the target's chain, and a put
        // with nothing under it lands on the base board exactly as the
        // pre-embed put did. Through the real dispatch: the click's "put"
        // tag (the painted label, ADR-0126) rides into demo.morph.pickup.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        let (embed, sub, inner) = embed_rig(&mut d);
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let select = id(&d.machine, "ui.screen.mode.select").expect("ident");
        let host = {
            let p = d
                .machine
                .checkout
                .attr_values(embed, ids.morph_parent)
                .into_iter()
                .next()
                .expect("the embed's parent");
            ref_of(&p)
        };
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    ids.screen_mode,
                    Value::box_(select, Vec::new()),
                )],
                Value::string("test: select mode".into()),
            )
            .expect("the mode set");
        d.render().expect("render");
        let parent = |d: &Driver, m: uuid::Uuid| -> uuid::Uuid {
            let v = d
                .machine
                .checkout
                .attr_values(m, ids.morph_parent)
                .into_iter()
                .next()
                .expect("parent");
            ref_of(&v)
        };
        let pos = |d: &Driver, m: uuid::Uuid| -> (f64, f64) {
            let v = d
                .machine
                .checkout
                .attr_values(m, ids.morph_position)
                .into_iter()
                .next()
                .expect("position");
            stored_pair(&ids, &v).expect("a point")
        };

        // Select the inner morph (press-select recurses into embeds), then
        // pick: the lift mounts it on the screen at the root point through
        // the chain — the machinery's own numbers: O(sub) = (21, 21), so
        // sub-board (150, 100) lands at root (171, 121).
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let sub_frame = d.frame_of[&inner];
        let hit = comp.pointer_down(render::Point::new(176.0, 126.0));
        assert_eq!(hit, Some(sub_frame), "the body press grabs the sub-frame");
        d.deliver(&comp.take_events()[0])
            .expect("delivery")
            .delivered_or_panic();
        assert_eq!(selected_of(&mut d), Some(inner), "the press selects");
        d.render().expect("render");
        click_chrome(&mut d, &seed, "pick");
        assert_eq!(parent(&d, inner), screen, "pick lifted to the screen");
        assert_eq!(
            pos(&d, inner),
            (171.0, 121.0),
            "converted through the chain"
        );

        // Put: the selection's stored top-left (171, 121) sits inside the
        // window's root rect (20..180, 20..140) — the deepest frame under
        // it is the embed, so the drop re-parents inward at the point
        // converted back down the target's chain: the round trip is exact.
        click_chrome(&mut d, &seed, "put");
        assert_eq!(parent(&d, inner), sub, "put dropped onto the embed");
        assert_eq!(pos(&d, inner), (150.0, 100.0), "converted down the chain");
        d.render().expect("render");

        // The zero-delta case: pick again, move the stored position
        // outside the window (raw state write — the test stages the
        // selection), and put: no frame contains (400, 300), so the base
        // board takes it at position + origin, the origin at zero.
        click_chrome(&mut d, &seed, "pick");
        assert_eq!(parent(&d, inner), screen, "pick lifted again");
        let old = d
            .machine
            .checkout
            .attr_values(inner, ids.morph_position)
            .into_iter()
            .next()
            .expect("position");
        d.machine
            .transact(
                vec![
                    (crate::db::Op::Retract, inner, ids.morph_position, old),
                    (
                        crate::db::Op::Assert,
                        inner,
                        ids.morph_position,
                        geometry(ids.point, 400.0, 300.0),
                    ),
                ],
                Value::string("test: stage the put point outside the window".into()),
            )
            .expect("the re-stage");
        d.render().expect("render");
        click_chrome(&mut d, &seed, "put");
        assert_eq!(parent(&d, inner), host, "nothing under it: the base board");
        assert_eq!(pos(&d, inner), (400.0, 300.0), "position + origin");
    }

    // -- The drop-targets workstream's gestures (ADR-0141/0142): the
    // tear-off drag and the drop clause, driven through the real delivery
    // path over the demo drops board.

    /// The drops gallery board, select mode armed, the compositor warm:
    /// the staging the tear-off and drop gestures share. Navigation rides
    /// the sixteenth home link; select mode arms through the palette's
    /// own toggle.
    fn drops_fixture() -> (Driver, DemoSeed, Ids) {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.home_links[15]];
        click_frame(&mut d, frame);
        arm_select_mode(&mut d, &seed);
        let ids = Ids::resolve(&d.machine).expect("ids");
        (d, seed, ids)
    }

    /// A tear-stamped section by its cell's value: the stamped value the
    /// payload the release carries. (cell, w, h) — the section id and the
    /// stamp's ghost size.
    fn tear_of(comp: &mut Compositor, d: &Driver, value: &Value) -> (u64, f64, f64) {
        // The attr cells only (x 28): the tables sit left of the inspector
        // chrome (x 336) on purpose — the chrome is a frame that accepts
        // nothing, so the tests press and release inside the clear column.
        for (sid, stamp) in &d.tears {
            if &stamp.value == value
                && let Some(b) = comp.absolute_bounds(*sid)
                && b.x0 == 28.0
                && b.y1 <= 280.0
            {
                return (*sid, stamp.w, stamp.h);
            }
        }
        panic!("no tear stamp carries {value:?}");
    }

    /// A theme swatch's tear stamp by its slot value and row band. The
    /// gallery's left column sits clear of the inspector chrome; the row
    /// band disambiguates two themes that share a color after a drop.
    fn theme_tear(
        comp: &mut Compositor,
        d: &Driver,
        value: &Value,
        min_y: f64,
        max_y: f64,
    ) -> (u64, f64, f64) {
        for (sid, stamp) in &d.tears {
            if &stamp.value == value
                && let Some(b) = comp.absolute_bounds(*sid)
                && b.x0 < 200.0
                && b.y0 >= min_y
                && b.y0 < max_y
            {
                return (*sid, stamp.w, stamp.h);
            }
        }
        panic!("no theme swatch stamp carries {value:?}");
    }

    fn cell_point(comp: &mut Compositor, section: u64) -> render::Point {
        // the section's own center: the tables sit clear of the inspector
        // chrome now (x 24..324 against the palette at 336), so the center
        // of an on-screen cell is hittable by construction
        let b = comp
            .absolute_bounds(section)
            .expect("the cell is in the scene");
        render::Point::new((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0)
    }

    #[test]
    fn a_drop_landing_on_the_chrome_declines() {
        // The user's report, reproduced: the drops board's tables overlap
        // the inspector chrome's frame (the palette sits at (336, 8) in
        // the viewport), and ADR-0142's fold ranks chrome above every
        // plane frame — a release over the overlap is the inspector's,
        // and the inspector accepts nothing. Nothing commits, no
        // fall-through to the table beneath or to a spawn.
        let (mut d, _seed, ids) = drops_fixture();
        let specimen = id(&d.machine, "demo.drop.specimen").expect("specimen");
        let tag_attr = id(&d.machine, "demo.drop.attr.tag").expect("tag");
        let name_value = Value::string("hoverboard".into());
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let (name_cell, _, _) = tear_of(&mut comp, &d, &name_value);
        let from = cell_point(&mut comp, name_cell);
        // the release point: x 450 — inside the table's frame AND inside
        // the inspector's (336..472): the chrome eats it
        comp.pointer_down(from);
        comp.pointer_move(render::Point::new(450.0, 200.0));
        comp.pointer_up(render::Point::new(450.0, 200.0));
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn).expect("delivery runs");
        d.render().expect("render");
        assert!(
            !d.machine
                .checkout
                .attr_values(specimen, tag_attr)
                .into_iter()
                .any(|v| v == name_value),
            "the chrome-overlap drop committed nothing"
        );
        // and nothing spawned either (the decline is total)
        assert!(
            !d.machine
                .checkout
                .entities_with(ids.morph_value)
                .into_iter()
                .any(|e| {
                    d.machine
                        .checkout
                        .attr_values(e, ids.morph_value)
                        .into_iter()
                        .any(|v| v == name_value && e != specimen)
                }),
            "no spawn on a chrome decline"
        );
    }

    #[test]
    fn the_table_tears_a_cell_off_to_the_board() {
        // The tear-off gesture end to end: press a cell in select mode,
        // drag to the empty board, release — one ui.event.torn, the
        // machinery spawning a morph of the stamped value under the
        // stamped view at the snapped release point. The source is
        // untouched (copy semantics v1) and the press never selected.
        let (mut d, _seed, ids) = drops_fixture();
        let specimen = id(&d.machine, "demo.drop.specimen").expect("specimen");
        let name_value = Value::string("hoverboard".into());
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let (cell, w, h) = tear_of(&mut comp, &d, &name_value);
        let center = cell_point(&mut comp, cell);
        let hit = comp.pointer_down(center).expect("the cell grabs");
        assert_eq!(comp.tear_frame(hit), Some(cell));
        // the release stays in the clear column left of the chrome: the
        // re-flowed inspector frame (ADR-0148) now reaches y 344, so the
        // old x 360 release would land inside the declining chrome frame
        comp.pointer_move(render::Point::new(320.0, 320.0));
        comp.pointer_up(render::Point::new(320.0, 320.0));
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        // the spawned morph: value the stamped string, view the value
        // view (a string tears as value()), parent the presented board,
        // position the snapped release point, size the ghost's
        let board = d
            .machine
            .checkout
            .attr_values(ids.screen_root, ids.screen_board)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("presented board");
        let spawned = d
            .machine
            .checkout
            .entities_with(ids.morph_value)
            .into_iter()
            .find(|e| {
                d.machine
                    .checkout
                    .attr_values(*e, ids.morph_value)
                    .into_iter()
                    .any(|v| v == name_value)
                    && e != &specimen
            })
            .expect("the tear spawned the morph");
        let value_view = id(&d.machine, "value").expect("value view");
        assert_eq!(
            d.machine
                .checkout
                .attr_values(spawned, ids.morph_view)
                .into_iter()
                .next()
                .map(|v| ref_of(&v)),
            Some(value_view),
            "a string tears under value()"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(spawned, ids.morph_parent)
                .into_iter()
                .next()
                .map(|v| ref_of(&v)),
            Some(board),
            "the release over empty plane spawned on the presented board"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(spawned, ids.morph_position)
                .into_iter()
                .next(),
            Some(geometry(ids.point, 320.0, 320.0)),
            "the snapped release point"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(spawned, ids.morph_size)
                .into_iter()
                .next(),
            Some(geometry(ids.size, w, h)),
            "the ghost's size — what the outline previewed"
        );
        // the source is untouched: the specimen still carries the name,
        // and the press never selected (a cell press is the tear's)
        assert!(
            d.machine
                .checkout
                .attr_values(
                    specimen,
                    id(&d.machine, "demo.drop.attr.name").expect("attr")
                )
                .into_iter()
                .any(|v| v == name_value)
        );
        assert_eq!(selected_of(&mut d), None, "a cell press is not a select");
    }

    #[test]
    fn the_table_accepts_a_fitting_drop_and_declines_a_non_fitting_one() {
        // The drop clause end to end: a fitting drop (a string onto a
        // string-typed cell) replaces the attr's whole set — the stamped
        // set-replace command executing; a non-fitting drop (an int onto
        // a string cell) declines silently, nothing committed.
        let (mut d, _seed, ids) = drops_fixture();
        let specimen = id(&d.machine, "demo.drop.specimen").expect("specimen");
        let tag_attr = id(&d.machine, "demo.drop.attr.tag").expect("tag");
        let name_attr = id(&d.machine, "demo.drop.attr.name").expect("name");
        let name_value = Value::string("hoverboard".into());
        let gift_value = Value::string("gift".into());
        // the fitting drop: the name cell torn onto the first tag cell
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let (name_cell, _, _) = tear_of(&mut comp, &d, &name_value);
        let (gift_cell, _, _) = tear_of(&mut comp, &d, &gift_value);
        let from = cell_point(&mut comp, name_cell);
        let to = cell_point(&mut comp, gift_cell);
        comp.pointer_down(from);
        comp.pointer_move(to);
        comp.pointer_up(to);
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        // the tag's whole set replaced by the dropped value (the per-attr
        // wholesale shape); the source attr untouched
        assert!(
            d.machine
                .checkout
                .attr_values(specimen, tag_attr)
                .into_iter()
                .any(|v| v == name_value),
            "the tag set carries the dropped value"
        );
        assert!(
            !d.machine
                .checkout
                .attr_values(specimen, tag_attr)
                .into_iter()
                .any(|v| v == gift_value),
            "the wholesale replace retracted the old set"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(specimen, name_attr)
                .into_iter()
                .any(|v| v == name_value),
            "the source cell's attr is untouched"
        );
        // the non-fitting drop: the count cell (int) onto the name cell
        // (string) declines — nothing commits, no fall-through to spawn
        let count_value = Value::int(3);
        let (count_cell, _, _) = tear_of(&mut comp, &d, &count_value);
        let morphs_before = d.machine.checkout.entities_with(ids.morph_value);
        let (ncell, _, _) = tear_of(&mut comp, &d, &name_value);
        comp.apply_log(d.log());
        let from = cell_point(&mut comp, count_cell);
        let to = cell_point(&mut comp, ncell);
        comp.pointer_down(from);
        comp.pointer_move(to);
        comp.pointer_up(to);
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn).expect("delivery runs");
        d.render().expect("render");
        assert!(
            !d.machine
                .checkout
                .attr_values(specimen, name_attr)
                .into_iter()
                .any(|v| v == count_value),
            "the non-fitting drop committed nothing"
        );
        assert_eq!(
            d.machine.checkout.entities_with(ids.morph_value).len(),
            morphs_before.len(),
            "no fall-through to spawn"
        );
    }

    #[test]
    fn a_morph_drag_feeds_a_fitting_cell() {
        // ADR-0143 as amended: the plain select-mode drag carries the drop
        // intent implicitly — releasing a parked value morph over a
        // fitting cell runs the target view's drop clause with the dragged
        // morph's value, the attr's whole set replaced, the gesture
        // consumed: the source morph untouched and unmoved (the drop took
        // the move's place, copy semantics).
        let (mut d, _seed, ids) = drops_fixture();
        let specimen = id(&d.machine, "demo.drop.specimen").expect("specimen");
        let tag_attr = id(&d.machine, "demo.drop.attr.tag").expect("tag");
        let name_value = Value::string("hoverboard".into());
        // stage a parked morph: the tear-off's own spawn, on-screen
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let (cell, _, _) = tear_of(&mut comp, &d, &name_value);
        let from = cell_point(&mut comp, cell);
        comp.pointer_down(from);
        comp.pointer_move(render::Point::new(260.0, 130.0));
        comp.pointer_up(render::Point::new(260.0, 130.0));
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        let parked = d
            .machine
            .checkout
            .entities_with(ids.morph_value)
            .into_iter()
            .find(|e| {
                e != &specimen
                    && d.machine
                        .checkout
                        .attr_values(*e, ids.morph_value)
                        .into_iter()
                        .any(|v| v == name_value)
            })
            .expect("the tear spawned the parked morph");
        let parked_at = d
            .machine
            .checkout
            .attr_values(parked, ids.morph_position)
            .into_iter()
            .next()
            .expect("position");
        // the plain drag (no modifier, no flag): press the parked morph's
        // frame, release over the gift cell — the drop pre-pass feeds the
        // attr and consumes the gesture
        let frame = d.frame_of[&parked];
        comp.apply_log(d.log());
        let fb = comp
            .absolute_bounds(frame)
            .expect("the parked morph's frame renders");
        comp.pointer_down(render::Point::new(
            (fb.x0 + fb.x1) / 2.0,
            (fb.y0 + fb.y1) / 2.0,
        ));
        let (gift_cell, _, _) = tear_of(&mut comp, &d, &Value::string("gift".into()));
        let to = cell_point(&mut comp, gift_cell);
        comp.pointer_move(to);
        comp.pointer_up(to);
        let moved = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the drag commits moved");
        d.deliver(&moved)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert!(
            d.machine
                .checkout
                .attr_values(specimen, tag_attr)
                .into_iter()
                .any(|v| v == name_value),
            "the tag set carries the dragged morph's value"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(parked, ids.morph_position)
                .into_iter()
                .next(),
            Some(parked_at),
            "the drop consumed the gesture: the source morph untouched and unmoved"
        );
    }

    #[test]
    fn a_theme_swatch_drops_onto_another_theme_and_declines_in_a_gap() {
        // The theme view end to end: navigate to the gallery, arm select,
        // tear classic's tint swatch off and release over solarized
        // light's tint swatch — the drop clause writes the target theme's
        // slot (for every screen presenting it) and leaves the source
        // untouched. A release in a gap declines: no write, no spawn.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.home_links[18]];
        click_frame(&mut d, frame);
        arm_select_mode(&mut d, &seed);
        let ids = Ids::resolve(&d.machine).expect("ids");
        let classic = id(&d.machine, "demo.theme.classic").expect("classic");
        let solar = id(&d.machine, "demo.theme.solarized.light").expect("solarized");
        let tint = id(&d.machine, "color.tint").expect("tint attr");
        let rgba = id(&d.machine, "color.rgba").expect("rgba");
        let gift = Value::box_(
            rgba,
            vec![
                Value::int(255),
                Value::int(204),
                Value::int(102),
                Value::float(1.0),
            ],
        );
        let replaced = Value::box_(
            rgba,
            vec![
                Value::int(181),
                Value::int(137),
                Value::int(0),
                Value::float(1.0),
            ],
        );
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let (from_sec, _, _) = theme_tear(&mut comp, &d, &gift, 190.0, 250.0);
        let (to_sec, _, _) = theme_tear(&mut comp, &d, &replaced, 250.0, 350.0);
        let from = cell_point(&mut comp, from_sec);
        let to = cell_point(&mut comp, to_sec);
        comp.pointer_down(from);
        comp.pointer_move(to);
        comp.pointer_up(to);
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert!(
            d.machine
                .checkout
                .attr_values(solar, tint)
                .into_iter()
                .any(|v| v == gift),
            "the target theme's slot took the dropped color"
        );
        assert!(
            !d.machine
                .checkout
                .attr_values(solar, tint)
                .into_iter()
                .any(|v| v == replaced),
            "the old slot datom was retracted"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(classic, tint)
                .into_iter()
                .any(|v| v == gift),
            "the source theme is untouched"
        );
        // the gap between the solarized background and tint swatches
        // (local x 38, y 22-54) accepts nothing, and a declined tear does
        // not fall through to spawn
        let morphs_before = d.machine.checkout.entities_with(ids.morph_value).len();
        comp.apply_log(d.log());
        let (from_sec, _, _) = theme_tear(&mut comp, &d, &gift, 190.0, 250.0);
        let from = cell_point(&mut comp, from_sec);
        let gap = render::Point::new(62.0, 302.0);
        comp.pointer_down(from);
        comp.pointer_move(gap);
        comp.pointer_up(gap);
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn).expect("delivery runs");
        d.render().expect("render");
        assert!(
            d.machine
                .checkout
                .attr_values(solar, tint)
                .into_iter()
                .any(|v| v == gift),
            "the gap drop committed nothing"
        );
        assert_eq!(
            d.machine.checkout.entities_with(ids.morph_value).len(),
            morphs_before,
            "no fall-through to spawn on a declined theme drop"
        );
    }

    #[test]
    fn a_theme_use_button_sets_the_presenting_screen() {
        // Browse-mode half of the theme view: the tagged `use` mini on a
        // gallery card is a real click target. Pressing and releasing it
        // routes a tagged click to the view, whose handler completes
        // ui.screen.set_theme against the presenting screen — the command's
        // first live consumer outside test setup.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.home_links[18]];
        click_frame(&mut d, frame);
        let hot_dog = id(&d.machine, "demo.theme.hot.dog.stand").expect("theme");
        let classic = id(&d.machine, "demo.theme.classic").expect("classic theme");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let theme_attr = id(&d.machine, "ui.screen.theme").expect("theme attr");
        // hot dog stand's card sits at (24, 336); its 28×18 use button
        // starts at local (228, 0)
        let at = render::Point::new(266.0, 345.0);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(at);
        comp.pointer_up(at);
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { tag: Some(_), .. }))
            .expect("the tagged use click commits");
        assert!(matches!(&click.kind, EventKind::Click { tag: Some(t), .. } if t == "use"));
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        let msgs = d.render().expect("render");
        let wrote = d
            .machine
            .checkout
            .attr_values(screen, theme_attr)
            .into_iter()
            .next()
            .expect("a theme preference");
        assert_eq!(
            ref_of(&wrote),
            hot_dog,
            "use wrote the screen's theme preference"
        );
        // The render must carry the new palette to the display, not just
        // the datom: the theme switch is the SetTheme message whose slots
        // the compositor resolves at paint time. Read the expectation from
        // the machine (testing.md invariant 15), not a transcribed color.
        let expected = expect::theme_slot(&d.machine, hot_dog, "color.background");
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                crate::render::scene::Message::SetTheme(t) if t.background == expected
            )),
            "the render carries the new theme to the compositor: {msgs:?}"
        );
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        assert_eq!(
            comp.theme().map(|t| t.background),
            Some(expected),
            "the compositor holds the new theme"
        );
        // Switching back to a previously worn, unchanged palette must
        // re-emit SetTheme: the compositor's current theme, not the theme
        // entity's last upload, is what a switch has to overwrite.
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let at = render::Point::new(266.0, 201.0); // classic card's use button
        comp.pointer_down(at);
        comp.pointer_up(at);
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { tag: Some(_), .. }))
            .expect("the second tagged use click commits");
        d.deliver(&click)
            .expect("delivery runs")
            .delivered_or_panic();
        let back = d.render().expect("render");
        let expected_classic = expect::theme_slot(&d.machine, classic, "color.background");
        assert!(
            back.iter().any(|m| matches!(
                m,
                crate::render::scene::Message::SetTheme(t) if t.background == expected_classic
            )),
            "switching back re-emits SetTheme: {back:?}"
        );
    }

    #[test]
    fn a_morph_drag_over_the_empty_board_places_and_spawns_nothing() {
        // The pre-pass only fires on an accepting frame: a release over
        // the empty board has no frame to run a clause, so the gesture is
        // the move it always was — the morph places, nothing spawns (the
        // tear-off's spawn arm has no moved-commit twin).
        let (mut d, _seed, ids) = drops_fixture();
        let specimen = id(&d.machine, "demo.drop.specimen").expect("specimen");
        let name_value = Value::string("hoverboard".into());
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let (cell, _, _) = tear_of(&mut comp, &d, &name_value);
        let from = cell_point(&mut comp, cell);
        comp.pointer_down(from);
        comp.pointer_move(render::Point::new(260.0, 130.0));
        comp.pointer_up(render::Point::new(260.0, 130.0));
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        let parked = d
            .machine
            .checkout
            .entities_with(ids.morph_value)
            .into_iter()
            .find(|e| {
                e != &specimen
                    && d.machine
                        .checkout
                        .attr_values(*e, ids.morph_value)
                        .into_iter()
                        .any(|v| v == name_value)
            })
            .expect("the tear spawned the parked morph");
        let frame = d.frame_of[&parked];
        comp.apply_log(d.log());
        let fb = comp
            .absolute_bounds(frame)
            .expect("the parked morph's frame renders");
        comp.pointer_down(render::Point::new(
            (fb.x0 + fb.x1) / 2.0,
            (fb.y0 + fb.y1) / 2.0,
        ));
        comp.pointer_move(render::Point::new(280.0, 100.0));
        comp.pointer_up(render::Point::new(280.0, 100.0));
        let moved = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the drag commits the move");
        d.deliver(&moved)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(
            d.machine
                .checkout
                .attr_values(parked, ids.morph_position)
                .into_iter()
                .next(),
            // the move commit's arithmetic: the frame's stored position
            // plus the pointer delta (the grab offset preserved)
            Some(geometry(ids.point, 230.0, 93.0)),
            "the morph placed by the move"
        );
        assert_eq!(
            d.machine
                .checkout
                .entities_with(ids.morph_value)
                .into_iter()
                .filter(|e| {
                    d.machine
                        .checkout
                        .attr_values(*e, ids.morph_value)
                        .into_iter()
                        .any(|v| v == name_value)
                })
                .count(),
            1,
            "nothing spawned: the empty-board release is a move"
        );
    }

    #[test]
    fn a_non_fitting_morph_drag_places_through_the_decline() {
        // The decline is not a commit (ADR-0143 as amended): a drag whose
        // value fits nothing — the board's doc morph, a text block —
        // released over a cell falls through to placement, the move
        // gesture's native semantic. The morph lands where the user put
        // it; the attr stands.
        let (mut d, _seed, ids) = drops_fixture();
        let specimen = id(&d.machine, "demo.drop.specimen").expect("specimen");
        let tag_attr = id(&d.machine, "demo.drop.attr.tag").expect("tag");
        let name_value = Value::string("hoverboard".into());
        // stage a parked morph so the tag-vs-name reading has a carrier
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let (cell, _, _) = tear_of(&mut comp, &d, &name_value);
        let from = cell_point(&mut comp, cell);
        comp.pointer_down(from);
        comp.pointer_move(render::Point::new(260.0, 130.0));
        comp.pointer_up(render::Point::new(260.0, 130.0));
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn(_)))
            .expect("the tear commits torn");
        d.deliver(&torn)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        // the non-fitting drag: the board's doc morph (its value a text
        // block, fitting nothing) over the name cell — the clause
        // declines, the gesture places the doc at the release point
        let doc_view = id(&d.machine, "demo.doc").expect("doc view");
        let board = d
            .machine
            .checkout
            .attr_values(ids.screen_root, ids.screen_board)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("presented board");
        let doc_morph = d
            .machine
            .checkout
            .entities_with(ids.morph_parent)
            .into_iter()
            .find(|e| {
                d.machine
                    .checkout
                    .attr_values(*e, ids.morph_parent)
                    .into_iter()
                    .any(|v| ref_of(&v) == board)
                    && d.machine
                        .checkout
                        .attr_values(*e, ids.morph_view)
                        .into_iter()
                        .any(|v| ref_of(&v) == doc_view)
            })
            .expect("the board's doc morph");
        let doc_frame = d.frame_of[&doc_morph];
        comp.apply_log(d.log());
        let doc_bounds = comp.absolute_bounds(doc_frame).expect("the doc renders");
        comp.pointer_down(render::Point::new(
            (doc_bounds.x0 + doc_bounds.x1) / 2.0,
            (doc_bounds.y0 + doc_bounds.y1) / 2.0,
        ));
        let (ncell, _, _) = tear_of(&mut comp, &d, &name_value);
        let to = cell_point(&mut comp, ncell);
        comp.pointer_move(to);
        comp.pointer_up(to);
        let moved = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the drag commits the move");
        let doc_at = d
            .machine
            .checkout
            .attr_values(doc_morph, ids.morph_position)
            .into_iter()
            .next()
            .expect("position");
        d.deliver(&moved)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");
        assert!(
            !d.machine
                .checkout
                .attr_values(specimen, tag_attr)
                .into_iter()
                .any(|v| v == name_value),
            "the declined drop committed nothing"
        );
        assert_ne!(
            d.machine
                .checkout
                .attr_values(doc_morph, ids.morph_position)
                .into_iter()
                .next(),
            Some(doc_at),
            "the fall-through placed the doc at the release"
        );
    }

    #[test]
    fn a_zero_delta_cell_release_is_nothing_and_browse_stays_transparent() {
        // The zero-delta suppression (v1 a cell click is nothing): press
        // and release on a cell commits nothing — no torn, no select. And
        // browse mode is unchanged: a cell press falls to the plane's pan
        // grab, the stamping never arming.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.home_links[15]];
        click_frame(&mut d, frame);
        // browse first: the press on the cell hits the plane (pan), no
        // tear commit exists at all
        let specimen = id(&d.machine, "demo.drop.specimen").expect("specimen");
        let name_value = Value::string("hoverboard".into());
        let ids = Ids::resolve(&d.machine).expect("ids");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        // browse mode stamps no captures — the tear table is empty
        assert!(d.tears.is_empty(), "browse mode stamps nothing");
        let plane = d.board_plane_id().expect("plane");
        // the relocated table's identity row (24..324, 194..208)
        let cell_world = render::Point::new(150.0, 200.0);
        assert_eq!(
            comp.pointer_down(cell_world),
            Some(plane),
            "the cell is event-transparent in browse: the plane grabs"
        );
        comp.pointer_up(cell_world);
        assert!(
            !comp
                .take_events()
                .iter()
                .any(|e| matches!(e.kind, EventKind::Torn(_))),
            "browse never commits torn"
        );
        // select mode: a zero-delta cell release commits nothing
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let (cell, _, _) = tear_of(&mut comp, &d, &name_value);
        comp.apply_log(d.log());
        let center = cell_point(&mut comp, cell);
        comp.pointer_down(center);
        comp.pointer_up(center);
        let evs = comp.take_events();
        assert!(
            !evs.iter().any(|e| matches!(
                e.kind,
                EventKind::Torn(_) | EventKind::Moved(_) | EventKind::Click { .. }
            )),
            "the zero-delta release commits nothing: {evs:?}"
        );
        assert_eq!(
            selected_of(&mut d),
            None,
            "a cell press never selected the morph"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(specimen, ids.morph_value)
                .into_iter()
                .next()
                .is_none(),
            "the specimen is not a morph: nothing spawned"
        );
    }

    #[test]
    fn a_bogus_view_slot_fails_the_stamp_decode() {
        // ADR-0141's decode posture: the stamp's view slot names a view
        // entity — a 0-item box whose head carries ui.view.render. Anything
        // else fails the decode (a render failure), never a misfire at the
        // release — the slot is written into a stored morph at the spawn.
        let mut d = driver();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let drag = id(&d.machine, "ui.section.drag").expect("drag ident");
        let bundle = id(&d.machine, "ui.drag").expect("bundle ident");
        let rect = id(&d.machine, "ui.rect").expect("a non-view entity");
        let mut props = PropBuilder::new();
        props.set(
            drag,
            Value::box_(
                bundle,
                vec![Value::string("x".into()), Value::box_(rect, Vec::new())],
            ),
        );
        let tree = Value::box_(
            ids.ui_section,
            vec![props.into_map(), Value::list(Vec::new())],
        );
        let mut path = Vec::new();
        let mut out = Vec::new();
        let err = stamp_drag_walk(&d.machine, &ids, &tree, &mut path, &mut out)
            .expect_err("a non-view view slot fails the decode");
        assert!(
            err.contains("the view slot does not name a view"),
            "the decode names the slot: {err}"
        );
    }

    #[test]
    fn the_cyclic_embed_degrades_to_the_bordered_card() {
        // ADR-0104 decision 6: A embeds B embeds A must not overflow — the
        // ancestor walk degrades the cyclic embed to the bordered empty
        // card (the chrome tree alone, no nested plane), a diagnostic on
        // the log channel, the scene painting clean.
        let mut d = driver();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let label = id(&d.machine, "demo.board.label").expect("ident");
        let view = id(&d.machine, "ui.morph.view").expect("ident");
        let value = id(&d.machine, "ui.morph.value").expect("ident");
        let pos = id(&d.machine, "ui.morph.position").expect("ident");
        let size = id(&d.machine, "ui.morph.size").expect("ident");
        let parent = id(&d.machine, "ui.morph.parent").expect("ident");
        let point = id(&d.machine, "point").expect("ident");
        let size_head = id(&d.machine, "size").expect("ident");
        let b = |e: uuid::Uuid| Value::box_(e, Vec::new());
        let a = crate::ids::now_v7();
        let b_board = crate::ids::now_v7();
        let embed_ab = crate::ids::now_v7();
        let embed_ba = crate::ids::now_v7();
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        a,
                        label,
                        Value::string("cycle a".into()),
                    ),
                    (
                        crate::db::Op::Assert,
                        b_board,
                        label,
                        Value::string("cycle b".into()),
                    ),
                    // A presents B
                    (crate::db::Op::Assert, embed_ab, view, b(ids.ui_board)),
                    (
                        crate::db::Op::Assert,
                        embed_ab,
                        pos,
                        geometry(point, 20.0, 20.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        embed_ab,
                        size,
                        geometry(size_head, 160.0, 120.0),
                    ),
                    (crate::db::Op::Assert, embed_ab, parent, b(a)),
                    (crate::db::Op::Assert, embed_ab, value, b(b_board)),
                    // B embeds A — the cycle
                    (crate::db::Op::Assert, embed_ba, view, b(ids.ui_board)),
                    (
                        crate::db::Op::Assert,
                        embed_ba,
                        pos,
                        geometry(point, 30.0, 30.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        embed_ba,
                        size,
                        geometry(size_head, 100.0, 80.0),
                    ),
                    (crate::db::Op::Assert, embed_ba, parent, b(b_board)),
                    (crate::db::Op::Assert, embed_ba, value, b(a)),
                ],
                Value::string("the cycle rig".into()),
            )
            .expect("the rig seeds");
        present_board(&mut d, &ids, screen, a, "cycle rig navigate").expect("present");
        d.render().expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        assert!(comp.take_warnings().is_empty(), "the scene paints clean");
        let frame = d.frame_of[&embed_ba];
        let kids = comp.section(frame).expect("frame").children.clone();
        assert_eq!(kids.len(), 1, "the degradation: chrome tree only, no plane");
        assert!(
            d.machine
                .drain_emitted()
                .iter()
                .any(|l| l.contains("cycles") && l.contains("degraded")),
            "the diagnostic names the cycle"
        );
    }

    fn comp_nested_plane(d: &Driver, embed: uuid::Uuid) -> u64 {
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.section(d.frame_of[&embed]).expect("frame").children[0]
    }
    #[test]
    fn query_view_selects_through_the_default() {
        // The demo query morph's payoff shot (ADR-0060's follow-up): a
        // click on the graphics board's listing row selects the morph behind
        // it — the DEFAULT ui.screen.select head, no extra data — and the
        // inspector's pick line follows.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);

        let mut comp = Compositor::new();
        comp.apply_log(d.log());

        // The query morph's card, then its second row band ("alpha" — the
        // rows are the board's string-valued morphs in mint order: gallery,
        // alpha, beta; the card sits at (240, 136), so the world point
        // (290, 156) is local (50, 20), band [16, 32)).
        let qid = id(&d.machine, "demo.morph.graphics.query").expect("ident");
        let hit = comp.pointer_down(render::Point::new(290.0, 156.0));
        let section = hit.expect("the query card captures the press");
        assert_eq!(
            d.owners[&section], qid,
            "the press routed to the query morph"
        );
        comp.pointer_up(render::Point::new(290.0, 156.0));
        let evs = comp.take_events();
        let click = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the release inside the grab commits the click");
        d.deliver(click)
            .expect("delivery runs")
            .delivered_or_panic();
        d.render().expect("render");

        let sel_attr = id(&d.machine, "ui.screen.selected").expect("ident");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let sel = d
            .machine
            .checkout
            .attr_values(screen, sel_attr)
            .into_iter()
            .next()
            .expect("the row selected the morph behind it");
        assert_eq!(ref_of(&sel), seed.shape_a);
        assert_eq!(selected_of(&mut d), Some(seed.shape_a), "picked: alpha");
    }

    /// Descendant section nodes under a section id — the content probe for
    /// the values-gallery flip test (the one-line card carries none; the
    /// per-datom table carries one row section per datom).
    fn count_descendant_sections(comp: &Compositor, id: u64) -> usize {
        let mut n = 0;
        if let Some(s) = comp.section(id) {
            for c in &s.children {
                n += 1 + count_descendant_sections(comp, *c);
            }
        }
        n
    }

    #[test]
    fn values_gallery_select_flips_the_specimen() {
        // The three-way select (the values gallery, ADR-0065's stored-state
        // discipline): standard db.command buttons carrying complete
        // demo.view.set commands — a click re-points the specimen's
        // ui.morph.view, the flip stamped like any command, the re-render
        // walking the same value through its presentations.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);

        let way_in = id(&d.machine, "demo.morph.graphics.gallery.values").expect("ident");
        let specimen = id(&d.machine, "demo.morph.gallery.value.specimen").expect("ident");
        let entity_btn = id(&d.machine, "demo.morph.gallery.value.select.entity").expect("ident");
        let value_btn = id(&d.machine, "demo.morph.gallery.value.select.value").expect("ident");
        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        let entity_view = id(&d.machine, "db.entity").expect("ident");
        let value_view = id(&d.machine, "value").expect("ident");
        let view_of = |d: &Driver| -> uuid::Uuid {
            d.machine
                .checkout
                .attr_values(specimen, view_attr)
                .into_iter()
                .next()
                .map(|v| ref_of(&v))
                .expect("the specimen carries its view")
        };

        // Seeded at the universal view; the way in never touches it.
        assert_eq!(view_of(&d), value_view);
        let frame = d.frame_of[&way_in];
        click_frame(&mut d, frame);
        assert_eq!(
            view_of(&d),
            value_view,
            "navigation re-renders, never re-views"
        );

        // The entity select: the flip is the command's stamp, and the table
        // actually rendered — the query definition's datom rows (failure
        // containment would render the empty card, zero row sections).
        let frame = d.frame_of[&entity_btn];
        click_frame(&mut d, frame);
        assert_eq!(
            view_of(&d),
            entity_view,
            "the entity select re-pointed the view"
        );
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let rows = count_descendant_sections(&comp, d.frame_of[&specimen]);
        assert!(
            rows >= 3,
            "the datom table rendered under the flipped view ({rows})"
        );

        // Back to the source line: the one-line card, no row sections --
        // the wrapped bands ride one layout stack section (ADR-0079), a
        // single stack child of the view root where the datom table has a
        // row section per datom.
        let frame = d.frame_of[&value_btn];
        click_frame(&mut d, frame);
        assert_eq!(view_of(&d), value_view, "flipped back");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame_section = comp.section(d.frame_of[&specimen]).expect("the frame");
        let view_root = comp
            .section(frame_section.children[0])
            .expect("the view root");
        let stacks = view_root
            .children
            .iter()
            .filter(|c| comp.section(**c).is_some())
            .count();
        assert_eq!(
            stacks, 1,
            "the source read is one layout stack under the card, not a row table"
        );

        // The repro the gallery caught: clicking the mode the specimen is
        // already in must not net the view datom to absence (the commit
        // path sorts assert-first — the no-op suppression is the batch
        // clause's job, ADR-0059). The view survives, the frame with it.
        let frame = d.frame_of[&value_btn];
        click_frame(&mut d, frame);
        assert_eq!(
            view_of(&d),
            value_view,
            "the active mode's own click is a no-op"
        );
        assert!(
            d.frame_of.contains_key(&specimen),
            "the specimen's frame survives the no-op set"
        );
    }

    #[test]
    fn view_as_mounts_the_picker_and_the_row_click_repoints() {
        // ADR-0086's registry and picker at the driver, the pick amended by
        // ADR-0172: the chrome's view-as button mounts a picker for the
        // selection (the mode handoff riding), and a row click executes the
        // apply through the real delivery path — the pick re-points the
        // target's view at the clicked one, retracts the picker (the menu
        // closes), and selects the target again; the target's value stays.
        // (The glossary test carries the render, enumeration, and row-hit
        // half; the click's EXECUTION pins here — executes inside the long
        // headless ask decline silently, the WORKPLAN 7.30 instability, the
        // driver's delivery path the honest probe.)
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);

        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        let value_attr = id(&d.machine, "ui.morph.value").expect("ident");
        let mode_attr = id(&d.machine, "ui.screen.mode").expect("ident");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let picker_view = id(&d.machine, "demo.view.picker").expect("ident");
        let shape_view = id(&d.machine, "demo.shape").expect("ident");
        let value_view = id(&d.machine, "value").expect("ident");
        let select = id(&d.machine, "ui.screen.select").expect("ident");
        let schema_attr = id(&d.machine, "db.schema").expect("ident");
        let view_schema = id(&d.machine, "ui.view").expect("ident");
        let of_attr = id(&d.machine, "ui.view.of").expect("ident");
        let value_schema = id(&d.machine, "value").expect("ident");

        let view_of = |d: &Driver, e: uuid::Uuid| -> uuid::Uuid {
            d.machine
                .checkout
                .attr_values(e, view_attr)
                .into_iter()
                .next()
                .map(|v| ref_of(&v))
                .expect("the morph carries its view")
        };
        let value_raw = |d: &Driver, e: uuid::Uuid| -> Value {
            d.machine
                .checkout
                .attr_values(e, value_attr)
                .into_iter()
                .next()
                .expect("the morph carries a value")
        };
        let mode_is = |d: &mut Driver| -> bool {
            !d.machine.checkout.attr_values(screen, mode_attr).is_empty()
        };

        // The target: the graphics board's string-valued shape morph, select
        // mode on (the spring flow's arm — the palette acts on the selection
        // in either mode, but the click needs the ring's band only in select).
        let target = seed.shape_a;
        machinery_execute(
            &mut d.machine,
            Value::box_(
                select,
                vec![
                    Value::box_(screen, Vec::new()),
                    Value::box_(target, Vec::new()),
                ],
            ),
        )
        .expect("the select commits");
        d.render().expect("render");
        assert_eq!(selected_of(&mut d), Some(target), "the target selected");

        // View as: the view cell (the button retired into the cell, the
        // "view" tag — ADR-0149). The picker mounts on the presenting
        // screen, selected, browse returned (the handoff — the rows must
        // receive clicks), the target untouched.
        click_chrome(&mut d, &seed, "view");
        let picker_morph = selected_of(&mut d).expect("the picker is selected");
        assert_ne!(picker_morph, target, "a fresh picker morph");
        assert_eq!(view_of(&d, picker_morph), picker_view, "the picker view");
        assert!(!mode_is(&mut d), "the handoff returned to browse");
        assert_eq!(view_of(&d, target), shape_view, "the target untouched");
        let target_value = value_raw(&d, target);

        // The row click: for a string value the fitting rows are exactly the
        // value() declarers in EAVT entity order; value's band is the
        // count of fitting views ordered before it, past the 4-pixel pad.
        let view_ref = Value::box_(view_schema, Vec::new());
        let value_ref = Value::box_(value_schema, Vec::new());
        let mut rows: Vec<uuid::Uuid> = d
            .machine
            .checkout
            .entities_by_value(schema_attr, &view_ref)
            .into_iter()
            .filter(|v| {
                d.machine
                    .checkout
                    .attr_values(*v, of_attr)
                    .iter()
                    .any(|d| ref_of(d) == value_schema)
            })
            .collect();
        rows.sort();
        let idx = rows
            .iter()
            .position(|v| *v == value_view)
            .expect("value fits the string");
        let y = 4.0 + 14.0 * idx as f64 + 7.0;
        let frame = d.frame_of[&picker_morph];
        let delivered = d
            .deliver(&Event {
                section: frame,
                kind: EventKind::Click {
                    at: render::Point::new(100.0, y),
                    tag: None,
                },
            })
            .expect("delivery runs");
        delivered.delivered_or_panic();
        d.render().expect("render");

        // The pick: the target wears the chosen view in place, its value
        // untouched; the menu closed; the target selected again.
        assert_eq!(
            view_of(&d, target),
            value_view,
            "the target re-pointed at the picked view"
        );
        assert_eq!(
            value_raw(&d, target),
            target_value,
            "the target keeps its value"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(picker_morph, view_attr)
                .is_empty(),
            "the menu closed"
        );
        assert_eq!(
            selected_of(&mut d),
            Some(target),
            "the target is selected again"
        );
    }

    // ------------------------------------------------------------------
    // the slideshow deck (ADR-0155/0156/0157): the presenter's remote and
    // the deck editor drive the record through the real press/release/click
    // delivery path (compositor routing, captured tags, `ui.view.handle`).

    fn slideshow_slides(d: &Driver, deck: uuid::Uuid) -> Vec<Value> {
        let attr = id(&d.machine, "demo.slideshow.slides").expect("ident");
        let v = d
            .machine
            .checkout
            .attr_values(deck, attr)
            .into_iter()
            .next()
            .expect("the deck carries its slides");
        crate::emit::box_parts(&v).expect("a list is a box value").1
    }

    fn slideshow_cursor(d: &Driver, deck: uuid::Uuid) -> i64 {
        let attr = id(&d.machine, "demo.slideshow.cursor").expect("ident");
        let v = d
            .machine
            .checkout
            .attr_values(deck, attr)
            .into_iter()
            .next()
            .expect("the deck carries its cursor");
        crate::emit::int_of(&v, "the cursor").expect("an int")
    }

    fn presented_board(d: &Driver) -> uuid::Uuid {
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let attr = id(&d.machine, "ui.screen.board").expect("ident");
        let v = d
            .machine
            .checkout
            .attr_values(screen, attr)
            .into_iter()
            .next()
            .expect("the screen presents a board");
        crate::emit::ref_id(&v, "ui.screen.board").expect("a ref")
    }

    /// The committed transaction stamps so far — the "nothing committed"
    /// probe for the vetoed gestures (a command commits one stamped
    /// transaction, so a click that commits nothing adds no stamp).
    fn tx_stamps(d: &Driver) -> usize {
        let attr = id(&d.machine, "db.tx.command").expect("ident");
        d.machine.checkout.datoms(None, Some(attr), None).count()
    }

    /// Press and release a world-space point through the compositor and
    /// deliver every routed event in order — the real delivery path.
    fn click_world(d: &mut Driver, at: render::Point) {
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(at);
        comp.pointer_up(at);
        for ev in comp.take_events() {
            let _ = d.deliver(&ev);
        }
        d.render().expect("render");
    }

    #[test]
    fn slideshow_remote_next_prev_and_middle_through_the_delivery_path() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");

        // The seeded remote is a board morph on the deck's own board: bring
        // it to the screen layer by copying it (the presenter's route, and
        // the e2e route -- demo.morph.copy mounts on the presenting screen,
        // position converted across the flip plus the cascade offset).
        let nav = Value::box_(
            id(&d.machine, "ui.screen.navigate").expect("ident"),
            vec![
                Value::box_(screen, Vec::new()),
                Value::box_(seed.slideshow_board, Vec::new()),
                Value::map(im::OrdMap::new()),
            ],
        );
        machinery_execute(&mut d.machine, nav).expect("navigate commits");
        d.render().expect("render");
        let remote = crate::ids::now_v7();
        let copy = Value::box_(
            id(&d.machine, "demo.morph.copy").expect("ident"),
            vec![
                Value::box_(seed.slideshow_remote, Vec::new()),
                Value::box_(remote, Vec::new()),
            ],
        );
        machinery_execute(&mut d.machine, copy).expect("the copy commits");
        d.render().expect("render");
        let parent_attr = id(&d.machine, "ui.morph.parent").expect("ident");
        let parent = d
            .machine
            .checkout
            .attr_values(remote, parent_attr)
            .into_iter()
            .next()
            .expect("the copy carries its parent");
        assert_eq!(ref_of(&parent), screen, "the copy is screen-parented");
        let (px, py) = expect::morph_geometry(&d.machine, remote, "ui.morph.position");

        let slides = slideshow_slides(&d, seed.slideshow_deck);
        assert_eq!(slides.len(), 3, "the seeded deck has three boards");
        let next = render::Point::new(px + 122.0, py + 13.0);
        let prev = render::Point::new(px + 24.0, py + 13.0);
        let middle = render::Point::new(px + 73.0, py + 13.0);

        // the deck's own board is off-deck: next advances the screen and
        // the cursor together
        click_world(&mut d, next);
        assert_eq!(slideshow_cursor(&d, seed.slideshow_deck), 1);
        assert_eq!(presented_board(&d), ref_of(&slides[1]));
        click_world(&mut d, next);
        assert_eq!(slideshow_cursor(&d, seed.slideshow_deck), 2);
        assert_eq!(presented_board(&d), ref_of(&slides[2]));

        // end of deck: the disabled next commits nothing
        let before = tx_stamps(&d);
        click_world(&mut d, next);
        assert_eq!(tx_stamps(&d), before, "end-of-deck commits nothing");
        assert_eq!(presented_board(&d), ref_of(&slides[2]));

        // prev steps back, the cursor with it
        click_world(&mut d, prev);
        assert_eq!(slideshow_cursor(&d, seed.slideshow_deck), 1);
        assert_eq!(presented_board(&d), ref_of(&slides[1]));

        // on-deck: the middle band is a readout, not a control
        let before = tx_stamps(&d);
        click_world(&mut d, middle);
        assert_eq!(tx_stamps(&d), before, "the on-deck middle commits nothing");

        // wander off-deck (the chrome's home button), then the live middle
        // resumes to the cursor's slide
        click_chrome(&mut d, &seed, "home");
        assert_eq!(presented_board(&d), seed.board);
        click_world(&mut d, middle);
        assert_eq!(presented_board(&d), ref_of(&slides[1]));
        assert_eq!(slideshow_cursor(&d, seed.slideshow_deck), 1);

        // prev to the first slide, then the disabled prev commits nothing
        click_world(&mut d, prev);
        assert_eq!(slideshow_cursor(&d, seed.slideshow_deck), 0);
        let before = tx_stamps(&d);
        click_world(&mut d, prev);
        assert_eq!(tx_stamps(&d), before, "the first slide's prev is inert");
    }

    #[test]
    fn slideshow_editor_rows_point_the_cursor_without_navigating() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let nav = Value::box_(
            id(&d.machine, "ui.screen.navigate").expect("ident"),
            vec![
                Value::box_(screen, Vec::new()),
                Value::box_(seed.slideshow_board, Vec::new()),
                Value::map(im::OrdMap::new()),
            ],
        );
        machinery_execute(&mut d.machine, nav).expect("navigate commits");
        d.render().expect("render");

        let (ex, ey) =
            expect::morph_geometry(&d.machine, seed.slideshow_editor, "ui.morph.position");
        let (w, _) = expect::morph_geometry(&d.machine, seed.slideshow_editor, "ui.morph.size");
        let slides = slideshow_slides(&d, seed.slideshow_deck);

        // a row click points the cursor and leaves the screen on the editor
        click_world(
            &mut d,
            render::Point::new(ex + 60.0, ey + 30.0 + 24.0 * 2.0 + 12.0),
        );
        assert_eq!(slideshow_cursor(&d, seed.slideshow_deck), 2);
        assert_eq!(presented_board(&d), seed.slideshow_board);

        // the up control on the cursor's row moves it above the previous
        // slide; the cursor follows it, the screen still not navigated
        click_world(
            &mut d,
            render::Point::new(ex + w - 96.0 + 14.0, ey + 30.0 + 48.0 + 12.0),
        );
        assert_eq!(slideshow_cursor(&d, seed.slideshow_deck), 1);
        let moved = slideshow_slides(&d, seed.slideshow_deck);
        assert_eq!(ref_of(&moved[1]), ref_of(&slides[2]));
        assert_eq!(ref_of(&moved[0]), ref_of(&slides[0]));
        assert_eq!(presented_board(&d), seed.slideshow_board);

        // new mints a labeled board after the cursor
        let before = slideshow_slides(&d, seed.slideshow_deck).len();
        click_world(
            &mut d,
            render::Point::new(ex + w - 48.0 + 22.0, ey + 6.0 + 9.0),
        );
        let grown = slideshow_slides(&d, seed.slideshow_deck);
        assert_eq!(grown.len(), before + 1);
        assert_eq!(slideshow_cursor(&d, seed.slideshow_deck), 1);
        let fresh = ref_of(&grown[2]);
        let label = id(&d.machine, "demo.board.label").expect("ident");
        assert!(
            !d.machine.checkout.attr_values(fresh, label).is_empty(),
            "the minted board carries a provisional label"
        );

        // add mounts the picker; a row click adds a board and closes it
        click_world(
            &mut d,
            render::Point::new(ex + w - 96.0 + 22.0, ey + 6.0 + 9.0),
        );
        let picker = selected_of(&mut d).expect("the picker mounted selected");
        let (ppx, ppy) = expect::morph_geometry(&d.machine, picker, "ui.morph.position");
        let count = slideshow_slides(&d, seed.slideshow_deck).len();
        click_world(&mut d, render::Point::new(ppx + 100.0, ppy + 4.0 + 7.0));
        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        assert!(
            d.machine.checkout.attr_values(picker, view_attr).is_empty(),
            "the picker closed on the pick"
        );
        assert_eq!(
            slideshow_slides(&d, seed.slideshow_deck).len(),
            count + 1,
            "the picked board joined the deck"
        );
        assert_eq!(presented_board(&d), seed.slideshow_board);
    }

    // ------------------------------------------------------------------
    // the basic editors walk the workflow (ADR-0082): the driver-level
    // walkthrough split per behavior (ADR-0118) — select mode's create row
    // mounts a value editor and hands off to browse; the field types the
    // command box and enter saves it; edit morph opens db.entity.editor on
    // the new morph; the buffer edit re-points the view and labels it;
    // enter commits; and the morph renders as a button.

    /// The basic-editors tests' fixture: driver and demo seed, warm render.
    fn editors_fixture() -> (Driver, DemoSeed) {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        (d, seed)
    }

    /// The workflow's first gesture: select mode, then the create tier's
    /// new flow (ADR-0136) — the new button mounts a constructor menu morph
    /// (selected, the handoff returning browse), and the value row's click
    /// closes the menu and executes the constructor: the fresh editor
    /// mounts on the screen and is selected.
    fn create_value_editor(d: &mut Driver, seed: &DemoSeed) -> uuid::Uuid {
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        click_chrome_select_mode(d, seed);
        let mode_attr = id(&d.machine, "ui.screen.mode").expect("ident");
        assert!(
            !d.machine.checkout.attr_values(screen, mode_attr).is_empty(),
            "select mode on"
        );
        click_chrome(d, seed, "new");
        click_menu_row(d, 0);
        let editor_morph = selected_of(d).expect("the fresh editor is selected");
        assert_eq!(
            morph_view_of(d, editor_morph),
            id(&d.machine, "value.editor").expect("ident"),
            "the create mounts value.editor"
        );
        assert!(
            d.machine.checkout.attr_values(screen, mode_attr).is_empty(),
            "the create gesture is the enter-editing gesture: browse"
        );
        editor_morph
    }

    fn morph_view_of(d: &Driver, e: uuid::Uuid) -> uuid::Uuid {
        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        d.machine
            .checkout
            .attr_values(e, view_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("the morph carries its view")
    }

    fn buffer_of(d: &mut Driver, e: uuid::Uuid, attr: uuid::Uuid) -> String {
        d.machine
            .checkout
            .attr_values(e, attr)
            .into_iter()
            .next()
            .and_then(|v| v.resolve_string().map(|s| s.to_string()).ok())
            .expect("the editor carries a buffer")
    }

    /// Replace the whole buffer: press past the text (the caret clamps to
    /// the length), drag left to the start, type the replacement.
    fn replace_buffer(d: &mut Driver, frame: u64, text: &str) {
        d.deliver(&Event {
            section: frame,
            kind: EventKind::PointerDown(render::Point::new(9999.0, 4.0)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.deliver(&Event {
            section: frame,
            kind: EventKind::PointerMove(render::Point::new(0.0, 4.0)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        for c in text.chars() {
            let key = c.to_string();
            d.deliver(&Event {
                section: frame,
                kind: EventKind::Key {
                    text: key,
                    mods: Vec::new(),
                },
            })
            .expect("delivery runs")
            .delivered_or_panic();
        }
        d.deliver(&Event {
            section: frame,
            kind: EventKind::Key {
                text: "enter".into(),
                mods: Vec::new(),
            },
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.render().expect("render");
    }

    #[test]
    fn the_create_gesture_mounts_a_value_editor_and_hands_off_to_browse() {
        let (mut d, seed) = editors_fixture();
        create_value_editor(&mut d, &seed);
    }

    #[test]
    fn the_new_button_mounts_a_menu_and_the_row_click_executes_and_closes() {
        // ADR-0136: the menu is a regular morph. The button is just a
        // button — a second click mounts a second menu (selected, cascaded)
        // and the first stands; a row click closes the picked menu (the
        // stamped morph close) and executes the constructor — selection
        // lands on the product, browse stands.
        let (mut d, seed) = editors_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let picker_view = id(&d.machine, "demo.create.picker").expect("ident");
        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        let mode_attr = id(&d.machine, "ui.screen.mode").expect("ident");
        click_chrome_select_mode(&mut d, &seed);
        // the first menu: mounted selected, the handoff returned browse
        let menu1 = mount_new_menu(&mut d, &seed);
        assert_eq!(
            morph_view_of(&d, menu1),
            picker_view,
            "the menu presents the constructor picker"
        );
        assert!(
            d.machine.checkout.attr_values(screen, mode_attr).is_empty(),
            "the mount handed off to browse"
        );
        // the button is just a button: a second click mounts a second menu,
        // selected — the first one stands
        let menu2 = mount_new_menu(&mut d, &seed);
        assert_ne!(menu1, menu2, "two menus coexist");
        // picking closes only the picked menu; the entity row's constructor
        // runs and selects the product
        click_menu_row(&mut d, 1);
        assert!(
            d.machine.checkout.attr_values(menu2, view_attr).is_empty(),
            "the picked menu closed"
        );
        assert!(
            !d.machine.checkout.attr_values(menu1, view_attr).is_empty(),
            "the unpicked menu stands"
        );
        let editor = selected_of(&mut d).expect("the create selected the product");
        assert_eq!(
            morph_view_of(&d, editor),
            id(&d.machine, "db.entity.editor").expect("ident"),
            "the entity row's constructor ran"
        );
        assert!(
            d.machine.checkout.attr_values(screen, mode_attr).is_empty(),
            "browse stands after the create"
        );
    }

    #[test]
    fn the_command_editor_edits_label_and_style_through_the_pane() {
        // ADR-0144/0145/0146 end to end through the real delivery path:
        // select the graphics board's db.command morph, and the pane's
        // extension — the view's own editor section — takes the style row's
        // tagged click (the dispatch's fallback clause, the walk applying
        // the view's inspector_handle, the declaration-guarded set command
        // committing) and the label field's stage/type/enter flow (the
        // catch-all routing the untagged click and the keys, the submit
        // landing the label and ending the session).
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_graphics(&mut d, &seed);
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        // the graphics board's toggle button — an anonymous demo entry
        // (ADR-0058's stable pinned ids; no ident to resolve by)
        let toggle = uuid::Uuid::parse_str("01a2336d-b912-72f5-8d2e-01e6d0084e5b")
            .expect("the toggle morph id");
        let style_attr = id(&d.machine, "db.command.button_style").expect("attr");
        let label_attr = id(&d.machine, "db.command.label").expect("attr");
        let buffer_attr = id(&d.machine, "db.command.edit_buffer").expect("attr");
        let mini = id(&d.machine, "ui.button.mini").expect("preset");

        // select mode stands (the attr transacted directly — the palette's
        // click path is the policy test's job), the press on the toggle
        // morph's frame is the machinery's select
        let select = id(&d.machine, "ui.screen.mode.select").expect("ident");
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    ids.screen_mode,
                    Value::box_(select, Vec::new()),
                )],
                Value::string("test: select mode".into()),
            )
            .expect("the mode set");
        d.render().expect("render");
        let toggle_frame = d.frame_of[&toggle];
        let delivered = d
            .deliver(&Event {
                section: toggle_frame,
                kind: EventKind::PointerDown(render::Point::new(10.0, 10.0)),
            })
            .expect("delivery runs");
        delivered.delivered_or_panic();
        assert_eq!(selected_of(&mut d), Some(toggle), "the press selected");
        d.render().expect("render");

        // The label field FIRST — through the compositor's real path, while
        // nothing holds focus: the field grabs the press (it captures
        // pointer.down but no click — the grab posture), the release commits
        // an untagged press, the pane's handle focuses itself, and only
        // then do keys route. This is the regression pin for the focus
        // send: a pane that focuses only on tagged clicks stages the
        // buffer and still drops every keystroke here.
        let mut comp = Compositor::new();
        // the full accumulated log (a warm driver's render returns deltas);
        // the focus deltas apply below, after the press's render
        comp.apply_log(d.log());
        let field_at = render::Point::new(336.0 + 120.0, 8.0 + 238.0);
        let hit = comp.pointer_down(field_at);
        assert!(hit.is_some(), "the field grabs the press");
        comp.pointer_up(field_at);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        let staged = d
            .machine
            .checkout
            .attr_values(toggle, buffer_attr)
            .into_iter()
            .next()
            .expect("the field press staged the session");
        // the buffer starts at the effective label, the caret clamped to
        // its end (the x 120 press measures past the text), the anchor with
        // it: ["toggle", 6, 6]
        assert_eq!(
            staged,
            Value::list(vec![
                Value::string("toggle".into()),
                Value::int(6),
                Value::int(6),
            ]),
            "the staged triple"
        );
        // the focus rode the render (SetFocus in the deltas): applying
        // them, the compositor holds the chrome frame's election and the
        // key routes -- the pane's own press-to-focus, the value.editor
        // posture
        comp.apply_log(&d.render().expect("render after the stage"));
        comp.key("s", &[]);
        let keys = comp.take_events();
        assert!(
            !keys.is_empty(),
            "the pane holds focus after the untagged field click: the key routes"
        );
        for ev in keys {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        comp.key("enter", &[]);
        let keys = comp.take_events();
        assert!(!keys.is_empty(), "focus stands for the submit");
        for ev in keys {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        d.render().expect("render");
        let label = d
            .machine
            .checkout
            .attr_values(toggle, label_attr)
            .into_iter()
            .next()
            .and_then(|v| match &*v.0 {
                ValueData::String(s) => Some(s.clone()),
                _ => None,
            })
            .expect("the submit landed the label");
        assert_eq!(label, "toggles", "the typed buffer committed");
        assert!(
            d.machine
                .checkout
                .attr_values(toggle, buffer_attr)
                .is_empty(),
            "the session ended on commit"
        );

        // the style row: the tagged click no pane clause claimed rides the
        // fallback (frame-local y 280 = the extension's first row band,
        // the mount origin 208 + the row's y 64 band, ADR-0148's origin);
        // the roster's first member is ui.button.mini
        let chrome = d.frame_of[&seed.inspector];
        let delivered = d
            .deliver(&Event {
                section: chrome,
                kind: EventKind::Click {
                    at: render::Point::new(60.0, 280.0),
                    tag: Some("ui.button.mini".into()),
                },
            })
            .expect("delivery runs");
        delivered.delivered_or_panic();
        d.render().expect("render");
        let style = d
            .machine
            .checkout
            .attr_values(toggle, style_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("the style pick wrote the param");
        assert_eq!(
            style, mini,
            "the row the click names is the preset it writes"
        );
    }

    #[test]
    fn the_cell_tier_walks_history_and_opens_the_editors() {
        // ADR-0147/0148/0149/0150 through the real delivery path: the
        // board cell's click mounts the history menu (the "history" tag,
        // the open command's handoff riding), a past row's click navigates
        // and closes the menu in one stamped transaction (the pick — the
        // move riding the close), and the value and view cells' clicks
        // mount the value's editor and the view-as picker over a
        // selection. The synthetic tagged clicks are the dispatch's
        // contract (the paint side pinned by put_clicks and the in-language
        // tests); the delivery path here is the driver's.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("warm render");
        navigate_to_text(&mut d, &seed);
        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let presented = |d: &Driver| -> uuid::Uuid {
            let b = d
                .machine
                .checkout
                .attr_values(screen, id(&d.machine, "ui.screen.board").expect("ident"))
                .into_iter()
                .next()
                .expect("presenting");
            ref_of(&b)
        };
        let mode_stands = |d: &mut Driver| -> bool {
            !d.machine
                .checkout
                .attr_values(screen, id(&d.machine, "ui.screen.mode").expect("ident"))
                .is_empty()
        };

        // ---- the board cell → the history menu → the pick ---------------
        click_chrome(&mut d, &seed, "history");
        let menu = selected_of(&mut d).expect("the menu mounted selected");
        assert_eq!(
            morph_view_of(&d, menu),
            id(&d.machine, "demo.history.picker").expect("ident"),
            "the history menu"
        );
        assert!(!mode_stands(&mut d), "the handoff returned to browse");
        assert_eq!(presented(&d), seed.text_board, "presenting text");
        // row 0 is the boot board: the pick navigates home and closes the
        // menu — one stamped transaction (the move riding the close)
        click_menu_row(&mut d, 0);
        assert_eq!(presented(&d), seed.board, "the pick navigated home");
        assert!(
            d.machine.checkout.attr_values(menu, view_attr).is_empty(),
            "the menu closed in the same transaction"
        );
        assert_eq!(selected_of(&mut d), None, "the menu's selection went too");

        // ---- the value cell → the value's editor -------------------------
        // select the graphics board's shape (a plain string value): the
        // "value" tag mounts value.editor OVER THE SELECTION — the subject
        // rule, the editor's value slot carrying the selection
        let (mut d, seed, _ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        press_select_shape_a(&mut d, &seed);
        click_chrome(&mut d, &seed, "value");
        let editor = selected_of(&mut d).expect("the editor mounted selected");
        assert_eq!(
            morph_view_of(&d, editor),
            id(&d.machine, "value.editor").expect("ident"),
            "the value branch: the standard value editor"
        );
        let subject = d
            .machine
            .checkout
            .attr_values(editor, id(&d.machine, "ui.morph.value").expect("ident"))
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("the editor names its subject");
        assert_eq!(subject, seed.shape_a, "the subject rule: the selection");
        assert!(!mode_stands(&mut d), "the handoff rode the mount");

        // ---- the view cell → the view-as picker --------------------------
        click_chrome(&mut d, &seed, "view");
        let picker = selected_of(&mut d).expect("the picker mounted selected");
        assert_eq!(
            morph_view_of(&d, picker),
            id(&d.machine, "demo.view.picker").expect("ident"),
            "the view cell rides demo.morph.view.as unchanged"
        );
    }

    #[test]
    fn the_bitmap_constructor_opens_the_form_types_and_the_submit_mints_the_document() {
        // ADR-0138: the registry's third flow through the real delivery
        // path — the menu's bitmap row mounts the form (selected, browse),
        // the fields take the typed keys, and the create button's click
        // executes the commit: the form morph transforms in place into the
        // pixel editor of the minted bitmap.
        let (mut d, seed) = editors_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let mode_attr = id(&d.machine, "ui.screen.mode").expect("ident");
        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        let form_view = id(&d.machine, "demo.form.bitmap").expect("ident");
        let bitmap_editor = id(&d.machine, "demo.editor.bitmap").expect("ident");
        let width_attr = id(&d.machine, "demo.form.bitmap.width").expect("ident");
        let size_attr = id(&d.machine, "bitmap.size").expect("ident");
        let encoding_attr = id(&d.machine, "bitmap.encoding").expect("ident");
        let data_attr = id(&d.machine, "bitmap.data").expect("ident");

        click_chrome_select_mode(&mut d, &seed);
        let menu = mount_new_menu(&mut d, &seed);
        // row 2: the bitmap flow (id order — value, db.entity, bitmap)
        click_menu_row(&mut d, 2);
        assert!(
            d.machine.checkout.attr_values(menu, view_attr).is_empty(),
            "the pick closed the menu"
        );
        let form = selected_of(&mut d).expect("the form mounted selected");
        assert_eq!(
            morph_view_of(&d, form),
            form_view,
            "the form presents the new-document view"
        );
        assert!(
            d.machine.checkout.attr_values(screen, mode_attr).is_empty(),
            "the mount handoff returned browse"
        );

        let frame = d.frame_of[&form];
        // width: the default's select-all reading — "4" replaces "32"
        d.deliver(&Event {
            section: frame,
            kind: EventKind::Key {
                text: "4".into(),
                mods: Vec::new(),
            },
        })
        .expect("delivery runs")
        .delivered_or_panic();
        let width = d
            .machine
            .checkout
            .attr_values(form, width_attr)
            .into_iter()
            .next()
            .and_then(|v| match &*v.0 {
                ValueData::Box { items, .. } if !items.is_empty() => {
                    items[0].resolve_string().ok().map(|s| s.to_string())
                }
                _ => None,
            })
            .expect("the width buffer stored");
        assert_eq!(width, "4", "the typed key replaced the suggestion");
        // height: press past the text (the caret clamps), drag left to the
        // start, type the replacement
        for ev in [
            EventKind::PointerDown(render::Point::new(9999.0, 36.0)),
            EventKind::PointerMove(render::Point::new(68.0, 36.0)),
        ] {
            d.deliver(&Event {
                section: frame,
                kind: ev,
            })
            .expect("delivery runs")
            .delivered_or_panic();
        }
        for c in ["6", "4"] {
            d.deliver(&Event {
                section: frame,
                kind: EventKind::Key {
                    text: c.into(),
                    mods: Vec::new(),
                },
            })
            .expect("delivery runs")
            .delivered_or_panic();
        }
        // the create button: one stamped transaction mints the bitmap and
        // transforms the form in place
        d.deliver(&Event {
            section: frame,
            kind: EventKind::Click {
                at: render::Point::new(60.0, 88.0),
                tag: Some("create".into()),
            },
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(
            morph_view_of(&d, form),
            bitmap_editor,
            "the submit transformed the form into the product's editor"
        );
        let value_attr = id(&d.machine, "ui.morph.value").expect("ident");
        let bmp = d
            .machine
            .checkout
            .attr_values(form, value_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("the editor presents the minted bitmap");
        let size = d
            .machine
            .checkout
            .attr_values(bmp, size_attr)
            .into_iter()
            .next()
            .expect("the bitmap's size");
        let ValueData::Box { id: head, items } = &*size.0 else {
            panic!("the size is a box")
        };
        assert_eq!(*head, id(&d.machine, "bitmap.size").expect("ident"));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].resolve_int().ok(), Some(4), "the typed width");
        assert_eq!(items[1].resolve_int().ok(), Some(64), "the typed height");
        let encoding = d
            .machine
            .checkout
            .attr_values(bmp, encoding_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("the bitmap's encoding");
        assert_eq!(
            encoding,
            id(&d.machine, "bitmap.encoding.mono1").expect("ident"),
            "the untouched encoding submits the default"
        );
        let data = d
            .machine
            .checkout
            .attr_values(bmp, data_attr)
            .into_iter()
            .next()
            .and_then(|v| v.resolve_bytes().ok().map(|b| b.to_vec()))
            .expect("the bitmap's blank data");
        assert_eq!(data.len(), 64, "stride 1 byte x 64 rows of zero");
        assert!(data.iter().all(|b| *b == 0), "a blank document");
        assert_eq!(selected_of(&mut d), Some(form), "the product is selected");
        assert!(
            d.machine.checkout.attr_values(screen, mode_attr).is_empty(),
            "browse stands after the create"
        );
    }

    #[test]
    fn the_bitmap_form_records_an_invalid_submit_and_cancel_closes_the_form() {
        // The no-veto rule at the driver: "x" in the width field and the
        // create click record the error (the frame grows the band), the
        // form standing; the fix through the same delivery path submits —
        // and a second form's cancel click closes it like any morph.
        let (mut d, seed) = editors_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        let form_view = id(&d.machine, "demo.form.bitmap").expect("ident");
        let bitmap_editor = id(&d.machine, "demo.editor.bitmap").expect("ident");
        let size_attr = id(&d.machine, "ui.morph.size").expect("ident");
        let error_attr = id(&d.machine, "demo.form.bitmap.error").expect("ident");

        click_chrome_select_mode(&mut d, &seed);
        let menu = mount_new_menu(&mut d, &seed);
        click_menu_row(&mut d, 2);
        let form = selected_of(&mut d).expect("the form mounted selected");
        let frame = d.frame_of[&form];
        d.deliver(&Event {
            section: frame,
            kind: EventKind::Key {
                text: "x".into(),
                mods: Vec::new(),
            },
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.deliver(&Event {
            section: frame,
            kind: EventKind::Click {
                at: render::Point::new(60.0, 88.0),
                tag: Some("create".into()),
            },
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(morph_view_of(&d, form), form_view, "the form stands");
        assert!(
            d.machine
                .checkout
                .attr_values(form, error_attr)
                .into_iter()
                .next()
                .is_some(),
            "the failure is recorded state"
        );
        let grown = d
            .machine
            .checkout
            .attr_values(form, size_attr)
            .into_iter()
            .next()
            .expect("the frame grew the error band");
        let ValueData::Box { items, .. } = &*grown.0 else {
            panic!("the size is a box")
        };
        assert_eq!(
            items[1].resolve_float().ok(),
            Some(124.0),
            "base 104 plus the band"
        );

        // fixed: select-all the width field, type the replacement, submit
        for ev in [
            EventKind::PointerDown(render::Point::new(9999.0, 14.0)),
            EventKind::PointerMove(render::Point::new(68.0, 14.0)),
        ] {
            d.deliver(&Event {
                section: frame,
                kind: ev,
            })
            .expect("delivery runs")
            .delivered_or_panic();
        }
        d.deliver(&Event {
            section: frame,
            kind: EventKind::Key {
                text: "8".into(),
                mods: Vec::new(),
            },
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.deliver(&Event {
            section: frame,
            kind: EventKind::Click {
                at: render::Point::new(60.0, 88.0),
                tag: Some("create".into()),
            },
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(
            morph_view_of(&d, form),
            bitmap_editor,
            "the fixed submit transformed"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(form, error_attr)
                .into_iter()
                .next()
                .is_none(),
            "the standing error retracted"
        );

        // a second form's cancel click closes it like any morph
        let menu2 = mount_new_menu(&mut d, &seed);
        click_menu_row(&mut d, 2);
        let form2 = selected_of(&mut d).expect("the second form mounted selected");
        let frame2 = d.frame_of[&form2];
        d.deliver(&Event {
            section: frame2,
            kind: EventKind::Click {
                at: render::Point::new(30.0, 88.0),
                tag: Some("cancel".into()),
            },
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.render().expect("render");
        assert!(
            d.machine.checkout.attr_values(form2, view_attr).is_empty(),
            "the cancel retracted the form"
        );
        assert_eq!(
            morph_view_of(&d, form),
            bitmap_editor,
            "the first form's product untouched"
        );
    }

    #[test]
    fn the_value_editor_types_the_command_box_and_enter_saves_it() {
        let (mut d, seed) = editors_fixture();
        let editor_morph = create_value_editor(&mut d, &seed);

        // Type the command box into the derived "[]" and save.
        let frame = d.frame_of[&editor_morph];
        replace_buffer(&mut d, frame, "ui.screen.navigate(demo.board(), {})");
        let navigate = id(&d.machine, "ui.screen.navigate").expect("ident");
        let board = id(&d.machine, "demo.board").expect("ident");
        let value_attr = id(&d.machine, "ui.morph.value").expect("ident");
        let val = d
            .machine
            .checkout
            .attr_values(editor_morph, value_attr)
            .into_iter()
            .next()
            .expect("the value saved");
        let ValueData::Box { id: head, items } = &*val.0 else {
            panic!("the value is the command box, got {val:?}")
        };
        assert_eq!(*head, navigate);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].ref_id(), Some(board));
        let buffer_attr = id(&d.machine, "value.editor.buffer").expect("ident");
        assert_eq!(
            buffer_of(&mut d, editor_morph, buffer_attr),
            "ui.screen.navigate(demo.board(), {})",
            "the buffer canonicalized"
        );
    }

    #[test]
    fn the_entity_editor_edits_rows_saves_through_the_bar_and_the_subject_re_renders() {
        let (mut d, seed) = editors_fixture();
        let editor_morph = create_value_editor(&mut d, &seed);
        let entity_editor = id(&d.machine, "db.entity.editor").expect("ident");
        let command_view = id(&d.machine, "db.command").expect("ident");
        let view_attr = id(&d.machine, "ui.morph.view").expect("ident");
        let label_attr = id(&d.machine, "db.command.label").expect("ident");

        // Back to select; "edit morph" (the grown label and tag, x 12-124,
        // y 182-200 — ADR-0149's re-key) mounts
        // db.entity.editor on the still-selected morph and hands off again.
        click_chrome_select_mode(&mut d, &seed);
        click_chrome(&mut d, &seed, "edit morph");
        let ed = selected_of(&mut d).expect("the entity editor is selected");
        assert_eq!(morph_view_of(&d, ed), entity_editor);
        let subject = d
            .machine
            .checkout
            .attr_values(ed, id(&d.machine, "ui.morph.value").expect("ident"))
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("the editor names its subject");
        assert_eq!(subject, editor_morph);
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        assert!(
            d.machine
                .checkout
                .attr_values(screen, id(&d.machine, "ui.screen.mode").expect("ident"))
                .is_empty(),
            "the second handoff"
        );

        // The derived rows spell the subject's datoms; re-point the view by
        // editing the ui.morph.view row -- select-all within the band (the
        // press past the text clamps the caret, the drag takes it to the
        // start), type the replacement -- then commit through the bar's
        // save button, the row model's save gesture.
        let ed_frame = d.frame_of[&ed];
        let (_, h_ed) = editor_size(&d, ed);
        // the view row's band: the derivation walks the subject's datoms in
        // EAVT order -- the same walk, driver-side
        let view_band = {
            let datoms: Vec<Datom> = d.machine.view.datoms(Some(subject), None, None).collect();
            datoms
                .iter()
                .position(|dt| dt.attribute == view_attr)
                .expect("the subject carries its view datom")
        };
        let row_y = 20.0 + (view_band as f64) * 20.0 + 10.0;
        d.deliver(&Event {
            section: ed_frame,
            kind: EventKind::PointerDown(render::Point::new(9999.0, row_y)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        d.deliver(&Event {
            section: ed_frame,
            kind: EventKind::PointerMove(render::Point::new(0.0, row_y)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        for c in "ui.morph.view(db.command())".chars() {
            let key = c.to_string();
            d.deliver(&Event {
                section: ed_frame,
                kind: EventKind::Key {
                    text: key,
                    mods: Vec::new(),
                },
            })
            .expect("delivery runs")
            .delivered_or_panic();
        }

        // the label: the bar's ADD appends a blank row and focuses it; type
        // the attr, then the bar's SAVE commits -- the bar dispatches by tag
        // now (ADR-0126/0127), the retargeted click carrying the pressed
        // button's tag
        let click_bar = |d: &mut Driver, tag: &str| {
            d.deliver(&Event {
                section: ed_frame,
                kind: EventKind::Click {
                    at: render::Point::new(0.0, 0.0),
                    tag: Some(tag.to_string()),
                },
            })
            .expect("delivery runs")
            .delivered_or_panic();
            d.render().expect("render");
        };
        click_bar(&mut d, "add");
        for c in "db.command.label(\"Home\")".chars() {
            let key = c.to_string();
            d.deliver(&Event {
                section: ed_frame,
                kind: EventKind::Key {
                    text: key,
                    mods: Vec::new(),
                },
            })
            .expect("delivery runs")
            .delivered_or_panic();
        }
        // the bar's SAVE commits the set-replace
        click_bar(&mut d, "save");
        assert_eq!(
            morph_view_of(&d, editor_morph),
            command_view,
            "the entity editor re-pointed the subject's view",
        );
        let label = d
            .machine
            .checkout
            .attr_values(editor_morph, label_attr)
            .into_iter()
            .next()
            .and_then(|v| v.resolve_string().map(|s| s.to_string()).ok())
            .expect("the label attr asserted");
        assert_eq!(label, "Home");

        // The subject renders as a button under the flipped view: the frame
        // survives (containment would drop it) and the value is untouched.
        d.render().expect("the button re-renders");
        assert!(
            d.frame_of.contains_key(&editor_morph),
            "the button's frame stands"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(
                    editor_morph,
                    id(&d.machine, "ui.morph.value").expect("ident")
                )
                .into_iter()
                .next()
                .is_some(),
            "the untouched rule: the value datom survived"
        );
    }

    // ------------------------------------------------------------------
    // the web REPL (ADR-0062): the driver's stamp-observed boundary

    fn type_keys(d: &mut Driver, frame: u64, keys: &[&str]) {
        for k in keys {
            d.deliver(&Event {
                section: frame,
                kind: EventKind::Key {
                    text: k.to_string(),
                    mods: Vec::new(),
                },
            })
            .expect("delivery runs")
            .delivered_or_panic();
        }
    }

    /// The session's transcript: (entity, seq, kind, value) per entry, in
    /// seq order — the view's read pipeline, driver-side.
    fn repl_entries(m: &Machine, session: uuid::Uuid) -> Vec<(uuid::Uuid, i64, uuid::Uuid, Value)> {
        let (sess, seq, kind, value) = (
            id(m, "repl.entry.session").expect("ident"),
            id(m, "repl.entry.seq").expect("ident"),
            id(m, "repl.entry.kind").expect("ident"),
            id(m, "repl.entry.value").expect("ident"),
        );
        let r = Value::box_(session, Vec::new());
        let mut out: Vec<(uuid::Uuid, i64, uuid::Uuid, Value)> = m
            .checkout
            .entities_by_value(sess, &r)
            .into_iter()
            .map(|e| {
                let sq = m
                    .checkout
                    .attr_values(e, seq)
                    .into_iter()
                    .next()
                    .and_then(|v| v.resolve_int().ok())
                    .unwrap_or(-1);
                let k = m
                    .checkout
                    .attr_values(e, kind)
                    .into_iter()
                    .next()
                    .map(|v| ref_of(&v))
                    .unwrap_or_else(uuid::Uuid::nil);
                let v = m
                    .checkout
                    .attr_values(e, value)
                    .into_iter()
                    .next()
                    .expect("the entry carries a value");
                (e, sq, k, v)
            })
            .collect();
        out.sort_by_key(|(_, sq, _, _)| *sq);
        out
    }

    fn one_string(m: &Machine, e: uuid::Uuid, attr: &str) -> String {
        m.checkout
            .attr_values(e, id(m, attr).expect("ident"))
            .into_iter()
            .next()
            .and_then(|v| v.resolve_string().ok().map(|s| s.to_string()))
            .expect("the attr carries a string")
    }

    fn env_of(m: &Machine, session: uuid::Uuid) -> im::OrdMap<Value, Option<Value>> {
        m.checkout
            .attr_values(session, id(m, "repl.session.env").expect("ident"))
            .into_iter()
            .next()
            .map(|v| match &*v.0 {
                ValueData::Map(xs) => xs.clone(),
                _ => panic!("the env is a map"),
            })
            .expect("the session carries an env")
    }

    fn counter_of(m: &Machine, session: uuid::Uuid) -> i64 {
        m.checkout
            .attr_values(session, id(m, "repl.session.seq").expect("ident"))
            .into_iter()
            .next()
            .and_then(|v| v.resolve_int().ok())
            .expect("the session carries a counter")
    }

    #[test]
    fn repl_types_enters_and_walks_solutions() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("render");
        navigate_to_repl(&mut d, &seed);
        let frame = d.frame_of[&seed.repl];
        let session = seed.repl_session;

        // "5 + 3" + enter: the input entry, the ok() status; the buffer
        // cleared, the counter advanced, the env untouched (no bindings).
        type_keys(&mut d, frame, &["5", " ", "+", " ", "3", "enter"]);
        assert_eq!(one_string(&d.machine, session, "repl.session.input"), "");
        let entries = repl_entries(&d.machine, session);
        assert_eq!(entries.len(), 2, "input + ok(): {entries:?}");
        let (input_id, in_seq, in_kind, in_value) = &entries[0];
        assert_eq!(*in_seq, 1);
        assert_eq!(*in_kind, id(&d.machine, "repl.entry.input").unwrap());
        assert_eq!(in_value.resolve_string().unwrap(), "5 + 3");
        let (_, ok_seq, ok_kind, ok_value) = &entries[1];
        assert_eq!(*ok_seq, 2);
        assert_eq!(*ok_kind, id(&d.machine, "repl.entry.output").unwrap());
        assert_eq!(ref_of(ok_value), id(&d.machine, "ok").unwrap(), "ok()");
        assert_eq!(counter_of(&d.machine, session), 2);
        assert!(env_of(&d.machine, session).is_empty());

        // The stamps: the input entry's transaction named the submit; the
        // result transaction named the boundary evaluation.
        let stamps: Vec<Value> = d
            .machine
            .checkout
            .datoms(None, Some(crate::idents::DB_TX_COMMAND), None)
            .map(|d| d.value)
            .collect();
        assert!(stamps.iter().any(|s| match &*s.0 {
            ValueData::Box { id: head, items } => {
                *head == id(&d.machine, "repl.session.submit").unwrap()
                    && items.len() == 3
                    && ref_of(&items[1]) == *input_id
            }
            _ => false,
        }));
        assert!(stamps.iter().any(|s| match &*s.0 {
            ValueData::Box { id: head, items } => {
                *head == id(&d.machine, "repl.session.eval").unwrap()
                    && items.len() == 2
                    && ref_of(&items[0]) == session
                    && ref_of(&items[1]) == *input_id
            }
            _ => false,
        }));

        // Enter-again: the parked stream exhausts — the fail() line.
        type_keys(&mut d, frame, &["enter"]);
        let entries = repl_entries(&d.machine, session);
        assert_eq!(entries.len(), 3);
        let (_, f_seq, f_kind, f_value) = &entries[2];
        assert_eq!(*f_seq, 3);
        assert_eq!(*f_kind, id(&d.machine, "repl.entry.output").unwrap());
        assert_eq!(ref_of(f_value), id(&d.machine, "fail").unwrap(), "fail()");
        assert_eq!(counter_of(&d.machine, session), 3);
    }

    #[test]
    fn repl_seeds_the_env_from_accepted_solutions() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("render");
        navigate_to_repl(&mut d, &seed);
        let frame = d.frame_of[&seed.repl];
        let session = seed.repl_session;

        // A binding solution: its bindings are the entry and the env.
        type_keys(&mut d, frame, &["X", " ", "=", " ", "4", "1", "enter"]);
        let entries = repl_entries(&d.machine, session);
        assert_eq!(entries.len(), 2);
        let ValueData::Map(bs) = &*entries[1].3.0 else {
            panic!("the solution entry is a bindings map")
        };
        let x = Value::string("X".to_string());
        assert_eq!(bs.get(&x), Some(&Some(Value::int(41))));
        let env = env_of(&d.machine, session);
        assert_eq!(env.get(&x), Some(&Some(Value::int(41))));

        // A goal over the seeded name: the env unifies into it, the seeded
        // binding is reported with the solution (the var is a top-level
        // variable of this goal too), and the env is unchanged — the merge
        // produces no moves.
        type_keys(&mut d, frame, &["X", " ", "+", " ", "1", "enter"]);
        let entries = repl_entries(&d.machine, session);
        assert_eq!(entries.len(), 4);
        let ValueData::Map(bs2) = &*entries[3].3.0 else {
            panic!("the seeded step's entry is a bindings map")
        };
        assert_eq!(bs2.get(&x), Some(&Some(Value::int(41))));
        assert_eq!(
            env_of(&d.machine, session).get(&x),
            Some(&Some(Value::int(41)))
        );
    }

    #[test]
    fn repl_walks_a_multi_solution_goal_across_enters() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("render");
        navigate_to_repl(&mut d, &seed);
        let frame = d.frame_of[&seed.repl];
        let session = seed.repl_session;

        type_keys(
            &mut d,
            frame,
            &[
                "r", "a", "n", "g", "e", ".", "t", "o", "(", "x", ",", " ", "1", ",", " ", "3",
                ")", "enter",
            ],
        );
        // One solution per enter (the half-open range yields x = 1, 2);
        // the parked stream answers the next gestures, then exhausts.
        for expected in [1, 2] {
            let entries = repl_entries(&d.machine, session);
            let last = entries.last().expect("the step's entry");
            let ValueData::Map(bs) = &*last.3.0 else {
                panic!("the solution entry is a bindings map")
            };
            assert_eq!(
                bs.get(&Value::string("x".to_string())),
                Some(&Some(Value::int(expected))),
                "enter {expected}"
            );
            type_keys(&mut d, frame, &["enter"]);
        }
        let entries = repl_entries(&d.machine, session);
        assert_eq!(entries.len(), 4, "input + sol + sol + fail");
        assert_eq!(ref_of(&entries[3].3), id(&d.machine, "fail").unwrap());
        // The last accepted solution's binding is the env.
        let env = env_of(&d.machine, session);
        assert_eq!(
            env.get(&Value::string("x".to_string())),
            Some(&Some(Value::int(2)))
        );
    }

    #[test]
    fn repl_records_throws_and_parse_errors_as_entries() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("render");
        navigate_to_repl(&mut d, &seed);
        let frame = d.frame_of[&seed.repl];
        let session = seed.repl_session;

        // A throw: the wrapped db.error.unhandled payload is the entry.
        type_keys(
            &mut d,
            frame,
            &[
                "t", "h", "r", "o", "w", "(", "\"", "b", "o", "o", "m", "\"", ")", "enter",
            ],
        );
        let entries = repl_entries(&d.machine, session);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].2, id(&d.machine, "repl.entry.error").unwrap());
        assert_eq!(
            ref_of(&entries[1].3),
            id(&d.machine, "db.error.unhandled").unwrap()
        );
        // The stream ended; enter is a no-op.
        type_keys(&mut d, frame, &["enter"]);
        assert_eq!(repl_entries(&d.machine, session).len(), 2);

        // A complete-but-invalid buffer: the parse error is transcript data —
        // the structured db.error.parse.invalid value the submit batch's
        // no-veto classification appended (ADR-0063 decision 6), the intent
        // standing recorded beside it. (The buffer is invalid, not
        // incomplete — an incomplete buffer now keeps editing, which is the
        // real parse's upgrade over the retired heuristic.)
        type_keys(&mut d, frame, &["x", " ", "=", " ", ")", "enter"]);
        let entries = repl_entries(&d.machine, session);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[3].2, id(&d.machine, "repl.entry.error").unwrap());
        assert_eq!(
            ref_of(&entries[3].3),
            id(&d.machine, "db.error.parse.invalid").unwrap()
        );
    }

    #[test]
    fn repl_parked_stream_is_volatile_across_a_reload() {
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        d.render().expect("render");
        navigate_to_repl(&mut d, &seed);
        let frame = d.frame_of[&seed.repl];
        let session = seed.repl_session;

        // A multi-solution goal, walked one step: the stream parks.
        type_keys(
            &mut d,
            frame,
            &[
                "r", "a", "n", "g", "e", ".", "t", "o", "(", "x", ",", " ", "1", ",", " ", "9",
                ")", "enter",
            ],
        );
        assert_eq!(repl_entries(&d.machine, session).len(), 2);

        // The reload: a fresh driver over the same machine. The replayed
        // submit stamps are history, never re-answered (the high-water
        // mark), and the `;` with nothing parked is a no-op — the volatile
        // stream, ADR-0062 decision 5.
        let machine = std::mem::replace(&mut d.machine, Machine::new());
        let mut fresh = Driver::new(machine);
        fresh.render().expect("the fresh driver renders");
        fresh.service_repl().expect("service runs");
        assert_eq!(repl_entries(&fresh.machine, session).len(), 2);
        fresh
            .deliver(&Event {
                section: frame,
                kind: EventKind::Key {
                    text: "enter".to_string(),
                    mods: Vec::new(),
                },
            })
            .expect("delivery runs");
        assert_eq!(
            repl_entries(&fresh.machine, session).len(),
            2,
            "nothing parked: the enter is a no-op"
        );

        // The fresh driver still answers its own submissions — type and
        // enter a fresh goal.
        type_keys(&mut fresh, frame, &["1", " ", "+", " ", "1", "enter"]);
        let entries = repl_entries(&fresh.machine, session);
        assert_eq!(
            entries.len(),
            4,
            "the fresh evaluation appends its own input + step"
        );
    }

    // ---- the entity button + the bar + blank-row save, through the hit
    // test (the user's follow-up reports, as regression tests)

    /// One compositor press + release at world coordinates, delivering
    /// every event, then a render.
    fn repro_click(comp: &mut Compositor, d: &mut Driver, world: render::Point) {
        let _won = comp.pointer_down(world);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        comp.pointer_up(world);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        comp.apply_log(&d.render().expect("render"));
    }

    /// The entity editor's stored row buffers, decoded; None when the edit
    /// state is absent (the derived posture).
    fn repro_rows(m: &Machine, editor: uuid::Uuid) -> Option<Vec<String>> {
        m.checkout
            .attr_values(editor, id(m, "db.entity.editor.rows").expect("rows ident"))
            .into_iter()
            .next()
            .map(|rows_v| {
                let (_, items) = rows_v.resolve_box().expect("rows is a list box");
                items
                    .iter()
                    .map(|row| {
                        let (_, parts) = row.resolve_box().expect("a row is a list box");
                        parts[0].resolve_string().expect("buffer").to_string()
                    })
                    .collect()
            })
    }

    /// Mounts the PRE-ADR-0112 self-referential editor the old entity
    /// button minted: subject = the editor itself, stored size 320x44
    /// while the derivation carries five self rows.
    fn mount_old_editor(d: &mut Driver) -> uuid::Uuid {
        let ids = Ids::resolve(&d.machine).expect("ids");
        let ed = crate::ids::now_v7();
        let screen = id(&d.machine, "ui.screen.root").expect("root");
        let datoms = vec![
            (
                crate::db::Op::Assert,
                ed,
                ids.morph_view,
                Value::box_(
                    id(&d.machine, "db.entity.editor").expect("editor view"),
                    Vec::new(),
                ),
            ),
            (
                crate::db::Op::Assert,
                ed,
                id(&d.machine, "ui.morph.value").expect("value ident"),
                Value::box_(ed, Vec::new()),
            ),
            (
                crate::db::Op::Assert,
                ed,
                ids.morph_parent,
                Value::box_(screen, Vec::new()),
            ),
            (
                crate::db::Op::Assert,
                ed,
                ids.morph_position,
                Value::box_(ids.point, vec![Value::float(12.0), Value::float(12.0)]),
            ),
            (
                crate::db::Op::Assert,
                ed,
                ids.morph_size,
                Value::box_(ids.size, vec![Value::float(320.0), Value::float(44.0)]),
            ),
        ];
        d.machine
            .transact(
                datoms,
                Value::string("the old self-referential editor".into()),
            )
            .expect("the old editor commits");
        ed
    }

    #[test]
    fn the_entity_button_mints_a_working_editor() {
        // ADR-0112's user flow, browser-shaped: the inspector's entity
        // button through the hit test, then the fresh editor's add button
        // through the hit test — the blank row appends, the focus moves,
        // the frame grows one band, and the click focuses the frame (the
        // SetFocus send) so the focused row's caret hoists.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));

        // the inspector's new flow (ADR-0136): the new button (frame-local
        // x 12-44, y 94-112) mounts a constructor menu morph, and the menu's
        // entity row click (the second 14-pixel band past the 4-pixel pad)
        // executes through the real hit test
        let insp_frame = d.frame_of[&seed.inspector];
        let ipos = comp.section(insp_frame).expect("inspector live").position;
        repro_click(
            &mut comp,
            &mut d,
            render::Point::new(ipos.x + 28.0, ipos.y + 103.0),
        );
        let menu = selected_of(&mut d).expect("the menu mounted selected");
        let menu_frame = *d.frame_of.get(&menu).expect("the menu frame is live");
        let mpos = comp.section(menu_frame).expect("menu live").position;
        repro_click(
            &mut comp,
            &mut d,
            render::Point::new(mpos.x + 100.0, mpos.y + 25.0),
        );

        // the create selected the fresh editor, an entity editor over a
        // bare subject
        let sel = d
            .machine
            .checkout
            .attr_values(
                seed.screen,
                id(&d.machine, "ui.screen.selected").expect("selected ident"),
            )
            .into_iter()
            .next()
            .expect("the create selected the new editor");
        let ed = ref_of(&sel);
        assert_eq!(
            ref_of(
                &d.machine
                    .checkout
                    .attr_values(ed, id(&d.machine, "ui.morph.view").expect("view ident"))
                    .into_iter()
                    .next()
                    .expect("view")
            ),
            id(&d.machine, "db.entity.editor").expect("editor view"),
            "the create minted an entity editor"
        );
        let frame = *d
            .frame_of
            .get(&ed)
            .expect("the fresh editor's frame is live in the scene");
        let fpos = comp.section(frame).expect("editor frame live").position;

        // the add click: the fresh editor's bar sits at frame-local y 20
        let third = (320.0 - 16.0) / 3.0;
        let add = render::Point::new(fpos.x + 8.0 + third / 2.0, fpos.y + 32.0);
        let _won = comp.pointer_down(add);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        comp.pointer_up(add);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        let msgs = d.render().expect("render after add");
        comp.apply_log(&msgs);

        let rows = repro_rows(&d.machine, ed).expect("the blank row appended");
        assert_eq!(rows, vec![""], "one blank row");
        assert_eq!(
            editor_focus(&d.machine, ed),
            Some(0.0),
            "the blank row focused"
        );
        let (_, dims) = d
            .machine
            .checkout
            .attr_values(ed, id(&d.machine, "ui.morph.size").expect("size ident"))
            .into_iter()
            .next()
            .expect("size")
            .resolve_box()
            .expect("size box");
        assert_eq!(
            dims[1].resolve_float().unwrap(),
            64.0,
            "the frame grew one band"
        );
        let frame_ed = d.frame_of[&ed];
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::SetFocus(Some(f)) if *f == frame_ed)),
            "the add click focused the frame (the caret gate opens)"
        );
        assert_eq!(
            upsert_caret_of(&msgs, frame_ed),
            Some(render::scene::Caret {
                position: render::Point::new(4.0, 23.0),
                height: 14.0,
            }),
            "the focused blank row's caret hoists"
        );
    }

    #[test]
    fn the_old_self_referential_editor_leaves_the_bar_band_unpressable() {
        // The stale-session discriminator (ADR-0112): the pre-0112 entity
        // button's editor — subject the editor itself, stored 320x44, five
        // derived self rows — paints its bar at y 120, clipped away, and
        // its row inputs capture the press over the bar band, so the click
        // commit dies (the grabber is a row section, and only click
        // capturers commit). The exact "add isn't doing anything" the
        // stale demo data produces; demo_definitions_fresh is its fix.
        let mut d = driver();
        let _seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let ed = mount_old_editor(&mut d);
        comp.apply_log(&d.render().expect("render"));
        let frame = *d.frame_of.get(&ed).expect("live");
        let fpos = comp.section(frame).expect("live").position;

        // the click where the add button sits on a CORRECT fresh editor
        repro_click(
            &mut comp,
            &mut d,
            render::Point::new(fpos.x + 50.0, fpos.y + 32.0),
        );
        let rows = repro_rows(&d.machine, ed).expect("the press wrote the row state");
        assert_eq!(rows.len(), 5, "the five self rows, the caret write only");
        let (_, dims) = d
            .machine
            .checkout
            .attr_values(ed, id(&d.machine, "ui.morph.size").expect("size ident"))
            .into_iter()
            .next()
            .expect("size")
            .resolve_box()
            .expect("size box");
        assert_eq!(
            (
                dims[0].resolve_float().unwrap(),
                dims[1].resolve_float().unwrap()
            ),
            (320.0, 44.0),
            "no add dispatched: the frame never grew"
        );
    }

    #[test]
    fn the_entity_button_routes_add_with_an_old_editor_present() {
        // The z-order guard: a log carrying an old editor (the cascade
        // counts it, the fresh editor mounts 20 pixels down-right INSIDE
        // the old one's rect) still routes the fresh editor's add — the
        // newest morph paints last, so the hit-test is the fresh frame's.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let _old = mount_old_editor(&mut d);
        comp.apply_log(&d.render().expect("render"));

        let insp_frame = d.frame_of[&seed.inspector];
        let ipos = comp.section(insp_frame).expect("inspector live").position;
        repro_click(
            &mut comp,
            &mut d,
            render::Point::new(ipos.x + 28.0, ipos.y + 103.0),
        );
        let menu = selected_of(&mut d).expect("the menu mounted selected");
        let menu_frame = *d.frame_of.get(&menu).expect("the menu frame is live");
        let mpos = comp.section(menu_frame).expect("menu live").position;
        repro_click(
            &mut comp,
            &mut d,
            render::Point::new(mpos.x + 100.0, mpos.y + 25.0),
        );
        let sel = d
            .machine
            .checkout
            .attr_values(
                seed.screen,
                id(&d.machine, "ui.screen.selected").expect("selected ident"),
            )
            .into_iter()
            .next()
            .expect("selected");
        let ed = ref_of(&sel);
        let frame = *d.frame_of.get(&ed).expect("the fresh editor is live");
        let fpos = comp.section(frame).expect("live").position;
        let third = (320.0 - 16.0) / 3.0;
        repro_click(
            &mut comp,
            &mut d,
            render::Point::new(fpos.x + 8.0 + third / 2.0, fpos.y + 32.0),
        );
        let rows = repro_rows(&d.machine, ed).expect("the add routed past the overlap");
        assert_eq!(rows, vec![""], "one blank row");
    }

    #[test]
    fn the_blanked_row_deletes_its_datom_on_save() {
        // The blank-row semantics (the named entry's promise, now the
        // mechanism): a blank row at a derived position retracts the datom
        // its position names — the user blanks a row, saves, the attr is
        // gone; a blank row beyond the derivation (an added-and-abandoned
        // row) is dropped and commits nothing.
        let mut d = driver();
        let _seed = demo_entities(&d.machine).expect("demo entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));

        // an editor over a fresh ONE-datom subject (demo.board.label) --
        // one derived row, so the hand-written blank row IS the full
        // derivation (the correspondence the positional deletion reads)
        let ids = Ids::resolve(&d.machine).expect("ids");
        let specimen = crate::ids::now_v7();
        let ed = crate::ids::now_v7();
        let screen = id(&d.machine, "ui.screen.root").expect("root");
        let datoms = vec![
            (
                crate::db::Op::Assert,
                ed,
                ids.morph_view,
                Value::box_(
                    id(&d.machine, "db.entity.editor").expect("editor view"),
                    Vec::new(),
                ),
            ),
            (
                crate::db::Op::Assert,
                ed,
                id(&d.machine, "ui.morph.value").expect("value ident"),
                Value::box_(specimen, Vec::new()),
            ),
            (
                crate::db::Op::Assert,
                ed,
                ids.morph_parent,
                Value::box_(screen, Vec::new()),
            ),
            (
                crate::db::Op::Assert,
                ed,
                ids.morph_position,
                Value::box_(ids.point, vec![Value::float(12.0), Value::float(40.0)]),
            ),
            (
                crate::db::Op::Assert,
                ed,
                ids.morph_size,
                Value::box_(ids.size, vec![Value::float(320.0), Value::float(64.0)]),
            ),
        ];
        let subject_datoms = vec![(
            crate::db::Op::Assert,
            specimen,
            id(&d.machine, "demo.board.label").expect("label attr"),
            Value::string("blank-row specimen".to_string()),
        )];
        d.machine
            .transact(
                [subject_datoms, datoms].concat(),
                Value::string("the blank-row probe's editor".into()),
            )
            .expect("the mount commits");
        comp.apply_log(&d.render().expect("render"));

        // blank the label row (the full derivation, one row blanked — the
        // state the handlers write), then click save through the hit test
        let rows_val = Value::box_(
            crate::idents::LIST,
            vec![Value::box_(
                crate::idents::LIST,
                vec![Value::string(String::new()), Value::int(0), Value::int(0)],
            )],
        );
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    ed,
                    id(&d.machine, "db.entity.editor.rows").expect("rows ident"),
                    rows_val,
                )],
                Value::string("blank the label row".into()),
            )
            .expect("the edit commits");
        comp.apply_log(&d.render().expect("render"));

        let fpos = comp
            .section(*d.frame_of.get(&ed).expect("editor live"))
            .expect("live")
            .position;
        let third = (320.0 - 16.0) / 3.0;
        // the bar band: one derived row, so the bar sits at y 40
        repro_click(
            &mut comp,
            &mut d,
            render::Point::new(
                fpos.x + 8.0 + third + 4.0 + third / 2.0,
                fpos.y + 20.0 + 20.0 + 12.0,
            ),
        );
        assert!(
            d.machine
                .checkout
                .attr_values(
                    specimen,
                    id(&d.machine, "demo.board.label").expect("label attr")
                )
                .is_empty(),
            "the blanked row's datom retracted"
        );
        assert!(
            repro_rows(&d.machine, ed).is_none(),
            "the save disposed of the edit state"
        );

        // the added-and-abandoned blank: the subject now carries no datoms
        // (the label was its only one), so add's appended blank IS the
        // whole state, past the empty derivation — save drops it and
        // commits nothing
        let add_at = render::Point::new(fpos.x + 8.0 + third / 2.0, fpos.y + 32.0);
        repro_click(&mut comp, &mut d, add_at);
        let rows = repro_rows(&d.machine, ed).expect("the add appended");
        assert_eq!(rows, vec![""], "the added blank, the derivation empty");
        // one row: the bar sits at y 40
        let save_at = render::Point::new(
            fpos.x + 8.0 + third + 4.0 + third / 2.0,
            fpos.y + 20.0 + 20.0 + 12.0,
        );
        repro_click(&mut comp, &mut d, save_at);
        assert!(
            repro_rows(&d.machine, ed).is_none(),
            "the save disposed again"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(
                    specimen,
                    id(&d.machine, "demo.board.label").expect("label attr")
                )
                .is_empty(),
            "the abandoned blank committed nothing"
        );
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
        let mut driver = Driver::new(crate::glossary::template_machine());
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
        // exact sequence (open → glossary → demo → seed → render).
        let (frames, log) = crate::storage::FrameLog::open(&path).unwrap();
        assert!(frames.is_empty());
        let mut machine = Machine::open_bytes(&[], false, log, "reload test").unwrap();
        let glossary = std::fs::read_to_string(crate::validator::GLOSSARY_PATH).unwrap();
        let demo = std::fs::read_to_string(crate::validator::DEMO_PATH).unwrap();
        crate::runtime::load_glossary_text(&mut machine, &glossary, false).unwrap();
        crate::runtime::load_bundled_faces(&mut machine, false).unwrap();
        crate::runtime::load_demo_text(&mut machine, &demo, false).unwrap();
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

/// The drag-commit render cost probe (the repaint-perf workstream's triage
/// evidence): boots the disk machine, presents the font gallery board, and
/// times (1) the initial whole-plane render, (2) one full compositor paint
/// at the client's 3×, (3) a one-morph move commit's quiescent re-render —
/// the cost a user waits on after dropping a dragged morph — and (4) each
/// gallery morph's view invocation in isolation. Numbers as of the triage
/// (native, release profile): initial render ≈ 240 ms, move-commit render
/// ≈ 240 ms for ONE delta message, compositor paint ≈ 10 ms; view
/// invocations ≈ 68 ms of it (the `ui.font.instance` character table
/// morph ≈ 52 ms), the reconciler's whole-tree walk ≈ 145 ms. The render
/// cost is per-batch fixed, independent of delta size.
#[test]
fn bench_move_render_font_gallery() {
    let mut driver = Driver::new(crate::glossary::load_disk_machine());
    let ids = Ids::resolve(&driver.machine).unwrap();
    let screen = id(&driver.machine, "ui.screen.root").unwrap();
    let gallery = id(&driver.machine, "demo.board.gallery.font").unwrap();
    present_board(&mut driver, &ids, screen, gallery, "perf probe").unwrap();

    let t0 = std::time::Instant::now();
    let full = driver.render().unwrap();
    println!(
        "initial render (fresh reconciler): {:?} ({} msgs)",
        t0.elapsed(),
        full.len()
    );

    // Compositor catch-up + one full paint, the client's baseline cost.
    let mut comp = crate::render::Compositor::new();
    comp.apply_log(&full);
    let root = driver.root_id().unwrap();
    let size = comp.section(root).unwrap().size;
    let t1 = std::time::Instant::now();
    let fb = comp.paint(size, 3);
    println!(
        "compositor paint {}x{} @3x: {:?}",
        size.w,
        size.h,
        t1.elapsed()
    );
    drop(fb);

    // A drag commit: move one morph, then the quiescent re-render — the
    // cost a user waits on after dropping the font editor morph.
    let morph = id(&driver.machine, "demo.morph.gallery.font.caption").unwrap();
    let old = driver
        .machine
        .checkout
        .attr_values(morph, ids.morph_position)
        .into_iter()
        .next()
        .unwrap();
    let batch = vec![
        (crate::db::Op::Retract, morph, ids.morph_position, old),
        (
            crate::db::Op::Assert,
            morph,
            ids.morph_position,
            geometry(ids.point, 30.0, 30.0),
        ),
    ];
    driver
        .machine
        .transact(batch, Value::string("perf probe move".into()))
        .unwrap();
    let t2 = std::time::Instant::now();
    let deltas = driver.render().unwrap();
    println!(
        "move-commit render: {:?} ({} delta msgs)",
        t2.elapsed(),
        deltas.len()
    );

    // The compositor's paint halves, natively: the full repaint a full
    // screen costs every time, versus paint_delta after the move-commit's
    // deltas land — the ADR-0097 incremental path the browser now uses.
    // The browser's posture at a commit: the backing store already holds
    // the scene (boot painted it — the catch-up dirt consumed), the commit
    // lands as a delta batch, and the incremental paint runs. The paint
    // halves measured around that: full repaint vs paint_delta of the
    // commit's own dirt.
    comp.paint_delta(size, 3);
    comp.apply_log(&deltas);
    let full_ms = {
        let t = std::time::Instant::now();
        let fb = comp.paint(size, 3);
        let ms = t.elapsed();
        drop(fb);
        ms
    };
    let t3 = std::time::Instant::now();
    let delta = comp.paint_delta(size, 3);
    let delta_ms = t3.elapsed();
    let px: u64 = delta
        .rects
        .iter()
        .map(|r| ((r.x1 - r.x0).max(0) as u64) * ((r.y1 - r.y0).max(0) as u64))
        .sum();
    let total_px = (size.w * 3.0) as u64 * (size.h * 3.0) as u64;
    println!(
        "compositor paint after move: full {:?} vs delta {:?} ({} rects, {:.1}% of canvas)",
        full_ms,
        delta_ms,
        delta.rects.len(),
        100.0 * px as f64 / total_px as f64
    );

    // Per-morph view invocation cost on the gallery board: re-invoke each
    // morph's view in isolation (the driver's own walk, one at a time).
    for e in driver.machine.checkout.entities_with(ids.morph_parent) {
        let parent = driver
            .machine
            .checkout
            .attr_values(e, ids.morph_parent)
            .into_iter()
            .next()
            .map(|p| ref_of(&p));
        if parent != Some(gallery) {
            continue;
        }
        let t = std::time::Instant::now();
        let ok = view_tree(&mut driver.machine, &ids, e).is_ok();
        println!("  view {:?} {} : {:?}", e, ok, t.elapsed());
    }
}

/// The log-length scaling probe (the repaint-perf workstream's plan step
/// 2): does the move-commit render cost grow with accumulated
/// transactions? Appends invisible no-op frames — a scratch entity's
/// position flip-flop, no presented attr touched, so the deltas stay at
/// one message — and times the same one-morph move-commit render at each
/// checkpoint, alternating the caption between two positions so every
/// measurement is the same-sized commit. Also reports per-frame and
/// cumulative encoded bytes: the browser substrate's per-commit re-put
/// volume (the IndexedDB binding re-puts the whole log each append, so
/// bytes × frames is the per-commit persistence cost there).
#[test]
fn bench_move_render_log_scaling() {
    let mut driver = Driver::new(crate::glossary::load_disk_machine());
    let ids = Ids::resolve(&driver.machine).unwrap();
    let screen = id(&driver.machine, "ui.screen.root").unwrap();
    let gallery = id(&driver.machine, "demo.board.gallery.font").unwrap();
    present_board(&mut driver, &ids, screen, gallery, "perf probe").unwrap();
    driver.render().unwrap();

    // The drag subject: the caption morph, flipped between two positions —
    // every measured commit is the same two datoms.
    let morph = id(&driver.machine, "demo.morph.gallery.font.caption").unwrap();
    let original = driver
        .machine
        .checkout
        .attr_values(morph, ids.morph_position)
        .into_iter()
        .next()
        .unwrap();
    let moved = geometry(ids.point, 30.0, 30.0);
    let mut at_original = true;
    let move_commit =
        |driver: &mut Driver, ids: &Ids, to_original: bool| -> (std::time::Duration, usize) {
            let (old, new) = if to_original {
                (geometry(ids.point, 30.0, 30.0), original.clone())
            } else {
                (original.clone(), geometry(ids.point, 30.0, 30.0))
            };
            let batch = vec![
                (crate::db::Op::Retract, morph, ids.morph_position, old),
                (crate::db::Op::Assert, morph, ids.morph_position, new),
            ];
            driver
                .machine
                .transact(batch, Value::string("perf probe move".into()))
                .unwrap();
            let t = std::time::Instant::now();
            let n = driver.render().unwrap().len();
            (t.elapsed(), n)
        };
    // Warm both directions once (the first move in each direction pays the
    // reconciler's one-time id assignment... no — ids are assigned on the
    // first emission; the warm-up is the steady-state baseline).
    let (d, n) = move_commit(&mut driver, &ids, false);
    at_original = false;
    println!("warm-up move render: {:?} ({} delta msgs)", d, n);
    let (d, n) = move_commit(&mut driver, &ids, true);
    at_original = true;
    println!("warm-up move-back render: {:?} ({} delta msgs)", d, n);

    // The invisible churn: a scratch entity's position flip-flop — two
    // datoms per frame, nothing presented reads it. Seeded first: the
    // constraint engine rejects a retract of a never-asserted value, so
    // frame one asserts the flip-flop's second position outright.
    let scratch = uuid::Uuid::now_v7();
    driver
        .machine
        .transact(
            vec![(
                crate::db::Op::Assert,
                scratch,
                ids.morph_position,
                geometry(ids.point, 0.0, 0.0),
            )],
            Value::string("perf probe noop seed".into()),
        )
        .unwrap();
    let mut frame_bytes = 0usize;
    let mut seq = 10_000u32;
    let mut noops = 0usize;
    let noop_frame = |driver: &mut Driver, ids: &Ids, scratch, flip: bool, seq: u32| -> usize {
        let (old, new) = if flip {
            (geometry(ids.point, 0.0, 0.0), geometry(ids.point, 1.0, 1.0))
        } else {
            (geometry(ids.point, 1.0, 1.0), geometry(ids.point, 0.0, 0.0))
        };
        let batch = vec![
            (crate::db::Op::Retract, scratch, ids.morph_position, old),
            (crate::db::Op::Assert, scratch, ids.morph_position, new),
        ];
        let tx = driver
            .machine
            .transact(batch.clone(), Value::string("perf probe noop".into()))
            .unwrap()
            .0;
        let datoms: Vec<crate::db::Datom> = batch
            .into_iter()
            .map(|(op, e, a, v)| crate::db::Datom {
                tx,
                entity: e,
                attribute: a,
                op,
                value: v,
            })
            .collect();
        let frame = crate::storage::Frame { tx, datoms };
        crate::storage::encode_frame(seq, &frame).len()
    };

    let mut done = 0usize;
    for target in [100usize, 200, 400, 800, 1600] {
        while done < target {
            frame_bytes += noop_frame(&mut driver, &ids, scratch, done % 2 == 0, seq);
            seq += 1;
            done += 1;
        }
        let (d, n) = move_commit(&mut driver, &ids, !at_original);
        at_original = !at_original;
        println!(
            "noop frames: {done:>5}  log bytes: {:>8}  move render: {:>9.1?}  ({} delta msgs)",
            frame_bytes,
            d.as_secs_f64() * 1000.0,
            n
        );
    }
    let _ = noops;
}

/// The character-table view's per-goal anatomy (the repaint-perf workstream's
/// plan step 4): the table morph's ~52 ms view invocation decomposed by
/// timing its in-language pieces in isolation — `font.characters`, the
/// `pitch` lookup, one `row`, the full `rows` walk, and the whole view
/// invocation. Verdict recorded in NOTES.md.
#[test]
fn bench_char_table_row_anatomy() {
    let mut driver = Driver::new(crate::glossary::load_disk_machine());
    let ids = Ids::resolve(&driver.machine).unwrap();
    let table = id(&driver.machine, "demo.morph.gallery.font.table").unwrap();
    let inst = {
        let m = &driver.machine;
        let inst_attr = id(m, "ui.morph.value").unwrap();
        m.checkout
            .attr_values(table, inst_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .unwrap()
    };
    let clause_of = |m: &crate::interp::machine::Machine, name: &str| -> Value {
        let ent = id(m, name).unwrap();
        m.checkout
            .attr_values(ent, crate::idents::PREDICATE)
            .into_iter()
            .next()
            .unwrap()
    };
    let chars_clause = (); // font.characters is an engine builtin — codepoints come from the face table
    let _ = chars_clause;
    let pitch_clause = clause_of(&driver.machine, "ui.font.instance.pitch");
    let row_clause = clause_of(&driver.machine, "ui.font.instance.row");
    let rows_clause = clause_of(&driver.machine, "ui.font.instance.rows");

    fn time_goals(name: &str, mut call: impl FnMut()) {
        call(); // warm: first-touch caches (idents, face table) stay out
        let n = 5;
        let t = std::time::Instant::now();
        for _ in 0..n {
            call();
        }
        println!("{name}: {:?} / call", t.elapsed() / n);
    }

    time_goals("ui.font.instance.pitch", || {
        let _ = apply_first(
            &mut driver.machine,
            &pitch_clause,
            vec![Value::box_(inst, Vec::new())],
            "pitch",
        );
    });
    time_goals("ui.font.instance.row (cp 33)", || {
        let _ = apply_first(
            &mut driver.machine,
            &row_clause,
            vec![Value::box_(inst, Vec::new()), Value::int(33)],
            "kids",
        );
    });
    let cps = {
        let m = &driver.machine;
        let face = crate::faces::face_table(m, inst).unwrap();
        Value::list(
            face.glyphs
                .keys()
                .map(|c| Value::int(*c as u32 as i64))
                .collect::<im::Vector<Value>>(),
        )
    };
    let pitch = match apply_first(
        &mut driver.machine,
        &pitch_clause,
        vec![Value::box_(inst, Vec::new())],
        "pitch",
    ) {
        Ok(Applied::Tree(v)) => v,
        _ => panic!("pitch failed"),
    };
    time_goals("ui.font.instance.rows (all)", || {
        let _ = apply_first(
            &mut driver.machine,
            &rows_clause,
            vec![
                Value::box_(inst, Vec::new()),
                cps.clone(),
                pitch.clone(),
                Value::float(4.0),
            ],
            "rows",
        );
    });
    time_goals("view_tree (the table morph)", || {
        let _ = view_tree(&mut driver.machine, &ids, table);
    });
}
