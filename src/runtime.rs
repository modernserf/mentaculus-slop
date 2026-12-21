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
//! −`ui.screen.origin`, sized to the board's derived extent plus the
//! interactive scroll slack (half the viewport per axis, ADR-0055/ADR-0258;
//! the board-carrier golden path gates the slack off) — and each morph presented on the
//! board gets a machinery-made **frame section** under it — position/size
//! converted from the morph's stored stdlib `point`/`size` geometry,
//! capturing nothing — with the view invocation's tree spliced as its
//! child. The screen's own morphs follow as root children at screen
//! coordinates (viewport-fixed chrome), each with a machinery-made
//! **chrome shadow section** interleaved immediately before its bar and
//! frame — two band rects in the shadow style forming an outset L outside
//! the ring's bottom and right edges (ADR-0057, amended by ADR-0260),
//! capturing nothing — so painter's order stacks overlapping chrome and the
//! elevation cue is uniform with zero view code. Views render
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
//! **Render once per quiescent batch, and on a wake** (ADR-0231) — drain
//! the event backlog (one `provide` extent per event), then re-invoke every
//! view on the plane and reconcile: whole-plane re-invocation with
//! reconciler diffing, no dependency tracking (the ADR-0040 stance). A
//! **wake** is the second trigger: an explicit driver entry (`wake`) the
//! browser timer calls while a presented view subscribes through
//! `ui.view.tick(ms)` (floored at [`TICK_FLOOR`], coalesced to the fastest
//! rate); it re-invokes the plane at a fresh seed and stamps nothing — no
//! events, commands, or transactions. The driver's returned messages are
//! the reconciler's deltas plus the drained `ui.focus`/`ui.unfocus` display
//! sends, translated into `SetFocus` on the owning frame (a morph with no
//! rendered frame is a no-op, the ADR-0052 deleted-section precedent).
//!
//! **One seed per render pass** — the pass reads the host clock once at
//! start (a wake takes its second as the entry argument) and threads that
//! seed into every invocation context; `env.unix(out)` (a reserved-head
//! read, not a `use` send) binds the pass's raw Unix second. Render stays
//! pure: it reads the checkout and the seeded environment, performs
//! nothing.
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

use crate::interp::ir::Predicate;
use crate::interp::machine::{Machine, ParkedQuery, Solutions};
use crate::interp::{builtins, printer};
use crate::reconcile::Reconciler;
use crate::render::{self, Message};
use crate::value::{Value, ValueData, VarId};

/// The demo boot suite's entity handles (ADR-0171 decision 7, amended by
/// ADR-0309): test-only support for the allowlisted `demo_boot_tests` module.
/// The demo content is demo.mnt data now — the boards and morphs are entries
/// with stable pinned ids, so this is a resolve-by-ident after boot, not a
/// seed. Three boards (ADR-0055's
/// navigation-as-content): `board` the home board presented on boot — the
/// launch hub, a document column plus one button per other board
/// (`home_links`, the boards' definition order) — plus the text board (a
/// structured-text showcase, the editor, the card, its home link) and the
/// graphics board (the gallery, two selectable shapes); `inspector`, the
/// screen-parented chrome morph whose back/forward/home buttons navigate —
/// the history heads riding the demo.nav derivation — and whose board/pick
/// readout survives pan and board switches.
#[cfg(test)]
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
    load_vocabulary_sources(m, &[crate::glossary::Source { path: "", text }], force)
}

/// Load the vocabulary from a named source set as one transaction — the web
/// boot's path: the worker fetches `mnt/stdlib/*.mnt` and passes them as
/// separate named sources so errors carry file paths. Same freshness probe,
/// seed-once/force posture, and ident sync as [`load_glossary_text`].
pub fn load_vocabulary_sources(
    m: &mut Machine,
    sources: &[crate::glossary::Source<'_>],
    force: bool,
) -> Result<bool, String> {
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
        && id(m, "ui.section.scrolling").is_ok()
        && id(m, "ui.morph.scroll").is_ok()
        && id(m, "ui.screen.origin").is_ok()
        && id(m, "ui.style.shadow").is_ok()
        && id(m, "ui.screen.navigate").is_ok()
        && id(m, "db.command").is_ok()
        && id(m, "ui.screen.mode").is_ok()
        && id(m, "ui.screen.mode.marquee").is_ok()
        && id(m, "ui.screen.select.toggle").is_ok()
        && id(m, "ui.selection").is_ok()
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
        // ADR-0183/0184's playback vocabulary: a log predating the song value
        // re-lands so the scheduler and the playhead prop resolve.
        && id(m, "song.plan").is_ok()
        && id(m, "ui.playhead").is_ok()
        // ADR-0225's step-phase vocabulary: a log predating it re-lands so
        // the section prop and its frame selection resolve.
        && id(m, "ui.step").is_ok()
        // ADR-0231's wake and ambient-read vocabulary: a log predating them
        // re-lands so the subscription attr and its reserved builtin resolve.
        && id(m, "ui.view.tick").is_ok()
        && id(m, "env.unix").is_ok()
        // ADR-0233's looping step phase: wrap mode and the bitmap-frames
        // helper re-land so wrap declarations and gallery specimens resolve.
        && id(m, "ui.step.wrap").is_ok()
        && id(m, "ui.image.frames").is_ok()
        // ADR-0234's palette cycle phase: the prop and value re-land so the
        // cycled specimens resolve.
        && id(m, "ui.cycle").is_ok()
        // ADR-0189's universal display label: a log predating db.label (and
        // still carrying the retired demo.board.label/db.command.label attrs)
        // re-lands so the display helpers resolve.
        && id(m, "db.label").is_ok()
        // ADR-0259's caption header style: a log predating it re-lands so
        // the caption role style resolves in the demo caption overrides.
        && id(m, "ui.doc.style.caption").is_ok()
        // ADR-0214's default theme and the theme view's label_of identity
        // read: a log predating them re-lands so the theme duplicate's
        // absent-screen fallback resolves and an unnamed duplicate renders.
        && id(m, "color.theme.default").is_ok()
        // ADR-0226's theme2 encoding case: a log predating it re-lands so
        // the third encoding case resolves in vocabulary and rendering.
        && id(m, "bitmap.encoding.theme2").is_ok()
        // ADR-0247/0248's multiline vocabulary: the wrap seam, multiline
        // input preset, and string editor re-land so old logs resolve them.
        && id(m, "ui.field.wrap").is_ok()
        && id(m, "ui.input.multiline").is_ok()
        && id(m, "string.editor").is_ok()
        // ADR-0289's active screen tier: a log predating the marker and
        // activation command re-lands so the driver's read seam resolves.
        && id(m, "ui.screen.active").is_ok()
        && id(m, "ui.screen.activate").is_ok()
        && id(m, "ui.picker.columns").is_ok()
    {
        return Ok(false);
    }
    let provenance = crate::value::Value::string("the fetched stdlib".to_string());
    let summary = crate::glossary::load_sources_into(
        &mut m.db,
        &mut m.checkout,
        sources,
        Some(provenance),
        crate::db::TxStamp::Fresh,
    )
    .map_err(|e| match e {
        crate::glossary::LoadError::Parse(errors) => {
            let first = &errors[0];
            format!("the fetched stdlib failed to parse: {}", first.message)
        }
        crate::glossary::LoadError::InSource { path, error } => match *error {
            crate::glossary::LoadError::Parse(errors) => format!(
                "the fetched stdlib failed to parse ({path}): {}",
                errors[0].message
            ),
            inner => format!("{path}: {}", inner.message()),
        },
        e => e.message(),
    })?;
    m.sync_ident_datoms();
    m.emit(format!(
        "view runtime: bundled stdlib loaded ({} entries minted, {} registered)\n",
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
    // ADR-0218/ADR-0213's shared create-and-mount skeleton and color
    // constructor: a log seeded before them re-lands the demo definitions
    // once (the menu would otherwise keep listing the old flows and the
    // constructors would call a missing predicate).
    if id(m, "demo.create.mount").is_err() || id(m, "demo.morph.new.color").is_err() {
        return false;
    }
    // ADR-0214's theme-duplicate constructor: a log seeded before it re-lands
    // the demo definitions once so the create menu lists it.
    if id(m, "demo.morph.new.color.theme").is_err() {
        return false;
    }
    // ADR-0221's REPL session constructor: a log seeded before it re-lands
    // the demo definitions once so the eight-row create menu lists it.
    if id(m, "demo.morph.new.repl.session").is_err() {
        return false;
    }
    // ADR-0224's match-3 view: a log seeded before it re-lands the demo
    // definitions once so the punned view, tileset, games board, and
    // registry constructor arrive.
    if id(m, "demo.match3.tileset").is_err()
        || id(m, "demo.morph.new.match3").is_err()
        || id(m, "demo.board.games").is_err()
    {
        return false;
    }
    // ADR-0225's step-phase playback: a log seeded before it re-lands the
    // demo definitions once so the match-3 view's frame sections arrive,
    // and the tagged-click helper re-lands the real-delivery handle fix.
    if id(m, "demo.match3.frame_section").is_err() || id(m, "demo.match3.click_point").is_err() {
        return false;
    }
    // ADR-0233's looping animation gallery: a log seeded before it re-lands
    // the demo definitions once so the exhibit page and specimens arrive.
    if id(m, "demo.board.animation").is_err() || id(m, "demo.animation.cycle").is_err() {
        return false;
    }
    // ADR-0232's clock: a log seeded before it re-lands the demo
    // definitions once so the punned clock view, its format recipe, the
    // clock board and morph, and the registry constructor arrive.
    if id(m, "demo.clock").is_err()
        || id(m, "demo.clock.format").is_err()
        || id(m, "demo.board.clock").is_err()
        || id(m, "demo.morph.clock").is_err()
        || id(m, "demo.morph.new.clock").is_err()
    {
        return false;
    }
    // ADR-0227/0228's bitmap-editor controls and palette: a log seeded
    // before them re-lands the demo definitions once so the declared params,
    // the inspector section, and the palette grid arrive.
    if id(m, "demo.bitmap.editor.slot").is_err()
        || id(m, "demo.bitmap.editor.color").is_err()
        || id(m, "demo.palette").is_err()
        || id(m, "demo.palette.swatches").is_err()
        || id(m, "demo.palette.pick").is_err()
        || id(m, "demo.form.bitmap.encoding.open").is_err()
        || id(m, "demo.form.bitmap.encoding.set").is_err()
    {
        return false;
    }
    // ADR-0185's song gallery: a log seeded before the cue-form song re-lands
    // the demo definitions once (the graphics board's cue list button and the
    // song view's page would otherwise never arrive).
    if id(m, "demo.song.cue").is_err() {
        return false;
    }
    // ADR-0139's pressed chrome: the stored demo must carry the button
    // gallery's pressed exhibits — a log seeded before them re-lands the
    // demo definitions once (the button page would otherwise keep painting
    // five exhibits forever). Any read failure counts stale — the load
    // path re-lands, which is also the honest answer for a log the probe
    // cannot understand.
    if id(m, "demo.gallery.pressed").is_err() {
        return false;
    }
    // ADR-0248's string editor gallery exhibit: a log seeded before it
    // re-lands the demo definitions once so the editors board carries it.
    if id(m, "demo.morph.text.editor.string").is_err() {
        return false;
    }
    // ADR-0289/0290/0291/0292: the active-screen tier, the inspector's
    // re-flowed tier, the morph picker roster, and the pane's drop clause —
    // a log seeded before them re-lands the demo definitions once.
    if id(m, "demo.screen.open").is_err()
        || id(m, "demo.morph.open").is_err()
        || id(m, "demo.morph.view.set").is_err()
    {
        return false;
    }
    // ADR-0317..0321's scroll exhibits: a log seeded before them re-lands
    // the demo definitions once so the scroll board and its exhibits arrive.
    if id(m, "demo.scroll.regions").is_err()
        || id(m, "demo.scroll.intercept").is_err()
        || id(m, "demo.scroll.drag").is_err()
        || id(m, "demo.board.scroll").is_err()
    {
        return false;
    }
    // ADR-0189's label migration: the stored demo boards must carry db.label
    // — a log seeded before the migration carries the retired
    // demo.board.label verbatim and re-lands the demo definitions once.
    let Ok(label_attr) = id(m, "db.label") else {
        return false;
    };
    let Ok(board) = id(m, "demo.board") else {
        return false;
    };
    m.checkout
        .attr_values(board, label_attr)
        .into_iter()
        .next()
        .is_some()
}

pub fn load_demo_text(m: &mut Machine, text: &str, force: bool) -> Result<bool, String> {
    load_demo_source(m, &crate::glossary::Source { path: "", text }, force)
}

/// Load the demo source with file-path error attribution — the web boot's
/// path (the native tests use [`load_demo_text`]).
pub fn load_demo_source(
    m: &mut Machine,
    source: &crate::glossary::Source<'_>,
    force: bool,
) -> Result<bool, String> {
    if !force && id(m, "demo.theme.classic").is_ok() && demo_definitions_fresh(m) {
        return Ok(false);
    }
    let provenance = crate::value::Value::string("the fetched demo seed".to_string());
    match crate::glossary::load_sources_into(
        &mut m.db,
        &mut m.checkout,
        &[*source],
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
        Err(e) if is_id_fork(&e) => {
            let _ = e.message();
            m.emit(
                "view runtime: the stored session's demo data predates the fetched demo file (ident fork) — hard reset to re-seed\n"
                    .to_string(),
            );
            Ok(false)
        }
        Err(e) => Err(load_failure_message(&e)),
    }
}

fn is_id_fork(e: &crate::glossary::LoadError) -> bool {
    match e {
        crate::glossary::LoadError::DbIdMismatch { .. }
        | crate::glossary::LoadError::DbIdCollision { .. } => true,
        crate::glossary::LoadError::InSource { error, .. } => is_id_fork(error),
        _ => false,
    }
}

fn load_failure_message(e: &crate::glossary::LoadError) -> String {
    match e {
        crate::glossary::LoadError::Parse(errors) => {
            format!(
                "the fetched demo data failed to parse: {}",
                errors[0].message
            )
        }
        crate::glossary::LoadError::InSource { path, error } => match error.as_ref() {
            crate::glossary::LoadError::Parse(errors) => format!(
                "the fetched source failed to parse ({path}): {}",
                errors[0].message
            ),
            inner => format!("{path}: {}", inner.message()),
        },
        e => e.message(),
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
    /// Whether the assembly pads the board and embed planes by half the
    /// viewport / frame interior for interactive scrolling (ADR-0258). On
    /// by default; the screenshot manifest's board carriers turn it off —
    /// their canvas is the plane itself, so the slack would grow the PNG;
    /// the screen carriers keep it and clip at the root (byte-identical).
    scroll_slack: bool,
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
    /// Window bar / resize ring section ids → owning morph (ADR-0250/0252):
    /// the delivery half's machinery-chrome classification. Rebuilt from the
    /// envelope walk every render.
    bars: std::collections::HashMap<u64, uuid::Uuid>,
    rings: std::collections::HashMap<u64, uuid::Uuid>,
    /// Armed scrolling sections (ADR-0279): section id → owning morph and
    /// the assembly-derived extent/viewport the driver clamps wheel commits
    /// against. Rebuilt every render from the assembly's side table.
    scroll_sections: std::collections::HashMap<u64, ScrollTarget>,
    /// Machinery scroll thumb sections (ADR-0317): id -> owning morph.
    thumbs: std::collections::HashMap<u64, ThumbTarget>,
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
    /// `log` lines emitted by REPL evaluations, mirrored for the web batch's
    /// console channel. `append_repl_step` consumes the machine's emitted
    /// lines into `repl.entry.output` transcript entries; the browser client
    /// only `console.log`s a batch's `logs`, so these lines are kept here and
    /// drained by `drain_repl_logs` at the web batch boundary (the native CLI
    /// REPL has its own stdout path and never uses this field).
    repl_logs: Vec<String>,
    /// The assembled wake interval (ADR-0231): the fastest `ui.view.tick(ms)`
    /// among the views presented by the last render pass, clamped to
    /// [`TICK_FLOOR`]. `None` = no presented view subscribes; the browser
    /// shell disarms its timer. Recomputed from the assembly every pass.
    tick_ms: Option<u64>,
    /// The high-water mark of transactions the post-commit fit pass has
    /// already considered (ADR-0261). `None` — the pass has not run yet, so
    /// the first render fits whatever a prior session's seed states. After
    /// every fit pass the mark advances to the log's last transaction,
    /// including the fit's own, so a quiet render (or a wake) never re-runs
    /// the pass and the fit's own commit closes the loop.
    fit_high_water: Option<uuid::Uuid>,
}

/// The wake floor (ADR-0231): `ui.view.tick(ms)` declarations below this
/// many milliseconds clamp to it, so the machine-side wake tier (second-
/// grained, scene content) cannot blur into the browser-local ephemeral
/// phase tier (sub-second, paint-only).
pub const TICK_FLOOR: u64 = 250;

/// The reference driver's pinned ambient Unix second (ADR-0231): the
/// screenshot/goldens path renders at this fixed seed (never ticking), so a
/// clock-bearing view's golden is deterministic and seed-stamped.
pub(crate) const REFERENCE_UNIX: i64 = 1_700_000_000;

/// One entry of an envelope child table: the owning morph (`None` for
/// machinery sections — the planes, the chrome shadows), whether the child
/// is a frame (the focus-send translation), and — when the child's subtree
/// contains deeper frames, which only planes and embed frames do — the
/// child table for the next path level. Indices are positions among
/// SECTION children, matching the reconciler's shadow paths (the assembly
/// only builds tables over children that are all sections, and view trees
/// whose roots are primitives carry no entries to misalign).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum EntryKind {
    #[default]
    Misc,
    Frame,
    Bar,
    Ring,
}

struct ChildEntry {
    owner: Option<uuid::Uuid>,
    frame: bool,
    kind: EntryKind,
    children: Option<Box<ChildTable>>,
}

#[derive(Default)]
struct ChildTable {
    entries: Vec<ChildEntry>,
}

impl ChildTable {
    fn push(&mut self, owner: Option<uuid::Uuid>, frame: bool, children: Option<ChildTable>) {
        self.push_kind(owner, frame, EntryKind::Misc, children);
    }

    fn push_kind(
        &mut self,
        owner: Option<uuid::Uuid>,
        frame: bool,
        kind: EntryKind,
        children: Option<ChildTable>,
    ) {
        self.entries.push(ChildEntry {
            owner,
            frame,
            kind,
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
    fn resolve(&self, path: &[usize]) -> (Option<uuid::Uuid>, bool, EntryKind) {
        let mut table = self;
        for (i, idx) in path.iter().enumerate() {
            let Some(e) = table.entries.get(*idx) else {
                return (None, false, EntryKind::Misc); // a section the driver did not emit
            };
            if i + 1 == path.len() {
                return (e.owner, e.frame, e.kind);
            }
            match &e.children {
                Some(t) => table = t,
                // subtree below a frame: the owner rides, the frame flag
                // does not (the old walk's `_ => false` arm, recursive now)
                None => return (e.owner, false, e.kind),
            }
        }
        (None, false, EntryKind::Misc) // the empty path: the root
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

/// One armed scrolling section's commit target (ADR-0279): the owning
/// morph and the extent/viewport cached from the assembly pass (the
/// per-gesture clamp reuses the measured extent; content changes re-measure
/// at the next assembly).
#[derive(Clone)]
pub(crate) struct ScrollTarget {
    pub(crate) morph: uuid::Uuid,
    pub(crate) extent: render::Size,
    pub(crate) viewport: render::Size,
    /// The stable region key (ADR-0320): None = default `ui.morph.scroll`.
    pub(crate) region: Option<String>,
    /// Whether the view itself captured `ui.event.scrolled` (ADR-0319).
    pub(crate) intercepted: bool,
    /// The line-height snap opt-in (ADR-0321): None = pixel feel.
    pub(crate) snap: Option<f64>,
}

/// One machinery thumb section's driver entry (ADR-0317): section id ->
/// owning morph for the chrome press-select arm.
#[derive(Clone, Copy)]
pub(crate) struct ThumbTarget {
    pub(crate) morph: uuid::Uuid,
}

/// A tear-off stamp's release payload (ADR-0141): the stamped value and
/// view, and the resolved ghost/spawn size (ADR-0278) — the per-stamp
/// override, the view's declared `ui.view.tear.size`, or the stamped
/// section's own bounds. Machine Values, driver-side only: the wire
/// carries the presence flag and the resolved geometry, never the payload.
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
            scroll_slack: true,
            presented: None,
            root_children: ChildTable::default(),
            owners: std::collections::HashMap::new(),
            frame_of: std::collections::HashMap::new(),
            embed_planes: std::collections::HashMap::new(),
            board_offsets: std::collections::HashMap::new(),
            embed_frames: Vec::new(),
            tears: std::collections::HashMap::new(),
            frame_rects: Vec::new(),
            bars: std::collections::HashMap::new(),
            rings: std::collections::HashMap::new(),
            scroll_sections: std::collections::HashMap::new(),
            thumbs: std::collections::HashMap::new(),
            repl_parked: None,
            repl_running: None,
            repl_high_water,
            repl_logs: Vec::new(),
            tick_ms: None,
            fit_high_water: None,
        }
    }

    /// The assembled wake interval (ADR-0231): `None` when no presented view
    /// subscribes, else the clamped fastest subscription in milliseconds.
    pub fn tick_ms(&self) -> Option<u64> {
        self.tick_ms
    }

    /// Take the REPL evaluation `log` lines accumulated since the last
    /// web batch (the browser console mirror; the transcript entries are
    /// already committed by `append_repl_step`).
    #[cfg_attr(not(test), allow(dead_code))] // consumed by the wasm-gated shell + tests
    pub(crate) fn drain_repl_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.repl_logs)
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

    /// Sets whether the assembly pads the board and embed planes by the
    /// interactive scroll slack (half the viewport per axis, ADR-0258). On
    /// by default; the screenshot manifest's board carriers turn it off so
    /// their plane-sized canvas keeps the true extent.
    pub fn set_scroll_slack(&mut self, on: bool) {
        self.scroll_slack = on;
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
    /// nothing changed). Reads the host clock once and seeds the pass with
    /// it (ADR-0231).
    pub fn render(&mut self) -> Result<Vec<Message>, String> {
        self.render_at((crate::ids::now_ms() / 1000) as i64)
    }

    /// One render pass at an explicit ambient Unix second (ADR-0231): the
    /// pin seam for the harness and tests, and the wake entry's pass. Every
    /// view invocation in the pass reads the same seeded second through
    /// `env.unix`; no transaction is stamped by the pass itself.
    pub fn render_at(&mut self, unix: i64) -> Result<Vec<Message>, String> {
        self.machine.set_env_pass(Some(unix));
        let out = self.render_pass();
        self.machine.set_env_pass(None);
        out
    }

    /// One wake: the non-transaction render trigger (ADR-0231). A wake is a
    /// render pass with no batch behind it, stamped at the caller's Unix
    /// second; it never delivers events, executes commands, or commits. An
    /// unsubscribed board (no presented view carries `ui.view.tick`) does not
    /// re-render at all — the idle rule's driver half.
    pub fn wake(&mut self, unix: i64) -> Result<Vec<Message>, String> {
        if self.tick_ms.is_none() {
            return Ok(Vec::new());
        }
        self.render_at(unix)
    }

    /// The post-commit fit pass (ADR-0261): when a committed batch landed
    /// since the last pass, every screen's inspector morph is re-fitted by
    /// executing the in-language `demo.inspector.fit` command over its
    /// `demo.inspector.fit.height` target — but only when the target differs
    /// from the stored size, so an unchanged fit stamps no transaction. Runs
    /// before assembly (the fitted height is the height this pass paints),
    /// covers hidden chrome and non-presented screens alike, and advances
    /// its high-water mark past its own commits (closure).
    fn fit_inspectors(&mut self) -> Result<Vec<String>, String> {
        let last = self.machine.db.tx_order().last().copied();
        if last.is_some() && self.fit_high_water == last {
            return Ok(Vec::new());
        }
        let Some(inspector_view) = crate::emit::ident_of(&self.machine, "demo.inspector").ok()
        else {
            self.fit_high_water = last;
            return Ok(Vec::new());
        };
        let Some(fit_head) = crate::emit::ident_of(&self.machine, "demo.inspector.fit").ok() else {
            self.fit_high_water = last;
            return Ok(Vec::new());
        };
        if crate::emit::ident_of(&self.machine, "demo.inspector.fit.height").is_err() {
            self.fit_high_water = last;
            return Ok(Vec::new());
        }
        let Ok(view_attr) = crate::emit::ident_of(&self.machine, "ui.morph.view") else {
            self.fit_high_water = last;
            return Ok(Vec::new());
        };
        let Ok(parent_attr) = crate::emit::ident_of(&self.machine, "ui.morph.parent") else {
            self.fit_high_water = last;
            return Ok(Vec::new());
        };
        let Ok(screen_size_attr) = crate::emit::ident_of(&self.machine, "ui.screen.size") else {
            self.fit_high_water = last;
            return Ok(Vec::new());
        };
        let Ok(size_attr) = crate::emit::ident_of(&self.machine, "ui.morph.size") else {
            self.fit_high_water = last;
            return Ok(Vec::new());
        };
        // Every morph presenting the inspector view whose parent is a screen
        // (a screen carries ui.screen.size): the presented screen's chrome
        // and the dark golden's twin alike.
        let mut targets: Vec<uuid::Uuid> = self
            .machine
            .checkout
            .entities_with(view_attr)
            .into_iter()
            .filter(|morph| {
                let view_ok = self
                    .machine
                    .checkout
                    .attr_values(*morph, view_attr)
                    .into_iter()
                    .next()
                    .is_some_and(|v| ref_of(&v) == inspector_view);
                if !view_ok {
                    return false;
                }
                self.machine
                    .checkout
                    .attr_values(*morph, parent_attr)
                    .into_iter()
                    .next()
                    .is_some_and(|p| {
                        let parent = ref_of(&p);
                        !self
                            .machine
                            .checkout
                            .attr_values(parent, screen_size_attr)
                            .is_empty()
                    })
            })
            .collect();
        targets.sort_unstable();
        let mut diagnostics = Vec::new();
        for morph in targets {
            let current = self
                .machine
                .checkout
                .attr_values(morph, size_attr)
                .into_iter()
                .next()
                .and_then(|v| {
                    v.resolve_box()
                        .ok()
                        .and_then(|(_, items)| items.get(1).and_then(|h| h.resolve_float().ok()))
                });
            let target = match self.fit_target_height(morph) {
                Ok(target) => target,
                Err(why) => {
                    diagnostics.push(format!(
                        "view runtime: inspector fit for morph {morph} failed ({why}); the stored size stands"
                    ));
                    continue;
                }
            };
            let Some(target) = target else { continue };
            let already = current.is_some_and(|h| (h - target).abs() < 1e-9);
            if already {
                continue;
            }
            let cmd = Value::box_(fit_head, vec![Value::box_(morph, Vec::new())]);
            if let Err(why) = machinery_execute(&mut self.machine, cmd) {
                diagnostics.push(format!(
                    "view runtime: inspector fit for morph {morph} failed ({why}); the stored size stands"
                ));
            }
        }
        self.fit_high_water = self.machine.db.tx_order().last().copied();
        Ok(diagnostics)
    }

    /// The in-language fit target for one inspector morph (`None` when the
    /// pure helper produces no solution, the malformed-morph posture: the
    /// pass leaves the stored size alone).
    fn fit_target_height(&mut self, morph: uuid::Uuid) -> Result<Option<f64>, String> {
        let out_id = VarId::fresh();
        let out_var = Value::var_trail("h".to_string(), out_id.clone());
        let goal = Predicate::Call {
            head: "demo.inspector.fit.height".to_string(),
            args: vec![
                term(&self.machine, &out_var)?,
                term(&self.machine, &Value::box_(morph, Vec::new()))?,
            ],
        };
        let outcome = {
            let mut sols = self.machine.ask(goal, vec![("h".to_string(), out_id)]);
            match sols.next() {
                None => Ok(None),
                Some(Err(thrown)) => Err(thrown),
                Some(Ok(sol)) => Ok(sol
                    .bindings
                    .iter()
                    .find(|(n, _)| n == "h")
                    .and_then(|(_, v)| v.resolve_float().ok())),
            }
        };
        outcome.map_err(|thrown| throw_string(&mut self.machine, &thrown))
    }

    /// The render pass body (assembles, invokes, reconciles).
    fn render_pass(&mut self) -> Result<Vec<Message>, String> {
        let render_t0 = crate::perf::phases_enabled().then(std::time::Instant::now);
        // The post-commit fit pass (ADR-0261): runs over every committed
        // batch before assembly, so the fitted frame height is what this
        // pass paints (no clip flash) and a no-op suppresses to closure.
        let fit_containment = self.fit_inspectors()?;
        let scroll_slack = self.scroll_slack;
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
            None => active_screen(m, &ids)?,
        };
        let size = one_attr(m, screen, ids.screen_size, "ui.screen.size")?;
        let (vw, vh) = stored_pair(&ids, &size)
            .ok_or_else(|| "ui.screen.size is not a size value".to_string())?;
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
        // The interaction mode (ADR-0070, ADR-0314): select and marquee
        // share the board-layer windowed posture (frames opt into the
        // editing captures, rings, select arms); marquee additionally arms
        // the plane's band capture. Absent is browse.
        let mode_value = m
            .checkout
            .attr_values(screen, ids.screen_mode)
            .into_iter()
            .next()
            .map(|v| ref_of(&v));
        let select_mode =
            mode_value == Some(ids.mode_select) || mode_value == Some(ids.mode_marquee);
        let marquee_mode = mode_value == Some(ids.mode_marquee);
        // The selection names the tone upgrade in either mode (ADR-0250):
        // screen chrome is windowed in browse too, so a selected chrome's
        // bar and ring paint in the tone key. Card-many (ADR-0313): every
        // selected morph ref in the set rings; non-morph picks simply
        // never match a morph.
        let selected: std::collections::HashSet<uuid::Uuid> = m
            .checkout
            .attr_values(screen, ids.screen_selected)
            .into_iter()
            .map(|v| ref_of(&v))
            .collect();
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
        let mut containment: Vec<String> = fit_containment;
        let mut tick_ms: Option<u64> = None;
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

        // The board plane section (ADR-0055, amended by ADR-0258): positioned
        // at −ui.screen.origin, sized to the derived extent (the bounding box
        // over the board's morphs — boards carry no stored geometry) plus the
        // interactive scroll slack where enabled. Pan moves one section;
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
        let mut scroll_wire: std::collections::HashMap<Vec<usize>, crate::render::scene::Scroll> =
            std::collections::HashMap::new();
        let mut scroll_targets: Vec<(Vec<usize>, ScrollTarget)> = Vec::new();
        let mut thumb_targets: Vec<(Vec<usize>, usize, uuid::Uuid)> = Vec::new();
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
            // The interactive scroll slack (ADR-0258): half the viewport
            // per axis, so max pan centers the furthest content edge; the
            // board-carrier golden path gates it off. The resize rings
            // (ADR-0074) wrap the outermost morphs: in select mode the
            // plane grows by the stroke so their low/right bands paint
            // inside the plane's clip. pan_screen pads the pan clamp to
            // match (the client's pre-clamp reads this plane's size, so
            // the two arithmetics must agree).
            let (slack_x, slack_y) = if scroll_slack {
                (vw / 2.0, vh / 2.0)
            } else {
                (0.0, 0.0)
            };
            let ring_pad = if select_mode {
                render::RESIZE_RING_STROKE
            } else {
                0.0
            };
            let mut plane = PropBuilder::new();
            plane.set(ids.sec_position, geometry(ids.point, -ox, -oy));
            plane.set(
                ids.sec_size,
                geometry(ids.size, ew + slack_x + ring_pad, eh + slack_y + ring_pad),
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
            if marquee_mode {
                kinds.insert(Value::box_(ids.event_selected, Vec::new()), None);
            }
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
                    marquee_mode,
                    windowed: select_mode,
                    scroll_slack,
                    selected: &selected,
                    ancestors: vec![board_id],
                    path: vec![0],
                    offsets: &mut board_offsets,
                    embed_frames: &mut embed_frames,
                    embed_plane_paths: &mut embed_plane_paths,
                    tears: &mut tear_paths,
                    scroll_wire: &mut scroll_wire,
                    scroll_targets: &mut scroll_targets,
                    thumb_targets: &mut thumb_targets,
                    frames: &mut frame_rects,
                    containment: &mut containment,
                    tick_ms: &mut tick_ms,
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
                marquee_mode,
                windowed: true,
                scroll_slack,
                selected: &selected,
                ancestors: Vec::new(),
                path: Vec::new(),
                offsets: &mut board_offsets,
                embed_frames: &mut embed_frames,
                embed_plane_paths: &mut embed_plane_paths,
                tears: &mut tear_paths,
                scroll_wire: &mut scroll_wire,
                scroll_targets: &mut scroll_targets,
                thumb_targets: &mut thumb_targets,
                frames: &mut frame_rects,
                containment: &mut containment,
                tick_ms: &mut tick_ms,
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
        self.tick_ms = tick_ms;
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
        let mut msgs = self
            .reconciler
            .reconcile_with_scroll(m, &root, &scroll_wire)?;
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
        self.bars.clear();
        self.rings.clear();
        self.scroll_sections.clear();
        self.thumbs.clear();
        if let Some(paths) = self.reconciler.shadow_paths() {
            for (path, id) in paths {
                let (owner, frame, kind) = self.root_children.resolve(&path);
                if let Some(morph) = owner {
                    if frame {
                        self.frame_of.insert(morph, id);
                    }
                    self.owners.insert(id, morph);
                    match kind {
                        EntryKind::Bar => {
                            self.bars.insert(id, morph);
                        }
                        EntryKind::Ring => {
                            self.rings.insert(id, morph);
                        }
                        _ => {}
                    }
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
        // Armed scrolling sections' delivery addresses (ADR-0279): the
        // assembly recorded each armed section's absolute shadow path; the
        // reconciler's ids turn them into the section ids wheel commits
        // arrive under.
        if !scroll_targets.is_empty() {
            if let Some(paths) = self.reconciler.shadow_paths() {
                for (path, target) in &scroll_targets {
                    if let Some((_, id)) = paths.iter().find(|(p, _)| p == path) {
                        self.scroll_sections.insert(*id, target.clone());
                    }
                }
            }
        }
        // Machinery thumb sections' owning morphs (ADR-0317): the assembly
        // recorded each thumb's absolute shadow path; resolve to section ids.
        if !thumb_targets.is_empty() {
            if let Some(paths) = self.reconciler.shadow_paths() {
                for (path, _axis, morph) in &thumb_targets {
                    if let Some((_, id)) = paths.iter().find(|(p, _)| p == path) {
                        self.thumbs.insert(*id, ThumbTarget { morph: *morph });
                    }
                }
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
                EventKind::Selected { rect, extend } => {
                    let ids = Ids::resolve(m)?;
                    selection_band_commit(m, &ids, &self.frame_rects, *rect, *extend)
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
                EventKind::Selected { rect, extend } => {
                    let ids = Ids::resolve(m)?;
                    selection_band_commit(m, &ids, &self.frame_rects, *rect, *extend)
                }
                _ => Ok(Delivery::Dropped),
            };
        }

        // Machinery scroll thumbs (ADR-0317): the thumb section is chrome —
        // a press selects its owning morph at press under the ADR-0252
        // chrome rule (palette skip), consuming; the drag itself is
        // compositor-owned and commits one scrolled event on the armed
        // target, and every other event on the thumb drops.
        if let Some(thumb) = self.thumbs.get(&ev.section).copied() {
            return match &ev.kind {
                EventKind::PointerDown(_) | EventKind::PointerDownShift(_) => {
                    let ids = Ids::resolve(m)?;
                    let palette = palette_view(m, &ids, thumb.morph)?;
                    if palette {
                        Ok(Delivery::Delivered(0))
                    } else {
                        let toggle = matches!(ev.kind, EventKind::PointerDownShift(_));
                        machinery_select(m, &ids, thumb.morph, toggle, false)?;
                        Ok(Delivery::Delivered(1))
                    }
                }
                _ => Ok(Delivery::Dropped),
            };
        }

        // Armed scrolling sections (ADR-0279/0319): the scroll commit is
        // machinery's — the driver clamps the published offset against the
        // assembly-derived extent with the no-slack law (and quantizes a
        // snap-opted section) and writes the region's scroll attr
        // retract-carried. A view that explicitly captured `ui.event.scrolled`
        // intercepts: the event falls through to its handler with the
        // proposed offset verbatim (ADR-0319). Every other event on the armed
        // section (a multiline field's press/key/text stream) falls through
        // to the ordinary owner delivery.
        if let EventKind::Scrolled(p) = &ev.kind {
            if let Some(target) = self.scroll_sections.get(&ev.section).cloned() {
                if !target.intercepted {
                    scroll_morph(m, p.x, p.y, &target)?;
                    return Ok(Delivery::Delivered(1));
                }
            }
        }

        let ids = Ids::resolve(m)?;
        let Some(morph) = self.owners.get(&ev.section).copied() else {
            return Ok(Delivery::Dropped); // a section the driver did not emit
        };
        let palette = palette_view(m, &ids, morph)?;
        let is_bar = self.bars.contains_key(&ev.section);
        let is_ring = self.rings.contains_key(&ev.section);
        let is_tear = self.tears.contains_key(&ev.section);
        // The layered posture (ADR-0251): screen-parented morphs are
        // windowed in every mode; board morphs only in select mode.
        let active = active_screen(m, &ids)?;
        let screen_layer = m
            .checkout
            .attr_values(morph, ids.morph_parent)
            .into_iter()
            .next()
            .is_some_and(|p| ref_of(&p) == active);
        let windowed = screen_layer || select_mode(m)?;

        // The tear-off release (ADR-0141/0142): machinery's, for both
        // layers when stamped (the stamps exist select-mode only). The
        // resolution runs before any view-bound arm.
        if let EventKind::Torn { at, corner } = &ev.kind {
            if self.tears.is_empty() {
                return Ok(Delivery::Dropped);
            }
            let n = tear_release(
                m,
                &self.tears,
                &self.frame_rects,
                &self.board_offsets,
                ev.section,
                *at,
                *corner,
            )?;
            return Ok(Delivery::Delivered(n));
        }
        // The tear-off press (ADR-0141): a press on a drag-stamped section
        // is the tear gesture's first half — machinery's, consuming, and
        // nothing commits at the press (no select).
        if matches!(
            &ev.kind,
            EventKind::PointerDown(_) | EventKind::PointerDownShift(_)
        ) && is_tear
        {
            return Ok(Delivery::Delivered(0));
        }
        if matches!(
            &ev.kind,
            EventKind::PointerUp(_) | EventKind::PointerUpShift(_)
        ) && is_tear
        {
            return Ok(Delivery::Dropped); // the tear owns its release; Torn follows
        }

        // The chrome arms (ADR-0250/0252): bar press selects at press and
        // bar moved executes the move commit; ring press selects at press
        // and ring resized commits the resize. Bar/ring sections are never
        // view-bound: their other events (the grab's pointer.up, etc.)
        // drop rather than reach the owning morph's handler. Palette morphs
        // are full windows too, except that they skip the select write.
        if is_bar || is_ring {
            return match &ev.kind {
                EventKind::PointerDown(_) | EventKind::PointerDownShift(_) => {
                    if palette {
                        Ok(Delivery::Delivered(0))
                    } else {
                        let toggle = matches!(ev.kind, EventKind::PointerDownShift(_));
                        // A non-shift bar press on an already-selected member
                        // keeps the set through the gesture (ADR-0315): the
                        // drag that follows moves every co-member. A
                        // zero-delta release's click collapses the set.
                        if machinery_select(m, &ids, morph, toggle, is_bar)? > 0 {
                            Ok(Delivery::Delivered(1))
                        } else {
                            Ok(Delivery::Delivered(0))
                        }
                    }
                }
                EventKind::Click { .. } if is_bar => {
                    if palette {
                        Ok(Delivery::Delivered(0))
                    } else if machinery_select(m, &ids, morph, false, false)? > 0 {
                        Ok(Delivery::Delivered(1))
                    } else {
                        Ok(Delivery::Delivered(0))
                    }
                }
                EventKind::Moved(p) if is_bar => machinery_move_commit(
                    m,
                    &ids,
                    morph,
                    p,
                    &self.frame_rects,
                    &self.board_offsets,
                    &self.embed_frames,
                ),
                EventKind::Resized(r) if is_ring => {
                    // The resize commit (ADR-0074): the payload is the
                    // ring's new rect in its parent's coordinates — the
                    // frame's rect is the ring inset by the stroke.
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
                _ => Ok(Delivery::Dropped),
            };
        }

        // The body's windowed machinery arms (ADR-0251/0252): a moved
        // commit (a view's grabber-exact opt-in), a resized commit, and the
        // release-inside select arm on the grabber-addressed pointer.up.
        // Everything else falls through to the view handler — the mask is
        // inverted, so clicks, pointer streams, keys, focus pairs, scroll
        // routes, and slide commits all deliver.
        let mut machinery_selected = false;
        if windowed {
            match &ev.kind {
                EventKind::Moved(p) => {
                    return machinery_move_commit(
                        m,
                        &ids,
                        morph,
                        p,
                        &self.frame_rects,
                        &self.board_offsets,
                        &self.embed_frames,
                    );
                }
                EventKind::Resized(r) => {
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
                    return Ok(Delivery::Delivered(1));
                }
                EventKind::PointerUp(p) | EventKind::PointerUpShift(p) => {
                    // Selection timing splits by surface (ADR-0252): the
                    // chrome selected at press; the body selects at
                    // release-inside. The grabber-addressed pointer.up
                    // delivers unconditionally under a grab, so this works
                    // for morphs whose views capture no click at all. A
                    // tear-stamped grabber is the tear gesture's (its press
                    // already consumed, no select). Palette views skip the
                    // select write on both arms. Shift toggles (ADR-0314).
                    if !is_tear && !palette {
                        let (w, h) = one_attr(m, morph, ids.morph_size, "ui.morph.size")
                            .ok()
                            .and_then(|v| stored_pair(&ids, &v))
                            .unwrap_or((0.0, 0.0));
                        if p.x >= 0.0 && p.x < w && p.y >= 0.0 && p.y < h {
                            let toggle = matches!(ev.kind, EventKind::PointerUpShift(_));
                            if machinery_select(m, &ids, morph, toggle, false)? > 0 {
                                machinery_selected = true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let Some(view) = m
            .checkout
            .attr_values(morph, ids.morph_view)
            .into_iter()
            .next()
        else {
            return Ok(if machinery_selected {
                Delivery::Delivered(1)
            } else {
                Delivery::Dropped
            }); // not a morph / no view
        };
        let Some(clause) = m
            .checkout
            .attr_values(ref_of(&view), ids.view_handle)
            .into_iter()
            .next()
        else {
            return Ok(if machinery_selected {
                Delivery::Delivered(1)
            } else {
                Delivery::Dropped
            }); // no handler: undelivered is normal
        };
        let event = match &ev.kind {
            EventKind::PointerDown(p) | EventKind::PointerDownShift(p) => {
                event_box(m, "ui.event.pointer.down", p)?
            }
            EventKind::PointerMove(p) => event_box(m, "ui.event.pointer.move", p)?,
            EventKind::PointerUp(p) | EventKind::PointerUpShift(p) => {
                event_box(m, "ui.event.pointer.up", p)?
            }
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
            EventKind::Text(text) => {
                Value::box_(id(m, "ui.event.text")?, vec![Value::string(text.clone())])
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
            EventKind::Torn { .. } | EventKind::Selected { .. } => return Ok(Delivery::Dropped),
            // The slide gesture's commit (ADR-0176): the released thumb's
            // value and the slider's tag — the tagged-click shape, per-arity
            // beside the untagged one. Browse-mode machinery only, so the
            // view-bound arm is exactly where it lands.
            EventKind::Slid { value, tag } => {
                let head = id(m, "ui.event.slid")?;
                match tag {
                    Some(tag) => {
                        Value::box_(head, vec![Value::int(*value), Value::string(tag.clone())])
                    }
                    None => Value::box_(head, vec![Value::int(*value)]),
                }
            }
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
        // Handler deliveries cannot read the render environment in v1
        // (ADR-0231): suppress the ambient env for the handler's query entry,
        // restoring it after the delivery unwinds.
        let prev_blocked = m.set_env_blocked(true);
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
        drop(sols);
        m.set_env_blocked(prev_blocked);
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
        Ok(match outcome {
            Delivery::Delivered(n) if machinery_selected => Delivery::Delivered(n + 1),
            other => other,
        })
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
            let session = ref_of(&items[0]);
            self.answer_submit(session, ref_of(&items[1]), ref_of(&items[2]))?;
            return self.tail_repl(session);
        }
        if *head == next && items.len() == 1 {
            let session = ref_of(&items[0]);
            self.answer_next(session)?;
            return self.tail_repl(session);
        }
        Ok(())
    }

    /// The REPL tail-follow writer (ADR-0302): the boundary answers a
    /// submit/next by appending the transcript entries, then executes the
    /// standard `repl.session.tail(session)` command so every morph
    /// presenting the session reveals its newest bottom band through the
    /// ordinary command flow (an empty batch vetoes, writing no transaction
    /// when nothing changed).
    fn tail_repl(&mut self, session: uuid::Uuid) -> Result<(), String> {
        let cmd = {
            let m = &self.machine;
            Value::box_(
                id(m, "repl.session.tail")?,
                vec![Value::box_(session, Vec::new())],
            )
        };
        machinery_execute(&mut self.machine, cmd)?;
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
        self.commit_repl_step(session, entry, entries, env_update)?;
        self.repl_logs.extend(emitted.iter().cloned());
        Ok(())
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
    screen_active: uuid::Uuid,
    screen_size: uuid::Uuid,
    screen_origin: uuid::Uuid,
    screen_board: uuid::Uuid,
    screen_selected: uuid::Uuid,
    screen_mode: uuid::Uuid,
    screen_hidden: uuid::Uuid,
    layer_board: uuid::Uuid,
    layer_chrome: uuid::Uuid,
    mode_select: uuid::Uuid,
    mode_marquee: uuid::Uuid,
    screen_select: uuid::Uuid,
    screen_select_toggle: uuid::Uuid,
    screen_select_set: uuid::Uuid,
    screen_select_clear: uuid::Uuid,
    selection_move: uuid::Uuid,
    ui_selection: uuid::Uuid,
    selection_spawn: uuid::Uuid,
    morph_place: uuid::Uuid,
    morph_mount: uuid::Uuid,
    morph_resize: uuid::Uuid,
    ui_board: uuid::Uuid,
    board_viewport: uuid::Uuid,
    view_param_of: uuid::Uuid,
    view_tick: uuid::Uuid,
    event_pointer_down: uuid::Uuid,
    event_click: uuid::Uuid,
    event_moved: uuid::Uuid,
    event_resized: uuid::Uuid,
    event_scrolled: uuid::Uuid,
    event_selected: uuid::Uuid,
    event_any: uuid::Uuid,
    screen_theme: uuid::Uuid,
    background_style: uuid::Uuid,
    db_label: uuid::Uuid,
    morph_position: uuid::Uuid,
    morph_scroll: uuid::Uuid,
    morph_scroll_region: uuid::Uuid,
    sec_scroll_thumb: uuid::Uuid,
    ui_scroll_thumb: uuid::Uuid,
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
    ui_text: uuid::Uuid,
    text_position: uuid::Uuid,
    text_style: uuid::Uuid,
    shadow_style: uuid::Uuid,
    style_font_face: uuid::Uuid,
    style_font_size: uuid::Uuid,
    ring_tint: uuid::Uuid,
    ring_tone: uuid::Uuid,
    bar_tint: uuid::Uuid,
    bar_tone: uuid::Uuid,
    bar_label_tint: uuid::Uuid,
    bar_label_tone: uuid::Uuid,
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
            screen_active: id(m, "ui.screen.active")?,
            screen_size: id(m, "ui.screen.size")?,
            screen_origin: id(m, "ui.screen.origin")?,
            screen_board: id(m, "ui.screen.board")?,
            screen_selected: id(m, "ui.screen.selected")?,
            screen_mode: id(m, "ui.screen.mode")?,
            screen_hidden: id(m, "ui.screen.hidden")?,
            layer_board: id(m, "ui.screen.layer.board")?,
            layer_chrome: id(m, "ui.screen.layer.chrome")?,
            mode_select: id(m, "ui.screen.mode.select")?,
            mode_marquee: id(m, "ui.screen.mode.marquee")?,
            screen_select: id(m, "ui.screen.select")?,
            screen_select_toggle: id(m, "ui.screen.select.toggle")?,
            screen_select_set: id(m, "ui.screen.select.set")?,
            screen_select_clear: id(m, "ui.screen.select.clear")?,
            selection_move: id(m, "ui.selection.move")?,
            ui_selection: id(m, "ui.selection")?,
            selection_spawn: id(m, "ui.selection.spawn")?,
            morph_place: id(m, "ui.morph.place")?,
            morph_mount: id(m, "ui.morph.mount")?,
            morph_resize: id(m, "ui.morph.resize")?,
            ui_board: id(m, "ui.board")?,
            board_viewport: id(m, "ui.board.viewport")?,
            view_param_of: id(m, "ui.view.param.of")?,
            view_tick: id(m, "ui.view.tick")?,
            event_pointer_down: id(m, "ui.event.pointer.down")?,
            event_click: id(m, "ui.event.click")?,
            event_moved: id(m, "ui.event.moved")?,
            event_resized: id(m, "ui.event.resized")?,
            event_scrolled: id(m, "ui.event.scrolled")?,
            event_selected: id(m, "ui.event.selected")?,
            event_any: id(m, "ui.event.any")?,
            screen_theme: id(m, "ui.screen.theme")?,
            background_style: id(m, "ui.style.background")?,
            db_label: id(m, "db.label")?,
            morph_position: id(m, "ui.morph.position")?,
            morph_scroll: id(m, "ui.morph.scroll")?,
            morph_scroll_region: id(m, "ui.morph.scroll.region")?,
            sec_scroll_thumb: id(m, "ui.section.scroll.thumb")?,
            ui_scroll_thumb: id(m, "ui.scroll.thumb")?,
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
            ui_text: id(m, "ui.text")?,
            text_position: id(m, "ui.text.position")?,
            text_style: id(m, "ui.text.style")?,
            shadow_style: id(m, "ui.style.shadow")?,
            style_font_face: id(m, "ui.style.font_face")?,
            style_font_size: id(m, "ui.style.font_size")?,
            ring_tint: id(m, "ui.style.ring.tint")?,
            ring_tone: id(m, "ui.style.ring.tone")?,
            bar_tint: id(m, "ui.style.bar.tint")?,
            bar_tone: id(m, "ui.style.bar.tone")?,
            bar_label_tint: id(m, "ui.style.bar.label.tint")?,
            bar_label_tone: id(m, "ui.style.bar.label.tone")?,
        })
    }
}

pub(crate) fn id(m: &Machine, name: &str) -> Result<uuid::Uuid, String> {
    crate::emit::ident_of(m, name)
}

/// The active-screen resolution (ADR-0289): the entity carrying
/// `ui.screen.active`; absent means the `ui.screen.root` singleton. Two or
/// more carriers are corrupt state (the unique constraint prevents them on
/// the ordinary path) and fail the read loudly rather than choosing by sort
/// order. Pure: one checkout read, no writes.
pub(crate) fn active_screen(m: &Machine, ids: &Ids) -> Result<uuid::Uuid, String> {
    let mut carriers = m.checkout.entities_with(ids.screen_active);
    carriers.sort_unstable();
    match carriers.as_slice() {
        [] => Ok(ids.screen_root),
        [only] => Ok(*only),
        many => Err(format!(
            "ui.screen.active is carried by {} entities ({many:?}); at most one active screen is allowed",
            many.len()
        )),
    }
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
    /// The screen-wide interaction mode (select/marquee = board tool, ADR-0251/0314).
    select_mode: bool,
    /// Whether the marquee band capture arms the planes (ADR-0314).
    marquee_mode: bool,
    /// Whether the current layer is in the windowed posture (ADR-0251):
    /// screen-parented morphs in every mode; board morphs in select mode
    /// only; reset to the board posture at embed splices.
    windowed: bool,
    /// Whether the interactive scroll slack pads the planes (ADR-0258).
    scroll_slack: bool,
    selected: &'a std::collections::HashSet<uuid::Uuid>,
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
    /// Armed scrolling sections' wire state keyed by absolute shadow path
    /// (ADR-0279): offset + derived extent, passed beside the element tree
    /// to the reconciler.
    scroll_wire: &'a mut std::collections::HashMap<Vec<usize>, crate::render::scene::Scroll>,
    /// Armed scrolling sections' commit targets keyed by absolute shadow
    /// path, resolved to section ids after reconcile.
    scroll_targets: &'a mut Vec<(Vec<usize>, ScrollTarget)>,
    /// Machinery thumb sections' owning morphs keyed by absolute shadow path.
    thumb_targets: &'a mut Vec<(Vec<usize>, usize, uuid::Uuid)>,
    /// Every assembled morph frame's rect (ADR-0142): the release
    /// resolution's containment table, embeds included (their own frames
    /// are the structural spawn's targets).
    frames: &'a mut Vec<FrameRect>,
    containment: &'a mut Vec<String>,
    /// The pass's assembled wake interval (ADR-0231), coalesced across every
    /// invoked presented view: the fastest clamped `ui.view.tick(ms)`.
    tick_ms: &'a mut Option<u64>,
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

/// Record a presented view's wake subscription (ADR-0231): a `ui.view.tick`
/// int datom on the view entity, clamped to [`TICK_FLOOR`], coalesced by
/// minimum across every invoked view in the pass. Absent or malformed values
/// subscribe nothing.
fn record_tick(m: &Machine, ids: &Ids, morph: uuid::Uuid, tick_ms: &mut Option<u64>) {
    let Some(view) = m
        .checkout
        .attr_values(morph, ids.morph_view)
        .into_iter()
        .next()
    else {
        return;
    };
    let view = ref_of(&view);
    if let Some(v) = m
        .checkout
        .attr_values(view, ids.view_tick)
        .into_iter()
        .next()
    {
        if let ValueData::Int(ms) = &*v.0 {
            let rate = (*ms).max(TICK_FLOOR as i64) as u64;
            *tick_ms = Some(tick_ms.map_or(rate, |cur| cur.min(rate)));
        }
    }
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
        let (value, view, explicit) = crate::emit::drag_of(m, &drag_value, "ui.section.drag")?;
        let size_value = crate::emit::prop(m, &props, "ui.section.size")?
            .ok_or("a drag-stamped section carries no ui.section.size")?;
        let (w, h) = stored_pair(ids, &size_value)
            .ok_or("a drag-stamped section's ui.section.size is not a size")?;
        let resolved = crate::emit::tear_size_of(
            m,
            &view,
            explicit,
            render::Size::new(w, h),
            "ui.section.drag",
        )?;
        out.push((
            path.clone(),
            TearStamp {
                value,
                view,
                w: resolved.w,
                h: resolved.h,
            },
        ));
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

/// The slider-stamp walk (ADR-0176), browse mode's read of a view tree:
/// every `ui.section.slider`-stamped section gains `pointer.down` in its
/// capture set — the prop-armed control's opt-in, the slide gesture being
/// the compositor's (the view never captures, so nothing per move can reach
/// the log). Select mode leaves the tree alone: there the frame's press
/// selects and moves, and the slider section stays event-transparent.
/// Returns the rewritten tree when anything changed; unchanged subtrees ride
/// untouched (the drag walk's structural-sharing posture).
fn stamp_slider_walk(m: &Machine, ids: &Ids, tree: &Value) -> Result<Option<Value>, String> {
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
    let mut new_children: Vec<Value> = Vec::with_capacity(children_items.len());
    let mut kids_changed = false;
    for child in &children_items {
        let is_section = child
            .resolve_box()
            .map(|(h, _)| h == ids.ui_section)
            .unwrap_or(false);
        if is_section {
            match stamp_slider_walk(m, ids, child)? {
                Some(t) => {
                    new_children.push(t);
                    kids_changed = true;
                }
                None => new_children.push(child.clone()),
            }
        } else {
            new_children.push(child.clone());
        }
    }
    let mut new_props = props.clone();
    let mut stamped = false;
    if let Some(slider_value) = crate::emit::prop(m, &props, "ui.section.slider")? {
        stamped = true;
        crate::emit::slider_of(m, &slider_value, "ui.section.slider")?;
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

/// An armed scrolling section discovered in a view tree (ADR-0279): its
/// section-index path under the tree root, the content extent derived over
/// its child sections, its own viewport size, its frame-relative position,
/// and which axes overflow.
#[derive(Clone)]
struct ArmedScroll {
    rel_path: Vec<usize>,
    extent: (f64, f64),
    viewport: (f64, f64),
    position: (f64, f64),
    overflow_x: bool,
    overflow_y: bool,
    region: Option<String>,
    offset: (f64, f64),
    snap: Option<f64>,
    intercepted: bool,
}

/// Add one event kind to a section's capture prop, preserving existing
/// members (ADR-0279's assembly arming). Returns the replacement
/// `ui.capture(...)` value when the kind was absent; `None` when already
/// present (no rewrite needed).
fn add_capture_kind(
    ids: &Ids,
    props: &im::OrdMap<Value, Option<Value>>,
    kind: uuid::Uuid,
) -> Result<Option<Value>, String> {
    let capture_key = Value::box_(ids.sec_capture, Vec::new());
    let kind_box = Value::box_(kind, Vec::new());
    match props.get(&capture_key) {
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
            if set.contains_key(&kind_box) {
                Ok(None)
            } else {
                let mut with_kind = set.clone();
                with_kind.insert(kind_box, None);
                Ok(Some(Value::box_(
                    ids.ui_capture,
                    vec![Value::map(with_kind)],
                )))
            }
        }
        _ => {
            let mut set = im::OrdMap::new();
            set.insert(kind_box, None);
            Ok(Some(Value::box_(ids.ui_capture, vec![Value::map(set)])))
        }
    }
}

/// The bounding box over a subtree's child sections (ADR-0279): each
/// section's declared position and size, accumulated into `max` relative
/// to the parent origin, recursively; primitives carry no section geometry
/// and are skipped (the `ui.section.extent` law, both axes).
fn extent_walk(
    m: &Machine,
    ids: &Ids,
    tree: &Value,
    ox: f64,
    oy: f64,
    max: &mut (f64, f64),
) -> Result<(), String> {
    let Ok((head, items)) = tree.resolve_box() else {
        return Ok(());
    };
    if head != ids.ui_section {
        return Ok(());
    }
    let props = items
        .get(0)
        .ok_or("ui.section value is missing its props map")?
        .resolve_map()
        .map_err(|_| "ui.section props must be a map".to_string())?;
    let (px, py) = match crate::emit::prop(m, &props, "ui.section.position")? {
        Some(v) => stored_pair(ids, &v).unwrap_or((0.0, 0.0)),
        None => (0.0, 0.0),
    };
    let (sw, sh) = match crate::emit::prop(m, &props, "ui.section.size")? {
        Some(v) => stored_pair(ids, &v).unwrap_or((0.0, 0.0)),
        None => (0.0, 0.0),
    };
    let x = ox + px;
    let y = oy + py;
    if x + sw > max.0 {
        max.0 = x + sw;
    }
    if y + sh > max.1 {
        max.1 = y + sh;
    }
    let children = items
        .get(1)
        .ok_or("ui.section value is missing its children")?;
    let (children_head, children_items) = children
        .resolve_box()
        .map_err(|_| "ui.section children are not a list".to_string())?;
    if children_head != crate::idents::LIST {
        return Err("ui.section children are not a list".into());
    }
    for child in children_items {
        extent_walk(m, ids, &child, x, y, max)?;
    }
    Ok(())
}

/// The scroll-arming walk (ADR-0279/0320/0321): finds every
/// `ui.section.scrolling` section in the view tree, resolves its region key
/// and offset, derives its content extent over its child sections, adds
/// `ui.event.scrolled` to its capture set iff it overflows and the view did
/// not already capture it (an explicit view capture opts into interception,
/// ADR-0319; a fitted armed section captures nothing, the wheel falls
/// through), and records the armed section for the thumb and the driver's
/// commit target. Returns the rewritten tree when any capture changed.
#[allow(clippy::too_many_arguments)]
fn arm_scroll_walk(
    m: &Machine,
    ids: &Ids,
    tree: &Value,
    path: &mut Vec<usize>,
    ox: f64,
    oy: f64,
    offsets: &std::collections::HashMap<Option<String>, (f64, f64)>,
    regions: &mut std::collections::HashSet<Option<String>>,
    out: &mut Vec<ArmedScroll>,
) -> Result<Option<Value>, String> {
    let (head, items) = tree
        .resolve_box()
        .map_err(|_| "element tree node is not a box".to_string())?;
    if head != ids.ui_section {
        return Ok(None); // a primitive: no arm, no descent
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
    let (sx, sy) = match crate::emit::prop(m, &props, "ui.section.position")? {
        Some(v) => stored_pair(ids, &v).unwrap_or((0.0, 0.0)),
        None => (0.0, 0.0),
    };
    let cur_x = ox + sx;
    let cur_y = oy + sy;
    let scrolling = match crate::emit::prop(m, &props, "ui.section.scrolling")? {
        Some(v) => Some(crate::emit::scroll_key_of(m, &v, "ui.section.scrolling")?),
        None => None,
    };
    let mut new_props = props.clone();
    let mut stamped = false;
    if let Some(region) = scrolling {
        if !regions.insert(region.clone()) {
            return Err(format!(
                "duplicate scroll region key {:?} within one morph",
                region.clone().unwrap_or_default()
            ));
        }
        let (vw, vh) = match crate::emit::prop(m, &props, "ui.section.size")? {
            Some(v) => stored_pair(ids, &v).unwrap_or((0.0, 0.0)),
            None => (0.0, 0.0),
        };
        let mut extent = (0.0f64, 0.0f64);
        for child in &children_items {
            if child
                .resolve_box()
                .map(|(h, _)| h == ids.ui_section)
                .unwrap_or(false)
            {
                extent_walk(m, ids, child, 0.0, 0.0, &mut extent)?;
            }
        }
        let overflow_x = extent.0 > vw + 1e-9;
        let overflow_y = extent.1 > vh + 1e-9;
        let intercepted = capture_has_kind(ids, &props, ids.event_scrolled)?;
        if overflow_x || overflow_y {
            if let Some(new_cap) = add_capture_kind(ids, &props, ids.event_scrolled)? {
                let key = Value::box_(ids.sec_capture, Vec::new());
                new_props.insert(key, Some(new_cap));
                stamped = true;
            }
        }
        let snap = match crate::emit::prop(m, &props, "ui.section.scroll.snap")? {
            Some(v) => Some(crate::emit::float_of(&v, "ui.section.scroll.snap")?),
            None => None,
        };
        let offset = offsets.get(&region).copied().unwrap_or((0.0, 0.0));
        out.push(ArmedScroll {
            rel_path: path.clone(),
            extent,
            viewport: (vw, vh),
            position: (cur_x, cur_y),
            overflow_x,
            overflow_y,
            region,
            offset,
            snap,
            intercepted,
        });
    }
    let mut new_children: Vec<Value> = Vec::with_capacity(children_items.len());
    let mut kids_changed = false;
    let mut sec_i = 0usize;
    for child in &children_items {
        let is_section = child
            .resolve_box()
            .map(|(h, _)| h == ids.ui_section)
            .unwrap_or(false);
        if is_section {
            path.push(sec_i);
            let rewritten =
                arm_scroll_walk(m, ids, child, path, cur_x, cur_y, offsets, regions, out)?;
            path.pop();
            sec_i += 1;
            match rewritten {
                Some(t) => {
                    new_children.push(t);
                    kids_changed = true;
                }
                None => new_children.push(child.clone()),
            }
        } else {
            new_children.push(child.clone());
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

/// Whether a section's own capture set carries a kind (directly or via
/// `ui.event.any`) before the assembly's machinery arming — the view
/// interception test (ADR-0319).
fn capture_has_kind(
    ids: &Ids,
    props: &im::OrdMap<Value, Option<Value>>,
    kind: uuid::Uuid,
) -> Result<bool, String> {
    let key = Value::box_(ids.sec_capture, Vec::new());
    let Some(Some(cap)) = props.get(&key) else {
        return Ok(false);
    };
    let (head, items) = cap
        .resolve_box()
        .map_err(|_| "the capture prop is not a box".to_string())?;
    if head != ids.ui_capture || items.len() != 1 {
        return Err("the capture prop is not a ui.capture value".into());
    }
    let set = items[0]
        .resolve_map()
        .map_err(|_| "ui.capture's set is not a map".to_string())?;
    Ok(set.contains_key(&Value::box_(kind, Vec::new()))
        || set.contains_key(&Value::box_(ids.event_any, Vec::new())))
}

/// The morph's stored scroll offsets per region (ADR-0320): the default
/// `ui.morph.scroll` under None, every `ui.morph.scroll.region` entry under
/// its string key.
fn scroll_offsets(
    m: &Machine,
    ids: &Ids,
    morph: uuid::Uuid,
) -> Result<std::collections::HashMap<Option<String>, (f64, f64)>, String> {
    let mut out = std::collections::HashMap::new();
    if let Some(v) = m
        .checkout
        .attr_values(morph, ids.morph_scroll)
        .into_iter()
        .next()
    {
        out.insert(None, stored_pair(ids, &v).unwrap_or((0.0, 0.0)));
    }
    for v in m.checkout.attr_values(morph, ids.morph_scroll_region) {
        let Ok((head, items)) = v.resolve_box() else {
            continue;
        };
        if head != crate::idents::LIST || items.len() != 2 {
            continue;
        }
        let key = items[0]
            .resolve_string()
            .map_err(|_| "ui.morph.scroll.region: key is not a string".to_string())?
            .to_string();
        if key.is_empty() {
            continue;
        }
        if let Some(pt) = stored_pair(ids, &items[1]) {
            out.insert(Some(key), pt);
        }
    }
    Ok(out)
}

/// The line-quantized scroll offset (ADR-0321), mirroring
/// `ui.morph.scroll.line`: line 0's boundary is 0, line k >= 1's is
/// `3 + k * lh`, chosen by `floor((offset - 3) / lh + 0.5)` clamped at 0.
fn quantize_scroll(offset: f64, lh: f64) -> f64 {
    if offset <= 0.0 || lh <= 0.0 {
        return offset.max(0.0);
    }
    let k = ((offset - 3.0) / lh + 0.5).floor();
    if k < 1.0 { 0.0 } else { 3.0 + k * lh }
}

/// Which outset strip a machinery scroll thumb reports (ADR-0279/0280 as
/// amended): vertical rides the right-edge strip, horizontal the
/// bottom-edge strip.
#[derive(Clone, Copy)]
enum ThumbAxis {
    Vertical,
    Horizontal,
}

/// The machinery scroll thumb section (ADR-0279, ADR-0280 as amended): one
/// capture-nothing sibling after the frame, in the outset strip for the
/// overflowing axis over the ADR-0260 shadow L band -- the right edge
/// (`frame right + ring stroke`, width the shadow outset) for vertical, or
/// the bottom edge (`frame bottom + ring stroke`, height the shadow outset)
/// for horizontal. Track span is the armed viewport; the proportional thumb
/// length is visible/extent and its offset along the track the stored
/// offset's proportion, in the bar's tint/tone split. Fitted axes emit none.
fn scroll_thumb_section(
    ids: &Ids,
    armed: &ArmedScroll,
    frame: (f64, f64, f64, f64),
    tone: bool,
    axis: ThumbAxis,
) -> Option<Value> {
    let (px, py, fw, fh) = frame;
    let s = render::RESIZE_RING_STROKE;
    let d = render::CHROME_SHADOW_OUTSET;
    let offset = armed.offset;
    let (sec_x, sec_y, sec_w, sec_h, rect_x, rect_y, rect_w, rect_h) = match axis {
        ThumbAxis::Vertical => {
            let track_h = armed.viewport.1;
            let extent_h = armed.extent.1;
            if track_h <= 0.0 || extent_h <= track_h + 1e-9 {
                return None;
            }
            let thumb_h = (track_h * track_h / extent_h).clamp(0.0, track_h);
            let raw_top =
                (offset.1.max(0.0) / extent_h * track_h).clamp(0.0, (track_h - thumb_h).max(0.0));
            (
                px + fw + s,
                py + armed.position.1,
                d,
                track_h,
                0.0,
                raw_top,
                d,
                thumb_h,
            )
        }
        ThumbAxis::Horizontal => {
            let track_w = armed.viewport.0;
            let extent_w = armed.extent.0;
            if track_w <= 0.0 || extent_w <= track_w + 1e-9 {
                return None;
            }
            let thumb_w = (track_w * track_w / extent_w).clamp(0.0, track_w);
            let raw_left =
                (offset.0.max(0.0) / extent_w * track_w).clamp(0.0, (track_w - thumb_w).max(0.0));
            (
                px + armed.position.0,
                py + fh + s,
                track_w,
                d,
                raw_left,
                0.0,
                thumb_w,
                d,
            )
        }
    };
    let mut props = PropBuilder::new();
    props.set(ids.sec_position, geometry(ids.point, sec_x, sec_y));
    props.set(ids.sec_size, geometry(ids.size, sec_w, sec_h));
    let axis_name = match axis {
        ThumbAxis::Vertical => "vertical",
        ThumbAxis::Horizontal => "horizontal",
    };
    let region_text = armed.region.clone().unwrap_or_default();
    props.set(
        ids.sec_scroll_thumb,
        Value::box_(
            ids.ui_scroll_thumb,
            vec![
                Value::string(axis_name.to_string()),
                Value::string(region_text),
            ],
        ),
    );
    let mut kinds = im::OrdMap::new();
    kinds.insert(Value::box_(ids.event_pointer_down, Vec::new()), None);
    props.set(
        ids.sec_capture,
        Value::box_(ids.ui_capture, vec![Value::map(kinds)]),
    );
    let mut rect = PropBuilder::new();
    rect.set(ids.rect_position, geometry(ids.point, rect_x, rect_y));
    rect.set(ids.rect_size, geometry(ids.size, rect_w, rect_h));
    let style = if tone { ids.bar_tone } else { ids.bar_tint };
    rect.set(ids.rect_style, Value::box_(style, Vec::new()));
    Some(Value::box_(
        ids.ui_section,
        vec![
            props.into_map(),
            Value::list(vec![Value::box_(ids.ui_rect, vec![rect.into_map()])]),
        ],
    ))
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
    // The view's declared wake subscription (ADR-0231): recorded for every
    // presented view whose invocation succeeded, coalesced across the pass.
    record_tick(m, ids, morph, ctx.tick_ms);
    // The tree's machinery reads (ADR-0141/0176/0251/0252): tear stamps
    // stay select-mode-gated for both layers (tearing is an editing
    // gesture); slider arming follows interactivity and runs in every mode
    // alongside the tear stamps. The relative tear paths absolutize below,
    // once the tree child's position in the frame is known (a spliced plane
    // shifts it to child 1).
    let windowed = ctx.windowed;
    let tear_arm = ctx.select_mode;
    let mut rel_tears = Vec::new();
    let tree = if tear_arm {
        let mut stamp_path = Vec::new();
        match stamp_drag_walk(m, ids, &tree, &mut stamp_path, &mut rel_tears)? {
            Some(stamped) => stamped,
            None => tree,
        }
    } else {
        tree
    };
    let tree = match stamp_slider_walk(m, ids, &tree)? {
        Some(stamped) => stamped,
        None => tree,
    };
    // The standard inner scroll (ADR-0279/0320/0321): arm every
    // `ui.section.scrolling` section with its region's stored offset;
    // overflowing sections capture `scrolled` and get the thumb, fitted ones
    // arm nothing (unless the view itself captured `scrolled`, ADR-0319).
    let offsets = scroll_offsets(m, ids, morph)?;
    let mut armed: Vec<ArmedScroll> = Vec::new();
    let mut armed_regions: std::collections::HashSet<Option<String>> =
        std::collections::HashSet::new();
    let tree = {
        let mut arm_path = Vec::new();
        match arm_scroll_walk(
            m,
            ids,
            &tree,
            &mut arm_path,
            0.0,
            0.0,
            &offsets,
            &mut armed_regions,
            &mut armed,
        )? {
            Some(stamped) => stamped,
            None => tree,
        }
    };
    // The chrome shadow (ADR-0057, amended by ADR-0260): a machinery
    // sibling section immediately before the frame — shadow and frame rise
    // and fall together (the shadow of nothing renders nothing); a chrome
    // embed's plane splices beside the shadowed frame exactly as a plane
    // embed's does. Chrome-only: board morphs get no shadow in any mode.
    // The section holds the two capture-nothing band rects of the outset L
    // outside the ring's bottom and right edges.
    let shadow = ctx.ancestors.is_empty();
    if shadow {
        children.push(shadow_section(m, ids, morph)?);
        table.push(None, false, None);
    }
    // The machinery window bar (ADR-0250/0251): immediately before the
    // frame, outside the morph, 16px tall and frame-width wide. A bar is
    // emitted in the windowed posture only — screen chrome in every mode,
    // board morphs in select mode; for screen morphs the shadow already
    // sits before it.
    if windowed {
        let tone = ctx.selected.contains(&morph);
        children.push(bar_section(m, ids, morph, tone)?);
        table.push_kind(Some(morph), false, EntryKind::Bar, None);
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
    if windowed {
        // Windowed posture (ADR-0252 decision 2): the frame keeps ONLY the
        // press opt-in. Body presses grab the frame (so click-only buttons
        // still get a press to retarget from) while body drags commit
        // nothing — the bar owns the move gesture.
        let name = "ui.event.pointer.down";
        if !captures.iter().any(|n| n == name) {
            captures.push(name.to_string());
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
    if let Some(caret) = frame_caret(m, ids, &tree, &offsets)? {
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
            // The embed's interactive scroll slack (ADR-0258): half the
            // frame interior per axis, the same arithmetic pan_embed
            // clamps against and the client pre-clamps from this plane's
            // size.
            let interior_w = (w - 2.0 * EMBED_BORDER).max(1.0);
            let interior_h = (h - 2.0 * EMBED_BORDER).max(1.0);
            let (slack_x, slack_y) = if ctx.scroll_slack {
                (interior_w / 2.0, interior_h / 2.0)
            } else {
                (0.0, 0.0)
            };
            // The board-posture reset at an embed splice (ADR-0251): the
            // sub-board's morphs are board layer — windowed in select mode
            // only, regardless of the enclosing layer. The ring pad
            // (ADR-0074/0250) follows that posture.
            let sub_windowed = ctx.select_mode;
            let ring_pad = if sub_windowed {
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
                geometry(ids.size, ew + slack_x + ring_pad, eh + slack_y + ring_pad),
            );
            let mut kinds = im::OrdMap::new();
            kinds.insert(Value::box_(ids.event_pointer_down, Vec::new()), None);
            kinds.insert(Value::box_(ids.event_scrolled, Vec::new()), None);
            if ctx.marquee_mode {
                kinds.insert(Value::box_(ids.event_selected, Vec::new()), None);
            }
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
            let outer_windowed = ctx.windowed;
            ctx.windowed = sub_windowed;
            let sub_children = assemble_plane_children(m, ids, sub_board, ctx, &mut sub_table)?;
            ctx.windowed = outer_windowed;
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
    // The armed scrolling sections' wire state and delivery targets: the
    // absolute shadow path is the same frame + tree child path the tears
    // use, plus the section path relative to the view tree root.
    for a in &armed {
        let mut abs = tear_base.clone();
        abs.extend(&a.rel_path);
        ctx.scroll_wire.insert(
            abs.clone(),
            crate::render::scene::Scroll {
                offset: render::Point::new(a.offset.0, a.offset.1),
                extent: render::Size::new(a.extent.0, a.extent.1),
                region: a.region.clone(),
                snap: a.snap,
            },
        );
        ctx.scroll_targets.push((
            abs,
            ScrollTarget {
                morph,
                extent: render::Size::new(a.extent.0, a.extent.1),
                viewport: render::Size::new(a.viewport.0, a.viewport.1),
                region: a.region.clone(),
                intercepted: a.intercepted,
                snap: a.snap,
            },
        ));
    }
    children.push(Value::box_(
        ids.ui_section,
        vec![props.into_map(), Value::list(frame_children)],
    ));
    table.push_kind(Some(morph), true, EntryKind::Frame, child_table);
    // The resize ring (ADR-0074) follows its frame, one level down as here:
    // a machinery sibling immediately after, the same capture set, the same
    // pairing the compositor reads.
    if windowed {
        let tone = ctx.selected.contains(&morph);
        match ring_section(m, ids, morph, tone) {
            Ok(ring) => {
                children.push(ring);
                table.push_kind(Some(morph), false, EntryKind::Ring, None);
            }
            Err(why) => ctx.containment.push(format!(
                "view runtime: morph {morph} ring failed ({why}); the morph keeps its frame"
            )),
        }
    }
    // The proportional scroll thumbs (ADR-0279/0280 as amended): one
    // capture-nothing sibling per overflowing axis after the frame/ring --
    // the right-edge strip for vertical, then the bottom-edge strip for
    // horizontal -- over the shadow L's bands whenever an armed section
    // overflows that axis.
    let tone = ctx.selected.contains(&morph);
    for a in &armed {
        if a.overflow_y {
            if let Some(thumb) =
                scroll_thumb_section(ids, a, (px, py, w, h), tone, ThumbAxis::Vertical)
            {
                let thumb_index = table.entries.len();
                children.push(thumb);
                table.push(None, false, None);
                let mut abs = ctx.path.clone();
                abs.push(thumb_index);
                ctx.thumb_targets.push((abs, 0, morph));
            }
        }
        if a.overflow_x {
            if let Some(thumb) =
                scroll_thumb_section(ids, a, (px, py, w, h), tone, ThumbAxis::Horizontal)
            {
                let thumb_index = table.entries.len();
                children.push(thumb);
                table.push(None, false, None);
                let mut abs = ctx.path.clone();
                abs.push(thumb_index);
                ctx.thumb_targets.push((abs, 1, morph));
            }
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
fn frame_caret(
    m: &Machine,
    ids: &Ids,
    tree: &Value,
    scroll: &std::collections::HashMap<Option<String>, (f64, f64)>,
) -> Result<Option<Value>, String> {
    let mut found: Option<(f64, f64, Value)> = None;
    let count = caret_walk(m, ids, tree, 0.0, 0.0, scroll, &mut found)?;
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
    scroll: &std::collections::HashMap<Option<String>, (f64, f64)>,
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
    let base = (ox + sx, oy + sy);
    // An armed scrolling section translates its content by the morph's
    // stored offset; the hoisted caret rides the content, so its frame-local
    // position subtracts the offset at the scrolling ancestor.
    let region = match crate::emit::prop(m, &props, "ui.section.scrolling")? {
        Some(v) => Some(crate::emit::scroll_key_of(m, &v, "ui.section.scrolling")?),
        None => None,
    };
    let (x, y) = if let Some(region) = region {
        let off = scroll.get(&region).copied().unwrap_or((0.0, 0.0));
        (base.0 - off.0, base.1 - off.1)
    } else {
        base
    };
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
        count += caret_walk(m, ids, child, x, y, scroll, found)?;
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

/// The machinery window bar (ADR-0250/0251): a 16px sibling immediately
/// before the frame, outside the morph, frame-width wide, spanning y−16..y,
/// capturing `pointer.down` + `moved` directly (the move gesture's
/// grabber-exact opt-in) plus `click` for the zero-delta multi-selection
/// collapse (ADR-0315). One full-bleed rect in the tint/tone bar style,
/// plus the read-only window label (the layered name walk of ADR-0257) as
/// a machinery text op when the measured label plus its 4px lead pad fits
/// the bar — omitted outright when it does not, no ellipsis and no
/// truncation. Adjacency is the bar→frame pairing the compositor reads
/// (`bar_for_frame`).
fn bar_section(m: &Machine, ids: &Ids, morph: uuid::Uuid, tone: bool) -> Result<Value, String> {
    let h = render::WINDOW_BAR_HEIGHT;
    let position = one_attr(m, morph, ids.morph_position, "ui.morph.position")?;
    let size = one_attr(m, morph, ids.morph_size, "ui.morph.size")?;
    let (x, y) = stored_pair(ids, &position).ok_or("ui.morph.position is not a point")?;
    let (w, _) = stored_pair(ids, &size).ok_or("ui.morph.size is not a size")?;
    let style = if tone { ids.bar_tone } else { ids.bar_tint };
    let label_style = if tone {
        ids.bar_label_tone
    } else {
        ids.bar_label_tint
    };
    let mut props = PropBuilder::new();
    props.set(ids.sec_position, geometry(ids.point, x, y - h));
    props.set(ids.sec_size, geometry(ids.size, w, h));
    let mut kinds = im::OrdMap::new();
    kinds.insert(Value::box_(ids.event_pointer_down, Vec::new()), None);
    kinds.insert(Value::box_(ids.event_moved, Vec::new()), None);
    kinds.insert(Value::box_(ids.event_click, Vec::new()), None);
    props.set(
        ids.sec_capture,
        Value::box_(ids.ui_capture, vec![Value::map(kinds)]),
    );
    let mut rect = PropBuilder::new();
    rect.set(ids.rect_position, geometry(ids.point, 0.0, 0.0));
    rect.set(ids.rect_size, geometry(ids.size, w, h));
    rect.set(ids.rect_style, Value::box_(style, Vec::new()));
    let mut kids = vec![Value::box_(ids.ui_rect, vec![rect.into_map()])];
    // The read-only window label: omit outright when it cannot fit whole.
    let label = window_label(m, ids, morph)?;
    if !label.is_empty() {
        let metrics = style_metrics(m, ids, label_style)?;
        let width = crate::render::font::measure(&label, &metrics);
        if 4.0 + width <= w {
            let mut text = PropBuilder::new();
            text.set(ids.text_position, geometry(ids.point, 4.0, 0.0));
            text.set(ids.text_style, Value::box_(label_style, Vec::new()));
            kids.push(Value::box_(
                ids.ui_text,
                vec![text.into_map(), Value::string(label)],
            ));
        }
    }
    Ok(Value::box_(
        ids.ui_section,
        vec![props.into_map(), Value::list(kids)],
    ))
}

/// The bar label's source (ADR-0257): a layered name walk, read-only —
/// the label never edits. The morph's `db.label` wins; else the value
/// entity's `db.label_of` minus its rendered-value fallback — its
/// `db.label`, else its registered `db.ident` — with the value entity read
/// through `db.entity`'s subject rule (any box's head: a 0-item ref is the
/// entity, a completed box its head, a non-box value skips); else the
/// presenting view's registered `db.ident`; else the view uuid. `db.doc`
/// is not consulted.
fn window_label(m: &Machine, ids: &Ids, morph: uuid::Uuid) -> Result<String, String> {
    if let Some(label) = string_attr(m, morph, ids.db_label) {
        return Ok(label);
    }
    if let Some(val) = m
        .checkout
        .attr_values(morph, ids.morph_value)
        .into_iter()
        .next()
    {
        if let Ok((subject, _)) = val.resolve_box() {
            if let Some(label) = string_attr(m, subject, ids.db_label) {
                return Ok(label);
            }
            if let Some(name) = m.idents.name(&subject) {
                return Ok(name.to_string());
            }
        }
    }
    let view = one_attr(m, morph, ids.morph_view, "ui.morph.view")?;
    let view = ref_of(&view);
    Ok(m.idents
        .name(&view)
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{view}")))
}

/// An entity's stored string attr, if present and a string.
fn string_attr(m: &Machine, entity: uuid::Uuid, attr: uuid::Uuid) -> Option<String> {
    m.checkout
        .attr_values(entity, attr)
        .into_iter()
        .next()
        .and_then(|v| v.resolve_string().ok().map(|s| s.to_string()))
}

/// A stored text style's published metrics (the face table seam, ADR-0078):
/// the bar-label style entities always carry face + size, so a malformed
/// one fails the morph's assembly loudly rather than guessing.
fn style_metrics(
    m: &Machine,
    ids: &Ids,
    style: uuid::Uuid,
) -> Result<crate::render::font::FontMetrics, String> {
    let face = m
        .checkout
        .attr_values(style, ids.style_font_face)
        .into_iter()
        .next()
        .ok_or("ui.style.font_face: no value on the style entity")?;
    let face = ref_of(&face);
    let size = m
        .checkout
        .attr_values(style, ids.style_font_size)
        .into_iter()
        .next()
        .ok_or("ui.style.font_size: no value on the style entity")?;
    let size = match &*size.0 {
        ValueData::Float(f) => *f,
        ValueData::Int(i) => *i as f64,
        _ => return Err("ui.style.font_size: expected a number".into()),
    };
    let table = crate::faces::face_table(m, face)?;
    Ok(crate::render::font::metrics_for_source(
        crate::render::font::FaceSource::Derived(table),
        size,
    ))
}

/// The windowed resize ring (ADR-0074/0250): a machinery section immediately
/// after the morph's frame — the frame inflated by the 4px stroke on every
/// side, capturing `pointer.down` + `resized`. The paint is FIVE band rects
/// (left, right, bottom, and the two top corner nubs) leaving the top-mid
/// gap where the bar sits, in the tint style (tone when selected); hit
/// semantics agree with the paint (the bar-paired ring's top-mid falls
/// through to the plane). The ring is the resize gesture's hit zone and its
/// own ghost, and the frame→ring pairing is structural (`ring_for_frame`).
fn ring_section(m: &Machine, ids: &Ids, morph: uuid::Uuid, tone: bool) -> Result<Value, String> {
    let s = render::RESIZE_RING_STROKE;
    let position = one_attr(m, morph, ids.morph_position, "ui.morph.position")?;
    let size = one_attr(m, morph, ids.morph_size, "ui.morph.size")?;
    let (x, y) = stored_pair(ids, &position).ok_or("ui.morph.position is not a point")?;
    let (w, h) = stored_pair(ids, &size).ok_or("ui.morph.size is not a size")?;
    let rw = w + 2.0 * s;
    let rh = h + 2.0 * s;
    let style = if tone { ids.ring_tone } else { ids.ring_tint };
    let mut props = PropBuilder::new();
    props.set(ids.sec_position, geometry(ids.point, x - s, y - s));
    props.set(ids.sec_size, geometry(ids.size, rw, rh));
    let mut kinds = im::OrdMap::new();
    kinds.insert(Value::box_(ids.event_pointer_down, Vec::new()), None);
    kinds.insert(Value::box_(ids.event_resized, Vec::new()), None);
    props.set(
        ids.sec_capture,
        Value::box_(ids.ui_capture, vec![Value::map(kinds)]),
    );
    // The five band rects: the two top corner nubs, the left/right sides
    // from below the nubs to the bottom, and the bottom middle — the top
    // middle (where the bar sits) is the gap.
    let bands = [
        (0.0, 0.0, s, s),                        // top-left nub
        (rw - s, 0.0, s, s),                     // top-right nub
        (0.0, s, s, (rh - s).max(0.0)),          // left side
        (rw - s, s, s, (rh - s).max(0.0)),       // right side
        (s, rh - s, (rw - 2.0 * s).max(0.0), s), // bottom middle
    ];
    let mut kids = Vec::with_capacity(bands.len());
    for (bx, by, bw, bh) in bands {
        let mut rect = PropBuilder::new();
        rect.set(ids.rect_position, geometry(ids.point, bx, by));
        rect.set(ids.rect_size, geometry(ids.size, bw, bh));
        rect.set(ids.rect_style, Value::box_(style, Vec::new()));
        kids.push(Value::box_(ids.ui_rect, vec![rect.into_map()]));
    }
    Ok(Value::box_(
        ids.ui_section,
        vec![props.into_map(), Value::list(kids)],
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
    // The reference pin (ADR-0231): an isolated render is a reference path
    // (the morph-carrier golden and its tests), so its pass is seeded at
    // REFERENCE_UNIX like the driver's golden renders — a clock-bearing
    // morph's golden is deterministic and seed-stamped, never host-time.
    m.set_env_pass(Some(REFERENCE_UNIX));
    let tree = view_tree(m, &ids, morph);
    m.set_env_pass(None);
    let tree = tree?;
    let mut props = PropBuilder::new();
    props.set(ids.sec_position, geometry(ids.point, 0.0, 0.0));
    props.set(ids.sec_size, size);
    // the isolated root is the morph's frame for this render: the same
    // caret hoist the assembly applies (see `frame_caret`)
    let offsets = scroll_offsets(m, &ids, morph)?;
    if let Some(caret) = frame_caret(m, &ids, &tree, &offsets)? {
        props.set(ids.sec_caret, caret);
    }
    let screen = active_screen(m, &ids)?;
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

/// The chrome shadow's machinery section (ADR-0057, amended by ADR-0260):
/// the ring rect translated by `CHROME_SHADOW_OUTSET` down-right minus the
/// ring rect — two band rects forming an outset L outside the ring's bottom
/// and right edges, in the shadow style, capturing nothing. The section's
/// bounds are the translated ring rect; the bands sit in section-local
/// coordinates (right band then bottom band). The shadow never paints behind
/// the frame interior; the frame, bar, and ring paint after it (ADR-0057/
/// ADR-0250). The section routes nothing (strict capture-or-nothing).
fn shadow_section(m: &Machine, ids: &Ids, morph: uuid::Uuid) -> Result<Value, String> {
    let s = render::RESIZE_RING_STROKE;
    let d = render::CHROME_SHADOW_OUTSET;
    let position = one_attr(m, morph, ids.morph_position, "ui.morph.position")?;
    let size = one_attr(m, morph, ids.morph_size, "ui.morph.size")?;
    let (x, y) = stored_pair(ids, &position).ok_or("ui.morph.position is not a point")?;
    let (w, h) = stored_pair(ids, &size).ok_or("ui.morph.size is not a size")?;
    let rw = w + 2.0 * s;
    let rh = h + 2.0 * s;
    let mut props = PropBuilder::new();
    props.set(ids.sec_position, geometry(ids.point, x - s + d, y - s + d));
    props.set(ids.sec_size, geometry(ids.size, rw, rh));
    let bands = [
        (rw - d, 0.0, d, rh), // right band
        (0.0, rh - d, rw, d), // bottom band
    ];
    let mut kids = Vec::with_capacity(bands.len());
    for (bx, by, bw, bh) in bands {
        let mut rect = PropBuilder::new();
        rect.set(ids.rect_position, geometry(ids.point, bx, by));
        rect.set(ids.rect_size, geometry(ids.size, bw, bh));
        rect.set(ids.rect_style, Value::box_(ids.shadow_style, Vec::new()));
        kids.push(Value::box_(ids.ui_rect, vec![rect.into_map()]));
    }
    Ok(Value::box_(
        ids.ui_section,
        vec![props.into_map(), Value::list(kids)],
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
/// demo.mnt (the labels are the boards' `db.label`s): the showcase
/// boards first, the gallery boards after.
#[cfg(test)]
const HOME_LINKS: [&str; 29] = [
    "demo.morph.home.link.animation",
    "demo.morph.home.link.bitmaps",
    "demo.morph.home.link.boards",
    "demo.morph.home.link.branch",
    "demo.morph.home.link.buttons",
    "demo.morph.home.link.clock",
    "demo.morph.home.link.colors",
    "demo.morph.home.link.drops",
    "demo.morph.home.link.fonts",
    "demo.morph.home.link.frame",
    "demo.morph.home.link.games",
    "demo.morph.home.link.graphics",
    "demo.morph.home.link.log",
    "demo.morph.home.link.morph",
    "demo.morph.home.link.pattern",
    "demo.morph.home.link.queries",
    "demo.morph.home.link.repl",
    "demo.morph.home.link.schema",
    "demo.morph.home.link.screen",
    "demo.morph.home.link.slideshow",
    "demo.morph.home.link.song",
    "demo.morph.home.link.sound",
    "demo.morph.home.link.sources",
    "demo.morph.home.link.styles",
    "demo.morph.home.link.tests",
    "demo.morph.home.link.text",
    "demo.morph.home.link.themes",
    "demo.morph.home.link.values",
    "demo.morph.home.link.views",
];

/// a session whose demo data predates the file has its own entities under
/// the old idents, which this deliberately does not chase (seed-once: the
/// source never clobbers stored state). `#[cfg(test)]` support for the
/// allowlisted boot suite (ADR-0171 decision 7, amended by ADR-0309).
#[cfg(test)]
pub fn demo_entities(m: &Machine) -> Result<DemoSeed, String> {
    Ok(DemoSeed {
        screen: id(m, "ui.screen.root")?,
        board: id(m, "demo.board")?,
        text_board: id(m, "demo.board.text")?,
        graphics_board: id(m, "demo.board.graphics")?,
        home_doc: id(m, "demo.caption.board")?,
        home_links: HOME_LINKS
            .iter()
            .map(|name| id(m, name))
            .collect::<Result<Vec<_>, _>>()?,
        text_doc: id(m, "demo.caption.board.text")?,
        editor: id(m, "demo.editor")?,
        card: id(m, "demo.morph.text.card")?,
        gallery: id(m, "demo.morph.graphics.gallery")?,
        shape_a: id(m, "demo.morph.graphics.shape.a")?,
        shape_b: id(m, "demo.morph.graphics.shape.b")?,
        inspector: id(m, "demo.morph.chrome")?,
        repl_session: id(m, "demo.repl.session")?,
        repl: id(m, "demo.morph.repl.fresh")?,
        icon: id(m, "demo.icon")?,
        bitmap_editor: id(m, "demo.morph.bitmap.editor")?,
        font_board: id(m, "demo.board.font")?,
        font_editor: id(m, "demo.morph.font.editor")?,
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

/// Whether the morph presents a palette view (ADR-0251): the
/// `ui.view.palette` marker on the view entity survives as the one
/// selection-skip arm — the palette is a screen window like any other
/// (bar, ring, machinery move/resize, view-bound delivery), but it never
/// selects itself. The old press/dispatch exemption retired.
fn palette_view(m: &Machine, ids: &Ids, morph: uuid::Uuid) -> Result<bool, String> {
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

/// Whether the screen is in a board-tool mode (select or marquee, ADR-0070/
/// ADR-0314): both carry the windowed posture and select arms. Absent is
/// browse — the ordinary-signal convention.
fn select_mode(m: &Machine) -> Result<bool, String> {
    let ids = Ids::resolve(m)?;
    let screen = active_screen(m, &ids)?;
    Ok(m.checkout
        .attr_values(screen, ids.screen_mode)
        .into_iter()
        .next()
        .is_some_and(|v| {
            let mode = ref_of(&v);
            mode == ids.mode_select || mode == ids.mode_marquee
        }))
}

/// The viewport changed: re-point the active screen's `ui.screen.size`
/// (ADR-0289's read seam; absent marker falls back to `ui.screen.root`). A
/// boundary-internal write recorded as an ordinary frame, with the
/// resize precedent's no-op suppression: a same-EAV retract/assert pair
/// sorts assert-first inside the transaction and nets to absence — the
/// value would vanish (the viewport would render once and then fail
/// forever). Unchanged geometry commits nothing.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // consumed by the wasm-gated shell + tests
pub(crate) fn resize_active_screen(m: &mut Machine, w: f64, h: f64) -> Result<(), String> {
    use crate::db::Op;
    let ids = Ids::resolve(m)?;
    let screen = active_screen(m, &ids)?;
    let old = m
        .checkout
        .attr_values(screen, ids.screen_size)
        .into_iter()
        .next()
        .ok_or("ui.screen.size absent")?;
    let new = geometry(ids.size, w, h);
    if old == new {
        return Ok(());
    }
    let batch = vec![
        (Op::Retract, screen, ids.screen_size, old),
        (Op::Assert, screen, ids.screen_size, new),
    ];
    m.transact(batch, Value::string("resize".to_string()))
        .map_err(|e| {
            let v = builtins::write_tx_error(e);
            throw_string(m, &v)
        })?;
    Ok(())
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
    let ids = Ids::resolve(m)?;
    let screen = active_screen(m, &ids)?;
    let cmd = Value::box_(
        id(m, "ui.screen.layer.toggle")?,
        vec![
            Value::box_(screen, Vec::new()),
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
    let ids = Ids::resolve(m)?;
    let screen = active_screen(m, &ids)?;
    let cmd = Value::box_(id(m, head)?, vec![Value::box_(screen, Vec::new())]);
    machinery_execute(m, cmd)
}

/// The machinery's select write (ADR-0252): the standard
/// `ui.screen.select(screen, morph)` executed machinery-side — the
/// `pan_screen` precedent. Both selection arms (chrome press, body
/// release-inside) call this. A same-morph selection is skipped entirely:
/// `ui.screen.select`'s batch no-op-suppresses to [] but a command still
/// commits one stamp-only transaction, and that transaction would pollute
/// history (and shift the history view's rows between pointer.up and the
/// click delivered after it) on every click of an already-selected morph.
/// `preserve_member` is the bar-press posture (ADR-0315): when the morph is
/// already selected, keep the whole set so a drag moves every co-member; a
/// multi-member bar set collapses on the zero-delta click arm instead.
fn machinery_select(
    m: &mut Machine,
    ids: &Ids,
    morph: uuid::Uuid,
    toggle: bool,
    preserve_member: bool,
) -> Result<usize, String> {
    let screen = active_screen(m, ids)?;
    let current: Vec<Value> = m
        .checkout
        .attr_values(screen, ids.screen_selected)
        .into_iter()
        .collect();
    if toggle {
        let cmd = Value::box_(
            ids.screen_select_toggle,
            vec![
                Value::box_(screen, Vec::new()),
                Value::box_(morph, Vec::new()),
            ],
        );
        return machinery_execute(m, cmd);
    }
    let already = if preserve_member {
        current.iter().any(|v| ref_of(v) == morph)
    } else {
        current.len() == 1 && ref_of(&current[0]) == morph
    };
    if already {
        return Ok(0);
    }
    let cmd = Value::box_(
        ids.screen_select,
        vec![
            Value::box_(screen, Vec::new()),
            Value::box_(morph, Vec::new()),
        ],
    );
    machinery_execute(m, cmd)
}

/// The marquee band commit (ADR-0314): expand the root-space band through
/// the assembled frame walk (frames on presented boards, positive-area
/// half-open intersection, assembler order) into member morph refs and
/// execute one stamped selection-set replace or shift-extend. No-op sets
/// skip the command so no stamp-only transaction pollutes history.
fn selection_band_commit(
    m: &mut Machine,
    ids: &Ids,
    frames: &[FrameRect],
    rect: render::Rect,
    extend: bool,
) -> Result<Delivery, String> {
    let screen = active_screen(m, ids)?;
    let mut current: Vec<Value> = m
        .checkout
        .attr_values(screen, ids.screen_selected)
        .into_iter()
        .collect();
    current.sort_by(|a, b| crate::value::Value::cmp(a, b));
    let mut hits: Vec<Value> = Vec::new();
    if rect.w > 0.0 && rect.h > 0.0 {
        for f in frames {
            if f.board.is_none() {
                continue; // screen chrome: not a marquee member
            }
            let intersects = f.x < rect.x + rect.w
                && f.x + f.w > rect.x
                && f.y < rect.y + rect.h
                && f.y + f.h > rect.y;
            if intersects {
                let v = Value::box_(f.morph, Vec::new());
                if !hits.contains(&v) {
                    hits.push(v);
                }
            }
        }
    }
    let mut wanted: Vec<Value> = if extend {
        let mut out = current.clone();
        for h in hits {
            if !out.contains(&h) {
                out.push(h);
            }
        }
        out
    } else {
        hits
    };
    wanted.sort_by(|a, b| crate::value::Value::cmp(a, b));
    if wanted == current {
        return Ok(Delivery::Delivered(0));
    }
    let cmd = if wanted.is_empty() {
        Value::box_(
            ids.screen_select_clear,
            vec![Value::box_(screen, Vec::new())],
        )
    } else {
        Value::box_(
            ids.screen_select_set,
            vec![Value::box_(screen, Vec::new()), Value::list(wanted)],
        )
    };
    let n = machinery_execute(m, cmd)?;
    Ok(Delivery::Delivered(if n > 0 { n } else { 0 }))
}

/// The machinery's move commit (ADR-0070 decision 5 / ADR-0104 decision 5
/// / ADR-0143): the bar's `moved` payload places or re-parents the morph,
/// running the drop pre-pass first. Shared by the bar section arm and any
/// windowed morph's view-level moved delivery.
fn machinery_move_commit(
    m: &mut Machine,
    ids: &Ids,
    morph: uuid::Uuid,
    p: &render::Point,
    frame_rects: &[FrameRect],
    board_offsets: &std::collections::HashMap<uuid::Uuid, (f64, f64)>,
    embed_frames: &[EmbedFrameRect],
) -> Result<Delivery, String> {
    {
        // The selection move's co-member expansion (ADR-0315): when the
        // dragged morph is in a multi-morph selection, the same delta
        // applies to every selected morph ref in one stamped transaction
        // (parent-agnostic), instead of a single-morph place/reparent.
        let screen = active_screen(m, ids)?;
        let selected: Vec<Value> = m
            .checkout
            .attr_values(screen, ids.screen_selected)
            .into_iter()
            .collect();
        let anchor_selected = selected.iter().any(|v| ref_of(v) == morph);
        let morph_members = selected
            .iter()
            .filter(|v| {
                let m_id = ref_of(v);
                m.checkout
                    .attr_values(m_id, ids.morph_parent)
                    .into_iter()
                    .next()
                    .is_some()
            })
            .count();
        if anchor_selected && morph_members > 1 {
            let cmd = Value::box_(
                ids.selection_move,
                vec![
                    Value::box_(screen, Vec::new()),
                    Value::box_(morph, Vec::new()),
                    geometry(ids.point, p.x, p.y),
                ],
            );
            machinery_execute(m, cmd)?;
            return Ok(Delivery::Delivered(1));
        }
    }
    {
        let drag_parent = m
            .checkout
            .attr_values(morph, ids.morph_parent)
            .into_iter()
            .next()
            .map(|v| ref_of(&v));
        let root = drag_parent.and_then(|b| board_offsets.get(&b).copied());
        let (rx, ry) = match root {
            Some((ox, oy)) => (p.x + ox, p.y + oy),
            None => (p.x, p.y),
        };
        let n = drop_pre_pass(
            m,
            frame_rects,
            board_offsets,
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
    let plane_offset = parent.and_then(|b| board_offsets.get(&b).copied());
    let cmd = match (parent, plane_offset) {
        (Some(parent_board), Some((offx, offy))) => {
            let rx = p.x + offx;
            let ry = p.y + offy;
            let target = embed_frames.iter().fold(None, |acc, f| {
                let inside = rx >= f.x && rx < f.x + f.w && ry >= f.y && ry < f.y + f.h;
                let deeper = acc.is_none_or(|(_, d)| f.depth > d);
                if inside && deeper {
                    Some((f.board, f.depth))
                } else {
                    acc
                }
            });
            let active = active_screen(m, ids)?;
            let base = m
                .checkout
                .attr_values(active, ids.screen_board)
                .into_iter()
                .next()
                .map(|v| ref_of(&v));
            let target_board = target.map(|(b, _)| b).or(base);
            match target_board {
                Some(board) if board != parent_board => {
                    let toff = board_offsets.get(&board).copied();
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

/// The tear-off release's resolution (ADR-0141/0142/0277 as amended): the
/// stamped section's payload resolves the release — the deepest frame
/// containing the point runs its view's `ui.view.drop` clause (the
/// clause's action command the drop executes), the structural spawn when
/// the frame is an embed window (its view is `ui.board`, no drop clause —
/// the mount rule one level down), and every decline — a plain morph, a
/// chrome frame, a clause yielding zero solutions or failing — falls
/// through to the screen-parented spawn at the ghost's released top-left,
/// so a tear-off never dead-ends. No frame at all lands the same way: root
/// coordinates are already screen coordinates, and the presented board is
/// no longer a tear-off landing surface (put is the way onto a board). A
/// screen-parented spawn keeps spawn's no-selection, content-not-subject
/// posture. A section the current render stamps no longer (the mid-drag
/// re-render that dropped or moved the stamped section, ADR-0141's
/// consequences) still declines: the payload is gone, nothing to spawn.
fn tear_release(
    m: &mut Machine,
    tears: &std::collections::HashMap<u64, TearStamp>,
    frames: &[FrameRect],
    offsets: &std::collections::HashMap<uuid::Uuid, (f64, f64)>,
    section: u64,
    at: render::Point,
    corner: render::Point,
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
    if let Some(f) = target {
        if let Some(view) = m
            .checkout
            .attr_values(f.morph, ids.morph_view)
            .into_iter()
            .next()
        {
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
                let n = tear_drop(m, &ids, &clause, f.morph, lx, ly, &stamp)?;
                if n > 0 {
                    return Ok(n);
                }
                // a declined clause falls through to the screen spawn
            } else if let Some(sub_board) = embed_target(m, &ids, f.morph)? {
                // The embed window: the structural mount wins — the spawn
                // lands on the sub-board, the point converted down the
                // target's chain. The panned embed receives drops at the
                // same visual point, the viewport riding only the offset.
                if let Some(&(ox, oy)) = offsets.get(&sub_board) {
                    let pt = geometry(ids.point, corner.x - ox, corner.y - oy);
                    return tear_spawn(m, &ids, &stamp, sub_board, pt);
                }
            }
        }
    }
    // No accepting frame (no frame, plain morph, chrome, declined clause,
    // or a degraded embed): spawn on the screen layer at the ghost's
    // released top-left.
    let pt = geometry(ids.point, corner.x, corner.y);
    let screen = active_screen(m, &ids)?;
    tear_spawn(m, &ids, &stamp, screen, pt)
}

/// The drop clause's run (ADR-0142): pure, single-solution — the clause
/// recomputes the target's geometry in-language and hit-tests the local
/// point; the solution is the action command whose batch the drop
/// executes. Zero solutions: decline (absence, the ordinary signal — a
/// non-fitting drop commits nothing; the caller decides the fall-through).
/// Several solutions, or a throw: the same decline with a containment
/// diagnostic, acceptance never ambiguous.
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

/// The tear-off spawn (ADR-0142/0277): the fresh id minted at the gesture —
/// the machinery is the call site — and the standard `ui.morph.spawn`
/// executed with the stamped value, view, and resolved spawn size at the
/// resolved point, parented to the target board or the screen.
fn tear_spawn(
    m: &mut Machine,
    ids: &Ids,
    stamp: &TearStamp,
    parent: uuid::Uuid,
    pt: Value,
) -> Result<usize, String> {
    let fresh = crate::ids::now_v7();
    let is_selection = stamp
        .view
        .resolve_box()
        .map(|(h, items)| h == ids.ui_selection && items.is_empty())
        .unwrap_or(false);
    let cmd = if is_selection {
        // The portable selection snapshot (ADR-0313): the drag payload's
        // value is the member list; mint both the presenting morph and the
        // selection entity at the gesture and execute ui.selection.spawn.
        let members = stamp
            .value
            .resolve_box()
            .ok()
            .filter(|(h, _)| *h == crate::idents::LIST)
            .map(|(_, items)| items.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let fresh_sel = crate::ids::now_v7();
        Value::box_(
            ids.selection_spawn,
            vec![
                Value::box_(fresh, Vec::new()),
                Value::box_(fresh_sel, Vec::new()),
                Value::list(members),
                Value::box_(parent, Vec::new()),
                pt,
                geometry(ids.size, stamp.w, stamp.h),
            ],
        )
    } else {
        Value::box_(
            ids.morph_spawn,
            vec![
                Value::box_(fresh, Vec::new()),
                stamp.value.clone(),
                stamp.view.clone(),
                Value::box_(parent, Vec::new()),
                pt,
                geometry(ids.size, stamp.w, stamp.h),
            ],
        )
    };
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

/// The morph scroll commit (ADR-0279/0320/0321): wheel, thumb-scrub, and
/// content-drag commits on an armed section arrive with the absolute new
/// content-space offset; the driver clamps per axis to
/// `[0, max(0, extent - viewport)]` (no slack inside morph frames), applies
/// the optional line quantization on the y axis, and writes the region's
/// scroll attr retract-carried in one transaction, with no-op suppression
/// against the effective offset (absence reads (0, 0)).
fn scroll_morph(m: &mut Machine, x: f64, y: f64, target: &ScrollTarget) -> Result<(), String> {
    use crate::db::Op;
    let ids = Ids::resolve(m)?;
    let morph = target.morph;
    let max_x = (target.extent.w - target.viewport.w).max(0.0);
    let max_y = (target.extent.h - target.viewport.h).max(0.0);
    let nx = x.clamp(0.0, max_x);
    let mut ny = y.clamp(0.0, max_y);
    if let Some(lh) = target.snap {
        ny = quantize_scroll(ny, lh).clamp(0.0, max_y);
    }
    let point_val = geometry(ids.point, nx, ny);
    let (attr, old, new) = match &target.region {
        None => {
            let old = m
                .checkout
                .attr_values(morph, ids.morph_scroll)
                .into_iter()
                .next();
            (ids.morph_scroll, old, point_val)
        }
        Some(key) => {
            let old = m
                .checkout
                .attr_values(morph, ids.morph_scroll_region)
                .into_iter()
                .find(|v| {
                    v.resolve_box()
                        .ok()
                        .filter(|(h, items)| *h == crate::idents::LIST && items.len() == 2)
                        .and_then(|(_, items)| items[0].resolve_string().ok().map(|s| s == key))
                        .unwrap_or(false)
                });
            let new = Value::list(vec![Value::string(key.clone()), point_val]);
            (ids.morph_scroll_region, old, new)
        }
    };
    if let Some(o) = &old {
        if *o == new {
            return Ok(());
        }
    } else if nx == 0.0 && ny == 0.0 {
        return Ok(()); // absence reads (0, 0): writing it changes nothing
    }
    let mut batch = Vec::new();
    let named_zero = target.region.is_some() && nx == 0.0 && ny == 0.0;
    if let Some(o) = old {
        batch.push((Op::Retract, morph, attr, o));
    }
    if !named_zero {
        batch.push((Op::Assert, morph, attr, new));
    }
    if batch.is_empty() {
        return Ok(());
    }
    m.transact(batch, Value::string("scroll".to_string()))
        .map_err(|e| throw_string(m, &builtins::write_tx_error(e)))?;
    Ok(())
}

/// The pan commit (ADR-0055, amended by ADR-0258): the viewport origin is
/// database state — retracts/asserts `ui.screen.origin` in one transaction,
/// clamped against the presented board's derived extent plus half the
/// viewport per axis minus the viewport (page semantics with scroll slack:
/// `[0, max(0, (extent + viewport / 2) − viewport)]`, i.e. the furthest
/// content edge can reach viewport center), with the resize precedent's
/// no-op suppression (unchanged geometry commits nothing — a same-EAV
/// retract/assert pair would net to absence). The scroll gesture calls this
/// from the scroll commit.
pub fn pan_screen(m: &mut Machine, x: f64, y: f64) -> Result<(), String> {
    use crate::db::Op;
    let ids = Ids::resolve(m)?;
    let screen = active_screen(m, &ids)?;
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
            // The interactive scroll slack (ADR-0258) and the select-mode
            // resize rings (ADR-0074) pad the plane: the pan clamp pads to
            // match, so the furthest content edge can reach viewport center
            // and the last ring band is reachable at max pan — the client's
            // pre-clamp, which reads the plane's size, agrees.
            let pad = if select_mode(m)? {
                render::RESIZE_RING_STROKE
            } else {
                0.0
            };
            (
                (ew + vw / 2.0 + pad - vw).max(0.0),
                (eh + vh / 2.0 + pad - vh).max(0.0),
            )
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

/// The embed pan commit (ADR-0104 decision 4, amended by ADR-0258):
/// `pan_screen`'s clamped commit one level down — retract/assert
/// `ui.board.viewport` on the embed morph in one transaction, clamped
/// against the sub-board's derived extent plus half the frame interior per
/// axis minus the interior (page semantics with scroll slack: `[0, max(0,
/// (extent + interior / 2) − interior)]` per axis; no auto-clamp on content
/// shrink), with the resize precedent's no-op suppression and the
/// select-mode ring pad. Viewport state is database state: it survives
/// reload, replays across windows, and rides the ordinary log.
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
    let max_x = (ew + interior_w / 2.0 + pad - interior_w).max(0.0);
    let max_y = (eh + interior_h / 2.0 + pad - interior_h).max(0.0);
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
    let msgs = driver.render_at(REFERENCE_UNIX)?;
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
    // The golden's canvas is the plane itself, so the interactive scroll
    // slack would grow the PNG; the board-carrier path keeps the true extent
    // (ADR-0258). The screen carriers keep the slack and clip at the root.
    driver.set_scroll_slack(false);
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
    let msgs = driver.render_at(REFERENCE_UNIX)?;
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
    let msgs = driver.render_at(REFERENCE_UNIX)?;
    let root = driver
        .root_id()
        .ok_or("the driver emitted no root section")?;
    let diagnostics = driver.machine.drain_emitted();
    Ok((msgs, root, diagnostics))
}

// ---------------------------------------------------------------------------
// the fixture machine's handles (ADR-0171)

/// The fixture world's entity handles: the entries the machinery tests
/// address by name. Every one lives in `src/test_fixtures.mnt` under the
/// `fixture.*` namespace (plus the unavoidable `ui.screen.root`
/// singleton), so a machinery test resolves a world that is not the demo's
/// and a demo edit cannot move it.
#[cfg(test)]
pub(crate) struct FixtureSeed {
    pub screen: uuid::Uuid,
    pub board: uuid::Uuid,
    pub alt_board: uuid::Uuid,
    pub box_a: uuid::Uuid,
    pub box_b: uuid::Uuid,
    pub editor: uuid::Uuid,
    pub far: uuid::Uuid,
    pub chrome: uuid::Uuid,
    pub link: uuid::Uuid,
    pub doc: uuid::Uuid,
    pub card: uuid::Uuid,
    pub pane: uuid::Uuid,
    pub repl: uuid::Uuid,
    pub interleaved: uuid::Uuid,
}

/// Resolve the fixture handles after a fixture-machine load.
#[cfg(test)]
pub(crate) fn fixture_entities(m: &Machine) -> Result<FixtureSeed, String> {
    Ok(FixtureSeed {
        screen: id(m, "ui.screen.root")?,
        board: id(m, "fixture.board")?,
        alt_board: id(m, "fixture.board.alt")?,
        box_a: id(m, "fixture.morph.box.a")?,
        box_b: id(m, "fixture.morph.box.b")?,
        editor: id(m, "fixture.morph.editor")?,
        far: id(m, "fixture.morph.far")?,
        chrome: id(m, "fixture.morph.chrome")?,
        link: id(m, "fixture.morph.link")?,
        doc: id(m, "fixture.morph.doc")?,
        card: id(m, "fixture.morph.card")?,
        pane: id(m, "fixture.morph.pane")?,
        repl: id(m, "fixture.morph.repl")?,
        interleaved: id(m, "fixture.morph.interleaved")?,
    })
}

#[cfg(test)]
mod driver_tests {
    use super::*;
    use crate::emit::expect;
    use crate::interp::machine::Solution;
    use crate::render::{Compositor, Event, EventKind};

    /// The fixture driver: the fixture machine cloned out of the run-shared
    /// template (ADR-0087's seam, ADR-0171's source).
    fn driver() -> Driver {
        Driver::new(crate::glossary::fixture_machine())
    }

    /// The boundary guardrail (ADR-0171): the fixture-only module may not
    /// name a demo entity ident or resolve the demo handles. The module is
    /// scanned from its own source, so a future fixture test that reaches
    /// back into application content fails here rather than coupling
    /// silently. The boot suite is the deliberate exception outside this
    /// module; `render/mod.rs`'s route corpus is fixture-only (ADR-0309).
    #[test]
    fn the_fixture_module_names_no_demo_entity() {
        let needle = concat!("de", "mo.");
        let handles = concat!("demo_", "entities");
        let source = include_str!("runtime.rs");
        let start = source
            .find("mod driver_tests {")
            .expect("the fixture module is in this file");
        let rest = &source[start..];
        let end = rest
            .find("\n}\n")
            .expect("the fixture module has a top-level close");
        let module = &rest[..end];
        assert!(
            !module.contains(needle),
            "the fixture module names an application entity: {:?}",
            module
                .match_indices(needle)
                .map(|(i, _)| &module[i.saturating_sub(40)..(i + 40).min(module.len())])
                .collect::<Vec<_>>()
        );
        assert!(
            !module.contains(handles),
            "the fixture module resolves the application handles"
        );
    }

    /// Transacts a fresh morph presenting a fixture view with the given
    /// geometry and value, parented to `parent_ident` (the outset-shadow tests).
    fn add_morph(
        d: &mut Driver,
        parent_ident: &str,
        view_ident: &str,
        value: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> uuid::Uuid {
        let ids = Ids::resolve(&d.machine).expect("ids");
        let parent = id(&d.machine, parent_ident).expect("parent ident");
        let view = id(&d.machine, view_ident).expect("view ident");
        let morph = uuid::Uuid::now_v7();
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        morph,
                        crate::idents::DB_IDENT,
                        Value::string(format!("fixture_morph_test_{morph}")),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_view,
                        Value::box_(view, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_position,
                        geometry(ids.point, x, y),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_size,
                        geometry(ids.size, w, h),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_parent,
                        Value::box_(parent, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_value,
                        Value::string(value.to_string()),
                    ),
                ],
                Value::string("test surface morph".into()),
            )
            .expect("the test morph commits");
        morph
    }

    /// Transacts a fresh morph presenting a fixture view on an already
    /// resolved parent entity (the embed host rig has no ident).
    fn add_morph_on(
        d: &mut Driver,
        parent: uuid::Uuid,
        view_ident: &str,
        value: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> uuid::Uuid {
        let ids = Ids::resolve(&d.machine).expect("ids");
        let view = id(&d.machine, view_ident).expect("view ident");
        let morph = uuid::Uuid::now_v7();
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        morph,
                        crate::idents::DB_IDENT,
                        Value::string(format!("fixture_morph_test_{morph}")),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_view,
                        Value::box_(view, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_position,
                        geometry(ids.point, x, y),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_size,
                        geometry(ids.size, w, h),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_parent,
                        Value::box_(parent, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_value,
                        Value::string(value.to_string()),
                    ),
                ],
                Value::string("test surface morph".into()),
            )
            .expect("the test morph commits");
        morph
    }

    /// The first drag-stamped section in the subtree rooted at `id` (the
    /// fixture tear views put one on their frame's cell).
    fn find_drag_in(comp: &Compositor, id: render::Id) -> Option<render::Id> {
        let sec = comp.section(id)?;
        if sec.drag {
            return Some(id);
        }
        for child in &sec.children {
            if let Some(found) = find_drag_in(comp, *child) {
                return Some(found);
            }
        }
        None
    }

    /// Drives one tear-off drag through the compositor: press at `press`,
    /// move/release at `dest`, deliver the press and the `torn` commit.
    fn tear_drag(
        d: &mut Driver,
        comp: &mut Compositor,
        press: render::Point,
        dest: render::Point,
    ) -> EventKind {
        let hit = comp.pointer_down(press).expect("the tear press hits");
        let _ = hit;
        for ev in comp.take_events() {
            d.deliver(&ev)
                .expect("the press delivery runs")
                .delivered_or_panic();
        }
        comp.pointer_move(dest);
        comp.pointer_up(dest);
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn { .. }))
            .expect("the tear drag commits a torn event");
        let kind = torn.kind.clone();
        d.deliver(&torn)
            .expect("the torn delivery runs")
            .delivered_or_panic();
        kind
    }

    /// Collects every text op's string in the tree under `id` (draw-op
    /// order, depth-first) — the clock tests' content probe.
    fn texts_in(comp: &Compositor, id: render::Id, out: &mut Vec<String>) {
        if let Some(ops) = comp.section_ops(id) {
            for op in ops {
                if let render::DrawOp::Text { text, .. } = op {
                    out.push(text.clone());
                }
            }
        }
        if let Some(sec) = comp.section(id) {
            for child in &sec.children {
                texts_in(comp, *child, out);
            }
        }
    }

    /// Every protocol text string in the compositor's live tree.
    fn all_texts(comp: &Compositor, root: render::Id) -> Vec<String> {
        let mut out = Vec::new();
        texts_in(comp, root, &mut out);
        out
    }

    /// The shadow sibling immediately before a screen morph's frame in the
    /// root's children (ADR-0057/ADR-0260's interleaved emission).
    fn shadow_before(comp: &Compositor, d: &Driver, frame: render::Id) -> render::Id {
        let root = d.root_id().expect("root");
        let kids = &comp.section(root).expect("root").children;
        let idx = kids
            .iter()
            .position(|c| *c == frame)
            .expect("the frame is a root child");
        assert!(
            idx >= 2,
            "the frame has a shadow then a window bar before it"
        );
        kids[idx - 2]
    }

    /// Finds a tagged section in the compositor tree, returning its id and
    /// absolute (canvas-plane) bounds — the test-side half of the tag
    /// locator over the real emitted log.
    fn tagged_bounds(
        comp: &Compositor,
        id: render::Id,
        tag: &str,
        origin_x: f64,
        origin_y: f64,
    ) -> Option<(render::Id, f64, f64, f64, f64)> {
        let sec = comp.section(id)?;
        let x = origin_x + sec.position.x;
        let y = origin_y + sec.position.y;
        if sec.tag.as_deref() == Some(tag) {
            return Some((id, x, y, sec.size.w, sec.size.h));
        }
        for child in &sec.children {
            if let Some(found) = tagged_bounds(comp, *child, tag, x, y) {
                return Some(found);
            }
        }
        None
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
    fn scroll_arm_commit_and_thumb_end_to_end() {
        // ADR-0279: an overflowing armed section derives its extent over the
        // child sections, captures scrolled, commits through the driver with
        // the no-slack clamp, paints translated by the stored offset, and
        // gains one capture-nothing thumb sibling in the outset band.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.view",
            "x",
            30.0,
            40.0,
            120.0,
            40.0,
        );
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        assert!(comp.take_warnings().is_empty(), "clean paint");
        let frame = d.frame_of[&morph];
        let view_root = comp.section(frame).expect("frame").children[0];
        let armed = comp.section(view_root).expect("view root").children[0];
        let scroll = comp
            .section(armed)
            .expect("armed section")
            .scroll
            .clone()
            .expect("the armed section carries scroll state");
        assert_eq!(scroll.extent, render::Size::new(120.0, 100.0));
        assert_eq!(scroll.offset, render::Point::new(0.0, 0.0));
        assert!(
            comp.section(armed)
                .expect("armed")
                .capture
                .iter()
                .any(|k| k == "ui.event.scrolled"),
            "the overflowing section captures scrolled"
        );
        // the thumb sibling sits in the right-edge outset band: frame right
        // + ring stroke, width the shadow outset, beside the armed viewport.
        let plane = d.board_plane_id().expect("plane");
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        let pos = plane_kids
            .iter()
            .position(|id| *id == frame)
            .expect("frame in plane");
        let thumb_id = plane_kids[pos + 1];
        let thumb_sec = comp.section(thumb_id).expect("thumb sibling");
        assert_eq!(thumb_sec.position, render::Point::new(154.0, 40.0));
        assert_eq!(thumb_sec.size, render::Size::new(4.0, 40.0));
        assert_eq!(
            thumb_sec.capture,
            vec!["ui.event.pointer.down".to_string()],
            "the thumb captures its scrub press"
        );
        let thumb_ops = comp.section_ops(thumb_id).expect("thumb draw");
        assert_eq!(thumb_ops.len(), 1, "one proportional thumb rect");

        // Wheel routing finds the armed section at a point inside the morph.
        let flat = comp
            .hit_test(render::Point::new(40.0, 50.0), "ui.event.scrolled")
            .expect("armed section wins the scroll route");
        assert_eq!(flat.id, armed);

        // Commit through the compositor event queue and driver delivery:
        // clamps to max(0, extent - viewport) = 60 with no slack.
        comp.scroll_commit(
            render::Point::new(40.0, 50.0),
            render::Point::new(0.0, 999.0),
            None,
        );
        let events = comp.take_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].section, armed);
        d.deliver(&events[0])
            .expect("delivery")
            .delivered_or_panic();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let stored = d
            .machine
            .checkout
            .attr_values(morph, ids.morph_scroll)
            .into_iter()
            .next()
            .and_then(|v| stored_pair(&ids, &v));
        assert_eq!(stored, Some((0.0, 60.0)), "clamped to max 60");
        let msgs = d.render().expect("render after commit");
        comp.apply_log(&msgs);
        let moved = comp
            .section(armed)
            .expect("armed")
            .scroll
            .clone()
            .expect("scroll state");
        assert_eq!(moved.offset, render::Point::new(0.0, 60.0));
        // the thumb top follows the offset's proportion: 60/100 * 40 = 24
        let ops = comp.section_ops(thumb_id).expect("thumb draw");
        match &ops[0] {
            render::DrawOp::Rect { position, size, .. } => {
                assert_eq!(position.y, 24.0);
                assert_eq!(size.h, 16.0, "visible/extent fraction of the track");
            }
            other => panic!("expected thumb rect, got {other:?}"),
        }
        // no-op suppression: a same-offset commit stamps nothing
        let txs_before = d.machine.db.tx_order().len();
        d.deliver(&render::Event {
            section: armed,
            kind: EventKind::Scrolled(render::Point::new(0.0, 60.0)),
        })
        .expect("delivery")
        .delivered_or_panic();
        assert_eq!(
            d.machine.db.tx_order().len(),
            txs_before,
            "no-op suppressed"
        );
    }

    #[test]
    fn scroll_thumb_tone_follows_selection_in_select_mode() {
        // ADR-0280: the thumb uses the bar's tint/tone split (tone when the
        // morph is selected), paints in select mode as well as browse, and
        // remains capture-nothing beside the ring.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.wide.view",
            "x",
            30.0,
            40.0,
            120.0,
            40.0,
        );
        let ids = Ids::resolve(&d.machine).expect("ids");
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        seed.screen,
                        ids.screen_mode,
                        Value::box_(ids.mode_select, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        seed.screen,
                        ids.screen_selected,
                        Value::box_(morph, Vec::new()),
                    ),
                ],
                Value::string("select the scroll fixture".into()),
            )
            .expect("select commits");
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame = d.frame_of[&morph];
        let plane = d.board_plane_id().expect("plane");
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        let frame_pos = plane_kids
            .iter()
            .position(|id| *id == frame)
            .expect("frame in plane");
        // frame is followed by the ring and then the vertical and horizontal
        // thumb siblings
        let mut vertical_id = 0;
        let mut horizontal_id = 0;
        for id in &plane_kids[frame_pos + 1..] {
            let s = comp.section(*id).expect("sibling");
            if s.position == render::Point::new(154.0, 40.0)
                && s.size == render::Size::new(4.0, 40.0)
            {
                vertical_id = *id;
            } else if s.position == render::Point::new(30.0, 84.0)
                && s.size == render::Size::new(120.0, 4.0)
            {
                horizontal_id = *id;
            } else {
                continue;
            }
            assert_eq!(
                s.capture,
                vec!["ui.event.pointer.down".to_string()],
                "thumb captures its scrub press in select mode"
            );
        }
        assert_ne!(vertical_id, 0, "the vertical thumb sibling emits");
        assert_ne!(horizontal_id, 0, "the horizontal thumb sibling emits");
        let tone_id = d
            .reconciler
            .resource_id(ids.bar_tone)
            .expect("bar tone resource");
        for (name, thumb_id) in [("vertical", vertical_id), ("horizontal", horizontal_id)] {
            match &comp.section_ops(thumb_id).expect("thumb draw")[0] {
                render::DrawOp::Rect { style, .. } => {
                    assert_eq!(*style, tone_id, "{name} thumb takes the bar's tone");
                }
                other => panic!("expected thumb rect, got {other:?}"),
            }
        }
    }

    #[test]
    fn scroll_horizontal_thumb_geometry_and_commit() {
        // ADR-0280 as amended: a horizontally overflowing armed section emits
        // one capture-nothing proportional thumb in the bottom-edge outset
        // strip over the shadow L's bottom band; a fitted vertical axis emits
        // no vertical thumb, and the stored offset moves the thumb along its
        // track.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.wide.view",
            "x",
            30.0,
            40.0,
            120.0,
            80.0,
        );
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let ids = Ids::resolve(&d.machine).expect("ids");
        let frame = d.frame_of[&morph];
        let view_root = comp.section(frame).expect("frame").children[0];
        let armed = comp.section(view_root).expect("view root").children[0];
        let scroll = comp
            .section(armed)
            .expect("armed section")
            .scroll
            .clone()
            .expect("the armed section carries scroll state");
        assert_eq!(scroll.extent, render::Size::new(200.0, 60.0));
        let plane = d.board_plane_id().expect("plane");
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        let pos = plane_kids
            .iter()
            .position(|id| *id == frame)
            .expect("frame in plane");
        // horizontal-only overflow: the next sibling is the horizontal thumb
        let thumb_id = plane_kids[pos + 1];
        let thumb_sec = comp.section(thumb_id).expect("thumb sibling");
        assert_eq!(
            thumb_sec.position,
            render::Point::new(30.0, 124.0),
            "bottom-edge outset strip below the frame and ring"
        );
        assert_eq!(thumb_sec.size, render::Size::new(120.0, 4.0));
        assert_eq!(
            thumb_sec.capture,
            vec!["ui.event.pointer.down".to_string()],
            "the thumb captures its scrub press"
        );
        let tint = d
            .reconciler
            .resource_id(ids.bar_tint)
            .expect("bar tint resource");
        let ops = comp.section_ops(thumb_id).expect("thumb draw");
        assert_eq!(ops.len(), 1, "one proportional thumb rect");
        match &ops[0] {
            render::DrawOp::Rect {
                position,
                size,
                style,
            } => {
                assert_eq!(*position, render::Point::new(0.0, 0.0));
                assert_eq!(*size, render::Size::new(72.0, 4.0));
                assert_eq!(*style, tint);
            }
            other => panic!("expected thumb rect, got {other:?}"),
        }
        // Commit through the compositor: clamps to max(0, 200 - 120) = 80.
        comp.scroll_commit(
            render::Point::new(40.0, 50.0),
            render::Point::new(999.0, 0.0),
            None,
        );
        let events = comp.take_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].section, armed);
        d.deliver(&events[0])
            .expect("delivery")
            .delivered_or_panic();
        let stored = d
            .machine
            .checkout
            .attr_values(morph, ids.morph_scroll)
            .into_iter()
            .next()
            .and_then(|v| stored_pair(&ids, &v));
        assert_eq!(stored, Some((80.0, 0.0)), "clamped to max 80");
        let msgs = d.render().expect("render after commit");
        comp.apply_log(&msgs);
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        let pos = plane_kids
            .iter()
            .position(|id| *id == frame)
            .expect("frame in plane");
        let thumb_id = plane_kids[pos + 1];
        let ops = comp.section_ops(thumb_id).expect("thumb draw");
        match &ops[0] {
            render::DrawOp::Rect { position, size, .. } => {
                assert_eq!(position.x, 48.0);
                assert_eq!(position.y, 0.0);
                assert_eq!(size.w, 72.0, "visible/extent fraction of the track");
                assert_eq!(size.h, 4.0);
            }
            other => panic!("expected thumb rect, got {other:?}"),
        }
    }

    #[test]
    fn scroll_both_axes_emit_two_thumbs_and_commit() {
        // ADR-0280 as amended: vertical then horizontal thumb siblings emit
        // for a both-axes overflowing armed section, each following its own
        // axis's offset and clamped commit.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.wide.view",
            "x",
            30.0,
            40.0,
            120.0,
            40.0,
        );
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let ids = Ids::resolve(&d.machine).expect("ids");
        let frame = d.frame_of[&morph];
        let view_root = comp.section(frame).expect("frame").children[0];
        let armed = comp.section(view_root).expect("view root").children[0];
        let scroll = comp
            .section(armed)
            .expect("armed section")
            .scroll
            .clone()
            .expect("the armed section carries scroll state");
        assert_eq!(scroll.extent, render::Size::new(200.0, 60.0));
        let plane = d.board_plane_id().expect("plane");
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        let pos = plane_kids
            .iter()
            .position(|id| *id == frame)
            .expect("frame in plane");
        let vertical_id = plane_kids[pos + 1];
        let horizontal_id = plane_kids[pos + 2];
        let vertical = comp.section(vertical_id).expect("vertical thumb");
        let horizontal = comp.section(horizontal_id).expect("horizontal thumb");
        assert_eq!(vertical.position, render::Point::new(154.0, 40.0));
        assert_eq!(vertical.size, render::Size::new(4.0, 40.0));
        assert_eq!(horizontal.position, render::Point::new(30.0, 84.0));
        assert_eq!(horizontal.size, render::Size::new(120.0, 4.0));
        assert_eq!(
            vertical.capture,
            vec!["ui.event.pointer.down".to_string()],
            "vertical captures its scrub press"
        );
        assert_eq!(
            horizontal.capture,
            vec!["ui.event.pointer.down".to_string()],
            "horizontal captures its scrub press"
        );
        match &comp.section_ops(vertical_id).expect("vertical draw")[0] {
            render::DrawOp::Rect { position, size, .. } => {
                assert_eq!(position.y, 0.0);
                assert_eq!(size.h, 40.0 * 40.0 / 60.0);
            }
            other => panic!("expected vertical thumb rect, got {other:?}"),
        }
        match &comp.section_ops(horizontal_id).expect("horizontal draw")[0] {
            render::DrawOp::Rect { position, size, .. } => {
                assert_eq!(position.x, 0.0);
                assert_eq!(size.w, 120.0 * 120.0 / 200.0);
            }
            other => panic!("expected horizontal thumb rect, got {other:?}"),
        }
        comp.scroll_commit(
            render::Point::new(40.0, 50.0),
            render::Point::new(999.0, 999.0),
            None,
        );
        let events = comp.take_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].section, armed);
        d.deliver(&events[0])
            .expect("delivery")
            .delivered_or_panic();
        let stored = d
            .machine
            .checkout
            .attr_values(morph, ids.morph_scroll)
            .into_iter()
            .next()
            .and_then(|v| stored_pair(&ids, &v));
        assert_eq!(stored, Some((80.0, 20.0)), "clamped per axis");
        let msgs = d.render().expect("render after commit");
        comp.apply_log(&msgs);
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        let pos = plane_kids
            .iter()
            .position(|id| *id == frame)
            .expect("frame in plane");
        let vertical_id = plane_kids[pos + 1];
        let horizontal_id = plane_kids[pos + 2];
        match &comp.section_ops(vertical_id).expect("vertical draw")[0] {
            render::DrawOp::Rect { position, .. } => {
                let expected_top = 20.0 / 60.0 * 40.0;
                assert!(
                    (position.y - expected_top).abs() < 1e-9,
                    "vertical thumb top {position:?} follows offset"
                );
            }
            other => panic!("expected vertical thumb rect, got {other:?}"),
        }
        match &comp.section_ops(horizontal_id).expect("horizontal draw")[0] {
            render::DrawOp::Rect { position, .. } => {
                assert_eq!(position.x, 48.0);
            }
            other => panic!("expected horizontal thumb rect, got {other:?}"),
        }
    }

    #[test]
    fn fitted_armed_section_captures_nothing_and_wheel_falls_through() {
        // ADR-0279 decision 6: an armed section whose extent fits its
        // viewport arms nothing, so the wheel falls through to the plane.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let fitted = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.view",
            "x",
            30.0,
            40.0,
            120.0,
            120.0,
        );
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame = d.frame_of[&fitted];
        let view_root = comp.section(frame).expect("frame").children[0];
        let armed = comp.section(view_root).expect("view root").children[0];
        assert!(comp.section(armed).expect("armed").scroll.is_some());
        assert!(
            !comp
                .section(armed)
                .expect("armed")
                .capture
                .iter()
                .any(|k| k == "ui.event.scrolled"),
            "the fitted section captures nothing"
        );
        let hit = comp
            .hit_test(render::Point::new(40.0, 50.0), "ui.event.scrolled")
            .expect("the plane catches a miss");
        assert_eq!(
            Some(hit.id),
            d.board_plane_id(),
            "the wheel routes to the plane, not the fitted section"
        );
    }

    #[test]
    fn per_region_offsets_commit_independently_and_emit_stacked_thumbs() {
        // ADR-0320: two armed sections in one morph carry independent named
        // offsets, the unkeyed default attr stays untouched, and each emits
        // its own thumb in its own track span.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.regions",
            "x",
            30.0,
            40.0,
            120.0,
            60.0,
        );
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame = d.frame_of[&morph];
        let view_root = comp.section(frame).expect("frame").children[0];
        let kids = comp.section(view_root).expect("view root").children.clone();
        assert_eq!(kids.len(), 2, "two armed regions under the root");
        let (top, bottom) = (kids[0], kids[1]);
        let top_scroll = comp.section(top).expect("top").scroll.clone().unwrap();
        assert_eq!(top_scroll.region.as_deref(), Some("top"));
        assert_eq!(top_scroll.extent, render::Size::new(120.0, 60.0));
        let bottom_scroll = comp
            .section(bottom)
            .expect("bottom")
            .scroll
            .clone()
            .unwrap();
        assert_eq!(bottom_scroll.region.as_deref(), Some("bottom"));
        assert_eq!(bottom_scroll.extent, render::Size::new(120.0, 60.0));

        // route to top by hit-test and commit a named offset
        let hit = comp
            .hit_test(render::Point::new(40.0, 50.0), "ui.event.scrolled")
            .expect("top region catches the wheel");
        assert_eq!(hit.id, top);
        comp.scroll_commit(
            render::Point::new(40.0, 50.0),
            render::Point::new(0.0, 15.0),
            None,
        );
        let evs = comp.take_events();
        assert_eq!(evs.len(), 1);
        d.deliver(&evs[0]).expect("deliver").delivered_or_panic();

        let ids = Ids::resolve(&d.machine).expect("ids");
        let regions: Vec<(String, Value)> = d
            .machine
            .checkout
            .attr_values(morph, ids.morph_scroll_region)
            .into_iter()
            .map(|v| {
                let (_, items) = v.resolve_box().unwrap();
                (
                    items[0].resolve_string().unwrap().to_string(),
                    items[1].clone(),
                )
            })
            .collect();
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].0, "top");
        assert_eq!(
            stored_pair(&ids, &regions[0].1),
            Some((0.0, 15.0)),
            "top region stored its offset"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(morph, ids.morph_scroll)
                .is_empty(),
            "the unkeyed default attr is untouched"
        );

        // commit bottom independently through a direct event
        d.deliver(&render::Event {
            section: bottom,
            kind: EventKind::Scrolled(render::Point::new(0.0, 20.0)),
        })
        .expect("deliver bottom")
        .delivered_or_panic();
        let msgs = d.render().expect("render");
        comp.apply_log(&msgs);
        let kids = comp.section(view_root).expect("view root").children.clone();
        assert_eq!(
            comp.section(kids[0])
                .unwrap()
                .scroll
                .as_ref()
                .unwrap()
                .offset,
            render::Point::new(0.0, 15.0)
        );
        assert_eq!(
            comp.section(kids[1])
                .unwrap()
                .scroll
                .as_ref()
                .unwrap()
                .offset,
            render::Point::new(0.0, 20.0)
        );
        // two stacked vertical thumb sections, each targeting its region and
        // capturing its scrub press
        let plane = d.board_plane_id().expect("plane");
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        let pos = plane_kids.iter().position(|id| *id == frame).unwrap();
        let mut thumbs = Vec::new();
        for id in &plane_kids[pos + 1..] {
            if let Some(desc) = comp.section(*id).and_then(|s| s.scroll_thumb.clone()) {
                let sec = comp.section(*id).unwrap();
                assert_eq!(
                    sec.capture,
                    vec!["ui.event.pointer.down".to_string()],
                    "thumb captures its scrub press"
                );
                thumbs.push((desc.region, sec.position, sec.size));
            }
        }
        assert_eq!(thumbs.len(), 2, "one vertical thumb per overflowing region");
        assert_eq!(thumbs[0].0.as_deref(), Some("top"));
        assert_eq!(thumbs[0].1, render::Point::new(154.0, 40.0));
        assert_eq!(thumbs[0].2, render::Size::new(4.0, 30.0));
        assert_eq!(thumbs[1].0.as_deref(), Some("bottom"));
        assert_eq!(thumbs[1].1, render::Point::new(154.0, 70.0));
        assert_eq!(thumbs[1].2, render::Size::new(4.0, 30.0));
    }

    #[test]
    fn view_captured_scroll_intercepts_and_receives_the_proposed_offset() {
        // ADR-0319: the view's own capture of ui.event.scrolled makes the
        // driver deliver the proposed offset verbatim instead of clamping
        // and writing ui.morph.scroll itself.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.intercept",
            "x",
            30.0,
            40.0,
            120.0,
            40.0,
        );
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame = d.frame_of[&morph];
        let view_root = comp.section(frame).expect("frame").children[0];
        let armed = comp.section(view_root).expect("view root").children[0];
        assert!(comp.section(armed).unwrap().scroll.is_some());
        assert!(
            comp.section(armed)
                .unwrap()
                .capture
                .iter()
                .any(|k| k == "ui.event.scrolled")
        );
        // proposed offset 999 is not clamped by the driver; the handler
        // receives it verbatim and writes the value itself
        comp.scroll_commit(
            render::Point::new(40.0, 50.0),
            render::Point::new(0.0, 999.0),
            None,
        );
        let evs = comp.take_events();
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].section, armed);
        d.deliver(&evs[0]).expect("deliver").delivered_or_panic();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let stored = d
            .machine
            .checkout
            .attr_values(morph, ids.morph_scroll)
            .into_iter()
            .next()
            .and_then(|v| stored_pair(&ids, &v));
        assert_eq!(
            stored,
            Some((0.0, 999.0)),
            "view handler received raw proposed offset"
        );
    }

    #[test]
    fn line_quantized_scroll_snaps_on_commit() {
        // ADR-0321: a section opting into snap commits quantized y boundaries
        // while x and non-snapping sections keep pixel feel.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.snap",
            "x",
            30.0,
            40.0,
            120.0,
            40.0,
        );
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame = d.frame_of[&morph];
        let view_root = comp.section(frame).expect("frame").children[0];
        let armed = comp.section(view_root).expect("view root").children[0];
        assert_eq!(
            comp.section(armed).unwrap().scroll.as_ref().unwrap().snap,
            Some(14.0)
        );
        comp.apply_log(&d.render().expect("render"));
        let send = |d: &mut Driver, y: f64| {
            d.deliver(&render::Event {
                section: armed,
                kind: EventKind::Scrolled(render::Point::new(0.0, y)),
            })
            .expect("deliver")
            .delivered_or_panic();
            let ids = Ids::resolve(&d.machine).unwrap();
            d.machine
                .checkout
                .attr_values(morph, ids.morph_scroll)
                .into_iter()
                .next()
                .and_then(|v| stored_pair(&ids, &v))
                .unwrap()
                .1
        };
        // `armed` id is stable across renders (same tree position)
        assert_eq!(send(&mut d, 16.0), 17.0);
        assert_eq!(send(&mut d, 33.0), 31.0);
        // Non-snapping fixture keeps pixel offsets.
        let pixel = add_morph(
            &mut d,
            "fixture.board",
            "fixture.scroll.view",
            "y",
            30.0,
            120.0,
            120.0,
            40.0,
        );
        d.render().expect("warm render");
        comp.apply_log(d.log());
        let pframe = d.frame_of[&pixel];
        let pview = comp.section(pframe).expect("frame").children[0];
        let parmed = comp.section(pview).expect("view root").children[0];
        d.deliver(&render::Event {
            section: parmed,
            kind: EventKind::Scrolled(render::Point::new(0.0, 16.0)),
        })
        .expect("deliver pixel")
        .delivered_or_panic();
        let ids = Ids::resolve(&d.machine).unwrap();
        let stored = d
            .machine
            .checkout
            .attr_values(pixel, ids.morph_scroll)
            .into_iter()
            .next()
            .and_then(|v| stored_pair(&ids, &v));
        assert_eq!(
            stored,
            Some((0.0, 16.0)),
            "non-text sections keep pixel feel"
        );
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
        // and string.render.pretty throws the standard type mismatch. The
        // dangle arises through time: the face is written as a real member
        // (the declared type checks the write), then every datom retracts —
        // retracts are never checked, so the reference dangles legally.
        let ghost = crate::ids::now_v7();
        assert!(crate::faces::face_table(&d.machine, ghost).is_err());
        let style_ident = "test_ghost_style";
        let style = crate::ids::now_v7();
        let body = id(&d.machine, "font.body.regular").expect("the body instance");
        let mut rig = vec![
            (
                crate::db::Op::Assert,
                style,
                crate::idents::DB_IDENT,
                Value::string(style_ident.to_string()),
            ),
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
                Value::box_(body, im::Vector::new()),
            ),
            (
                crate::db::Op::Assert,
                style,
                id(&d.machine, "ui.style.font_size").unwrap(),
                Value::float(14.0),
            ),
        ];
        d.machine
            .transact(rig.split_off(0), Value::string("the face rig".into()))
            .expect("the rig commits");
        assert!(crate::faces::face_table(&d.machine, body).is_ok());
        // the face goes away wholesale: retracts are never checked, so the
        // reference dangles legally
        let retracts: Vec<(crate::db::Op, uuid::Uuid, uuid::Uuid, Value)> = d
            .machine
            .checkout
            .datoms(Some(body), None, None)
            .map(|dt| (crate::db::Op::Retract, dt.entity, dt.attribute, dt.value))
            .collect();
        assert!(!retracts.is_empty());
        d.machine
            .transact(retracts, Value::string("the face retracts".into()))
            .expect("the retraction commits");
        assert!(crate::faces::face_table(&d.machine, body).is_err());
        d.machine.sync_ident_datoms();
        let results = run(
            &mut d.machine,
            "catch(db.error.type_mismatch(exp, got):: test.eq(exp, \"ui.font.instance\") end,\
             \n [string.render.pretty(s, [1], 232.0, test_ghost_style())])",
        );
        assert_eq!(results.len(), 1, "the catch fires over the dangling ref");
        assert!(results[0].is_ok(), "and binds the expected/got pair");
    }

    #[test]
    fn theme_rides_the_screen_across_navigation() {
        // ADR-0100's ownership move: the theme is the screen singleton's
        // preference — the seed puts ui.screen.theme on the screen, and a
        // navigation re-points the presented board without touching it, so
        // the palette is consistent across board switches by construction.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let screen = seed.screen;
        let theme_attr = id(&d.machine, "ui.screen.theme").expect("attr");
        let themed = d
            .machine
            .checkout
            .attr_values(screen, theme_attr)
            .into_iter()
            .next()
            .expect("the seed themes the screen");
        assert_eq!(
            ref_of(&themed),
            id(&d.machine, "fixture.theme").expect("theme"),
            "the fixture seeds a theme"
        );
        let _ = d.render().expect("warm render");

        let nav = run(
            &mut d.machine,
            "db.command.execute(_, ui.screen.navigate(ui.screen.root(), fixture.board.alt(), {}))",
        );
        assert_eq!(nav.len(), 1, "the navigation commits: {nav:?}");
        assert!(nav[0].is_ok(), "the navigation executes: {nav:?}");
        let board_attr = id(&d.machine, "ui.screen.board").expect("attr");
        let presented = d
            .machine
            .checkout
            .attr_values(screen, board_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("a board is presented");
        assert_eq!(presented, seed.alt_board, "the navigation moved");
        let still = d
            .machine
            .checkout
            .attr_values(screen, theme_attr)
            .into_iter()
            .next()
            .expect("the theme survives");
        assert_eq!(
            ref_of(&still),
            id(&d.machine, "fixture.theme").expect("theme"),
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

    #[test]
    fn the_field_caret_paints_when_focused() {
        // ADR-0053's caret, end to end through the assembly's hoist: the
        // fixture editor pressed into focus paints its caret bar — the frame
        // carries the tree's unique caret annotation translated frame-local
        // (the field sits at the frame's origin, so the bar lands at the
        // walk's (4 + the caret prefix's measure, 3), the gutter plus the
        // 20-band's vertical centering over the 14px body line).
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let frame = d.frame_of[&seed.editor];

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
        let caret = comp
            .section(frame)
            .expect("the frame is live")
            .caret
            .expect("the frame carries the hoisted caret");
        assert_eq!(caret.height, 14.0, "the body face's line height");
        assert_eq!(caret.position.y, 3.0, "the 20-band's vertical centering");
        assert!(caret.position.x >= 4.0, "the gutter precedes the bar");
    }

    #[test]
    fn the_frame_caret_hoists_the_focused_row_and_moves_with_focus() {
        // The hoist rule at the message level: the editor's single caret
        // annotation lifts to the frame, translated frame-local, and a press
        // at another buffer index moves the hoisted bar there.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let mut comp = Compositor::new();
        comp.apply_log(&d.render().expect("warm render"));
        let frame = d.frame_of[&seed.editor];
        let msgs = d.render().expect("render");
        let initial = upsert_caret_of(&msgs, frame)
            .or_else(|| comp.section(frame).expect("the frame is live").caret)
            .expect("the frame carries the hoisted caret");
        assert_eq!(
            initial.position.y, 3.0,
            "the unique caret hoists at the walk's band"
        );
        assert_eq!(initial.height, 14.0);

        // the press at the buffer start: the bar moves to the gutter
        d.deliver(&Event {
            section: frame,
            kind: EventKind::PointerDown(render::Point::new(5.0, 11.0)),
        })
        .expect("delivery runs")
        .delivered_or_panic();
        let msgs = d.render().expect("render after the press");
        let moved = upsert_caret_of(&msgs, frame)
            .or_else(|| {
                let mut c = Compositor::new();
                c.apply_log(d.log());
                c.section(frame).expect("frame").caret
            })
            .expect("the hoisted bar moves");
        assert_eq!(moved.position.y, 3.0, "the bar stays on the band");
        assert!(
            moved.position.x < initial.position.x,
            "the bar sits at the pressed index: {moved:?} vs {initial:?}"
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
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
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

        // The recolor: execute the command in-language (the screen carries a
        // single-segment test ident, so the namespace constraint holds) and
        // re-render.
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let ident = (
            crate::db::Op::Assert,
            screen,
            crate::idents::DB_IDENT,
            Value::string("test_screen_under_theme".to_string()),
        );
        d.machine
            .transact(vec![ident], Value::string("the theme-test ident".into()))
            .expect("the ident commits");
        d.machine.sync_ident_datoms();
        let results = run(
            &mut d.machine,
            "db.command.execute(_, ui.screen.set_theme(test_screen_under_theme(), fixture.theme.alt()))",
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
        let seed_w = fixture_entities(&warm.machine).expect("fixture entities");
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
        let seed_f = fixture_entities(&fresh.machine).expect("fixture entities");
        // Same sequence, replayed through the same delivery path: a warm
        // render, the key, then the machine moves into a fresh driver whose
        // first emission is the full log of the post-edit state — the
        // equivalence criterion's right side.
        let _ = fresh.render().expect("warm");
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
        let seed = fixture_entities(&d.machine).expect("fixture entities");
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
        assert_eq!(buffer(&d.machine, seed.editor), "fixturex");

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
        assert_eq!(buffer(&d.machine, seed.editor), "fixturex");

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
        // and the next render moves the plane. The fixture board is
        // pannable by construction (its far marker gives extent (410, 410)
        // over the 480×354 viewport: padded max pan (170, 233), ADR-0258).
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        d.render().expect("warm render");
        let plane = d.board_plane_id().expect("plane");

        let delivered = d
            .deliver(&Event {
                section: plane,
                kind: EventKind::Scrolled(render::Point::new(156.0, 40.0)),
            })
            .expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(1)), "{delivered:?}");
        assert_eq!(origin_of(&d), (156.0, 40.0), "within the padded ceiling");
        let deltas = d.render().expect("render");
        assert!(!deltas.is_empty(), "the pan moved the plane");

        // Clamping happens at commit: an over-the-edge request clamps.
        d.deliver(&Event {
            section: plane,
            kind: EventKind::Scrolled(render::Point::new(9999.0, -3.0)),
        })
        .expect("delivery runs");
        assert_eq!(origin_of(&d), (170.0, 0.0));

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
        assert_eq!(origin_of(&d), (170.0, 0.0), "no pan");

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
        // Dead board space — clear of every section — still routes to the
        // plane as the client's fallback (the scroll surface is the viewport).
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
    fn pans_clamped_to_the_derived_extent() {
        // The fixture board's extent is the far marker's box → (410, 410);
        // viewport 480×354, so the interactive scroll slack is (240, 177)
        // and the clamp ceiling is (410 + 240 − 480, 410 + 177 − 354) =
        // (170, 233) (ADR-0055 amended by ADR-0258). The plane carries the
        // same padded extent, and the client's pre-clamp reads it.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        d.render().expect("warm render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let plane_sec = comp
            .section(d.board_plane_id().expect("plane"))
            .expect("plane section");
        assert_eq!(
            (plane_sec.size.w, plane_sec.size.h),
            (410.0 + 240.0, 410.0 + 177.0),
            "the plane is the extent plus half the viewport per axis"
        );

        pan_screen(&mut d.machine, 1000.0, 1000.0).expect("pan commits");
        assert_eq!(
            origin_of(&d),
            (170.0, 233.0),
            "clamped to the padded extent"
        );
        pan_screen(&mut d.machine, -50.0, -1.0).expect("pan commits");
        assert_eq!(origin_of(&d), (0.0, 0.0), "clamped to the floor");

        // Unchanged geometry: nothing to record — the next render is quiet.
        pan_screen(&mut d.machine, 0.0, 0.0).expect("pan commits");
        d.render().expect("render");
        let deltas = d.render().expect("render");
        assert!(deltas.is_empty(), "a no-op pan commits nothing");

        // Deleting content while scrolled does not auto-clamp (the page
        // metaphor): a stranded origin renders as-is. The far marker dies
        // whole -- every datom retracted, so the morph member stops being
        // one rather than stranding a requiredness-violating partial
        // (ADR-0020) -- and the extent shrinks back under the origin.
        pan_screen(&mut d.machine, 0.0, 56.0).expect("pan commits");
        d.render().expect("render");
        let kills: Vec<_> = d
            .machine
            .checkout
            .datoms(Some(seed.far), None, None)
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
            .transact(kills, Value::string("test: delete the far marker".into()))
            .expect("the marker dies");
        d.render().expect("render");
        assert_eq!(
            origin_of(&d),
            (0.0, 56.0),
            "the stranded origin survives the content shrink"
        );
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
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.editor];

        // Click-to-focus is in-language policy: the handler sends
        // ui.focus(morph); the base handler records, the driver translates.
        let sols = run(&mut d.machine, "ui.focus(fixture.morph.editor())");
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
        let board = id(&d.machine, "fixture.board").expect("fixture.board ident");
        let broken = uuid::Uuid::now_v7();
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        broken,
                        crate::idents::DB_IDENT,
                        Value::string("fixture_broken".into()),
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
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        d.render().expect("warm render");
        let frame = d.frame_of[&seed.chrome];

        let nav = run(
            &mut d.machine,
            "db.command.execute(_, ui.screen.navigate(ui.screen.root(), fixture.board.alt(), {}))",
        );
        assert!(nav[0].is_ok(), "the navigation commits: {nav:?}");
        pan_screen(&mut d.machine, 20.0, 30.0).expect("pan commits");
        d.render().expect("render");
        let nav = run(
            &mut d.machine,
            "db.command.execute(_, ui.screen.navigate(ui.screen.root(), fixture.board(), {}))",
        );
        assert!(nav[0].is_ok(), "the return commits: {nav:?}");

        assert_eq!(d.screen_morphs, vec![seed.chrome], "the chrome");
        assert_eq!(
            d.frame_of[&seed.chrome], frame,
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
    fn chrome_carries_the_outset_driver_shadow() {
        // ADR-0260: each screen-parented morph's frame has one machinery
        // sibling shadow section — interleaved immediately before the bar
        // and frame in the root's children, its bounds the translated ring
        // rect, carrying two capture-nothing band rects that form the outset
        // L outside the ring's bottom and right edges. Board morphs have no
        // shadow sections in the plane.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let ids = Ids::resolve(&d.machine).expect("ids");
        d.render().expect("warm render");

        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let root = d.root_id().expect("root");
        let plane = d.board_plane_id().expect("plane");
        let kids = comp.section(root).expect("root").children.clone();
        assert_eq!(
            kids.len(),
            5,
            "plane, the inspector's shadow, its bar, its frame, its ring"
        );
        assert_eq!(kids[0], plane, "the plane paints first");
        let shadow = kids[1];
        let bar = kids[2];
        let frame = kids[3];
        let ring = kids[4];
        assert_eq!(
            frame, d.frame_of[&seed.chrome],
            "the frame follows its shadow and bar"
        );
        let shadow_sec = comp.section(shadow).expect("shadow section");
        let s = render::RESIZE_RING_STROKE;
        let outset = render::CHROME_SHADOW_OUTSET;
        // the shadow's geometry derives from the chrome's stored morph attrs
        // and the ring bounds — never transcribed demo numbers
        let (px, py) = expect::morph_geometry(&d.machine, seed.chrome, "ui.morph.position");
        let (mw, mh) = expect::morph_geometry(&d.machine, seed.chrome, "ui.morph.size");
        assert_eq!(
            shadow_sec.position,
            render::Point::new(px - s + outset, py - s + outset),
            "the translated ring rect: morph position - stroke + outset"
        );
        assert_eq!(
            shadow_sec.size,
            render::Size::new(mw + 2.0 * s, mh + 2.0 * s),
            "the ring's bounds, not ui.morph.size"
        );
        assert!(shadow_sec.capture.is_empty(), "the shadow captures nothing");
        assert!(shadow_sec.children.is_empty(), "no child sections");
        assert!(!d.owners.contains_key(&shadow), "the shadow is machinery's");
        assert!(
            !d.frame_of.values().any(|f| *f == shadow),
            "the shadow is no one's frame"
        );
        assert_eq!(
            d.owners[&frame], seed.chrome,
            "the frame owns to the chrome"
        );
        assert!(comp.captures(bar, "ui.event.moved"), "the bar moves");
        assert!(comp.captures(ring, "ui.event.resized"), "the ring resizes");

        // The two band ops inside the one section: right band then bottom
        // band, both the shadow style, both outside the frame interior.
        let shadow_style = d
            .reconciler
            .resource_id(ids.shadow_style)
            .expect("the shadow style uploaded");
        let ops = comp.section_ops(shadow).expect("the shadow's draw ops");
        let [
            render::DrawOp::Rect {
                position: right_pos,
                size: right_size,
                style: right_style,
            },
            render::DrawOp::Rect {
                position: bottom_pos,
                size: bottom_size,
                style: bottom_style,
            },
        ] = ops
        else {
            panic!("the shadow carries two band rect ops, got {ops:?}");
        };
        assert_eq!(
            *right_pos,
            render::Point::new(mw + 2.0 * s - outset, 0.0),
            "the right band's local origin"
        );
        assert_eq!(
            *right_size,
            render::Size::new(outset, mh + 2.0 * s),
            "the right band extends past the ring's right edge"
        );
        assert_eq!(
            *bottom_pos,
            render::Point::new(0.0, mh + 2.0 * s - outset),
            "the bottom band's local origin"
        );
        assert_eq!(
            *bottom_size,
            render::Size::new(mw + 2.0 * s, outset),
            "the bottom band extends past the ring's bottom edge"
        );
        assert_eq!(*right_style, shadow_style, "the right band's style");
        assert_eq!(*bottom_style, shadow_style, "the bottom band's style");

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

        // Routing (the compositor's half): the exposed shadow strip is
        // click-through — the press falls through the shadow to the plane —
        // while the frame itself routes to the chrome. The fall-through
        // probe rides the bottom strip over clear board (between the doc
        // column and the button column, clear of every morph's frame).
        let (fx, fy, fw, fh) = {
            let f = comp.section(frame).expect("frame");
            (f.position.x, f.position.y, f.size.w, f.size.h)
        };
        let hit = comp.pointer_down(render::Point::new(fx + 24.0, fy + fh + s + outset / 2.0));
        assert_eq!(
            hit,
            Some(plane),
            "the shadow strip outside the ring falls through to the plane"
        );
        comp.pointer_up(render::Point::new(fx + 24.0, fy + fh + s + outset / 2.0));
        let hit = comp.pointer_down(render::Point::new(fx + fw - 8.0, fy + 52.0));
        assert_eq!(hit, Some(frame), "the frame routes to the chrome");
        comp.pointer_up(render::Point::new(fx + fw - 8.0, fy + 52.0));

        // The scene paints clean.
        let canvas = comp.section(root).expect("root").size;
        comp.paint(canvas, 2);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");
    }

    #[test]
    fn chrome_shadow_strips_are_click_through_on_both_axes() {
        // ADR-0260: both exposed strips of the outset L (right and bottom)
        // capture nothing — presses there fall through to the board plane,
        // not the shadow and not the chrome frame.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "ui.screen.root",
            "fixture.chrome",
            "chrome",
            40.0,
            50.0,
            100.0,
            80.0,
        );
        d.render().expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let plane = d.board_plane_id().expect("plane");
        let frame = d.frame_of[&morph];
        let shadow = shadow_before(&comp, &d, frame);
        let (fx, fy, fw, fh) = {
            let f = comp.section(frame).expect("frame");
            (f.position.x, f.position.y, f.size.w, f.size.h)
        };
        let s = render::RESIZE_RING_STROKE;
        let outset = render::CHROME_SHADOW_OUTSET;
        for (name, pt) in [
            (
                "right strip",
                render::Point::new(fx + fw + s + outset / 2.0, fy + fh / 2.0),
            ),
            (
                "bottom strip",
                render::Point::new(fx + fw / 2.0, fy + fh + s + outset / 2.0),
            ),
        ] {
            let hit = comp.pointer_down(pt);
            assert_ne!(hit, Some(shadow), "{name}: the shadow never captures");
            assert_ne!(hit, Some(frame), "{name}: the strip is outside the frame");
            assert_eq!(hit, Some(plane), "{name}: the press falls to the plane");
            comp.pointer_up(pt);
            comp.take_events();
        }
    }

    #[test]
    fn chrome_shadow_never_paints_behind_the_frame() {
        // ADR-0260: the band rects lie outside the frame interior, so an
        // unpainted view region (the fixture slider draws no background)
        // shows the themed backdrop — no dither stripe bleeds through.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "ui.screen.root",
            "fixture.slider",
            "slider",
            40.0,
            50.0,
            100.0,
            80.0,
        );
        d.render().expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame = d.frame_of[&morph];
        let shadow = shadow_before(&comp, &d, frame);
        let (fx, fy, fw, fh) = {
            let f = comp.section(frame).expect("frame");
            (f.position.x, f.position.y, f.size.w, f.size.h)
        };
        // No band overlaps the frame's half-open interior.
        let ops = comp.section_ops(shadow).expect("shadow ops");
        let sec = comp.section(shadow).expect("shadow section");
        for op in ops {
            let render::DrawOp::Rect { position, size, .. } = op else {
                panic!("a shadow band is a rect op, got {op:?}");
            };
            // Both are root children: the band's absolute bounds are the
            // section's offset plus the band's section-local position.
            let bx0 = sec.position.x + position.x;
            let by0 = sec.position.y + position.y;
            let overlaps_x = bx0 < fx + fw && bx0 + size.w > fx;
            let overlaps_y = by0 < fy + fh && by0 + size.h > fy;
            assert!(
                !(overlaps_x && overlaps_y),
                "a shadow band overlaps the frame interior: {op:?} at ({bx0}, {by0})"
            );
        }
        // Paint: the unpainted interior is all backdrop, no dither.
        let canvas = comp.section(d.root_id().expect("root")).expect("root").size;
        let fb = comp.paint(canvas, 1);
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let slot = expect::theme_slot(
            &d.machine,
            expect::screen_theme(&d.machine, screen),
            "color.background",
        );
        let backdrop = [slot.r, slot.g, slot.b, (slot.a * 255.0).round() as u8];
        for (name, x, y) in [
            ("top-left", fx + 5.0, fy + 5.0),
            ("center", fx + fw / 2.0, fy + fh / 2.0),
            ("bottom-right", fx + fw - 5.0, fy + fh - 5.0),
            ("bottom stripe", fx + fw / 2.0, fy + fh - 1.0),
        ] {
            assert_eq!(
                fb.pixel(x as u32, y as u32),
                Some(backdrop),
                "{name}: the unpainted frame interior shows the backdrop, not shadow dither"
            );
        }
        let _ = d.machine.drain_emitted();
    }

    #[test]
    fn board_morphs_get_no_shadow_even_in_select_mode() {
        // ADR-0260: the chrome-only gate — board morphs get the bar and
        // ring in select mode but never a shadow section.
        let (mut d, _seed, _ids) = select_mode_fixture();
        arm_select_mode(&mut d, &_seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let plane = d.board_plane_id().expect("plane");
        let plane_kids = comp.section(plane).expect("plane").children.clone();
        assert_eq!(
            plane_kids.len(),
            d.board_morphs.len() * 3,
            "each board morph is bar, frame, ring — no shadow section"
        );
        for morph in &d.board_morphs {
            let frame = d.frame_of[morph];
            let idx = plane_kids
                .iter()
                .position(|k| *k == frame)
                .expect("the board frame is a plane child");
            let bar = plane_kids[idx - 1];
            let ring = plane_kids[idx + 1];
            assert!(comp.captures(bar, "ui.event.moved"), "the bar moves");
            assert!(comp.captures(ring, "ui.event.resized"), "the ring resizes");
            assert_ne!(bar, ring);
        }
        // Screen chrome still carries its shadow.
        let root = d.root_id().expect("root");
        let root_kids = comp.section(root).expect("root").children.clone();
        assert_eq!(
            root_kids.len(),
            5,
            "plane, the inspector's shadow, bar, frame, ring"
        );
    }

    #[test]
    fn chrome_suppression_presents_nothing() {
        // The board-golden posture (ADR-0065): with chrome suppressed the
        // enumeration stands but nothing presents the screen's own morphs —
        // no shadow/frame pairs over the page, no frame for the inspector,
        // the root's only child the board plane.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        d.set_chrome(false);
        d.render().expect("render");
        assert!(d.screen_morphs.is_empty(), "nothing presents the chrome");
        assert!(
            !d.frame_of.contains_key(&seed.chrome),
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
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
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
                        Value::string("fixture_broken_chrome".into()),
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
            5,
            "plane, the inspector's shadow, bar, frame, ring — no pair for the broken morph"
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
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        d.render().expect("warm render");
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
            d.owners[&section], seed.box_a,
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
        assert_eq!(ref_of(&sel), seed.box_a);
        assert_eq!(selected_of(&mut d), Some(seed.box_a), "picked: alpha");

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
        assert_eq!(selected_of(&mut d), Some(seed.box_b), "picked: beta");
    }

    #[test]
    fn the_moved_commit_snaps_to_whole_numbers() {
        // Drag positioning quantizes to the pixel grid (ADR-0061's commit
        // payload, amended): the release rounds `frame.position + delta` to
        // the nearest whole number — fractional pointer coordinates land
        // whole — and the floats stay floats (`250.0`, not `250`).
        let (mut d, _seed, ids) = select_mode_fixture();
        arm_select_mode(&mut d, &_seed);

        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        // box.a sits at (240, 24); a fractional press-to-release delta of
        // (10.4, 10.6) would land (250.4, 34.6) unsnapped.
        let hit = comp.pointer_down(render::Point::new(260.0, 16.0));
        assert!(hit.is_some(), "the bar captures the press");
        comp.take_events();
        comp.pointer_up(render::Point::new(270.4, 26.6));
        let evs = comp.take_events();
        let moved = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Moved(_)))
            .expect("the release commits the move");
        assert_eq!(
            moved.kind,
            EventKind::Moved(render::Point::new(250.0, 35.0)),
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
            .attr_values(_seed.box_a, pos_attr)
            .into_iter()
            .next()
            .expect("the position moved");
        assert_eq!(
            stored_pair(&ids, &pos),
            Some((250.0, 35.0)),
            "ui.morph.position holds whole-valued floats"
        );
    }

    #[test]
    fn select_mode_pads_the_plane_and_the_pan_clamp() {
        // ADR-0074: the plane grows by the ring stroke in select mode (the
        // outermost rings paint inside the plane's clip), and the pan clamp
        // grows to match — the last ring band is reachable at max pan, and
        // the client's pre-clamp (which reads the plane's size from the
        // scene) agrees with the machine's commit arithmetic.
        let mut d = driver();
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
        d.render().expect("warm render");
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

        // Browse: the clamp is the extent plus half the viewport per axis
        // (page semantics with scroll slack, ADR-0258).
        pan_screen(&mut d.machine, 10_000.0, 10_000.0).expect("browse pan");
        assert_eq!(
            origin(&d),
            ((ew + vw / 2.0 - vw).max(0.0), (eh + vh / 2.0 - vh).max(0.0)),
            "browse clamps to the padded morph bounding box"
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
                (ew + vw / 2.0 + render::RESIZE_RING_STROKE - vw).max(0.0),
                (eh + vh / 2.0 + render::RESIZE_RING_STROKE - vh).max(0.0)
            ),
            "select mode pads the clamp by the stroke"
        );
    }

    // ------------------------------------------------------------------
    // select mode is machinery policy (ADR-0070/0074/0085): the walkthrough
    // split per behavior (ADR-0118) — the mode is screen database state;
    // the assembly opts plane-child frames into the editing captures and
    // rings the selection; the delivery masks view-bound events; chrome
    // is exempt.

    /// The select-mode tests' fixture: the fixture driver with its board
    /// presented and ids resolved. Each behavior re-stages from here
    /// (ADR-0118: process independence makes the shared staging free).
    fn select_mode_fixture() -> (Driver, FixtureSeed, Ids) {
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        d.render().expect("warm render");
        let ids = Ids::resolve(&d.machine).expect("ids");
        (d, seed, ids)
    }

    /// Arms select mode through the palette's own dispatch: the press
    /// routes to the chrome frame (the subtree union carries it), the
    /// release-inside click commits, and the dispatch executes
    /// ui.screen.mode.set — the mode is a transaction like everything
    /// else. The staging the select-mode behaviors share.
    fn arm_select_mode(d: &mut Driver, _seed: &FixtureSeed) {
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

    /// The held drag from the select: arm select, then one compositor
    /// gesture on the window bar — press (select at press), move (+20,
    /// +16), release — whose moved commit places shape_a at (260, 40). The
    /// grab lives in the compositor, so press/move/release ride one instance.
    /// The bar spans y−16..y above the frame: box_a at (240,24) has its bar
    /// at y 8..24, so the press is at (260,16).
    fn drag_shape_a_to_260_40(d: &mut Driver, seed: &FixtureSeed) {
        arm_select_mode(d, seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let hit = comp.pointer_down(render::Point::new(260.0, 16.0));
        assert_eq!(d.owners[&hit.expect("the bar press routes")], seed.box_a);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        assert_eq!(
            selected_of(d),
            Some(seed.box_a),
            "the bar press selects at press"
        );
        comp.pointer_move(render::Point::new(280.0, 32.0));
        comp.pointer_up(render::Point::new(280.0, 32.0));
        let evs = comp.take_events();
        assert!(
            evs.iter().any(|e| matches!(e.kind, EventKind::Moved(_))),
            "the bar drag commits the move"
        );
        for ev in evs {
            d.deliver(&ev).expect("delivery runs");
        }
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
        let ops = comp.section_ops(ring).expect("the ring's draw ops");
        let mut styles = ops.iter().filter_map(|op| match op {
            render::DrawOp::Rect { style, .. } => Some(*style),
            _ => None,
        });
        let first = styles.next().expect("the ring carries rect ops");
        assert!(
            styles.all(|s| s == first),
            "every ring band carries the same style"
        );
        first
    }

    /// The bar is the machinery sibling immediately before the frame.
    fn bar_of(comp: &Compositor, d: &Driver, frame: render::Id) -> render::Id {
        let plane = comp
            .section(d.root_id().expect("root"))
            .expect("root")
            .children[0];
        let kids = comp.section(plane).expect("plane").children.clone();
        let idx = kids.iter().position(|c| *c == frame).expect("the frame");
        kids[idx - 1]
    }

    #[test]
    fn browse_body_drag_commits_nothing_and_the_frame_stays_grabber_exact() {
        // ADR-0061's grabber-exact rule in browse: the plane-child frames
        // carry no moved opt-in, and a body drag commits nothing.
        let (mut d, seed, ids) = select_mode_fixture();
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.box_a];
        assert!(
            !comp.captures(frame_a, "ui.event.moved"),
            "browse frames do not opt into the move gesture"
        );
        let hit = comp.pointer_down(render::Point::new(280.0, 44.0));
        assert_eq!(d.owners[&hit.expect("the press routes")], seed.box_a);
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
            shape_position(&d, &ids, seed.box_a),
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
        let frame_a = d.frame_of[&seed.box_a];
        assert!(
            comp.captures(frame_a, "ui.event.pointer.down"),
            "windowed frames keep the press opt-in"
        );
        assert!(
            !comp.captures(frame_a, "ui.event.moved"),
            "the frame drops moved — body drags are dead (ADR-0252)"
        );
        let bar_a = bar_of(&comp, &d, frame_a);
        assert!(comp.captures(bar_a, "ui.event.pointer.down"));
        assert!(comp.captures(bar_a, "ui.event.moved"));
        let ring_a = ring_of(&comp, &d, frame_a);
        let tint_id = d
            .reconciler
            .resource_id(ids.ring_tint)
            .expect("the tint style uploaded");
        let bar_tint_id = d
            .reconciler
            .resource_id(ids.bar_tint)
            .expect("the bar tint style uploaded");
        assert_eq!(ring_rect_style(&comp, ring_a), tint_id, "the ambient tint");
        assert_eq!(
            comp.section_ops(bar_a)
                .expect("bar ops")
                .iter()
                .find_map(|op| match op {
                    render::DrawOp::Rect { style, .. } => Some(*style),
                    _ => None,
                }),
            Some(bar_tint_id),
            "the unselected bar is the tint style"
        );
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
            comp.section(bar_a).expect("bar").position,
            render::Point::new(fx, fy - 16.0),
            "the bar sits outside above the frame, spanning y-16..y"
        );
        assert_eq!(
            comp.section(bar_a).expect("bar").size,
            render::Size::new(fw, 16.0)
        );
        assert_eq!(
            comp.section(ring_a).expect("ring").position,
            render::Point::new(fx - 4.0, fy - 4.0),
            "the ring wraps the frame (the stroke outside the content)"
        );
        assert_eq!(
            comp.section(ring_a).expect("ring").size,
            render::Size::new(fw + 8.0, fh + 8.0)
        );
        let ring_ops = comp.section_ops(ring_a).expect("ring ops");
        assert_eq!(
            ring_ops.len(),
            5,
            "the ring paints five band rects with the top-middle gap"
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
        let frame_a = d.frame_of[&seed.box_a];
        let frame_b = d.frame_of[&seed.box_b];
        let hit = comp.pointer_down(render::Point::new(260.0, 40.0));
        assert_eq!(d.owners[&hit.expect("the press routes")], seed.box_a);
        assert_ne!(
            hit.expect("the press routes"),
            frame_a,
            "the body press grabs the view, not the frame"
        );
        // Body selection happens at release-inside (ADR-0252): the press
        // delivers view-bound, the release writes the selection.
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        assert_eq!(selected_of(&mut d), None, "no press-select on the body");
        comp.pointer_up(render::Point::new(260.0, 40.0));
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        assert_eq!(
            selected_of(&mut d),
            Some(seed.box_a),
            "release-inside selects"
        );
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
        let bar_a = bar_of(&comp, &d, frame_a);
        let bar_tone_id = d
            .reconciler
            .resource_id(ids.bar_tone)
            .expect("the bar tone style uploaded");
        assert_eq!(
            comp.section_ops(bar_a)
                .expect("bar ops")
                .iter()
                .find_map(|op| match op {
                    render::DrawOp::Rect { style, .. } => Some(*style),
                    _ => None,
                }),
            Some(bar_tone_id),
            "the selected morph's bar is the tone"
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
            shape_position(&d, &ids, seed.box_a),
            (260.0, 40.0),
            "the drag placed the morph"
        );
    }

    #[test]
    fn select_mode_body_delivery_reaches_the_view_and_selects_at_release() {
        // ADR-0252: the mask inverts. A body click in select mode delivers
        // its view-bound events (click, pointer stream) and the body
        // selects at release-inside; a body drag releases inside but
        // commits no move (the frame dropped moved).
        let (mut d, seed, _ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(260.0, 40.0));
        let press: Vec<_> = comp.take_events();
        assert!(
            press
                .iter()
                .any(|e| matches!(e.kind, EventKind::PointerDown(_)))
        );
        for ev in &press {
            d.deliver(ev).expect("delivery runs").delivered_or_panic();
        }
        assert_eq!(selected_of(&mut d), None, "the body does not press-select");
        comp.pointer_up(render::Point::new(260.0, 40.0));
        let release = comp.take_events();
        let click = release
            .iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the release-inside click commits");
        // The click delivers to the view (fixture.box's handler executes
        // ui.screen.select — no longer masked).
        let delivered = d.deliver(click).expect("delivery runs");
        assert!(matches!(delivered, Delivery::Delivered(_)), "{delivered:?}");
        for ev in &release {
            d.deliver(ev).expect("delivery runs");
        }
        assert_eq!(selected_of(&mut d), Some(seed.box_a));
        d.render().expect("render");

        // A body drag (not the bar) commits no move.
        let (mut d, seed, ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.pointer_down(render::Point::new(260.0, 40.0));
        comp.pointer_move(render::Point::new(280.0, 56.0));
        comp.pointer_up(render::Point::new(280.0, 56.0));
        let evs = comp.take_events();
        assert!(
            !evs.iter().any(|e| matches!(e.kind, EventKind::Moved(_))),
            "a body drag is the dead window gesture"
        );
        for ev in &evs {
            d.deliver(ev).expect("delivery runs");
        }
        assert_eq!(
            shape_position(&d, &ids, seed.box_a),
            (240.0, 24.0),
            "a body drag moves nothing"
        );
    }

    #[test]
    fn reselecting_the_selected_morph_commits_no_transaction() {
        // A same-morph selection reaches machinery_select from both chrome
        // and body arms. ui.screen.select's empty batch still commits a
        // stamp-only transaction if executed, which pollutes history and
        // shifts history rows between pointer.up and click, so the
        // machinery skips the command outright.
        let (mut d, seed, ids) = select_mode_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        arm_select_mode(&mut d, &seed);
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    ids.screen_selected,
                    Value::box_(seed.box_a, Vec::new()),
                )],
                Value::string("test: pre-select box_a".into()),
            )
            .expect("selection commits");
        d.render().expect("render");
        let datoms_before = d.machine.checkout.datoms(None, None, None).count();
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let hit = comp.pointer_down(render::Point::new(260.0, 16.0));
        assert_eq!(d.owners[&hit.expect("the bar press routes")], seed.box_a);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        assert_eq!(selected_of(&mut d), Some(seed.box_a));
        assert_eq!(
            d.machine.checkout.datoms(None, None, None).count(),
            datoms_before,
            "a same-morph selection writes no stamp-only transaction"
        );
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
        eprintln!(
            "DEBUG click {:?} owners_has={} frame_of_chrome={:?}",
            click,
            d.owners.contains_key(&click.section),
            d.frame_of.get(&seed.chrome)
        );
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
        let frame_a = d.frame_of[&seed.box_a];
        assert!(
            !comp.captures(frame_a, "ui.event.moved"),
            "browse disarms the frame"
        );
        // The screen chrome stays windowed through the mode change: its
        // bar is still there in browse (ADR-0251).
        let chrome_frame = d.frame_of[&seed.chrome];
        assert!(comp.bar_for_frame(chrome_frame).is_some());
        assert_eq!(
            comp.section(frame_a).expect("frame a").children.len(),
            1,
            "the ring drops with the mode"
        );
    }

    #[test]
    fn screen_chrome_is_windowed_in_browse_and_board_layer_is_not() {
        // ADR-0251: the layered posture keys the window chrome by layer —
        // the screen's own morph is windowed in every mode, the board's only
        // in select mode.
        let (d, seed, _ids) = select_mode_fixture();
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let chrome_frame = d.frame_of[&seed.chrome];
        let chrome_bar = comp.bar_for_frame(chrome_frame);
        let chrome_ring = comp.ring_for_frame(chrome_frame);
        assert!(
            chrome_bar.is_some(),
            "screen chrome carries its bar in browse"
        );
        assert!(
            chrome_ring.is_some(),
            "screen chrome carries its ring in browse"
        );
        assert_eq!(comp.bar_for_ring(chrome_ring.unwrap()), chrome_bar);
        let board_frame = d.frame_of[&seed.box_a];
        assert!(
            comp.bar_for_frame(board_frame).is_none(),
            "board morphs are not windowed in browse"
        );
        assert!(
            comp.ring_for_frame(board_frame).is_none(),
            "no board ring in browse"
        );
    }

    #[test]
    fn palette_window_controls_skip_the_select_write() {
        // ADR-0251/0252: the palette is a screen window — bar and ring
        // presses are chrome presses, but the ui.view.palette marker skips
        // the select write on both arms: the palette never selects itself.
        let (mut d, seed, ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let chrome_frame = d.frame_of[&seed.chrome];
        let bar = comp.bar_for_frame(chrome_frame).expect("palette bar");
        let ring = comp.ring_for_frame(chrome_frame).expect("palette ring");
        let hit_bar = comp.pointer_down(render::Point::new(400.0, 4.0));
        assert_eq!(hit_bar, Some(bar), "the palette bar wins its middle");
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery").delivered_or_panic();
        }
        comp.pointer_up(render::Point::new(400.0, 4.0));
        comp.take_events();
        assert_eq!(
            selected_of(&mut d),
            None,
            "the palette bar never selects it"
        );

        // The palette ring's top-left corner nub.
        let hit_ring = comp.pointer_down(render::Point::new(334.0, 6.0));
        assert_eq!(hit_ring, Some(ring), "the palette ring corner wins");
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery").delivered_or_panic();
        }
        comp.pointer_up(render::Point::new(334.0, 6.0));
        comp.take_events();
        assert_eq!(
            selected_of(&mut d),
            None,
            "the palette ring never selects it"
        );
        let _ = ids;
    }

    #[test]
    fn select_mode_keys_deliver_and_fields_edit() {
        // ADR-0252: keys unmask in select mode — a field's view handler
        // edits through the ordinary key delivery.
        let (mut d, seed, ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        let frame = d.frame_of[&seed.editor];
        let before = d
            .machine
            .checkout
            .attr_values(seed.editor, ids.morph_value)
            .into_iter()
            .next()
            .expect("value");
        assert_eq!(before.resolve_string().expect("string"), "fixture");
        let delivered = d
            .deliver(&render::Event {
                section: frame,
                kind: render::EventKind::Key {
                    text: "x".into(),
                    mods: Vec::new(),
                },
            })
            .expect("delivery");
        assert!(matches!(delivered, Delivery::Delivered(_)), "{delivered:?}");
        let after = d
            .machine
            .checkout
            .attr_values(seed.editor, ids.morph_value)
            .into_iter()
            .next()
            .expect("value");
        assert_eq!(
            after.resolve_string().expect("string"),
            "fixturex",
            "the field's key edit committed in select mode"
        );
    }

    #[test]
    fn sliders_arm_and_deliver_in_select_mode() {
        // ADR-0251/0252: slider arming follows interactivity —
        // stamp_slider_walk runs in select mode too, the slide section wins
        // the press over the frame, and the slid commit delivers view-bound.
        let (mut d, seed, _ids) = select_mode_fixture();
        arm_select_mode(&mut d, &seed);
        let morph = id(&d.machine, "fixture.morph.slider").expect("slider morph");
        let frame = d.frame_of[&morph];
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        // The slider frame sits at (24,180) sized 120x20; the inner slider
        // section covers its whole frame.
        let hit = comp.pointer_down(render::Point::new(30.0, 190.0));
        assert!(hit.is_some());
        assert_ne!(hit, Some(frame), "the armed slider section wins the press");
        assert_eq!(d.owners[&hit.unwrap()], morph);
        comp.take_events();
        comp.pointer_move(render::Point::new(90.0, 190.0));
        comp.pointer_up(render::Point::new(90.0, 190.0));
        let evs = comp.take_events();
        let slid = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Slid { .. }))
            .expect("the slide commits one slid event");
        let delivered = d.deliver(slid).expect("delivery");
        assert!(matches!(delivered, Delivery::Delivered(_)), "{delivered:?}");
    }

    /// The bar's text ops in draw-op order — the window-label probe.
    fn bar_label_texts(comp: &mut Compositor, d: &Driver, morph: uuid::Uuid) -> Vec<String> {
        let frame = d.frame_of[&morph];
        let bar = comp.bar_for_frame(frame).expect("bar");
        comp.section_ops(bar)
            .expect("bar ops")
            .iter()
            .filter_map(|op| match op {
                render::DrawOp::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// Replaces (or retracts) one attr's value on an entity — the bar-label
    /// test's staging helper.
    fn set_attr(d: &mut Driver, entity: uuid::Uuid, attr: uuid::Uuid, new: Option<Value>) {
        let old = d
            .machine
            .checkout
            .attr_values(entity, attr)
            .into_iter()
            .next();
        let mut batch = Vec::new();
        if let Some(o) = old {
            batch.push((crate::db::Op::Retract, entity, attr, o));
        }
        if let Some(n) = new {
            batch.push((crate::db::Op::Assert, entity, attr, n));
        }
        d.machine
            .transact(batch, Value::string("test: set attr".into()))
            .expect("the attr write commits");
    }

    #[test]
    fn window_bar_label_fits_or_is_omitted() {
        // ADR-0257: the label is the layered name walk — morph db.label →
        // value entity's db.label / registered db.ident (db.entity's subject
        // rule: a ref or completed box head; a non-box skips) → view ident
        // → view uuid; db.doc is ignored. A bar narrower than the measured
        // label omits it outright.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let morph = add_morph(
            &mut d,
            "ui.screen.root",
            "fixture.chrome",
            "v",
            20.0,
            100.0,
            260.0,
            30.0,
        );
        let doc = id(&d.machine, "db.doc").expect("db.doc");
        let label_attr = id(&d.machine, "db.label").expect("db.label");
        let value_attr = id(&d.machine, "ui.morph.value").expect("ui.morph.value");
        let set =
            |d: &mut Driver, attr: uuid::Uuid, new: Option<Value>| set_attr(d, morph, attr, new);
        let mut comp = Compositor::new();

        // db.doc leaves the walk: a string value skips to the view ident.
        set(&mut d, doc, Some(Value::string("Hello".into())));
        d.render().expect("render");
        comp.apply_log(d.log());
        assert_eq!(
            bar_label_texts(&mut comp, &d, morph),
            vec!["fixture.chrome".to_string()],
            "db.doc is ignored; a non-box value falls to the view ident"
        );

        // The morph's own db.label wins.
        set(
            &mut d,
            label_attr,
            Some(Value::string("Morph Label".into())),
        );
        d.render().expect("render");
        comp.apply_log(d.log());
        assert_eq!(
            bar_label_texts(&mut comp, &d, morph),
            vec!["Morph Label".to_string()],
            "the morph's db.label wins"
        );

        // Without a morph label, a 0-item value ref names the value entity's
        // db.label; a completed box uses its head entity.
        set(&mut d, label_attr, None);
        set(
            &mut d,
            value_attr,
            Some(Value::box_(seed.board, Vec::new())),
        );
        d.render().expect("render");
        comp.apply_log(d.log());
        assert_eq!(
            bar_label_texts(&mut comp, &d, morph),
            vec!["fixture".to_string()],
            "a 0-item value ref takes the board's db.label"
        );
        set(
            &mut d,
            value_attr,
            Some(Value::box_(
                seed.board,
                vec![Value::string("payload".into())],
            )),
        );
        d.render().expect("render");
        comp.apply_log(d.log());
        assert_eq!(
            bar_label_texts(&mut comp, &d, morph),
            vec!["fixture".to_string()],
            "a completed box takes its head entity's label"
        );

        // With the board's label gone, the value entity's registered db.ident
        // stands (db.label_of's rendered-value fallback is excluded).
        let board_label = d
            .machine
            .checkout
            .attr_values(seed.board, label_attr)
            .into_iter()
            .next()
            .expect("fixture board label");
        d.machine
            .transact(
                vec![(crate::db::Op::Retract, seed.board, label_attr, board_label)],
                Value::string("test: drop board label".into()),
            )
            .expect("board label retracted");
        d.render().expect("render");
        comp.apply_log(d.log());
        assert_eq!(
            bar_label_texts(&mut comp, &d, morph),
            vec!["fixture.board".to_string()],
            "the value entity's registered ident follows its missing label"
        );

        // A narrow bar omits the label outright (no ellipsis, no truncation).
        let size_attr = id(&d.machine, "ui.morph.size").expect("size");
        let narrow = geometry(id(&d.machine, "size").expect("size"), 20.0, 30.0);
        set_attr(&mut d, morph, size_attr, Some(narrow));
        d.render().expect("render narrow");
        comp.apply_log(d.log());
        assert!(
            bar_label_texts(&mut comp, &d, morph).is_empty(),
            "the label is omitted when the bar is too narrow"
        );

        // An unregistered view with no label and a non-entity value falls to
        // the view uuid (the last walk layer).
        set(&mut d, value_attr, Some(Value::string("v".into())));
        let view_attr = id(&d.machine, "ui.morph.view").expect("ui.morph.view");
        let fresh = uuid::Uuid::now_v7();
        // the fresh view is a ui.view()-typed value: a member with a render
        // clause (borrowed from the box view) but no label and no ident, so
        // the label walk falls through to the view uuid
        let box_view = id(&d.machine, "fixture.box").expect("box view");
        let render = d
            .machine
            .checkout
            .attr_values(box_view, id(&d.machine, "ui.view.render").unwrap())
            .into_iter()
            .next()
            .expect("the box view's render clause");
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        fresh,
                        id(&d.machine, "db.schema").unwrap(),
                        Value::box_(id(&d.machine, "ui.view").unwrap(), Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        fresh,
                        id(&d.machine, "ui.view.render").unwrap(),
                        render,
                    ),
                ],
                Value::string("test: mint the fresh view".into()),
            )
            .expect("the fresh view commits");
        set_attr(
            &mut d,
            morph,
            view_attr,
            Some(Value::box_(fresh, Vec::new())),
        );
        let ids = Ids::resolve(&d.machine).expect("ids");
        assert_eq!(
            window_label(&d.machine, &ids, morph).expect("label"),
            format!("{fresh}"),
            "the view uuid is the final layer"
        );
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
    fn repl_log_lines_mirror_to_the_browser_batch_channel() {
        let mut d = Driver::new(crate::glossary::fixture_machine());
        let session = uuid::Uuid::now_v7();
        let entry = uuid::Uuid::now_v7();
        let err_entry = uuid::Uuid::now_v7();
        let value_attr = id(&d.machine, "repl.entry.value").unwrap();
        let submit = Value::box_(
            id(&d.machine, "repl.session.submit").unwrap(),
            vec![
                Value::box_(session, Vec::new()),
                Value::box_(entry, Vec::new()),
                Value::box_(err_entry, Vec::new()),
            ],
        );
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    entry,
                    value_attr,
                    Value::string("log(\"repl console line\")".to_string()),
                )],
                submit,
            )
            .expect("submit commits");
        d.service_repl().expect("repl boundary answers");
        // The transcript got the entry ...
        let line = Value::string("repl console line\n".to_string());
        assert!(
            d.machine
                .checkout
                .datoms(None, Some(value_attr), Some(&line))
                .next()
                .is_some(),
            "the log line lands as a repl.entry.output transcript value"
        );
        // ... and the web batch channel mirrors it for devtools console.log.
        let logs = d.drain_repl_logs();
        assert_eq!(logs, vec!["repl console line\n".to_string()]);
        assert!(d.drain_repl_logs().is_empty(), "drained once");
    }

    #[test]
    fn repl_boundary_tail_follows_a_presenting_morph() {
        // ADR-0302: answering a submit appends the transcript entries and
        // then executes repl.session.tail, writing the clamped reveal to every
        // presenting morph's ui.morph.scroll.
        let mut d = Driver::new(crate::glossary::fixture_machine());
        let session = uuid::Uuid::now_v7();
        let entry = uuid::Uuid::now_v7();
        let err_entry = uuid::Uuid::now_v7();
        let morph = add_morph(
            &mut d,
            "fixture.board",
            "repl.session",
            "x",
            30.0,
            40.0,
            288.0,
            40.0,
        );
        let ids = Ids::resolve(&d.machine).expect("ids");
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Retract,
                        morph,
                        ids.morph_value,
                        Value::string("x".into()),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_value,
                        Value::box_(session, Vec::new()),
                    ),
                ],
                Value::string("bind the repl session".into()),
            )
            .expect("the morph value commits");
        let value_attr = id(&d.machine, "repl.entry.value").expect("entry value attr");
        let submit = Value::box_(
            id(&d.machine, "repl.session.submit").expect("submit command"),
            vec![
                Value::box_(session, Vec::new()),
                Value::box_(entry, Vec::new()),
                Value::box_(err_entry, Vec::new()),
            ],
        );
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    entry,
                    value_attr,
                    Value::string("log(\"tail line\")".to_string()),
                )],
                submit,
            )
            .expect("submit commits");
        d.service_repl().expect("the repl boundary answers");
        // The log line plus the outcome entry (two 14px lines = 28px) over
        // the 12px transcript viewport clamps the reveal target to 16px.
        let stored = d
            .machine
            .checkout
            .attr_values(morph, ids.morph_scroll)
            .into_iter()
            .next()
            .and_then(|v| stored_pair(&ids, &v));
        assert_eq!(stored, Some((0.0, 16.0)), "the tail follow lands clamped");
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
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        d.render().expect("warm render");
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
        let frame_a = d.frame_of[&seed.box_a];
        let bar_a = bar_of(&comp, &d, frame_a);
        assert!(
            comp.captures(bar_a, "ui.event.moved"),
            "the spring arms the board layer's window bar"
        );
        assert!(!comp.captures(frame_a, "ui.event.moved"));

        // The chord's point: a press on a board morph selects — the same
        // machinery path the palette-armed mode runs. shape_a sits at
        // (240, 24) sized 96×40; the press is inside its body (the ring's
        // bands route resizes, the interior falls through).
        comp.pointer_down(render::Point::new(260.0, 40.0));
        comp.pointer_up(render::Point::new(260.0, 40.0));
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        assert_eq!(
            selected_of(&mut d),
            Some(seed.box_a),
            "the spring body click selects at release-inside"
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
            Some(seed.box_a),
            "selection persists past the release"
        );
        d.render().expect("render");
        comp.apply_log(d.log());
        let frame_a = d.frame_of[&seed.box_a];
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
        let _seed = fixture_entities(&d.machine).expect("fixture entities");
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
        let seed = fixture_entities(&d.machine).expect("fixture entities");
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
            !d.frame_of.contains_key(&seed.chrome),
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
        assert_eq!(d.screen_morphs, vec![seed.chrome], "the chrome returns");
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
        let seed = fixture_entities(&d.machine).expect("fixture entities");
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
        assert_eq!(d.screen_morphs, vec![seed.chrome], "the chrome stands");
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
        let label = id(&d.machine, "db.label").expect("ident");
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
                    // family stamps: the rig's entities are schema-typed
                    // values (parents, faces), so membership rides with them
                    // (ADR-0295's enforcement reads it)
                    (
                        crate::db::Op::Assert,
                        host,
                        id(&d.machine, "db.schema").unwrap(),
                        b(id(&d.machine, "ui.board").expect("ident")),
                    ),
                    (
                        crate::db::Op::Assert,
                        sub,
                        id(&d.machine, "db.schema").unwrap(),
                        b(id(&d.machine, "ui.board").expect("ident")),
                    ),
                    (
                        crate::db::Op::Assert,
                        inner,
                        id(&d.machine, "db.schema").unwrap(),
                        b(id(&d.machine, "ui.morph").expect("ident")),
                    ),
                    (
                        crate::db::Op::Assert,
                        embed,
                        id(&d.machine, "db.schema").unwrap(),
                        b(id(&d.machine, "ui.morph").expect("ident")),
                    ),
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
        // the frame position is stored, the nested plane inset − viewport;
        // its size is the extent (550×400) plus half the frame interior
        // (158×118 → 79×59) of scroll slack (ADR-0258).
        let plane_sec = comp.section(nested).expect("plane");
        assert_eq!(
            plane_sec.position,
            render::Point::new(1.0, 1.0),
            "inset − (0, 0)"
        );
        assert_eq!(
            (plane_sec.size.w, plane_sec.size.h),
            (550.0 + 79.0, 400.0 + 59.0),
            "the nested plane carries the interior slack"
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
        // the point, the frame's clip cuts the nested plane; the point falls
        // through to the host plane (whose scroll slack now covers the dead
        // space past the host content).
        let outside = comp.hit_test(
            render::Point::new(fx + fw + 10.0, fy + fh / 2.0),
            "ui.event.pointer.down",
        );
        assert_eq!(
            outside.map(|f| f.id),
            d.board_plane_id(),
            "the ancestor clip cuts the nested plane to the host plane"
        );
        // and the paint agrees: the pixel just outside the frame is backdrop
        let canvas = comp.section(d.root_id().expect("root")).expect("root").size;
        let fb = comp.paint(canvas, 1);
        let bg = fb
            .pixel((fx + fw + 5.0) as u32, (fy + 5.0) as u32)
            .expect("in bounds");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let slot = expect::theme_slot(
            &d.machine,
            expect::screen_theme(&d.machine, screen),
            "color.background",
        );
        let rgba = [slot.r, slot.g, slot.b, (slot.a * 255.0).round() as u8];
        assert_eq!(bg, rgba, "the screen's backdrop outside the window");
    }

    #[test]
    fn embed_scroll_commits_the_viewport_clamped() {
        // ADR-0104 decision 4 (amended by ADR-0258): the nested plane's
        // scroll commit pans that embed — `pan_embed` clamps against the
        // sub-board's extent plus half the frame interior per axis minus the
        // interior, no-ops on unchanged geometry, and does not auto-clamp
        // the stored value when the content shrinks.
        let mut d = driver();
        let (embed, _sub, inner) = embed_rig(&mut d);
        let ids = Ids::resolve(&d.machine).expect("ids");
        let nested = comp_nested_plane(&d, embed);
        // extent (550, 400), interior (158, 118), slack (79, 59) → max (471, 341)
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
        assert_eq!(read(&d), (471.0, 341.0), "clamped to the padded page");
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
        // and the next commit clamps against the new padded extent
        // (410×310 + slack (79, 59) − interior (158, 118) → (331, 251))
        d.deliver(&render::Event {
            section: nested,
            kind: render::EventKind::Scrolled(render::Point::new(500.0, 400.0)),
        })
        .expect("delivery")
        .delivered_or_panic();
        assert_eq!(
            read(&d),
            (331.0, 251.0),
            "clamped against the shrunken padded page"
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
        let (_embed, _sub, inner) = embed_rig(&mut d);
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
            comp.captures(sub_frame, "ui.event.pointer.down"),
            "select mode gives sub-frames the press opt-in"
        );
        assert!(!comp.captures(sub_frame, "ui.event.moved"));
        assert!(
            comp.bar_for_frame(sub_frame).is_some(),
            "the bar pairs to the sub-frame"
        );
        let ring = comp.ring_for_frame(sub_frame);
        assert!(ring.is_some(), "the sub-frame carries its resize ring");
        // the press on the sub-frame selects at release-inside (ADR-0252).
        // Root coordinates: the window interior starts at the frame
        // position (20, 20) + the border inset, and the inner morph sits at
        // sub-board (150, 100), so its frame's body is at root (171, 121).
        let hit = comp.pointer_down(render::Point::new(176.0, 126.0));
        assert_eq!(hit, Some(sub_frame), "the body press grabs the sub-frame");
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery"); // pointer.down to a handle-less view drops
        }
        comp.pointer_up(render::Point::new(176.0, 126.0));
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery").delivered_or_panic();
        }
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
    fn doc_view_link_click_and_tear_off_end_to_end() {
        // ADR-0201/ADR-0202/ADR-0277/ADR-0278: the entity-doc browser's link
        // fragment is a real live section -- browse click opens a fresh
        // screen-level morph at source + (12, 12), select drag tears the
        // target entity off as a screen-parented db.doc.view reading card at
        // the view's declared tear size, and a zero-delta select press commits
        // nothing.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let doc_attr = id(&d.machine, "db.doc").unwrap();
        let doc_view = id(&d.machine, "db.doc.view").unwrap();
        let value_view = id(&d.machine, "value").unwrap();
        let para = id(&d.machine, "text.para").unwrap();
        let link = id(&d.machine, "text.link").unwrap();
        let subject = uuid::Uuid::now_v7();
        let target = uuid::Uuid::now_v7();
        let morph = uuid::Uuid::now_v7();
        let doc = Value::box_(
            crate::idents::LIST,
            vec![Value::box_(
                para,
                vec![Value::list(vec![
                    Value::string("go ".into()),
                    Value::box_(
                        link,
                        vec![
                            Value::box_(target, Vec::new()),
                            Value::list(vec![Value::string("there".into())]),
                        ],
                    ),
                ])],
            )],
        );
        d.machine
            .transact(
                vec![
                    (crate::db::Op::Assert, subject, doc_attr, doc),
                    (
                        crate::db::Op::Assert,
                        target,
                        doc_attr,
                        Value::string("target doc".into()),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_view,
                        Value::box_(doc_view, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_position,
                        geometry(ids.point, 20.0, 20.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_size,
                        geometry(ids.size, 200.0, 100.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_parent,
                        Value::box_(seed.board, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        morph,
                        ids.morph_value,
                        Value::box_(subject, Vec::new()),
                    ),
                ],
                Value::string("test: doc rig".into()),
            )
            .expect("the doc rig commits");
        d.render().expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let root = d.root_id().expect("root");
        let (link_sec, lx, ly, lw, lh) =
            tagged_bounds(&comp, root, "0", 0.0, 0.0).expect("the entity link overlay is tagged 0");
        assert!(comp.captures(link_sec, "ui.event.click"));
        assert!(comp.captures(link_sec, "ui.event.pointer.down"));
        assert!(!comp.section(link_sec).expect("link section").drag);
        let center = render::Point::new(lx + lw / 2.0, ly + lh / 2.0);

        // Browse click: pointer_down/up on the link -> released click with
        // tag 0 -> handler opens a fresh morph on the screen. The drag-only
        // sibling captures nothing in browse, so the click section wins.
        assert_eq!(comp.pointer_down(center), Some(link_sec));
        comp.pointer_up(center);
        let click = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Click { .. }))
            .expect("the link click commits");
        d.deliver(&click)
            .expect("the click delivers")
            .delivered_or_panic();
        let value_of = |d: &Driver, m: uuid::Uuid| -> Value {
            d.machine
                .checkout
                .attr_values(m, ids.morph_value)
                .into_iter()
                .next()
                .expect("morph value")
        };
        let view_of = |d: &Driver, m: uuid::Uuid| -> uuid::Uuid {
            ref_of(
                &d.machine
                    .checkout
                    .attr_values(m, ids.morph_view)
                    .into_iter()
                    .next()
                    .expect("view"),
            )
        };
        assert_eq!(
            ref_of(&value_of(&d, morph)),
            subject,
            "the source morph keeps its subject value"
        );
        let opened = d
            .machine
            .checkout
            .attr_values(seed.screen, ids.screen_selected)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("the click selects the opened morph");
        assert_ne!(opened, morph, "the click opens a fresh morph");
        assert_eq!(
            ref_of(&value_of(&d, opened)),
            target,
            "the opened morph carries the link's target entity"
        );
        assert_eq!(
            view_of(&d, opened),
            doc_view,
            "the opened morph presents the doc browser"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(opened, ids.morph_parent)
                .into_iter()
                .next(),
            Some(Value::box_(seed.screen, Vec::new())),
            "the opened morph is mounted on the screen level"
        );
        let (ox, oy) = expect::morph_geometry(&d.machine, opened, "ui.morph.position");
        assert_eq!((ox, oy), (32.0, 32.0), "source position plus (12, 12)");
        let (ow, oh) = expect::morph_geometry(&d.machine, opened, "ui.morph.size");
        assert_eq!((ow, oh), (200.0, 100.0), "same size as the source");
        assert_eq!(
            d.machine
                .checkout
                .attr_values(morph, ids.morph_position)
                .into_iter()
                .next(),
            Some(geometry(ids.point, 20.0, 20.0)),
            "the source position stays"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(morph, ids.morph_parent)
                .into_iter()
                .next(),
            Some(Value::box_(seed.board, Vec::new())),
            "the source parent stays"
        );
        let stamp = Value::box_(
            id(&d.machine, "ui.morph.create").unwrap(),
            vec![
                Value::box_(opened, Vec::new()),
                Value::box_(target, Vec::new()),
                Value::box_(doc_view, Vec::new()),
                Value::box_(seed.screen, Vec::new()),
                geometry(ids.point, 32.0, 32.0),
                Value::list(vec![Value::list(vec![
                    Value::box_(ids.morph_size, Vec::new()),
                    geometry(ids.size, 200.0, 100.0),
                ])]),
            ],
        );
        assert!(
            d.machine
                .checkout
                .datoms(None, Some(crate::idents::DB_TX_COMMAND), None)
                .any(|dm| dm.value == stamp),
            "the click transaction stamps ui.morph.create"
        );

        // Remove the opened morph (it overlaps the source), arm select mode,
        // and re-render for the drag.
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Retract,
                        seed.screen,
                        ids.screen_selected,
                        Value::box_(opened, Vec::new()),
                    ),
                    (
                        crate::db::Op::Retract,
                        opened,
                        ids.morph_value,
                        Value::box_(target, Vec::new()),
                    ),
                    (
                        crate::db::Op::Retract,
                        opened,
                        ids.morph_view,
                        Value::box_(doc_view, Vec::new()),
                    ),
                    (
                        crate::db::Op::Retract,
                        opened,
                        ids.morph_parent,
                        Value::box_(seed.screen, Vec::new()),
                    ),
                    (
                        crate::db::Op::Retract,
                        opened,
                        ids.morph_position,
                        geometry(ids.point, 32.0, 32.0),
                    ),
                    (
                        crate::db::Op::Retract,
                        opened,
                        ids.morph_size,
                        geometry(ids.size, 200.0, 100.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        seed.screen,
                        ids.screen_mode,
                        Value::box_(ids.mode_select, Vec::new()),
                    ),
                ],
                Value::string("test: close the opened morph and arm select".into()),
            )
            .expect("reset and arm select");
        d.render().expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let board_views = |d: &Driver, view: uuid::Uuid| -> usize {
            d.machine
                .checkout
                .entities_with(ids.morph_parent)
                .into_iter()
                .filter(|m| {
                    d.machine
                        .checkout
                        .attr_values(*m, ids.morph_parent)
                        .iter()
                        .any(|p| ref_of(p) == seed.board)
                        && d.machine
                            .checkout
                            .attr_values(*m, ids.morph_view)
                            .iter()
                            .any(|v| ref_of(v) == view)
                })
                .count()
        };
        let root = d.root_id().expect("root");
        let (_link_sec, lx, ly, lw, lh) =
            tagged_bounds(&comp, root, "0", 0.0, 0.0).expect("the link overlay survives select");
        let center = render::Point::new(lx + lw / 2.0, ly + lh / 2.0);
        // The drag sibling (same bounds, no tag, armed by the assembly) wins
        // the select-mode press; the click section stays beneath it.
        fn find_drag(
            comp: &Compositor,
            id: render::Id,
            bounds: (f64, f64, f64, f64),
            ox: f64,
            oy: f64,
        ) -> Option<render::Id> {
            let sec = comp.section(id)?;
            let x = ox + sec.position.x;
            let y = oy + sec.position.y;
            if sec.drag
                && x == bounds.0
                && y == bounds.1
                && sec.size.w == bounds.2
                && sec.size.h == bounds.3
            {
                return Some(id);
            }
            for child in &sec.children {
                if let Some(found) = find_drag(comp, *child, bounds, x, y) {
                    return Some(found);
                }
            }
            None
        }
        let drag_sec = find_drag(&comp, root, (lx, ly, lw, lh), 0.0, 0.0)
            .expect("the drag sibling exists in select mode");
        assert!(comp.captures(drag_sec, "ui.event.pointer.down"));
        assert!(comp.section(drag_sec).expect("drag section").tag.is_none());
        assert_eq!(
            comp.section(drag_sec).expect("drag section").drag_size,
            Some(render::Size::new(240.0, 120.0)),
            "the view's declared tear size rides the wire as the resolved spawn rect"
        );
        assert_eq!(board_views(&d, doc_view), 1, "one doc view before the tear");
        assert_eq!(
            board_views(&d, value_view),
            0,
            "no value morph before the tear"
        );
        let selected_before = selected_of(&mut d);

        // Zero-delta select press/release: no torn commit, no spawn.
        assert_eq!(comp.pointer_down(center), Some(drag_sec));
        d.deliver(&comp.take_events().remove(0))
            .expect("the select press delivers")
            .delivered_or_panic();
        comp.pointer_up(center);
        assert!(
            !comp
                .take_events()
                .iter()
                .any(|e| matches!(e.kind, EventKind::Torn { .. })),
            "a zero-delta select click commits nothing"
        );
        assert_eq!(
            board_views(&d, doc_view),
            1,
            "no morph spawned on a zero-delta release"
        );

        // Drag: press the link, release over no frame -> torn commit
        // -> screen-parented spawn at the ghost's released top-left, sized by
        // the view's declared tear size.
        assert_eq!(comp.pointer_down(center), Some(drag_sec));
        d.deliver(&comp.take_events().remove(0))
            .expect("the select drag press delivers")
            .delivered_or_panic();
        let dest = render::Point::new(300.0, 220.0);
        comp.pointer_move(dest);
        comp.pointer_up(dest);
        let torn = comp
            .take_events()
            .into_iter()
            .find(|e| matches!(e.kind, EventKind::Torn { .. }))
            .expect("the drag commits a torn event");
        d.deliver(&torn)
            .expect("the torn commit delivers")
            .delivered_or_panic();
        assert_eq!(
            board_views(&d, doc_view),
            1,
            "the presented board is no longer a tear-off landing surface"
        );
        assert_eq!(board_views(&d, value_view), 0, "no value morph spawned");
        let spawned = d
            .machine
            .checkout
            .entities_with(ids.morph_parent)
            .into_iter()
            .find(|m| {
                *m != morph
                    && d.machine
                        .checkout
                        .attr_values(*m, ids.morph_parent)
                        .iter()
                        .any(|p| ref_of(p) == seed.screen)
                    && d.machine
                        .checkout
                        .attr_values(*m, ids.morph_view)
                        .iter()
                        .any(|v| ref_of(v) == doc_view)
            })
            .expect("the spawned morph exists on the screen");
        assert_eq!(
            view_of(&d, spawned),
            doc_view,
            "the spawned morph renders under db.doc.view()"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(spawned, ids.morph_value)
                .into_iter()
                .next()
                .map(|v| ref_of(&v)),
            Some(target),
            "the spawned morph carries the link's target entity"
        );
        let (sx, sy) = expect::morph_geometry(&d.machine, spawned, "ui.morph.position");
        // The ghost re-anchors proportionally around the press point: the
        // press is the link center, so the spawn size's half is its offset.
        let (spawn_w, spawn_h) = expect::morph_geometry(&d.machine, spawned, "ui.morph.size");
        assert_eq!((spawn_w, spawn_h), (240.0, 120.0), "the declared tear size");
        assert_eq!(
            (sx, sy),
            (
                (dest.x - (lw / 2.0) * (spawn_w / lw)).round(),
                (dest.y - (lh / 2.0) * (spawn_h / lh)).round(),
            ),
            "the spawn lands at the grown ghost's rounded top-left"
        );
        assert_eq!(
            selected_of(&mut d),
            selected_before,
            "spawn changes no selection"
        );
        // The source morph's displayed document and geometry are untouched.
        assert_eq!(ref_of(&value_of(&d, morph)), subject);
        assert_eq!(view_of(&d, morph), doc_view);
        assert_eq!(
            d.machine
                .checkout
                .attr_values(morph, ids.morph_position)
                .into_iter()
                .next(),
            Some(geometry(ids.point, 20.0, 20.0)),
        );
    }

    // -- The tear-off landing and sizing policy (ADR-0277/0278): driven
    // through the real compositor/delivery path over the fixture tear views.

    fn morph_parent_of(d: &Driver, ids: &Ids, morph: uuid::Uuid) -> Option<uuid::Uuid> {
        d.machine
            .checkout
            .attr_values(morph, ids.morph_parent)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
    }

    fn spawned_with_value(d: &Driver, ids: &Ids, parent: uuid::Uuid, value: &str) -> uuid::Uuid {
        d.machine
            .checkout
            .entities_with(ids.morph_parent)
            .into_iter()
            .find(|m| {
                morph_parent_of(d, ids, *m) == Some(parent)
                    && d.machine
                        .checkout
                        .attr_values(*m, ids.morph_value)
                        .into_iter()
                        .next()
                        .is_some_and(|v| v.resolve_string().is_ok_and(|s| s == value))
            })
            .unwrap_or_else(|| panic!("no morph on {parent} with value {value:?}"))
    }

    #[test]
    fn tear_off_no_frame_lands_on_the_screen_and_renders() {
        // ADR-0277: the presented board is no longer a tear-off landing
        // surface. A release over no frame spawns a screen-parented morph at
        // the ghost's released top-left (root coordinates, no conversion),
        // with spawn's no-selection posture, and it renders at the screen
        // layer.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let src = add_morph(
            &mut d,
            "fixture.board",
            "fixture.tear",
            "torn-screen",
            40.0,
            60.0,
            40.0,
            20.0,
        );
        d.render().expect("warm render");
        arm_select_mode(&mut d, &seed);
        let selected_before = selected_of(&mut d);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame = d.frame_of[&src];
        let drag = find_drag_in(&comp, frame).expect("the bare tear cell is stamped");
        assert_eq!(
            comp.section(drag).expect("drag section").drag_size,
            Some(render::Size::new(40.0, 20.0)),
            "with no declaration or override the section bounds are the fallback"
        );
        let press = render::Point::new(60.0, 70.0);
        let dest = render::Point::new(330.0, 250.0);
        match tear_drag(&mut d, &mut comp, press, dest) {
            EventKind::Torn { at, corner } => {
                assert_eq!(at, render::Point::new(330.0, 250.0));
                assert_eq!(
                    corner,
                    render::Point::new(310.0, 240.0),
                    "corner = release - scaled grab offset"
                );
            }
            other => panic!("expected a torn commit, got {other:?}"),
        }
        let spawned = spawned_with_value(&d, &ids, seed.screen, "torn-screen");
        assert_ne!(spawned, src, "the source stays put");
        assert_eq!(
            morph_parent_of(&d, &ids, spawned),
            Some(seed.screen),
            "the no-frame release lands on the screen layer"
        );
        assert_eq!(
            morph_parent_of(&d, &ids, src),
            Some(seed.board),
            "the source morph stays on the presented board"
        );
        assert_eq!(
            expect::morph_geometry(&d.machine, spawned, "ui.morph.position"),
            (310.0, 240.0),
            "the spawn lands at the ghost's released top-left"
        );
        assert_eq!(
            expect::morph_geometry(&d.machine, spawned, "ui.morph.size"),
            (40.0, 20.0),
            "the bounds fallback is the spawn size"
        );
        assert_eq!(
            ref_of(
                &d.machine
                    .checkout
                    .attr_values(spawned, ids.morph_view)
                    .into_iter()
                    .next()
                    .expect("view")
            ),
            id(&d.machine, "value").expect("value view"),
            "the stamped view is written"
        );
        assert_eq!(
            selected_of(&mut d),
            selected_before,
            "a screen-parented spawn keeps spawn's no-selection posture"
        );
        d.render().expect("render the spawned screen morph");
        assert!(
            d.frame_of.contains_key(&spawned),
            "the screen-parented spawn renders as a frame"
        );
        let mut check = Compositor::new();
        check.apply_log(d.log());
        assert!(
            check.take_warnings().is_empty(),
            "the spawned frame renders clean"
        );
    }

    #[test]
    fn tear_off_decline_falls_through_to_screen_spawn() {
        // ADR-0277 as amended: a release over a frame that does not accept
        // it — a plain morph (no drop clause), a chrome frame, or a drop
        // clause yielding no solution — still lands as a screen-parented
        // morph at the ghost's released top-left, exactly like a no-frame
        // release, so a tear-off never dead-ends.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let src = add_morph(
            &mut d,
            "fixture.board",
            "fixture.tear",
            "reject",
            40.0,
            20.0,
            40.0,
            20.0,
        );
        let drop_frame = add_morph(
            &mut d,
            "fixture.board",
            "fixture.tear.drop",
            "drop-target",
            100.0,
            100.0,
            80.0,
            60.0,
        );
        d.render().expect("warm render");
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let count_active = |d: &Driver| d.machine.checkout.entities_with(ids.morph_parent).len();
        let before = count_active(&d);
        let press = render::Point::new(60.0, 30.0);
        let cases = [
            (
                "a plain morph",
                render::Point::new(280.0, 40.0),
                render::Point::new(260.0, 30.0),
            ),
            (
                "chrome",
                render::Point::new(404.0, 100.0),
                render::Point::new(384.0, 90.0),
            ),
            (
                "a declining clause",
                render::Point::new(140.0, 130.0),
                render::Point::new(120.0, 120.0),
            ),
        ];
        let mut seen: std::collections::HashSet<uuid::Uuid> = d
            .machine
            .checkout
            .entities_with(ids.morph_parent)
            .into_iter()
            .collect();
        let mut expected = before;
        for (label, dest, corner) in cases {
            let _ = tear_drag(&mut d, &mut comp, press, dest);
            expected += 1;
            assert_eq!(
                count_active(&d),
                expected,
                "{label}: the declined tear lands on the screen layer"
            );
            let spawned = d
                .machine
                .checkout
                .entities_with(ids.morph_parent)
                .into_iter()
                .find(|m| !seen.contains(m))
                .expect("a fresh spawn");
            seen.insert(spawned);
            assert_eq!(
                morph_parent_of(&d, &ids, spawned),
                Some(seed.screen),
                "{label}: screen-parented"
            );
            assert_eq!(
                expect::morph_geometry(&d.machine, spawned, "ui.morph.position"),
                (corner.x, corner.y),
                "{label}: lands at the ghost's released top-left"
            );
            assert_eq!(
                expect::morph_geometry(&d.machine, spawned, "ui.morph.size"),
                (40.0, 20.0),
                "{label}: the bounds fallback is the spawn size"
            );
        }
        assert_eq!(
            expect::morph_geometry(&d.machine, drop_frame, "ui.morph.position"),
            (100.0, 100.0),
            "the declining target is untouched"
        );
        assert_eq!(morph_parent_of(&d, &ids, src), Some(seed.board));
    }

    #[test]
    fn tear_off_drop_clause_acceptance_consumes_the_release() {
        // ADR-0142's clause acceptance is unchanged: the deepest frame's
        // clause runs, its returned command executes (moving the target),
        // and no spawn occurs.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let src = add_morph(
            &mut d,
            "fixture.board",
            "fixture.tear",
            "accepted",
            40.0,
            20.0,
            40.0,
            20.0,
        );
        let target = add_morph(
            &mut d,
            "fixture.board",
            "fixture.tear.drop",
            "drop-target",
            100.0,
            100.0,
            80.0,
            60.0,
        );
        d.render().expect("warm render");
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let before = d.machine.checkout.entities_with(ids.morph_parent).len();
        let _ = tear_drag(
            &mut d,
            &mut comp,
            render::Point::new(60.0, 30.0),
            render::Point::new(140.0, 130.0),
        );
        assert_eq!(
            expect::morph_geometry(&d.machine, target, "ui.morph.position"),
            (1.0, 1.0),
            "the clause's ui.morph.place action ran"
        );
        assert_eq!(
            d.machine.checkout.entities_with(ids.morph_parent).len(),
            before,
            "acceptance consumes the release: no spawn"
        );
        assert_eq!(morph_parent_of(&d, &ids, src), Some(seed.board));
        assert_eq!(
            expect::morph_geometry(&d.machine, src, "ui.morph.position"),
            (40.0, 20.0),
            "copy semantics leave the source in place"
        );
    }

    #[test]
    fn tear_off_embed_structural_mount_is_unchanged() {
        // ADR-0142's embed structural mount still wins for a board view
        // with no drop clause: the spawn lands on the sub-board at the
        // point converted down the target's chain, not on the screen.
        let mut d = driver();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let (embed, sub, _inner) = embed_rig(&mut d);
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let host = d
            .machine
            .checkout
            .attr_values(screen, ids.screen_board)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("the embed host board is presented");
        let src = add_morph_on(
            &mut d,
            host,
            "fixture.tear",
            "embedded",
            250.0,
            20.0,
            40.0,
            20.0,
        );
        d.render().expect("render the tear source on the host");
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let frame = d.frame_of[&src];
        let drag = find_drag_in(&comp, frame).expect("the tear cell is stamped");
        assert_eq!(comp.section(drag).expect("drag section").drag, true);
        let embed_rect = d
            .frame_rects
            .iter()
            .find(|f| f.morph == embed)
            .expect("the embed frame is in the release table");
        let dest = render::Point::new(embed_rect.x + 80.0, embed_rect.y + 60.0);
        let _ = tear_drag(&mut d, &mut comp, render::Point::new(270.0, 30.0), dest);
        let spawned = spawned_with_value(&d, &ids, sub, "embedded");
        assert_ne!(spawned, src);
        let offset = d
            .board_offsets
            .get(&sub)
            .copied()
            .expect("the sub-board has a chain offset");
        assert_eq!(
            expect::morph_geometry(&d.machine, spawned, "ui.morph.position"),
            ((dest.x - 20.0 - offset.0), (dest.y - 10.0 - offset.1)),
            "the spawn converts down the embed's chain to the sub-board"
        );
        assert_eq!(
            expect::morph_geometry(&d.machine, spawned, "ui.morph.size"),
            (40.0, 20.0)
        );
        assert!(
            !d.machine
                .checkout
                .entities_with(ids.morph_parent)
                .into_iter()
                .any(|m| {
                    m != src
                        && morph_parent_of(&d, &ids, m) == Some(screen)
                        && d.machine
                            .checkout
                            .attr_values(m, ids.morph_value)
                            .into_iter()
                            .next()
                            .is_some_and(|v| v.resolve_string().is_ok_and(|s| s == "embedded"))
                }),
            "no screen-layer default fires over a structural target"
        );
    }

    #[test]
    fn tear_off_sizing_policy_prefers_stamp_then_view_then_bounds() {
        // ADR-0278's fallback chain: the stamp override wins, else the
        // view's ui.view.tear.size declaration, else the stamped section's
        // own bounds. The resolved size is both the compositor's ghost and
        // the spawned morph's frame.
        let mut d = driver();
        let seed = fixture_entities(&d.machine).expect("fixture entities");
        let ids = Ids::resolve(&d.machine).expect("ids");
        let bare = add_morph(
            &mut d,
            "fixture.board",
            "fixture.tear",
            "bare",
            20.0,
            20.0,
            40.0,
            20.0,
        );
        let sized = add_morph(
            &mut d,
            "fixture.board",
            "fixture.tear.sized",
            "sized",
            20.0,
            60.0,
            40.0,
            20.0,
        );
        let over = add_morph(
            &mut d,
            "fixture.board",
            "fixture.tear.override",
            "over",
            20.0,
            100.0,
            40.0,
            20.0,
        );
        d.render().expect("warm render");
        arm_select_mode(&mut d, &seed);
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        for (morph, expected, label) in [
            (bare, (40.0, 20.0), "bounds fallback"),
            (sized, (120.0, 80.0), "view-declared default"),
            (over, (64.0, 32.0), "stamp override"),
        ] {
            let frame = d.frame_of[&morph];
            let drag = find_drag_in(&comp, frame).expect("stamped cell");
            assert_eq!(
                comp.section(drag).expect("drag section").drag_size,
                Some(render::Size::new(expected.0, expected.1)),
                "{label}: the resolved spawn size reaches the wire"
            );
        }
        let dest = render::Point::new(330.0, 250.0);
        let cases = [
            (bare, (40.0, 30.0), &"bare", (40.0, 20.0), (310.0, 240.0)),
            (sized, (40.0, 70.0), &"sized", (120.0, 80.0), (270.0, 210.0)),
            (over, (40.0, 110.0), &"over", (64.0, 32.0), (298.0, 234.0)),
        ];
        for (morph, press, value, spawn_size, corner) in cases {
            let _ = morph;
            match tear_drag(
                &mut d,
                &mut comp,
                render::Point::new(press.0, press.1),
                dest,
            ) {
                EventKind::Torn { corner: got, .. } => assert_eq!(
                    got,
                    render::Point::new(corner.0, corner.1),
                    "{value}: the ghost corner follows the resolved size's anchor"
                ),
                other => panic!("expected torn, got {other:?}"),
            }
            let spawned = spawned_with_value(&d, &ids, seed.screen, value);
            assert_eq!(
                expect::morph_geometry(&d.machine, spawned, "ui.morph.size"),
                spawn_size,
                "{value}: spawn writes the resolved spawn size"
            );
            assert_eq!(
                expect::morph_geometry(&d.machine, spawned, "ui.morph.position"),
                corner,
                "{value}: spawn lands at the ghost's released top-left"
            );
        }
        // The three source morphs stay on the board untouched.
        for morph in [bare, sized, over] {
            assert_eq!(morph_parent_of(&d, &ids, morph), Some(seed.board));
        }
    }

    // -- The drop-targets workstream's gestures (ADR-0141/0142): the stamp
    // decode, driven through the real delivery path over fixture views. The
    // tear/drop table suite is not yet re-expressed over a fixture table
    // view — ADR-0170's named follow-up.

    #[test]
    fn a_bogus_view_slot_fails_the_stamp_decode() {
        // ADR-0141's decode posture: the stamp's view slot names a view
        // entity — a 0-item box whose head carries ui.view.render. Anything
        // else fails the decode (a render failure), never a misfire at the
        // release — the slot is written into a stored morph at the spawn.
        let d = driver();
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
        let label = id(&d.machine, "db.label").expect("ident");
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
        let schema = id(&d.machine, "db.schema").expect("ident");
        let stamp = |entity: uuid::Uuid, family: &str| {
            (
                crate::db::Op::Assert,
                entity,
                schema,
                b(id(&d.machine, family).expect("ident")),
            )
        };
        d.machine
            .transact(
                vec![
                    // family stamps: parents and presented boards are
                    // schema-typed values (ADR-0295)
                    stamp(a, "ui.board"),
                    stamp(b_board, "ui.board"),
                    stamp(embed_ab, "ui.morph"),
                    stamp(embed_ba, "ui.morph"),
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
    fn wake_rerenders_subscribed_views_without_a_transaction() {
        // ADR-0231: a subscribed view re-renders on a wake at the new seed,
        // no transaction is stamped, and the clock's content tracks the seed.
        let mut d = driver();
        add_morph(
            &mut d,
            "fixture.board",
            "fixture.clock",
            "clock",
            20.0,
            20.0,
            96.0,
            40.0,
        );
        let msgs = d.render_at(1000).expect("first render");
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let root = d.root_id().expect("root");
        assert!(
            all_texts(&comp, root).contains(&"1000".to_string()),
            "the clock paints the pinned seed: {:?}",
            all_texts(&comp, root)
        );
        assert_eq!(
            d.tick_ms(),
            Some(1000),
            "the tick subscription is assembled"
        );

        let tx_before: Vec<_> = d
            .machine
            .checkout
            .datoms(None, None, None)
            .map(|d| d.tx)
            .collect();
        let datoms_before = d.machine.checkout.datoms(None, None, None).count();
        let deltas = d.wake(1001).expect("wake render");
        assert!(!deltas.is_empty(), "a changed second emits deltas");
        comp.apply_log(&deltas);
        assert!(
            all_texts(&comp, root).contains(&"1001".to_string()),
            "the wake repaints the new second"
        );
        let tx_after: Vec<_> = d
            .machine
            .checkout
            .datoms(None, None, None)
            .map(|d| d.tx)
            .collect();
        assert_eq!(tx_before, tx_after, "a wake stamps no transaction");
        assert_eq!(
            d.machine.checkout.datoms(None, None, None).count(),
            datoms_before,
            "a wake writes no datom (undo/history untouched)"
        );
        let quiet = d.wake(1001).expect("same-second wake");
        assert!(quiet.is_empty(), "an unchanged wake emits no deltas");
    }

    #[test]
    fn clock_is_current_at_every_transaction_render_and_closing_it_disarms() {
        // ADR-0232 (with ADR-0231): a transaction render seeds the pass too,
        // so the clock is current after any commit; closing the subscribed
        // morph (retracting its parent) removes the only subscription, and
        // the next render disarms the timer.
        let mut d = driver();
        let clock = add_morph(
            &mut d,
            "fixture.board",
            "fixture.clock",
            "clock",
            20.0,
            20.0,
            96.0,
            40.0,
        );
        let msgs = d.render_at(1000).expect("first render");
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let root = d.root_id().expect("root");
        assert!(all_texts(&comp, root).contains(&"1000".to_string()));
        assert_eq!(d.tick_ms(), Some(1000));

        // An unrelated transaction (move the morph), then a transaction
        // render at a fresh seed: the clock tracks that seed.
        let ids = Ids::resolve(&d.machine).expect("ids");
        let old = d
            .machine
            .checkout
            .attr_values(clock, ids.morph_position)
            .into_iter()
            .next()
            .expect("position");
        d.machine
            .transact(
                vec![
                    (crate::db::Op::Retract, clock, ids.morph_position, old),
                    (
                        crate::db::Op::Assert,
                        clock,
                        ids.morph_position,
                        geometry(ids.point, 30.0, 30.0),
                    ),
                ],
                Value::string("move the clock".into()),
            )
            .expect("move commits");
        let msgs = d.render_at(1001).expect("transaction render");
        comp.apply_log(&msgs);
        assert!(
            all_texts(&comp, root).contains(&"1001".to_string()),
            "a transaction render seeds the clock too"
        );

        // Close the clock morph: no presented view subscribes afterward,
        // so the next render disarms and a wake is a no-op.
        let parent = d
            .machine
            .checkout
            .attr_values(clock, ids.morph_parent)
            .into_iter()
            .next()
            .expect("parent");
        d.machine
            .transact(
                vec![(crate::db::Op::Retract, clock, ids.morph_parent, parent)],
                Value::string("close the clock".into()),
            )
            .expect("close commits");
        let msgs = d.render_at(1002).expect("render after close");
        comp.apply_log(&msgs);
        assert_eq!(d.tick_ms(), None, "closing the clock disarms the timer");
        let after = d.wake(1003).expect("wake");
        assert!(after.is_empty(), "a closed clock's board does not wake");
    }

    #[test]
    fn one_seed_per_pass_and_env_unix_binds_the_pin() {
        // ADR-0231: two clocks in one render pass read the same second —
        // the driver's single seed, not per-view host-clock reads.
        let mut d = driver();
        add_morph(
            &mut d,
            "fixture.board",
            "fixture.clock",
            "a",
            20.0,
            20.0,
            96.0,
            40.0,
        );
        add_morph(
            &mut d,
            "fixture.board",
            "fixture.clock",
            "b",
            140.0,
            20.0,
            96.0,
            40.0,
        );
        let msgs = d.render_at(1234).expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let root = d.root_id().expect("root");
        let clocks = all_texts(&comp, root)
            .into_iter()
            .filter(|t| t == "1234")
            .count();
        assert_eq!(clocks, 2, "both clocks show the one seeded second");
        assert_eq!(d.tick_ms(), Some(1000));
    }

    #[test]
    fn unsubscribed_board_never_re_renders_and_tick_clamps_and_disarms() {
        // ADR-0231: the idle rule — no presented subscription means wake is
        // a no-op (an env-reading view does not repaint); the floor clamps
        // tiny ticks to 250 ms; dropping the subscription disarms.
        let mut d = driver();
        add_morph(
            &mut d,
            "fixture.board",
            "fixture.clock.bare",
            "bare",
            20.0,
            20.0,
            96.0,
            40.0,
        );
        let msgs = d.render_at(500).expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(&msgs);
        let root = d.root_id().expect("root");
        assert!(all_texts(&comp, root).contains(&"500".to_string()));
        assert_eq!(d.tick_ms(), None, "no view subscribes");
        let idle = d.wake(600).expect("wake");
        assert!(idle.is_empty(), "an unsubscribed board does not re-render");
        assert!(
            all_texts(&comp, root).contains(&"500".to_string()),
            "the bare clock's text is untouched by the wake"
        );

        // a subscribed view: the floor clamps 10 ms to 250 ms.
        add_morph(
            &mut d,
            "fixture.board",
            "fixture.clock",
            "c",
            140.0,
            20.0,
            96.0,
            40.0,
        );
        let (view, tick_attr) = (
            id(&d.machine, "fixture.clock").expect("view"),
            id(&d.machine, "ui.view.tick").expect("tick attr"),
        );
        let old = d
            .machine
            .checkout
            .attr_values(view, tick_attr)
            .into_iter()
            .next()
            .expect("declared tick");
        d.machine
            .transact(
                vec![
                    (crate::db::Op::Retract, view, tick_attr, old),
                    (crate::db::Op::Assert, view, tick_attr, Value::int(10)),
                ],
                Value::string("lower the tick below the floor".into()),
            )
            .expect("tick update commits");
        let msgs = d.render_at(700).expect("render");
        comp.apply_log(&msgs);
        assert_eq!(d.tick_ms(), Some(TICK_FLOOR), "the floor clamps to 250 ms");

        // drop the subscription: the next render disarms, and a wake no-ops.
        let now = d
            .machine
            .checkout
            .attr_values(view, tick_attr)
            .into_iter()
            .next()
            .expect("tick");
        d.machine
            .transact(
                vec![(crate::db::Op::Retract, view, tick_attr, now)],
                Value::string("drop the subscription".into()),
            )
            .expect("tick retract commits");
        let msgs = d.render_at(800).expect("render");
        comp.apply_log(&msgs);
        assert_eq!(d.tick_ms(), None, "closing the subscription disarms");
        let after = d.wake(900).expect("wake");
        assert!(after.is_empty(), "disarmed wake is a no-op");
    }

    #[test]
    fn active_screen_marker_switches_the_assembled_root_and_falls_back_to_root() {
        // ADR-0289: absent marker means ui.screen.root; activating a second
        // screen swaps the single marker in one stamped transaction and the
        // next assembly renders that screen (size, theme, board, chrome);
        // set_screen overrides the assembly for golden/test renders only.
        let mut d = driver();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let seed = fixture_entities(&d.machine).expect("seed");
        let alt_morph = id(&d.machine, "fixture.morph.alt").expect("alt morph");
        let alt_theme = id(&d.machine, "fixture.theme.alt").expect("alt theme");
        let s2 = crate::ids::now_v7();
        let schema_attr = id(&d.machine, "db.schema").expect("db.schema");
        let screen_schema = id(&d.machine, "ui.screen").expect("ui.screen");
        let screen_history = id(&d.machine, "ui.screen.history").expect("ui.screen.history");
        let board_alt = seed.alt_board;
        d.machine
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        s2,
                        schema_attr,
                        Value::box_(screen_schema, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        s2,
                        ids.screen_size,
                        geometry(ids.size, 320.0, 200.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        s2,
                        ids.screen_origin,
                        geometry(ids.point, 0.0, 0.0),
                    ),
                    (
                        crate::db::Op::Assert,
                        s2,
                        ids.screen_theme,
                        Value::box_(alt_theme, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        s2,
                        ids.screen_board,
                        Value::box_(board_alt, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        s2,
                        screen_history,
                        Value::list(vec![
                            Value::list(vec![Value::box_(board_alt, Vec::new())]),
                            Value::int(0),
                        ]),
                    ),
                ],
                Value::string("stage second screen".into()),
            )
            .expect("second screen stages");
        let mut comp = Compositor::new();
        let msgs = d.render_at(REFERENCE_UNIX).expect("root render");
        comp.apply_log(&msgs);
        let baseline_root = d.root_id().expect("root");
        assert_eq!(
            comp.section(baseline_root).expect("root section").size,
            render::Size::new(480.0, 354.0),
            "absent marker falls back to ui.screen.root"
        );
        assert!(d.frame_of.contains_key(&seed.box_a), "root board presents");
        assert!(
            !d.frame_of.contains_key(&alt_morph),
            "alt board not presented"
        );

        // Activate the second screen through the in-language command.
        let activate = id(&d.machine, "ui.screen.activate").expect("activate");
        let cmd = Value::box_(activate, vec![Value::box_(s2, Vec::new())]);
        let n = machinery_execute(&mut d.machine, cmd.clone()).expect("activate executes");
        assert!(n > 0, "activation commits");
        let active_attr = Ids::resolve(&d.machine).expect("ids").screen_active;
        let carrier = d.machine.checkout.entities_with(active_attr);
        assert_eq!(carrier, vec![s2], "the marker moved to the second screen");
        let last_tx = *d.machine.db.tx_order().last().expect("activation tx");
        let stamps: Vec<Value> = d
            .machine
            .checkout
            .datoms(Some(last_tx), Some(crate::idents::DB_TX_COMMAND), None)
            .map(|datom| datom.value)
            .collect();
        assert_eq!(
            stamps,
            vec![cmd.clone()],
            "the activation stamps its command"
        );
        let msgs = d.render_at(REFERENCE_UNIX).expect("active render");
        comp.apply_log(&msgs);
        let active_root = d.root_id().expect("root");
        assert_eq!(
            comp.section(active_root).expect("root section").size,
            render::Size::new(320.0, 200.0),
            "the active screen's viewport sizes the root"
        );
        assert!(
            d.frame_of.contains_key(&alt_morph),
            "the active screen's board presents"
        );
        assert!(
            !d.frame_of.contains_key(&seed.box_a),
            "the prior board leaves"
        );

        // The resize boundary write targets the active screen, not the
        // root singleton: the viewport resize lands on s2 while root keeps
        // its stored size, and the next assembly renders the new viewport.
        resize_active_screen(&mut d.machine, 640.0, 400.0).expect("resize active screen");
        let new_size = one_attr(&d.machine, s2, ids.screen_size, "ui.screen.size")
            .expect("active screen size");
        assert_eq!(
            stored_pair(&ids, &new_size),
            Some((640.0, 400.0)),
            "the active screen's viewport resized"
        );
        let root_size = one_attr(&d.machine, seed.screen, ids.screen_size, "ui.screen.size")
            .expect("root screen size");
        assert_eq!(
            stored_pair(&ids, &root_size),
            Some((480.0, 354.0)),
            "the inactive root screen keeps its stored viewport"
        );
        let msgs = d.render_at(REFERENCE_UNIX).expect("resized render");
        comp.apply_log(&msgs);
        let resized_root = d.root_id().expect("root");
        assert_eq!(
            comp.section(resized_root).expect("root section").size,
            render::Size::new(640.0, 400.0),
            "the active screen renders at the resized viewport"
        );

        // No-op suppression: re-activating the active screen writes no
        // active-marker datom (the command still records its stamp-only
        // transaction, the standing command-execution posture).
        let before_markers = d
            .machine
            .checkout
            .datoms(None, Some(active_attr), None)
            .count();
        let _ = machinery_execute(&mut d.machine, cmd.clone());
        assert_eq!(
            d.machine
                .checkout
                .datoms(None, Some(active_attr), None)
                .count(),
            before_markers,
            "re-activating the active screen writes no marker datom"
        );
        assert_eq!(
            d.machine.checkout.entities_with(active_attr),
            vec![s2],
            "the marker stays on the active screen"
        );

        // The override still wins over the marker.
        d.set_screen(seed.screen);
        let msgs = d.render_at(REFERENCE_UNIX).expect("override render");
        comp.apply_log(&msgs);
        let override_root = d.root_id().expect("root");
        assert_eq!(
            comp.section(override_root).expect("root section").size,
            render::Size::new(480.0, 354.0),
            "set_screen overrides the stored marker"
        );

        // Retract the marker: root fallback again.
        let old = Value::box_(active_attr, Vec::new());
        d.machine
            .transact(
                vec![(crate::db::Op::Retract, s2, active_attr, old)],
                Value::string("clear marker".into()),
            )
            .expect("marker retracts");
        d.set_screen(seed.screen);
        let msgs = d.render_at(REFERENCE_UNIX).expect("fallback render");
        comp.apply_log(&msgs);
        let fallback_root = d.root_id().expect("root");
        assert_eq!(
            comp.section(fallback_root).expect("root section").size,
            render::Size::new(480.0, 354.0),
            "absent marker falls back to root"
        );
    }

    #[test]
    fn marquee_band_shift_toggle_and_multi_move() {
        // ADR-0313/0314/0315: the marquee plane capture, the compositor's
        // Selected commit with gesture-time shift, replace/extend/clear,
        // the shift toggle arms, and the multi-member move expansion.
        let (mut d, seed, ids) = select_mode_fixture();
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let mode_set = id(&d.machine, "ui.screen.mode.set").expect("mode set");
        let mode_marquee = id(&d.machine, "ui.screen.mode.marquee").expect("marquee");
        machinery_execute(
            &mut d.machine,
            Value::box_(
                mode_set,
                vec![
                    Value::box_(screen, Vec::new()),
                    Value::box_(mode_marquee, Vec::new()),
                ],
            ),
        )
        .expect("marquee mode set");
        d.render().expect("render");
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let plane = d.board_plane_id().expect("plane");
        assert!(
            comp.captures(plane, "ui.event.selected"),
            "marquee arms the plane's band capture"
        );
        // A compositor marquee drag: press empty plane, move past the two
        // shapes, hold shift, release -> one Selected(rect, extend=true).
        assert_eq!(
            comp.pointer_down(render::Point::new(10.0, 10.0)),
            Some(plane)
        );
        comp.pointer_move(render::Point::new(350.0, 140.0));
        assert!(comp.gesture_band().is_some(), "provisional band painted");
        comp.set_shift(true);
        comp.pointer_up(render::Point::new(350.0, 140.0));
        assert!(comp.gesture_band().is_none(), "band cleared on release");
        let evs = comp.take_events();
        let selected = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::Selected { .. }))
            .expect("the band released a Selected commit");
        match selected.kind {
            EventKind::Selected { rect, extend } => {
                assert!(extend, "shift read at release");
                assert_eq!(rect, render::Rect::new(10.0, 10.0, 340.0, 130.0));
            }
            _ => unreachable!(),
        }

        // Replace: the synthetic band covers both fixture shapes.
        let band = render::Rect::new(200.0, 10.0, 200.0, 130.0);
        d.deliver(&render::Event {
            section: plane,
            kind: EventKind::Selected {
                rect: band,
                extend: false,
            },
        })
        .expect("deliver")
        .delivered_or_panic();
        d.render().expect("render");
        let sel_attr = id(&d.machine, "ui.screen.selected").expect("selected attr");
        let mut picked: Vec<uuid::Uuid> = d
            .machine
            .checkout
            .attr_values(screen, sel_attr)
            .into_iter()
            .map(|v| ref_of(&v))
            .collect();
        picked.sort_unstable();
        let mut both = vec![seed.box_a, seed.box_b];
        both.sort_unstable();
        assert_eq!(picked, both, "the band replaced the set with both shapes");

        // Shift chrome press toggles box_a off (bar press), leaving box_b.
        let bar_a = d
            .bars
            .iter()
            .find_map(|(id, m)| (*m == seed.box_a).then_some(*id))
            .expect("box_a bar");
        d.deliver(&render::Event {
            section: bar_a,
            kind: EventKind::PointerDownShift(render::Point::new(4.0, 4.0)),
        })
        .expect("deliver")
        .delivered_or_panic();
        d.render().expect("render");
        let remaining: Vec<uuid::Uuid> = d
            .machine
            .checkout
            .attr_values(screen, sel_attr)
            .into_iter()
            .map(|v| ref_of(&v))
            .collect();
        assert_eq!(remaining, vec![seed.box_b], "shift-press toggled a off");

        // Shift body release-inside toggles box_b off (frame-addressed).
        let frame_b = d.frame_of[&seed.box_b];
        d.deliver(&render::Event {
            section: frame_b,
            kind: EventKind::PointerUpShift(render::Point::new(5.0, 5.0)),
        })
        .expect("deliver")
        .delivered_or_panic();
        d.render().expect("render");
        assert_eq!(
            d.machine
                .checkout
                .attr_values(screen, sel_attr)
                .into_iter()
                .count(),
            0,
            "shift release toggled the last member off"
        );

        // Zero band without extend clears (already empty: no tx); with extend
        // it is a no-op too. Then select both and drag box_a's bar through
        // the real compositor gesture (press, move, release): the press
        // preserves the multi set, both positions take the same delta in one
        // transaction, and the drag suppresses the bar click.
        let set_cmd = id(&d.machine, "ui.screen.select.set").expect("select.set");
        machinery_execute(
            &mut d.machine,
            Value::box_(
                set_cmd,
                vec![
                    Value::box_(screen, Vec::new()),
                    Value::list(vec![
                        Value::box_(seed.box_a, Vec::new()),
                        Value::box_(seed.box_b, Vec::new()),
                    ]),
                ],
            ),
        )
        .expect("select both");
        d.render().expect("render");
        let sel_of = |d: &mut Driver| -> Vec<uuid::Uuid> {
            let mut v: Vec<uuid::Uuid> = d
                .machine
                .checkout
                .attr_values(screen, sel_attr)
                .into_iter()
                .map(|v| ref_of(&v))
                .collect();
            v.sort_unstable();
            v
        };
        let mut both_sorted = vec![seed.box_a, seed.box_b];
        both_sorted.sort_unstable();
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let hit = comp.pointer_down(render::Point::new(260.0, 16.0));
        assert_eq!(d.owners[&hit.expect("box_a bar press")], seed.box_a);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        assert_eq!(
            sel_of(&mut d),
            both_sorted,
            "bar press preserves the multi set"
        );
        let before_tx = d.machine.db.tx_order().len();
        comp.pointer_move(render::Point::new(280.0, 32.0));
        comp.pointer_up(render::Point::new(280.0, 32.0));
        let drag_evs = comp.take_events();
        assert!(
            !drag_evs
                .iter()
                .any(|e| matches!(e.kind, EventKind::Click { .. })),
            "a bar drag suppresses the collapse click"
        );
        for ev in drag_evs {
            d.deliver(&ev).expect("delivery runs");
        }
        d.render().expect("render");
        assert_eq!(
            shape_position(&d, &ids, seed.box_a),
            (260.0, 40.0),
            "anchor moved by the drag commit"
        );
        assert_eq!(
            shape_position(&d, &ids, seed.box_b),
            (260.0, 96.0),
            "co-member moved by the same delta (+10, +6)"
        );
        assert_eq!(
            sel_of(&mut d),
            both_sorted,
            "the drag keeps the set selected"
        );
        assert!(
            d.machine.db.tx_order().len() >= before_tx + 1,
            "the multi move committed one transaction"
        );

        // A zero-delta bar release on the moved member collapses the set to
        // that member (the ordinary bar click).
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        let hit = comp.pointer_down(render::Point::new(280.0, 32.0));
        assert_eq!(d.owners[&hit.expect("box_a bar click press")], seed.box_a);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        assert_eq!(sel_of(&mut d), both_sorted, "the press still preserves");
        comp.pointer_up(render::Point::new(280.0, 32.0));
        let click_evs = comp.take_events();
        assert!(
            click_evs
                .iter()
                .any(|e| matches!(e.kind, EventKind::Click { .. })),
            "a zero-delta bar release emits the collapse click"
        );
        for ev in click_evs {
            d.deliver(&ev).expect("delivery runs");
        }
        d.render().expect("render");
        assert_eq!(
            sel_of(&mut d),
            vec![seed.box_a],
            "the zero-delta bar click collapsed the multi set"
        );

        // A shift bar click adds the unselected member without emitting the
        // collapse click (shift toggles, it never collapses).
        let mut comp = Compositor::new();
        comp.apply_log(d.log());
        comp.set_shift(true);
        let hit = comp.pointer_down(render::Point::new(280.0, 88.0));
        assert_eq!(d.owners[&hit.expect("box_b bar shift press")], seed.box_b);
        for ev in comp.take_events() {
            d.deliver(&ev).expect("delivery runs").delivered_or_panic();
        }
        comp.pointer_up(render::Point::new(280.0, 88.0));
        let shift_evs = comp.take_events();
        assert!(
            !shift_evs
                .iter()
                .any(|e| matches!(e.kind, EventKind::Click { .. })),
            "a shift bar release emits no collapse click"
        );
        for ev in shift_evs {
            d.deliver(&ev).expect("delivery runs");
        }
        d.render().expect("render");
        assert_eq!(
            sel_of(&mut d),
            both_sorted,
            "the shift bar click added box_b without collapsing"
        );
    }

    #[test]
    fn selection_tear_spawn_mints_the_portable_snapshot() {
        // ADR-0313: a tear stamp carrying a member list under ui.selection()
        // mints both the presenting morph and the ui.selection entity with
        // ui.selection.morph memberships in one stamped transaction.
        let (mut d, seed, ids) = select_mode_fixture();
        let stamp = TearStamp {
            value: Value::list(vec![
                Value::box_(seed.box_a, Vec::new()),
                Value::box_(seed.box_b, Vec::new()),
            ]),
            view: Value::box_(ids.ui_selection, Vec::new()),
            w: 80.0,
            h: 40.0,
        };
        let n = tear_spawn(
            &mut d.machine,
            &ids,
            &stamp,
            seed.screen,
            geometry(ids.point, 12.0, 18.0),
        )
        .expect("selection spawn runs");
        assert!(n > 0, "the spawn committed");
        let morph_view = id(&d.machine, "ui.morph.view").expect("view attr");
        let sel_view = Value::box_(ids.ui_selection, Vec::new());
        let spawned = d.machine.checkout.entities_by_value(morph_view, &sel_view);
        assert_eq!(spawned.len(), 1, "one snapshot morph minted");
        let morph = spawned[0];
        let value = d
            .machine
            .checkout
            .attr_values(morph, id(&d.machine, "ui.morph.value").expect("value attr"))
            .into_iter()
            .next()
            .expect("value present");
        let sel = ref_of(&value);
        assert!(
            d.machine
                .checkout
                .attr_values(
                    sel,
                    id(&d.machine, "ui.selection.morph").expect("membership attr")
                )
                .into_iter()
                .map(|v| ref_of(&v))
                .collect::<std::collections::HashSet<_>>()
                .contains(&seed.box_a),
            "membership copied"
        );
    }
}

/// The demo boot suite (ADR-0170): the one deliberately demo-coupled test
/// module, allowlisted and narrow. It asserts boot, seed, render,
/// serialization, and seed-once behavior — never content counts or shapes
/// (those belong to `mnt/demo.mnt`'s own test attrs and the screenshot
/// goldens). `template_machine()` is the demo-bearing seam here; the
/// machinery tests use `fixture_machine()`.
#[cfg(test)]
mod demo_boot_tests {
    use super::*;
    use crate::emit::expect;
    use crate::render::Compositor;

    fn driver() -> Driver {
        Driver::new(crate::glossary::template_machine())
    }

    #[test]
    fn seeds_and_renders_the_board() {
        // The demo's boot claim: the source seeds, the first emission is the
        // full log, every presented morph gets a frame, the chrome presents,
        // the scene paints clean, and an unchanged second render is quiet.
        let mut d = driver();
        let seed = demo_entities(&d.machine).expect("fixture entities");
        let first = d.render().expect("the first render");
        for line in d.machine.drain_emitted() {
            println!("{line}");
        }
        assert!(!first.is_empty(), "the first emission is the full log");
        let board = expect::presented_board(&d.machine);
        assert_eq!(
            d.board_morphs.len(),
            expect::child_morph_count(&d.machine, board),
            "every morph parented to the presented board has a frame"
        );
        assert!(d.board_morphs.contains(&seed.home_doc));
        assert!(
            d.screen_morphs.contains(&seed.inspector),
            "the chrome presents"
        );
        assert!(d.root_id().is_some());
        assert!(d.board_plane_id().is_some());

        let mut comp = Compositor::new();
        comp.apply_log(&first);
        assert!(comp.take_warnings().is_empty(), "no compositor warnings");

        let second = d.render().expect("the second render");
        assert!(second.is_empty(), "no changes → no deltas");
    }

    #[test]
    fn window_bar_labels_walk_the_demo_names() {
        // ADR-0257's acceptance cases: chrome falls to the view ident,
        // caption morphs title the board's db.label, specimen morphs title
        // their own db.label, and home's link buttons title their labels
        // instead of the db.command view ident.
        let m = crate::glossary::template_machine();
        let ids = Ids::resolve(&m).expect("ids");
        let label = |name: &str| {
            let morph = id(&m, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            window_label(&m, &ids, morph).unwrap_or_else(|e| panic!("{name}: {e}"))
        };
        assert_eq!(label("demo.morph.chrome"), "demo.inspector");
        assert_eq!(label("demo.caption.board.text"), "text");
        assert_eq!(label("demo.morph.animation.loop"), "looping sprite");
        assert_eq!(label("demo.morph.repl.live"), "live");
        assert_eq!(label("demo.morph.home.link.text"), "text");
    }

    #[test]
    fn demo_data_seeds_once_and_forks_skip_loudly() {
        // Seed-once semantics: a fresh vocabulary-only machine seeds; a
        // second load skips (the source never clobbers stored demo state, a
        // hard reset re-seeds); force re-lands (the dev loop); and a log
        // whose demo idents point at foreign entities refuses the load and
        // skips loudly — the boot continues without re-seeding.
        let glossary = crate::validator::read_stdlib_text().expect("stdlib readable");
        let demo = crate::validator::read_demo_text().expect("demo readable");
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
        // shape on demo.morph.new.entity — the probe counts it stale and
        // the definitions re-land once (a second load skips).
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
        let demo_node = crate::ids::now_v7();
        forked
            .transact(
                vec![
                    (
                        crate::db::Op::Assert,
                        demo_node,
                        crate::idents::DB_IDENT,
                        Value::string("demo".into()),
                    ),
                    (
                        crate::db::Op::Assert,
                        demo_node,
                        crate::idents::DB_SCHEMA,
                        Value::box_(crate::idents::DB_NAMESPACE, Vec::new()),
                    ),
                    (
                        crate::db::Op::Assert,
                        foreign,
                        crate::idents::DB_IDENT,
                        Value::string("demo.card".into()),
                    ),
                ],
                Value::string("age: a foreign entry ident".into()),
            )
            .expect("aged");
        assert!(
            !load_demo_text(&mut forked, &demo, false).expect("fork skips"),
            "a forked log skips the seed"
        );
    }

    /// Finds a tagged section in the compositor tree, returning its id and
    /// absolute canvas-plane bounds (the local half of the tag locator over
    /// the real emitted log).
    fn tagged_bounds(
        comp: &Compositor,
        id: render::Id,
        tag: &str,
        ox: f64,
        oy: f64,
    ) -> Option<(render::Id, f64, f64, f64, f64)> {
        let sec = comp.section(id)?;
        let x = ox + sec.position.x;
        let y = oy + sec.position.y;
        if sec.tag.as_deref() == Some(tag) {
            return Some((id, x, y, sec.size.w, sec.size.h));
        }
        for child in &sec.children {
            if let Some(found) = tagged_bounds(comp, *child, tag, x, y) {
                return Some(found);
            }
        }
        None
    }

    /// Routes one press/release at a canvas point through the compositor and
    /// delivers every produced event through the driver's real delivery path.
    fn route_click(comp: &mut Compositor, d: &mut Driver, at: render::Point) {
        let _ = comp.take_events();
        let hit = comp.pointer_down(at);
        assert!(
            hit.is_some(),
            "the press at {at:?} hits a capturing section"
        );
        comp.pointer_up(at);
        for ev in comp.take_events() {
            d.deliver(&ev)
                .unwrap_or_else(|e| panic!("delivery failed: {e}"));
        }
    }

    fn render_into(d: &mut Driver, comp: &mut Compositor) {
        let msgs = d.render().expect("render");
        comp.apply_log(&msgs);
    }

    fn texts_in(comp: &Compositor, id: render::Id, out: &mut Vec<String>) {
        if let Some(ops) = comp.section_ops(id) {
            for op in ops {
                if let render::DrawOp::Text { text, .. } = op {
                    out.push(text.clone());
                }
            }
        }
        if let Some(sec) = comp.section(id) {
            for child in &sec.children {
                texts_in(comp, *child, out);
            }
        }
    }

    fn scene_texts(comp: &Compositor, root: render::Id) -> Vec<String> {
        let mut out = Vec::new();
        texts_in(comp, root, &mut out);
        out
    }

    fn set_editor_bitmap(
        d: &mut Driver,
        editor: uuid::Uuid,
        encoding: &str,
        width: i64,
        height: i64,
        data: Vec<u8>,
    ) {
        let bmp = uuid::Uuid::now_v7();
        let size_id = id(&d.machine, "bitmap.size").expect("bitmap.size");
        let enc_id = id(&d.machine, "bitmap.encoding").expect("bitmap.encoding");
        let data_id = id(&d.machine, "bitmap.data").expect("bitmap.data");
        let enc_case = id(&d.machine, encoding).expect("encoding case");
        let val_attr = id(&d.machine, "ui.morph.value").expect("ui.morph.value");
        let old = d
            .machine
            .checkout
            .attr_values(editor, val_attr)
            .into_iter()
            .next();
        let mut batch = vec![
            (
                crate::db::Op::Assert,
                bmp,
                size_id,
                Value::box_(size_id, vec![Value::int(width), Value::int(height)]),
            ),
            (
                crate::db::Op::Assert,
                bmp,
                enc_id,
                Value::box_(enc_case, Vec::new()),
            ),
            (crate::db::Op::Assert, bmp, data_id, Value::bytes(data)),
        ];
        if let Some(old) = old {
            batch.push((crate::db::Op::Retract, editor, val_attr, old));
        }
        batch.push((
            crate::db::Op::Assert,
            editor,
            val_attr,
            Value::box_(bmp, Vec::new()),
        ));
        d.machine
            .transact(batch, Value::string("bitmap editor driver test".into()))
            .expect("the editor's bitmap value commits");
    }

    #[test]
    fn bitmap_editor_controls_and_palette_deliver_through_the_compositor() {
        // ADR-0227/0229's delivery-path probe: a real template machine, the
        // graphics board presented, the editor selected, and every gesture
        // routed through the compositor's hit-test/retarget and the driver's
        // delivery into the inspector extension and the palette view.
        let mut d = driver();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let graphics = id(&d.machine, "demo.board.bitmap").expect("bitmap board");
        let editor = id(&d.machine, "demo.morph.bitmap.editor").expect("editor morph");
        present_board(&mut d, &ids, screen, graphics, "bitmap editor driver test")
            .expect("present the graphics board");
        let selected_attr = id(&d.machine, "ui.screen.selected").expect("ui.screen.selected");
        d.machine
            .transact(
                vec![(
                    crate::db::Op::Assert,
                    screen,
                    selected_attr,
                    Value::box_(editor, Vec::new()),
                )],
                Value::string("select the bitmap editor".into()),
            )
            .expect("selection commits");
        let mut comp = Compositor::new();
        render_into(&mut d, &mut comp);

        // mono1 default controls: zoom out stepper through the routed click.
        let (_, x, y, w, h) =
            tagged_bounds(&comp, d.root_id().expect("root"), "zoom out", 0.0, 0.0)
                .expect("the inspector paints the zoom-out button");
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(x + w / 2.0, y + h / 2.0),
        );
        render_into(&mut d, &mut comp);
        let scale_attr = id(&d.machine, "demo.bitmap.editor.scale").expect("scale attr");
        let scale = d
            .machine
            .checkout
            .attr_values(editor, scale_attr)
            .into_iter()
            .next();
        assert_eq!(scale, Some(Value::int(4)), "zoom out halves the default 8");

        // theme2: the symbolic strip's untagged click hit-tests the slot.
        set_editor_bitmap(&mut d, editor, "bitmap.encoding.theme2", 4, 1, vec![0]);
        render_into(&mut d, &mut comp);
        let (_, mx, my, _, _) = tagged_bounds(
            &comp,
            d.root_id().expect("root"),
            "extension mount",
            0.0,
            0.0,
        )
        .expect("the extension mounts under the selected editor");
        // slot 2 swatch: local (68, 20) size 24×24
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(mx + 68.0 + 12.0, my + 20.0 + 12.0),
        );
        render_into(&mut d, &mut comp);
        let slot_attr = id(&d.machine, "demo.bitmap.editor.slot").expect("slot attr");
        let slot = d
            .machine
            .checkout
            .attr_values(editor, slot_attr)
            .into_iter()
            .next();
        assert_eq!(slot, Some(Value::int(2)), "the strip click writes slot 2");

        // rgba8: the palette launch button mounts the grid palette selected;
        // a routed swatch click picks its color into the editor's param.
        set_editor_bitmap(&mut d, editor, "bitmap.encoding.rgba8", 2, 1, vec![0; 8]);
        render_into(&mut d, &mut comp);
        let (_, px, py, pw, ph) =
            tagged_bounds(&comp, d.root_id().expect("root"), "palette", 0.0, 0.0)
                .expect("the rgba8 section paints the palette launch");
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(px + pw / 2.0, py + ph / 2.0),
        );
        render_into(&mut d, &mut comp);
        let target_attr = id(&d.machine, "demo.palette.target").expect("palette target");
        let palette = d
            .machine
            .checkout
            .entities_with(target_attr)
            .into_iter()
            .find(|e| {
                d.machine
                    .checkout
                    .attr_values(*e, target_attr)
                    .into_iter()
                    .next()
                    .map(|v| ref_of(&v))
                    == Some(editor)
            })
            .expect("the palette morph mounts with the editor as target");
        // the palette sits at (12, 12); swatch 1 is at local (36, 8), 24×24.
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(12.0 + 36.0 + 12.0, 12.0 + 8.0 + 12.0),
        );
        render_into(&mut d, &mut comp);
        let color_attr = id(&d.machine, "demo.bitmap.editor.color").expect("color attr");
        let rgba_id = id(&d.machine, "color.rgba").expect("color.rgba");
        let expected = Value::box_(
            rgba_id,
            vec![
                Value::int(64),
                Value::int(64),
                Value::int(64),
                Value::float(1.0),
            ],
        );
        let color = d
            .machine
            .checkout
            .attr_values(editor, color_attr)
            .into_iter()
            .next();
        assert_eq!(color, Some(expected), "the palette pick writes the color");
        assert!(
            d.machine
                .checkout
                .attr_values(palette, ids.morph_view)
                .is_empty(),
            "the pick closes the palette morph"
        );
        let editor_frame = *d
            .frame_of
            .get(&editor)
            .expect("the editor frame survives the palette close");
        assert_eq!(
            comp.focus(),
            Some(editor_frame),
            "the pick returns focus to the editor"
        );
        let selected = d
            .machine
            .checkout
            .attr_values(screen, selected_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v));
        assert_eq!(
            selected,
            Some(editor),
            "the pick returns the selection to the editor"
        );
    }

    #[test]
    fn demo_clock_board_wakes_stampless_and_closing_disarms() {
        // ADR-0232's delivery-path probe: the home board has no subscription
        // (the timer idles); presenting the clock board arms the 1 s tick and
        // renders the reference seed's digits; a wake advances the clock with
        // no transaction or datom added; closing the clock morph disarms it.
        let mut d = driver();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let screen = id(&d.machine, "ui.screen.root").expect("screen");
        let clock_board = id(&d.machine, "demo.board.clock").expect("clock board");
        let clock = id(&d.machine, "demo.morph.clock").expect("clock morph");
        let home = d.render_at(REFERENCE_UNIX).expect("home render");
        let mut comp = Compositor::new();
        comp.apply_log(&home);
        assert_eq!(d.tick_ms(), None, "the home board subscribes nothing");

        present_board(&mut d, &ids, screen, clock_board, "demo clock driver test")
            .expect("present the clock board");
        let msgs = d.render_at(REFERENCE_UNIX).expect("clock board render");
        comp.apply_log(&msgs);
        let root = d.root_id().expect("root");
        assert_eq!(d.tick_ms(), Some(1000), "the clock board arms the timer");
        assert!(
            scene_texts(&comp, root).contains(&"22:13:20".to_string()),
            "the clock renders the reference seed: {:?}",
            scene_texts(&comp, root)
        );

        let tx_before: Vec<_> = d
            .machine
            .checkout
            .datoms(None, None, None)
            .map(|d| d.tx)
            .collect();
        let datoms_before = d.machine.checkout.datoms(None, None, None).count();
        let deltas = d.wake(REFERENCE_UNIX + 1).expect("wake");
        assert!(!deltas.is_empty(), "a changed second emits deltas");
        comp.apply_log(&deltas);
        assert!(
            scene_texts(&comp, root).contains(&"22:13:21".to_string()),
            "the wake repaints the next second"
        );
        let tx_after: Vec<_> = d
            .machine
            .checkout
            .datoms(None, None, None)
            .map(|d| d.tx)
            .collect();
        assert_eq!(tx_before, tx_after, "a wake stamps no transaction");
        assert_eq!(
            d.machine.checkout.datoms(None, None, None).count(),
            datoms_before,
            "a wake writes no datom (undo/history untouched)"
        );

        // Close the clock morph through the ordinary command channel.
        let close = Value::box_(
            id(&d.machine, "demo.morph.close").expect("close command"),
            vec![Value::box_(clock, Vec::new())],
        );
        machinery_execute(&mut d.machine, close).expect("the close commits");
        let msgs = d.render_at(REFERENCE_UNIX + 2).expect("post-close render");
        comp.apply_log(&msgs);
        assert_eq!(d.tick_ms(), None, "closing the clock disarms the timer");
        let after = d.wake(REFERENCE_UNIX + 3).expect("wake");
        assert!(after.is_empty(), "a closed clock's board does not wake");
    }

    /// Commits one selection on a screen (the fit tests' staging). The fit
    /// tests also exercise the real compositor/delivery path; this stages the
    /// out-of-band cases directly.
    fn set_screen_selection(d: &mut Driver, screen: uuid::Uuid, picked: uuid::Uuid) {
        let attr = id(&d.machine, "ui.screen.selected").expect("selected attr");
        let mut batch = Vec::new();
        if let Some(old) = d
            .machine
            .checkout
            .attr_values(screen, attr)
            .into_iter()
            .next()
        {
            batch.push((crate::db::Op::Retract, screen, attr, old));
        }
        batch.push((
            crate::db::Op::Assert,
            screen,
            attr,
            Value::box_(picked, Vec::new()),
        ));
        d.machine
            .transact(batch, Value::string("fit test: selection".into()))
            .expect("selection commits");
    }

    fn fitted_height(d: &Driver, morph: uuid::Uuid) -> f64 {
        expect::morph_geometry(&d.machine, morph, "ui.morph.size").1
    }

    #[test]
    fn post_commit_fit_tracks_selections_param_writes_and_out_of_band_flips() {
        let mut d = driver();
        let ids = Ids::resolve(&d.machine).expect("ids");
        let seed = demo_entities(&d.machine).expect("demo");
        let screen = seed.screen;
        let graphics = id(&d.machine, "demo.board.graphics").expect("graphics board");
        present_board(&mut d, &ids, screen, graphics, "fit test: graphics").expect("present");
        let mut comp = Compositor::new();
        render_into(&mut d, &mut comp);
        assert_eq!(
            fitted_height(&d, seed.inspector),
            234.0,
            "the seed / no selection is the floor"
        );
        let dark_chrome = id(&d.machine, "demo.morph.chrome.dark").expect("dark chrome");
        assert_eq!(
            fitted_height(&d, dark_chrome),
            234.0,
            "the dark twin fits alongside the root"
        );

        // A selection change through the real compositor/delivery path:
        // clicking a clause-less shape commits selection, and the fit pass
        // no-ops (height already the floor, no transaction from the pass).
        let fr = d
            .frame_rects
            .iter()
            .find(|r| r.morph == seed.shape_a)
            .expect("shape frame rect");
        let at = render::Point::new(fr.x + fr.w / 2.0, fr.y + fr.h / 2.0);
        route_click(&mut comp, &mut d, at);
        let after_click = d.machine.db.tx_order().len();
        render_into(&mut d, &mut comp);
        assert_eq!(
            d.machine.db.tx_order().len(),
            after_click,
            "a clause-less selection no-ops the fit: no transaction from the pass"
        );
        assert_eq!(fitted_height(&d, seed.inspector), 234.0);

        // Present the bitmap board and select its editor (mono1: 190 + 88).
        let bitmap_board = id(&d.machine, "demo.board.bitmap").expect("bitmap board");
        present_board(&mut d, &ids, screen, bitmap_board, "fit test: bitmap").expect("present");
        let editor = seed.bitmap_editor;
        set_screen_selection(&mut d, screen, editor);
        render_into(&mut d, &mut comp);
        assert_eq!(
            fitted_height(&d, seed.inspector),
            322.0,
            "mono1's inspector section measures 88"
        );

        // An extension param write through the routed click: zoom out; the
        // fit does not change, so the pass stamps nothing extra.
        let root = d.root_id().expect("root");
        let (_, x, y, w, h) = tagged_bounds(&comp, root, "zoom out", 0.0, 0.0)
            .expect("the mono1 extension paints zoom out");
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(x + w / 2.0, y + h / 2.0),
        );
        let after_param = d.machine.db.tx_order().len();
        render_into(&mut d, &mut comp);
        assert_eq!(
            d.machine.db.tx_order().len(),
            after_param,
            "a param write that leaves the fit unchanged stamps nothing from the pass"
        );
        assert_eq!(fitted_height(&d, seed.inspector), 322.0);

        // An out-of-band batch: flipping the selected editor's subject to
        // theme2 grows the section to 126 -> 316 (one fit transaction);
        // flipping back to mono1 shrinks it to 278.
        set_editor_bitmap(&mut d, editor, "bitmap.encoding.theme2", 4, 1, vec![0]);
        let before_theme2 = d.machine.db.tx_order().len();
        render_into(&mut d, &mut comp);
        assert_eq!(
            fitted_height(&d, seed.inspector),
            336.0,
            "theme2's inspector section measures 126"
        );
        assert_eq!(
            d.machine.db.tx_order().len(),
            before_theme2 + 1,
            "a changing fit stamps exactly one transaction"
        );
        set_editor_bitmap(&mut d, editor, "bitmap.encoding.mono1", 4, 1, vec![0]);
        render_into(&mut d, &mut comp);
        assert_eq!(
            fitted_height(&d, seed.inspector),
            322.0,
            "the encoding flip shrinks the frame"
        );

        // Hidden chrome still fits: state is truth.
        toggle_layer(&mut d.machine, 1).expect("hide chrome");
        set_screen_selection(&mut d, screen, seed.shape_a);
        render_into(&mut d, &mut comp);
        assert_eq!(
            fitted_height(&d, seed.inspector),
            234.0,
            "hidden chrome still fits to its state"
        );
        toggle_layer(&mut d.machine, 0).expect("show chrome");
        render_into(&mut d, &mut comp);
        assert_eq!(fitted_height(&d, seed.inspector), 234.0);

        // Every screen: a db.command selection on the dark screen fits its
        // twin while the root chrome keeps its own fit.
        let dark_screen = id(&d.machine, "ui.screen.root.dark").expect("dark screen");
        let button = id(&d.machine, "demo.morph.home.link.text").expect("a db.command morph");
        set_screen_selection(&mut d, dark_screen, button);
        render_into(&mut d, &mut comp);
        assert_eq!(
            fitted_height(&d, dark_chrome),
            336.0,
            "the dark twin fits its own selection"
        );
        assert_eq!(
            fitted_height(&d, seed.inspector),
            234.0,
            "the root chrome keeps its own fit"
        );
    }

    #[test]
    fn stale_vocabulary_re_lands_and_boot_repair_defaults_the_origin() {
        // A log recorded before ui.screen.origin existed: correctness-mode
        // boot replays it, the freshness probe fails, the bundled source
        // re-lands, boot repair defaults the stored screen's missing attr,
        // and the driver renders.
        let mut machine = crate::glossary::template_machine();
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
                    (
                        crate::db::Op::Retract,
                        screen,
                        id(&machine, "db.schema").expect("db.schema"),
                        Value::box_(id(&machine, "ui.screen").expect("ui.screen"), Vec::new()),
                    ),
                ],
                Value::string("age the log".into()),
            )
            .expect("aged");
        assert!(
            id(&machine, "ui.screen.origin").is_err(),
            "the ident is gone"
        );
        let source = crate::validator::read_stdlib_text().unwrap();
        let loaded = load_glossary_text(&mut machine, &source, false).expect("load");
        assert!(loaded, "a stale vocabulary re-lands");
        assert!(
            id(&machine, "ui.screen.origin").is_ok(),
            "the ident is back"
        );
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
        let mut d = Driver::new(machine);
        d.render().expect("the repaired session renders");
    }

    fn run(m: &mut Machine, src: &str) -> Vec<Result<crate::interp::machine::Solution, Value>> {
        let items = crate::parser::parse_top(src).expect("source parses");
        let (p, named) = crate::interp::lower::lower(&items, &mut m.idents).expect("source lowers");
        m.ask(p, named).by_ref().collect()
    }

    fn ask_rows(m: &mut Machine, src: &str) -> Vec<uuid::Uuid> {
        let results = run(m, src);
        assert_eq!(results.len(), 1, "one query solution: {src}");
        let sol = results.into_iter().next().unwrap().expect("query succeeds");
        let rows = sol
            .bindings
            .iter()
            .find(|(n, _)| n == "rows")
            .expect("rows bound")
            .1
            .clone();
        let (head, items) = rows.resolve_box().expect("rows is a list");
        assert_eq!(head, crate::idents::LIST);
        items.iter().map(ref_of).collect()
    }

    fn route_drag(comp: &mut Compositor, d: &mut Driver, from: render::Point, to: render::Point) {
        let _ = comp.take_events();
        assert!(comp.pointer_down(from).is_some(), "the press hits");
        comp.pointer_move(to);
        comp.pointer_up(to);
        for ev in comp.take_events() {
            d.deliver(&ev)
                .unwrap_or_else(|e| panic!("delivery failed: {e}"));
        }
    }

    fn click_tag(comp: &mut Compositor, d: &mut Driver, tag: &str) {
        let (_, x, y, w, h) = tagged_bounds(comp, d.root_id().expect("root"), tag, 0.0, 0.0)
            .unwrap_or_else(|| panic!("tag {tag} painted"));
        route_click(comp, d, render::Point::new(x + w / 2.0, y + h / 2.0));
    }

    #[test]
    fn inspector_navigation_picks_edit_and_drop_deliver_through_the_compositor() {
        // ADR-0289/0290/0291/0292 through the real delivery path: the
        // select toggle, a drag-cell drop activating the root screen, screen
        // picker switch to the dark screen and back, the grid-packed morph
        // picker selecting another roster morph (value untouched), the view
        // cell picker and plus add, and the explicit edit route.
        let mut d = driver();
        let mut comp = Compositor::new();
        render_into(&mut d, &mut comp);
        let ids = Ids::resolve(&d.machine).expect("ids");
        let root = id(&d.machine, "ui.screen.root").expect("root");
        let dark = id(&d.machine, "ui.screen.root.dark").expect("dark");

        // arm select mode
        click_tag(&mut comp, &mut d, "select");
        render_into(&mut d, &mut comp);
        let mode_attr = ids.screen_mode;
        assert!(
            d.machine
                .checkout
                .attr_values(root, mode_attr)
                .into_iter()
                .any(|v| ref_of(&v) == ids.mode_select),
            "select mode armed"
        );

        // Drag the screen cell onto its own region: the pane drop clause
        // accepts the screen ref and activates it (root marker written).
        let (_, sx, sy, sw, sh) =
            tagged_bounds(&comp, d.root_id().expect("root"), "screen", 0.0, 0.0)
                .expect("screen cell painted");
        route_drag(
            &mut comp,
            &mut d,
            render::Point::new(sx + 18.0, sy + sh / 2.0),
            render::Point::new(sx + sw - 18.0, sy + sh / 2.0),
        );
        let active_attr = ids.screen_active;
        assert_eq!(
            d.machine.checkout.entities_with(active_attr),
            vec![root],
            "the drop activated the root screen"
        );
        let last_tx = *d.machine.db.tx_order().last().expect("drop commit");
        let stamp = d
            .machine
            .checkout
            .datoms(Some(last_tx), Some(crate::idents::DB_TX_COMMAND), None)
            .next()
            .expect("the accepted drop stamps its command");
        let activate_id = id(&d.machine, "ui.screen.activate").expect("activate");
        assert_eq!(
            stamp.value,
            Value::box_(activate_id, vec![Value::box_(root, Vec::new())]),
            "the accepted drop stamps ui.screen.activate(root)"
        );

        render_into(&mut d, &mut comp);

        // The screen cell is also a click (ADR-0273 zero-delta tear click):
        // it opens the screen picker.
        click_tag(&mut comp, &mut d, "screen");
        render_into(&mut d, &mut comp);
        let screen_sel_attr = ids.screen_selected;
        let picker = d
            .machine
            .checkout
            .attr_values(root, screen_sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("screen picker mounts selected");
        assert_eq!(
            d.machine
                .checkout
                .attr_values(picker, ids.morph_view)
                .into_iter()
                .next()
                .map(|v| ref_of(&v)),
            Some(id(&d.machine, "ui.picker").expect("ui.picker")),
            "the screen picker is a ui.picker"
        );
        // Pick the dark screen (second roster row; rows sorted by entity id).
        let frame = *d.frame_of.get(&picker).expect("picker frame");
        let rect = comp.section(frame).expect("picker frame section").position;
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(rect.x + 100.0, rect.y + 4.0 + 14.0 + 7.0),
        );
        render_into(&mut d, &mut comp);
        assert_eq!(
            d.machine.checkout.entities_with(active_attr),
            vec![dark],
            "the pick activated the dark screen"
        );
        let dark_chrome = id(&d.machine, "demo.morph.chrome.dark").expect("dark chrome");
        assert!(
            d.frame_of.contains_key(&dark_chrome),
            "the dark screen's own chrome renders"
        );
        assert!(
            !d.frame_of
                .contains_key(&id(&d.machine, "demo.morph.chrome").expect("chrome")),
            "the root chrome leaves with its screen"
        );

        // The dark screen keeps its own state (mode absent = browse); its
        // screen cell click opens the picker and picks root back.
        click_tag(&mut comp, &mut d, "screen");
        render_into(&mut d, &mut comp);
        let picker2 = d
            .machine
            .checkout
            .attr_values(dark, screen_sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("dark screen picker");
        let frame2 = *d.frame_of.get(&picker2).expect("picker2 frame");
        let rect2 = comp
            .section(frame2)
            .expect("picker2 frame section")
            .position;
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(rect2.x + 100.0, rect2.y + 4.0 + 7.0),
        );
        render_into(&mut d, &mut comp);
        assert_eq!(
            d.machine.checkout.entities_with(active_attr),
            vec![root],
            "the pick re-activated the root screen"
        );
        assert!(
            d.machine
                .checkout
                .attr_values(root, mode_attr)
                .into_iter()
                .any(|v| ref_of(&v) == ids.mode_select),
            "per-screen state rides along: root is still select"
        );

        // Select the first roster morph directly, then open the morph
        // picker through the value cell and pick the second roster row.
        let rows = ask_rows(
            &mut d.machine,
            "db.query.run(rows, demo.morph.query(ui.screen.root()))",
        );
        assert!(rows.len() >= 2, "home roster has multiple morphs");
        let old = rows[0];
        let target = rows[1];
        let old_value = d
            .machine
            .checkout
            .attr_values(old, ids.morph_value)
            .into_iter()
            .next()
            .expect("old morph value");
        let sel_cmd = Value::box_(
            ids.screen_select,
            vec![Value::box_(root, Vec::new()), Value::box_(old, Vec::new())],
        );
        machinery_execute(&mut d.machine, sel_cmd).expect("selection commits");
        render_into(&mut d, &mut comp);

        click_tag(&mut comp, &mut d, "value");
        render_into(&mut d, &mut comp);
        let mpicker = d
            .machine
            .checkout
            .attr_values(root, screen_sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("morph picker selected");
        assert!(mpicker != old);
        let mframe = *d.frame_of.get(&mpicker).expect("morph picker frame");
        let mrect = comp
            .section(mframe)
            .expect("morph picker frame section")
            .position;
        // two-column grid: index 1 -> column 0, row 1 (or column 1 row 0
        // when the roster has only two rows).
        let per = (rows.len() + 1) / 2;
        let idx = rows
            .iter()
            .position(|r| *r == target)
            .expect("target in roster");
        let col = idx / per.max(1);
        let row = idx % per.max(1);
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(
                mrect.x + col as f64 * 120.0 + 60.0,
                mrect.y + 4.0 + row as f64 * 14.0 + 7.0,
            ),
        );
        render_into(&mut d, &mut comp);
        let selected = d
            .machine
            .checkout
            .attr_values(root, screen_sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("target selected");
        assert_eq!(selected, target, "the morph pick selected the roster row");
        assert_eq!(
            d.machine
                .checkout
                .attr_values(old, ids.morph_value)
                .into_iter()
                .next(),
            Some(old_value.clone()),
            "the pick never writes the selection's value"
        );
        let target_value = d
            .machine
            .checkout
            .attr_values(target, ids.morph_value)
            .into_iter()
            .next()
            .expect("target value");
        assert!(
            !d.machine
                .checkout
                .attr_values(mpicker, ids.morph_view)
                .into_iter()
                .next()
                .is_some(),
            "the picker closed"
        );

        // View cell opens the view picker; a row pick closes it and returns
        // selection to the target.
        click_tag(&mut comp, &mut d, "view");
        render_into(&mut d, &mut comp);
        let vpicker = d
            .machine
            .checkout
            .attr_values(root, screen_sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("view picker selected");
        let vframe = *d.frame_of.get(&vpicker).expect("view picker frame");
        let vrect = comp.section(vframe).expect("view picker frame").position;
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(vrect.x + 100.0, vrect.y + 4.0 + 7.0),
        );
        render_into(&mut d, &mut comp);
        assert_eq!(
            d.machine
                .checkout
                .attr_values(root, screen_sel_attr)
                .into_iter()
                .next()
                .map(|v| ref_of(&v)),
            Some(target),
            "the view pick returns selection to the target"
        );
        // The plus opens the same picker with the add intent; picking adds
        // a fresh presentation at the picker's frame and selects it.
        click_tag(&mut comp, &mut d, "+");
        render_into(&mut d, &mut comp);
        let apicker = d
            .machine
            .checkout
            .attr_values(root, screen_sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("add picker selected");
        assert_eq!(
            d.machine
                .checkout
                .attr_values(apicker, ids.morph_view)
                .into_iter()
                .next()
                .map(|v| ref_of(&v)),
            Some(id(&d.machine, "ui.picker").expect("picker")),
            "the add picker opens"
        );
        let a_frame = *d.frame_of.get(&apicker).expect("add picker frame");
        let a_rect = comp.section(a_frame).expect("add picker frame").position;
        route_click(
            &mut comp,
            &mut d,
            render::Point::new(a_rect.x + 100.0, a_rect.y + 4.0 + 7.0),
        );
        render_into(&mut d, &mut comp);
        let added = d
            .machine
            .checkout
            .attr_values(root, screen_sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("added morph selected");
        assert!(added != target, "the plus adds a fresh morph");
        assert!(added != apicker);
        assert_eq!(
            d.machine
                .checkout
                .attr_values(added, ids.morph_value)
                .into_iter()
                .next(),
            Some(target_value.clone()),
            "the fresh presentation carries the target's value"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(target, ids.morph_value)
                .into_iter()
                .next(),
            Some(target_value),
            "the source stays untouched"
        );

        // The edit route edits the selected morph entity (its own editor),
        // never routing through the old value editor branch.
        click_tag(&mut comp, &mut d, "edit");
        render_into(&mut d, &mut comp);
        let editor = d
            .machine
            .checkout
            .attr_values(root, screen_sel_attr)
            .into_iter()
            .next()
            .map(|v| ref_of(&v))
            .expect("editor selected");
        assert!(editor != added);
        assert_eq!(
            d.machine
                .checkout
                .attr_values(editor, ids.morph_view)
                .into_iter()
                .next()
                .map(|v| ref_of(&v)),
            Some(id(&d.machine, "db.entity").expect("db.entity")),
            "edit opens db.entity over the selected morph"
        );
        assert_eq!(
            d.machine
                .checkout
                .attr_values(editor, ids.morph_value)
                .into_iter()
                .next()
                .map(|v| ref_of(&v)),
            Some(added),
            "the editor's subject is the selected morph"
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
        let glossary = crate::validator::read_stdlib_text().unwrap();
        let demo = crate::validator::read_demo_text().unwrap();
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
#[ignore = "perf probe, not an assertion; run with --ignored"]
fn bench_move_render_font_gallery() {
    let mut driver = Driver::new(crate::glossary::load_disk_machine());
    let ids = Ids::resolve(&driver.machine).unwrap();
    let screen = id(&driver.machine, "ui.screen.root").unwrap();
    let gallery = id(&driver.machine, "demo.board.font").unwrap();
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
    let morph = id(&driver.machine, "demo.caption.board.font").unwrap();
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
#[ignore = "perf probe, not an assertion; run with --ignored"]
fn bench_move_render_log_scaling() {
    let mut driver = Driver::new(crate::glossary::load_disk_machine());
    let ids = Ids::resolve(&driver.machine).unwrap();
    let screen = id(&driver.machine, "ui.screen.root").unwrap();
    let gallery = id(&driver.machine, "demo.board.font").unwrap();
    present_board(&mut driver, &ids, screen, gallery, "perf probe").unwrap();
    driver.render().unwrap();

    // The drag subject: the caption morph, flipped between two positions —
    // every measured commit is the same two datoms.
    let morph = id(&driver.machine, "demo.caption.board.font").unwrap();
    let original = driver
        .machine
        .checkout
        .attr_values(morph, ids.morph_position)
        .into_iter()
        .next()
        .unwrap();
    let mut at_original = true; // the loop below flip-flops from this state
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
    println!("warm-up move render: {:?} ({} delta msgs)", d, n);
    let (d, n) = move_commit(&mut driver, &ids, true);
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
}

/// The character-table view's per-goal anatomy (the repaint-perf workstream's
/// plan step 4): the table morph's ~52 ms view invocation decomposed by
/// timing its in-language pieces in isolation — `font.characters`, the
/// `pitch` lookup, one `row`, the full `rows` walk, and the whole view
/// invocation. Verdict recorded in NOTES.md.
#[test]
#[ignore = "perf probe, not an assertion; run with --ignored"]
fn bench_char_table_row_anatomy() {
    let mut driver = Driver::new(crate::glossary::load_disk_machine());
    let ids = Ids::resolve(&driver.machine).unwrap();
    let table = id(&driver.machine, "demo.morph.font.table").unwrap();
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
