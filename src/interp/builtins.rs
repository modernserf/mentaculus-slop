//! The builtin table (ADR-0022(g)): the operator boxes, `ok`/`fail`, `log`
//! — the one effect, shipped as a native builtin marked for later migration
//! onto the ADR-0011 handler machinery — the range predicates
//! `range.to`/`range.through` (ADR-0017) and the membership/iteration form
//! `range` (phase ②), the collection mechanism `list.collect`/`map.collect`
//! (ADR-0014), the runtime application head `apply`, and `string.concat`
//! (phase ③), and — phase ④ — `throw/1` (ADR-0011 decision 6: the payload
//! may be computed or variable-bound at run time, so this is a runtime
//! builtin, not a lowering rewrite; `catch` has NO arm here — lowering
//! rewrites its predicate-position calls first, and a splat-hoisted `@catch(...)`
//! dispatch-misses, pinned acceptable: control constructs are not
//! value-producing).
//!
//! Division (`//3` — head `/`, arity 3) dispatches the IEEE division
//! builtin since ADR-0026 (always float, zero divisor ±inf/NaN — no error
//! case); unary negation dispatches as `-/2` (`-(out, x)`, the splat
//! target of prefix `-x`), while the bare one-argument call `-(x)` has no
//! arm (negation needs an output slot) and the `@(x)` box form (`@/1`)
//! likewise dispatch-misses. The control constructs have no arms: the try
//! blocks are lowering-level syntax (ADR-0030(6)) and `catch` is rewritten at
//! lowering, so a splat-hoisted call dispatch-misses (pinned acceptable —
//! splat over a control construct is meaningless).
//!
//! Error values keep their ADR-0016 shape: `db.error.type_mismatch` is a box
//! `db.error.type_mismatch(expected, received)`, and as of phase ④ the
//! dispatch miss throws the standard `db.error.does_not_exist(name, arity)`
//! box. Only overflow remains a plain-string throw (no arithmetic case in
//! the ADR-0016 enum — need-driven extension); the REPL's `db.error.unhandled`
//! root wrap renders it bare (ADR-0022(h), phase ④).
//!
//! Phase ⑤ wires the database (ADR-0021's middle layer, ADR-0022(g) as
//! amended): `db.datom/3` — the pattern predicate, a row-walking generator shaped
//! like `range.to` whose rows are the **snapshot-at-call** materialization of
//! `Checkout::datoms` (pin 2: reads are pure; a transaction committed later in
//! the same entry never affects an in-flight enumeration); `db.query/2` — the
//! planned unit, data-in/data-out, evaluated as one nested-loop join over
//! entry-time row snapshots with the v1 shape-class planner (the placeholder
//! stance for #52); and — as of T4.2 (ADR-0049) — the **command vocabulary's
//! generic write** `db.transact/2`/`db.retract/2`: the bare call dispatches as
//! a builtin that sends the command through the channel (`log`'s mechanic),
//! the native root base handler approves by performing the transaction, and a
//! user `provide` on the head interposes as a policy scope. One command, one
//! transaction; the command value rides the transaction's `db.tx.command`
//! attr; `db.error.constraint` joined the ADR-0016 enum for the constraint
//! rejection throw (ADR-0022(g) as amended: the fourth prototype stand-in).
//!
//! The test surface (stdlib.md "Runtime vs. test assertions") is DB-resident
//! since ADR-0025's Tier-M migration: `test.ok`/`test.fail`/`test.eq` are
//! glossary clauses over the primitives that live here — `list.count` (the
//! wrapped-predicate enumerate-and-count core the assertions were), `string.display`
//! (the label/message rendering), `string.concat`, and native `throw`. The
//! glossary test runner (`test_runner` in `src/glossary.rs`) loads the
//! clauses like any entry and dispatches them through the DB-resident path.
//!
//! The list and map operation vocabulary (stdlib.md "Lists"/"Maps") is
//! native too, and for a structural reason: comprehension and inline-clause
//! bodies are wholly clause-local (free names mint fresh variables — the
//! pinned plan in `lower.rs`'s `lower_comprehension`), so the derived
//! spellings (`map.values` as `[v for map.item(k, v, m)]` in a glossary
//! clause) cannot see the outer clause's arguments. The clause-layer
//! vocabulary waits on the capture question (open question 57,
//! language.md); until then everything here is engine-side — including
//! `list.map`/`list.filter`, whose function arguments ride the same
//! machinery as `list.collect`'s ([`collect_clause`]: inline clause literal
//! or a variable bound to a stored clause value).
//!
//! The runtime type-check predicates (stdlib.md "Primitives") — `int/1`,
//! `float/1`, `string/1`, `bytes/1`, `map/1`, `box/1` — are native as well: the
//! predicate-form mirror of the declarative primitive type expressions
//! (database.md § Types; the range/ok one-entity-two-readings overload
//! precedent; `float` joined ADR-0026's literal landing, `bytes` ADR-0027's).

use crate::db::{ConstraintKind, Datom, Op, TxError};
use crate::interp::ir::{Predicate, Term};
use crate::interp::machine::{Machine, rename_predicate, rename_term};
use crate::interp::printer;
use crate::interp::unify::{
    Subst, deref_value, materialize, resolve_value, resolved, storable, unify_term_value,
    unify_values,
};
use crate::value::{Value, ValueData, VarId};
use std::collections::{HashMap, VecDeque};
use unicode_segmentation::UnicodeSegmentation;

/// Result of dispatching one builtin call.
#[derive(Debug)]
pub enum Flow {
    /// One solution, none further — proceed with the pending predicates. For a
    /// generator builtin this means *a candidate was just bound*; for a
    /// deterministic builtin (or a clause call) it just means "succeeded".
    Proceed,
    /// One solution now; `Cont` says how to re-enter the builtin on revisit.
    /// Produced by the range generators (ADR-0017) and the test-only
    /// generators, which exercise the resume hook's snapshot/restore path.
    Choice(Cont),
    /// Zero solutions — backtrack normally (the fail/throw split, ADR-0011).
    Fail,
    /// Abortive escape; unwinds choicepoint-by-choicepoint to the nearest
    /// matching `catch` handler (phase ④), or surfaces at the root if no
    /// handler matches.
    Throw(Value),
    /// Cancellation observed at an effect boundary (ADR-0011 decision 2,
    /// ADR-0044 decision 7): the running task is cancelled — the whole task
    /// terminates here with no solutions, no error, and no servicing. Unlike
    /// `Fail` there is no backtracking (every branch of a cancelled task dies
    /// with it); unlike `Throw` nothing unwinds to a handler (cancellation is
    /// silent, ADR-0011 decision 3). The drive loops turn it into
    /// [`Step::Cancelled`]; collectors see their producer die and complete
    /// with partial results (the collector itself is not cancelled).
    Cancelled,
}

/// Builtin-private state carried across a choicepoint's resumes.
#[derive(Debug, Clone)]
pub enum Cont {
    /// Range enumeration state (ADR-0017 §6): `next` is the next *unyielded*
    /// candidate (always a representable `i64`; advance with `checked_add`,
    /// `None` = no further candidate); `max: None` = infinite (unbound
    /// ceiling); `inclusive` selects `..=max` vs `..<max`.
    Range {
        next: i64,
        max: Option<i64>,
        inclusive: bool,
    },
    /// Test-only generator state: the next integer to yield. Kept as the
    /// snapshot-regression proof for the resume path alongside the real
    /// range generators.
    #[cfg(test)]
    TestGen(i64),
    /// Same, for the three-solution generator (`__test.gen3`) — two solutions
    /// are not enough to catch a resume-path snapshot bug, since solutions 1
    /// and 2 pass through even a choicepoint recorded post-binding.
    #[cfg(test)]
    TestGen3(i64),
    /// `db.datom/3` row-walking state (phase ⑤): the **snapshot-at-call** row
    /// materialization plus the index of the next unyielded row. The slot
    /// terms ride along so each resume re-binds against the restored subst
    /// without re-deriving anything from the dispatch args. Note: rows are a
    /// fixed snapshot by the pin — a transaction committed while this
    /// choicepoint is live never contributes rows to it (the discriminating
    /// behavior is pinned by test).
    DatomRows {
        rows: Vec<Datom>,
        next: usize,
        e: Term,
        a: Term,
        v: Term,
    },
    /// `db.query/2` join state (phase ⑤): the planned patterns (each with its
    /// entry-time row snapshot), the odometer position per pattern (each
    /// level's index is the next untried row there), the entry subst the join
    /// restarts from, the `out` term, and the named pattern variables in
    /// written-order first occurrence (placeholders excluded) — the `out`
    /// map's keys. The join is pure: pattern bindings live in a scratch subst
    /// and flow out only through `out`'s unification in the machine subst.
    /// (The slot terms ride in the Cont because the join replays prefix rows
    /// per resume; the list/map generators below don't need that — the
    /// machine re-dispatches with the same call args, so the probe terms are
    /// always at hand.)
    QueryJoin {
        patterns: Vec<PatternPlan>,
        indices: Vec<usize>,
        base: Subst,
        out: Term,
        vars: Vec<(String, VarId)>,
    },
    /// DB-resident clause alternatives (ADR-0048, stage 2): the entity's
    /// arity-matching `predicate()` clauses, snapshotted at dispatch — the
    /// DatomRows pin: a transaction committed while this choicepoint is
    /// live never contributes clauses to it — plus the index of the next
    /// untried clause. The call args ride in the `Resume::Builtin`
    /// choicepoint (the generator resume contract); each resume re-enters
    /// dispatch, which walks `clauses[next..]` in index order —
    /// clause-index order is the outermost ordering key (ADR-0048
    /// decision 1).
    DbClauses { clauses: Vec<Value>, next: usize },
    /// `list.member/2` enumeration state (stdlib.md "Lists"): the
    /// call-time item snapshot plus the index of the next unyielded item.
    /// Lists are immutable values, so the snapshot needs no pin — it can
    /// never go stale. The probe term is NOT carried: resume dispatch re-derives
    /// it from the call args against the restored subst (unbound again), the
    /// same re-materialization the range generators do.
    ListItems {
        items: im::Vector<Value>,
        next: usize,
    },
    /// `map.item/3` enumeration state: the call-time pair snapshot (key order
    /// = the map's sorted order; set members excluded — they have no value)
    /// plus the index of the next unyielded pair.
    MapItems {
        items: im::Vector<(Value, Value)>,
        next: usize,
    },
}

/// One planned `db.datom` pattern inside a `db.query` unit (phase ⑤): the
/// three slot terms plus the pattern's **entry-time row snapshot**. Rows are
/// materialized when the unit first executes (pin 2 — the unit is pure, no
/// write predicate can run inside it, so entry-time snapshots are the one-checkout
/// contract); slot dereference at row-evaluation time is dynamic against the
/// join scratch, so an outer pattern's bindings tighten an inner pattern's
/// filtering automatically.
#[derive(Debug, Clone)]
pub struct PatternPlan {
    pub rows: Vec<Datom>,
    pub slots: [Term; 3],
}

/// Signature of a dynamically-registered builtin (test-only in phase 1;
/// the static table dispatches by `match` and may call the free fns here
/// directly with any signature).
#[cfg_attr(not(test), allow(dead_code))]
pub type BuiltinFn = fn(&mut Machine, &[Term], Option<&Cont>) -> Flow;

/// Head names the machine seeds into the session reverse-ident table at
/// startup ("builtins register theirs at startup", ADR-0022(e)) — the printer
/// needs them to render operator, error, and range boxes; lowering consults
/// the list to reject builtin-headed clause definitions. This array is the
/// source of truth for what is a builtin predicate: mnt/stdlib/*.mnt marks every
/// name here with `db.schema(predicate.builtin())` (a documentation-only schema
/// marker), and an exact-set drift test in doc_tests.rs keeps the two in
/// sync in both directions.
pub const HEAD_NAMES: &[&str] = &[
    "=",
    "!=",
    "<",
    ">",
    "<=",
    ">=",
    "+",
    "-",
    "*",
    "/",
    "==",
    // ADR-0026 lands the division and numeric-equality members (the last
    // two of ADR-0012's fixed set to dispatch): `/` always float (IEEE,
    // zero divisor → ±inf/NaN per ADR-0026(1)), `==` strict IEEE equality
    // (zeros collapse, NaN unequal — the NaN test is `x = nan`). Both feed
    // the lowering collision check and seed the printer.
    "ok",
    "fail",
    "log",
    // T1.5 (ADR-0018/0019/0044 decision 3): the entropy/clock base
    // handlers. Dispatch sends through the channel (log's mechanic); the
    // heads are reserved so a user clause definition can never split-brain
    // the effect (a provide shadows the base handler instead). Both feed
    // the lowering collision check and seed the printer.
    "random",
    "random.in_range",
    "uuid.now",
    // ADR-0231: the inward boundary-sourced ambient read (`env.unix(out)`) —
    // a reserved head read directly, not a send-through builtin: no provide
    // extent, no cancellation interaction. Feeds the lowering collision check
    // and seeds the printer like its siblings.
    "env.unix",
    // The sound play effect (ADR-0174): a send-through builtin on the log
    // mechanic — the native root handler enqueues the play for the worker's
    // out-of-band audio seam, and a user provide shadows it. Reserved so no
    // user clause can split-brain the effect.
    "sound.play",
    // The sound value family (ADR-0173): the authoring gate, the silence
    // constructor, and the waveform read.
    "sound.of",
    "sound.silence",
    "sound.envelope",
    // The tracked play effects (ADR-0183): the scheduled sibling that answers
    // a machine-minted voice and the single-voice stop. Same tier as
    // `sound.play` — reserved, a provide shadows, nothing in the log.
    "sound.schedule",
    "sound.stop",
    // The song value's authoring gate (ADR-0184): the one song member that
    // needs the engine -- it verifies each cue's referenced sound through
    // the sound reader. The scheduler (song.plan) and the list helpers are
    // DB-resident clauses.
    "song.of",
    // The display-state sends (ADR-0054 decision 6): send-through builtins
    // on the log mechanic — the base handler records the target for the
    // display driver, which translates it into `SetFocus` on the morph's
    // frame section. Heads reserved so a user clause definition can never
    // split-brain the send (a provide shadows the base handler instead).
    // Both feed the lowering collision check and seed the printer.
    "ui.focus",
    "ui.unfocus",
    "range.to",
    "range.through",
    // Phase ③ (ADR-0022(g)): the v1 builtin surface completes here. All
    // six feed the lowering collision check (a user clause may not define
    // these heads) and seed the printer. The try-construct serialization
    // heads (`try_then_else`/`try_and` — the IfElse/Conj value shapes,
    // ADR-0030(6)) never dispatch and can no longer be *written* as source
    // syntax either (the call forms are retired; only the stored-clause
    // serialization uses the heads) — they stay reserved so a stored
    // construct box can never collide with a user clause. Phase ④ joins
    // `catch`/`throw`: `throw` dispatches (a runtime builtin — the payload
    // may be bound at run time); `catch` never does (lowering rewrites its
    // predicate-position calls first — the serialization precedent). Both
    // feed the collision check and seed the printer (`catch` heads the
    // clause-viewed-as-data box, `predicate_value`'s Catch arm).
    "list.collect",
    "list.count",
    "map.collect",
    "apply",
    "try_then_else",
    "try_and",
    "string.concat",
    "string.display",
    // The canonical source-form renderer (writeq-style — strings quoted,
    // ready for parse_top): the source-style sibling of string.display and
    // db.entity's cell renderer. Feeds the lowering collision check and
    // seeds the printer.
    "string.render",
    // The pretty sibling (ADR-0077): string.render.pretty(out, value, width,
    // style) — the layout walk over the canonical form, breaking at composite
    // delimiters against a pixel width measured in the caller-chosen text
    // style's face. Presentation only: the canonical record stays
    // string.render's flat line. Feeds the lowering collision check and seeds
    // the printer.
    "string.render.pretty",
    // The read half of the round-trip contract (ADR-0063): source text →
    // the stored form — ok(goal(clause, names)) / ok(definition(name,
    // clause)) / the structured parse-error values. Pure; joins the
    // lowering collision check and the printer seeding like its write-
    // style sibling.
    "string.parse",
    // The value-read half (ADR-0082 decision 1): source text → the value it
    // denotes — one ground expression in data position, nothing executes.
    // ok(value) / the structured parse-error values; pure. The editors'
    // validation, the round-trip contract's value direction closed
    // in-language.
    "string.parse.value",
    // The checked uuid↔text pair (ADR-0019): the canonical RFC 9562
    // hyphenated form both directions — format the write half (the id-row
    // displays render the identity through it), parse the checked read
    // (ok/fail, the string.utf8.decode reading). Pure; the pair feeds the
    // lowering collision check and seeds the printer like its siblings.
    "uuid.parse",
    "uuid.format",
    // The language surface of ADR-0023(b)'s derivation: uuid.derive(out,
    // name) binds out to the name's UUIDv5 derivation — the id every
    // unrecorded name resolves to (create-by-writing formalized; the
    // engine's define transaction records that same id). Pure; the
    // repl.session.define batch derives head and namespace-prefix entity
    // ids with it (ADR-0063 decision 5).
    "uuid.derive",
    // The canonical bytes↔text pair (stdlib.md "Strings", decided):
    // the trivial encode and the checked decode (the ok/fail value
    // reading — map.get's precedent). Both feed the lowering collision
    // check and seed the printer.
    "string.utf8.encode",
    "string.utf8.decode",
    // The grapheme view (stdlib.md "Strings", #49): graphemes are the
    // user-facing unit — string.length counts clusters, string.graphemes
    // enumerates them as a list. Segmentation pinned to UAX #29 as of
    // Unicode 17.0.0 (unicode-segmentation =1.13.3; the accepted Unicode
    // version is part of the language contract, asserted against
    // Cargo.lock by the pin test in this module). Both feed the lowering
    // collision check and seed the printer.
    "string.length",
    "string.graphemes",
    // The convenience family (stdlib.md "Strings"): split/join (the
    // round-trip pair — join inverts split, the empty separator splitting
    // between graphemes) and the trim/pad layout predicates (White_Space
    // pinned to Unicode 17.0.0, the same contract pin as segmentation;
    // pad widths measured in graphemes, whole clusters only). All feed
    // the lowering collision check and seed the printer.
    "string.trim",
    "string.trim_start",
    "string.trim_end",
    // The bytes operation family (stdlib.md "Bytes", ADR-0028): the
    // byte-indexed accessors and the hex/base64 interchange encoding
    // pairs. All feed the lowering collision check and seed the printer.
    "bytes.length",
    "bytes.concat",
    "bytes.at",
    "bytes.slice",
    "bytes.hex.encode",
    "bytes.hex.decode",
    "bytes.base64.encode",
    "bytes.base64.decode",
    // The bitmap family (stdlib.md "Bitmaps", ADR-0075): the authoring gate
    // and the per-pixel pair over bitmap entities — the pattern shape
    // (attrs-only, referenced by id), so the family reads attr values
    // through the task's read checkout. The attr entities and the encoding
    // cases are glossary entries resolved through the db.ident records (the
    // runtime Ids::resolve pattern). All feed the lowering collision check
    // and seed the printer.
    "bitmap.of",
    "bitmap.get",
    "bitmap.set",
    "bitmap.put",
    // The drawing family (stdlib.md "Bitmaps", ADR-0128): the uniform-fill
    // constructor, the CopyBits-style region blit and its mono1-only bit-op
    // siblings — value-level over the (size, encoding, data) triple, the
    // packing arithmetic out-of-language like the per-pixel pair. All feed
    // the lowering collision check and seed the printer.
    "bitmap.fill",
    "bitmap.blit",
    "bitmap.blit.or",
    "bitmap.blit.xor",
    "bitmap.blit.bic",
    // The pattern family (ADR-0075's one-convention packing, ADR-0216): the
    // per-bit pair over the 1bpp square mask entity and the blank/filled
    // constructor. The same discipline as the bitmap family — reads through
    // the task's read checkout, bounds violations fail, content violations
    // throw.
    "pattern.get",
    "pattern.set",
    "pattern.fill",
    // The parsing family (stdlib.md "Parsing", #43): the span computation
    // and the parser-value combinators. The combinators are native by
    // necessity, not just by the ADR-0025 audit: a glossary-clause
    // implementation would need an inline clause closing over the
    // combinator's arguments, and inline-clause bodies are wholly
    // clause-local (open question 57 — the list/map vocabulary's reason,
    // shared). Each constructs a parser box wrapping an engine-materialized
    // clause; `parse.run` invokes the wrapped clause through `call_clause`.
    // All feed the lowering collision check and seed the printer.
    "parse.run",
    "parser.succeed",
    "parser.fail",
    "parser.literal",
    "parser.map",
    "parser.seq",
    "parser.alt",
    "parser.many",
    "catch",
    "throw",
    // T1.2 (ADR-0034/0044) joins the dynamic-scope pair's send side:
    // `use` dispatches (a runtime builtin — the sent predicate may be bound
    // at run time); `provide` never does (lowering rewrites its
    // predicate-position calls first — the catch precedent, and its stored-
    // clause serialization shape below). Both feed the lowering collision
    // check and seed the printer.
    "provide",
    "use",
    // T1.3 (ADR-0011 decision 7, ADR-0044 decision 5): the bounded
    // collection and its completion escape. `collect.stop` is the reserved
    // tag — engine-spelled (the escape box's head), user-callable only to
    // complete a collection from inside its producer.
    "collect_while",
    "collect.stop",
    // Phase ⑤ (ADR-0022(g) as amended): the database surface. `db.datom`
    // dispatches as a row-walking generator (the Cont::DatomRows state);
    // `db.query` as the planned unit (Cont::QueryJoin); `db.transact`/
    // `db.retract` are the command vocabulary's generic write (T4.2,
    // ADR-0049) — send-through builtins since the migration, the base
    // handler the default approver. All five feed the lowering collision
    // check and seed the printer. `db.command.commit` is ADR-0059's typed
    // command commit — the ADR-0049 decision 3 typed-command case landed:
    // the base handler decodes the command box and its op-tagged batch and
    // commits one transaction stamped with the command box verbatim.
    "db.datom",
    "db.query",
    "db.transact",
    "db.retract",
    "db.command.commit",
    // ADR-0206 engine read surfaces: the stamped-commit timestamp, the
    // contractual log order, the tx-scoped effect-datom read, and the as-of
    // datom read at a transaction boundary.
    "db.tx.at",
    "db.tx.log",
    "db.tx.datoms",
    "db.tx.datom",
    // The list and map operation vocabulary (stdlib.md "Lists"/"Maps"):
    // deterministic accessors plus the two generators `list.member`/`map.item`
    // (Cont::ListItems/MapItems — the range/db.datom resume contract). All
    // feed the lowering collision check and seed the printer.
    "list.cons",
    "list.at",
    "list.member",
    "list.sort",
    "map.put",
    "map.remove",
    "map.item",
    "map.keys",
    // The ordering vocabulary (stdlib.md "Ordering", ADR-0037): predicates
    // over the STANDARD value ordering (the type-tag-first total order that
    // sorts map keys and indexes — not the numeric infix comparisons,
    // ADR-0024). The family has no strict input slots — every value admits
    // the ordering, so there is no type to mismatch; only unresolved inputs
    // fail. `ord.cmp` is the family's one engine head — the primitive the
    // rest of the family is written over: the wrappers and selectors are
    // DB-resident glossary clauses (mnt/stdlib/*.mnt, the
    // boolean/option/result path, ADR-0038), and the case heads stay in
    // VALUE_HEAD_NAMES so the ordering values remain core-seeded.
    "ord.cmp",
    // The font vocabulary (glossary font.*, ADR-0078 decision 3): the
    // compound lookup (font.glyph — the character entity drawing a
    // codepoint in an instance), the table-order enumeration (font.characters
    // — the codepoint-ascending list the character table lays rows in;
    // db.datom streams entity order, which is not codepoint order), and the
    // measurement vocabulary (font.measure — the width of text in a style's
    // face, the specimen view's layout primitive). All three ride the
    // engine-side face table — the same derived state the paint path reads —
    // so lookup, enumeration, and measurement agree with paint by
    // construction. Feed the lowering collision check and seed the printer.
    "font.glyph",
    "font.characters",
    "font.measure",
    // The runtime type-check predicates (stdlib.md "Primitives"): the
    // predicate-form mirror of the declarative primitive type expressions
    // (database.md § Types). `float` joined with ADR-0026's literal
    // landing, `bytes` with ADR-0027's. All feed the lowering collision
    // check and seed the printer.
    "int",
    "float",
    "string",
    "bytes",
    "map",
    "box",
    // The float→int conversion (stdlib.md "Bitmaps", ADR-0075's coordinate
    // math — the pixel editor divides a pointer position by the zoom and
    // floors it): the greatest int ≤ f. Feeds the lowering collision check
    // and seeds the printer.
    "float.floor",
    // The standard doc view (browser.md "Views"; wave 4 item 7.8): db.doc
    // structured text (ADR-0035) laid out as an element tree — the view-side
    // currency the reference compositor paints. One engine head: run-aware
    // wrapping (words span run boundaries) is hot layout, and the role
    // styles it references are glossary data (ui.doc.style.*), so the head
    // is reserved exactly like ord.cmp's.
    "ui.doc.view",
    // The doc layout's link-region reader (ADR-0201): the same wrap/layout
    // walk as ui.doc.view, returning its per-link fragment geometry and
    // targets as ui.doc.link records. Reserved for the same reason — it is
    // the same hot run-aware layout, just observed rather than painted.
    "ui.doc.links",
    // The multiline field's wrap/line observation seam (ADR-0247): the
    // shared greedy-space walk returning visual lines with source grapheme
    // ranges, beside ui.doc.view/ui.doc.links. Reserved for the same reason
    // — hot layout over the published metrics, and the record head is
    // glossary data.
    "ui.field.wrap",
    // The test runner's in-language surface (ADR-0071): `test.run` runs one
    // test under ADR-0064's per-run machine rollback — snapshot, enumerate
    // the wrapped predicate, restore — and binds the ok()/fail(detail)
    // result. Pure by machinery: the rollback leaves no residue, so view
    // render clauses may run tests (the standard test.view is the UI). The
    // cfg(test) harness in src/glossary.rs shares the verdict logic. Feeds
    // the lowering collision check and seeds the printer.
    "test.run",
    // The derived-vocabulary enablers (ADR-0197): the ground/type-name
    // inspection pair, predicate arity introspection, byte-exact string
    // find/slice, and bytes construction with scalar-int bitwise ops. Each
    // is an ordinary native predicate; the migrated stdlib roster is written
    // over them as DB-resident glossary clauses (ADR-0198).
    "ground",
    "value.type_name",
    "predicate.arity",
    "string.find",
    "string.slice",
    "bytes.of",
    "int.and",
    "int.or",
    "int.xor",
    "int.not",
    "int.shl",
    "int.shr",
    "int.div",
    "int.mod",
];

/// The splat-slot deny-list (ADR-0243): builtin heads whose binding slot is
/// not the head slot, so a splat would desugar with the fresh output variable
/// in the wrong position. The builtin set is output-first by ADR-0006
/// convention except these documented exceptions; the list lives beside the
/// builtin head tables so a new multi-mode or pattern-ordered builtin edits
/// both together.
pub const SPLAT_DENY_HEADS: &[&str] = &[
    // Pattern-ordered `(entity, attr, value)` — the binding slot is
    // value-last, so `@db.datom(m, a)` puts `out` in the entity slot.
    "db.datom",
    // Multi-mode structural view: `box(v, id, items)` reads when `v` is
    // resolved and constructs only when it is fresh — a splat cannot choose
    // the output-first construction reading safely.
    "box",
];

/// Whether `head` is on the splat-slot deny-list (ADR-0243).
pub fn is_splat_denied_head(head: &str) -> bool {
    SPLAT_DENY_HEADS.contains(&head)
}

/// Extra head names constructed by the engine as values (not callables):
/// the clause box clause literals materialize to, and the standard error
/// cases (ADR-0016) — seeded so error *values* render by name (the printer's
/// message table dispatches on these head ids; the REPL boundary constructs
/// `db.error.unhandled` over any uncaught throw).
pub const VALUE_HEAD_NAMES: &[&str] = &[
    "clause",
    "db.error.type_mismatch",
    "db.error.does_not_exist",
    "db.error.not_found",
    "db.error.unhandled",
    "db.error.wrapped",
    "db.error.parse",
    // The parse-error cases (ADR-0063): `string.parse` constructs the
    // structured fail values — never callable, reserved so constructed
    // values render by name and resolve to the derivation the builtin
    // bakes in.
    "db.error.parse.incomplete",
    "db.error.parse.invalid",
    // string.parse's result-form heads (ADR-0063 decision 1): the ok(...)
    // wrappers' payloads — value shapes the view code decomposes by
    // unification, never callable.
    "string.parse.goal",
    "string.parse.definition",
    // Phase ⑤: the constraint-rejection case (an error *value*, never
    // callable — thrown by the write stand-ins over `TxError::ConstraintViolation`).
    "db.error.constraint",
    // The test surface's diagnostic value, constructed by the test builtins
    // (never callable): `report(message, span())` — glossary `report`,
    // `db.shape([string(), span()])`. `span` rides along because the test
    // builtins construct one (the zero span) as the report's second slot;
    // both seeded so a thrown report renders by name at the REPL boundary too.
    "report",
    "span",
    // The parsing family's value head (stdlib.md "Parsing"): `parser` — a
    // parser value is a box headed by it, wrapping one clause value
    // (db.shape([clause()])). Never callable; seeded so constructed parser
    // values render by name (and so written `parser(...)` box literals
    // resolve to the same pinned derivation id as engine-constructed ones).
    "parser",
    // The ordering enum's cases (ADR-0037): `ord.lt()`/`ord.eq()`/`ord.gt()`
    // are the 0-item box values `ord.cmp` constructs — seeded so constructed
    // ordering values render by name (and so written box literals resolve to
    // the same pinned derivation ids). These entries are for the VALUE life:
    // rendering and box-literal legality. The predicate lives of ord.lt/
    // ord.gt (the ok/fail arity-split precedent) are DB-resident glossary
    // clauses over ord.cmp (ADR-0038): the heads are reserved through THIS
    // list, so the loader's reserved-head pass pins those entries to the
    // same derivations and the stored clauses land on the core-seeded case
    // entities, dispatching through db_clauses.
    "ord.lt",
    "ord.eq",
    "ord.gt",
    // The storage-failure case (ADR-0050): the write path can now fail for
    // an environmental reason — the durable log refused the frame. An
    // error *value* (never callable), thrown by the write path over
    // `TxError::Storage`.
    "db.error.storage",
];

/// The reserved vocabulary of ADR-0023(c): a name whose id is pinned to the
/// UUIDv5 derivation — the core idents plus the builtin heads and value
/// heads. The engine compares those v5 constants (dispatch, error-value
/// construction, predicate_value's baked predicate boxes), so neither a shadow
/// `db.ident` record nor a loader mint may re-point the name: resolution
/// stays at the derivation and only rendering may learn other ids. The
/// ident table (printer.rs) enforces this at its sync points; the glossary
/// loader consults this predicate so loader-compiled values (test bodies,
/// clause-literal call heads) carry the same ids the engine constructs.
pub fn is_reserved(name: &str) -> bool {
    crate::idents::ALL.iter().any(|(n, _)| *n == name)
        || HEAD_NAMES.contains(&name)
        || VALUE_HEAD_NAMES.contains(&name)
}

/// Whether `name` is a recorded namespace prefix by derivation alone: a core
/// ident, a reserved name, or a proper dotted prefix of any pinned
/// core/reserved derivation (ADR-0306). These names resolve without a
/// source-minted entity, so the namespace rules treat them as namespace
/// evidence alongside explicit `db.schema(db.namespace())` nodes.
pub fn is_reserved_prefix(name: &str) -> bool {
    let is_prefix_of = |full: &str| {
        full.strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('.'))
    };
    crate::idents::ALL
        .iter()
        .any(|(n, _)| *n == name || is_prefix_of(n))
        || HEAD_NAMES
            .iter()
            .chain(VALUE_HEAD_NAMES.iter())
            .any(|n| *n == name || is_prefix_of(n))
}

/// The dispatch-miss throw: the standard `db.error.does_not_exist(name,
/// arity)` box (ADR-0022(d) as amended 2026-11-05 — unknown head and arity
/// miss are the same error, for builtins and session-store clauses alike: an
/// arity miss on a defined name has no clause at that arity and throws
/// identically; phase ④ joins the ADR-0016 enum case — "more join when
/// concrete need appears", and the need was this throw). The `/` head
/// renders with a doubled slash — `//3 does not exist` — the head is `/`
/// and the arity separator adds the second slash (division dispatches since
/// ADR-0026, so the rendering now shows for genuinely missing heads; the
/// doubled-slash shape is pinned by the printer's message-table test).
pub fn does_not_exist(head: &str, arity: usize) -> Value {
    Value::box_(
        crate::idents::id("db.error.does_not_exist"),
        vec![Value::string(head.to_string()), Value::int(arity as i64)],
    )
}

/// ADR-0016 shape: `db.error.type_mismatch(expected, received)` — expected
/// and received type names as strings.
pub fn type_mismatch(expected: &str, received: &str) -> Value {
    Value::box_(
        crate::idents::id("db.error.type_mismatch"),
        vec![
            Value::string(expected.to_string()),
            Value::string(received.to_string()),
        ],
    )
}

/// ADR-0016 shape (phase ⑤): `db.error.constraint(entity, attr, constraint)`
/// — three `value()` slots (uuid values all) mirroring
/// `TxError::ConstraintViolation`'s fields. Thrown by the write stand-ins
/// (`db.transact`/`db.retract`) when a constraint carried on the attribute
/// rejects the transaction; the message table renders the constraint and
/// attr slots as values (`constraint violation: db.constraint.unique() on
/// color.background()`).
pub fn constraint_violation(
    entity: uuid::Uuid,
    attribute: uuid::Uuid,
    constraint: uuid::Uuid,
) -> Value {
    Value::box_(
        crate::idents::id("db.error.constraint"),
        vec![
            Value::box_(entity, Vec::new()),
            Value::box_(attribute, Vec::new()),
            Value::box_(constraint, Vec::new()),
        ],
    )
}

/// ADR-0016 shape: `db.error.storage(detail)` — one string slot naming what
/// the durable log refused. Thrown by the write path over
/// `TxError::Storage` (ADR-0050): the commit's frame write or fsync failed,
/// so the transaction is not committed — integrity and approval are
/// unaffected; the environment itself refused the write.
pub fn storage_error(detail: String) -> Value {
    Value::box_(
        crate::idents::id("db.error.storage"),
        vec![Value::string(detail)],
    )
}

/// `=/2` — unify the arguments; proceed on success, fail on failure. Never
/// throws (unification failure is control flow, ADR-0011).
pub fn unify2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (Some(a), Some(b)) = (
        materialize(&m.subst, &args[0]),
        materialize(&m.subst, &args[1]),
    ) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    if unify_values(&mut m.subst, &a, &b) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `!=/2` — succeed iff the arguments fail to unify (Prolog `\=`, the
/// ADR-0022(c) placeholder stance). The attempt runs against a throwaway
/// snapshot, so a successful probe binds nothing: `!=(X, 1)` with unbound `X`
/// fails.
pub fn not_unify2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let snapshot = m.subst.clone();
    let a = match materialize(&snapshot, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let b = match materialize(&snapshot, &args[1]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let unified = unify_values(&mut m.subst, &a, &b);
    m.subst = snapshot;
    if unified { Flow::Fail } else { Flow::Proceed }
}

fn compare(m: &mut Machine, args: &[Term], holds: impl FnOnce(std::cmp::Ordering) -> bool) -> Flow {
    let a = match materialize(&m.subst, &args[0]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    // Numeric comparison (ADR-0024): ints compare exactly; any float in the
    // mix compares as f64 (IEEE partial ordering — a NaN operand fails the
    // predicate). A non-numeric operand throws the ADR-0016 type-mismatch box
    // naming the offending type. Deliberately not ValueData::cmp's standard
    // ordering (type-tag-first) — question 56 tracks the standard-order predicate
    // family (ord.*). Equality lives in its own predicate: `=` is exact
    // (total_cmp, NaN unifiable — ADR-0026(6)), `==` strict IEEE (ADR-0026(7)).
    let ord = match (&*a.0, &*b.0) {
        (ValueData::Int(x), ValueData::Int(y)) => Some(x.cmp(y)),
        (ValueData::Int(x), ValueData::Float(y)) => (*x as f64).partial_cmp(y),
        (ValueData::Float(x), ValueData::Int(y)) => x.partial_cmp(&(*y as f64)),
        (ValueData::Float(x), ValueData::Float(y)) => x.partial_cmp(y),
        // Left-to-right discipline (int_op's): name the first non-numeric
        // operand's received type.
        (ValueData::Int(_) | ValueData::Float(_), _) => {
            return Flow::Throw(type_mismatch("number", b.type_name()));
        }
        _ => return Flow::Throw(type_mismatch("number", a.type_name())),
    };
    match ord {
        Some(o) if holds(o) => Flow::Proceed,
        // A NaN operand gives no ordering (partial_cmp None) — the predicate fails
        None => Flow::Fail,
        Some(_) => Flow::Fail,
    }
}

pub fn lt(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    compare(m, args, |o| o == std::cmp::Ordering::Less)
}

pub fn gt(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    compare(m, args, |o| o == std::cmp::Ordering::Greater)
}

pub fn le(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    compare(m, args, |o| o != std::cmp::Ordering::Greater)
}

pub fn ge(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    compare(m, args, |o| o != std::cmp::Ordering::Less)
}

/// The additive/multiplicative computation boxes: `op(out, a, b)` (output
/// first, ADR-0006). Numeric discipline (ADR-0026(4)): int op int stays
/// int — checked, and integer overflow throws a plain string (integers
/// have no inf literal, so the value space must stay closed there; no
/// arithmetic case in the ADR-0016 enum — need-driven extension); any
/// float operand promotes the computation to f64 and the result to a
/// float value — IEEE semantics, overflow yields ±inf, NaN propagates
/// (canonicalized at construction). The output argument is unified with
/// the result — binding it when unbound, checking it when bound.
fn arith(
    m: &mut Machine,
    args: &[Term],
    name: &str,
    int_op: fn(i64, i64) -> Option<i64>,
    float_op: fn(f64, f64) -> f64,
) -> Flow {
    // deref after materialize (range_predicate's discipline): a clause call
    // aliases its renamed params to the caller's args, so an operand can be
    // a var CHAIN (param var → caller var) — materialize stops at the first
    // binding, which may still be an unbound var leaf. Phase ③'s
    // reverse-mode head hoists run arithmetic on exactly such chains.
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    // Left-to-right discipline (compare's): name the FIRST non-numeric
    // operand's received type.
    let out_val = match (&*a.0, &*b.0) {
        (ValueData::Int(x), ValueData::Int(y)) => {
            let Some(result) = int_op(*x, *y) else {
                // A proper error case awaits an ADR-0016 extension; a plain
                // string for now, per the phase-1 plan.
                return Flow::Throw(Value::string(format!("integer overflow in {name}")));
            };
            Value::int(result)
        }
        (ValueData::Int(_) | ValueData::Float(_), ValueData::Int(_) | ValueData::Float(_)) => {
            let x = numeric_f64(&a);
            let y = numeric_f64(&b);
            Value::float(float_op(x, y))
        }
        (ValueData::Int(_) | ValueData::Float(_), _) => {
            return Flow::Throw(type_mismatch("number", b.type_name()));
        }
        _ => return Flow::Throw(type_mismatch("number", a.type_name())),
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if unify_values(&mut m.subst, &out, &out_val) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// A resolved numeric value as f64 (the promotion step; callers have
/// already checked the variant).
fn numeric_f64(v: &Value) -> f64 {
    match &*v.0 {
        ValueData::Int(i) => *i as f64,
        ValueData::Float(f) => *f,
        _ => unreachable!("numeric_f64 over a non-numeric operand"),
    }
}

pub fn add(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    arith(m, args, "+", i64::checked_add, |a, b| a + b)
}

pub fn sub(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    arith(m, args, "-", i64::checked_sub, |a, b| a - b)
}

pub fn mul(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    arith(m, args, "*", i64::checked_mul, |a, b| a * b)
}

/// `/` — division, `/(quotient, a, b)` output-first (ADR-0006). ALWAYS
/// yields float (ADR-0026(3), the ADR-0022(c) pin): both operands promote
/// to f64, IEEE division, float result — `1 / 2` is `0.5`, `6 / 2` is
/// `3.0`. IEEE semantics: zero divisor yields ±inf (`0.0` divisor → NaN,
/// canonicalized at construction), overflow yields ±inf — no error case
/// (ADR-0026(1)). Exact integer division, if wanted later, is future
/// stdlib vocabulary, not an operator. Operands strict-numeric:
/// type_mismatch names the first non-numeric operand's type.
pub fn div3(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let (x, y) = match (&*a.0, &*b.0) {
        (ValueData::Int(_) | ValueData::Float(_), ValueData::Int(_) | ValueData::Float(_)) => {
            (numeric_f64(&a), numeric_f64(&b))
        }
        (ValueData::Int(_) | ValueData::Float(_), _) => {
            return Flow::Throw(type_mismatch("number", b.type_name()));
        }
        _ => return Flow::Throw(type_mismatch("number", a.type_name())),
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if unify_values(&mut m.subst, &out, &Value::float(x / y)) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `==` — numeric equality, the comparison tier's equality member
/// (ADR-0026(7)): strict IEEE value equality after int→f64 promotion —
/// `1 == 1.0` succeeds, `-0.0 == 0.0` succeeds (zeros collapse),
/// `nan == nan` FAILS (IEEE: NaN is unequal to everything, itself included
/// — the same partiality the ordered comparisons have; `x = nan` is the
/// NaN test, ADR-0026(6)). An unresolved operand fails the predicate
/// (materialize discipline, order-sensitive like the type checks); a
/// non-numeric operand throws type_mismatch, first offender named. Int×int
/// compares exactly (no promotion precision loss — compare's discipline).
pub fn num_eq(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let a = match materialize(&m.subst, &args[0]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let eq = match (&*a.0, &*b.0) {
        (ValueData::Int(x), ValueData::Int(y)) => x == y,
        (ValueData::Int(_) | ValueData::Float(_), ValueData::Int(_) | ValueData::Float(_)) => {
            numeric_f64(&a) == numeric_f64(&b)
        }
        (ValueData::Int(_) | ValueData::Float(_), _) => {
            return Flow::Throw(type_mismatch("number", b.type_name()));
        }
        _ => return Flow::Throw(type_mismatch("number", a.type_name())),
    };
    if eq { Flow::Proceed } else { Flow::Fail }
}

/// `-/2` — numeric negation, `-(out, x)` output-first (ADR-0026(9), one
/// `-` entity overloaded by arity: `-/3` subtraction, `-/2` negation).
/// Int stays int — checked (`-i64.MIN` throws the overflow string);
/// float negation is exact (canonical NaN negates to itself, `-0.0` from
/// `0.0`). Prefix `-x` in expression position splat-hoists this (the
/// lowered sugar); the bare one-argument call `-(x)` still has no arm —
/// negation needs an output slot — and dispatch-misses. Non-numeric
/// operand throws type_mismatch.
pub fn neg2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let x = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let out_val = match &*x.0 {
        ValueData::Int(i) => {
            let Some(negated) = i64::checked_sub(0, *i) else {
                return Flow::Throw(Value::string("integer overflow in -".to_string()));
            };
            Value::int(negated)
        }
        ValueData::Float(f) => Value::float(-*f),
        _ => return Flow::Throw(type_mismatch("number", x.type_name())),
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if unify_values(&mut m.subst, &out, &out_val) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `ok/0` — always succeeds with exactly one solution (language.md "Values
/// as control").
pub fn ok0(_m: &mut Machine, _args: &[Term], _cont: Option<&Cont>) -> Flow {
    Flow::Proceed
}

/// `fail/0` — always fails (zero solutions).
pub fn fail0(_m: &mut Machine, _args: &[Term], _cont: Option<&Cont>) -> Flow {
    Flow::Fail
}

/// `log/1` — the base log effect (ADR-0044 decision 3): the call sends
/// `log(value)` through the receiver chain. The native root handler renders
/// display-style to the output sink (the ADR-0022(g) stand-in's behavior,
/// now delivered through the machinery), and a user
/// `provide(log(x):: ... end, [...])` shadows it innermost-first — ADR-0018's
/// deterministic-testing mechanism needs nothing new. Materialization
/// failure (non-ground map key) is predicate failure (unchanged).
pub fn log1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    m.send(crate::value::Value::box_(crate::idents::id("log"), vec![v]))
}

/// `throw/1` — `throw(value)` (ADR-0011 decision 6: the payload is an
/// arbitrary value; phase ④). A runtime builtin, not a lowering rewrite —
/// the payload may be computed or variable-bound at run time. Deref +
/// materialize the argument against `subst`:
///
/// - `Some(v)` → `Flow::Throw(v)` — done. The value may be anything: a box
///   (the `bar("error")` idiom — predicate-shaped *data*, never dispatched), a
///   string, an int, a standard error box, or a value carrying trail vars
///   (pinned: legal; trail-var identity is preserved across the throw — an
///   unbound argument materializes to a trail var, and a catch-all pattern
///   var later unifies with it by aliasing, so binding one binds the other).
/// - `None` (a map-shaped payload with a non-ground key — the only
///   materialization failure) → `Flow::Fail`. ADR-0004's dynamic rule: the
///   value cannot be produced, and a failing throw is the minimal
///   ADR-consistent reading (the same stance `unify2` takes). Pinned
///   acceptable oddity — flagged in the phase-④ hand-off.
pub fn throw1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    match materialize(&m.subst, &args[0]) {
        Some(v) => Flow::Throw(v),
        None => Flow::Fail, // non-ground map key: predicate failure (ADR-0004)
    }
}

/// `use/1` — send a predicate to the dynamically-scoped receivers
/// (language.md § Dynamic Scope, ADR-0034/0044). A runtime builtin like
/// `throw` — the sent predicate may be computed or variable-bound at run
/// time. A committed handler's solutions are the use's solutions (the
/// splice is literal, ADR-0044 decision 1); an unmatched send bubbles as
/// the reserved marker (decision 4) — the machine's unwind path services it
/// with no catch, and the root boundary renders `db.error.unhandled(sent)`.
/// Materialization failure (non-ground map key) is predicate failure — the
/// throw1 precedent.
pub fn use1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    match materialize(&m.subst, &args[0]) {
        Some(sent) => m.send(sent),
        None => Flow::Fail, // non-ground map key: predicate failure (ADR-0004)
    }
}

/// `random/1` — the base random effect (ADR-0018, ADR-0044 decision 3): the
/// call sends `random(out)` through the receiver chain, exactly `log`'s
/// mechanic — programs cannot tell the spellings apart (`use(random(x))` is
/// the docs' canonical form), and a user-provided `random/1` intercepts
/// both. The native root handler draws from the machine's entropy-backed
/// source. Materialization failure (non-ground map key) is predicate
/// failure (the log1 precedent).
pub fn random1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    m.send(crate::value::Value::box_(
        crate::idents::id("random"),
        vec![v],
    ))
}

/// `random.in_range/2` — the bounded random effect (ADR-0018 decisions
/// 2–3): sends `random.in_range(out, r)` through the channel; the native
/// root handler reads the range value (ADR-0017 §4/§5 discipline), fails
/// on empty (ADR-0044 decision 3), throws on infinite (no uniform draw),
/// and draws uniformly over members. A user-provided handler intercepts —
/// the deterministic-testing mechanism (ADR-0018 decision 4).
pub fn random_in_range2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let r = match materialize(&m.subst, &args[1]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    m.send(crate::value::Value::box_(
        crate::idents::id("random.in_range"),
        vec![out, r],
    ))
}

/// `uuid.now/1` — the clock effect (ADR-0019 decision 3): sends
/// `uuid.now(out)` through the channel; the native root handler stamps a
/// fresh UUIDv7 (the transaction-id primitive) as a 0-item box — there is
/// no uuid primitive type, the box tag is the uuid. Nullary effect: the
/// argument is the binding destination, not an input.
pub fn uuid_now1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    m.send(crate::value::Value::box_(
        crate::idents::id("uuid.now"),
        vec![v],
    ))
}

/// `env.unix/1` — the inward boundary-sourced ambient read (ADR-0231):
/// `env.unix(out)` unifies out against the pass's seeded Unix second (raw
/// integer seconds since the epoch, UTC). Unlike its outward siblings
/// (`ui.focus`, `uuid.now`) this is NOT a `use` send: no provide extent is
/// consulted and cancellation is not observed — the builtin reads the
/// invocation context's ambient seed directly. Always binds and never fails
/// while the env is readable (a bound out that disagrees is ordinary
/// unification failure); inside a handler delivery the ambient env is
/// unavailable in v1, so the read fails.
pub fn env_unix1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(seed) = m.ambient_unix() else {
        return Flow::Fail;
    };
    unify_out(m, &args[0], Value::int(seed))
}

/// `ui.focus(morph)` / `ui.unfocus()` — the display-state sends (ADR-0054
/// decision 6): send-through builtins on the log mechanic. The bare call
/// sends through the channel; the root-provided base handler records the
/// target for the display driver (which translates morph refs into `SetFocus`
/// on the frame sections it assembled), and a user provide on the head
/// intercepts innermost-first. No transaction, no approval flow — display
/// state is not database state (the `SetTheme` mechanic).
pub fn ui_focus1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(target) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    m.send(crate::value::Value::box_(
        crate::idents::id("ui.focus"),
        vec![target],
    ))
}

pub fn ui_unfocus0(m: &mut Machine, _args: &[Term], _cont: Option<&Cont>) -> Flow {
    m.send(crate::value::Value::box_(
        crate::idents::id("ui.unfocus"),
        Vec::new(),
    ))
}

/// A `for_each_solution` error is either a body throw (propagate as-is) or
/// the cancellation sentinel (the task died at an effect boundary — the
/// builtin terminates the calling task silently, T1.3).
fn propagate_or_cancel(v: Value) -> Flow {
    if crate::interp::machine::is_cancelled(&v) {
        Flow::Cancelled
    } else {
        Flow::Throw(v)
    }
}

/// `collect.stop/1` — the bounded collection's completion escape (ADR-0011
/// decision 7, ADR-0044 decision 5): an abortive escape carrying the final
/// state, thrown from inside a `collect_while` producer and caught by the
/// collection machinery. Stop is control flow, not failure — `fail()` at
/// the stop position means "skip this solution and keep going" — so the
/// escape rides the throw channel as a reserved-tag box (`collect.stop`
/// headed, one slot). The payload is deep-resolved AT THROW TIME: the
/// unwind restores earlier substs on its way out, and the final state must
/// be the producer's bindings as of the stop. A deliberate `catch` against
/// the reserved tag remains possible (ADR-0011 decision 7's error-boundary
/// reading); any other interception is impossible — ordinary heads cannot
/// construct the reserved tag. Outside a collection the escape surfaces at
/// the root boundary like any uncaught throw (`db.error.unhandled`).
pub fn collect_stop(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(v) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    let final_state = resolve_value(&m.subst, &v);
    Flow::Throw(Value::box_(
        crate::idents::id("collect.stop"),
        vec![final_state],
    ))
}

/// `collect_while/4` — `collect_while(result, final_state, init_state,
/// predicate)` (ADR-0011 decision 7, ADR-0044 decision 5): bounded
/// collection in PRODUCTION ORDER, threading state between solutions, and
/// stopping when the producer has enough — the collection machinery's
/// answer to `list.collect`'s input-order totality.
///
/// The producer clause takes exactly three parameters `[state0, item,
/// state]` (ADR-0044 decision 5's pinned shape): `state0` receives the
/// accumulated state at each call, `item`'s final materialization is what
/// gets appended, and `state`'s final materialization carries as the next
/// call's state. Other parameter counts fail (the list.collect arity
/// precedent). The drive:
///
/// - Each call is a fresh rename of the producer body, driven to
///   quiescence; every falling-through solution is appended (deep-resolved
///   at solution time) and the carried state is updated from that
///   solution's `state` slot. `fail()` inside the producer skips a
///   solution and keeps going (stop is control flow, not failure).
/// - A call that yields ZERO solutions completes the collection normally:
///   `final_state` is the carried state (the `init_state` if nothing was
///   ever produced).
/// - `collect.stop(final)` anywhere in the producer completes the
///   collection early: `final_state` is the stop payload, the collection
///   so far is the result, and remaining production is dropped (join —
///   under the pull model the parked producer is simply never driven
///   again; ADR-0011 decision 4's "the task is dropped").
/// - Cancellation (or a past deadline — the same observation) at any
///   effect boundary or solution yield terminates the PRODUCER silently;
///   the collector completes with partial results and its own cancel state
///   is untouched (ADR-0011 decision 3; the flag rides the checkpoint).
/// - Any other throw abandons the collection and propagates.
///
/// The collection is one solution and re-collects under backtracking
/// (ADR-0044 decision 6, the comprehension precedent): the builtin is
/// deterministic, and a choicepoint recorded before the call replays it
/// whole — effects performed inside the producer are not undone, so an
/// effectful producer re-effects per replay.
pub fn collect_while(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let cc = match ClauseCall::prepare(m, &args[3]) {
        Ok(ok) => ok,
        Err(v) => return Flow::Throw(v),
    };
    if cc.params.len() != 3 {
        return Flow::Fail; // the [state0, item, state] producer shape
    }
    let init = match materialize(&m.subst, &args[2]) {
        Some(v) => resolve_value(&m.subst, &v),
        None => return Flow::Fail, // non-ground map key: predicate failure
    };

    // Checkpoint the caller (the for_each_solution discipline — the
    // collector parks while the producer drives). The cancel flag rides the
    // checkpoint: a cancelled producer never cancels its collector.
    let saved_predicates = std::mem::replace(&mut m.predicates, VecDeque::new());
    let saved_choicepoints = std::mem::take(&mut m.choicepoints);
    let saved_subst = m.subst.clone();
    let saved_resuming = m.resuming;
    let saved_servicing = std::mem::take(&mut m.servicing);
    let saved_receivers = m.receivers.clone();
    let saved_cancel = m.cancel;
    m.resuming = false;

    enum Outcome {
        /// Exhaustion or stop: the collection completed (stop carries an
        /// explicit final state in `final_state`).
        Completed,
        /// The producer was cancelled (flag or past deadline): partial
        /// results, silent — the collector itself is not cancelled.
        Cancelled,
        /// Any other throw abandons the collection and propagates.
        Thrown(Value),
    }

    let mut items = im::Vector::new();
    let mut carried = init;
    let mut final_state: Option<Value> = None;
    let mut outcome = Outcome::Completed;

    'drive: loop {
        // The yield point before each producer call: deadline observation —
        // an already-past deadline performs nothing (the per-solution check
        // below covers the rest).
        if m.observe_deadline() {
            outcome = Outcome::Cancelled;
            break 'drive;
        }
        // Fresh rename per call — fresh ids, so prior calls' bindings are
        // never consulted. Caller terms in the captures are NOT renamed by
        // this pass (ADR-0033's caller terms are the enclosing scope's live
        // variables).
        let mut map = HashMap::new();
        let params: Vec<Term> = cc.params.iter().map(|p| rename_term(&mut map, p)).collect();
        let body: Vec<Predicate> = cc
            .body
            .iter()
            .map(|g| rename_predicate(&mut map, g))
            .collect();
        let cap_slots: Vec<Term> = cc
            .captures
            .iter()
            .map(|(s, _)| rename_term(&mut map, s))
            .collect();
        let state0 = Term::Var {
            name: None,
            id: VarId::fresh(),
        };
        let item = Term::Var {
            name: None,
            id: VarId::fresh(),
        };
        let state_out = Term::Var {
            name: None,
            id: VarId::fresh(),
        };
        // Alias the fresh machinery vars to the renamed head slots (both
        // sides fresh — these unifies always succeed; a materialization
        // failure is a map-shaped head with a non-ground key, which cannot
        // be produced at all), then the accumulated state onto state0.
        {
            let shapes = [
                materialize(&m.subst, &state0),
                materialize(&m.subst, &params[0]),
                materialize(&m.subst, &item),
                materialize(&m.subst, &params[1]),
                materialize(&m.subst, &state_out),
                materialize(&m.subst, &params[2]),
            ];
            if let [
                Some(s0v),
                Some(p0v),
                Some(iv),
                Some(p1v),
                Some(sv),
                Some(p2v),
            ] = shapes
            {
                if !unify_values(&mut m.subst, &s0v, &p0v)
                    || !unify_values(&mut m.subst, &iv, &p1v)
                    || !unify_values(&mut m.subst, &sv, &p2v)
                    || !unify_term_value(&mut m.subst, &state0, &carried)
                {
                    // unreachable (all fresh, carried ground), kept total
                    break 'drive;
                }
            } else {
                break 'drive; // the head cannot be produced — completes empty
            }
        }
        // Lexical capture (ADR-0033): re-bind per call — each call is a
        // fresh invocation of the clause.
        let captures: Vec<(Term, Term)> = cap_slots
            .into_iter()
            .zip(cc.captures.iter().map(|(_, t)| t.clone()))
            .collect();
        if let Flow::Fail = bind_captures(m, &captures) {
            break 'drive; // the call cannot be made — collection completes
        }
        // Drive THIS call through the scheduler (T1.4): `for_each_solution`
        // installs the renamed body as the running task's pending predicates
        // and runs the drive — the call's generator alternatives fork parked
        // child tasks whose solutions land in this call-drive's sink,
        // slotting by branch. Production order within a call IS the branch
        // order (ADR-0045 decision 4); the call order itself is this loop's,
        // and production order is calls × solutions (ADR-0044 decision 5's
        // corollary).
        let mut produced = 0usize;
        match m.for_each_solution(body, vec![item.clone(), state_out.clone()]) {
            Err(v) => {
                if crate::interp::machine::is_collect_stop(&v) {
                    // Early completion: the stop payload (deep-resolved
                    // at throw time) is the final state; the collection
                    // so far is the result. Remaining production is
                    // dropped — the parked producer is never driven
                    // again (ADR-0011 decision 4's join).
                    let crate::value::ValueData::Box { items: slot, .. } = &*v.0 else {
                        unreachable!("is_collect_stop checked the shape")
                    };
                    final_state = slot.front().cloned();
                } else if crate::interp::machine::is_cancelled(&v) {
                    // A cancelled task's sentinel surfaced through the
                    // throw channel: silent, partial.
                    outcome = Outcome::Cancelled;
                } else {
                    outcome = Outcome::Thrown(v);
                }
                break 'drive;
            }
            Ok(entries) => {
                // Falling-through solutions in branch order: append each
                // item; the carried state updates per solution, so the
                // LAST entry's state slot carries (the DFS reading).
                for (_, values) in entries {
                    let mut it = values.into_iter();
                    if let Some(Some(iv)) = it.next() {
                        items.push_back(iv);
                    }
                    if let Some(Some(sv)) = it.next() {
                        carried = sv;
                    }
                    produced += 1;
                }
                // Exhaustion completes the collection (ADR-0044 decision
                // 6's shape) unless solutions were produced — the next
                // call runs with the carried state. Cancellation at a
                // solution yield arrives as the sentinel above; the
                // per-solution deadline observation is the task scheduler's
                // now (run_task's Solution arm).
                if produced == 0 {
                    break 'drive;
                }
            }
        }
    }

    // Restore the collector (its own cancel flag returns to its own value).
    m.predicates = saved_predicates;
    m.choicepoints = saved_choicepoints;
    m.subst = saved_subst;
    m.resuming = saved_resuming;
    m.servicing = saved_servicing;
    m.receivers = saved_receivers;
    m.cancel = saved_cancel;

    match outcome {
        Outcome::Thrown(v) => Flow::Throw(v),
        Outcome::Completed | Outcome::Cancelled => {
            // Stop's payload overrides; otherwise the carried state (the
            // last fall-through's state slot; the init_state if nothing was
            // produced — and on cancellation the state as of the last
            // fall-through, "returns what was collected").
            let fin = final_state.unwrap_or_else(|| carried.clone());
            let out = match materialize(&m.subst, &args[0]) {
                Some(v) => v,
                None => return Flow::Fail, // non-ground map key: predicate failure
            };
            let fout = match materialize(&m.subst, &args[1]) {
                Some(v) => v,
                None => return Flow::Fail,
            };
            if unify_values(&mut m.subst, &out, &Value::list(items))
                && unify_values(&mut m.subst, &fout, &fin)
            {
                Flow::Proceed
            } else {
                Flow::Fail
            }
        }
    }
}

/// The test-only two-solution generator (`__test.gen/1`): yields 1 then 2 on
/// its argument across successive resumes. Registered under `#[cfg(test)]` in
/// `Machine::new`; it keeps proving that the DFS kernel's snapshot/restore and
/// resume machinery work alongside the real range generators.
#[cfg(test)]
pub fn test_gen(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let next = match cont {
        None => 1,
        Some(Cont::TestGen(n)) => *n,
        // a gen choicepoint can never carry a gen3 or range continuation
        Some(Cont::TestGen3(_)) | Some(Cont::Range { .. }) => return Flow::Fail,
        // Conts never cross builtins; the database and collection generators'
        // conts are unreachable here (kept total).
        Some(Cont::DatomRows { .. })
        | Some(Cont::QueryJoin { .. })
        | Some(Cont::DbClauses { .. })
        | Some(Cont::ListItems { .. })
        | Some(Cont::MapItems { .. }) => return Flow::Fail,
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if !unify_values(&mut m.subst, &out, &Value::int(next)) {
        return Flow::Fail;
    }
    match next {
        1 => Flow::Choice(Cont::TestGen(2)),
        _ => Flow::Proceed,
    }
}

/// The test-only *three*-solution generator (`__test.gen3/1`): yields 1, 2,
/// then 3 across successive resumes. Regression proof for the backtrack path:
/// with only two solutions, a choicepoint whose subst snapshot was taken after
/// the resume bound its output still lets both solutions through, so the bug
/// stayed invisible. Three solutions force at least one `backtrack`-path
/// re-entry where the pre-binding snapshot matters.
#[cfg(test)]
pub fn test_gen3(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let next = match cont {
        None => 1,
        Some(Cont::TestGen3(n)) => *n,
        // a gen3 choicepoint can never carry a gen or range continuation
        Some(Cont::TestGen(_)) | Some(Cont::Range { .. }) => return Flow::Fail,
        Some(Cont::DatomRows { .. })
        | Some(Cont::QueryJoin { .. })
        | Some(Cont::DbClauses { .. })
        | Some(Cont::ListItems { .. })
        | Some(Cont::MapItems { .. }) => return Flow::Fail,
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if !unify_values(&mut m.subst, &out, &Value::int(next)) {
        return Flow::Fail;
    }
    match next {
        3 => Flow::Proceed,
        n => Flow::Choice(Cont::TestGen3(n + 1)),
    }
}

/// `range.to/3` — `range.to(out, min, max)`: `out ∈ [min, max)`, half-open
/// (ADR-0017 §1). Empty range → fail (control flow); ground `out` tests by
/// membership; unbound ceiling enumerates forever (ADR-0017 §5). The `;`
/// protocol bounds it; a later caller predicate only *filters* — it sees one
/// binding per candidate and can prune, but cannot stop the enumeration
/// (`range.to(x, 0, _), x = 2` re-enumerates forever after its one
/// solution). Real bounding arrives with later phases'
/// `collect_while`/cancellation.
pub fn range_to(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    range_predicate(m, args, cont, false)
}

/// `range.through/3` — `out ∈ [min, max]`, inclusive: predicate-level convenience
/// only (ADR-0017 §4 — never a value form). Empty when `min > max`.
pub fn range_through(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    range_predicate(m, args, cont, true)
}

/// Shared predicate-form skeleton: classify the bounds, then the shared
/// out/enumeration logic. Follows `int_op`'s materialize/throw/unify
/// discipline.
fn range_predicate(m: &mut Machine, args: &[Term], cont: Option<&Cont>, inclusive: bool) -> Flow {
    // `min`: ground int required — an unbound min has no enumeration start
    // (the pinned minimal ADR-0017 §5-consistent stance: §5 cites only
    // unbound ceilings); non-int throws.
    let min_v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail, // non-ground map key: predicate failure
    };
    let ValueData::Int(min) = &*min_v.0 else {
        return Flow::Throw(type_mismatch("number", min_v.type_name()));
    };
    let min = *min;
    // `max`: ground int → bounded; unbound → infinite (ADR-0017 §5: `_`
    // bounds are valid in predicate position — a named unbound var is
    // indistinguishable from `_` at run time, so it enumerates forever too);
    // non-int → the same throw.
    let max_v = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let max = match &*max_v.0 {
        ValueData::Int(x) => Some(*x),
        ValueData::Var { .. } => None,
        _ => return Flow::Throw(type_mismatch("number", max_v.type_name())),
    };
    range_yield(m, &args[0], min, max, inclusive, cont)
}

/// The shared out/enumeration logic (ADR-0017 §6). Ground `out` **tests by
/// membership, not enumeration** — required, not optional: it is also the
/// termination guard for unbounded max (`range.to(-5, 0, _)` must fail
/// cleanly instead of advancing forever). An unbound `out` enumerates; the
/// builtin consumes its own failing candidates internally rather than
/// hopping choicepoints.
///
/// Resume contract (kernel, load-bearing): `Proceed` out of here ⇔ a
/// candidate was just bound (the final one — no choicepoint follows); a
/// dispatch with nothing left — at entry (empty range) or on resume
/// (exhausted) — returns `Fail`. A resume-`Proceed` with nothing bound would
/// fall back into the run phase, re-solve the restored deque, and duplicate
/// the last solution.
fn range_yield(
    m: &mut Machine,
    out: &Term,
    min: i64,
    max: Option<i64>,
    inclusive: bool,
    cont: Option<&Cont>,
) -> Flow {
    let out_v = match materialize(&m.subst, out) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    match &*out_v.0 {
        // Ground int: membership test — Proceed/Fail, no choicepoint.
        ValueData::Int(i) => {
            return if member(*i, min, max, inclusive) {
                Flow::Proceed
            } else {
                Flow::Fail
            };
        }
        // Non-int: unify-consistent fast fail — no non-int value can ever
        // unify with an int candidate, ground or not (a box/map holding
        // free vars lands here too, still correctly: unification compares
        // head-first, so its vars could only bind *under* the box, never
        // turn it into a bare int). Bounded enumeration would fail the
        // same way, only slower.
        ValueData::Float(_)
        | ValueData::String(_)
        | ValueData::Bytes(_)
        | ValueData::Box { .. }
        | ValueData::Map(_) => return Flow::Fail,
        // Unbound var: enumerate.
        ValueData::Var { .. } => {}
    }
    // Start candidate: `min` at entry, the continuation's next unyielded
    // candidate on resume. The carried bounds must agree with the freshly
    // derived ones — a resume dispatches with the same args and a restored
    // subst — asserted to catch any future drift between the two paths.
    let mut c = match cont {
        Some(Cont::Range {
            next,
            max: cont_max,
            inclusive: cont_inclusive,
        }) => {
            debug_assert_eq!(cont_max, &max, "resume bound drift");
            debug_assert_eq!(cont_inclusive, &inclusive, "resume bound drift");
            *next
        }
        _ => min,
    };
    loop {
        if past_bound(c, max, inclusive) {
            // The call-time empty check too: range.to(x, 3, 1) fails here.
            return Flow::Fail;
        }
        if unify_values(&mut m.subst, &out_v, &Value::int(c)) {
            // Candidate bound. A further candidate exists iff the next is
            // representable AND within the bound; otherwise this was the
            // final candidate — proceed without a choicepoint.
            return match next_candidate(c, max, inclusive) {
                Some(next) => Flow::Choice(Cont::Range {
                    next,
                    max,
                    inclusive,
                }),
                None => Flow::Proceed,
            };
        }
        // Failing candidate: advance internally (`checked_add`; overflow
        // past i64::MAX ends even the infinite case).
        c = match c.checked_add(1) {
            Some(n) => n,
            None => return Flow::Fail,
        };
    }
}

/// Membership test for a ground candidate.
fn member(i: i64, min: i64, max: Option<i64>, inclusive: bool) -> bool {
    i >= min
        && match max {
            None => true,
            Some(max) if inclusive => i <= max,
            Some(max) => i < max,
        }
}

/// Is candidate `c` past the (exclusive or inclusive) ceiling?
fn past_bound(c: i64, max: Option<i64>, inclusive: bool) -> bool {
    match max {
        None => false,
        Some(max) if inclusive => c > max,
        Some(max) => c >= max,
    }
}

/// The next unyielded candidate after `c`: representable (`checked_add`) and
/// within the bound; `None` = no further candidate.
fn next_candidate(c: i64, max: Option<i64>, inclusive: bool) -> Option<i64> {
    let n = c.checked_add(1)?;
    match max {
        None => Some(n),
        Some(max) if inclusive => (n <= max).then_some(n),
        Some(max) => (n < max).then_some(n),
    }
}

// ---- Phase ③: the collection mechanism, apply, string.concat ----

/// The ADR-0016 `received` name for a *term's* shape, for predicate-slot type
/// checks: terms report `int`/`str`/`box`/`map`; a var is deref'd one level
/// — bound to a value, it reports that value's type name (a clause *value*
/// box reports `box`), unbound it reports `var`.
fn term_shape_name(m: &Machine, t: &Term) -> String {
    match t {
        Term::Int(_) => "int".to_string(),
        Term::Float(_) => "float".to_string(),
        Term::Bytes(_) => "bytes".to_string(),
        Term::Str(_) => "str".to_string(),
        Term::Var { .. } => match materialize(&m.subst, t) {
            Some(v) => deref_value(&m.subst, &v).type_name().to_string(),
            // Unreachable in the predicate-slot checks (a non-ground map key
            // inside the checked term would have failed materialize of the
            // WHOLE term only if the term were itself a map); honest fallback.
            None => "map".to_string(),
        },
        Term::Box { .. } => "box".to_string(),
        Term::Map { .. } => "map".to_string(),
        // Never thrown: the clause form is the success path.
        Term::Clause { .. } => "clause".to_string(),
    }
}

/// The shared predicate-slot check for the collect builtins: `args[1]` must be
/// callable — an inline `Term::Clause` literal, or a variable bound to a
/// stored clause value (reconstructed via `stored_clause_body`, ADR-0033).
/// Anything else throws `type_mismatch("predicate", received)`, which makes
/// the comprehension desugaring (which always synthesizes a clause) the
/// idiomatic form and keeps `list.collect(l, [x]:: ... end)` direct.
/// The predicate argument of the collect builtins, as `(params, body)` — owned,
/// since the dynamic path reconstructs. Two accepted forms:
///
/// - a lowered inline clause (`Term::Clause`) — the source-syntax form;
/// - a **clause value** (`box(clause, [params, predicates])`, possibly var-
///   carried) — the stored-predicate form: the glossary loader's comprehension
///   desugaring compiles an inline clause to a value, and a stored predicate's
///   arguments are values, so stored collects carry the clause as data.
///   Reconstructed via [`stored_clause_body`]; its var ids are allocator-
///   fresh (loader-minted, alpha-renamed per write), and the collect
///   renames the result anyway (the call_clause discipline).
fn collect_clause(
    m: &Machine,
    t: &Term,
) -> Result<(Vec<Term>, Vec<Predicate>, Vec<Term>, Vec<Term>), Value> {
    match t {
        Term::Clause {
            params,
            body,
            capture_slots,
            captures,
            ..
        } => Ok((
            params.clone(),
            body.clone(),
            capture_slots.clone(),
            captures.clone(),
        )),
        _ => {
            let Some(v) = materialize(&m.subst, t) else {
                // the only None route: a map-shaped arg with a non-ground
                // inner key cannot be produced — predicate failure
                return Err(type_mismatch("predicate", "var"));
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, .. } if *id == crate::idents::CLAUSE => {
                    stored_clause_body(m, &d)
                }
                _ => Err(type_mismatch("predicate", d.type_name())),
            }
        }
    }
}

/// The call-time view of a clause argument (ADR-0033): params, body, and
/// capture slots alpha-renamed with one map (call_clause's discipline); the
/// capture caller terms are NOT renamed — they are the enclosing scope's live
/// variables (for an inline literal) or the already-relinked terms the
/// clause value's reconstruction produced (for a stored clause value).
/// `bind` aliases every capture slot with its caller term — the unification
/// that IS lexical capture: reads see the enclosing binding, writes go
/// through, and re-collection under backtracking re-binds per solution.
pub(crate) struct ClauseCall {
    pub params: Vec<Term>,
    pub body: Vec<Predicate>,
    pub captures: Vec<(Term, Term)>, // (renamed slot, caller term)
}

impl ClauseCall {
    pub(crate) fn prepare(m: &Machine, t: &Term) -> Result<Self, Value> {
        let (params, body, cap_slots, cap_terms) = collect_clause(m, t)?;
        let mut renamed = HashMap::new();
        let params: Vec<Term> = params
            .iter()
            .map(|p| rename_term(&mut renamed, p))
            .collect();
        let slots: Vec<Term> = cap_slots
            .iter()
            .map(|p| rename_term(&mut renamed, p))
            .collect();
        let body: Vec<Predicate> = body
            .iter()
            .map(|g| rename_predicate(&mut renamed, g))
            .collect();
        Ok(Self {
            params,
            body,
            captures: slots.into_iter().zip(cap_terms).collect(),
        })
    }
}

/// Alias every capture slot with its caller term — the unification that IS
/// lexical capture (ADR-0033): reads see the enclosing binding, writes go
/// through, and re-collection under backtracking re-binds per solution.
pub(crate) fn bind_captures(m: &mut Machine, captures: &[(Term, Term)]) -> Flow {
    for (slot, term) in captures {
        let (Some(sv), Some(tv)) = (materialize(&m.subst, slot), materialize(&m.subst, term))
        else {
            return Flow::Fail;
        };
        if !unify_values(&mut m.subst, &sv, &tv) {
            return Flow::Fail;
        }
    }
    Flow::Proceed
}

/// `list.collect/2` — `list.collect(list, predicate)` (ADR-0014's collection
/// mechanism, callable directly): enumerate the predicate clause to exhaustion
/// (input order = DFS order, language.md), collecting each solution's head
/// materialization; unify the list into `out`. Always succeeds — zero
/// solutions collect to `[]` — and re-collects under backtracking (the
/// collect call sits in the outer deque; `for_each_solution` restores
/// everything, so a choicepoint recorded before the collect re-runs it
/// whole).
///
/// Per solution: the fresh elem var aliases the renamed head slot
/// (ADR-0015(b)'s "the collect call's fresh argument unified against the
/// head slot" — both fresh, so the unify always succeeds). The head
/// materialization is SHALLOW: unbound heads stay var trails (a list may
/// carry variables; there is **no filter on lists** — a solution whose head
/// slot stays unbound contributes an unbound element). The one filter: a
/// materialization returning `None` — the only route is a map-shaped head
/// with a non-ground inner key (ADR-0004) — means the head cannot be
/// produced: that solution contributes nothing (the ADR-0015(b) filter
/// reading), never a whole-collect failure. A body throw propagates out of
/// `for_each_solution` (the machine's throw-unwinds-the-stream contract);
/// body `log` output keeps global evaluation order (`emitted` is not
/// checkpointed). A clause head with any other arity than one parameter
/// fails (`Flow::Fail` — unification-consistent: a one-slot fresh call
/// against a k-slot head fails to unify).
pub fn list_collect(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let cc = match ClauseCall::prepare(m, &args[1]) {
        Ok(ok) => ok,
        Err(v) => return Flow::Throw(v),
    };
    let ClauseCall {
        params,
        body,
        captures,
    } = cc;
    if params.len() != 1 {
        return Flow::Fail;
    }
    let elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    {
        // Establish the alias: fresh elem ↔ renamed head slot.
        let (Some(ev), Some(hv)) = (
            materialize(&m.subst, &elem),
            materialize(&m.subst, &params[0]),
        ) else {
            // Only route: a map-shaped head whose materialization failed
            // (non-ground inner key) — the head cannot be produced at all.
            return Flow::Fail;
        };
        if !unify_values(&mut m.subst, &ev, &hv) {
            return Flow::Fail; // unreachable (both fresh), kept total
        }
    }
    // Lexical capture (ADR-0033): alias every capture slot with its caller
    // term before enumeration.
    if let Flow::Fail = bind_captures(m, &captures) {
        return Flow::Fail;
    }
    let mut items = im::Vector::new();
    let enumerated = m.for_each_solution(body, vec![elem.clone()]);
    if let Err(v) = enumerated {
        return propagate_or_cancel(v);
    }
    // The captures arrive sorted by branch (ADR-0045 decision 4): lexicographic
    // branch order IS DFS order, so input order holds regardless of completion
    // order — the slots become load-bearing exactly when the producer's
    // branches interleave through effect-boundary detours. The shallow
    // materialize/deep-resolve happened at capture time in the completing
    // task's subst: unbound heads stayed var trails (no filter on lists); the
    // `None` route (a map-shaped head with a non-ground inner key, ADR-0004)
    // contributed nothing.
    for (_, values) in enumerated.unwrap() {
        if let Some(Some(v)) = values.into_iter().next() {
            items.push_back(v);
        }
    }
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail, // non-ground map key: predicate failure
    };
    if unify_values(&mut m.subst, &out, &Value::list(items)) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `map.collect/2` — `map.collect(map, predicate)` (ADR-0014's mechanism over
/// ADR-0005's pair binding): same skeleton as `list.collect`, with one or
/// two head parameters — one → key-only entries (the bare map / set form),
/// two → `params[0]`/`params[1]` unify with fresh key/value elems (the pair
/// form). Other arities → `Flow::Fail`. Per solution: the key
/// materializes (`None` → skip), is ground (else the solution contributes
/// nothing — ADR-0004's dynamic insertion failure, a realization of
/// ADR-0015(b)'s filter reading), and the value materializes (`None` →
/// skip; otherwise it may carry var trails — glossary `map`: values may
/// contain variables); `OrdMap::insert` — duplicate keys: the LAST solution
/// wins (map semantics; input order is meaningless for maps). Always
/// succeeds, `{}` on zero solutions.
pub fn map_collect(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let cc = match ClauseCall::prepare(m, &args[1]) {
        Ok(ok) => ok,
        Err(v) => return Flow::Throw(v),
    };
    let ClauseCall {
        params,
        body,
        captures,
    } = cc;
    if params.len() != 1 && params.len() != 2 {
        return Flow::Fail;
    }
    let pair_form = params.len() == 2;
    let key_elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    let value_elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    {
        // Establish the aliases (both fresh → the unifies always succeed).
        let (Some(kv), Some(khv)) = (
            materialize(&m.subst, &key_elem),
            materialize(&m.subst, &params[0]),
        ) else {
            return Flow::Fail; // map-shaped key head that cannot materialize
        };
        if !unify_values(&mut m.subst, &kv, &khv) {
            return Flow::Fail;
        }
        if pair_form {
            let (Some(vv), Some(vhv)) = (
                materialize(&m.subst, &value_elem),
                materialize(&m.subst, &params[1]),
            ) else {
                return Flow::Fail;
            };
            if !unify_values(&mut m.subst, &vv, &vhv) {
                return Flow::Fail;
            }
        }
    }
    // Lexical capture (ADR-0033): alias every capture slot with its caller
    // term before enumeration.
    if let Flow::Fail = bind_captures(m, &captures) {
        return Flow::Fail;
    }
    let mut map = im::OrdMap::new();
    let interest = if pair_form {
        vec![key_elem.clone(), value_elem.clone()]
    } else {
        vec![key_elem.clone()]
    };
    let enumerated = m.for_each_solution(body, interest);
    if let Err(v) = enumerated {
        return propagate_or_cancel(v);
    }
    // Captures sorted by branch (ADR-0045 decision 4) — the DFS order, so
    // "the last solution wins" for duplicate keys matches the sequential
    // semantics. Key/value filters are the capture-time rules below.
    for (_, values) in enumerated.unwrap() {
        let mut it = values.into_iter();
        // Key: captured deep-resolved (a var-bound key chased to its
        // binding), then ground-check (non-ground → skip — ADR-0004; the
        // skip is observable, not a whole-collect failure). The var trails
        // left after the deep resolve are unbound ids, so the check against
        // the restored caller subst answers identically.
        let Some(Some(kv)) = it.next() else {
            continue;
        };
        if !resolved(&m.subst, &kv) {
            continue;
        }
        // Value: captured (None → skip); may carry var trails.
        let vv = if pair_form {
            match it.next() {
                Some(Some(v)) => Some(v),
                _ => continue,
            }
        } else {
            None
        };
        // Duplicate keys: the last solution wins.
        map.insert(kv, vv);
    }
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if unify_values(&mut m.subst, &out, &Value::map(map)) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// Re-embed a materialized `Value` as an IR `Term` — shared by `apply`'s
/// dynamic paths (an args list carried in a var; a predicate box carried in a
/// var). Int/Float/Str/Bytes/Box/Map round-trip (box head uuids pass
/// through; map entries keep their `Option` value shape); a var leaf
/// carrying an id re-embeds as `Term::Var { id }` and stays LIVE against
/// `subst` — materialize resolves it when the pushed call runs. An id-less
/// var is unreachable — `debug_assert` plus the honest throw
/// (`type_mismatch("term", received)`) instead of a panic.
pub(crate) fn value_to_term(v: &Value) -> Result<Term, Value> {
    match &*v.0 {
        ValueData::Int(i) => Ok(Term::Int(*i)),
        ValueData::Float(f) => Ok(Term::Float(*f)),
        ValueData::String(s) => Ok(Term::Str(s.clone())),
        ValueData::Bytes(b) => Ok(Term::Bytes(b.clone())),
        // A clause VALUE stays a plain box here — the generic arm below. Its
        // inner var trails convert id-verbatim, so when the ENCLOSING
        // reconstruction (stored_clause_body / stored_predicates) renames the
        // rebuilt term tree with its one map, a nested clause value's capture
        // ids co-rename with the consuming clause's params (ADR-0033's
        // re-link). Turning it into runnable Term::Clause here is neither
        // needed nor possible: body predicates reconstruct through
        // stored_predicates, which needs the machine (control constructs
        // resolve head names through the ident table).
        ValueData::Box { id, items } => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(value_to_term(item)?);
            }
            Ok(Term::Box {
                head: *id,
                items: out,
            })
        }
        ValueData::Map(m) => {
            let mut entries = Vec::with_capacity(m.len());
            for (k, val) in m.iter() {
                let kt = value_to_term(k)?;
                let vt = match val {
                    Some(v) => Some(value_to_term(v)?),
                    None => None,
                };
                entries.push((kt, vt));
            }
            Ok(Term::Map { entries })
        }
        ValueData::Var { name, id: Some(id) } => Ok(Term::Var {
            name: Some(name.clone()),
            id: id.clone(),
        }),
        ValueData::Var { id: None, .. } => {
            debug_assert!(false, "value_to_term over an id-less var: {v:?}");
            Err(type_mismatch("term", v.type_name()))
        }
    }
}

/// `apply/2` — `apply(args_list, predicate)` (language.md § Application): the
/// runtime dispatch — the predicate argument may be a variable bound at run
/// time, so this cannot be a lowering rewrite.
///
/// - **Clause form**: `predicate` is a clause literal → the arguments are unified
///   with the clause's parameter list (via `call_clause`: rename → unify →
///   splice). The length check is EXPLICIT: `call_clause`'s zip truncates
///   silently, and this is the only path that can hit a mismatch (store
///   dispatch is keyed by (name, arity)) — without it, `apply([1],
///   double(x, y):: y = x + x end)` would run the body with `y` unbound and
///   succeed with `y = 2` instead of failing. Mismatch → `Flow::Fail` (the
///   list-unification reading: `[a, b]` does not unify with a 3-slot
///   parameter list), not a throw.
/// - **Box form**: `predicate` is another box (a call form) → the arguments are
///   PREPENDED to the box's existing items and the rebuilt `Predicate::Call` is
///   pushed onto the front of the pending deque; it re-dispatches through
///   the normal path, so generators compose (`apply([n], range.to(0, 3))`
///   enumerates through apply). Operator heads compose per ADR-0006 with no
///   special case.
/// - A predicate carried in a var derefs to a box *value* → box form over that
///   value (items re-embedded with `value_to_term`, head recovered through
///   the reverse-ident table — the reason apply needs it at all); a clause
///   *value* box CALLS (ADR-0033): `stored_clause_body` reconstructs the
///   runnable IR and `call_clause` binds through the params — a clause value
///   is data, environment-free; unbound → `type_mismatch("predicate", "var")`.
///
/// The args list dispatches at the term level too: a syntactic list's items
/// are the arg `Term`s (a blanket materialize would strand them as values);
/// a var deref'd to a list *value* re-embeds its items; anything else →
/// `type_mismatch("list", received)`. In expression position `apply` stays
/// an inert box; `@apply(...)` hoists a 3-arg call that throws `apply/3
/// does not exist` at run time (pinned acceptable).
/// Call a clause *value* (the materialized `clause(...)` box) with the given
/// args — the ADR-0033 upgrade of apply's old clause-value rejection. The
/// value reconstructs through [`stored_clause_body`] (params, body, capture
/// pairs) and calls via `call_clause`: bindings flow through the params only
/// — a clause value is data, environment-free (its capture caller terms are
/// frozen values or detached trails from materialization).
fn call_clause_value(m: &mut Machine, v: &Value, list_items: &[Term]) -> Flow {
    let (params, body, slots, caps) = match stored_clause_body(m, v) {
        Ok(ok) => ok,
        Err(e) => return Flow::Throw(e),
    };
    if list_items.len() != params.len() {
        return Flow::Fail;
    }
    let clause = Term::Clause {
        head: None,
        params,
        body,
        capture_slots: slots,
        captures: caps,
    };
    m.call_clause(&clause, list_items)
}

pub fn apply2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    // 1. The args list → Vec<Term>.
    let list_items: Vec<Term> = match &args[0] {
        Term::Box { head, items } if *head == crate::idents::LIST => items.clone(),
        Term::Var { .. } => {
            let v = match materialize(&m.subst, &args[0]) {
                Some(v) => v,
                None => return Flow::Fail, // non-ground map key: predicate failure
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, items } if *id == crate::idents::LIST => {
                    let mut out = Vec::with_capacity(items.len());
                    for item in items {
                        match value_to_term(item) {
                            Ok(t) => out.push(t),
                            Err(e) => return Flow::Throw(e),
                        }
                    }
                    out
                }
                _ => return Flow::Throw(type_mismatch("list", d.type_name())),
            }
        }
        t => return Flow::Throw(type_mismatch("list", &term_shape_name(m, t))),
    };
    // 2. The predicate argument → clause form | box form.
    match &args[1] {
        Term::Clause { params, .. } => {
            // Clause form: explicit length check against the VISIBLE params
            // (captures ride separately and call_clause appends them —
            // ADR-0033), THEN call_clause (its zip truncates silently — see
            // the doc comment).
            if list_items.len() != params.len() {
                return Flow::Fail;
            }
            let clause = args[1].clone();
            m.call_clause(&clause, &list_items)
        }
        Term::Box { head, items } => {
            // Box form over the syntactic box: prepend the args, push the
            // rebuilt call.
            // A clause-headed box is a clause VALUE (the materialized shape,
            // e.g. re-embedded by a wrapped-predicate reconstruction that
            // resolved the predicate var inside its argument box) — call it
            // (ADR-0033): stored_clause_body reconstructs the runnable IR and
            // bindings flow through the params. A non-clause-shaped box
            // rejects as the same type_mismatch the old rejection gave.
            if *head == crate::idents::CLAUSE {
                let v = match materialize(&m.subst, &args[1]) {
                    Some(v) => v,
                    None => return Flow::Fail,
                };
                let d = deref_value(&m.subst, &v);
                return call_clause_value(m, &d, &list_items);
            }
            match m.idents.name(head) {
                Some(name) => {
                    let mut call_args = list_items;
                    call_args.extend(items.iter().cloned());
                    m.push_goal_front(Predicate::Call {
                        head: name.to_string(),
                        args: call_args,
                    });
                    Flow::Proceed
                }
                None => {
                    // Unreachable for every lowered head (lowering registers
                    // them all; builtins seed theirs) — graceful fallback.
                    debug_assert!(false, "apply box form: unnamed head {head}");
                    Flow::Throw(does_not_exist(
                        &format!("<box:{head}>"),
                        list_items.len() + items.len(),
                    ))
                }
            }
        }
        Term::Var { .. } => {
            // Dynamic predicate: deref one level; box value → box form, clause
            // value → throw, unbound → throw.
            let v = match materialize(&m.subst, &args[1]) {
                Some(v) => v,
                None => return Flow::Fail,
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, items } => {
                    if *id == crate::idents::CLAUSE {
                        // A materialized clause value: reconstruct and call
                        // (ADR-0033) — bindings through the params only.
                        return call_clause_value(m, &d, &list_items);
                    }
                    let name = match m.idents.name(id) {
                        Some(n) => n.to_string(),
                        None => {
                            debug_assert!(false, "apply dynamic form: unnamed head {id}");
                            return Flow::Throw(does_not_exist(
                                &format!("<box:{id}>"),
                                list_items.len() + items.len(),
                            ));
                        }
                    };
                    let mut call_args = list_items;
                    for item in items {
                        match value_to_term(item) {
                            Ok(t) => call_args.push(t),
                            Err(e) => return Flow::Throw(e),
                        }
                    }
                    m.push_goal_front(Predicate::Call {
                        head: name,
                        args: call_args,
                    });
                    Flow::Proceed
                }
                ValueData::Var { .. } => Flow::Throw(type_mismatch("predicate", "var")),
                _ => Flow::Throw(type_mismatch("predicate", d.type_name())),
            }
        }
        t => Flow::Throw(type_mismatch("predicate", &term_shape_name(m, t))),
    }
}

// ---- The test surface (stdlib.md "Runtime vs. test assertions") ----

/// The stored clause value's param count, or `None` if it is not a
/// well-formed clause box — the cheap peek that lets the DB-resident
/// dispatch fallback (ADR-0025) filter candidate clauses by call arity
/// before paying for the full [`stored_clause_body`] reconstruction.
pub(crate) fn stored_clause_arity(v: &Value) -> Option<usize> {
    let (_, items) = v.resolve_box().ok()?;
    if items.len() != 3 {
        return None;
    }
    match &*items[0].0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => Some(items.len()),
        _ => None,
    }
}

/// Reconstruct runnable IR from a *stored clause value* — the loader's
/// `box(clause, [params-list, predicates-list])` shape (language.md § Glossary
/// entry format) — as `(params, body)`. This is the read side of the
/// loader's compile: each body predicate reconstructs through [`stored_predicate`];
/// params re-embed via `value_to_term`. Head ids resolve by name through
/// the session ident table — a machine that has synced the loaded
/// `db.ident` datoms (the `:load` walk) resolves glossary-minted v7 heads;
/// builtin-registered heads resolve through the startup seeds.
///
/// The reconstruction **alpha-renames params and body to fresh ids with one
/// map** (call_clause's discipline). Stored ids are loader-scoped per clause
/// (ADR-0025's idempotent load: identical clause text compiles to identical
/// stored values), so they routinely collide with the consuming predicate's live
/// variables — every re-embed renames, which makes the stored ids safe to
/// store *and* to splice. Consumers splice the body directly into a running
/// predicate (`list.count`'s wrapped-predicate enumeration, the glossary test runner)
/// or hand it to `call_clause` (which renames again — harmless).
///
/// v1 limit, honest throw: a clause value in *predicate* position (registration —
/// `Predicate::Define`) stays unsupported; predicate-position `clause` boxes throw
/// `type_mismatch` rather than reconstruct half-understood IR.
pub(crate) fn stored_clause_body(
    m: &Machine,
    v: &Value,
) -> Result<(Vec<Term>, Vec<Predicate>, Vec<Term>, Vec<Term>), Value> {
    let (id, items) = v
        .resolve_box()
        .map_err(|_| type_mismatch("clause", v.type_name()))?;
    if id != crate::idents::CLAUSE || items.len() != 3 {
        return Err(type_mismatch("clause", v.type_name()));
    }
    // The capture pairs (item 2, ADR-0033's serialization): each a 2-item
    // list `[slot, caller_term]`. Reconstruction re-links them: var ids
    // convert verbatim, and a caller term whose id is one of THIS value's
    // own param ids renames through the same map below — re-attaching the
    // capture to the consuming clause call's fresh instance. A caller term
    // whose id is external to the value is a live reference from the
    // enclosing running clause (the nested-clause case: the enclosing
    // reconstruction already co-renamed it) — kept verbatim so it keeps
    // pointing at that live variable.
    let mut own_param_ids = std::collections::HashSet::new();
    // Named shape: item 0 is the head box whose FIRST item is the param
    // list; anonymous shape: item 0 IS the params list.
    let head_is_list = matches!(&*items[0].0,
        ValueData::Box { id, .. } if *id == crate::idents::LIST);
    let param_values: Vec<Value> = if head_is_list {
        match &*items[0].0 {
            ValueData::Box { items: hi, .. } => hi.iter().cloned().collect(),
            _ => unreachable!(),
        }
    } else {
        let (_, hi) = items[0]
            .resolve_box()
            .map_err(|_| type_mismatch("clause", v.type_name()))?;
        match hi.iter().next().map(|v| &*v.0) {
            Some(ValueData::Box { id: pb, items: pi }) if *pb == crate::idents::LIST => {
                pi.iter().cloned().collect()
            }
            _ => return Err(type_mismatch("clause", v.type_name())),
        }
    };
    for p in &param_values {
        if let ValueData::Var { id: Some(vid), .. } = &*p.0 {
            own_param_ids.insert(vid.clone());
        }
    }
    let predicates = match &*items[1].0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => items,
        _ => return Err(type_mismatch("list", items[1].type_name())),
    };
    let mut capture_pairs: Vec<(Value, Value)> = Vec::new();
    match &*items[2].0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => {
            for pair in items {
                let (_, pi) = pair
                    .resolve_box()
                    .map_err(|_| type_mismatch("clause", v.type_name()))?;
                if pi.len() != 2 {
                    return Err(type_mismatch("clause", v.type_name()));
                }
                capture_pairs.push((pi[0].clone(), pi[1].clone()));
            }
        }
        _ => return Err(type_mismatch("list", items[2].type_name())),
    }
    let mut params_t = Vec::with_capacity(param_values.len());
    for p in &param_values {
        params_t.push(value_to_term(p)?);
    }
    let mut slots_t = Vec::with_capacity(capture_pairs.len());
    let mut caps_t = Vec::with_capacity(capture_pairs.len());
    for (slot, term) in &capture_pairs {
        slots_t.push(value_to_term(slot)?);
        caps_t.push(value_to_term(term)?);
    }
    let mut body = Vec::with_capacity(predicates.len());
    for g in predicates {
        body.extend(stored_predicates(m, g)?);
    }
    // Alpha-rename to fresh ids with one map — params, capture slots, and
    // body share the clause scope, so one map preserves every internal
    // co-reference (the call_clause discipline). Capture caller terms whose
    // id is one of this value's own param ids rename through the same map
    // (the re-link); external ids stay verbatim (see above).
    let mut renamed = HashMap::new();
    let params_t: Vec<Term> = params_t
        .iter()
        .map(|p| rename_term(&mut renamed, p))
        .collect();
    let slots_t: Vec<Term> = slots_t
        .iter()
        .map(|p| rename_term(&mut renamed, p))
        .collect();
    let caps_t: Vec<Term> = caps_t
        .into_iter()
        .map(|c| {
            // Re-link: an id this value owns renames through the same map;
            // an external id stays verbatim (already the enclosing running
            // clause's live variable).
            if let Term::Var { id, .. } = &c {
                if own_param_ids.contains(id) {
                    return rename_term(&mut renamed, &c);
                }
            }
            c
        })
        .collect();
    let body: Vec<Predicate> = body
        .iter()
        .map(|g| rename_predicate(&mut renamed, g))
        .collect();
    Ok((params_t, body, slots_t, caps_t))
}

/// The items of a stored list value, or an honest type_mismatch.
fn stored_list(v: &Value) -> Result<&im::Vector<Value>, Value> {
    match &*v.0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => Ok(items),
        _ => Err(type_mismatch("list", v.type_name())),
    }
}

/// Reconstruct the runnable IR for one stored *predicate value* — the materialized
/// form of a predicate (predicate_value, interp/unify.rs), which is what the loader
/// compiles clause bodies to. Returns a predicate SEQUENCE (the
/// `lower_goal_item` contract): plain call boxes become one `Predicate::Call`;
/// the control constructs reconstruct to their IR shapes, matched **by
/// name** (both value provenances resolve through the session ident table:
/// machine-materialized control boxes bake the UUIDv5 derivation, loader-
/// stored ones carry the glossary entry's minted v7 id — without the
/// reconstruction they would dispatch-miss, since the serialization heads
/// `try_then_else`/`try_and`/`catch` have no builtin arms — `catch` is
/// rewritten at lowering and the try constructs are source syntax, not calls
/// (ADR-0030(6)). Materialized shapes, per predicate_value:
///
/// - `try_then_else(tryBlock, thenBlock, elseBlock)` — three predicate lists →
///   `Predicate::IfElse` (the soft cut's serialization box);
/// - `try_and(aBlock, bBlock)` — two predicate lists → their FLAT concatenation
///   (exactly what lowering produces — the machine's Conj arm splices
///   elementwise, so a flat vector is the same predicate sequence);
/// - `catch(handlerClause, [body...])` — the handler a clause value whose
///   head slot is the pattern (a bare var for the catch-all `err::` form, a
///   head box folding its params otherwise) → `Predicate::Catch`.
fn stored_predicates(m: &Machine, v: &Value) -> Result<Vec<Predicate>, Value> {
    if let ValueData::Box { id, items } = &*v.0 {
        if *id == crate::idents::CLAUSE {
            // The define-in-data serialization (predicate_value's Define arm):
            // `clause(name(params), [predicates], [])` — a nested definition
            // stored with its enclosing clause's body. Reconstruct to
            // `Predicate::Define`: execution transacts it exactly when the
            // enclosing body reaches it — the store-era semantics, now
            // through the definition transaction (ADR-0048, stage 3). Any
            // other clause value in predicate position stays the honest
            // mismatch (a clause value is not callable — dispatch's job).
            if items.len() == 3 {
                if let ValueData::Box {
                    id: name_id,
                    items: name_items,
                } = &*items[0].0
                {
                    if *name_id != crate::idents::LIST {
                        let pairs = stored_list(&items[2])?;
                        if !pairs.is_empty() {
                            // Definitions are definition-like — no captures
                            // (predicate_value's Define arm emits none).
                            return Err(type_mismatch("predicate value", "clause"));
                        }
                        let name = m.idents.name(name_id).ok_or_else(|| {
                            does_not_exist(&format!("<box:{name_id}>"), name_items.len())
                        })?;
                        let params: Vec<Term> = name_items
                            .iter()
                            .map(value_to_term)
                            .collect::<Result<Vec<_>, _>>()?;
                        let body_list = stored_list(&items[1])?;
                        let mut body = Vec::with_capacity(body_list.len());
                        for g in body_list.iter() {
                            body.extend(stored_predicates(m, g)?);
                        }
                        return Ok(vec![Predicate::Define {
                            name: name.to_string(),
                            clause: Term::Clause {
                                head: None,
                                params,
                                body,
                                capture_slots: Vec::new(),
                                captures: Vec::new(),
                            },
                        }]);
                    }
                }
            }
            return Err(type_mismatch("predicate value", "clause"));
        }
    }
    let (head_id, items) = v
        .resolve_box()
        .map_err(|_| type_mismatch("predicate value", v.type_name()))?;
    let name = match m.idents.name(&head_id) {
        Some(n) => n.to_string(),
        None => return Err(does_not_exist(&format!("<box:{head_id}>"), items.len())),
    };
    let block = |i: usize| -> Result<Vec<Predicate>, Value> {
        let list = stored_list(&items[i])?;
        let mut out = Vec::with_capacity(list.len());
        for g in list.iter() {
            out.extend(stored_predicates(m, g)?);
        }
        Ok(out)
    };
    match name.as_str() {
        "try_then_else" => {
            if items.len() != 3 {
                return Err(type_mismatch(
                    "try_then_else blocks",
                    &items.len().to_string(),
                ));
            }
            Ok(vec![Predicate::IfElse {
                try_predicates: block(0)?,
                then_predicates: block(1)?,
                else_predicates: block(2)?,
            }])
        }
        "try_and" => {
            if items.len() != 2 {
                return Err(type_mismatch("try_and blocks", &items.len().to_string()));
            }
            let mut out = block(0)?;
            out.extend(block(1)?);
            Ok(out)
        }
        "catch" => {
            if items.len() != 2 {
                return Err(type_mismatch(
                    "catch handler and body",
                    &items.len().to_string(),
                ));
            }
            // the handler is a clause value: box(clause, [pattern, predicates])
            let (cid, citems) = items[0]
                .resolve_box()
                .map_err(|_| type_mismatch("clause", items[0].type_name()))?;
            if cid != crate::idents::CLAUSE || citems.len() != 2 {
                return Err(type_mismatch("clause", items[0].type_name()));
            }
            let list = stored_list(&citems[1])?;
            let mut handler_body = Vec::with_capacity(list.len());
            for g in list.iter() {
                handler_body.extend(stored_predicates(m, g)?);
            }
            Ok(vec![Predicate::Catch {
                pattern: value_to_term(&citems[0])?,
                handler_body,
                body: block(1)?,
            }])
        }
        "provide" => {
            // T1.2 (ADR-0034/0044): the send-side mirror of the catch arm —
            // `provide(clause(patternValue, [handler predicate values]),
            // [body predicate values])`. Never runs from a value alone; the
            // reconstruction is the loader's read side.
            if items.len() != 2 {
                return Err(type_mismatch(
                    "provide handler and body",
                    &items.len().to_string(),
                ));
            }
            let (cid, citems) = items[0]
                .resolve_box()
                .map_err(|_| type_mismatch("clause", items[0].type_name()))?;
            if cid != crate::idents::CLAUSE || citems.len() != 2 {
                return Err(type_mismatch("clause", items[0].type_name()));
            }
            let list = stored_list(&citems[1])?;
            let mut handler_body = Vec::with_capacity(list.len());
            for g in list.iter() {
                handler_body.extend(stored_predicates(m, g)?);
            }
            Ok(vec![Predicate::Provide {
                pattern: value_to_term(&citems[0])?,
                handler_body,
                body: block(1)?,
            }])
        }
        _ => {
            let mut args = Vec::with_capacity(items.len());
            for item in items.iter() {
                args.push(value_to_term(item)?);
            }
            Ok(vec![Predicate::Call { head: name, args }])
        }
    }
}

/// A `test.*` wrapped-predicate argument → the body predicates to enumerate, over the
/// three predicate forms `apply` accepts:
///
/// - **Call form** (the glossary examples: `test.ok(range.to(5, 0, 10))`):
///   the argument box reconstructs through [`stored_predicate`] — a plain call
///   box's items ARE the call arguments (the caller's variables inside stay
///   live; `for_each_solution` restores the subst afterwards, so a
///   successful `test.ok` leaves no bindings behind), and a control
///   construct's box reconstructs to its IR shape.
/// - **Clause form** (an inline `[x]:: … end`): the body enumerates with
///   the clause's own variables — fresh at lowering (each clause literal
///   scopes its own), so no alpha-rename is needed here; free parameter
///   slots enumerate as fresh variables.
/// - **Dynamic form** (a variable): dereferences to a call box →
///   [`stored_predicate`], or to a stored clause value → [`stored_clause_body`]
///   (where `apply` throws, the test surface can run the loaded shape).
///   Unbound → the `apply` precedent's throw.
fn wrapped_goal_body(m: &mut Machine, arg: &Term) -> Result<Vec<Predicate>, Value> {
    // A capturing literal's body reads its capture SLOTS — the aliasing that
    // makes them reads of the enclosing bindings is call_clause step 2's
    // unify, and a wrapped-predicate argument is never "called". So every arm
    // that hands back a clause body first aliases slot ↔ caller term
    // ([`bind_captures`], list.collect's discipline): reads see the enclosing
    // binding, and the slots stay clause-owned fresh variables otherwise.
    // (ADR-0033; the drift test `stored_captures_bind_under_wrapped_goals`
    // pins the stored-value case, where the reconstruction has re-linked the
    // callers to frozen values or live trails.)
    let bind = |m: &mut Machine, slots: &[Term], caps: &[Term]| -> Result<(), Value> {
        let pairs: Vec<(Term, Term)> = slots.iter().cloned().zip(caps.iter().cloned()).collect();
        match bind_captures(m, &pairs) {
            Flow::Throw(v) => Err(v),
            // slot is clause-owned and fresh; the caller is a value or a
            // live trail — the unify cannot fail in practice, and a failure
            // means the wrapped predicate has no coherent read: zero
            // solutions, the ordinary signal.
            _ => Ok(()),
        }
    };
    match arg {
        Term::Box { .. } => {
            let v = match materialize(&m.subst, arg) {
                Some(v) => v,
                None => {
                    // the only None route: a map-shaped item with a
                    // non-ground inner key cannot be produced (ADR-0004)
                    return Err(type_mismatch("predicate", "unproducible map key"));
                }
            };
            // A clause value re-embedded from a stored body arrives as a
            // plain box (head = the clause ident) — value_to_term has no
            // Term::Clause arm — so route it to the clause reader like the
            // dynamic arm does; only non-clause boxes are predicate-value
            // reconstructions.
            if let ValueData::Box { id, .. } = &*v.0 {
                if *id == crate::idents::CLAUSE {
                    let (params, body, slots, caps) = stored_clause_body(m, &v)?;
                    let _ = params; // no call arguments: slots enumerate fresh
                    bind(m, &slots, &caps)?;
                    return Ok(body);
                }
            }
            Ok(stored_predicates(m, &v)?)
        }
        Term::Clause {
            body,
            capture_slots,
            captures,
            ..
        } => {
            // Fresh-at-lowering scope: enumerate the body. Parameter slots
            // are not unified against anything (no call arguments) — free
            // slots behave as fresh variables; the capture slots alias first.
            bind(m, capture_slots, captures)?;
            Ok(body.clone())
        }
        Term::Var { .. } => {
            let v = match materialize(&m.subst, arg) {
                Some(v) => v,
                None => return Err(type_mismatch("predicate", "var")),
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, .. } if *id == crate::idents::CLAUSE => {
                    let (params, body, slots, caps) = stored_clause_body(m, &d)?;
                    let _ = params;
                    bind(m, &slots, &caps)?;
                    Ok(body)
                }
                ValueData::Box { .. } => stored_predicates(m, &d),
                _ => Err(type_mismatch("predicate", d.type_name())),
            }
        }
        t => Err(type_mismatch("predicate", &term_shape_name(m, t))),
    }
}

/// `list.count/2` — `list.count(count, predicate)`: enumerate the wrapped predicate to
/// quiescence (the collect mechanism's `for_each_solution`), unify `count`
/// with the number of solutions. The counting sibling of `list.collect` —
/// same enumeration, no materialized list. The wrapped predicate may be a call
/// form, an inline clause literal (free parameter slots enumerate as fresh
/// variables), or a variable carrying either (the `wrapped_goal_body`
/// contract, stdlib.md "Runtime vs. test assertions"); a throw inside the
/// wrapped predicate propagates as-is. Deterministic: one solution, and it
/// re-runs whole under backtracking (the collect precedent). This is the
/// primitive the glossary's `test.ok`/`test.fail` clauses assert over
/// (ADR-0025 Tier-M migration): succeed-iff-≥1 and the zero-solutions mirror
/// are a try/then/else block over the count.
pub fn list_count(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let body = match wrapped_goal_body(m, &args[1]) {
        Ok(body) => body,
        Err(v) => return Flow::Throw(v),
    };
    let enumerated = m.for_each_solution(body, Vec::new());
    let solutions = match enumerated {
        Err(v) => return propagate_or_cancel(v),
        Ok(entries) => entries.len(),
    };
    {
        let out = match materialize(&m.subst, &args[0]) {
            Some(v) => v,
            None => return Flow::Fail,
        };
        if unify_term_value(&mut m.subst, &args[0], &Value::int(solutions as i64)) {
            Flow::Proceed
        } else {
            let _ = out;
            Flow::Fail
        }
    }
}

/// `string.display/2` — `string.display(out, value)`: render `value`
/// display-style (the `log` precedent — names over ids, `_` for unnamed
/// vars) and unify the string into `out`. Always succeeds: any value renders,
/// including unbound variables (their display form). This is the clause-side
/// message builder the test assertions label their reports with
/// (`string.display(predicate)` is exactly the old `wrapped_goal_label`).
pub fn string_display(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[1]) {
        Some(v) => v,
        None => return Flow::Fail, // non-ground map key: predicate failure
    };
    let rendered = Value::string(printer::render_display(&v, &m.idents));
    if unify_term_value(&mut m.subst, &args[0], &rendered) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `string.render/2` — `string.render(out, value)`: render `value` in the
/// printer's canonical source form (writeq-style: strings quoted, ready for
/// `parse_top` — the round-trip contract) and unify the string into `out`.
/// Always succeeds: any value renders, including unbound variables. The
/// source-style sibling of [`string_display`] — `db.entity`'s cell
/// renderer (the glossary entry documents the round-trip contract's standing
/// exemptions: the `<box:id>` placeholder, id-carrying varrefs, unrenderable
/// names).
pub fn string_render(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[1]) {
        Some(v) => v,
        None => return Flow::Fail, // non-ground map key: predicate failure
    };
    let rendered = Value::string(printer::render(&v, &m.idents));
    if unify_term_value(&mut m.subst, &args[0], &rendered) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `string.render.pretty/4` (ADR-0077) — `string.render.pretty(out, value,
/// width, style)`: the layout sibling of [`string_render`]. The value renders
/// through the printer's [`printer::render_pretty`] walk — flat-first,
/// breaking at composite delimiters against the pixel `width` measured in the
/// caller-chosen text style — and the lines (joined with `\n`) unify into
/// `out`. Deterministic: identical inputs, identical output.
///
/// `width` is a logical-pixel float (a non-float or negative width throws,
/// the `ui.doc.view` width precedent); `style` is a `ui.text.style()` entity
/// reference whose metrics resolve through the face table (ADR-0078 decision
/// 3): the `ui.style.font_face` attr names an `ui.font.instance()` entity —
/// the ref-typed style vocabulary, the string-era naming scheme and its
/// unknown-name→headline fallback retired — and the derived face decodes
/// from the instance subtree per the published rules (`scale_for`: the zoom
/// rule keys off the instance's ascent + descent + line gap, a non-integer
/// size rounding to the nearest whole zoom). A non-entity style, a
/// non-instance face ref, or a dangling one throws the standard type
/// mismatch — a ref can be checked; there is no silent fallback, and the
/// driver's per-morph containment owns the render-failure case. Missing
/// attrs throw — the caller chose the style, so a faceless style is a
/// contract violation, not an omission to default. Attribute reads go
/// through the task's read checkout, the bitmap family's pattern.
pub fn string_render_pretty(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail, // non-ground map key: predicate failure
    };
    let wv = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Float(width) = &*wv.0 else {
        return Flow::Throw(type_mismatch("float", wv.type_name()));
    };
    if !width.is_finite() || *width < 0.0 {
        return Flow::Throw(type_mismatch("non-negative float width", "out of range"));
    }
    let width = *width;
    let metrics = match style_metrics(m, &args[3]) {
        Ok(met) => met,
        Err(f) => return f,
    };
    let rendered = Value::string(printer::render_pretty(&v, &m.idents, width, &metrics));
    if unify_term_value(&mut m.subst, &args[0], &rendered) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// The published metrics of a `ui.text.style()` entity reference: the
/// strict entity operand (a 0-item box naming the entity — the bitmap
/// family's reading), the face read through the face table (ADR-0078:
/// `ui.style.font_face` names an `ui.font.instance()` entity; the derived
/// face decodes from its subtree, cached and invalidated per commit), the
/// size through the task's read checkout. Missing attrs throw — the caller
/// chose the style, so a faceless style is a contract violation, not an
/// omission to default.
fn style_metrics(m: &Machine, t: &Term) -> Result<crate::render::font::FontMetrics, Flow> {
    style_entity_metrics(m, t).map(|(_, metrics)| metrics)
}

/// [`style_metrics`] plus the style entity itself — the callers that render
/// fragment's style (the doc view's body-style parameter) need the entity
/// id alongside the metrics, resolved by the same strict walk so the two
/// cannot disagree.
fn style_entity_metrics(
    m: &Machine,
    t: &Term,
) -> Result<(uuid::Uuid, crate::render::font::FontMetrics), Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    let entity = match &*v.0 {
        ValueData::Box { id, items } if items.is_empty() => *id,
        _ => return Err(Flow::Throw(type_mismatch("ui.text.style", v.type_name()))),
    };
    let face_attr = glossary_ident(m, "ui.style.font_face")?;
    let size_attr = glossary_ident(m, "ui.style.font_size")?;
    let instance = match m.view.attr_values(entity, face_attr).into_iter().next() {
        Some(v) => match &*v.0 {
            ValueData::Box { id, items } if items.is_empty() => *id,
            _ => {
                return Err(Flow::Throw(type_mismatch(
                    "ui.font.instance",
                    v.type_name(),
                )));
            }
        },
        None => {
            return Err(Flow::Throw(type_mismatch("ui.style.font_face", "absent")));
        }
    };
    let size = match m.view.attr_values(entity, size_attr).into_iter().next() {
        Some(v) => match v.resolve_float() {
            Ok(f) => f,
            Err(_) => {
                return Err(Flow::Throw(type_mismatch("float", v.type_name())));
            }
        },
        None => {
            return Err(Flow::Throw(type_mismatch("ui.style.font_size", "absent")));
        }
    };
    let face = crate::faces::face_table(m, instance)
        .map_err(|e| Flow::Throw(type_mismatch("ui.font.instance", &e)))?;
    Ok((
        entity,
        crate::render::font::metrics_for_source(
            crate::render::font::FaceSource::Derived(face),
            size,
        ),
    ))
}

/// The font vocabulary (ADR-0078 decision 3): lookup, enumeration, and
/// measurement riding the engine-side face table — the same derived state
/// the paint path reads, so the in-language surface agrees with paint by
/// construction.

/// `font.glyph(out, instance, codepoint)`: the compound lookup — the
/// character entity drawing `codepoint` in `instance`. The instance is a
/// 0-item box (the bitmap family's entity reading; a non-box throws the
/// standard type mismatch); the table consult validates the instance (a
/// malformed one throws, the render-side posture) and the glyph's presence
/// agrees with paint. Absent glyph: failure, never a throw — the caller's
/// control flow owns absence (the blank rule's lookup-side reading), as
/// does an unrepresentable codepoint (negative, surrogate, past U+10FFFF:
/// no glyph can exist). The bound entity is a 0-item box.
pub fn font_glyph(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entity = match font_instance_of(m, &args[1]) {
        Ok(e) => e,
        Err(f) => return f,
    };
    let cp = match font_codepoint_of(m, &args[2]) {
        Ok(cp) => cp,
        Err(f) => return f,
    };
    let table = match crate::faces::face_table(m, entity) {
        Ok(t) => t,
        Err(e) => return Flow::Throw(type_mismatch("ui.font.instance", &e)),
    };
    let c = match char::from_u32(cp) {
        Some(c) => c,
        None => return Flow::Fail, // no glyph can exist at this codepoint
    };
    if table.glyph(c).is_none() {
        return Flow::Fail;
    }
    // the table has the glyph — its character entity exists (the table
    // enumerated these very links); first entity per codepoint, the
    // table build's or_insert discipline. The entity projection is the
    // engine-side character table (ADR-0095): built lazily per invalidation,
    // not scanned per lookup.
    if crate::perf::phases_enabled() {
        crate::perf::resolves::GLYPH_LOOKUPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    let characters = match crate::faces::character_table(m, entity) {
        Ok(t) => t,
        Err(e) => return Flow::Throw(type_mismatch("ui.font.instance", &e)),
    };
    let character = characters.get(&cp);
    match character {
        Some(e) => {
            let boxv = Value::box_(*e, Vec::new());
            if unify_term_value(&mut m.subst, &args[0], &boxv) {
                Flow::Proceed
            } else {
                Flow::Fail
            }
        }
        None => Flow::Fail, // unreachable for a coherent table; absence
    }
}

/// `font.characters(out, instance)`: the instance's codepoints,
/// codepoint-ascending — the face table's own order, the deterministic walk
/// the character table lays rows in (db.datom streams entity order, which
/// is not codepoint order; the table is). Malformed instance throws; an
/// instance with no characters binds the empty list.
pub fn font_characters(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entity = match font_instance_of(m, &args[1]) {
        Ok(e) => e,
        Err(f) => return f,
    };
    let table = match crate::faces::face_table(m, entity) {
        Ok(t) => t,
        Err(e) => return Flow::Throw(type_mismatch("ui.font.instance", &e)),
    };
    let cps: Vec<Value> = table
        .glyphs
        .keys()
        .map(|c| Value::int(*c as u32 as i64))
        .collect();
    let listv = Value::list(cps);
    if unify_term_value(&mut m.subst, &args[0], &listv) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `font.measure(out, text, style)`: the measurement vocabulary — the width
/// of `text` in logical pixels under `style`'s face, the strict style
/// resolution (a non-entity style, a dangling instance ref, a missing face
/// or size attr throw; a non-string text throws). Empty text measures 0.0.
/// The specimen view lays sample strings through this; the wrap rule's
/// in-language surface stays 8.7's.
pub fn font_measure(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let tv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail, // non-ground map key: predicate failure
    };
    let text = match tv.resolve_string() {
        Ok(s) => s.to_string(),
        Err(_) => return Flow::Throw(type_mismatch("string", tv.type_name())),
    };
    let metrics = match style_metrics(m, &args[2]) {
        Ok(met) => met,
        Err(f) => return f,
    };
    // the empty sum's -0.0 canonicalizes: the language's unification
    // distinguishes zero signs (ADR-0026's total_cmp), so the measurement
    // surface produces the one zero
    let w = crate::render::font::measure(&text, &metrics);
    let w = if w == 0.0 { 0.0 } else { w };
    let widthv = Value::float(w);
    if unify_term_value(&mut m.subst, &args[0], &widthv) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// The lookup family's instance operand: the 0-item box (the bitmap
/// family's entity reading).
fn font_instance_of(m: &Machine, t: &Term) -> Result<uuid::Uuid, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Box { id, items } if items.is_empty() => Ok(*id),
        _ => Err(Flow::Throw(type_mismatch(
            "ui.font.instance",
            v.type_name(),
        ))),
    }
}

/// The lookup family's codepoint operand: an int a char can represent.
/// Out-of-range ints fail (no glyph can exist), they do not throw —
/// absence, not type error.
fn font_codepoint_of(m: &Machine, t: &Term) -> Result<u32, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Int(i) if *i >= 0 && *i <= u32::MAX as i64 => Ok(*i as u32),
        ValueData::Int(_) => Err(Flow::Fail),
        _ => Err(Flow::Throw(type_mismatch("int", v.type_name()))),
    }
}

/// The scoped-renaming walkers `string.parse` serializes through (ADR-0063
/// decision 2): parse output carries `VarId::scoped` refs — the ADR-0059
/// decision 5 disjoint id space, the stored form being storable — numbered
/// deterministically in first-occurrence walk order, so identical source
/// parses to identical values (the loader's per-clause-compile counter
/// property applied to the interp lowering's output). The walkers mirror
/// the machine's alpha-rename walks with a counter instead of fresh mints;
/// every variant the rename walks is walked here, so new IR variants keep
/// both in step.
fn scope_term(map: &mut HashMap<VarId, VarId>, counter: &mut u64, t: &Term) -> Term {
    match t {
        Term::Int(i) => Term::Int(*i),
        Term::Float(f) => Term::Float(*f),
        Term::Str(s) => Term::Str(s.clone()),
        Term::Bytes(b) => Term::Bytes(b.clone()),
        Term::Var { name, id } => Term::Var {
            name: name.clone(),
            id: map
                .entry(id.clone())
                .or_insert_with(|| {
                    let s = VarId::scoped(*counter);
                    *counter += 1;
                    s
                })
                .clone(),
        },
        Term::Box { head, items } => Term::Box {
            head: *head,
            items: items.iter().map(|i| scope_term(map, counter, i)).collect(),
        },
        Term::Map { entries } => Term::Map {
            entries: entries
                .iter()
                .map(|(k, v)| {
                    (
                        scope_term(map, counter, k),
                        v.as_ref().map(|v| scope_term(map, counter, v)),
                    )
                })
                .collect(),
        },
        Term::Clause {
            head,
            params,
            body,
            capture_slots,
            captures,
        } => Term::Clause {
            head: head.as_ref().map(|h| Box::new(scope_term(map, counter, h))),
            params: params.iter().map(|p| scope_term(map, counter, p)).collect(),
            capture_slots: capture_slots
                .iter()
                .map(|p| scope_term(map, counter, p))
                .collect(),
            captures: captures
                .iter()
                .map(|p| scope_term(map, counter, p))
                .collect(),
            body: body
                .iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
        },
    }
}

fn scope_predicate(map: &mut HashMap<VarId, VarId>, counter: &mut u64, g: &Predicate) -> Predicate {
    match g {
        Predicate::Call { head, args } => Predicate::Call {
            head: head.clone(),
            args: args.iter().map(|a| scope_term(map, counter, a)).collect(),
        },
        Predicate::Conj(gs) => Predicate::Conj(
            gs.iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
        ),
        Predicate::Define { name, clause } => Predicate::Define {
            name: name.clone(),
            clause: scope_term(map, counter, clause),
        },
        Predicate::IfElse {
            try_predicates,
            then_predicates,
            else_predicates,
        } => Predicate::IfElse {
            try_predicates: try_predicates
                .iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
            then_predicates: then_predicates
                .iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
            else_predicates: else_predicates
                .iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
        },
        Predicate::Witness { owner } => Predicate::Witness { owner: *owner },
        Predicate::Yield => Predicate::Yield,
        Predicate::Catch {
            pattern,
            handler_body,
            body,
        } => Predicate::Catch {
            pattern: scope_term(map, counter, pattern),
            handler_body: handler_body
                .iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
            body: body
                .iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
        },
        Predicate::Provide {
            pattern,
            handler_body,
            body,
        } => Predicate::Provide {
            pattern: scope_term(map, counter, pattern),
            handler_body: handler_body
                .iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
            body: body
                .iter()
                .map(|g| scope_predicate(map, counter, g))
                .collect(),
        },
        Predicate::HandlerExit { receiver } => Predicate::HandlerExit {
            receiver: *receiver,
        },
        Predicate::ProvideExit { receiver } => Predicate::ProvideExit {
            receiver: *receiver,
        },
    }
}

/// The structured parse-failure value (ADR-0063 decision 1): `fail(case)`
/// where the case is a `db.error.parse.incomplete(message, span)` /
/// `db.error.parse.invalid(message, span)` box — the ADR-0028 checked-decode
/// reading, the span a `[start, end]` byte-offset list (ADR-0030's units).
fn parse_fail(incomplete: bool, message: &str, start: usize, end: usize) -> Value {
    let case = crate::idents::id(if incomplete {
        "db.error.parse.incomplete"
    } else {
        "db.error.parse.invalid"
    });
    let error = Value::box_(
        case,
        vec![
            Value::string(message.to_string()),
            Value::list(vec![Value::int(start as i64), Value::int(end as i64)]),
        ],
    );
    Value::box_(crate::idents::id("fail"), vec![error])
}

/// `string.parse/2` — `string.parse(result, source)` (ADR-0063): the read
/// half of the round-trip contract, pairing with `string.render`'s writeq
/// direction. Pure, deterministic, exactly one solution for string input:
/// `ok(string.parse.goal(clause, names))` for a goal buffer, `ok(
/// string.parse.definition(name, clause))` for exactly one definition item,
/// `fail(...)` with the structured `db.error.parse.*` value otherwise —
/// parse failure is an expected condition, never a throw. A non-string
/// input throws `type_mismatch` (string.concat's discipline).
///
/// The forms are the stored form: a goal lowers to `clause(params, body)`
/// whose params are exactly its named top-level variables as scoped varrefs
/// in first-occurrence order, positionally aligned with `names` — so env
/// seeding is apply's argument list and goals and definitions are one value
/// type. Lowering runs against a SNAPSHOT of the ident table: resolution is
/// the pure read of committed state (forward hit, else the v5 derivation),
/// and parse records nothing — the CLI's registration habit stays a
/// CLI-loop concern.
pub fn string_parse(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let sv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(src) = &*sv.0 else {
        return Flow::Throw(type_mismatch("string", sv.type_name()));
    };
    let len = src.len();
    let invalid = |message: String| parse_fail(false, &message, 0, len);
    // 1. Parse — the first error's classification is the buffer's (recovery
    //    is engine behavior; the fail value carries it structured).
    let items = match crate::parser::parse_top(src) {
        Ok(items) => items,
        Err(errors) => {
            let e = &errors[0];
            return unify_out(
                m,
                &args[0],
                parse_fail(e.incomplete, &e.message, e.span.start, e.span.end),
            );
        }
    };
    // 2. Classify (ADR-0063 decision 4): one form per buffer — a goal, or
    //    exactly one definition item; a mixture is invalid.
    let defs = items
        .iter()
        .filter(|i| matches!(i.node, crate::ast::Ast::BoxClause(..)))
        .count();
    if defs == 1 && items.len() != 1 {
        return unify_out(
            m,
            &args[0],
            invalid(
                "a source buffer parses to one form: a goal, or exactly one definition item".into(),
            ),
        );
    }
    // 3. Lower against the ident snapshot; lowering errors are invalid-class
    //    parse failures (builtin-head collisions, splat misuse, catch shape).
    //    The attr-pattern head table rides the task's read view (ADR-0121):
    //    reads ride the view, so the sugar validates against what this
    //    task's reads would serve, not the session writer's newer basis.
    let attrs = m.view.recorded_attr_ids();
    let mut idents = m.idents.clone();
    let (predicate, named) =
        match crate::interp::lower::lower_with_attrs(&items, &mut idents, &attrs) {
            Ok(pair) => pair,
            Err(e) => {
                return unify_out(m, &args[0], invalid(e.to_string()));
            }
        };
    let mut map: HashMap<VarId, VarId> = HashMap::new();
    let mut counter = 0u64;
    let result = if defs == 1 {
        // The definition form: the HEADLESS stored shape — clause(params,
        // predicates, capture pairs) — the loader's definition serialization,
        // which define_transact stores and stored_clause_body reconstructs.
        // The lowered term carries its head for display; the stored form's
        // params list is the arity carrier. Scoped numbering runs params
        // first, then the body (the loader's per-clause-compile order).
        let Predicate::Conj(gs) = &predicate else {
            debug_assert!(false, "lower returns a conjunction");
            return unify_out(m, &args[0], invalid("internal: no lowered form".into()));
        };
        let mut def = gs.iter().filter_map(|g| match g {
            Predicate::Define { name, clause } => Some((name, clause)),
            _ => None,
        });
        let Some((name, clause)) = def.next() else {
            debug_assert!(false, "classification guarantees one definition");
            return unify_out(m, &args[0], invalid("internal: no definition".into()));
        };
        let Term::Clause {
            params,
            body,
            capture_slots,
            captures,
            ..
        } = clause
        else {
            debug_assert!(false, "Define carries a clause term");
            return unify_out(
                m,
                &args[0],
                invalid("internal: non-clause definition".into()),
            );
        };
        let sp: Vec<Term> = params
            .iter()
            .map(|p| scope_term(&mut map, &mut counter, p))
            .collect();
        let sb: Vec<Predicate> = body
            .iter()
            .map(|g| scope_predicate(&mut map, &mut counter, g))
            .collect();
        let ssl: Vec<Term> = capture_slots
            .iter()
            .map(|p| scope_term(&mut map, &mut counter, p))
            .collect();
        let sc: Vec<Term> = captures
            .iter()
            .map(|p| scope_term(&mut map, &mut counter, p))
            .collect();
        let headless = Term::Clause {
            head: None,
            params: sp,
            body: sb,
            capture_slots: ssl,
            captures: sc,
        };
        let Some(value) = materialize(&Subst::default(), &headless) else {
            return unify_out(
                m,
                &args[0],
                invalid(
                    "the definition exceeds the stored form's grammar (a bindable map key)".into(),
                ),
            );
        };
        Value::box_(
            crate::idents::id("string.parse.definition"),
            vec![Value::string(name.clone()), value],
        )
    } else {
        // The goal form: the named top-level variables ARE the clause's
        // parameters — scoped ids assigned in named (first-occurrence) order
        // first, then the body walk — positionally aligned with `names`.
        // apply(args, clause) seeds the env by unifying args against the
        // params; a solution's bindings read back in those same args
        // (ADR-0062 decision 3's SWI semantics, zero new machinery).
        let Predicate::Conj(preds) = &predicate else {
            debug_assert!(false, "lower returns a conjunction");
            return unify_out(m, &args[0], invalid("internal: no lowered form".into()));
        };
        let mut named_terms = Vec::with_capacity(named.len());
        let mut names = Vec::with_capacity(named.len());
        for (name, vid) in &named {
            let scoped = map
                .entry(vid.clone())
                .or_insert_with(|| {
                    let s = VarId::scoped(counter);
                    counter += 1;
                    s
                })
                .clone();
            named_terms.push(Term::Var {
                name: Some(name.clone()),
                id: scoped,
            });
            names.push(Value::string(name.clone()));
        }
        let body: Vec<Predicate> = preds
            .iter()
            .map(|g| scope_predicate(&mut map, &mut counter, g))
            .collect();
        let clause_term = Term::Clause {
            head: None,
            params: named_terms,
            body,
            capture_slots: Vec::new(),
            captures: Vec::new(),
        };
        let Some(clause_value) = materialize(&Subst::default(), &clause_term) else {
            return unify_out(
                m,
                &args[0],
                invalid("the goal exceeds the stored form's grammar (a bindable map key)".into()),
            );
        };
        Value::box_(
            crate::idents::id("string.parse.goal"),
            vec![clause_value, Value::list(names)],
        )
    };
    // The ok/fail wrapper (ADR-0028's checked-decode reading): the outcome is
    // a value, so callers branch on it without losing the solution.
    unify_out(m, &args[0], ok_value(result))
}

/// Groundness of a materialized value (ADR-0082 decision 1): no variable
/// references anywhere — a free name or `_` has no denotation to save
/// (stored values are always ground). A **clause value** is the marked
/// exception: the `clause` box's internals (params, predicates, capture
/// pairs) are the clause's own variables — detached trail varrefs are
/// exactly the stored clause shape apply expects — so the walk stops at the
/// clause head. Id-carrying varrefs elsewhere (engine-constructed data,
/// never source-writable — the ADR-0030 round-trip exemption) are rejected
/// like any variable: source cannot have produced them.
fn value_is_ground(v: &Value) -> bool {
    match &*v.0 {
        ValueData::Var { .. } => false,
        ValueData::Box { id, items } => {
            if *id == crate::idents::CLAUSE {
                true
            } else {
                items.iter().all(value_is_ground)
            }
        }
        ValueData::Map(m) => m
            .iter()
            .all(|(k, mv)| value_is_ground(k) && mv.as_ref().is_none_or(|v| value_is_ground(v))),
        _ => true,
    }
}

/// `string.parse.value/2` — `string.parse.value(value, source)` (ADR-0082
/// decision 1): the value-read half of the round-trip contract, the sibling
/// of `string.parse`'s goal/definition forms. Pure, deterministic, exactly
/// one solution for string input; the outcome is a value — `ok(v)` /
/// `fail(db.error.parse.incomplete|invalid(message, span))`, the
/// classification shared with `string.parse` — so callers branch on it
/// without losing the solution. A non-string input throws `type_mismatch`
/// (string.parse's discipline).
///
/// The buffer is **one expression in data position**: code is data, nothing
/// executes — `ui.screen.navigate(demo.board(), {})` denotes the command
/// box. A buffer whose lowering computes (infix arithmetic, comprehensions,
/// splats — the ADR-0013 hoists) fails invalid; the operator box's data
/// spelling is the prefix box-head form `+(1, 2)`, the printer's canonical
/// rendering. The buffer must be **ground** — free names and `_` fail
/// invalid (stored values are always ground); clause literals are values
/// and stand (their internal variables are the clause's own). Lowering runs
/// against a SNAPSHOT of the ident table — parse records nothing.
pub fn string_parse_value(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let sv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(src) = &*sv.0 else {
        return Flow::Throw(type_mismatch("string", sv.type_name()));
    };
    let len = src.len();
    let invalid = |message: String| parse_fail(false, &message, 0, len);
    // 1. Parse — the first error's classification is the buffer's (the
    //    string.parse discipline; recovery is engine behavior).
    let items = match crate::parser::parse_top(src) {
        Ok(items) => items,
        Err(errors) => {
            let e = &errors[0];
            return unify_out(
                m,
                &args[0],
                parse_fail(e.incomplete, &e.message, e.span.start, e.span.end),
            );
        }
    };
    // 2. One expression per buffer — a list or map literal is one item, two
    //    space-separated terms are two.
    if items.len() != 1 {
        return unify_out(
            m,
            &args[0],
            invalid("one value per buffer: the buffer is one expression in data position".into()),
        );
    }
    // 3. Lower in value position against the ident snapshot — computing
    //    buffers error here (ComputingTerm), lowering errors are
    //    invalid-class parse failures like string.parse's.
    let mut idents = m.idents.clone();
    let term = match crate::interp::lower::lower_value_term(&items[0], &mut idents) {
        Ok(term) => term,
        Err(e) => return unify_out(m, &args[0], invalid(e.to_string())),
    };
    // 4. Materialize (the printer round-trip path) and require groundness.
    let Some(value) = materialize(&Subst::default(), &term) else {
        return unify_out(
            m,
            &args[0],
            invalid("the value exceeds the data grammar (a bindable map key)".into()),
        );
    };
    if !value_is_ground(&value) {
        return unify_out(
            m,
            &args[0],
            invalid("the value must be ground: free names and _ have no denotation to save".into()),
        );
    }
    unify_out(m, &args[0], ok_value(value))
}

/// `uuid.derive/2` — `uuid.derive(out, name)` (ADR-0063 decision 5): the
/// name's UUIDv5 derivation — the id every unrecorded name resolves to
/// (ADR-0023(b)'s fallback; the engine's define transaction records that
/// same id, create-by-writing formalized). Pure, deterministic, exactly one
/// solution for string input; out unifies with the 0-item uuid box. The
/// repl.session.define batch derives head and namespace-prefix entity ids
/// with it, keeping the batch pure and coherent with the parsed clause's
/// internal self-call resolutions. A non-string input throws type_mismatch.
pub fn uuid_derive(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let nv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(name) = &*nv.0 else {
        return Flow::Throw(type_mismatch("string", nv.type_name()));
    };
    unify_out(
        m,
        &args[0],
        Value::box_(crate::idents::id(name), Vec::new()),
    )
}

/// `uuid.format/2` — `uuid.format(out, u)` (ADR-0019): the uuid's canonical
/// RFC 9562 string form — lowercase 8-4-4-4-12 hyphenated — the write half
/// of the checked uuid↔text pair (`uuid.parse`'s mirror). Pure,
/// deterministic, exactly one solution for a uuid box; a non-uuid input
/// throws `type_mismatch("a 0-item uuid box", received)`. Feeds the
/// id-row displays (the db.entity/editor identity rows render the id
/// as if it were the db.id attr, ADR-0082).
pub fn uuid_format(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let sv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Box { id, items } = &*sv.0 else {
        return Flow::Throw(type_mismatch("a 0-item uuid box", sv.type_name()));
    };
    if !items.is_empty() {
        return Flow::Throw(type_mismatch("a 0-item uuid box", sv.type_name()));
    }
    unify_out(m, &args[0], Value::string(id.to_string()))
}

/// `uuid.parse/2` — `uuid.parse(out, s)` (ADR-0019): the checked read half
/// of the uuid↔text pair — `out` is `ok(uuid)` when `s` is the canonical
/// 8-4-4-4-12 hyphenated form (case-insensitive; the value normalizes),
/// `fail()` otherwise; always exactly one solution for string input, the
/// outcome a value so callers branch without losing the solution (the
/// `string.utf8.decode` reading). A non-string input throws
/// `type_mismatch("string", received)`.
pub fn uuid_parse(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let sv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(src) = &*sv.0 else {
        return Flow::Throw(type_mismatch("string", sv.type_name()));
    };
    let lower = src.to_lowercase();
    let shaped = lower.len() == 36
        && (0..36).all(|i| match i {
            8 | 13 | 18 | 23 => lower.as_bytes()[i] == b'-',
            _ => lower.as_bytes()[i].is_ascii_hexdigit(),
        });
    let parsed = if shaped {
        uuid::Uuid::parse_str(&lower).ok()
    } else {
        None
    };
    match parsed {
        Some(u) => unify_out(m, &args[0], ok_value(Value::box_(u, Vec::new()))),
        None => unify_out(
            m,
            &args[0],
            Value::box_(crate::idents::id("fail"), Vec::new()),
        ),
    }
}

/// `string.utf8.encode/2` — `string.utf8.encode(out, s)`: the UTF-8 bytes
/// of `s` (glossary string.utf8.encode). Always succeeds — every string is
/// valid UTF-8 by construction (Rust strings are UTF-8), the trivial half
/// of the decided bytes↔text pair (stdlib.md "Strings"). Input discipline
/// is `string.concat`'s: a non-string input throws
/// `type_mismatch("string", received)`; an unresolvable input fails.
pub fn string_utf8_encode(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(text) = &*s.0 else {
        return Flow::Throw(type_mismatch("string", s.type_name()));
    };
    unify_out(m, &args[0], Value::bytes(text.as_bytes()))
}

/// `string.utf8.decode/2` — `string.utf8.decode(out, bytes)`: the option
/// reading (the `map.get` precedent — the outcome is a VALUE, so callers
/// branch on it without losing the solution): `out` is `ok(string)` when
/// the bytes are valid UTF-8, `fail()` otherwise; always exactly one
/// solution for bytes input. The checked half of the bytes↔text pair. A
/// non-bytes input throws `type_mismatch("bytes", received)` — invalid
/// UTF-8 is the checked case the ok/fail reading exists for; a wrong type
/// is the operation families' type_mismatch.
pub fn string_utf8_decode(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let b = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Bytes(bytes) = &*b.0 else {
        return Flow::Throw(type_mismatch("bytes", b.type_name()));
    };
    let out = match std::str::from_utf8(bytes) {
        Ok(text) => ok_value(Value::string(text.to_owned())),
        Err(_) => fail_value(),
    };
    unify_out(m, &args[0], out)
}

/// `string.concat/3` — `string.concat(out, a, b)`: concatenation (stdlib.md
/// Strings: `+` is int/float only, so concatenation is a stdlib predicate).
/// Pure `int_op` discipline: deref `a`, `b`; both must be ground strings,
/// else `type_mismatch("string", received)`; unify `out` with the
/// concatenation (binding it when unbound, checking it when bound). UTF-8
/// closedness is free (Rust strings are UTF-8).
pub fn string_concat(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(sa) = &*a.0 else {
        return Flow::Throw(type_mismatch("string", a.type_name()));
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(sb) = &*b.0 else {
        return Flow::Throw(type_mismatch("string", b.type_name()));
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    if unify_values(&mut m.subst, &out, &Value::string(format!("{sa}{sb}"))) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `string.length/2` — `string.length(out, s)`: the grapheme-cluster count
/// (stdlib.md "Strings": graphemes are the user-facing unit — what a user
/// perceives as one character; explicitly not the codepoint or byte
/// count). Strict input discipline as `string.concat`: deref `s`, a ground
/// string or `type_mismatch("string", received)` (a deref'd unbound var
/// reports `var`); unify `out` with the count (binding when unbound,
/// checking when bound). Segmentation is per UAX #29 as of Unicode 17.0.0
/// — extended grapheme clusters via unicode-segmentation, exactly pinned
/// (the accepted Unicode version is part of the language contract).
pub fn string_length(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(sv) = &*s.0 else {
        return Flow::Throw(type_mismatch("string", s.type_name()));
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let count = sv.graphemes(true).count();
    if unify_values(&mut m.subst, &out, &Value::int(count as i64)) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `string.graphemes/2` — `string.graphemes(out, s)`: the list of
/// 1-grapheme-cluster substrings of `s`, in order (stdlib.md "Strings": a
/// list value, not a stream — stream producers are #48; this is the only
/// positional view this pass, no codepoint `string.chars` view). Strict
/// input discipline as `string.concat`; unify `out` with the list. The
/// segmentation is the same pinned UAX #29 extended clusters as
/// `string.length`, so `string.length` of the result is always the
/// result's length, and byte-exactness holds: each element is the exact
/// substring it covers (a combining sequence stays one element).
pub fn string_graphemes(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::String(sv) = &*s.0 else {
        return Flow::Throw(type_mismatch("string", s.type_name()));
    };
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let clusters: im::Vector<Value> = sv
        .graphemes(true)
        .map(|g| Value::string(g.to_string()))
        .collect();
    if unify_values(&mut m.subst, &out, &Value::list(clusters)) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

// ---- The string convenience family (stdlib.md "Strings") ----
//
// split/join (the round-trip pair: string.join(P, string.split(s, sep),
// sep) is s for every s and sep) and the trim/pad layout predicates. One
// failure convention, inherited: strict input slots throw
// `type_mismatch` (a non-string join item included — the list.concat
// item discipline), out slots unify, emptiness fails the predicate — zero
// solutions, never a throw.

/// The strict int operand — the pad width slot: the `list.at` bound
/// discipline (a non-int index throws `type_mismatch("number",
/// received)`), lifted to a shared helper alongside `string_operand`.
fn int_operand(m: &Machine, t: &Term) -> Result<i64, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Int(i) => Ok(*i),
        _ => Err(Flow::Throw(type_mismatch("number", v.type_name()))),
    }
}

/// The Unicode `White_Space` property, pinned to Unicode 17.0.0 — the
/// same language-contract pin as segmentation (stdlib.md "Strings").
/// The complete property list; a bump is a deliberate contract change.
fn is_white_space(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'..='\u{000D}'
            | '\u{0020}'
            | '\u{0085}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

/// A cluster trims only when it is entirely `White_Space` codepoints —
/// the grapheme-wise trim rule (a space carrying a combining mark is one
/// cluster and stays).
fn cluster_is_white_space(g: &str) -> bool {
    g.chars().all(is_white_space)
}

/// The byte bounds of `s` after dropping leading (`start`) and trailing
/// (`end`) whitespace clusters.
fn trim_bounds(s: &str, start: bool, end: bool) -> &str {
    let mut begin = 0;
    if start {
        for g in s.graphemes(true) {
            if cluster_is_white_space(g) {
                begin += g.len();
            } else {
                break;
            }
        }
    }
    let mut stop = s.len();
    if end {
        for g in s[begin..].graphemes(true).rev() {
            if cluster_is_white_space(g) {
                stop -= g.len();
            } else {
                break;
            }
        }
    }
    &s[begin..stop]
}

/// `string.trim/2` — `string.trim(out, s)`: `s` with leading and
/// trailing whitespace removed (stdlib.md "Strings"). Whitespace is the
/// `White_Space` property pinned to Unicode 17.0.0 (the same contract
/// pin as segmentation); trim is grapheme-wise — a boundary cluster is
/// dropped only when it is entirely `White_Space` codepoints, so a
/// space carrying a combining mark stays. Always succeeds.
pub fn string_trim(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    unify_out(
        m,
        &args[0],
        Value::string(trim_bounds(&s, true, true).to_string()),
    )
}

/// `string.trim_start/2` — the one-sided form: leading whitespace only,
/// under `string.trim`'s rules.
pub fn string_trim_start(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    unify_out(
        m,
        &args[0],
        Value::string(trim_bounds(&s, true, false).to_string()),
    )
}

/// `string.trim_end/2` — the one-sided form: trailing whitespace only,
/// under `string.trim`'s rules.
pub fn string_trim_end(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    unify_out(
        m,
        &args[0],
        Value::string(trim_bounds(&s, false, true).to_string()),
    )
}

// ---- ADR-0028: the bytes operation family (stdlib.md "Bytes") ----
//
// Byte-indexed accessors (`bytes.length`/`concat`/`at`/`slice`) and the
// hex/base64 interchange encoding pairs (`bytes.hex.*`/`bytes.base64.*`).
// One failure convention, inherited (stdlib.md "Lists"): strict input slots
// throw `type_mismatch`, out slots unify, bounds violations fail the predicate —
// zero solutions, never a throw. The checked decodes are the one exception,
// carrying their outcome as a value (the ok/fail reading). All members are
// deterministic — one solution per ground input, no choicepoints. The
// encodings are hand-rolled against pinned tables — two table encodings are
// not a dependency (ADR-0028 consequences); hex is ADR-0027(6)'s canonical
// printer digit form without the `$`, base64 is RFC 4648 §4 basic with a
// strict canonical decode.

/// The strict bytes operand (the `string.concat` discipline over bytes):
/// materialize, deref, require bytes — `type_mismatch("bytes", received)`
/// on a wrong type, predicate failure when unresolved.
fn bytes_operand(m: &Machine, t: &Term) -> Result<Vec<u8>, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Bytes(b) => Ok(b.clone()),
        _ => Err(Flow::Throw(type_mismatch("bytes", v.type_name()))),
    }
}

/// The strict string operand — the decodes' carrier (the
/// `string.utf8.decode` split): malformed *content* is the checked case
/// the ok/fail reading exists for; a wrong type throws
/// `type_mismatch("string", received)`.
fn string_operand(m: &Machine, t: &Term) -> Result<String, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::String(s) => Ok(s.clone()),
        _ => Err(Flow::Throw(type_mismatch("string", v.type_name()))),
    }
}

/// `bytes.length/2` — the byte count (ADR-0028). Strict bytes input; the
/// out slot unifies.
pub fn bytes_length(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let b = match bytes_operand(m, &args[1]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    unify_out(m, &args[0], Value::int(b.len() as i64))
}

/// `bytes.concat/3` — concatenation, binary (the `string.concat` mirror):
/// both operands strict bytes; the out slot unifies. No `+` overload — the
/// operator set is fixed and numeric (ADR-0012). Byte-closed trivially; the
/// empty bytes value is the identity both ways.
pub fn bytes_concat(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let a = match bytes_operand(m, &args[1]) {
        Ok(a) => a,
        Err(f) => return f,
    };
    let b = match bytes_operand(m, &args[2]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let mut out = a;
    out.extend_from_slice(&b);
    unify_out(m, &args[0], Value::bytes(out))
}

/// `bytes.at/3` — the 0-based byte as an int in [0, 255]: negative or ≥
/// length fails the predicate; a non-int index throws
/// `type_mismatch("number", received)` (the `list.at` bound discipline).
/// An int, not a 1-byte bytes value — the one escape hatch from opacity
/// composes with arithmetic directly (ADR-0028).
pub fn bytes_at(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let b = match bytes_operand(m, &args[1]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let iv = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Int(i) = &*iv.0 else {
        return Flow::Throw(type_mismatch("number", iv.type_name()));
    };
    match usize::try_from(*i) {
        Ok(k) if k < b.len() => unify_out(m, &args[0], Value::int(b[k] as i64)),
        _ => Flow::Fail,
    }
}

/// `bytes.slice/4` — the half-open `[start, end)` sub-sequence (the
/// `range.to` convention): bounds checked exactly — a negative bound, `end`
/// beyond the length, or `start > end` fails the predicate; `start = end` is the
/// empty bytes value. No clamping (ADR-0028: silent clamping is padding,
/// and padding hides intent). Non-int bounds throw the range-predicate bound
/// discipline's `type_mismatch("number", received)`.
pub fn bytes_slice(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let b = match bytes_operand(m, &args[1]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let mut bounds = [0i64; 2];
    for (slot, t) in bounds.iter_mut().zip([&args[2], &args[3]]) {
        let v = match materialize(&m.subst, t) {
            Some(v) => deref_value(&m.subst, &v),
            None => return Flow::Fail,
        };
        let ValueData::Int(i) = &*v.0 else {
            return Flow::Throw(type_mismatch("number", v.type_name()));
        };
        *slot = *i;
    }
    match (usize::try_from(bounds[0]), usize::try_from(bounds[1])) {
        (Ok(start), Ok(end)) if start <= end && end <= b.len() => {
            unify_out(m, &args[0], Value::bytes(b[start..end].to_vec()))
        }
        _ => Flow::Fail,
    }
}

/// Hex character → nibble; ASCII only, case-insensitive (the literal
/// lexer's acceptance). `_` is deliberately absent: separators are
/// authoring sugar in source syntax (ADR-0027), not a property of the
/// encoding.
fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Lowercase hex, two digits per byte — ADR-0027(6)'s canonical printer
/// digit form without the `$`.
fn hex_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(2 * b.len());
    for byte in b {
        s.push_str(&format!("{byte:02x}"));
    }
    s
}

/// Strict hex parse: even-length, hex digits only, `_` rejected (ADR-0028).
/// None on any violation; the empty string is the empty bytes.
fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let raw = s.as_bytes();
    if raw.len() % 2 != 0 {
        return None;
    }
    raw.chunks_exact(2)
        .map(|pair| Some(hex_val(pair[0])? << 4 | hex_val(pair[1])?))
        .collect()
}

/// RFC 4648 §4 basic alphabet — the browser/data-URL alphabet (#26's
/// interchange path).
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 character → its 6-bit value; alphabet members only (no
/// whitespace, no other leniency).
fn base64_val(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a') as u32 + 26),
        b'0'..=b'9' => Some((c - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// RFC 4648 §4 encode, `=`-padded (one pad char when one byte remains,
/// two when two). Canonical by construction; the empty input encodes to
/// the empty string.
pub(crate) fn base64_encode(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for chunk in b.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8)
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(BASE64_ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(BASE64_ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64_ALPHABET[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_ALPHABET[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// RFC 4648 §4 decode, strict canonical: length a multiple of 4, `=` only
/// as the final one-or-two characters, and non-canonical trailing bits
/// rejected (§3.5's zero-bit tolerance is a MAY — byte-exactness pins the
/// reject, so each accepted string decodes to exactly one bytes value).
/// The empty string decodes to the empty bytes. None on any violation.
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let raw = s.as_bytes();
    if raw.is_empty() {
        return Some(Vec::new());
    }
    if raw.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(raw.len() / 4 * 3);
    for (i, quad) in raw.chunks_exact(4).enumerate() {
        let last = i == raw.len() / 4 - 1;
        // `=` only in the terminal pad run of the final quantum; three or
        // four pad characters are ill-formed in any position.
        let pad = if last {
            quad.iter().rev().take_while(|&&c| c == b'=').count()
        } else {
            0
        };
        if pad > 2 || quad[..4 - pad].contains(&b'=') {
            return None;
        }
        match pad {
            0 => {
                let n = base64_val(quad[0])? << 18
                    | base64_val(quad[1])? << 12
                    | base64_val(quad[2])? << 6
                    | base64_val(quad[3])?;
                out.push((n >> 16) as u8);
                out.push((n >> 8) as u8);
                out.push(n as u8);
            }
            1 => {
                let v2 = base64_val(quad[2])?;
                // canonical: the two discarded low bits must be zero
                if v2 & 0b11 != 0 {
                    return None;
                }
                let n = base64_val(quad[0])? << 18 | base64_val(quad[1])? << 12 | v2 << 6;
                out.push((n >> 16) as u8);
                out.push((n >> 8) as u8);
            }
            2 => {
                let v1 = base64_val(quad[1])?;
                // canonical: the four discarded low bits must be zero
                if v1 & 0b1111 != 0 {
                    return None;
                }
                let n = base64_val(quad[0])? << 18 | v1 << 12;
                out.push((n >> 16) as u8);
            }
            _ => unreachable!("pad > 2 rejected above"),
        }
    }
    Some(out)
}

/// `bytes.hex.encode/2` — lowercase hex, no separators, no `$`
/// (ADR-0027(6)'s canonical printer digit form rendered as a value —
/// digests, logs, interchange). Always succeeds for bytes input; empty
/// bytes encode to the empty string. The trivial half of the hex pair.
pub fn bytes_hex_encode(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let b = match bytes_operand(m, &args[1]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    unify_out(m, &args[0], Value::string(hex_encode(&b)))
}

/// `bytes.hex.decode/2` — the checked parse: `ok(bytes)` for a valid
/// even-length hex string, case-insensitive (the literal lexer's
/// acceptance), `fail()` for odd length or a non-hex digit; the empty
/// string is `ok($)`. A non-string input throws
/// `type_mismatch("string", received)` — malformed *content* is the
/// checked case the ok/fail reading exists for (the `string.utf8.decode`
/// split).
pub fn bytes_hex_decode(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let out = match hex_decode(&s) {
        Some(b) => ok_value(Value::bytes(b)),
        None => fail_value(),
    };
    unify_out(m, &args[0], out)
}

/// `bytes.base64.encode/2` — RFC 4648 §4 basic alphabet, `=`-padded (the
/// browser/data-URL alphabet, #26's interchange path). Always succeeds;
/// empty bytes encode to the empty string. The trivial half of the
/// base64 pair.
pub fn bytes_base64_encode(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let b = match bytes_operand(m, &args[1]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    unify_out(m, &args[0], Value::string(base64_encode(&b)))
}

/// `bytes.base64.decode/2` — the checked parse: `ok(bytes)` for valid
/// canonical base64, `fail()` otherwise; strict — no whitespace, unpadded
/// input rejected, non-canonical trailing bits rejected (so each accepted
/// string decodes to exactly one bytes value). The empty string is
/// `ok($)`. A non-string input throws `type_mismatch("string", received)`.
pub fn bytes_base64_decode(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let out = match base64_decode(&s) {
        Some(b) => ok_value(Value::bytes(b)),
        None => fail_value(),
    };
    unify_out(m, &args[0], out)
}

// ---- stdlib.md "Bitmaps" (ADR-0075): the bitmap entity vocabulary ----
//
// A bitmap is an attrs-only entity (the `pattern` shape): bitmap.size
// ([int, int]), bitmap.encoding (an enum case box), bitmap.data (the packed
// bytes). The family reads attr values through the task's read checkout
// (`m.view` — the db.datom discipline); the attr entities and the encoding
// cases are glossary entries, so their ids ride the db.ident records (the
// runtime Ids::resolve pattern) and a session without the glossary has no
// bitmap vocabulary — the throw names the missing entry. Discipline: bounds
// violations fail the predicate (the bytes.at convention); content
// violations throw type_mismatch — renderers tolerate malformed data
// (compositor-side), but readers must not mis-decode and mutators cannot
// build valid bytes from an invalid entity.

/// Resolve one family-vocabulary entity (a bitmap or sound attr, encoding
/// case, or predicate) through the db.ident records.
fn glossary_ident(m: &Machine, name: &str) -> Result<uuid::Uuid, Flow> {
    m.view
        .entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string()))
        .first()
        .copied()
        .ok_or_else(|| Flow::Throw(does_not_exist(name, 0)))
}

/// The encoding case box's contract: (case head id, bits per pixel). A
/// 0-item box whose head is a declared case; anything else is a
/// `bitmap.encoding` mismatch.
fn bitmap_encoding_of(m: &Machine, v: &Value) -> Result<(uuid::Uuid, usize), Flow> {
    let mono1 = glossary_ident(m, "bitmap.encoding.mono1")?;
    let rgba8 = glossary_ident(m, "bitmap.encoding.rgba8")?;
    let theme2 = glossary_ident(m, "bitmap.encoding.theme2")?;
    let (id, items) = match &*v.0 {
        ValueData::Box { id, items } => (*id, items),
        _ => return Err(Flow::Throw(type_mismatch("bitmap.encoding", v.type_name()))),
    };
    if !items.is_empty() {
        return Err(Flow::Throw(type_mismatch("bitmap.encoding", "box")));
    }
    match id {
        h if h == mono1 => Ok((h, 1)),
        h if h == theme2 => Ok((h, 2)),
        h if h == rgba8 => Ok((h, 32)),
        _ => Err(Flow::Throw(type_mismatch("bitmap.encoding", "box"))),
    }
}

/// The `[width, height]` dims value — the punned `bitmap.size(w, h)` box
/// (ADR-0131's attr+shape pun; the canonical spelling) or the legacy 2-item
/// int list the bare-attr data may still hold. Non-negative ints; the
/// machine stays permissive on the read — strictness is `type.check`'s.
fn bitmap_dims(m: &Machine, v: &Value) -> Result<(usize, usize), Flow> {
    let (id, items) = match &*v.0 {
        ValueData::Box { id, items } => (*id, items),
        _ => return Err(Flow::Throw(type_mismatch("bitmap.size", v.type_name()))),
    };
    let pun = glossary_ident(m, "bitmap.size")?;
    if id != crate::idents::LIST && id != pun {
        return Err(Flow::Throw(type_mismatch("bitmap.size", "box")));
    }
    if items.len() != 2 {
        return Err(Flow::Throw(type_mismatch("bitmap.size", "box")));
    }
    let mut dims = [0i64; 2];
    for (slot, item) in dims.iter_mut().zip(items.iter()) {
        match &*item.0 {
            ValueData::Int(i) => *slot = *i,
            _ => return Err(Flow::Throw(type_mismatch("int", item.type_name()))),
        }
    }
    match (usize::try_from(dims[0]), usize::try_from(dims[1])) {
        (Ok(w), Ok(h)) => Ok((w, h)),
        _ => Err(Flow::Throw(type_mismatch("non-negative int", "int"))),
    }
}

/// Row stride in bytes: whole-byte padding, MSB-first (the `pattern`
/// packing, ADR-0075 decision 2).
fn bitmap_stride(w: usize, bpp: usize) -> usize {
    (w * bpp + 7) / 8
}

/// The bitmap entity's parts: (width, height, encoding case, data). Absent
/// attrs fail (not a bitmap here); a wrong-typed attr value or a data length
/// violating the packing invariant throws.
fn bitmap_parts(m: &Machine, bmp: uuid::Uuid) -> Result<(usize, usize, uuid::Uuid, Vec<u8>), Flow> {
    let size_id = glossary_ident(m, "bitmap.size")?;
    let enc_id = glossary_ident(m, "bitmap.encoding")?;
    let data_id = glossary_ident(m, "bitmap.data")?;
    let (Some(size_v), Some(enc_v), Some(data_v)) = (
        m.view.attr_values(bmp, size_id).into_iter().next(),
        m.view.attr_values(bmp, enc_id).into_iter().next(),
        m.view.attr_values(bmp, data_id).into_iter().next(),
    ) else {
        return Err(Flow::Fail);
    };
    let (w, h) = bitmap_dims(m, &size_v)?;
    let (case, bpp) = bitmap_encoding_of(m, &enc_v)?;
    let data = match &*data_v.0 {
        ValueData::Bytes(b) => b.clone(),
        _ => return Err(Flow::Throw(type_mismatch("bytes", data_v.type_name()))),
    };
    let expected = bitmap_stride(w, bpp) * h;
    if data.len() != expected {
        return Err(Flow::Throw(type_mismatch(
            &format!("bitmap.data of length {expected}"),
            &format!("bytes of length {}", data.len()),
        )));
    }
    Ok((w, h, case, data))
}

/// The strict bitmap operand — a 0-item box naming the entity (the
/// entity-reference reading; a box with items is not an entity ref).
fn bitmap_entity_operand(m: &Machine, t: &Term) -> Result<uuid::Uuid, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Box { id, items } if items.is_empty() => Ok(*id),
        _ => Err(Flow::Throw(type_mismatch("bitmap", v.type_name()))),
    }
}

/// A strict int input slot (the bytes.at discipline: non-int throws
/// `type_mismatch("number", received)`; an unbound slot fails).
fn bitmap_int_operand(m: &Machine, t: &Term) -> Result<i64, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Int(i) => Ok(*i),
        _ => Err(Flow::Throw(type_mismatch("number", v.type_name()))),
    }
}

/// The rgba8 pixel value slot: a 4-item int list, each channel a byte.
fn bitmap_channels_operand(m: &Machine, t: &Term) -> Result<[u8; 4], Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    let (id, items) = match &*v.0 {
        ValueData::Box { id, items } => (*id, items),
        _ => return Err(Flow::Throw(type_mismatch("[r, g, b, a]", v.type_name()))),
    };
    if id != crate::idents::LIST || items.len() != 4 {
        return Err(Flow::Throw(type_mismatch("[r, g, b, a]", "box")));
    }
    let mut px = [0u8; 4];
    for (slot, item) in px.iter_mut().zip(items.iter()) {
        match &*item.0 {
            ValueData::Int(i) if (0..=255).contains(i) => *slot = *i as u8,
            ValueData::Int(_) => return Err(Flow::Throw(type_mismatch("0-255", "int"))),
            _ => return Err(Flow::Throw(type_mismatch("int", item.type_name()))),
        }
    }
    Ok(px)
}

/// `bitmap.of/4` — the authoring gate (ADR-0075 decision 2):
/// `bitmap.of(out, size, encoding, data)` unifies out with data iff the
/// triple satisfies the packing invariant — the validation gate a write
/// site runs before asserting bitmap.data (with `_` in the slot it reads
/// as a pure check; a non-matching out fails the predicate, so the gate
/// composes with unification). Malformed slots and a length violation
/// throw `db.error.type_mismatch`.
pub fn bitmap_of(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let size_v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let enc_v = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let data = match bytes_operand(m, &args[3]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let (w, h) = match bitmap_dims(m, &size_v) {
        Ok(dims) => dims,
        Err(f) => return f,
    };
    let (_, bpp) = match bitmap_encoding_of(m, &enc_v) {
        Ok(enc) => enc,
        Err(f) => return f,
    };
    let expected = bitmap_stride(w, bpp) * h;
    if data.len() != expected {
        return Flow::Throw(type_mismatch(
            &format!("bitmap.data of length {expected}"),
            &format!("bytes of length {}", data.len()),
        ));
    }
    unify_out(m, &args[0], Value::bytes(data))
}

/// `bitmap.get/4` — the pixel value: `bitmap.get(v, bmp, x, y)`. Coordinates
/// are 0-based, x right / y down from the top-left (the UI orientation). The
/// pixel unit per encoding: mono1 the int 0 or 1 (bit 1 = ink); rgba8 the
/// `[r, g, b, a]` channel list in data's own units (bytes, straight alpha).
/// Negative or out-of-bounds coordinates fail the predicate; malformed
/// entity content throws.
pub fn bitmap_get(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let bmp = match bitmap_entity_operand(m, &args[1]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let x = match bitmap_int_operand(m, &args[2]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let y = match bitmap_int_operand(m, &args[3]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let (w, h, case, data) = match bitmap_parts(m, bmp) {
        Ok(parts) => parts,
        Err(f) => return f,
    };
    if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
        return Flow::Fail;
    }
    let (x, y) = (x as usize, y as usize);
    let mono1 = match glossary_ident(m, "bitmap.encoding.mono1") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let theme2 = match glossary_ident(m, "bitmap.encoding.theme2") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let pixel = if case == mono1 {
        let stride = bitmap_stride(w, 1);
        let bit = (data[y * stride + x / 8] >> (7 - x % 8)) & 1;
        Value::int(bit as i64)
    } else if case == theme2 {
        let stride = bitmap_stride(w, 2);
        let cell = (data[y * stride + x / 4] >> (6 - 2 * (x % 4))) & 0b11;
        Value::int(cell as i64)
    } else {
        let o = 4 * (y * w + x);
        Value::list(vec![
            Value::int(data[o] as i64),
            Value::int(data[o + 1] as i64),
            Value::int(data[o + 2] as i64),
            Value::int(data[o + 3] as i64),
        ])
    };
    unify_out(m, &args[0], pixel)
}

/// `bitmap.put/6` — the pure value-level paint (ADR-0075 decision 8's
/// amendment): `bitmap.put(out, size, encoding, data, pixels, v)` unifies
/// out with data re-packed with every pixel in pixels set to v — the fold a
/// segment-stroke command rides, so a multi-pixel batch never hand-packs
/// byte arithmetic. Pixels are `[x, y]` int pairs; any out-of-bounds pixel
/// fails the predicate (the veto discipline — a line between in-bounds
/// endpoints stays in bounds, and the veto is the editor's decline);
/// malformed inputs throw; an empty list unifies out with data unchanged.
pub fn bitmap_put(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let size_v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let enc_v = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let data = match bytes_operand(m, &args[3]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let (w, h) = match bitmap_dims(m, &size_v) {
        Ok(dims) => dims,
        Err(f) => return f,
    };
    let (case, _bpp) = match bitmap_encoding_of(m, &enc_v) {
        Ok(enc) => enc,
        Err(f) => return f,
    };
    let pixels = match list_items(m, &args[4]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let mono1 = match glossary_ident(m, "bitmap.encoding.mono1") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let theme2 = match glossary_ident(m, "bitmap.encoding.theme2") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let mut out = data;
    if case == mono1 {
        let v = match bitmap_int_operand(m, &args[5]) {
            Ok(0) => 0u8,
            Ok(1) => 1,
            Ok(_) => return Flow::Throw(type_mismatch("0 or 1", "int")),
            Err(f) => return f,
        };
        let stride = bitmap_stride(w, 1);
        for pixel in pixels.iter() {
            let (x, y) = match bitmap_pixel_of(m, pixel) {
                Ok(p) => p,
                Err(f) => return f,
            };
            if x >= w || y >= h {
                return Flow::Fail;
            }
            let bi = y * stride + x / 8;
            let mask = 1u8 << (7 - x % 8);
            out[bi] = if v == 1 {
                out[bi] | mask
            } else {
                out[bi] & !mask
            };
        }
    } else if case == theme2 {
        let v = match bitmap_int_operand(m, &args[5]) {
            Ok(i) if (0..=3).contains(&i) => i as u8,
            Ok(_) => return Flow::Throw(type_mismatch("0-3", "int")),
            Err(f) => return f,
        };
        let stride = bitmap_stride(w, 2);
        for pixel in pixels.iter() {
            let (x, y) = match bitmap_pixel_of(m, pixel) {
                Ok(p) => p,
                Err(f) => return f,
            };
            if x >= w || y >= h {
                return Flow::Fail;
            }
            let bi = y * stride + x / 4;
            let shift = 6 - 2 * (x % 4);
            let mask = 0b11u8 << shift;
            out[bi] = (out[bi] & !mask) | (v << shift);
        }
    } else {
        let channels = match bitmap_channels_operand(m, &args[5]) {
            Ok(px) => px,
            Err(f) => return f,
        };
        let stride = bitmap_stride(w, 32);
        for pixel in pixels.iter() {
            let (x, y) = match bitmap_pixel_of(m, pixel) {
                Ok(p) => p,
                Err(f) => return f,
            };
            if x >= w || y >= h {
                return Flow::Fail;
            }
            let o = y * stride + x * 4;
            out[o..o + 4].copy_from_slice(&channels);
        }
    }
    unify_out(m, &args[0], Value::bytes(out))
}

/// One `[x, y]` pixel pair — ints, non-negative (bounds are checked against
/// the dims by the caller).
/// The pixel's cell address: a `bitmap.position(x, y)` box (ADR-0119) —
/// the bitmap plane's integer position value; a bare `[x, y]` pair is a
/// type mismatch naming the box.
fn bitmap_pixel_of(m: &Machine, pixel: &Value) -> Result<(usize, usize), Flow> {
    let (id, items) = match &*pixel.0 {
        ValueData::Box { id, items } => (*id, items),
        _ => {
            return Err(Flow::Throw(type_mismatch(
                "bitmap.position(x, y)",
                pixel.type_name(),
            )));
        }
    };
    let position = glossary_ident(m, "bitmap.position")?;
    if id != position || items.len() != 2 {
        return Err(Flow::Throw(type_mismatch("bitmap.position(x, y)", "box")));
    }
    let mut xy = [0i64; 2];
    for (slot, item) in xy.iter_mut().zip(items.iter()) {
        match &*item.0 {
            ValueData::Int(i) => *slot = *i,
            _ => return Err(Flow::Throw(type_mismatch("int", item.type_name()))),
        }
    }
    match (usize::try_from(xy[0]), usize::try_from(xy[1])) {
        (Ok(x), Ok(y)) => Ok((x, y)),
        _ => Err(Flow::Throw(type_mismatch("non-negative int", "int"))),
    }
}

/// `bitmap.set/5` — the pure update: `bitmap.set(out, bmp, x, y, v)` unifies
/// out with bmp's data re-packed with the pixel at (x, y) set to v — values
/// are immutable, nothing writes; the caller asserts the new bytes (the
/// editor's paint command). Out-of-bounds coordinates fail the predicate —
/// the editor's off-canvas moves decline as empty batches (ADR-0059's no-op
/// suppression); a wrong-shape or out-of-range value throws.
pub fn bitmap_set(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let bmp = match bitmap_entity_operand(m, &args[1]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let x = match bitmap_int_operand(m, &args[2]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let y = match bitmap_int_operand(m, &args[3]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let (w, h, case, data) = match bitmap_parts(m, bmp) {
        Ok(parts) => parts,
        Err(f) => return f,
    };
    if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
        return Flow::Fail;
    }
    let (x, y, w) = (x as usize, y as usize, w as usize);
    let mono1 = match glossary_ident(m, "bitmap.encoding.mono1") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let theme2 = match glossary_ident(m, "bitmap.encoding.theme2") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let mut out = data;
    if case == mono1 {
        let v = match bitmap_int_operand(m, &args[4]) {
            Ok(0) => 0u8,
            Ok(1) => 1,
            Ok(_) => return Flow::Throw(type_mismatch("0 or 1", "int")),
            Err(f) => return f,
        };
        let bi = y * bitmap_stride(w, 1) + x / 8;
        let mask = 1u8 << (7 - x % 8);
        out[bi] = if v == 1 {
            out[bi] | mask
        } else {
            out[bi] & !mask
        };
    } else if case == theme2 {
        let v = match bitmap_int_operand(m, &args[4]) {
            Ok(i) if (0..=3).contains(&i) => i as u8,
            Ok(_) => return Flow::Throw(type_mismatch("0-3", "int")),
            Err(f) => return f,
        };
        let bi = y * bitmap_stride(w, 2) + x / 4;
        let shift = 6 - 2 * (x % 4);
        let mask = 0b11u8 << shift;
        out[bi] = (out[bi] & !mask) | (v << shift);
    } else {
        let channels = match bitmap_channels_operand(m, &args[4]) {
            Ok(px) => px,
            Err(f) => return f,
        };
        let o = 4 * (y * w + x);
        out[o..o + 4].copy_from_slice(&channels);
    }
    unify_out(m, &args[0], Value::bytes(out))
}

/// `bitmap.fill/4` — the uniform-fill constructor (ADR-0128 decision 1):
/// `bitmap.fill(out, size, encoding, v)` unifies out with the packed bytes
/// of a size × encoding bitmap every pixel of which is v — the creation
/// story: a blank or filled bitmap derived from a size and a fill value,
/// no hand-written bytes (the stride arithmetic is out-of-language by
/// ADR-0075 decision 5's ruling, so the constructor is a builtin, not a
/// glossary composition over the bytes vocabulary). The bytes are built to
/// exactly stride × height — the packing invariant by construction, the
/// check `bitmap.of` runs one fill cannot fail — and every in-bounds pixel
/// reads v while every pad bit reads 0 (mono1's row tail byte carries only
/// the row's width bits), so get/put round-trips preserve a fill exactly.
/// The value slot is per encoding (mono1 the int 0 or 1, rgba8 the
/// `[r, g, b, a]` channel list); malformed inputs throw
/// `db.error.type_mismatch` — a constructor has no absence to decline.
pub fn bitmap_fill(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let size_v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let enc_v = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let (w, h) = match bitmap_dims(m, &size_v) {
        Ok(dims) => dims,
        Err(f) => return f,
    };
    let (case, bpp) = match bitmap_encoding_of(m, &enc_v) {
        Ok(enc) => enc,
        Err(f) => return f,
    };
    let stride = bitmap_stride(w, bpp);
    let total = match stride.checked_mul(h) {
        Some(n) => n,
        None => {
            return Flow::Throw(type_mismatch(
                "a bitmap.size the packing can express",
                "int",
            ));
        }
    };
    let mono1 = match glossary_ident(m, "bitmap.encoding.mono1") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let theme2 = match glossary_ident(m, "bitmap.encoding.theme2") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let data = if case == mono1 {
        let v = match bitmap_int_operand(m, &args[3]) {
            Ok(0) => 0u8,
            Ok(1) => 1,
            Ok(_) => return Flow::Throw(type_mismatch("0 or 1", "int")),
            Err(f) => return f,
        };
        // One uniform row, then h copies: the full bytes ride the fill
        // value, the tail byte only the row's width bits (pad bits read 0).
        let full = w / 8;
        let rem = w % 8;
        let mut row = vec![if v == 1 { 0xFF } else { 0x00 }; full];
        if rem > 0 {
            row.push(if v == 1 { 0xFFu8 << (8 - rem) } else { 0x00 });
        }
        let mut out = Vec::with_capacity(total);
        for _ in 0..h {
            out.extend_from_slice(&row);
        }
        out
    } else if case == theme2 {
        let v = match bitmap_int_operand(m, &args[3]) {
            Ok(i) if (0..=3).contains(&i) => i as u8,
            Ok(_) => return Flow::Throw(type_mismatch("0-3", "int")),
            Err(f) => return f,
        };
        // One uniform row, then h copies: four cells per full byte, the
        // tail byte only the row's width cells (pad bits read 0).
        let full = w / 4;
        let rem = w % 4;
        let fill = v | (v << 2) | (v << 4) | (v << 6);
        let mut row = vec![fill; full];
        if rem > 0 {
            let mut tail = 0u8;
            for j in 0..rem {
                tail |= v << (6 - 2 * j);
            }
            row.push(tail);
        }
        let mut out = Vec::with_capacity(total);
        for _ in 0..h {
            out.extend_from_slice(&row);
        }
        out
    } else {
        let channels = match bitmap_channels_operand(m, &args[3]) {
            Ok(px) => px,
            Err(f) => return f,
        };
        let pixels = match (w as u64).checked_mul(h as u64) {
            Some(n) if n <= total as u64 / 4 => n as usize,
            _ => {
                return Flow::Throw(type_mismatch(
                    "a bitmap.size the packing can express",
                    "int",
                ));
            }
        };
        let mut out = Vec::with_capacity(pixels * 4);
        for _ in 0..pixels {
            out.extend_from_slice(&channels);
        }
        out
    };
    unify_out(m, &args[0], Value::bytes(data))
}

// The blit family (ADR-0128 decisions 3-4): CopyBits as value-level
// predicates over two raw triples — `bitmap.blit` (srcCopy, each
// encoding's landed paint semantic: mono1 the bit replace, rgba8
// source-over), and the mono1-only bit-op siblings `.or`/`.xor`/`.bic`
// (srcOr/srcXor/srcBic, QuickDraw's exact four 1-bit transfer modes).

/// The transfer modes: copy (d ← s), or (d ← d ∨ s), xor (d ← d ⊕ s),
/// bic (d ← d ∧ ¬s — the eraser). rgba8 blits are copy-only (source-over);
/// the bit ops are mono1's.
#[derive(Clone, Copy, PartialEq)]
enum BlitMode {
    Copy,
    Or,
    Xor,
    Bic,
}

/// One `bitmap.position(x, y)` cell — any ints, negatives included: the
/// blit's region corners and destination origin are geometry, and clipping
/// owns the bounds (the `bitmap_pixel_of` non-negative reading is the
/// put-path's veto discipline, not the blit's).
fn bitmap_point_operand(m: &Machine, t: &Term) -> Result<(i64, i64), Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    let (id, items) = match &*v.0 {
        ValueData::Box { id, items } => (*id, items),
        _ => {
            return Err(Flow::Throw(type_mismatch(
                "bitmap.position(x, y)",
                v.type_name(),
            )));
        }
    };
    let position = glossary_ident(m, "bitmap.position")?;
    if id != position || items.len() != 2 {
        return Err(Flow::Throw(type_mismatch("bitmap.position(x, y)", "box")));
    }
    let mut xy = [0i64; 2];
    for (slot, item) in xy.iter_mut().zip(items.iter()) {
        match &*item.0 {
            ValueData::Int(i) => *slot = *i,
            _ => return Err(Flow::Throw(type_mismatch("int", item.type_name()))),
        }
    }
    Ok((xy[0], xy[1]))
}

// ---- the pattern family (ADR-0216): the 1bpp square-mask bit vocabulary ----

/// The pattern entity's parts: (side, packed data). Absent attrs fail (not a
/// pattern here); malformed content — a non-square/zero size, non-bytes data,
/// or a length violating stride × side — throws.
fn pattern_parts(m: &Machine, pat: uuid::Uuid) -> Result<(usize, Vec<u8>), Flow> {
    let size_id = glossary_ident(m, "pattern.size")?;
    let data_id = glossary_ident(m, "pattern.data")?;
    let (Some(size_v), Some(data_v)) = (
        m.view.attr_values(pat, size_id).into_iter().next(),
        m.view.attr_values(pat, data_id).into_iter().next(),
    ) else {
        return Err(Flow::Fail);
    };
    let (w, h) = bitmap_dims(m, &size_v)?;
    if w == 0 || w != h {
        return Err(Flow::Throw(type_mismatch(
            "square positive pattern.size",
            &format!("{w}×{h}"),
        )));
    }
    let data = match &*data_v.0 {
        ValueData::Bytes(b) => b.clone(),
        _ => {
            return Err(Flow::Throw(type_mismatch("bytes", data_v.type_name())));
        }
    };
    let expected = (w + 7) / 8 * w;
    if data.len() != expected {
        return Err(Flow::Throw(type_mismatch(
            &format!("pattern.data of length {expected}"),
            &format!("bytes of length {}", data.len()),
        )));
    }
    Ok((w, data))
}

/// The strict pattern operand — a 0-item box naming the entity.
fn pattern_entity_operand(m: &Machine, t: &Term) -> Result<uuid::Uuid, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Box { id, items } if items.is_empty() => Ok(*id),
        _ => Err(Flow::Throw(type_mismatch("pattern", v.type_name()))),
    }
}

/// `pattern.get/4` — the mask bit: `pattern.get(bit, p, x, y)`. Coordinates
/// are 0-based tile pixels, x right / y down from the top-left; the bit is
/// the int 0 or 1. Negative or out-of-bounds coordinates fail; malformed
/// entity content throws.
pub fn pattern_get(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let pat = match pattern_entity_operand(m, &args[1]) {
        Ok(p) => p,
        Err(f) => return f,
    };
    let x = match bitmap_int_operand(m, &args[2]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let y = match bitmap_int_operand(m, &args[3]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let (n, data) = match pattern_parts(m, pat) {
        Ok(parts) => parts,
        Err(f) => return f,
    };
    if x < 0 || y < 0 || x >= n as i64 || y >= n as i64 {
        return Flow::Fail;
    }
    let (x, y) = (x as usize, y as usize);
    let stride = (n + 7) / 8;
    let bit = (data[y * stride + x / 8] >> (7 - x % 8)) & 1;
    unify_out(m, &args[0], Value::int(bit as i64))
}

/// `pattern.set/5` — the pure update: `pattern.set(out, p, x, y, bit)`
/// unifies out with p's data re-packed with the bit at (x, y) set to 0 or 1
/// — values are immutable, nothing writes; the caller asserts the new bytes.
/// Out-of-bounds coordinates fail; a wrong-shape or out-of-range bit throws.
pub fn pattern_set(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let pat = match pattern_entity_operand(m, &args[1]) {
        Ok(p) => p,
        Err(f) => return f,
    };
    let x = match bitmap_int_operand(m, &args[2]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let y = match bitmap_int_operand(m, &args[3]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let (n, mut out) = match pattern_parts(m, pat) {
        Ok(parts) => parts,
        Err(f) => return f,
    };
    if x < 0 || y < 0 || x >= n as i64 || y >= n as i64 {
        return Flow::Fail;
    }
    let v = match bitmap_int_operand(m, &args[4]) {
        Ok(0) => 0u8,
        Ok(1) => 1,
        Ok(_) => return Flow::Throw(type_mismatch("0 or 1", "int")),
        Err(f) => return f,
    };
    let (x, y) = (x as usize, y as usize);
    let stride = (n + 7) / 8;
    let bi = y * stride + x / 8;
    let mask = 1u8 << (7 - x % 8);
    out[bi] = if v == 1 {
        out[bi] | mask
    } else {
        out[bi] & !mask
    };
    unify_out(m, &args[0], Value::bytes(out))
}

/// `pattern.fill/3` — the uniform-fill constructor: `pattern.fill(out, size,
/// bit)` unifies out with the packed bytes of a square size × size pattern
/// every bit of which is 0 or 1. Malformed inputs throw `type_mismatch` — a
/// constructor has no absence to decline.
pub fn pattern_fill(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let size_v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let (w, h) = match bitmap_dims(m, &size_v) {
        Ok(dims) => dims,
        Err(f) => return f,
    };
    if w == 0 || w != h {
        return Flow::Throw(type_mismatch(
            "square positive pattern.size",
            &format!("{w}×{h}"),
        ));
    }
    let v = match bitmap_int_operand(m, &args[2]) {
        Ok(0) => 0u8,
        Ok(1) => 1,
        Ok(_) => return Flow::Throw(type_mismatch("0 or 1", "int")),
        Err(f) => return f,
    };
    let stride = (w + 7) / 8;
    let full = w / 8;
    let rem = w % 8;
    let mut row = vec![if v == 1 { 0xFF } else { 0x00 }; full];
    if rem > 0 {
        row.push(if v == 1 { 0xFFu8 << (8 - rem) } else { 0x00 });
    }
    assert_eq!(row.len(), stride);
    let mut out = Vec::with_capacity(stride * w);
    for _ in 0..w {
        out.extend_from_slice(&row);
    }
    unify_out(m, &args[0], Value::bytes(out))
}

/// The blit family's shared walk: parse the two triples (the `bitmap.of`
/// packing invariant checked on both — readers must not mis-decode), clip
/// the source region to source bounds, the placement to destination
/// bounds, and copy the surviving rectangle per mode (ADR-0128 decision
/// 3). A degenerate region or a fully out-of-bounds region/placement is a
/// no-op — out unifies with the destination bytes unchanged, never a
/// failure (blit clips; `bitmap.put`'s veto stands for the pixel-list
/// path).
fn bitmap_blit_run(m: &mut Machine, args: &[Term], mode: BlitMode) -> Flow {
    let ssize_v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let senc_v = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let sdata = match bytes_operand(m, &args[3]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let dsize_v = match materialize(&m.subst, &args[4]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let mut ddata = match bytes_operand(m, &args[5]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let (sw, sh) = match bitmap_dims(m, &ssize_v) {
        Ok(dims) => dims,
        Err(f) => return f,
    };
    let (dw, dh) = match bitmap_dims(m, &dsize_v) {
        Ok(dims) => dims,
        Err(f) => return f,
    };
    let (case, bpp) = match bitmap_encoding_of(m, &senc_v) {
        Ok(enc) => enc,
        Err(f) => return f,
    };
    let mono1 = match glossary_ident(m, "bitmap.encoding.mono1") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let rgba8 = match glossary_ident(m, "bitmap.encoding.rgba8") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let theme2 = match glossary_ident(m, "bitmap.encoding.theme2") {
        Ok(id) => id,
        Err(f) => return f,
    };
    if mode != BlitMode::Copy && case != mono1 {
        return Flow::Throw(type_mismatch(
            "bitmap.encoding.mono1",
            if case == rgba8 {
                "bitmap.encoding.rgba8"
            } else if case == theme2 {
                "bitmap.encoding.theme2"
            } else {
                "bitmap.encoding"
            },
        ));
    }
    let sstride = bitmap_stride(sw, bpp);
    let dstride = bitmap_stride(dw, bpp);
    let (s_len, d_len) = match (sstride.checked_mul(sh), dstride.checked_mul(dh)) {
        (Some(s), Some(d)) => (s, d),
        _ => {
            return Flow::Throw(type_mismatch(
                "a bitmap.size the packing can express",
                "int",
            ));
        }
    };
    if sdata.len() != s_len {
        return Flow::Throw(type_mismatch(
            &format!("bitmap.data of length {s_len}"),
            &format!("bytes of length {}", sdata.len()),
        ));
    }
    if ddata.len() != d_len {
        return Flow::Throw(type_mismatch(
            &format!("bitmap.data of length {d_len}"),
            &format!("bytes of length {}", ddata.len()),
        ));
    }
    let (fx, fy) = match bitmap_point_operand(m, &args[6]) {
        Ok(p) => p,
        Err(f) => return f,
    };
    let (tx, ty) = match bitmap_point_operand(m, &args[7]) {
        Ok(p) => p,
        Err(f) => return f,
    };
    let (dstx, dsty) = match bitmap_point_operand(m, &args[8]) {
        Ok(p) => p,
        Err(f) => return f,
    };
    // Degenerate region: nothing to copy. The geometry rides i128 — corner
    // and origin slots are unconstrained ints, and the clip arithmetic must
    // throw on nothing (the bounds do the constraining).
    let (fx, fy, tx, ty, dstx, dsty) = (
        fx as i128,
        fy as i128,
        tx as i128,
        ty as i128,
        dstx as i128,
        dsty as i128,
    );
    if fx >= tx || fy >= ty {
        return unify_out(m, &args[0], Value::bytes(ddata));
    }
    // Clip the source region to the source bounds.
    let (sw_i, sh_i) = (sw as i128, sh as i128);
    let sx0 = fx.max(0);
    let sy0 = fy.max(0);
    let sx1 = tx.min(sw_i);
    let sy1 = ty.min(sh_i);
    if sx0 >= sx1 || sy0 >= sy1 {
        return unify_out(m, &args[0], Value::bytes(ddata));
    }
    // The placement: destination origin + the clipped region's offset into
    // the (pre-clip) source region — then clip to the destination bounds.
    let dx0 = dstx + (sx0 - fx);
    let dy0 = dsty + (sy0 - fy);
    let cx0 = dx0.max(0);
    let cy0 = dy0.max(0);
    let cx1 = (dx0 + (sx1 - sx0)).min(dw as i128);
    let cy1 = (dy0 + (sy1 - sy0)).min(dh as i128);
    if cx0 >= cx1 || cy0 >= cy1 {
        return unify_out(m, &args[0], Value::bytes(ddata));
    }
    // Clipped to both bounds, the loop bounds are plain in-bounds cells.
    let (cx0, cy0, cx1, cy1) = (cx0 as i64, cy0 as i64, cx1 as i64, cy1 as i64);
    let (dx0, dy0, sx0, sy0) = (dx0 as i64, dy0 as i64, sx0 as i64, sy0 as i64);
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            // The source pixel the destination cell maps to: the placement
            // keeps the region's interior correspondence fixed.
            let sxp = sx0 + (x - dx0);
            let syp = sy0 + (y - dy0);
            if case == mono1 {
                let (sxu, syu) = (sxp as usize, syp as usize);
                let (xu, yu) = (x as usize, y as usize);
                let bit = (sdata[syu * sstride + sxu / 8] >> (7 - sxu % 8)) & 1;
                let di = yu * dstride + xu / 8;
                let mask = 1u8 << (7 - xu % 8);
                ddata[di] = match mode {
                    // copy: d ← s (paper writes too — the plain replace)
                    BlitMode::Copy => {
                        if bit == 1 {
                            ddata[di] | mask
                        } else {
                            ddata[di] & !mask
                        }
                    }
                    // or/xor/bic: the source ink writes, paper leaves d
                    BlitMode::Or if bit == 1 => ddata[di] | mask,
                    BlitMode::Xor if bit == 1 => ddata[di] ^ mask,
                    BlitMode::Bic if bit == 1 => ddata[di] & !mask,
                    _ => ddata[di],
                };
            } else if case == theme2 {
                // The 2-bit sibling of the mono1 replace: the slot index
                // byte-copies with clipping, background included.
                let (sxu, syu) = (sxp as usize, syp as usize);
                let (xu, yu) = (x as usize, y as usize);
                let cell = (sdata[syu * sstride + sxu / 4] >> (6 - 2 * (sxu % 4))) & 0b11;
                let di = yu * dstride + xu / 4;
                let shift = 6 - 2 * (xu % 4);
                let mask = 0b11u8 << shift;
                ddata[di] = (ddata[di] & !mask) | (cell << shift);
            } else if mode == BlitMode::Copy {
                let so = (syp as usize * sw + sxp as usize) * 4;
                let doo = (y as usize * dw + x as usize) * 4;
                if mode == BlitMode::Copy {
                    // Source-over, the compositor's paint convention —
                    // byte-identical arithmetic (the same
                    // raster::source_over the rasterizer paints with).
                    let color = crate::render::scene::Rgba::new(
                        sdata[so],
                        sdata[so + 1],
                        sdata[so + 2],
                        sdata[so + 3] as f64 / 255.0,
                    );
                    let dst = [ddata[doo], ddata[doo + 1], ddata[doo + 2], ddata[doo + 3]];
                    ddata[doo..doo + 4]
                        .copy_from_slice(&crate::render::raster::source_over(dst, color));
                }
            }
        }
    }
    unify_out(m, &args[0], Value::bytes(ddata))
}

/// `bitmap.blit/9` — the plain CopyBits (ADR-0128 decision 4): mono1 the
/// bit replace (d ← s), rgba8 source-over. See [`bitmap_blit_run`].
pub fn bitmap_blit(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    bitmap_blit_run(m, args, BlitMode::Copy)
}

/// `bitmap.blit.or/9` — srcOr (d ← d ∨ s); mono1 only. See [`bitmap_blit_run`].
pub fn bitmap_blit_or(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    bitmap_blit_run(m, args, BlitMode::Or)
}

/// `bitmap.blit.xor/9` — srcXor (d ← d ⊕ s); mono1 only. See [`bitmap_blit_run`].
pub fn bitmap_blit_xor(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    bitmap_blit_run(m, args, BlitMode::Xor)
}

/// `bitmap.blit.bic/9` — srcBic (d ← d ∧ ¬s, the eraser); mono1 only. See
/// [`bitmap_blit_run`].
pub fn bitmap_blit_bic(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    bitmap_blit_run(m, args, BlitMode::Bic)
}

// ---- stdlib.md "Sounds" (ADR-0173): the sound entity vocabulary ----
//
// A sound is an attrs-only entity (the `bitmap` shape one medium over):
// sound.frames, sound.channels, sound.sample_rate (ints), sound.encoding
// (an enum case box), sound.data (the headerless interleaved samples). The
// family reads attr values through the task's read checkout (`m.view` — the
// db.datom discipline); the attr entities and encoding cases are glossary
// entries, so their ids ride the db.ident records and a session without the
// glossary has no sound vocabulary — the throw names the missing entry.
// Discipline: entity reads fail on absence (not a sound here); content
// violations throw type_mismatch — the player tolerates malformed data
// (a malformed sound plays silence, never a crash), but readers must not
// mis-decode.

/// One encoding case's packing contract: bytes per sample and the silence
/// sample's byte pattern (little-endian where the case is multi-byte).
#[derive(Clone, Copy)]
enum SoundKind {
    /// One unsigned byte per sample; silence 0x80 (the classic Mac/Sound
    /// Designer format).
    Pcm8U,
    /// Signed 16-bit little-endian; silence 0x0000.
    Pcm16Le,
}

struct SoundEncoding {
    kind: SoundKind,
}

impl SoundEncoding {
    fn bytes_per_sample(&self) -> usize {
        match self.kind {
            SoundKind::Pcm8U => 1,
            SoundKind::Pcm16Le => 2,
        }
    }

    fn silence(&self) -> [u8; 2] {
        match self.kind {
            SoundKind::Pcm8U => [0x80, 0x80],
            SoundKind::Pcm16Le => [0x00, 0x00],
        }
    }

    /// One sample at `offset` bytes, normalized to [-1.0, 1.0] with silence
    /// at 0.0 — the display read's unit (encoding-independent, so the
    /// waveform geometry stays free of encoding arithmetic).
    fn sample(&self, data: &[u8], offset: usize) -> f64 {
        match self.kind {
            SoundKind::Pcm8U => (data[offset] as f64 - 128.0) / 128.0,
            SoundKind::Pcm16Le => {
                let raw = i16::from_le_bytes([data[offset], data[offset + 1]]);
                raw as f64 / 32768.0
            }
        }
    }
}

/// The encoding case's contract: a 0-item box whose head is a declared case
/// (`sound.encoding.pcm8u` or `.pcm16le`). Anything else is a
/// `sound.encoding` mismatch.
fn sound_encoding_of(m: &Machine, v: &Value) -> Result<SoundEncoding, Flow> {
    let pcm8u = glossary_ident(m, "sound.encoding.pcm8u")?;
    let pcm16le = glossary_ident(m, "sound.encoding.pcm16le")?;
    let (id, items) = match &*v.0 {
        ValueData::Box { id, items } => (*id, items),
        _ => return Err(Flow::Throw(type_mismatch("sound.encoding", v.type_name()))),
    };
    if !items.is_empty() {
        return Err(Flow::Throw(type_mismatch("sound.encoding", "box")));
    }
    if id == pcm8u {
        Ok(SoundEncoding {
            kind: SoundKind::Pcm8U,
        })
    } else if id == pcm16le {
        Ok(SoundEncoding {
            kind: SoundKind::Pcm16Le,
        })
    } else {
        Err(Flow::Throw(type_mismatch("sound.encoding", "box")))
    }
}

/// The format triple's domain rules and the exact-length invariant:
/// frames ≥ 0, channels ≥ 1, sample rate ≥ 1 Hz, and data exactly
/// frames × channels × bytes-per-sample (frame-major, channel-minor — the
/// rgba8 per-pixel byte sequence one level up). Malformed slots throw; a
/// constructor has no absence to decline.
fn sound_check(
    frames: i64,
    channels: i64,
    rate: i64,
    enc: &SoundEncoding,
    len: usize,
) -> Result<(), Flow> {
    if frames < 0 {
        return Err(Flow::Throw(type_mismatch("non-negative int", "int")));
    }
    if channels < 1 {
        return Err(Flow::Throw(type_mismatch("positive int", "int")));
    }
    if rate < 1 {
        return Err(Flow::Throw(type_mismatch("positive int", "int")));
    }
    let Some(expected) = frames
        .checked_mul(channels)
        .and_then(|n| n.checked_mul(enc.bytes_per_sample() as i64))
    else {
        return Err(Flow::Throw(type_mismatch(
            "sound.data of a representable length",
            "int counts",
        )));
    };
    if len as i64 != expected {
        return Err(Flow::Throw(type_mismatch(
            &format!("sound.data of length {expected}"),
            &format!("bytes of length {len}"),
        )));
    }
    Ok(())
}

/// The sound entity's parts: (frames, channels, sample rate, encoding, data).
/// Absent attrs fail (not a sound here); a wrong-typed attr value, a count
/// out of domain, or a data length violating the invariant throws.
fn sound_parts(
    m: &Machine,
    snd: uuid::Uuid,
) -> Result<(usize, usize, i64, SoundEncoding, Vec<u8>), Flow> {
    let frames_id = glossary_ident(m, "sound.frames")?;
    let channels_id = glossary_ident(m, "sound.channels")?;
    let rate_id = glossary_ident(m, "sound.sample_rate")?;
    let enc_id = glossary_ident(m, "sound.encoding")?;
    let data_id = glossary_ident(m, "sound.data")?;
    let (Some(frames_v), Some(channels_v), Some(rate_v), Some(enc_v), Some(data_v)) = (
        m.view.attr_values(snd, frames_id).into_iter().next(),
        m.view.attr_values(snd, channels_id).into_iter().next(),
        m.view.attr_values(snd, rate_id).into_iter().next(),
        m.view.attr_values(snd, enc_id).into_iter().next(),
        m.view.attr_values(snd, data_id).into_iter().next(),
    ) else {
        return Err(Flow::Fail);
    };
    let count = |v: &Value| -> Result<i64, Flow> {
        match &*v.0 {
            ValueData::Int(i) => Ok(*i),
            _ => Err(Flow::Throw(type_mismatch("int", v.type_name()))),
        }
    };
    let frames = count(&frames_v)?;
    let channels = count(&channels_v)?;
    let rate = count(&rate_v)?;
    let enc = sound_encoding_of(m, &enc_v)?;
    let data = match &*data_v.0 {
        ValueData::Bytes(b) => b.clone(),
        _ => return Err(Flow::Throw(type_mismatch("bytes", data_v.type_name()))),
    };
    sound_check(frames, channels, rate, &enc, data.len())?;
    Ok((frames as usize, channels as usize, rate, enc, data))
}

/// `sound.of/6` — the authoring gate (ADR-0173):
/// `sound.of(out, frames, channels, sample_rate, encoding, data)` unifies
/// out with data iff the format slots satisfy the packing invariant — the
/// validation gate a write site runs before asserting sound.data (with `_`
/// in the slot it reads as a pure check; a non-matching out fails the
/// predicate, so the gate composes with unification). Malformed slots and a
/// length violation throw `db.error.type_mismatch`.
pub fn sound_of(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let enc_v = match materialize(&m.subst, &args[4]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let data = match bytes_operand(m, &args[5]) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let frames = match bitmap_int_operand(m, &args[1]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let channels = match bitmap_int_operand(m, &args[2]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let rate = match bitmap_int_operand(m, &args[3]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let enc = match sound_encoding_of(m, &enc_v) {
        Ok(e) => e,
        Err(f) => return f,
    };
    if let Err(f) = sound_check(frames, channels, rate, &enc, data.len()) {
        return f;
    }
    unify_out(m, &args[0], Value::bytes(data))
}

/// `sound.silence/4` — the silence constructor (the `bitmap.fill`
/// sibling): `sound.silence(out, frames, channels, encoding)` binds out to
/// the packed bytes of a silent sound of that shape. Silence is the
/// encoding's own silence sample — 0x80 for pcm8u, 0x0000 for pcm16le —
/// never zero bytes, so a silent pcm8u sound is not a full-scale DC offset.
/// Malformed slots throw; the length invariant holds by construction.
pub fn sound_silence(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let enc_v = match materialize(&m.subst, &args[3]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let frames = match bitmap_int_operand(m, &args[1]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let channels = match bitmap_int_operand(m, &args[2]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let enc = match sound_encoding_of(m, &enc_v) {
        Ok(e) => e,
        Err(f) => return f,
    };
    if frames < 0 {
        return Flow::Throw(type_mismatch("non-negative int", "int"));
    }
    if channels < 1 {
        return Flow::Throw(type_mismatch("positive int", "int"));
    }
    let Some(len) = frames
        .checked_mul(channels)
        .and_then(|n| n.checked_mul(enc.bytes_per_sample() as i64))
    else {
        return Flow::Throw(type_mismatch(
            "sound.data of a representable length",
            "int counts",
        ));
    };
    // A constructor allocates; cap the request rather than trust the caller.
    if len > 64 * 1024 * 1024 {
        return Flow::Throw(type_mismatch(
            "sound.data of length at most 67108864",
            "int counts",
        ));
    }
    let sil = enc.silence();
    let bps = enc.bytes_per_sample();
    let mut bytes = Vec::with_capacity(len as usize);
    for i in 0..len as usize {
        bytes.push(sil[i % bps]);
    }
    unify_out(m, &args[0], Value::bytes(bytes))
}

/// `sound.envelope/3` — the waveform read (ADR-0173): per-column min/max
/// pairs over the sound entity, normalized to [-1.0, 1.0] with silence at
/// 0.0. Column c covers the frame range [floor(c·frames/columns),
/// floor((c+1)·frames/columns)); an empty range reads [0.0, 0.0], so a
/// short sound over many columns degrades to the baseline rather than
/// failing. Multichannel samples fold into one column's extremes. A display
/// read, not a mixer: it decodes to floats and never rewrites bytes.
pub fn sound_envelope(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let snd = match bitmap_entity_operand(m, &args[2]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let columns = match bitmap_int_operand(m, &args[1]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    if columns < 1 {
        return Flow::Throw(type_mismatch("positive int", "int"));
    }
    let (frames, channels, _rate, enc, data) = match sound_parts(m, snd) {
        Ok(parts) => parts,
        Err(f) => return f,
    };
    let columns = columns as u128;
    let frames = frames as u128;
    let bps = enc.bytes_per_sample();
    let mut out = Vec::with_capacity(columns as usize);
    for c in 0..columns {
        let start = (c * frames) / columns;
        let end = ((c + 1) * frames) / columns;
        let mut lo = 0.0f64;
        let mut hi = 0.0f64;
        if end > start {
            let mut first = true;
            for f in start..end {
                for ch in 0..channels {
                    let offset = ((f as usize * channels + ch) * bps) as usize;
                    let v = enc.sample(&data, offset);
                    if first {
                        lo = v;
                        hi = v;
                        first = false;
                    } else {
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                }
            }
        }
        out.push(Value::list(vec![Value::float(lo), Value::float(hi)]));
    }
    unify_out(m, &args[0], Value::list(out))
}

/// A sound entity ref slot: a 0-item box naming the entity (the
/// entity-reference reading).
fn sound_ref_operand(m: &Machine, t: &Term) -> Result<uuid::Uuid, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Box { id, items } if items.is_empty() => Ok(*id),
        _ => Err(Flow::Throw(type_mismatch("sound", v.type_name()))),
    }
}

/// A play gain slot: a finite, non-negative number (int or float).
fn sound_gain_operand(m: &Machine, t: &Term) -> Result<f64, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    let g = match &*v.0 {
        ValueData::Int(i) => *i as f64,
        ValueData::Float(f) => *f,
        _ => return Err(Flow::Throw(type_mismatch("number", v.type_name()))),
    };
    if !g.is_finite() || g < 0.0 {
        return Err(Flow::Throw(type_mismatch(
            "non-negative finite number",
            "number",
        )));
    }
    Ok(g)
}

fn sound_play_send(m: &mut Machine, snd: uuid::Uuid, gain: Option<f64>) -> Flow {
    let mut items = vec![Value::box_(snd, Vec::new())];
    if let Some(g) = gain {
        items.push(Value::float(g));
    }
    m.send(Value::box_(crate::idents::id("sound.play"), items))
}

/// `sound.play/1` — the play effect (ADR-0174): `sound.play(snd)` sends
/// `sound.play(snd)` through the receiver chain at gain 1. The native root
/// handler enqueues the play for the host's audio seam; a provided handler
/// shadows it innermost-first (the deterministic-test mechanism — the play
/// trace is sound's test surface, since audio has no pixels). Effects
/// answer synchronously, so playback is fire-and-forget, and nothing is
/// appended to the message log: replay, catch-up, and reconnect stay silent
/// by construction. A non-sound value throws `db.error.type_mismatch`.
pub fn sound_play1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let snd = match sound_ref_operand(m, &args[0]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    sound_play_send(m, snd, None)
}

/// `sound.play/2` — the play effect with a gain multiplier:
/// `sound.play(snd, gain)`. Gain ≥ 0, resolved at play time (the screen's
/// volume/mute resolve even later, at the host boundary); a malformed gain
/// throws, a non-sound value throws.
pub fn sound_play2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let snd = match sound_ref_operand(m, &args[0]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let gain = match sound_gain_operand(m, &args[1]) {
        Ok(g) => g,
        Err(f) => return f,
    };
    sound_play_send(m, snd, Some(gain))
}

/// A scheduled play's frame time: the absolute owner-clock frame the voice
/// starts at (ADR-0183's clock — integer frames at the song's rate).
fn sound_at_operand(m: &Machine, t: &Term) -> Result<i64, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Int(i) => Ok(*i),
        _ => Err(Flow::Throw(type_mismatch("int", v.type_name()))),
    }
}

/// A voice slot: the machine-minted 0-item box (`sound.stop(voice)`).
fn sound_voice_operand(m: &Machine, t: &Term) -> Result<uuid::Uuid, Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    match &*v.0 {
        ValueData::Box { id, items } if items.is_empty() => Ok(*id),
        _ => Err(Flow::Throw(type_mismatch("voice", v.type_name()))),
    }
}

/// `sound.schedule/3` — the tracked play effect without an explicit gain:
/// `sound.schedule(voice, snd, at)` sends through the receiver chain; the
/// native root handler mints the voice, enqueues the play with its absolute
/// owner-clock frame, and binds the voice into the outputs-first slot (the
/// `uuid.now` binding shape). A provided handler shadows it innermost-first,
/// so the play trace is the test surface. A non-sound target or a non-int
/// frame throws.
pub fn sound_schedule1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let snd = match sound_ref_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let at = match sound_at_operand(m, &args[2]) {
        Ok(a) => a,
        Err(f) => return f,
    };
    m.send(Value::box_(
        crate::idents::id("sound.schedule"),
        vec![out, Value::box_(snd, Vec::new()), Value::int(at)],
    ))
}

/// `sound.schedule/4` — the tracked play with a gain: `sound.schedule(voice,
/// snd, at, gain)`; gain ≥ 0 and finite, the `sound.play` rule.
pub fn sound_schedule2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let out = match materialize(&m.subst, &args[0]) {
        Some(v) => v,
        None => return Flow::Fail,
    };
    let snd = match sound_ref_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let at = match sound_at_operand(m, &args[2]) {
        Ok(a) => a,
        Err(f) => return f,
    };
    let gain = match sound_gain_operand(m, &args[3]) {
        Ok(g) => g,
        Err(f) => return f,
    };
    m.send(Value::box_(
        crate::idents::id("sound.schedule"),
        vec![
            out,
            Value::box_(snd, Vec::new()),
            Value::int(at),
            Value::float(gain),
        ],
    ))
}

/// `sound.stop/1` — stop one tracked voice: `sound.stop(voice)` sends through
/// the receiver chain; the native root handler enqueues the cancel, and the
/// owner's registry stops the node — a scheduled voice that has not started
/// never sounds (ADR-0183 decision 10). A non-voice value throws.
pub fn sound_stop1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let voice = match sound_voice_operand(m, &args[0]) {
        Ok(v) => v,
        Err(f) => return f,
    };
    m.send(Value::box_(
        crate::idents::id("sound.stop"),
        vec![Value::box_(voice, Vec::new())],
    ))
}

// ---- stdlib.md "Songs" (ADR-0184): the cue list's authoring gate ----
//
// A song is an attrs-only entity one medium up from a sound (ADR-0184):
// song.rate (frames per second, the timeline's own clock), song.frames (its
// length in frames), and song.events (an ordered list of
// song.event(sound, at, gain) boxes). The gate validates a candidate event
// list against the shape and the timeline invariants; the scheduler
// (song.plan) and the list helpers are DB-resident clauses, so this is the
// only song vocabulary that needs the engine — it must read a *referenced*
// entity (each event's sound) through the sound reader and throw with the
// family's wording.

/// `song.of/4` — the authoring gate (ADR-0184):
/// `song.of(out, rate, frames, events)` unifies out with events iff the
/// timeline slots satisfy the cue list's invariants: rate and frames are
/// positive ints; every event is a `song.event(snd, at, gain)` whose sound
/// is a sound (the full reader, payload invariant included), whose offset
/// lies in `[0, frames)`, and whose gain is finite and non-negative; and
/// the offsets are in non-decreasing order. The gate **rejects** rather
/// than sorts: a cue list is a timeline, and an out-of-order list is a
/// construction error the list helpers exist to prevent (sorting silently
/// would make a write's undo disagree with what the author typed). A
/// non-matching out fails the predicate, so `_` in the out slot reads as a
/// pure check; every domain violation throws `db.error.type_mismatch`.
pub fn song_of(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let rate = match bitmap_int_operand(m, &args[1]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let frames = match bitmap_int_operand(m, &args[2]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    if rate < 1 || frames < 1 {
        return Flow::Throw(type_mismatch("positive int", "int"));
    }
    let events = match materialize(&m.subst, &args[3]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let items = match &*events.0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => items.clone(),
        _ => return Flow::Throw(type_mismatch("list of song.event", events.type_name())),
    };
    let event_head = match glossary_ident(m, "song.event") {
        Ok(h) => h,
        Err(f) => return f,
    };
    let mut last: Option<i64> = None;
    for item in &items {
        let value = deref_value(&m.subst, item);
        let (head, parts) = match value.resolve_box() {
            Ok(v) => v,
            Err(_) => return Flow::Throw(type_mismatch("song.event", value.type_name())),
        };
        if head != event_head || parts.len() != 3 {
            return Flow::Throw(type_mismatch("song.event", value.type_name()));
        }
        let sound = match parts[0].resolve_box() {
            Ok((sound, rest)) if rest.is_empty() => sound,
            _ => return Flow::Throw(type_mismatch("sound", parts[0].type_name())),
        };
        // The sound reader's absence is "not a sound here" -- for a gate
        // that is a domain violation, so it throws where the reader fails.
        if let Err(f) = sound_parts(m, sound) {
            return match f {
                Flow::Fail => Flow::Throw(type_mismatch("sound", "entity")),
                other => other,
            };
        }
        let at = match &*deref_value(&m.subst, &parts[1]).0 {
            ValueData::Int(i) => *i,
            _ => return Flow::Throw(type_mismatch("int", parts[1].type_name())),
        };
        if at < 0 || at >= frames {
            return Flow::Throw(type_mismatch("song.event at in [0, frames)", "int"));
        }
        let gain = match &*deref_value(&m.subst, &parts[2]).0 {
            ValueData::Int(i) => *i as f64,
            ValueData::Float(f) => *f,
            _ => return Flow::Throw(type_mismatch("number", parts[2].type_name())),
        };
        if !gain.is_finite() || gain < 0.0 {
            return Flow::Throw(type_mismatch("non-negative finite number", "number"));
        }
        if last.is_some_and(|prev| at < prev) {
            return Flow::Throw(type_mismatch(
                "song.event in non-decreasing at order",
                "song.event",
            ));
        }
        last = Some(at);
    }
    unify_out(m, &args[0], events)
}

// ---- stdlib.md "Parsing" (#43): the span value, the parser-value ----
// ---- combinators, and parse.run ----
//
// A parser value is an ordinary immutable box — `parser(clause_value)` —
// wrapping a clause with the `[rest, out]::` signature: given the
// unconsumed input string it binds out to `ok([value, rest'])` on success
// or `fail(db.error.parse(span, expected))` on failure (glossary `parser`,
// db.shape([clause()])). Parsers are deterministic — at most one solution
// per input — and parse failure is a VALUE, never a throw (the ok/fail
// result reading; the fail/throw split of ADR-0011 keeps throwing for
// abortive escapes).
//
// The combinators are engine-side (see the HEAD_NAMES note for why #57
// blocks the glossary-clause route): each one constructs a parser box
// wrapping an engine-materialized clause whose body orchestrates the other
// public builtins (`parse.run`, `span.of`, the bytes family for the
// byte-exact literal match, `=` unification). Nothing here dispatches a
// hidden helper — the constructed bodies call exactly the documented
// surface, so a printed parser value shows its own orchestration, and a
// hand-written `parser(clause literal)` value works through the same
// `parse.run` contract.
//
// Box heads baked into constructed values (fail boxes, span boxes, the
// parser head itself) are the reserved vocabulary's pinned UUIDv5
// derivations (`idents::id`) — the same ids loader-compiled values carry
// (the loader resolves reserved names through `builtins::is_reserved`),
// so written and constructed values are equal, and `test.eq` in a glossary
// test compares them soundly. predicate_value's precedent.

/// A fresh named IR variable for a constructed clause. All vars a
/// constructed clause mentions are allocated at construction; every call
/// alpha-renames the whole clause tree (`call_clause`), so the ids stay
/// construction-local.
fn fresh_var(name: &str) -> Term {
    Term::Var {
        name: Some(name.to_string()),
        id: VarId::fresh(),
    }
}

fn call_predicate(head: &str, args: Vec<Term>) -> Predicate {
    Predicate::Call {
        head: head.to_string(),
        args,
    }
}

fn eq_predicate(a: Term, b: Term) -> Predicate {
    call_predicate("=", vec![a, b])
}

fn box_term(head: uuid::Uuid, items: Vec<Term>) -> Term {
    Term::Box { head, items }
}

fn list_term(items: Vec<Term>) -> Term {
    box_term(crate::idents::LIST, items)
}

/// `ok([a, b])` — the parser clause contract's success shape: the parsed
/// value paired with the remaining input.
fn ok_pair_term(a: Term, b: Term) -> Term {
    box_term(crate::idents::OK, vec![list_term(vec![a, b])])
}

/// `fail(db.error.parse(span, expected))` — the parser clause contract's
/// failure shape (the ok/fail result reading; db.error.parse is
/// db.shape([span(), string()])).
fn fail_parse_term(span: Term, expected: &str) -> Term {
    box_term(
        crate::idents::FAIL,
        vec![box_term(
            crate::idents::id("db.error.parse"),
            vec![span, Term::Str(expected.to_string())],
        )],
    )
}

/// Construct the parser value `parser(clause(params, predicates))` and unify it
/// into `out`. The clause materializes through `materialize` (the
/// predicate_value path — each body predicate becomes its call-box value), which is
/// exactly the value shape a written `[params]:: … end` literal compiles
/// to; the parser head is the reserved `parser` derivation, so written and
/// constructed parser values are one value form.
fn construct_parser(m: &mut Machine, out: &Term, params: Vec<Term>, body: Vec<Predicate>) -> Flow {
    // Engine-constructed parser clauses reference the documented surface by
    // name (span.of, list.append), now DB-resident glossary vocabulary:
    // seed their ident registrations so a bare session still renders the
    // surface by name and a loaded session resolves the derivation id back
    // to the glossary entity (Idents::register handles both).
    for head in ["span.of", "list.append"] {
        m.idents.register(head);
    }
    let clause = Term::Clause {
        head: None,
        params,
        body,
        capture_slots: Vec::new(),
        captures: Vec::new(),
    };
    let Some(clause_value) = materialize(&m.subst, &clause) else {
        // Unreachable: the constructed clauses carry no maps (the only
        // materialize-None route is a non-ground map key).
        return Flow::Fail;
    };
    unify_out(
        m,
        out,
        Value::box_(crate::idents::id("parser"), vec![clause_value]),
    )
}

/// The strict parser operand — the family's input discipline over the
/// parser slots: materialize, deref, and require the parser structure. A
/// parser value is a box (the list head excluded: a 1-item list is a list,
/// not a parser) whose single item is a clause value with exactly the two
/// `[rest, out]` parameters (glossary `parser`). Anything else throws
/// `type_mismatch("parser", received)` — a wrong type is a throw; parse
/// FAILURE is the ok/fail value the parser returns. Returns the parser
/// value (for embedding via `value_to_term`) and its wrapped clause
/// reconstructed to runnable IR (`stored_clause_body` — the loader-compile
/// read side, so hand-written parser values run exactly as constructed
/// ones).
fn parser_operand(m: &Machine, t: &Term) -> Result<(Value, Term), Flow> {
    let v = match materialize(&m.subst, t) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Err(Flow::Fail),
    };
    let (id, items) = match &*v.0 {
        ValueData::Box { id, items } => (*id, items),
        _ => return Err(Flow::Throw(type_mismatch("parser", v.type_name()))),
    };
    if id == crate::idents::LIST || items.len() != 1 {
        return Err(Flow::Throw(type_mismatch("parser", "box")));
    }
    // The wrapped clause must be the [rest, out] shape — checked here so a
    // non-clause item rejects as the parser slot's type_mismatch, not
    // stored_clause_body's internal "clause".
    if stored_clause_arity(&items[0]) != Some(2) {
        return Err(Flow::Throw(type_mismatch("parser", "box")));
    }
    let (params, body, capture_slots, captures) = match stored_clause_body(m, &items[0]) {
        Ok(ok) => ok,
        Err(v) => return Err(Flow::Throw(v)),
    };
    let clause = Term::Clause {
        head: None,
        params,
        body,
        capture_slots,
        captures,
    };
    Ok((v, clause))
}

/// `parse.run/3` — `parse.run(out, p, input)`: run parser `p` on `input`,
/// binding `out` per the parser clause contract (glossary `parse.run`) —
/// `ok([value, rest])` exposes the remainder. Whole-input parsing is the
/// idiom `parse.run` + check the remainder is empty; no separate
/// `parse.all` sugar this pass. The wrapped clause is reconstructed
/// (`stored_clause_body`) and invoked through `call_clause` — the
/// store-clause splice mechanism: rename, unify the `[rest, out]` params
/// against `[input, out]`, splice the body onto the deque. No choicepoint:
/// the parser contract is deterministic (at most one solution per input),
/// so backtracking into the call re-runs the body, which re-binds `out`
/// deterministically. A throw inside the clause propagates (ADR-0011) —
/// the combinator flow itself never throws.
pub fn parse_run(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    // Strict input slot (the unconsumed-input string).
    if let Err(f) = string_operand(m, &args[2]) {
        return f;
    }
    let (_, clause) = match parser_operand(m, &args[1]) {
        Ok(ok) => ok,
        Err(f) => return f,
    };
    m.call_clause(&clause, &[args[2].clone(), args[0].clone()])
}

/// `parser.succeed/2` — `parser.succeed(out, value)`: the trivial parser —
/// consumes nothing, yields `value` (glossary `parser.succeed`). The
/// constructed clause is `[rest, res]:: res = ok([value, rest])` — pure
/// unification, no engine work. `value` is captured as written: a variable
/// stays a variable, and each call's alpha-rename makes it a fresh slot,
/// so the parser stays deterministic per input.
pub fn parser_succeed(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let rest = fresh_var("rest");
    let res = fresh_var("res");
    let body = vec![eq_predicate(
        res.clone(),
        ok_pair_term(args[1].clone(), rest.clone()),
    )];
    construct_parser(m, &args[0], vec![rest, res], body)
}

/// `parser.fail/2` — `parser.fail(out, expected)`: the failing parser —
/// binds `out` to `fail(db.error.parse(span, expected))` at the current
/// offset (glossary `parser.fail`). The span is computed at run time by
/// `span.of` over the unconsumed input at offset 0, so the failure lands
/// where the parser ran — including the EOF position (`span.of` admits
/// offset 0 of the empty string). `expected` must be a string
/// (db.error.parse's shape slot; strict string operand).
pub fn parser_fail(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let expected = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let rest = fresh_var("rest");
    let res = fresh_var("res");
    let sp = fresh_var("sp");
    let body = vec![
        call_predicate("span.of", vec![sp.clone(), rest.clone(), Term::Int(0)]),
        eq_predicate(res.clone(), fail_parse_term(sp, &expected)),
    ];
    construct_parser(m, &args[0], vec![rest, res], body)
}

/// `parser.literal/2` — `parser.literal(out, s)`: the byte-exact prefix
/// match, yielding `s` (glossary `parser.literal`; byte-exact like string
/// equality). The constructed clause encodes both inputs' UTF-8 bytes
/// (the canonical encoding, ADR-0027's string literal precedent) and
/// matches a prefix with `bytes.slice` + `=`; the remainder decodes back
/// through `string.utf8.decode` — total here by construction, since a
/// matched prefix ends at a character boundary of valid UTF-8 and a suffix
/// at a boundary is valid UTF-8. A literal longer than the input fails the
/// prefix slice in the try block — the same fail-value path. Failure binds
/// `out` to `fail(db.error.parse(span, s))` at the match start: the
/// expected description is the literal string itself (what was expected).
/// The empty literal matches without consuming — `ok(["", rest])`, the
/// identity.
pub fn parser_literal(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let rest = fresh_var("rest");
    let res = fresh_var("res");
    let rb = fresh_var("rb");
    let sb = fresh_var("sb");
    let slen = fresh_var("slen");
    let rlen = fresh_var("rlen");
    let pre = fresh_var("pre");
    let post = fresh_var("post");
    let d = fresh_var("d");
    let rest1 = fresh_var("rest1");
    let sp = fresh_var("sp");
    let body = vec![
        call_predicate("string.utf8.encode", vec![rb.clone(), rest.clone()]),
        call_predicate("string.utf8.encode", vec![sb.clone(), Term::Str(s.clone())]),
        call_predicate("bytes.length", vec![slen.clone(), sb.clone()]),
        call_predicate("bytes.length", vec![rlen.clone(), rb.clone()]),
        Predicate::IfElse {
            try_predicates: vec![
                call_predicate(
                    "bytes.slice",
                    vec![pre.clone(), rb.clone(), Term::Int(0), slen.clone()],
                ),
                eq_predicate(pre, sb),
            ],
            then_predicates: vec![
                call_predicate("bytes.slice", vec![post.clone(), rb, slen, rlen]),
                call_predicate("string.utf8.decode", vec![d.clone(), post]),
                // d = ok(rest1): the decode's ok(string) — a 1-item box, not
                // the parser contract's pair shape.
                eq_predicate(d, box_term(crate::idents::OK, vec![rest1.clone()])),
                eq_predicate(res.clone(), ok_pair_term(Term::Str(s.clone()), rest1)),
            ],
            else_predicates: vec![
                call_predicate("span.of", vec![sp.clone(), rest.clone(), Term::Int(0)]),
                eq_predicate(res.clone(), fail_parse_term(sp, &s)),
            ],
        },
    ];
    construct_parser(m, &args[0], vec![rest, res], body)
}

/// `parser.map/3` — `parser.map(out, p, f)`: run `p`, transform its parsed
/// value with the clause `f` (glossary `parser.map`) — the list.map
/// convention, output first: `f` is a two-parameter `[out2, value]::`
/// clause run with the parsed value in its value slot. `p`'s failure value
/// passes through unchanged — `f` runs only on success; a throw inside `f`
/// propagates; an `f` whose body has zero solutions fails the parse (the
/// predicate-failure reading); an `f` with any other parameter count fails the
/// predicate (the apply length-check reading).
///
/// `f`'s reconstructed IR (`collect_clause` — inline clause literal or a
/// variable bound to a stored clause value) is inlined into the constructed
/// clause at construction time: callables cannot ride through clause
/// materialization (a materialized clause value has no IR predicates to call —
/// the apply2 pin), so the combinator splices `f`'s renamed body directly —
/// the call_clause discipline: one rename map over params + body, the value
/// slot unified against the parsed value, the out slot flowing into the
/// result pair.
pub fn parser_map(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (p_value, _) = match parser_operand(m, &args[1]) {
        Ok(ok) => ok,
        Err(f) => return f,
    };
    let f_cc = match ClauseCall::prepare(m, &args[2]) {
        Ok(ok) => ok,
        Err(v) => return Flow::Throw(v),
    };
    let ClauseCall {
        params: f_params,
        body: f_body,
        captures: f_captures,
    } = f_cc;
    if f_params.len() != 2 {
        return Flow::Fail; // the [out2, value]:: function shape
    }
    if !f_captures.is_empty() {
        // A parser value is frozen data: its embedded clause body runs in a
        // later parse-run's subst, where the construct-time capture aliasing
        // would be detached (the parser serialization carries no capture
        // pairs — ADR-0033's v1 limit). Stored-clause functions (no
        // captures) work; capturing literals reject honestly.
        return Flow::Throw(type_mismatch("parser", "clause"));
    }
    let p_term = match value_to_term(&p_value) {
        Ok(t) => t,
        Err(v) => return Flow::Throw(v),
    };
    // Alpha-rename f's IR with one map (call_clause's discipline), alias
    // the value slot to the parsed value, and splice: the out slot flows
    // into the result pair.
    let mut renamed = HashMap::new();
    let f_params: Vec<Term> = f_params
        .iter()
        .map(|p| rename_term(&mut renamed, p))
        .collect();
    let f_body: Vec<Predicate> = f_body
        .iter()
        .map(|g| rename_predicate(&mut renamed, g))
        .collect();
    let rest = fresh_var("rest");
    let res = fresh_var("res");
    let r1 = fresh_var("r1");
    let v = fresh_var("v");
    let rest1 = fresh_var("rest1");
    let f_out = f_params[0].clone();
    let mut then_predicates = vec![eq_predicate(f_params[1].clone(), v.clone())];
    then_predicates.extend(f_body);
    then_predicates.push(eq_predicate(
        res.clone(),
        ok_pair_term(f_out, rest1.clone()),
    ));
    let body = vec![
        call_predicate("parse.run", vec![r1.clone(), p_term, rest.clone()]),
        Predicate::IfElse {
            try_predicates: vec![eq_predicate(r1.clone(), ok_pair_term(v, rest1.clone()))],
            then_predicates,
            // p's failure value passes through (already relative to this
            // parser's input — p ran on it); an unbound r1 (p's contract
            // violation: zero solutions) fails the parse outright.
            else_predicates: vec![Predicate::IfElse {
                try_predicates: vec![call_predicate("box", vec![r1.clone()])],
                then_predicates: vec![eq_predicate(res.clone(), r1)],
                else_predicates: vec![],
            }],
        },
    ];
    construct_parser(m, &args[0], vec![rest, res], body)
}

/// `parser.seq/3` — `parser.seq(out, a, b)`: run `a`, then `b` on a's
/// remainder, yielding `[a_value, b_value]` (glossary `parser.seq`).
/// Failure reports whichever parser failed: a's failure value passes
/// through when a fails; when b fails, its failure span is TRANSLATED by
/// the bytes a consumed (b ran on a's remainder — a suffix — so its offset
/// is suffix-relative), recomputing line/column against this parser's own
/// input. That is the bubbling-translation rule: every combinator level
/// translates its sub-failures by its own consumption, so a failure's span
/// is always relative to the outermost `parse.run` input (the text the
/// diagnostic points into). A sub-parser that violates its contract by
/// failing outright (zero solutions, no failure value) makes the whole
/// parse fail — the predicate-failure reading.
pub fn parser_seq(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (a_value, _) = match parser_operand(m, &args[1]) {
        Ok(ok) => ok,
        Err(f) => return f,
    };
    let (b_value, _) = match parser_operand(m, &args[2]) {
        Ok(ok) => ok,
        Err(f) => return f,
    };
    let a_term = match value_to_term(&a_value) {
        Ok(t) => t,
        Err(v) => return Flow::Throw(v),
    };
    let b_term = match value_to_term(&b_value) {
        Ok(t) => t,
        Err(v) => return Flow::Throw(v),
    };
    let rest = fresh_var("rest");
    let res = fresh_var("res");
    let r1 = fresh_var("r1");
    let va = fresh_var("va");
    let rest1 = fresh_var("rest1");
    let r2 = fresh_var("r2");
    let vb = fresh_var("vb");
    let rest2 = fresh_var("rest2");
    // b's failure translation: decompose fail(db.error.parse(span, expected))
    // (two box levels), add the consumed byte count to the offset, recompute
    // line/column against the seq parser's own input.
    let fid = fresh_var("fid");
    let perr = fresh_var("perr");
    let pid = fresh_var("pid");
    let fsp = fresh_var("fsp");
    let fexp = fresh_var("fexp");
    let sid = fresh_var("sid");
    let foff = fresh_var("foff");
    let fline = fresh_var("fline");
    let fcol = fresh_var("fcol");
    let wb = fresh_var("wb");
    let nw = fresh_var("nw");
    let sb = fresh_var("sb");
    let ns = fresh_var("ns");
    let delta = fresh_var("delta");
    let newoff = fresh_var("newoff");
    let newsp = fresh_var("newsp");
    let b_fail_translated = Predicate::IfElse {
        // Only a resolved failure value translates; a contract-violating
        // b (zero solutions, r2 unbound) fails the parse outright.
        try_predicates: vec![call_predicate("box", vec![r2.clone()])],
        then_predicates: vec![
            // Two decompositions: fail(perr) — one item — then
            // db.error.parse(span, expected) — two items.
            call_predicate("box", vec![r2.clone(), fid, list_term(vec![perr.clone()])]),
            call_predicate(
                "box",
                vec![perr, pid, list_term(vec![fsp.clone(), fexp.clone()])],
            ),
            call_predicate(
                "box",
                vec![fsp, sid, list_term(vec![foff.clone(), fline, fcol])],
            ),
            call_predicate("string.utf8.encode", vec![wb.clone(), rest.clone()]),
            call_predicate("bytes.length", vec![nw.clone(), wb]),
            call_predicate("string.utf8.encode", vec![sb.clone(), rest1.clone()]),
            call_predicate("bytes.length", vec![ns.clone(), sb]),
            call_predicate("-", vec![delta.clone(), nw, ns]),
            call_predicate("+", vec![newoff.clone(), foff, delta]),
            call_predicate("span.of", vec![newsp.clone(), rest.clone(), newoff]),
            eq_predicate(
                res.clone(),
                box_term(
                    crate::idents::FAIL,
                    vec![box_term(
                        crate::idents::id("db.error.parse"),
                        vec![newsp, fexp],
                    )],
                ),
            ),
        ],
        else_predicates: vec![],
    };
    let body = vec![
        call_predicate("parse.run", vec![r1.clone(), a_term, rest.clone()]),
        Predicate::IfElse {
            try_predicates: vec![eq_predicate(
                r1.clone(),
                ok_pair_term(va.clone(), rest1.clone()),
            )],
            then_predicates: vec![
                call_predicate("parse.run", vec![r2.clone(), b_term, rest1.clone()]),
                Predicate::IfElse {
                    try_predicates: vec![eq_predicate(
                        r2.clone(),
                        ok_pair_term(vb.clone(), rest2.clone()),
                    )],
                    then_predicates: vec![eq_predicate(
                        res.clone(),
                        ok_pair_term(list_term(vec![va, vb]), rest2),
                    )],
                    else_predicates: vec![b_fail_translated],
                },
            ],
            // a failed: its failure value is already relative to this
            // parser's input (a ran on it) — passthrough. A contract-
            // violating a (r1 unbound) fails the parse outright.
            else_predicates: vec![Predicate::IfElse {
                try_predicates: vec![call_predicate("box", vec![r1.clone()])],
                then_predicates: vec![eq_predicate(res.clone(), r1)],
                else_predicates: vec![],
            }],
        },
    ];
    construct_parser(m, &args[0], vec![rest, res], body)
}

/// `parser.alt/3` — `parser.alt(out, a, b)`: try `a`; if it fails, try `b`
/// on the original input (glossary `parser.alt`). Success passes the
/// winning parser's result through unchanged. On both failing, reports A's
/// error — the first branch's failure value; furthest-failure/expected-set
/// accumulation is deferred (stdlib.md "Parsing"). Both sub-parsers run on
/// this parser's own input, so their failure spans need no translation
/// (the bubbling-translation rule — see parser_seq). A sub-parser that
/// violates its contract by failing outright makes the whole parse fail.
pub fn parser_alt(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (a_value, _) = match parser_operand(m, &args[1]) {
        Ok(ok) => ok,
        Err(f) => return f,
    };
    let (b_value, _) = match parser_operand(m, &args[2]) {
        Ok(ok) => ok,
        Err(f) => return f,
    };
    let a_term = match value_to_term(&a_value) {
        Ok(t) => t,
        Err(v) => return Flow::Throw(v),
    };
    let b_term = match value_to_term(&b_value) {
        Ok(t) => t,
        Err(v) => return Flow::Throw(v),
    };
    let rest = fresh_var("rest");
    let res = fresh_var("res");
    let r1 = fresh_var("r1");
    let va = fresh_var("va");
    let rest_a = fresh_var("rest_a");
    let rb = fresh_var("rb");
    let vb = fresh_var("vb");
    let rest_b = fresh_var("rest_b");
    let body = vec![
        call_predicate("parse.run", vec![r1.clone(), a_term, rest.clone()]),
        Predicate::IfElse {
            try_predicates: vec![eq_predicate(r1.clone(), ok_pair_term(va, rest_a))],
            then_predicates: vec![eq_predicate(res.clone(), r1.clone())],
            else_predicates: vec![Predicate::IfElse {
                try_predicates: vec![
                    call_predicate("parse.run", vec![rb.clone(), b_term, rest.clone()]),
                    eq_predicate(rb.clone(), ok_pair_term(vb, rest_b)),
                ],
                then_predicates: vec![eq_predicate(res.clone(), rb)],
                else_predicates: vec![Predicate::IfElse {
                    // Both failed (or a violated its contract): report a's
                    // error when it is a value; an unbound r1 (a's contract
                    // violation) fails the parse outright.
                    try_predicates: vec![call_predicate("box", vec![r1.clone()])],
                    then_predicates: vec![eq_predicate(res.clone(), r1)],
                    else_predicates: vec![],
                }],
            }],
        },
    ];
    construct_parser(m, &args[0], vec![rest, res], body)
}

/// `parser.many/2` — `parser.many(out, p)`: zero or more `p` matches
/// collected into a list, stopping at `p`'s first failure (glossary
/// `parser.many`). The failure is many's STOP signal, not its result —
/// many succeeds with `ok([collected, rest])`. The progress guard: a `p`
/// success that consumed nothing binds `out` to
/// `fail(db.error.parse(span, "parser.many: no progress"))` at the stuck
/// offset — the non-termination guard. Recursion re-enters this builtin
/// (`parser.many(mp, p)` is a body predicate like any other — a clause body may
/// call any dispatchable head, builtins included), so each iteration
/// constructs a fresh parser and the loop terminates only through `p`'s
/// failure or the guard. Empty input: zero matches, `ok([[], ""])`.
pub fn parser_many(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (p_value, _) = match parser_operand(m, &args[1]) {
        Ok(ok) => ok,
        Err(f) => return f,
    };
    let p_term = match value_to_term(&p_value) {
        Ok(t) => t,
        Err(v) => return Flow::Throw(v),
    };
    let rest = fresh_var("rest");
    let res = fresh_var("res");
    let r1 = fresh_var("r1");
    let v = fresh_var("v");
    let rest1 = fresh_var("rest1");
    let sp = fresh_var("sp");
    let mp = fresh_var("mp");
    let r2 = fresh_var("r2");
    let vs = fresh_var("vs");
    let rest2 = fresh_var("rest2");
    let head1 = fresh_var("head1");
    let body = vec![Predicate::IfElse {
        try_predicates: vec![
            call_predicate("parse.run", vec![r1.clone(), p_term.clone(), rest.clone()]),
            eq_predicate(r1, ok_pair_term(v.clone(), rest1.clone())),
        ],
        then_predicates: vec![Predicate::IfElse {
            // Progress guard: p matched without consuming — the stuck
            // offset's span, the no-progress expected description.
            try_predicates: vec![eq_predicate(rest1.clone(), rest.clone())],
            then_predicates: vec![
                call_predicate("span.of", vec![sp.clone(), rest.clone(), Term::Int(0)]),
                eq_predicate(res.clone(), fail_parse_term(sp, "parser.many: no progress")),
            ],
            else_predicates: vec![
                // Recurse: a fresh many-parser over the same p, run on the
                // remainder, then cons this match onto its list.
                call_predicate("parser.many", vec![mp.clone(), p_term]),
                call_predicate("parse.run", vec![r2.clone(), mp, rest1]),
                eq_predicate(r2, ok_pair_term(vs.clone(), rest2.clone())),
                call_predicate("list.append", vec![head1.clone(), list_term(vec![v]), vs]),
                eq_predicate(res.clone(), ok_pair_term(head1, rest2)),
            ],
        }],
        else_predicates: vec![eq_predicate(
            res.clone(),
            ok_pair_term(list_term(vec![]), rest.clone()),
        )],
    }];
    construct_parser(m, &args[0], vec![rest, res], body)
}

// ---- The runtime type-check predicates (stdlib.md "Primitives") ----
//
// `int/1`, `string/1`, `map/1`, `box/1` — the predicate-form mirror of the
// declarative type expressions (database.md § Types): one entity, two
// readings (the range/ok overload precedent). `int(x)` succeeds iff x
// derefs to an int value; `box(x)` accepts any box regardless of shape,
// lists included (they are boxes — 0-item boxes too, uuid ambiguity and
// all, ADR-0019); `map(x)` accepts only map values, so lists fail it.
//
// Family convention (the `!=` precedent — a check that cannot decide is
// silent): never throws. A value of another type fails the predicate — these
// predicates are themselves the type checks the operation families throw
// `type_mismatch` with, so mismatch is the no answer, not an error — and
// an unresolved argument fails too: an unbound variable has no type to
// check yet, which makes the predicates order-sensitive (`int(x), x = 1`
// fails; `x = 1, int(x)` proceeds).
//
// `bytes/1` joined with ADR-0027's literal landing. The general
// walker over compound type expressions — schema refs, shapes, unions —
// stays with the planned `type.check(expr, value)` (database.md §
// Conformity); these predicates are its primitive-ref spellings.
/// `float.floor/2` — the greatest int ≤ f (ADR-0075's coordinate math: the
/// pixel editor divides a pointer position by the zoom and floors it). A
/// non-float input throws `type_mismatch("float", received)`; inf, nan, and
/// magnitudes that floor outside the int range throw (the int-overflow
/// discipline — a float that is not representable as an int has no floor
/// int to bind).
pub fn float_floor(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Float(f) = &*v.0 else {
        return Flow::Throw(type_mismatch("float", v.type_name()));
    };
    if !f.is_finite() {
        return Flow::Throw(type_mismatch("int-representable float", "float"));
    }
    let floored = f.floor();
    let lo = -(2u64.pow(63) as f64);
    let hi = 2u64.pow(63) as f64; // exclusive: i64::MAX + 1
    if floored < lo || floored >= hi {
        return Flow::Throw(type_mismatch("int-representable float", "float"));
    }
    unify_out(m, &args[0], Value::int(floored as i64))
}

// ---- The derived-vocabulary enablers (ADR-0197) ----
//
// Four small native capabilities that let policy predicates be written as
// glossary clauses: ground/type-name inspection, predicate arity
// introspection, byte-exact string find/slice, and bytes construction with
// scalar-int bitwise ops. Every member is deterministic and ordinary — no
// generator, no special form, no loader change.

/// `ground/1` — succeeds iff the argument has no unresolved variable leaf
/// anywhere (the `ground_probe` resolvedness contract: materialize, deref,
/// deep-resolve, check). A non-ground map key (the one materialize-None
/// route) fails the predicate. Never throws.
pub fn ground1(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(v) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail;
    };
    let d = deref_value(&m.subst, &v);
    let rv = resolve_value(&m.subst, &d);
    if resolved(&m.subst, &rv) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `value.type_name/2` — `value.type_name(out, value)`: binds out to the
/// runtime type name of value's dereferenced value (`Value::type_name()`):
/// int, float, string, bytes, box, map, or var for an unresolved variable.
/// A list reports box (lists are boxes); a nested variable does not change
/// a box's type name. The one materialize-None route fails; otherwise
/// always exactly one solution.
pub fn value_type_name(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(v) = materialize(&m.subst, &args[1]) else {
        return Flow::Fail;
    };
    let d = deref_value(&m.subst, &v);
    unify_out(m, &args[0], Value::string(d.type_name().to_string()))
}

/// `predicate.arity/2` — `predicate.arity(out, p)`: binds out to the visible
/// parameter count of the callable predicate p (captures are separate,
/// ADR-0033). Accepts an inline clause literal or a variable carrying a
/// clause value (the ClauseCall::prepare forms); anything else throws
/// `type_mismatch("predicate", received)` — a call box reports box, an
/// unbound variable var — so list.map/list.filter match the native
/// ClauseCall parity exactly. Deterministic.
pub fn predicate_arity(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let arity = match &args[1] {
        Term::Clause { params, .. } => params.len(),
        _ => {
            let Some(v) = materialize(&m.subst, &args[1]) else {
                return Flow::Fail;
            };
            let d = deref_value(&m.subst, &v);
            match &*d.0 {
                ValueData::Box { id, .. } if *id == crate::idents::CLAUSE => {
                    match stored_clause_body(m, &d) {
                        Ok((params, _body, _slots, _caps)) => params.len(),
                        Err(e) => return Flow::Throw(e),
                    }
                }
                _ => return Flow::Throw(type_mismatch("predicate", d.type_name())),
            }
        }
    };
    unify_out(m, &args[0], Value::int(arity as i64))
}

/// `string.find/3` and `string.find/4` — byte-exact substring search:
/// `string.find(out, s, needle)` is /4 with start 0; the /4 form binds out
/// to the byte offset of the first occurrence of needle in s at or after
/// byte offset start (left-to-right, byte-exact). Fails when absent, when
/// start is out of [0, len] or not a UTF-8 scalar boundary. The empty
/// needle is found at start. Strict string/needle and int start slots
/// throw type_mismatch (the family convention); bound violations fail.
pub fn string_find(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    string_find_at(m, args, false)
}

pub fn string_find4(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    string_find_at(m, args, true)
}

fn string_find_at(m: &mut Machine, args: &[Term], has_start: bool) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let needle = match string_operand(m, &args[2]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let start = if has_start {
        match int_operand(m, &args[3]) {
            Ok(i) => i,
            Err(f) => return f,
        }
    } else {
        0
    };
    if start < 0 {
        return Flow::Fail;
    }
    let start = start as usize;
    if start > s.len() || !s.is_char_boundary(start) {
        return Flow::Fail;
    }
    match s[start..].find(&needle) {
        Some(i) => unify_out(m, &args[0], Value::int((start + i) as i64)),
        None => Flow::Fail,
    }
}

/// `string.slice/4` — `string.slice(out, s, start, end)`: the half-open
/// byte range [start, end) as a string. Strict string s and int bounds
/// (non-int throws type_mismatch("number", received)); a negative bound,
/// start > end, end beyond the byte length, or either bound inside a UTF-8
/// scalar (a non-character boundary) fails the predicate — zero solutions,
/// never a throw. start = end at a boundary is the empty string.
pub fn string_slice(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let start = match int_operand(m, &args[2]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    let end = match int_operand(m, &args[3]) {
        Ok(i) => i,
        Err(f) => return f,
    };
    match (usize::try_from(start), usize::try_from(end)) {
        (Ok(a), Ok(b))
            if a <= b && b <= s.len() && s.is_char_boundary(a) && s.is_char_boundary(b) =>
        {
            unify_out(m, &args[0], Value::string(s[a..b].to_string()))
        }
        _ => Flow::Fail,
    }
}

/// `bytes.of/2` — `bytes.of(out, list)`: construct bytes from a list of
/// ints, each in [0, 255]. Strict throughout (the bytes family plus the
/// authoring-gate constructor rule): a non-list throws
/// type_mismatch("list", received), a non-int item type_mismatch("int",
/// received), an out-of-range int type_mismatch("0-255", "int"). The out
/// slot unifies.
pub fn bytes_of(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(v) = materialize(&m.subst, &args[1]) else {
        return Flow::Fail;
    };
    let d = deref_value(&m.subst, &v);
    let ValueData::Box { id, items } = &*d.0 else {
        return Flow::Throw(type_mismatch("list", d.type_name()));
    };
    if *id != crate::idents::LIST {
        return Flow::Throw(type_mismatch("list", d.type_name()));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items.iter() {
        let iv = deref_value(&m.subst, item);
        let ValueData::Int(i) = &*iv.0 else {
            return Flow::Throw(type_mismatch("int", iv.type_name()));
        };
        if !(0..=255).contains(i) {
            return Flow::Throw(type_mismatch("0-255", "int"));
        }
        out.push(*i as u8);
    }
    unify_out(m, &args[0], Value::bytes(out))
}

/// Shared strict operand check for the scalar bitwise family: left-to-right
/// `number` discipline (arith's).
fn bitwise2(m: &mut Machine, args: &[Term], op: fn(i64, i64) -> i64) -> Flow {
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let (x, y) = match (&*a.0, &*b.0) {
        (ValueData::Int(x), ValueData::Int(y)) => (*x, *y),
        (ValueData::Int(_), _) => {
            return Flow::Throw(type_mismatch("number", b.type_name()));
        }
        _ => return Flow::Throw(type_mismatch("number", a.type_name())),
    };
    unify_out(m, &args[0], Value::int(op(x, y)))
}

/// `int.and/3`, `int.or/3`, `int.xor/3` — scalar bitwise binary ops over
/// 64-bit signed ints (two's-complement bit patterns); strict number
/// operands throw type_mismatch, out unifies.
pub fn int_and(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    bitwise2(m, args, |a, b| a & b)
}

pub fn int_or(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    bitwise2(m, args, |a, b| a | b)
}

pub fn int_xor(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    bitwise2(m, args, |a, b| a ^ b)
}

/// `int.not/2` — bitwise complement of one int; strict number input.
pub fn int_not(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Int(x) = &*a.0 else {
        return Flow::Throw(type_mismatch("number", a.type_name()));
    };
    unify_out(m, &args[0], Value::int(!*x))
}

/// `int.shl/3` and `int.shr/3` — scalar shifts: out is a shifted left by n
/// bits (or arithmetic right by n bits), n in 0..=63; bits shifted out
/// are discarded (wrapping bit-pattern semantics). Strict number operands;
/// an out-of-range shift count throws type_mismatch("0-63", "int").
fn shift2(m: &mut Machine, args: &[Term], left: bool) -> Flow {
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let (x, n) = match (&*a.0, &*b.0) {
        (ValueData::Int(x), ValueData::Int(n)) => (*x, *n),
        (ValueData::Int(_), _) => {
            return Flow::Throw(type_mismatch("number", b.type_name()));
        }
        _ => return Flow::Throw(type_mismatch("number", a.type_name())),
    };
    if !(0..=63).contains(&n) {
        return Flow::Throw(type_mismatch("0-63", "int"));
    }
    let r = if left {
        x.wrapping_shl(n as u32)
    } else {
        x.wrapping_shr(n as u32)
    };
    unify_out(m, &args[0], Value::int(r))
}

pub fn int_shl(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    shift2(m, args, true)
}

pub fn int_shr(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    shift2(m, args, false)
}

/// `int.div/3` and `int.mod/3` — exact integer division and its paired
/// modulo (floor semantics, Python's `//` and `%`): `a = q · b + r` with
/// `r` taking the divisor's sign. Strict number operands throw
/// type_mismatch left-to-right (floats are rejected by the int match); a
/// zero divisor throws type_mismatch("non-zero int", "int"), and the one
/// overflowing pair (i64::MIN with -1) throws the plain overflow string.
fn int_divmod(m: &mut Machine, args: &[Term], want_div: bool) -> Flow {
    let a = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let b = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let (x, y) = match (&*a.0, &*b.0) {
        (ValueData::Int(x), ValueData::Int(y)) => (*x, *y),
        (ValueData::Int(_), _) => {
            return Flow::Throw(type_mismatch("number", b.type_name()));
        }
        _ => return Flow::Throw(type_mismatch("number", a.type_name())),
    };
    if y == 0 {
        return Flow::Throw(type_mismatch("non-zero int", "int"));
    }
    let name = if want_div { "int.div" } else { "int.mod" };
    let Some(q) = x.checked_div(y) else {
        return Flow::Throw(Value::string(format!("integer overflow in {name}")));
    };
    let Some(r) = x.checked_rem(y) else {
        return Flow::Throw(Value::string(format!("integer overflow in {name}")));
    };
    // Rust truncates toward zero; floor division steps the quotient down
    // when the remainder and divisor have opposite signs (r + y then holds
    // the paired modulo, taking the divisor's sign).
    let (q, r) = if r != 0 && (r < 0) != (y < 0) {
        (q - 1, r + y)
    } else {
        (q, r)
    };
    unify_out(m, &args[0], Value::int(if want_div { q } else { r }))
}

/// `int.div/3` — exact floor integer division (output-first).
pub fn int_div(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    int_divmod(m, args, true)
}

/// `int.mod/3` — paired modulo with the divisor's sign (output-first).
pub fn int_mod(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    int_divmod(m, args, false)
}

pub fn type_check(expected: &'static str, m: &mut Machine, args: &[Term]) -> Flow {
    let Some(v) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    if deref_value(&m.subst, &v).type_name() == expected {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `predicate/1` — the callable-value check, the type-check family's
/// discipline: never throws, fails on an unresolved argument. v is a
/// predicate value iff it materializes to a `clause` box — an inline clause
/// literal materializes to the same box (unify.rs § Clause), and the stored
/// clause is that box read back. A call box is just a box (predicate.arity
/// reports "box" for one — the same reading), so it fails here too.
pub fn predicate1(m: &mut Machine, args: &[Term]) -> Flow {
    let Some(v) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    match &*deref_value(&m.subst, &v).0 {
        // an inline predicate (a clause box) or a named one — an entity ref
        // to a predicate-family member (the stored-query pattern)
        ValueData::Box { id, .. } if *id == crate::idents::CLAUSE => Flow::Proceed,
        ValueData::Box { id, items } if items.is_empty() => {
            if m.schema_family_member(*id, crate::idents::PREDICATE) {
                Flow::Proceed
            } else {
                Flow::Fail
            }
        }
        _ => Flow::Fail,
    }
}

// ---- box/3: the box value's structural view (glossary box) ----
//
// `box(v, id, items)` holds iff `v` unifies with the box whose head id is
// `id` and whose items are `items`. `v` decides the mode: resolved, the
// predicate decomposes — the id slot unifies with the 0-item entity-reference
// form and the items slot with the item list (unresolved slots bind,
// resolved ones check, plain unification either way); unresolved, the predicate
// constructs — the id slot must read an entity reference and the items slot
// a list, and the built box unifies into `v`.
//
// The failure discipline is box/1's never-throws (the family convention: a
// check that cannot decide is silent): a compound box value in the id slot
// (`range.to(0, 10)` is a box value, not a database id), a non-list in the
// items slot (lists are boxes, not vice versa — decomposing a list yields
// its `list()` id), a non-box `v`, and an unresolved id/items slot in
// construct mode (construction needs a concrete id, so the predicate is
// order-sensitive like the type checks) all fail the predicate — zero solutions,
// never a throw.
pub fn box3(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let v = match materialize(&m.subst, &args[0]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail, // non-ground map key: predicate failure (ADR-0004)
    };
    match &*v.0 {
        // Decompose/check: v's head and items unify into the id/items slots.
        ValueData::Box { id, items } => {
            let tag = Value::box_(*id, Vec::new());
            let list = Value::list(items.clone());
            if unify_term_value(&mut m.subst, &args[1], &tag)
                && unify_term_value(&mut m.subst, &args[2], &list)
            {
                Flow::Proceed
            } else {
                Flow::Fail
            }
        }
        // Construct: v unresolved — the id slot must be an entity reference
        // (0-item box, its head the id) and the items slot a list.
        ValueData::Var { .. } => {
            let idv = match materialize(&m.subst, &args[1]) {
                Some(v) => deref_value(&m.subst, &v),
                None => return Flow::Fail,
            };
            let ValueData::Box {
                id,
                items: head_items,
            } = &*idv.0
            else {
                return Flow::Fail; // not a box → no id to read
            };
            if !head_items.is_empty() {
                return Flow::Fail; // a compound box value is not an entity reference
            }
            let iv = match materialize(&m.subst, &args[2]) {
                Some(v) => deref_value(&m.subst, &v),
                None => return Flow::Fail,
            };
            let ValueData::Box {
                id: list_head,
                items,
            } = &*iv.0
            else {
                return Flow::Fail; // not a box → not a list
            };
            if *list_head != crate::idents::LIST {
                return Flow::Fail; // lists are boxes, not vice versa
            }
            unify_out(m, &args[0], Value::box_(*id, items.clone()))
        }
        // Any other shape: not a box → the no answer, never a throw.
        _ => Flow::Fail,
    }
}

// ---- The list and map operation vocabulary (stdlib.md "Lists"/"Maps") ----
//
// One failure convention across the whole family (documented in stdlib.md):
// out slots unify (binding when unbound, checking when bound — the `int_op`
// discipline); input slots are strict — a wrong type throws
// `db.error.type_mismatch(expected, received)` (`string.concat`'s
// discipline, a deref'd unbound var reporting `"var"`); absence, emptiness,
// and out-of-bounds fail the predicate — zero solutions, never a throw. The
// generators `list.member`/`map.item` additionally enumerate when their
// probe slots are unresolved (the range-predicate precedent: unbound out
// enumerates, ground out tests).

/// A ground probe value (`map.get`/`map.remove`'s key, `list.index`'s
/// sought element): materialize + deref + deep-resolve; any surviving var
/// leaf is a strictness error — `db.error.type_mismatch("ground", "var")`,
/// the `db_write` ground discipline ("ground" is the store-shape name; an
/// unmaterialized variable is the only way a probe fails to resolve).
fn ground_probe(m: &Machine, t: &Term) -> Result<Value, Flow> {
    let Some(v) = materialize(&m.subst, t) else {
        return Err(Flow::Fail); // non-ground map key: predicate failure (ADR-0004)
    };
    let d = deref_value(&m.subst, &v);
    let rv = resolve_value(&m.subst, &d);
    if !resolved(&m.subst, &rv) {
        return Err(Flow::Throw(type_mismatch("ground", "var")));
    }
    Ok(rv)
}

/// Materialize + deref an input slot and require a list value (head ident
/// `list` — the `[a, b]` sugar's box); `Err` carries the predicate outcome.
fn list_items(m: &Machine, t: &Term) -> Result<im::Vector<Value>, Flow> {
    let Some(v) = materialize(&m.subst, t) else {
        return Err(Flow::Fail); // non-ground map key: predicate failure (ADR-0004)
    };
    let d = deref_value(&m.subst, &v);
    match &*d.0 {
        ValueData::Box { id, items } if *id == crate::idents::LIST => Ok(items.clone()),
        _ => Err(Flow::Throw(type_mismatch("list", d.type_name()))),
    }
}

/// Materialize + deref an input slot and require a map value.
fn map_entries(m: &Machine, t: &Term) -> Result<im::OrdMap<Value, Option<Value>>, Flow> {
    let Some(v) = materialize(&m.subst, t) else {
        return Err(Flow::Fail); // non-ground map key: predicate failure (ADR-0004)
    };
    let d = deref_value(&m.subst, &v);
    match &*d.0 {
        ValueData::Map(entries) => Ok(entries.clone()),
        _ => Err(Flow::Throw(type_mismatch("map", d.type_name()))),
    }
}

/// A mode slot against a candidate value (the generators' probe discipline,
/// `db.query`'s `unify_slots` reading): a resolved slot checks by equality;
/// an unresolved slot unifies, binding per candidate. `false` = the
/// candidate is rejected — the caller restores its subst snapshot and skips.
fn slot_bind(m: &mut Machine, t: &Term, v: &Value) -> bool {
    let Some(sv) = materialize(&m.subst, t) else {
        return false; // the slot term cannot materialize: reject
    };
    let d = deref_value(&m.subst, &sv);
    if resolved(&m.subst, &d) {
        d == *v
    } else {
        unify_term_value(&mut m.subst, t, v)
    }
}

/// Unify an out slot with a computed value (bind unbound, check bound).
fn unify_out(m: &mut Machine, t: &Term, v: Value) -> Flow {
    if unify_term_value(&mut m.subst, t, &v) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `ok`/`fail` value boxes (the ok/fail value triple, stdlib.md "Booleans,
/// options, and results") — head idents are the core `idents::OK`/`FAIL`
/// derivations, so constructed values and stored literals (glossary tests,
/// loaded data) share one id and compare equal.
fn ok_value(v: Value) -> Value {
    Value::box_(crate::idents::OK, vec![v])
}

fn fail_value() -> Value {
    Value::box_(crate::idents::FAIL, vec![])
}

/// `list.cons/3` — the list structural view (box/3's reading over lists,
/// ADR-0114): `list.cons(c, h, t)` holds iff `c` unifies with the list whose
/// first item is `h` and whose tail is `t`. A resolved `c` decomposes — `h`
/// unifies with the first item and `t` with the rest (unresolved slots bind,
/// resolved ones check, plain unification either way); an unresolved `c`
/// constructs — `h` must resolve to a value and `t` to a list, and the built
/// list unifies into `c` (order-sensitive like box/3's construct mode:
/// construction needs concrete items). The failure discipline is box/3's
/// never-throws (the structural-view family, not the list-operation
/// strict-throw): a non-list `c`, a non-list `t` in construct mode, an
/// unresolved slot in construct mode, and empty-list decomposition (no head —
/// the `list.first` failure verbatim) all fail the predicate — zero
/// solutions, never a throw.
pub fn list_cons(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let c = match materialize(&m.subst, &args[0]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail, // non-ground map key: predicate failure (ADR-0004)
    };
    match &*c.0 {
        // Decompose/check: c's head item and tail unify into the h/t slots.
        // Empty list: no head — zero solutions (the list.first failure).
        ValueData::Box { id, items } if *id == crate::idents::LIST => {
            let Some(head) = items.front() else {
                return Flow::Fail;
            };
            let tail = Value::list(items.iter().skip(1).cloned().collect::<im::Vector<_>>());
            if unify_term_value(&mut m.subst, &args[1], head)
                && unify_term_value(&mut m.subst, &args[2], &tail)
            {
                Flow::Proceed
            } else {
                Flow::Fail
            }
        }
        // Construct: c unresolved — the head slot must resolve to a value and
        // the tail slot to a list; the built list unifies into c. The head is
        // any value (deep-resolved, ADR-0004's ground discipline — an
        // unresolved head fails silently, construction needs concrete items).
        ValueData::Var { .. } => {
            let hv = match materialize(&m.subst, &args[1]) {
                Some(v) => deref_value(&m.subst, &v),
                None => return Flow::Fail, // construction needs a concrete head
            };
            let hv = resolve_value(&m.subst, &hv);
            if !resolved(&m.subst, &hv) {
                return Flow::Fail;
            }
            let tv = match materialize(&m.subst, &args[2]) {
                Some(v) => deref_value(&m.subst, &v),
                None => return Flow::Fail, // construction needs a concrete tail
            };
            let ValueData::Box { id, items } = &*tv.0 else {
                return Flow::Fail; // not a box → not a list
            };
            if *id != crate::idents::LIST {
                return Flow::Fail; // lists are boxes, not vice versa
            }
            let cons = Value::list(
                std::iter::once(hv)
                    .chain(items.iter().cloned())
                    .collect::<im::Vector<_>>(),
            );
            unify_out(m, &args[0], cons)
        }
        // Any other shape: not a list → the no answer, never a throw.
        _ => Flow::Fail,
    }
}

/// `list.at/3` — the 0-based item; out of bounds or negative → predicate
/// failure; a non-int index throws `type_mismatch("number", received)` (the
/// range-predicate bound discipline).
pub fn list_at(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let iv = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Int(i) = &*iv.0 else {
        return Flow::Throw(type_mismatch("number", iv.type_name()));
    };
    match usize::try_from(*i) {
        Ok(k) if k < items.len() => unify_out(m, &args[0], items[k].clone()),
        _ => Flow::Fail,
    }
}

/// `list.member/2` — membership, one predicate two readings (the
/// range-predicate precedent): a RESOLVED `x` tests (exactly one solution or
/// none, no choicepoint — exact equality scan); an unresolved `x`
/// enumerates the items in order, one solution per unifying item
/// (duplicates preserved; a partially-ground probe binds its vars per
/// candidate, failing candidates skipped internally).
///
/// Resume contract (`range_yield`'s): `Proceed` ⇔ a candidate was just
/// bound and no further candidate exists; exhaustion at entry or on resume
/// returns `Fail`. The item snapshot rides the Cont (an immutable value —
/// never stale); the probe term re-derives from the dispatch args against
/// the restored subst.
pub fn list_member(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let (items, next) = match cont {
        None => (
            match list_items(m, &args[1]) {
                Ok(items) => items,
                Err(f) => return f,
            },
            0usize,
        ),
        Some(Cont::ListItems { items, next }) => (items.clone(), *next),
        // Conts never cross builtins; kept total like the test generators.
        Some(_) => return Flow::Fail,
    };
    let Some(ev) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    let ev = deref_value(&m.subst, &ev);
    if resolved(&m.subst, &ev) {
        // Test reading: exact equality scan, no choicepoint.
        return if items.iter().any(|it| *it == ev) {
            Flow::Proceed
        } else {
            Flow::Fail
        };
    }
    for k in next..items.len() {
        let snapshot = m.subst.clone();
        if unify_term_value(&mut m.subst, &args[0], &items[k]) {
            return if k + 1 < items.len() {
                Flow::Choice(Cont::ListItems { items, next: k + 1 })
            } else {
                Flow::Proceed // final candidate: no choicepoint follows
            };
        }
        m.subst = snapshot;
    }
    Flow::Fail
}

/// `list.sort/2` — stable sort by the STANDARD value ordering (the
/// type-tag-first total order that sorts map keys and indexes — NOT the
/// numeric infix comparisons, ADR-0024; the `ord.*` predicate family of
/// question 56 is a separate, still-open vocabulary this builtin does not
/// need).
pub fn list_sort(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let mut sorted: Vec<Value> = items.iter().cloned().collect();
    sorted.sort();
    unify_out(m, &args[0], Value::list(sorted))
}

/// `map.put/4` — insert or replace (the `map.collect` last-wins rule);
/// the value may carry var trails (values may contain variables). A
/// non-ground key FAILS the predicate — ADR-0004's decided insertion rule, not
/// a throw (insertion failure is predicate failure).
pub fn map_put(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entries = match map_entries(m, &args[1]) {
        Ok(entries) => entries,
        Err(f) => return f,
    };
    let k = match materialize(&m.subst, &args[2]) {
        Some(v) => resolve_value(&m.subst, &deref_value(&m.subst, &v)),
        None => return Flow::Fail,
    };
    if !resolved(&m.subst, &k) {
        return Flow::Fail; // ADR-0004: insertion failure is predicate failure
    }
    let v = match materialize(&m.subst, &args[3]) {
        Some(v) => resolve_value(&m.subst, &deref_value(&m.subst, &v)),
        None => return Flow::Fail,
    };
    let entries = entries.update(k, Some(v));
    unify_out(m, &args[0], Value::map(entries))
}

/// `map.remove/3` — the key removed entirely (pair OR set member); an
/// absent key is a no-op (success — `OrdMap::without` semantics). The key
/// must be ground (`ground_probe`).
pub fn map_remove(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entries = match map_entries(m, &args[1]) {
        Ok(entries) => entries,
        Err(f) => return f,
    };
    let k = match ground_probe(m, &args[2]) {
        Ok(k) => k,
        Err(f) => return f,
    };
    unify_out(m, &args[0], Value::map(entries.without(&k)))
}

/// `map.item/3` — the pair generator, in key order (the sorted map's
/// order), one predicate two readings (the range-predicate precedent):
/// a RESOLVED key is deterministic — at most one solution (the entry's
/// value, unified; an absent key OR a key-only set member fails — `item`
/// enumerates PAIRS only, they have no value; enumerate all keys with
/// `map.keys`); an unresolved key enumerates pairs whose key unifies
/// (a resolved value slot checks by equality per candidate, an unresolved
/// one unifies).
///
/// Resume contract (`list.member`'s): `Proceed` ⇔ a candidate was just
/// bound and no further candidate exists; exhaustion at entry or on resume
/// returns `Fail`. The pair snapshot rides the Cont; the probe terms
/// re-derive from the dispatch args against the restored subst.
pub fn map_item(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let (pairs, next) = match cont {
        None => {
            let entries = match map_entries(m, &args[2]) {
                Ok(entries) => entries,
                Err(f) => return f,
            };
            let pairs: im::Vector<(Value, Value)> = entries
                .iter()
                .filter_map(|(k, v)| v.as_ref().map(|v| (k.clone(), v.clone())))
                .collect();
            (pairs, 0usize)
        }
        Some(Cont::MapItems { items, next }) => (items.clone(), *next),
        Some(_) => return Flow::Fail,
    };
    let Some(kv) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    let k = deref_value(&m.subst, &kv);
    if resolved(&m.subst, &k) {
        // Deterministic reading: at most the one entry under k.
        let Some((_, pv)) = pairs.iter().find(|(pk, _)| pk == &k) else {
            return Flow::Fail;
        };
        return if slot_bind(m, &args[1], pv) {
            Flow::Proceed
        } else {
            Flow::Fail
        };
    }
    for idx in next..pairs.len() {
        let snapshot = m.subst.clone();
        if slot_bind(m, &args[0], &pairs[idx].0) && slot_bind(m, &args[1], &pairs[idx].1) {
            return if idx + 1 < pairs.len() {
                Flow::Choice(Cont::MapItems {
                    items: pairs,
                    next: idx + 1,
                })
            } else {
                Flow::Proceed // final candidate: no choicepoint follows
            };
        }
        m.subst = snapshot;
    }
    Flow::Fail
}

/// `map.keys/2` — all keys (set members INCLUDED) in key order.
pub fn map_keys(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entries = match map_entries(m, &args[1]) {
        Ok(entries) => entries,
        Err(f) => return f,
    };
    let keys: im::Vector<Value> = entries.keys().cloned().collect();
    unify_out(m, &args[0], Value::list(keys))
}

// ---- The ordering vocabulary (stdlib.md "Ordering", ADR-0037) ----
//
// Predicates over the STANDARD value ordering (the type-tag-first total
// order in `src/value.rs` — the order that sorts map keys, brace
// collections, index keys, and `list.sort` output; NOT the numeric infix
// comparisons, ADR-0024). The family has no strict input slots — every
// value admits the ordering, so there is no type to mismatch; an unresolved
// input fails the predicate (the order-sensitivity discipline), and out
// slots unify. Every member is deterministic: exactly one solution per
// ground input, no choicepoints, no generator reading.
//
// `ord.cmp` is the family's one native member — the primitive that reads
// the value ordering and constructs the case values. Everything below it
// (the wrappers, the selectors) is defined IN LANGUAGE as DB-resident
// glossary clauses over it (mnt/stdlib/*.mnt, the boolean/option/result
// landing path, ADR-0038), dispatched through `db_clauses`'s fallback once
// the glossary is loaded; a bare session can construct and compare ordering
// values but not ask the wrappers.

/// The ordering value for a `std::cmp::Ordering`: the 0-item case box
/// (`ord.lt()`/`ord.eq()`/`ord.gt()`) — the ADR-0037 enum, core-seeded
/// (`idents::SCHEMA_*_SEEDS`), heads in `VALUE_HEAD_NAMES`.
fn ordering_value(o: std::cmp::Ordering) -> Value {
    let name = match o {
        std::cmp::Ordering::Less => "ord.lt",
        std::cmp::Ordering::Equal => "ord.eq",
        std::cmp::Ordering::Greater => "ord.gt",
    };
    Value::box_(crate::idents::id(name), Vec::new())
}

/// Materialize + deref one ordering input; `None` on any unresolved
/// materialization (the family's only failure mode — ADR-0037 decision 4).
/// An unbound slot derefs to a var-trail value — in a predicate slot that
/// is an unmaterialized predicate variable, not a storable varref datum
/// (the `db.query` slot classifier's reading) — so it fails too.
fn ord_input(m: &Machine, t: &Term) -> Option<Value> {
    let v = materialize(&m.subst, t)?;
    let d = deref_value(&m.subst, &v);
    match &*d.0 {
        ValueData::Var { .. } => None,
        _ => Some(d),
    }
}

/// `ord.cmp/3` — `ord.cmp(out, a, b)`: out unifies with the ordering value
/// of `a` against `b` under the standard value ordering — `ord.lt()`/
/// `ord.eq()`/`ord.gt()`. Exactly one solution for ground inputs; a tie is
/// `ord.eq()` (which means `=` succeeds — the `src/value.rs` invariant).
/// The family's one native member (ADR-0038): the wrappers and selectors
/// are DB-resident glossary clauses over this primitive.
pub fn ord_cmp(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (Some(a), Some(b)) = (ord_input(m, &args[1]), ord_input(m, &args[2])) else {
        return Flow::Fail;
    };
    unify_out(m, &args[0], ordering_value(a.cmp(&b)))
}

// ---- Phase ⑤: the database surface (ADR-0021's middle layer + the write
//      stand-ins; ADR-0022(g) as amended) ----

/// One `db.datom` slot's binding shape (the classifier shared by `db.datom`
/// and `db.query`'s planner). Slot readings are fail-never-error: a bound
/// entity/attr slot that is not a ref value can never match a stored uuid
/// value and fails the predicate; an unknown attr and a plain miss fail; only the
/// write stand-ins' decode errors and `TxError`s throw.
#[derive(Debug, Clone)]
enum SlotClass {
    /// An id-less var or unbound after deref: probe `None`, unify per row.
    Free,
    /// A ref value (0-item box — the ADR-0019 uuid-value convention): probe
    /// by uuid.
    Ref(uuid::Uuid),
    /// A ground non-ref value: a filter probe in the value slot; in the
    /// entity/attr slots it can never match a stored uuid value (int,
    /// string, non-empty box, map — database.md's fully-ground-or-free
    /// reading).
    Ground(Value),
    /// A value containing id-less vars (only reachable in the value slot):
    /// database.md — "plans as a free slot and unifies per solution". The
    /// value itself is not carried — per-row unification re-materializes the
    /// slot term, so only the classification matters here.
    Partial,
}

/// Classify one slot term: materialize + deref against the machine subst
/// (the `int_op` discipline — a clause call aliases its renamed params to
/// the caller's args, so a slot can be a var chain). `None` = the term cannot
/// materialize (a map-shaped slot with a non-ground inner key) — predicate
/// failure, the standard ADR-0004 reading. A value with any unresolved var
/// leaf classifies as `Partial` — an id-carrying trail is NOT a filter (it
/// is an unmaterialized predicate variable here, not a storable varref datum),
/// so it plans free and unifies per solution.
fn classify_slot(m: &Machine, t: &Term) -> Option<SlotClass> {
    let v = deref_value(&m.subst, &materialize(&m.subst, t)?);
    match &*v.0 {
        ValueData::Var { .. } => Some(SlotClass::Free),
        _ => {
            let rv = resolve_value(&m.subst, &v);
            if !resolved(&m.subst, &rv) {
                return Some(SlotClass::Partial);
            }
            if rv.is_ref() {
                Some(SlotClass::Ref(rv.ref_id()?))
            } else {
                Some(SlotClass::Ground(rv))
            }
        }
    }
}

/// Probe for an entity/attr slot: `Err(())` = the slot can never match a
/// stored uuid value (the predicate fails — never an error); `Ok(None)` = free;
/// `Ok(Some(u))` = the uuid probe.
fn ea_probe(c: SlotClass) -> Result<Option<uuid::Uuid>, ()> {
    match c {
        SlotClass::Free => Ok(None),
        SlotClass::Ref(u) => Ok(Some(u)),
        SlotClass::Ground(_) | SlotClass::Partial => Err(()),
    }
}

/// Probe for the value slot: a ground value (refs included) filters; free
/// and partially-ground slots plan free and unify per row.
fn v_probe(c: SlotClass) -> Option<Value> {
    match c {
        SlotClass::Free | SlotClass::Partial => None,
        SlotClass::Ref(u) => Some(Value::box_(u, Vec::new())),
        SlotClass::Ground(v) => Some(v),
    }
}

/// Unify one pattern's three slot terms against a datom's components (entity
/// and attribute as ref values, the stored value as-is). A bound slot's
/// materialization is its bound value, so the unify is a check (skip the row
/// on failure); a free or partially-ground slot binds per row — the dynamic
/// dereference that lets an outer join level tighten an inner one.
fn unify_slots(subst: &mut Subst, slots: [&Term; 3], row: &Datom) -> bool {
    let comps = [
        Value::box_(row.entity, Vec::new()),
        Value::box_(row.attribute, Vec::new()),
        row.value.clone(),
    ];
    for (slot, comp) in slots.into_iter().zip(comps.iter()) {
        if !unify_term_value(subst, slot, comp) {
            return false;
        }
    }
    true
}

/// `db.datom/3` — the ADR-0021 pattern predicate. Binding-shape dispatch through
/// `Checkout::datoms` (all eight shapes, AVET gating included — the engine's
/// `plan_datom` owns index choice); solutions stream in the serving index's
/// order, one per stored datom (duplicate asserts match twice, adjacent;
/// retracted datoms absent; unknown attrs and plain misses fail — never an
/// error). Attribute and entity slots are attr/entity uuids: box literals
/// resolve at the caller through the ident table (database.md's "idents
/// resolve at the caller" — there is no `db.ident` builtin; resolution is a
/// user clause over this predicate).
///
/// A row-walking generator shaped like `range_to`: rows are the
/// **snapshot-at-call** materialization (pin 2 — reads are pure; a
/// transaction committed later in the same entry never affects an in-flight
/// enumeration, and a choicepoint held across a `db.transact` never sees the
/// new rows on resume). Per row, the three slots bind via
/// `unify_term_value`; a later row whose partially-ground value slot fails
/// to unify is skipped (continue advancing), not the whole predicate. The final
/// candidate proceeds without a choicepoint (the `range_yield` resume
/// contract: `Proceed` ⇔ a candidate was just bound, no further candidate).

pub fn db_datom(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let (rows, next, e, a, v) = match cont {
        None => {
            let (Some(ec), Some(ac), Some(vc)) = (
                classify_slot(m, &args[0]),
                classify_slot(m, &args[1]),
                classify_slot(m, &args[2]),
            ) else {
                return Flow::Fail; // non-ground map key in a slot: predicate failure
            };
            let (Ok(ep), Ok(ap)) = (ea_probe(ec), ea_probe(ac)) else {
                // An entity/attr slot holding a non-ref value can never match
                // a stored uuid value: fail-never-error (pinned decision 4).
                return Flow::Fail;
            };
            let vp = v_probe(vc);
            let rows: Vec<Datom> = m.view.datoms(ep, ap, vp.as_ref()).collect();
            (
                rows,
                0usize,
                args[0].clone(),
                args[1].clone(),
                args[2].clone(),
            )
        }
        Some(Cont::DatomRows {
            rows,
            next,
            e,
            a,
            v,
        }) => (rows.clone(), *next, e.clone(), a.clone(), v.clone()),
        // Conts never cross builtins (Resume::Builtin re-dispatches the same
        // head); kept total like the test generators' arms.
        Some(_) => return Flow::Fail,
    };
    for k in next..rows.len() {
        let snapshot = m.subst.clone();
        if unify_slots(&mut m.subst, [&e, &a, &v], &rows[k]) {
            return if k + 1 < rows.len() {
                Flow::Choice(Cont::DatomRows {
                    rows,
                    next: k + 1,
                    e,
                    a,
                    v,
                })
            } else {
                Flow::Proceed // final candidate: no choicepoint follows
            };
        }
        m.subst = snapshot;
    }
    Flow::Fail
}

/// Resolve an entity/tx slot term to a uuid ref: materialize, deref, and
/// read the 0-item box tag. `None` for a free/unresolved or non-ref slot
/// (the read family's fail-never-error discipline).
fn tx_ref_slot(m: &Machine, t: &Term) -> Option<uuid::Uuid> {
    let v = materialize(&m.subst, t)?;
    let d = deref_value(&m.subst, &v);
    d.ref_id()
}

/// The op value box for a read result, resolved through the session ident
/// table (the glossary-stored `db.op.assert`/`db.op.retract` ids) with the
/// UUIDv5 derivation as the bare-session fallback.
fn op_box_value(m: &Machine, name: &str) -> Value {
    let id = m
        .idents
        .resolve(name)
        .unwrap_or_else(|| crate::idents::id(name));
    Value::box_(id, Vec::new())
}

/// `db.tx.log/1` — the contractual log-order enumeration (ADR-0206):
/// `db.tx.log(txs)` binds txs to the transaction ids in commit order
/// (implementation commit sequence, never UUIDv7 ordering by convention).
pub fn db_tx_log(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let txs: Vec<Value> =
        m.db.tx_order()
            .iter()
            .map(|tx| Value::box_(*tx, Vec::new()))
            .collect();
    unify_out(m, &args[0], Value::list(txs))
}

/// `db.tx.at/2` — the stamped commit timestamp: `db.tx.at(at, tx)` binds at
/// to the unix-millisecond int recorded at commit in `(tx, db.tx.at, at)`
/// (boot transactions record 0; legacy frames recorded before the stamp
/// landed have no datom and fail). Deterministic read.
pub fn db_tx_at(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(tx) = tx_ref_slot(m, &args[1]) else {
        return Flow::Fail;
    };
    let Some(at) = m.db.tx_timestamp(tx) else {
        return Flow::Fail;
    };
    unify_out(m, &args[0], Value::int(at))
}

/// `db.tx.datoms/2` — the tx-scoped op-tagged effect-datom read (ADR-0206):
/// `db.tx.datoms(batch, tx)` binds batch to the transaction's recorded
/// effect datoms as 4-item `[op, entity, attr, value]` lists in TEAV order,
/// including retracts, excluding transaction metadata (`db.tx.command`,
/// `db.tx.at` on the transaction entity). A transaction with no effect
/// datoms binds `[]`; an unknown transaction fails.
pub fn db_tx_datoms(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(tx) = tx_ref_slot(m, &args[1]) else {
        return Flow::Fail;
    };
    let Some(effects) = m.db.tx_effect_datoms(tx) else {
        return Flow::Fail;
    };
    let op_assert = op_box_value(m, "db.op.assert");
    let op_retract = op_box_value(m, "db.op.retract");
    let items: Vec<Value> = effects
        .into_iter()
        .map(|d| {
            let op = match d.op {
                crate::db::Op::Assert => op_assert.clone(),
                crate::db::Op::Retract => op_retract.clone(),
            };
            Value::list(vec![
                op,
                Value::box_(d.entity, Vec::new()),
                Value::box_(d.attribute, Vec::new()),
                d.value,
            ])
        })
        .collect();
    unify_out(m, &args[0], Value::list(items))
}

/// `db.tx.datom/4` — the as-of datom read at a transaction boundary
/// (ADR-0206): `db.tx.datom(e, a, v, tx)` matches live datoms of the state
/// after transaction `tx` (inclusive), with the same slot conventions as
/// `db.datom/3` plus the boundary tx. Retracted facts are absent (as-of
/// state is the live assertion set, not the op log); the tx-scoped op log
/// is `db.tx.datoms`. A bound all-ground probe answers from the log's
/// scan; enumeration materializes the as-of checkout once per call
/// (snapshot-at-call, like `db.datom`). Unknown tx fails.
pub fn db_tx_datom(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let (rows, next, e, a, v) = match cont {
        None => {
            let Some(tx) = tx_ref_slot(m, &args[3]) else {
                return Flow::Fail;
            };
            if !m.db.has_tx(tx) {
                return Flow::Fail;
            }
            let (Some(ec), Some(ac), Some(vc)) = (
                classify_slot(m, &args[0]),
                classify_slot(m, &args[1]),
                classify_slot(m, &args[2]),
            ) else {
                return Flow::Fail;
            };
            let (Ok(ep), Ok(ap)) = (ea_probe(ec), ea_probe(ac)) else {
                return Flow::Fail;
            };
            let vp = v_probe(vc);
            if let (Some(e_id), Some(a_id), Some(v_val)) = (ep, ap, vp.as_ref()) {
                let live = m.db.live_at(e_id, a_id, v_val, tx).unwrap_or(false);
                if !live {
                    return Flow::Fail;
                }
                let row = Datom {
                    entity: e_id,
                    attribute: a_id,
                    op: crate::db::Op::Assert,
                    value: v_val.clone(),
                    tx,
                };
                return if unify_slots(&mut m.subst, [&args[0], &args[1], &args[2]], &row) {
                    Flow::Proceed
                } else {
                    Flow::Fail
                };
            }
            let Some(co) = m.db.checkout_at(tx) else {
                return Flow::Fail;
            };
            let rows: Vec<Datom> = co.datoms(ep, ap, vp.as_ref()).collect();
            (
                rows,
                0usize,
                args[0].clone(),
                args[1].clone(),
                args[2].clone(),
            )
        }
        Some(Cont::DatomRows {
            rows,
            next,
            e,
            a,
            v,
        }) => (rows.clone(), *next, e.clone(), a.clone(), v.clone()),
        Some(_) => return Flow::Fail,
    };
    for k in next..rows.len() {
        let snapshot = m.subst.clone();
        if unify_slots(&mut m.subst, [&e, &a, &v], &rows[k]) {
            return if k + 1 < rows.len() {
                Flow::Choice(Cont::DatomRows {
                    rows,
                    next: k + 1,
                    e,
                    a,
                    v,
                })
            } else {
                Flow::Proceed
            };
        }
        m.subst = snapshot;
    }
    Flow::Fail
}

/// The named pattern variables of a `db.query` unit, written-order first
/// occurrence, deduplicated by `VarId` — the `out` map's keys. Placeholders
/// (`name: None`) are excluded; a materialized placeholder re-embeds with the
/// display name `"_"`, and `_` cannot be written as a variable name in source
/// (it lowers to a fresh unnamed var), so skipping that name excludes exactly
/// the placeholders.
fn collect_pattern_vars(plans: &[PatternPlan]) -> Vec<(String, VarId)> {
    fn walk(t: &Term, out: &mut Vec<(String, VarId)>, seen: &mut std::collections::HashSet<VarId>) {
        match t {
            Term::Var { name: Some(n), id } if n != "_" => {
                if seen.insert(id.clone()) {
                    out.push((n.clone(), id.clone()));
                }
            }
            Term::Box { items, .. } => items.iter().for_each(|i| walk(i, out, seen)),
            Term::Map { entries } => entries.iter().for_each(|(k, v)| {
                walk(k, out, seen);
                if let Some(v) = v {
                    walk(v, out, seen);
                }
            }),
            // Int/Str/Clause: no variable leaves (and value_to_term never
            // produces a Clause term — clause values are plain boxes).
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for p in plans {
        for s in &p.slots {
            walk(s, &mut out, &mut seen);
        }
    }
    out
}

/// Advance the `db.query` join odometer to the next full combination.
/// `indices[level]` is the next untried row at that level; `bases[level]`
/// is the scratch subst as of entering the level (restored when a deeper
/// level pops). Per row, each slot derefs against the scratch (outer levels'
/// bindings tighten inner filtering); a row whose bound slots don't match is
/// skipped. `None` = exhausted everywhere. Same plans + same indices + same
/// base ⇒ the same sequence of combinations (planner-determinism holds by
/// construction).
///
/// Resume contract: the first call enters at level 0 (indices all zero —
/// no solution yet). A resume re-enters at the DEEPEST level, whose scan
/// position persisted past the last solution's row, after replaying the
/// prefix — each ancestor level re-unifies its matched row (`indices[j] -
/// 1`) to rebuild the per-level entry states; the prefix is deterministic,
/// so the replay cannot fail. Resuming at the top instead would declare
/// exhaustion as soon as level 0's rows ran out, dropping every deeper
/// combination after the first solution. Pops walk the same contract: an
/// exhausted level rewinds to its entry state and the parent continues
/// from its own persisted position; a fresh descent (a parent matched a
/// NEW row) resets the child's scan.
fn join_next_solution(plans: &[PatternPlan], indices: &mut [usize], base: &Subst) -> Option<Subst> {
    let mut scratch = base.clone();
    let mut bases: Vec<Subst> = Vec::new();
    let first_call = indices.iter().all(|&i| i == 0);
    let mut level = if first_call { 0 } else { plans.len() - 1 };
    if !first_call {
        for j in 0..plans.len() - 1 {
            bases.push(scratch.clone());
            let k = indices[j] - 1; // the row that produced the last solution
            if !unify_slots(
                &mut scratch,
                [&plans[j].slots[0], &plans[j].slots[1], &plans[j].slots[2]],
                &plans[j].rows[k],
            ) {
                // Unreachable: the prefix replays deterministically.
                return None;
            }
        }
        bases.push(scratch.clone()); // the deepest level's entry state
    }
    loop {
        if level == plans.len() {
            return Some(scratch); // full combination bound; indices hold the resume points
        }
        if bases.len() <= level {
            // Fresh descent: remember the level's entry state; deeper levels
            // restart their scan. Level 0's scan position persists across
            // CALLS (it rides in the Cont's indices — a fresh call continues
            // where the last solution left off); its entry state is exactly
            // base, pushed here from the untouched call-start scratch.
            bases.push(scratch.clone());
            if level != 0 {
                indices[level] = 0;
            }
        } else {
            // Re-entry after a pop (deeper level exhausted): rewind to this
            // level's entry state — discarding the popped level's bindings —
            // and continue from where the scan left off.
            scratch = bases[level].clone();
        }
        let mut matched = false;
        while indices[level] < plans[level].rows.len() {
            let k = indices[level];
            indices[level] += 1;
            let row_base = scratch.clone();
            if unify_slots(
                &mut scratch,
                [
                    &plans[level].slots[0],
                    &plans[level].slots[1],
                    &plans[level].slots[2],
                ],
                &plans[level].rows[k],
            ) {
                matched = true;
                break;
            }
            scratch = row_base;
        }
        if matched {
            bases.truncate(level + 1); // deeper bases are stale
            level += 1;
        } else if level == 0 {
            return None;
        } else {
            level -= 1; // exhausted here; pop and continue the outer scan
        }
    }
}

/// `db.query/2` — the planned unit (ADR-0021), data-in/data-out. Patterns
/// are ordinary `db.datom(e, a, v)` boxes in a list. The unit is evaluated
/// against one checkout: the pattern list materializes at call time
/// (enclosing bindings enter as constants), each pattern's rows are
/// materialized at entry (the unit is pure — no write predicate can run inside it
/// — so entry-time snapshots are the one-checkout contract), the planner
/// permutes patterns for selectivity (the only reordering anywhere), and the
/// join runs over a scratch subst.
///
/// `out` binds to the variable bindings: a map with one item per *named*
/// pattern variable (placeholders excluded; distinct `VarId`s deduped;
/// written-order first occurrence), keyed by the id-carrying variable
/// reference (ground by definition — database.md "an id-carrying variable
/// reference is a ground, storable value") and mapped to the variable's
/// scratch-resolved value. Patterns are pattern-local: free variables bind
/// inside the unit and flow out only through `out`; the machine subst only
/// ever sees `out`'s unification. `out` is unified, not assigned — an `out`
/// term that fails to unify with the bindings map fails the predicate (ordinary
/// unification).
///
/// The v1 planner is a fixed shape-class ranking with no statistics — the
/// placeholder stance for #52: rank + stable sort at unit entry, fixed plan,
/// dynamic slot deref at row-evaluation time. Planner-determinism holds by
/// construction: same query + same checkout ⇒ same plan ⇒ same order.
/// Wrong pattern heads and arities throw `db.error.does_not_exist` (the
/// pattern *is* the call — a dispatch miss); a non-box item throws
/// `db.error.type_mismatch("pattern box", received)`; a non-list pattern
/// argument throws `db.error.type_mismatch("list", received)`; an empty
/// pattern list yields one solution, `out` = the empty map.
pub fn db_query(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let (patterns, mut indices, base, vars, out) = match cont {
        None => {
            // 1. Evaluate the pattern list (data-in).
            let Some(v) = materialize(&m.subst, &args[1]) else {
                return Flow::Fail; // non-ground map key: predicate failure
            };
            let d = deref_value(&m.subst, &v);
            let ValueData::Box { id: list_id, items } = &*d.0 else {
                return Flow::Throw(type_mismatch("list", d.type_name()));
            };
            if *list_id != crate::idents::LIST {
                return Flow::Throw(type_mismatch("list", d.type_name()));
            }
            // 2. Validate patterns: each a `db.datom`-headed 3-item box (the
            //    pattern IS the call — a wrong head or arity is a dispatch
            //    miss, rendered by ident name when the session table knows
            //    it, `<box:…>` otherwise, matching the does-not-exist
            //    convention).
            let mut written: Vec<PatternPlan> = Vec::with_capacity(items.len());
            for item in items {
                let ValueData::Box {
                    id: head,
                    items: slots,
                } = &*item.0
                else {
                    return Flow::Throw(type_mismatch("pattern box", item.type_name()));
                };
                if *head != crate::idents::id("db.datom") {
                    let name = m
                        .idents
                        .name(head)
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("<box:{head}>"));
                    return Flow::Throw(does_not_exist(&name, slots.len()));
                }
                if slots.len() != 3 {
                    return Flow::Throw(does_not_exist("db.datom", slots.len()));
                }
                // Re-embed the slot values as live terms: enclosing bindings
                // entered as constants above; free slots keep their variable
                // identity and stay live against the subst.
                let mut st = Vec::with_capacity(3);
                for s in slots {
                    match value_to_term(s) {
                        Ok(t) => st.push(t),
                        Err(e) => return Flow::Throw(e),
                    }
                }
                written.push(PatternPlan {
                    rows: Vec::new(),
                    slots: [st.remove(0), st.remove(0), st.remove(0)],
                });
            }
            if written.is_empty() {
                // One solution, out = the empty map; nothing to plan.
                if unify_term_value(&mut m.subst, &args[0], &Value::map(im::OrdMap::new())) {
                    return Flow::Proceed;
                }
                return Flow::Fail;
            }
            // 3. Plan (v1 placeholder for #52): classify each pattern's
            //    three slots at unit entry, rank by shape class, stable-sort
            //    (written order preserved within a class). Shape classes:
            //    3 bound = 0; attr+value = 1; entity+attr = 2; attr only = 3;
            //    entity only = 4 (the entity+value shape ranks here too —
            //    db.rs serves both as an EAVT range on the entity prefix);
            //    value-only/nothing = 5.
            let mut ranked: Vec<(usize, PatternPlan)> = Vec::with_capacity(written.len());
            for plan in written {
                let (Some(ec), Some(ac), Some(vc)) = (
                    classify_slot(m, &plan.slots[0]),
                    classify_slot(m, &plan.slots[1]),
                    classify_slot(m, &plan.slots[2]),
                ) else {
                    return Flow::Fail;
                };
                let e_bound = matches!(ec, SlotClass::Ref(_));
                let a_bound = matches!(ac, SlotClass::Ref(_));
                let v_bound = matches!(vc, SlotClass::Ref(_) | SlotClass::Ground(_));
                // Rows: the entry-time snapshot. Entity/attr slots holding
                // non-ref values can never match a stored uuid value — empty
                // rows, fail-never-error.
                let rows: Vec<Datom> = match (ea_probe(ec), ea_probe(ac)) {
                    (Ok(ep), Ok(ap)) => {
                        let vp = v_probe(vc);
                        m.view.datoms(ep, ap, vp.as_ref()).collect()
                    }
                    _ => Vec::new(),
                };
                let rank = match (e_bound, a_bound, v_bound) {
                    (true, true, true) => 0,
                    (false, true, true) => 1,
                    (true, true, false) => 2,
                    (false, true, false) => 3,
                    (true, false, _) => 4,
                    _ => 5,
                };
                ranked.push((
                    rank,
                    PatternPlan {
                        rows,
                        slots: plan.slots,
                    },
                ));
            }
            ranked.sort_by_key(|(r, _)| *r);
            // 4. Vars in written order — collected before the sort.
            let patterns: Vec<PatternPlan> = ranked.into_iter().map(|(_, p)| p).collect();
            let vars = collect_pattern_vars(&patterns);
            let indices = vec![0; patterns.len()];
            (patterns, indices, m.subst.clone(), vars, args[0].clone())
        }
        Some(Cont::QueryJoin {
            patterns,
            indices,
            base,
            out,
            vars,
        }) => (
            patterns.clone(),
            indices.clone(),
            base.clone(),
            vars.clone(),
            out.clone(),
        ),
        Some(_) => return Flow::Fail, // conts never cross builtins
    };
    match join_next_solution(&patterns, &mut indices, &base) {
        None => Flow::Fail,
        Some(scratch) => {
            // `out`: one item per named pattern variable, keyed by the
            // id-carrying varref (the first real consumer of the decided
            // groundness machinery), mapped to its scratch-resolved value.
            let mut map = im::OrdMap::new();
            for (name, id) in &vars {
                let key = Value::var_trail(name.clone(), id.clone());
                let val = resolve_value(&scratch, &key);
                map.insert(key, Some(val));
            }
            if unify_term_value(&mut m.subst, &out, &Value::map(map)) {
                Flow::Choice(Cont::QueryJoin {
                    patterns: patterns.to_vec(),
                    indices: indices.to_vec(),
                    base,
                    out,
                    vars,
                })
            } else {
                Flow::Fail // out is unified, not assigned
            }
        }
    }
}

/// `ConstraintKind` → its ident value, for the `db.error.constraint` slot.
/// `Required` maps to `db.schema.attr_required()` for totality: requiredness
/// rides the schema machinery (there is no `db.constraint.required` value).
/// Note the phase-⑤ plan expected `Required` to be unreachable through the
/// write stand-ins, but `db.rs` runs the requiredness check inside
/// `Db::transact`'s `check_constraints` — a declaration that strands an
/// existing member surfaces here (exercised by test).
pub(crate) fn constraint_ident(kind: ConstraintKind) -> uuid::Uuid {
    match kind {
        ConstraintKind::One => crate::idents::DB_CONSTRAINT_ONE,
        ConstraintKind::Unique => crate::idents::DB_CONSTRAINT_UNIQUE,
        ConstraintKind::Required => crate::idents::DB_SCHEMA_ATTR_REQUIRED,
        ConstraintKind::Type => crate::idents::DB_ATTR_TYPE,
        ConstraintKind::Namespace => crate::idents::DB_CONSTRAINT_NAMESPACE,
    }
}

/// The command triples decoder — shared by the base command handler
/// (machine.rs). Takes the materialized triples argument; returns the
/// decoded `(entity, attr, value)` list or the standard throw value.
///
/// Entity and attr slots must be ref values (`ref_id()`); the value slot is
/// any value (groundness is `Db::transact`'s check — assert never binds).
/// Wrong shapes anywhere throw `db.error.type_mismatch("[entity, attr,
/// value]", received)` (a decode problem, not a miss — ADR-0022(g)'s pinned
/// decision); the received name is the offending value's type (a k-item
/// list is a box: the arity detail lives in the expected notation).
pub(crate) fn decode_write_triples(
    subst: &Subst,
    v: &Value,
) -> Result<Vec<(uuid::Uuid, uuid::Uuid, Value)>, Value> {
    let d = deref_value(subst, v);
    let bad = |received: &str| type_mismatch("[entity, attr, value]", received);
    let ValueData::Box { id: list_id, items } = &*d.0 else {
        return Err(bad(d.type_name()));
    };
    if *list_id != crate::idents::LIST {
        return Err(bad(d.type_name()));
    }
    let mut triples = Vec::with_capacity(items.len());
    for item in items {
        let ValueData::Box {
            id: t_id,
            items: triple_items,
        } = &*item.0
        else {
            return Err(bad(item.type_name()));
        };
        if *t_id != crate::idents::LIST || triple_items.len() != 3 {
            return Err(bad(item.type_name()));
        }
        // Slots deref before the shape checks: a variable bound only through
        // a trail chain (an effect's output landing on the unification root
        // — ADR-0066) materializes to an intermediate link, and a raw read
        // would misreport the slot as an unbound var. A slot that derefs to
        // a ref is taken; one that bottoms out unbound still rejects.
        let e_val = deref_value(subst, &triple_items[0]);
        let a_val = deref_value(subst, &triple_items[1]);
        let (Some(e), Some(a)) = (e_val.ref_id(), a_val.ref_id()) else {
            #[cfg(test)]
            eprintln!(
                "DECODE VAR: items={} head0={:?}",
                items.len(),
                items.get(0).map(|x| x.type_name())
            );
            let offending = if e_val.ref_id().is_none() {
                &e_val
            } else {
                &a_val
            };
            return Err(bad(offending.type_name()));
        };
        // Ground-before-assert at the predicate layer (database.md: "a transaction
        // never contains an unbound var; every variable must materialize
        // before assert"): fully resolve the value slot, then reject any
        // remaining var leaf that is not a STORED varref. `Value::ground()`
        // alone cannot do this — an unbound predicate variable materializes to
        // an id-carrying trail, which the value model counts as ground — and
        // `resolved()` rejects too much: the define migration (ADR-0063
        // decision 5) gave varrefs-as-data their first producer, so the
        // scoped/live id space (ADR-0059 decision 5) is the discriminator —
        // a scoped leaf is parsed code (storable), an unscoped leaf an
        // unmaterialized variable (assert never binds).
        let rv = resolve_value(subst, &triple_items[2]);
        if !storable(&rv) {
            return Err(type_mismatch("ground", "var"));
        }
        triples.push((e, a, rv));
    }
    Ok(triples)
}

/// The typed command's batch decoder (ADR-0059) — the `db.command.commit`
/// base handler's input half. Each batch item is a 4-item list `[op,
/// entity, attr, value]`: the stored datom shape minus its transaction slot,
/// the op explicit so one transaction can carry the retracts its
/// cardinality-one asserts require (ADR-0009). The op slot is a 0-item box
/// matched by name through the ident table (`db.op.assert` / `db.op.retract`
/// — the base handlers' name-match convention, glossary-stored v7 ids and
/// machine derivations alike). Entity and attr slots must be ref values; the
/// value slot must be ground (assert never binds). Wrong shapes throw
/// `db.error.type_mismatch` carrying the expected notation, mirroring
/// `decode_write_triples`.
pub(crate) fn decode_op_batch(
    subst: &Subst,
    idents: &crate::interp::printer::Idents,
    v: &Value,
) -> Result<Vec<(Op, uuid::Uuid, uuid::Uuid, Value)>, Value> {
    let d = deref_value(subst, v);
    let bad = |received: &str| type_mismatch("[[op, entity, attr, value]]", received);
    let ValueData::Box { id: list_id, items } = &*d.0 else {
        return Err(bad(d.type_name()));
    };
    if *list_id != crate::idents::LIST {
        return Err(bad(d.type_name()));
    }
    let mut batch = Vec::with_capacity(items.len());
    for item in items {
        let ValueData::Box {
            id: t_id,
            items: quad_items,
        } = &*item.0
        else {
            return Err(bad(item.type_name()));
        };
        if *t_id != crate::idents::LIST || quad_items.len() != 4 {
            return Err(bad(item.type_name()));
        }
        let op = match deref_value(subst, &quad_items[0]).resolve_box() {
            Ok((op_head, op_items)) if op_items.is_empty() => match idents.name(&op_head) {
                Some("db.op.assert") => Op::Assert,
                Some("db.op.retract") => Op::Retract,
                _ => return Err(bad("the op box")),
            },
            _ => return Err(bad(quad_items[0].type_name())),
        };
        // Same deref discipline as decode_write_triples (ADR-0066): a var
        // bound through a trail chain materializes to an intermediate link,
        // so the entity and attr slots deref like the op slot does.
        let e_val = deref_value(subst, &quad_items[1]);
        let a_val = deref_value(subst, &quad_items[2]);
        let (Some(e), Some(a)) = (e_val.ref_id(), a_val.ref_id()) else {
            #[cfg(test)]
            eprintln!(
                "DECODE VAR: items={} head0={:?}",
                items.len(),
                items.get(0).map(|x| x.type_name())
            );
            let offending = if e_val.ref_id().is_none() {
                &e_val
            } else {
                &a_val
            };
            return Err(bad(offending.type_name()));
        };
        let rv = resolve_value(subst, &quad_items[3]);
        if !storable(&rv) {
            return Err(type_mismatch("ground", "var"));
        }
        batch.push((op, e, a, rv));
    }
    Ok(batch)
}

/// A `TxError` from the write path as a standard throw value — the base
/// command handler's error surface (ADR-0049 decision 7: decode errors
/// throw `db.error.type_mismatch`, engine rejection throws
/// `db.error.constraint`; constraint enforcement is integrity, not
/// approval, and its rejections are unchanged by the flow).
pub(crate) fn write_tx_error(e: TxError) -> Value {
    match e {
        TxError::NonGroundValue { .. } => type_mismatch("ground", "var"),
        TxError::ConstraintViolation {
            entity,
            attribute,
            constraint,
        } => constraint_violation(entity, attribute, constraint_ident(constraint)),
        TxError::Storage(detail) => storage_error(detail),
    }
}

/// `db.transact/2` / `db.retract/2` — the command vocabulary's generic
/// write (T4.2, ADR-0049 decision 1): `db.transact(tx, triples)` —
/// outputs-first tx slot (ADR-0006), the triples batch (3-item `[entity,
/// attr, value]` list boxes; the DB-notation triple has no concrete-syntax
/// reading yet — #2 territory — so the list form is the v1 notation) in
/// tail position. The bare call dispatches as a builtin that SENDS the
/// command through the channel (`log`'s mechanic): the native root base
/// handler approves by performing the transaction (decision 2's default
/// approver), and a user `provide` on the head interposes innermost-first
/// as a policy scope — veto by failure (head-match commitment: zero
/// solutions, nothing committed), loud decline by throw, delegation by
/// re-send (skip-self reaches the base handler). Materialization failure
/// (non-ground map key) is predicate failure (ADR-0004), as for every
/// send-through builtin. Cancellation rides the send boundary (decision 8
/// — the send observes the flag/deadline before any receiver is
/// consulted).
pub fn db_write2(m: &mut Machine, args: &[Term], _cont: Option<&Cont>, op: Op) -> Flow {
    let Some(tx) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    let Some(triples) = materialize(&m.subst, &args[1]) else {
        return Flow::Fail;
    };
    let head = match op {
        Op::Assert => crate::idents::id("db.transact"),
        Op::Retract => crate::idents::id("db.retract"),
    };
    m.send(crate::value::Value::box_(head, vec![tx, triples]))
}

/// `db.command.commit/3` — the typed command's commit (ADR-0059, the
/// ADR-0049 decision 3 typed-command case landed): the bare call dispatches
/// as a builtin that SENDS through the channel (the generic write's
/// mechanic) — the base handler decodes the command box and the op-tagged
/// batch, commits exactly one transaction, and stamps it with the command
/// box verbatim; the committed transaction's id binds the outputs-first tx
/// slot. Heads reserved so a user clause can never split-brain the write; a
/// policy provide on the head interposes instead (veto / decline /
/// delegation, ADR-0049 decision 1). The in-language executor is the
/// glossary's `db.command.execute` — this is the channel half it hands to.
pub fn db_command_commit3(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(tx) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    let Some(cmd) = materialize(&m.subst, &args[1]) else {
        return Flow::Fail;
    };
    let Some(batch) = materialize(&m.subst, &args[2]) else {
        return Flow::Fail;
    };
    let head = crate::idents::id("db.command.commit");
    m.send(crate::value::Value::box_(head, vec![tx, cmd, batch]))
}

/// `db.command.commit/4` — the grouped typed-command commit (ADR-0265):
/// the token rides as a separate fourth argument beside the unchanged
/// command box and batch, carried in the send box's trailing slot so policy
/// scopes keep their 3-item contract while the base handler records
/// `db.tx.group` beside the command stamp.
pub fn db_command_commit4(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(tx) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail;
    };
    let Some(cmd) = materialize(&m.subst, &args[1]) else {
        return Flow::Fail;
    };
    let Some(batch) = materialize(&m.subst, &args[2]) else {
        return Flow::Fail;
    };
    let Some(group) = materialize(&m.subst, &args[3]) else {
        return Flow::Fail;
    };
    let head = crate::idents::id("db.command.commit");
    m.send(crate::value::Value::box_(head, vec![tx, cmd, batch, group]))
}

// The standard doc view (`ui.doc.view(out, doc, width)` — browser.md
// "Views"; wave 4 item 7.8): db.doc structured text (ADR-0035) laid out as
// an element tree — one section per block, `ui.text` fragments positioned
// per line, the protocol wrap rule (greedy, break on spaces) extended to
// runs: the block's inline content flattens to (grapheme, role) pairs, words
// split on spaces of the concatenated text, and each line re-merges into
// same-role fragments. Markup is semantic: the role-to-style table is
// glossary data (`ui.doc.style.*`, resolved at draw time like any style),
// em/strong are identity styling (the compiled faces have no bold/italic
// variants), code and links ride the tone slot, and links underline
// provisionally (a 1px line on the baseline row). `text.link`'s
// entity targets synthesize their labels from `db.ident` (ADR-0035);
// unresolved names render as the empty label — inert per the vocabulary's
// own ruling. Layout is derived from the published metrics (ADR-0056) and
// pinned by the doc gallery's board golden
// (docs/screenshots/demo.board.text.png, ADR-0065).

/// The doc view's layout constants (ADR-0056, ADR-0069): the sizes the
/// `ui.doc.style.*` entities carry — body at the body face's native 1×
/// (14px line height), headings at the headline family's large cut's native
/// 1× (32px line height); keep the two in sync, the entities are the
/// restyling surface and these are the measuring surface. Every other
/// spacing derives from the published metrics: gaps and indents in body
/// line multiples, the link underline on the baseline row.
const DOC_BODY_SIZE: f64 = 14.0;
const DOC_HEADING_SIZE: f64 = 32.0;

/// The view's layout resources: the published metrics for the two roles
/// plus the derived spacings (one body line between blocks and after a
/// heading, a two-line item indent, a 3/8-line bullet dash). The body role
/// is a parameter — the default table style's bundled metrics in the 3-arg
/// form, the body-style parameter's strict metrics in the 4-arg form — so
/// the body style entity rides alongside (the fragments' style),
/// resolved by the same walk that produced the metrics.
struct DocLayout {
    body: crate::render::font::FontMetrics,
    body_style: uuid::Uuid,
    heading: crate::render::font::FontMetrics,
    gap: f64,
    heading_extra: f64,
    indent: f64,
    bullet_len: f64,
}

fn doc_layout(body: crate::render::font::FontMetrics, body_style: uuid::Uuid) -> DocLayout {
    let heading = crate::render::font::bundled_metrics("headline_large", DOC_HEADING_SIZE);
    let line = body.line_height;
    DocLayout {
        gap: line,
        heading_extra: line,
        indent: 2.0 * line,
        bullet_len: 0.375 * line,
        body,
        body_style,
        heading,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DocRole {
    Body,
    Code,
    Link,
}

#[derive(Clone, Debug)]
struct DocGlyph {
    g: String,
    role: DocRole,
    /// The link occurrence (index into the document's link-target table)
    /// for Link-role glyphs; `None` for non-link runs.
    link: Option<usize>,
}

enum DocBlock {
    Para(Vec<DocGlyph>),
    Heading(Vec<DocGlyph>),
    Items(Vec<Vec<DocGlyph>>),
}

/// The glossary ids the view's output references — element heads, the
/// property attrs its props maps key on, the block/inline vocabulary, and
/// the role-style table. Resolved per call from the session's `db.ident`
/// records (ADR-0023: database wins); a bare session without the glossary
/// throws `does_not_exist`. A few ids (the rect triple, two role styles)
/// are resolved but unread today — the doc view draws no rect and no
/// code/link-distinguished styles yet; resolving them keeps the presence
/// check total (a missing glossary entry throws here) and the vocabulary
/// complete in one place.
#[allow(dead_code)]
struct DocVocab {
    section: uuid::Uuid,
    text: uuid::Uuid,
    line: uuid::Uuid,
    rect: uuid::Uuid,
    point: uuid::Uuid,
    size: uuid::Uuid,
    section_position: uuid::Uuid,
    section_size: uuid::Uuid,
    text_position: uuid::Uuid,
    text_style: uuid::Uuid,
    line_style_attr: uuid::Uuid,
    rect_position: uuid::Uuid,
    rect_size: uuid::Uuid,
    rect_style: uuid::Uuid,
    para: uuid::Uuid,
    heading: uuid::Uuid,
    items: uuid::Uuid,
    code: uuid::Uuid,
    em: uuid::Uuid,
    strong: uuid::Uuid,
    link: uuid::Uuid,
    style_body: uuid::Uuid,
    style_heading: uuid::Uuid,
    style_code: uuid::Uuid,
    style_link: uuid::Uuid,
    style_underline: uuid::Uuid,
    style_marker: uuid::Uuid,
    doc_link: uuid::Uuid,
}

fn doc_vocab(m: &Machine, name: &str, arity: usize) -> Result<DocVocab, Flow> {
    let get = |key: &str| -> Result<uuid::Uuid, Flow> {
        m.checkout
            .entities_by_value(crate::idents::DB_IDENT, &Value::string(key.to_string()))
            .first()
            .copied()
            .ok_or_else(|| Flow::Throw(does_not_exist(name, arity)))
    };
    Ok(DocVocab {
        section: get("ui.section")?,
        text: get("ui.text")?,
        line: get("ui.line")?,
        rect: get("ui.rect")?,
        point: get("point")?,
        size: get("size")?,
        section_position: get("ui.section.position")?,
        section_size: get("ui.section.size")?,
        text_position: get("ui.text.position")?,
        text_style: get("ui.text.style")?,
        line_style_attr: get("ui.line.style")?,
        rect_position: get("ui.rect.position")?,
        rect_size: get("ui.rect.size")?,
        rect_style: get("ui.rect.style")?,
        para: get("text.para")?,
        heading: get("text.heading")?,
        items: get("text.items")?,
        code: get("text.code")?,
        em: get("text.em")?,
        strong: get("text.strong")?,
        link: get("text.link")?,
        style_body: get("ui.doc.style.body")?,
        style_heading: get("ui.doc.style.heading")?,
        style_code: get("ui.doc.style.code")?,
        style_link: get("ui.doc.style.link")?,
        style_underline: get("ui.doc.style.underline")?,
        style_marker: get("ui.doc.style.marker")?,
        doc_link: get("ui.doc.link")?,
    })
}

fn doc_pos(vocab: &DocVocab, x: f64, y: f64) -> Value {
    Value::box_(vocab.point, vec![Value::float(x), Value::float(y)])
}

/// A props map keyed by property attr refs.
fn doc_props(props: Vec<(uuid::Uuid, Value)>) -> Value {
    let mut map = im::OrdMap::new();
    for (k, v) in props {
        map = map.update(Value::box_(k, Vec::new()), Some(v));
    }
    Value::map(map)
}

/// `ui.text` element: one positioned fragment in one style.
fn doc_text_el(vocab: &DocVocab, x: f64, y: f64, style: uuid::Uuid, text: &str) -> Value {
    Value::box_(
        vocab.text,
        vec![
            doc_props(vec![
                (vocab.text_position, doc_pos(vocab, x, y)),
                (vocab.text_style, Value::box_(style, Vec::new())),
            ]),
            Value::string(text.to_string()),
        ],
    )
}

/// `ui.line` element: the underline/bullet workhorse.
fn doc_line_el(vocab: &DocVocab, x0: f64, y: f64, x1: f64, style: uuid::Uuid) -> Value {
    Value::box_(
        vocab.line,
        vec![
            doc_props(vec![(
                vocab.line_style_attr,
                Value::box_(style, Vec::new()),
            )]),
            doc_pos(vocab, x0, y),
            doc_pos(vocab, x1, y),
        ],
    )
}

/// One link fragment region: `ui.doc.link(target, index, position, size)`
/// (ADR-0201). Position and size are in the doc layout's coordinate frame
/// (the `ui.doc.view` output section's origin); fragments of one link share
/// its occurrence index and target.
fn doc_link_el(
    vocab: &DocVocab,
    target: &Value,
    index: usize,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Value {
    Value::box_(
        vocab.doc_link,
        vec![
            target.clone(),
            Value::int(index as i64),
            doc_pos(vocab, x, y),
            Value::box_(vocab.size, vec![Value::float(w), Value::float(h)]),
        ],
    )
}

/// A block section at `(0, y)` sized `(width, h)` over `children`.
fn doc_block_el(vocab: &DocVocab, y: f64, width: f64, h: f64, children: Vec<Value>) -> Value {
    Value::box_(
        vocab.section,
        vec![
            doc_props(vec![
                (vocab.section_position, doc_pos(vocab, 0.0, y)),
                (
                    vocab.section_size,
                    Value::box_(vocab.size, vec![Value::float(width), Value::float(h)]),
                ),
            ]),
            Value::list(children),
        ],
    )
}

/// Pushes one glyph, carrying the link occurrence only for Link-role runs
/// (a code run inside a link label is not underlined, so it is not a link
/// region either).
fn doc_push_glyph(out: &mut Vec<DocGlyph>, g: &str, role: DocRole, link: Option<usize>) {
    out.push(DocGlyph {
        g: g.to_string(),
        role,
        link: if role == DocRole::Link { link } else { None },
    });
}

/// Flattens one inline-content value into (grapheme, role) glyphs. `role`
/// is the enclosing role: em/strong are identity (inherit), code forces
/// Code (verbatim), link forces Link for its label runs. Each `text.link`
/// occurrence is assigned the next link index and its target recorded in
/// `links`, so layout can expose the per-link regions without changing the
/// passive glyph/fragment output.
fn doc_flatten_inline(
    m: &mut Machine,
    v: &Value,
    role: DocRole,
    link: Option<usize>,
    vocab: &DocVocab,
    links: &mut Vec<Value>,
    out: &mut Vec<DocGlyph>,
) -> Result<(), Flow> {
    match &*v.0 {
        // the plain run — the common case
        ValueData::String(s) => {
            for g in s.graphemes(true) {
                doc_push_glyph(out, g, role, link);
            }
            Ok(())
        }
        ValueData::Box { id, items } => {
            let owned = items.into_iter().collect::<Vec<_>>();
            if *id == vocab.code {
                let Some(slot) = owned.first() else {
                    return Err(Flow::Throw(type_mismatch(
                        "text.code with a string slot",
                        "0 items",
                    )));
                };
                let s = slot
                    .resolve_string()
                    .map_err(|_| Flow::Throw(type_mismatch("string", slot.type_name())))?;
                for g in s.graphemes(true) {
                    doc_push_glyph(out, g, DocRole::Code, None);
                }
                return Ok(());
            }
            if *id == vocab.link {
                let idx = links.len();
                return match owned.len() {
                    1 => {
                        let label = doc_link_target_label(m, &owned[0])?;
                        links.push(owned[0].clone());
                        for g in label.graphemes(true) {
                            doc_push_glyph(out, g, DocRole::Link, Some(idx));
                        }
                        Ok(())
                    }
                    2 => {
                        links.push(owned[0].clone());
                        doc_flatten_list(m, &owned[1], DocRole::Link, Some(idx), vocab, links, out)
                    }
                    n => Err(Flow::Throw(type_mismatch(
                        "text.link with 1 or 2 items",
                        &n.to_string(),
                    ))),
                };
            }
            if *id == vocab.em || *id == vocab.strong {
                // identity styling: content inherits the enclosing role
                let Some(slot) = owned.first() else {
                    return Err(Flow::Throw(type_mismatch("inline content", "0 items")));
                };
                return doc_flatten_list(m, slot, role, link, vocab, links, out);
            }
            Err(Flow::Throw(type_mismatch("inline content", v.type_name())))
        }
        _ => Err(Flow::Throw(type_mismatch("inline content", v.type_name()))),
    }
}

/// `text.link`'s one-slot form: the label is synthesized from the target —
/// a 0-item box targets an entity (label = its `db.ident` name), a string
/// targets a document (label = the locator itself). Unresolved names give
/// the empty label: the run renders nothing — inert, per the vocabulary.
fn doc_link_target_label(m: &mut Machine, target: &Value) -> Result<String, Flow> {
    match &*target.0 {
        ValueData::Box { id, items } if items.is_empty() => {
            Ok(m.idents.name(id).map(str::to_string).unwrap_or_default())
        }
        ValueData::String(s) => Ok(s.clone()),
        _ => Err(Flow::Throw(type_mismatch(
            "link target",
            target.type_name(),
        ))),
    }
}

/// A block's inline content: a list of inline-content values.
fn doc_flatten_list(
    m: &mut Machine,
    v: &Value,
    role: DocRole,
    link: Option<usize>,
    vocab: &DocVocab,
    links: &mut Vec<Value>,
    out: &mut Vec<DocGlyph>,
) -> Result<(), Flow> {
    let (id, items) = v
        .resolve_box()
        .map_err(|_| Flow::Throw(type_mismatch("inline content list", v.type_name())))?;
    if id != crate::idents::LIST {
        return Err(Flow::Throw(type_mismatch(
            "inline content list",
            v.type_name(),
        )));
    }
    for it in items {
        doc_flatten_inline(m, &it, role, link, vocab, links, out)?;
    }
    Ok(())
}

/// Parses the normalized document (block list) into typed blocks and
/// collects the document's link-target table in occurrence order.
fn doc_blocks(
    m: &mut Machine,
    doc: &Value,
    vocab: &DocVocab,
) -> Result<(Vec<DocBlock>, Vec<Value>), Flow> {
    let (head, items) = doc
        .resolve_box()
        .map_err(|_| Flow::Throw(type_mismatch("document block list", doc.type_name())))?;
    if head != crate::idents::LIST {
        return Err(Flow::Throw(type_mismatch(
            "document block list",
            doc.type_name(),
        )));
    }
    let mut blocks = Vec::new();
    let mut links = Vec::new();
    for b in items {
        let (bh, bitems) = b
            .resolve_box()
            .map_err(|_| Flow::Throw(type_mismatch("document block", b.type_name())))?;
        let owned = bitems.into_iter().collect::<Vec<_>>();
        if bh == vocab.para || bh == vocab.heading {
            let Some(slot) = owned.first() else {
                return Err(Flow::Throw(type_mismatch("document block", "0 items")));
            };
            let mut glyphs = Vec::new();
            doc_flatten_list(m, slot, DocRole::Body, None, vocab, &mut links, &mut glyphs)?;
            blocks.push(if bh == vocab.para {
                DocBlock::Para(glyphs)
            } else {
                DocBlock::Heading(glyphs)
            });
        } else if bh == vocab.items {
            let Some(slot) = owned.first() else {
                return Err(Flow::Throw(type_mismatch("document block", "0 items")));
            };
            let (ih, iitems) = slot
                .resolve_box()
                .map_err(|_| Flow::Throw(type_mismatch("item list", slot.type_name())))?;
            if ih != crate::idents::LIST {
                return Err(Flow::Throw(type_mismatch("item list", slot.type_name())));
            }
            let mut parsed = Vec::new();
            for item in iitems {
                let mut glyphs = Vec::new();
                doc_flatten_list(
                    m,
                    &item,
                    DocRole::Body,
                    None,
                    vocab,
                    &mut links,
                    &mut glyphs,
                )?;
                parsed.push(glyphs);
            }
            blocks.push(DocBlock::Items(parsed));
        } else {
            return Err(Flow::Throw(type_mismatch("document block", b.type_name())));
        }
    }
    Ok((blocks, links))
}

/// The wrap rule extended to runs (the reference `wrap`'s greedy contract,
/// over concatenated text): words split on U+0020, a word joins the line
/// iff line + space + word fits the column in measured advances, an
/// over-long word overflows alone on its own line. Word separators carry
/// the preceding glyph's role; empty words are boundaries, never content.
fn doc_wrap(
    glyphs: &[DocGlyph],
    m: &crate::render::font::FontMetrics,
    width: f64,
) -> Vec<Vec<DocGlyph>> {
    let space = crate::render::font::advance(m, " ");
    let word_width = |w: &[DocGlyph]| -> f64 {
        w.iter()
            .map(|g| crate::render::font::advance(m, &g.g))
            .sum()
    };
    let mut words: Vec<Vec<DocGlyph>> = vec![Vec::new()];
    for g in glyphs {
        if g.g == " " {
            if !words.last().unwrap().is_empty() {
                words.push(Vec::new());
            }
        } else {
            words.last_mut().unwrap().push(g.clone());
        }
    }
    words.retain(|w| !w.is_empty());
    let mut lines: Vec<Vec<DocGlyph>> = Vec::new();
    let mut cur: Vec<DocGlyph> = Vec::new();
    let mut cur_width = 0.0;
    for w in words {
        let w_width = word_width(&w);
        if cur.is_empty() {
            cur = w;
            cur_width = w_width;
        } else if cur_width + space + w_width <= width {
            let prev = cur.last().unwrap();
            let role = prev.role;
            let link = prev.link;
            cur.push(DocGlyph {
                g: " ".to_string(),
                role,
                link,
            });
            cur.extend(w);
            cur_width += space + w_width;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = w;
            cur_width = w_width;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Merges a line's glyphs into same-role fragments.
fn doc_fragments(line: &[DocGlyph]) -> Vec<(String, DocRole)> {
    let mut frags: Vec<(String, DocRole)> = Vec::new();
    for g in line {
        match frags.last_mut() {
            Some((s, r)) if *r == g.role => s.push_str(&g.g),
            _ => frags.push((g.g.clone(), g.role)),
        }
    }
    frags
}

/// One laid-out line of fragments at `(x0, y)` — link fragments underline
/// on the baseline row, the line's measured extent.
fn doc_line_elements(
    m: &crate::render::font::FontMetrics,
    line: &[DocGlyph],
    x0: f64,
    y: f64,
    text_style: uuid::Uuid,
    vocab: &DocVocab,
) -> Vec<Value> {
    let mut els = Vec::new();
    let mut x = x0;
    for (frag, role) in doc_fragments(line) {
        let w = crate::render::font::measure(&frag, m);
        els.push(doc_text_el(vocab, x, y, text_style, &frag));
        if role == DocRole::Link {
            let style = vocab.style_underline;
            els.push(doc_line_el(vocab, x, y + m.ascent, x + w - 1.0, style));
        }
        x += w;
    }
    els
}

/// The link-region reader over one laid-out line: walks the same role
/// fragments in the same order as [`doc_line_elements`] (so x positions
/// agree with paint), then subdivides each Link-role fragment by its link
/// occurrence. Coordinates are in the document's layout frame: `x0` and
/// `abs_y` already include the block/item origin, `line_height` is the
/// role's line height.
#[allow(clippy::too_many_arguments)]
fn doc_line_link_regions(
    m: &crate::render::font::FontMetrics,
    line: &[DocGlyph],
    x0: f64,
    abs_y: f64,
    line_height: f64,
    vocab: &DocVocab,
    links_table: &[Value],
    out: &mut Vec<Value>,
) {
    let mut x = x0;
    let mut i = 0;
    while i < line.len() {
        let role = line[i].role;
        let mut j = i;
        let mut frag = String::new();
        while j < line.len() && line[j].role == role {
            frag.push_str(&line[j].g);
            j += 1;
        }
        let w = crate::render::font::measure(&frag, m);
        if role == DocRole::Link {
            let mut p = i;
            let mut prefix_len = 0usize;
            while p < j {
                if let Some(idx) = line[p].link {
                    let start = prefix_len;
                    let mut run = String::new();
                    while p < j && line[p].link == Some(idx) {
                        run.push_str(&line[p].g);
                        prefix_len += line[p].g.len();
                        p += 1;
                    }
                    if let Some(target) = links_table.get(idx) {
                        let off = crate::render::font::measure(&frag[..start], m);
                        let rw = crate::render::font::measure(&run, m);
                        out.push(doc_link_el(
                            vocab,
                            target,
                            idx,
                            x + off,
                            abs_y,
                            rw,
                            line_height,
                        ));
                    }
                } else {
                    prefix_len += line[p].g.len();
                    p += 1;
                }
            }
        }
        x += w;
        i = j;
    }
}

/// Lays one block out as a section at `(0, y)`; returns the element and the
/// block's height. Link regions collected into `out_links` are in the doc
/// root's frame already (`y` is the block's global y).
fn doc_layout_block(
    vocab: &DocVocab,
    layout: &DocLayout,
    block: &DocBlock,
    y: f64,
    width: f64,
    links_table: &[Value],
    out_links: &mut Vec<Value>,
) -> (Value, f64) {
    match block {
        DocBlock::Para(glyphs) => {
            let lines = doc_wrap(glyphs, &layout.body, width);
            let h = lines.len() as f64 * layout.body.line_height;
            let mut els = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let ly = i as f64 * layout.body.line_height;
                els.extend(doc_line_elements(
                    &layout.body,
                    line,
                    0.0,
                    ly,
                    layout.body_style,
                    vocab,
                ));
                doc_line_link_regions(
                    &layout.body,
                    line,
                    0.0,
                    y + ly,
                    layout.body.line_height,
                    vocab,
                    links_table,
                    out_links,
                );
            }
            (doc_block_el(vocab, y, width, h, els), h)
        }
        DocBlock::Heading(glyphs) => {
            let lines = doc_wrap(glyphs, &layout.heading, width);
            let h = lines.len() as f64 * layout.heading.line_height;
            let mut els = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let ly = i as f64 * layout.heading.line_height;
                els.extend(doc_line_elements(
                    &layout.heading,
                    line,
                    0.0,
                    ly,
                    vocab.style_heading,
                    vocab,
                ));
                doc_line_link_regions(
                    &layout.heading,
                    line,
                    0.0,
                    y + ly,
                    layout.heading.line_height,
                    vocab,
                    links_table,
                    out_links,
                );
            }
            (doc_block_el(vocab, y, width, h, els), h)
        }
        DocBlock::Items(items) => {
            let mut els = Vec::new();
            let mut iy = 0.0;
            for item in items {
                // the bullet marker: a short dash at the first line's mid
                els.push(doc_line_el(
                    vocab,
                    0.0,
                    iy + layout.body.ascent * 0.5,
                    layout.bullet_len - 1.0,
                    vocab.style_marker,
                ));
                let lines = doc_wrap(item, &layout.body, width - layout.indent);
                for (i, line) in lines.iter().enumerate() {
                    let ly = iy + i as f64 * layout.body.line_height;
                    els.extend(doc_line_elements(
                        &layout.body,
                        line,
                        layout.indent,
                        ly,
                        layout.body_style,
                        vocab,
                    ));
                    doc_line_link_regions(
                        &layout.body,
                        line,
                        layout.indent,
                        y + ly,
                        layout.body.line_height,
                        vocab,
                        links_table,
                        out_links,
                    );
                }
                iy += lines.len() as f64 * layout.body.line_height;
            }
            (doc_block_el(vocab, y, width, iy, els), iy)
        }
    }
}

/// The shared doc layout core for `ui.doc.view` and `ui.doc.links`: lays
/// the normalized document out once and returns the element tree and the
/// per-link fragment records (`ui.doc.link(target, index, position, size)`)
/// produced by the same wrap/layout walk.
fn doc_layout_render(m: &mut Machine, args: &[Term], name: &str) -> Result<(Value, Value), Flow> {
    let Some(doc) = materialize(&m.subst, &args[1]) else {
        return Err(Flow::Fail);
    };
    let doc = deref_value(&m.subst, &doc);
    let Some(wv) = materialize(&m.subst, &args[2]) else {
        return Err(Flow::Fail);
    };
    let wv = deref_value(&m.subst, &wv);
    let ValueData::Float(width) = &*wv.0 else {
        return Err(Flow::Throw(type_mismatch("float", wv.type_name())));
    };
    if !width.is_finite() || *width < 0.0 {
        return Err(Flow::Throw(type_mismatch(
            "non-negative float width",
            "out of range",
        )));
    }
    let width = *width;
    let vocab = doc_vocab(m, name, args.len())?;
    // The body role: the 3-arg form lays out with the table style's bundled
    // metrics (the entities are the restyling surface, these the measuring
    // surface — the two stay in sync by convention); the 4-arg form resolves
    // the parameter strictly and rides its metrics and entity together.
    let (body_style, body) = if args.len() == 4 {
        style_entity_metrics(m, &args[3])?
    } else {
        (
            vocab.style_body,
            crate::render::font::bundled_metrics("body", DOC_BODY_SIZE),
        )
    };
    let (blocks, links_table) = doc_blocks(m, &doc, &vocab)?;
    let mut children = Vec::new();
    let mut link_regions = Vec::new();
    let mut y = 0.0;
    let layout = doc_layout(body, body_style);
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            y += layout.gap;
            if matches!(block, DocBlock::Heading(_)) {
                y += layout.heading_extra;
            }
        }
        let (el, h) = doc_layout_block(
            &vocab,
            &layout,
            block,
            y,
            width,
            &links_table,
            &mut link_regions,
        );
        children.push(el);
        y += h;
    }
    let root = doc_block_el(&vocab, 0.0, width, y, children);
    Ok((root, Value::list(link_regions)))
}

/// `ui.doc.view` — `ui.doc.view(out, doc, width)` (the 3-arg form) and
/// `ui.doc.view(out, doc, width, body_style)` (the 4-arg overload, the
/// `ord.lt` precedent): `doc` is the *normalized* document form (a block
/// list; callers lift bare strings with `text.of` first, ADR-0035), `width`
/// the column in logical pixels. Binds `out` to one `ui.section` element —
/// position (0,0), size `(width, computed height)`, children one section
/// per block — ready to splice into a parent's children list.
///
/// The body role's style and layout metrics come from the role table in the
/// 3-arg form (which delegates to the 4-arg with `ui.doc.style.body()`),
/// from the parameter in the 4-arg form: strict `style_metrics` resolution
/// (the `font.measure` posture — a non-entity style, a dangling instance
/// ref, a missing face or size attr throw), the derived spacings (gap,
/// indent, bullet) recomputed from the parameter's line height by the same
/// formulas. Code and links keep the role table's styles; the underline and
/// marker styles are unchanged; em/strong stay identity.
pub fn ui_doc_view(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (root, _links) = match doc_layout_render(m, args, "ui.doc.view") {
        Ok(v) => v,
        Err(f) => return f,
    };
    let Some(out) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail;
    };
    if unify_values(&mut m.subst, &out, &root) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `ui.doc.links` — `ui.doc.links(out, doc, width)` and the 4-arg
/// `ui.doc.links(out, doc, width, body_style)` overload, the link-region
/// observation half of the doc layout seam (ADR-0201): the same normalized
/// document, width, and optional body-style contract as `ui.doc.view`,
/// binding `out` to the list of `ui.doc.link(target, index, position,
/// size)` records for every live-role link fragment in layout order. One
/// index per `text.link` occurrence (shared by all fragments a wrapped link
/// produces); positions/sizes are in the doc root's coordinate frame.
pub fn ui_doc_links(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let (_root, links) = match doc_layout_render(m, args, "ui.doc.links") {
        Ok(v) => v,
        Err(f) => return f,
    };
    let Some(out) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail;
    };
    if unify_values(&mut m.subst, &out, &links) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// `ui.field.wrap(out, buffer, width, style)` (ADR-0247): the multiline
/// field's wrap/line observation seam, beside `ui.doc.view`. Binds `out` to
/// the ordered list of `ui.field.line(start, end, text)` records for the
/// buffer — hard newlines split first, each hard line greedy-wrapped on
/// spaces against `width` and the style's published metrics, source ranges
/// half-open grapheme indices, `text` the exact source slice. Empty buffer,
/// blank lines, and a trailing newline's final line each yield a record.
/// Shared by the field's render, hit-test, caret, selection, and scroll
/// walks; parity with the doc paragraph rule is the greedy fit and overlong
/// token, with editing-faithful spaces and hard-line preservation (the
/// record's stated extension).
pub fn ui_field_wrap(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let tv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let text = match tv.resolve_string() {
        Ok(s) => s.to_string(),
        Err(_) => return Flow::Throw(type_mismatch("string", tv.type_name())),
    };
    let wv = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Float(width) = &*wv.0 else {
        return Flow::Throw(type_mismatch("float", wv.type_name()));
    };
    if !width.is_finite() || *width < 0.0 {
        return Flow::Throw(type_mismatch("non-negative float width", "out of range"));
    }
    let metrics = match style_metrics(m, &args[3]) {
        Ok(met) => met,
        Err(f) => return f,
    };
    let line_head = match glossary_ident(m, "ui.field.line") {
        Ok(id) => id,
        Err(f) => return f,
    };
    let lines = crate::render::font::wrap_field(&text, &metrics, *width);
    let values: Vec<Value> = lines
        .into_iter()
        .map(|l| {
            Value::box_(
                line_head,
                vec![
                    Value::int(l.start as i64),
                    Value::int(l.end as i64),
                    Value::string(l.text),
                ],
            )
        })
        .collect();
    let listv = Value::list(values);
    if unify_term_value(&mut m.subst, &args[0], &listv) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

/// The test description (ADR-0072): a stored test clause whose parameters
/// are exactly one ground string carries that string as the test's
/// description — `test("a description"):: … end` compiles to
/// `clause(["a description"], …)` (the paren items being the clause's
/// params), and the runner and view render the description in place of the
/// clause. The description is rendering metadata, not verdict text: it
/// never prefixes a `fail(detail)`. Any other parameter shape — a variable,
/// a non-string, two or more items — is not a description, and the
/// parameterized clause stays not runnable as written.
pub(crate) fn stored_test_description(v: &Value) -> Option<String> {
    let (id, items) = v.resolve_box().ok()?;
    if id != crate::idents::CLAUSE || items.len() != 3 {
        return None;
    }
    let ValueData::Box {
        id: head_id,
        items: params,
    } = &*items[0].0
    else {
        return None;
    };
    if *head_id != crate::idents::LIST || params.len() != 1 {
        return None;
    }
    match &*params[0].0 {
        ValueData::String(s) => Some(s.clone()),
        _ => None,
    }
}

/// The test runner's failure detail for a thrown value (ADR-0071): a
/// `report` renders its message slot (the test clauses' shape), matched
/// **by name** through the ident table — clause-constructed reports carry
/// the glossary's minted v7 id, machine-materialized ones the uuid5
/// derivation, both resolve to the name (ADR-0025's Tier-M migration moved
/// report construction into the test clauses); a standard error renders
/// its message-table text; anything else renders display-style. The
/// harness (`src/glossary.rs`'s `run_test_attrs`) delegates here, so the
/// cargo gate and the in-language runner cannot drift.
pub(crate) fn test_throw_detail(m: &mut Machine, v: &Value) -> String {
    if let Ok((head, items)) = v.resolve_box() {
        if m.idents.name(&head) == Some("report") && items.len() == 2 {
            if let Ok(msg) = items[0].resolve_string() {
                return msg.to_string();
            }
        }
    }
    m.standard_error_message(v)
        .unwrap_or_else(|| printer::render_display(v, &m.idents))
}

/// `test.run/2` — `test.run(result, predicate)` (ADR-0071): run one test
/// under ADR-0064's per-run rollback — the in-language surface of the
/// glossary test harness's verdict loop. The wrapped predicate follows the
/// `test.ok` convention (call form, inline clause literal, or a variable
/// carrying either); a stored clause value follows the `test()` attr
/// contract (ADR-0072): the zero-parameter shape runs as written, the
/// one-ground-string-parameter shape is a described test whose body runs
/// the same way, and any other parameterized clause is not runnable as
/// written (the harness's strictness, mirrored).
///
/// The description is rendering metadata (ADR-0072): it renders in place
/// of the clause in the runner's report and the view's row, and never
/// touches the verdict — `fail(detail)` carries the raw reason.
///
/// The body enumerates to quiescence against a full-machine snapshot
/// restored afterward — db, both checkouts, the ident table, the entropy
/// source, scheduler residue — so the run leaves no residue and the call
/// is a pure read **by machinery**: view render clauses may run tests
/// (the standard `test.view` is the UI), and determinism holds regardless
/// of what the test effects. `result` binds `ok()` on at least one
/// solution without a throw, `fail(detail)` otherwise — the detail the
/// harness's verdicts verbatim: a thrown `report` renders its message
/// slot, any other throw renders display-style, zero solutions the plain
/// no-solutions line, a parameterized or non-runnable clause its own line.
/// Deterministic: one solution, and it re-runs whole under backtracking
/// (the collect precedent — each re-enumeration is a fresh rollback of the
/// same entry state).
pub fn test_run(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    // The wrapped predicate: the clause-value route applies the harness's
    // zero-parameter shape contract first (the fail(detail) outcome, not a
    // throw — a not-runnable test is a failed test); everything else is
    // wrapped_goal_body's three forms.
    let clause_body: Option<Vec<Predicate>> = 'clause: {
        let Some(v) = materialize(&m.subst, &args[1]) else {
            break 'clause None;
        };
        let d = deref_value(&m.subst, &v);
        let ValueData::Box { id, .. } = &*d.0 else {
            break 'clause None;
        };
        if *id != crate::idents::CLAUSE {
            break 'clause None;
        }
        Some(match stored_clause_body(m, &d) {
            Err(thrown) => return not_runnable(m, &args[0], &thrown),
            Ok((params, body, ..)) if !params.is_empty() => {
                // ADR-0072: one ground string parameter is the description
                // — the runner runs the body like the zero-parameter form.
                // Any other parameterized shape has no call arguments to
                // unify, so it is not runnable as written (a not-runnable
                // test is a failed test).
                if stored_test_description(&d).is_none() {
                    return unify_out(
                        m,
                        &args[0],
                        fail_detail(format!(
                            "test clause has {} parameters (expected none, or one description string)",
                            params.len()
                        )),
                    );
                }
                body
            }
            Ok((_, body, ..)) => body,
        })
    };
    let body = match clause_body {
        Some(body) => body,
        None => match wrapped_goal_body(m, &args[1]) {
            Ok(body) => body,
            Err(thrown) => return not_runnable(m, &args[0], &thrown),
        },
    };
    // ADR-0064: the run plays out against a snapshot of the caller's
    // machine, and its writes — db, entropy draws, ident registrations,
    // scheduler residue — restore before the result unifies. The verdict
    // (and its rendered detail) is captured before the restore, so failure
    // details render against the failing state (the harness's order).
    let snap = m.snapshot();
    let verdict = match m.for_each_solution(body, Vec::new()) {
        Err(thrown) => Some(test_throw_detail(m, &thrown)),
        Ok(entries) if entries.is_empty() => Some("test clause had no solutions".to_string()),
        Ok(_) => None,
    };
    m.restore(snap);
    let result = match verdict {
        None => Value::box_(crate::idents::OK, Vec::new()),
        Some(detail) => Value::box_(crate::idents::FAIL, vec![Value::string(detail)]),
    };
    unify_out(m, &args[0], result)
}

/// The not-runnable outcome: a wrapped predicate that cannot resolve to a
/// body (a malformed shape, a stored clause that fails to lower) is a
/// failed test carrying the rendered reason — the harness's "not runnable"
/// verdict, not a throw.
fn not_runnable(m: &mut Machine, out: &Term, thrown: &Value) -> Flow {
    let detail = format!(
        "test clause is not runnable: {}",
        test_throw_detail(m, thrown)
    );
    unify_out(m, out, fail_detail(detail))
}

/// The result convention's failure box with a rendered detail string
/// (stdlib.md "Booleans, options, and results" — `fail(error)` is the Err
/// reading; the test runner's error is the verdict detail, ADR-0071).
fn fail_detail(detail: String) -> Value {
    Value::box_(crate::idents::FAIL, vec![Value::string(detail)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::lower::lower;
    use crate::parser::parse_top;

    /// The Unicode version is part of the language contract (stdlib.md
    /// "Strings"): segmentation is UAX #29 as of Unicode 17.0.0, and
    /// unicode-segmentation's 1.13.x implements 17.0.0. The exact pin
    /// lives in Cargo.toml (`=1.13.3` — no range, no caret); this test
    /// asserts the lockfile resolved to it, so a dependency bump cannot
    /// silently change `string.length` results.
    #[test]
    fn segmentation_pin_asserts_the_unicode_contract() {
        let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock"))
            .expect("Cargo.lock readable");
        let mut pinned = None;
        let mut lines = lock.lines();
        while let Some(line) = lines.next() {
            if line.trim() == "name = \"unicode-segmentation\"" {
                for l in lines.by_ref() {
                    let t = l.trim();
                    if let Some(v) = t.strip_prefix("version = ") {
                        pinned = Some(v.trim_matches('"').to_string());
                        break;
                    }
                    if t == "[[package]]" {
                        break;
                    }
                }
                break;
            }
        }
        assert_eq!(
            pinned.as_deref(),
            Some("1.13.3"),
            "unicode-segmentation must stay exactly pinned: 1.13.x implements \
             Unicode 17.0.0 (stdlib.md 'Strings'); a bump is a deliberate \
             language-contract change — update the docs and this test together"
        );
    }

    #[test]
    fn does_not_exist_builds_the_standard_box() {
        // phase ④: the dispatch-miss throw joins the ADR-0016 enum —
        // db.error.does_not_exist(name, arity), db.shape([string(), int()])
        let v = does_not_exist("oops", 1);
        let (head, items) = v.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items[0], Value::string("oops".into()));
        assert_eq!(items[1], Value::int(1));
        // division keeps its doubled-slash name as the slot
        let v = does_not_exist("/", 3);
        let (_, items) = v.resolve_box().unwrap();
        assert_eq!(items[0], Value::string("/".into()));
        assert_eq!(items[1], Value::int(3));
    }

    #[test]
    fn stored_clause_body_reconstructs_the_loader_shape() {
        // the loader's compile output: box(clause, [params-list, predicates-list])
        // — the read side rebuilds Predicate::Call forms; builtin heads resolve
        // through Machine::new's seeds, and the whole clause alpha-renames to
        // fresh ids with one map (stored ids are loader-scoped per clause —
        // ADR-0025's idempotent load — so they routinely collide with the
        // consuming predicate's live variables; re-embed renames)
        let m = Machine::new();
        // Fresh (not scoped) fixture ids: same counter space as the
        // reconstruction's fresh ids, so the assert_ne!s below are
        // deterministic (scoped ids are raw small numbers and can collide
        // with an early fresh mint).
        let x = VarId::fresh();
        let min = VarId::fresh();
        let v = Value::box_(
            crate::idents::CLAUSE,
            vec![
                Value::list(vec![
                    Value::var_trail("x".into(), x.clone()),
                    Value::var_trail("min".into(), min.clone()),
                ]),
                Value::list(vec![
                    Value::box_(
                        crate::idents::id(">="),
                        vec![
                            Value::var_trail("x".into(), x.clone()),
                            Value::var_trail("min".into(), min.clone()),
                        ],
                    ),
                    Value::box_(
                        crate::idents::id("range.to"),
                        vec![Value::int(2), Value::int(0), Value::int(3)],
                    ),
                ]),
                // capture pairs (ADR-0033's serialization third item)
                Value::list(vec![]),
            ],
        );
        let (params, body, _slots, _caps) = stored_clause_body(&m, &v).unwrap();
        assert_eq!(params.len(), 2);
        assert_eq!(body.len(), 2);
        let Predicate::Call { head, args } = &body[0] else {
            panic!("expected a call, got {:?}", body[0])
        };
        assert_eq!(head, ">=");
        // the rename preserves co-references with ONE fresh id per stored id:
        // the body's x is the params' x, and both are fresh (distinct from the
        // stored 0/1 and from each other)
        let Term::Var { id: renamed_x, .. } = &args[0] else {
            panic!("expected a var, got {:?}", args[0])
        };
        assert_ne!(*renamed_x, x);
        assert_ne!(*renamed_x, min);
        let Term::Var {
            id: renamed_min, ..
        } = &args[1]
        else {
            panic!("expected a var, got {:?}", args[1])
        };
        assert_ne!(renamed_min, renamed_x);
        let Term::Var { id: param_x, .. } = &params[0] else {
            panic!("expected a var, got {:?}", params[0])
        };
        assert_eq!(*param_x, *renamed_x, "params and body share one scope");
        let Predicate::Call { head, args } = &body[1] else {
            panic!("expected a call, got {:?}", body[1])
        };
        assert_eq!(head, "range.to");
        assert_eq!(args[0], Term::Int(2));

        // unknown head id → the does_not_exist throw (the apply precedent)
        let ghost = uuid::Uuid::now_v7();
        let v = Value::box_(
            crate::idents::CLAUSE,
            vec![
                Value::list(vec![]),
                Value::list(vec![Value::box_(ghost, vec![])]),
                Value::list(vec![]),
            ],
        );
        let (head, _) = stored_clause_body(&m, &v)
            .unwrap_err()
            .resolve_box()
            .unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));

        // a non-call predicate value (the loader produces only call boxes) —
        // honest type_mismatch, not half-understood IR
        let v = Value::box_(
            crate::idents::CLAUSE,
            vec![
                Value::list(vec![]),
                Value::list(vec![Value::int(42)]),
                Value::list(vec![]),
            ],
        );
        let err = stored_clause_body(&m, &v).unwrap_err();
        let (head, items) = err.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("predicate value".into()));

        // not a clause box at all
        let err = stored_clause_body(&m, &Value::int(1)).unwrap_err();
        let (head, _) = err.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
    }

    #[test]
    fn scratch_dump_ir() {
        let items = parse_top("parser.literal(px, @parser.literal(\"a\"))").expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, _) = lower(&items, &mut machine.idents).expect("lower failed");
        println!("IR: {predicate:#?}");
    }

    #[test]
    fn scratch_debug2() {
        for (label, src) in [
            (
                "seq-ok",
                "parser.literal(pa, \"a\"), parser.literal(pb, \"b\"), parser.seq(ps, pa, pb), parse.run(out, ps, \"abc\"), log(out)",
            ),
            (
                "splat",
                "parse.run(out, parser.seq(ps, @parser.literal(\"a\"), @parser.literal(\"b\")), \"abc\"), log(out)",
            ),
            (
                "manual-desugar",
                "parser.literal(t1, \"a\"), parser.literal(t2, \"b\"), parse.run(out, parser.seq(ps, t1, t2), \"abc\"), log(out)",
            ),
            (
                "splat-direct",
                "parser.literal(px, @parser.literal(\"a\")), log(px)",
            ),
            (
                "seq-bfail",
                "parser.literal(pa, \"a\"), parser.literal(pb, \"b\"), parser.seq(ps, pa, pb), parse.run(out, ps, \"ax\"), log(out)",
            ),
        ] {
            println!("== {label}");
            let items = parse_top(src).expect("parse failed");
            let mut machine = Machine::new();
            let (predicate, named) = lower(&items, &mut machine.idents).expect("lower failed");
            for s in machine.ask(predicate, named) {
                match s {
                    Ok(sol) => println!(
                        "OK: {:?}",
                        sol.bindings
                            .iter()
                            .map(|(n, _)| n.clone())
                            .collect::<Vec<_>>()
                    ),
                    Err(v) => println!("THROW: {:?}", v),
                }
            }
        }
    }

    #[test]
    fn constructed_parser_values_render_by_name() {
        let items = parse_top("parser.literal(pm, \"a\")").expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) = lower(&items, &mut machine.idents).expect("lower failed");
        let sols: Vec<_> = machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect();
        let pm = sols[0]
            .as_ref()
            .unwrap()
            .iter()
            .find(|(n, _)| n == "pm")
            .map(|(_, v)| v.clone())
            .unwrap();
        let rendered = printer::render(&pm, &machine.idents);
        assert!(rendered.starts_with("parser("), "{rendered}");
        assert!(rendered.contains("span.of"), "{rendered}");
    }

    // ---- the attr-headed datom pattern (ADR-0120, mechanism ADR-0121) ----

    use crate::interp::lower::lower_with_attrs;

    /// One entry through the real seam: parse, lower against the machine's
    /// recorded-attr snapshot (the REPL path's exact discipline), ask.
    fn run_attr_entry(m: &mut Machine, src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let attrs = m.checkout.recorded_attr_ids();
        let (predicate, named) =
            lower_with_attrs(&items, &mut m.idents, &attrs).expect("lower failed");
        m.ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect()
    }

    /// A machine with recorded attrs `ap.width()`/`ap.height()` carrying
    /// data on two entities — the fixture every equivalence pin reads.
    fn attr_fixture() -> Machine {
        let mut m = Machine::new();
        let runs = run_attr_entry(
            &mut m,
            "db.transact(_, \
             [[ap.a(), ap.width(), 10], \
             [ap.b(), ap.width(), 20], \
             [ap.a(), ap.height(), size(3, 4)], \
             [ap.width(), db.schema(), db.attr()], \
             [ap.height(), db.schema(), db.attr()]])",
        );
        assert!(runs[0].is_ok(), "fixture transact: {:?}", runs[0]);
        m
    }

    fn bindings(runs: &[Result<Vec<(String, Value)>, Value>], name: &str) -> Vec<Value> {
        let mut vs: Vec<Value> = runs
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .map(|b| {
                b.iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| panic!("no binding for {name}"))
            })
            .collect();
        vs.sort();
        vs
    }

    #[test]
    fn attr_pattern_slots_map_entity_first_value_last() {
        let mut m = attr_fixture();
        // Two-slot form ≡ db.datom(e, ap.width(), v) — the identical call.
        let sugared = run_attr_entry(&mut m, "db.datom(ap.width(e, v))");
        let threearg = run_attr_entry(&mut m, "db.datom(e, ap.width(), v)");
        assert_eq!(sugared.len(), 2, "both ap.a@10 and ap.b@20");
        assert_eq!(bindings(&sugared, "e"), bindings(&threearg, "e"));
        assert_eq!(bindings(&sugared, "v"), bindings(&threearg, "v"));
        // One-slot form (entity bound): free value slot.
        let sugared = run_attr_entry(&mut m, "db.datom(ap.width(ap.a(), v))");
        let threearg = run_attr_entry(&mut m, "db.datom(ap.a(), ap.width(), v)");
        assert_eq!(bindings(&sugared, "v"), bindings(&threearg, "v"));
        assert_eq!(bindings(&sugared, "v"), vec![Value::int(10)]);
        // Zero-slot form: the AEVT enumeration shape — everything carrying
        // the attr (`db.datom(width())` ≡ `db.datom(_, width(), _)`).
        let sugared = run_attr_entry(&mut m, "db.datom(ap.width(e))");
        let threearg = run_attr_entry(&mut m, "db.datom(e, ap.width(), _)");
        assert_eq!(bindings(&sugared, "e"), bindings(&threearg, "e"));
        // All-bound probe: membership, like the three-arg spelling.
        let sugared = run_attr_entry(&mut m, "db.datom(ap.width(ap.a(), 10))");
        assert_eq!(sugared.len(), 1, "probe hit");
        let sugared = run_attr_entry(&mut m, "db.datom(ap.width(ap.a(), 11))");
        assert!(sugared.is_empty(), "probe miss: fail-never-error");
    }

    #[test]
    fn attr_pattern_wildcards_and_box_values() {
        let mut m = attr_fixture();
        // `_` in either slot is the ordinary anonymous wildcard.
        let runs = run_attr_entry(&mut m, "db.datom(ap.width(_, 20))");
        assert_eq!(runs.len(), 1, "the _-entity form matches ap.b@20");
        let runs = run_attr_entry(&mut m, "db.datom(ap.width(ap.b(), _))");
        assert_eq!(runs.len(), 1, "the _-value form matches ap.b@20");
        // A box-valued match sits in the value slot as today — the attr
        // reading applies to the outermost head only, never recursively.
        let runs = run_attr_entry(&mut m, "db.datom(ap.height(ap.a(), size(w, h)))");
        assert_eq!(runs.len(), 1);
        assert_eq!(bindings(&runs, "w"), vec![Value::int(3)]);
        assert_eq!(bindings(&runs, "h"), vec![Value::int(4)]);
    }

    #[test]
    fn attr_pattern_in_clause_body_and_comprehension() {
        let mut m = attr_fixture();
        // A clause literal's body lowers through the same goal seam.
        let runs = run_attr_entry(
            &mut m,
            "wide(w):: db.datom(ap.width(w, v)) v > 15 end, wide(x)",
        );
        assert_eq!(
            bindings(&runs, "x"),
            vec![Value::box_(crate::idents::id("ap.b"), vec![])]
        );
        // Comprehension bodies are goal lists too.
        let runs = run_attr_entry(&mut m, "xs = [e for db.datom(ap.width(e))]");
        let xs = bindings(&runs, "xs");
        assert_eq!(xs.len(), 1);
        let (_, items) = xs[0].resolve_box().unwrap();
        assert_eq!(
            items.len(),
            2,
            "the AEVT enumeration shape lists both carriers"
        );
    }

    #[test]
    fn attr_query_pattern_list_lowers_members() {
        let mut m = attr_fixture();
        // Attr-headed members lower to the same db.datom/3 boxes; `out`
        // stays output-first (ADR-0006) — only the members change shape.
        // (Out maps are keyed by id-carrying varrefs whose VarIds are
        // per-lowering, so equivalence compares the solutions' bound
        // values, not the maps whole.)
        let flat = |runs: &[Result<Vec<(String, Value)>, Value>]| -> Vec<Vec<Value>> {
            let mut rs: Vec<Vec<Value>> = runs
                .iter()
                .filter_map(|r| r.as_ref().ok())
                .map(|b| {
                    let out = &b.iter().find(|(n, _)| n == "out").unwrap().1;
                    let mut vs: Vec<Value> = out
                        .resolve_map()
                        .unwrap()
                        .values()
                        .filter_map(|v| v.clone())
                        .collect();
                    vs.sort();
                    vs
                })
                .collect();
            rs.sort();
            rs
        };
        let sugared = run_attr_entry(&mut m, "db.query(out, [ap.width(e, v)])");
        let threearg = run_attr_entry(&mut m, "db.query(out, [db.datom(e, ap.width(), v)])");
        assert_eq!(sugared.len(), 2);
        assert_eq!(flat(&sugared), flat(&threearg));
        // Mixed list: the sugar and the canonical spelling join.
        let out_field = |b: &[(String, Value)], var: &str| -> Value {
            let out = &b.iter().find(|(n, _)| n == "out").unwrap().1;
            let map = out.resolve_map().unwrap();
            for (k, v) in map.iter() {
                let (name, _) = k.resolve_var().expect("varref key");
                if name == var {
                    return v.clone().expect("bound");
                }
            }
            panic!("no {var} key in out");
        };
        let runs = run_attr_entry(
            &mut m,
            "db.query(out, [ap.width(e, v), db.datom(e, ap.height(), s)])",
        );
        assert_eq!(runs.len(), 1, "only ap.a carries ap.height");
        assert_eq!(
            out_field(runs[0].as_ref().unwrap(), "v"),
            Value::int(10),
            "the shared entity variable joined across the sugar and the canonical spelling"
        );
        // A canonical member that is not a pattern box still throws at unit
        // entry — the rewrite only admits attr heads, it does not relax the
        // existing validation.
        let runs = run_attr_entry(&mut m, "db.query(out, [ap.width(e, v), 7])");
        assert!(runs[0].is_err(), "non-box member throws type_mismatch");
    }

    #[test]
    fn attr_pattern_head_errors_are_loud_at_lowering() {
        let mut m = attr_fixture();
        let attrs = m.checkout.recorded_attr_ids();
        // Unknown head: strict load error at the db.datom/1 argument.
        let items = parse_top("db.datom(ap.nosuch.attr(e))").unwrap();
        let err = lower_with_attrs(&items, &mut m.idents, &attrs).unwrap_err();
        assert!(matches!(
            err,
            crate::interp::lower::LowerError::AttrPatternUnknown { .. }
        ));
        // Recorded ident, not a recorded attr.
        let items = parse_top("db.datom(ap.a(e))").unwrap();
        let err = lower_with_attrs(&items, &mut m.idents, &attrs).unwrap_err();
        assert!(matches!(
            err,
            crate::interp::lower::LowerError::AttrPatternNotAttr { .. }
        ));
        // Variable head: box-pattern heads are idents (ADR-0031) — no head
        // wildcards on the sugar; those shapes stay on db.datom/3.
        let items = parse_top("db.datom(p)").unwrap();
        let err = lower_with_attrs(&items, &mut m.idents, &attrs).unwrap_err();
        assert!(matches!(
            err,
            crate::interp::lower::LowerError::AttrPatternShape(_)
        ));
        // Slot count 0–2.
        let items = parse_top("db.datom(ap.width(a, b, c))").unwrap();
        let err = lower_with_attrs(&items, &mut m.idents, &attrs).unwrap_err();
        assert!(matches!(
            err,
            crate::interp::lower::LowerError::AttrPatternShape(_)
        ));
        // The db.query member seam rides the unit-entry validation for
        // non-pattern heads (ADR-0041's "wrong heads throw"): a recorded
        // non-attr head member lowers as data and throws does_not_exist at
        // unit entry — the classification is static, the strictness stays
        // where the unit's own vocabulary is validated (one mechanism, two
        // positions, ADR-0121).
        let items = parse_top("db.query(out, [ap.a(e)])").unwrap();
        let (predicate, named) = lower_with_attrs(&items, &mut m.idents, &attrs).unwrap();
        let thrown: Value = m.ask(predicate, named).find_map(|s| s.err()).unwrap();
        let (head, items_) = thrown.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items_[0], Value::string("ap.a".into()));
        assert_eq!(items_[1], Value::int(1));
        // The bare `lower` entry has an empty table: the sugar cannot sneak
        // through a caller that cannot see the database.
        let items = parse_top("db.datom(ap.width(e))").unwrap();
        let err = lower(&items, &mut m.idents).unwrap_err();
        assert!(matches!(
            err,
            crate::interp::lower::LowerError::AttrPatternNotAttr { .. }
        ));
        // The head-wildcard shapes stay on db.datom/3, unchanged — and the
        // arity dispatch is untouched: db.datom/2 still dispatch-misses.
        let runs = run_attr_entry(&mut m, "db.datom(e, a, v)");
        assert!(!runs.is_empty(), "the scan shape still works");
        let items = parse_top("db.datom(e, a)").unwrap();
        let (predicate, named) = lower_with_attrs(&items, &mut m.idents, &attrs).unwrap();
        let thrown: Value = m.ask(predicate, named).find_map(|s| s.err()).unwrap();
        let (head, items_) = thrown.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items_[1], Value::int(2));
    }

    #[test]
    fn attr_pattern_lowering_stores_only_canonical_calls() {
        // Storage discipline (ADR-0120): the IR after lowering carries only
        // canonical db.datom/3 calls — a definition built from the sugar
        // stores the three-arg shape, so the sugar never reaches storage.
        let mut m = attr_fixture();
        let attrs = m.checkout.recorded_attr_ids();
        let items = parse_top("ap.read(w):: db.datom(ap.width(w, v)) end").unwrap();
        let (Predicate::Conj(preds), _) = lower_with_attrs(&items, &mut m.idents, &attrs).unwrap()
        else {
            panic!("lower returns a conjunction");
        };
        let mut found = 0;
        for p in &preds {
            let Predicate::Define { clause, .. } = p else {
                continue;
            };
            let Term::Clause { body, .. } = clause else {
                panic!("definition carries a clause term");
            };
            for g in body {
                let Predicate::Call { head, args } = g else {
                    continue;
                };
                if head == "db.datom" {
                    found += 1;
                    assert_eq!(args.len(), 3, "canonical arity in the IR");
                }
            }
        }
        assert_eq!(found, 1, "the sugar lowered to exactly one db.datom/3 call");
    }

    // ---- the row read: db.pull(entity, patterns) (ADR-0123, as
    // DB-resident clauses per ADR-0125) ----

    #[test]
    fn enabler_builtins_cover_their_failure_and_edge_contracts() {
        fn run(src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
            let items = parse_top(src).expect("parse failed");
            let mut machine = Machine::new();
            let (predicate, named) = lower(&items, &mut machine.idents).expect("lower failed");
            machine
                .ask(predicate, named)
                .map(|s| s.map(|sol| sol.bindings))
                .collect()
        }
        fn value_of(steps: &[Result<Vec<(String, Value)>, Value>], name: &str) -> Value {
            steps[0]
                .as_ref()
                .unwrap()
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .unwrap()
        }
        // ground/1: nested variables count, never throws.
        assert_eq!(run("ground(1)").len(), 1);
        assert!(run("ground(u)").is_empty());
        assert!(run("ground([1, u])").is_empty());
        // value.type_name/2: unresolved -> var, list -> box.
        assert_eq!(
            value_of(&run("value.type_name(t, unbound)"), "t"),
            Value::string("var".into())
        );
        assert_eq!(
            value_of(&run("value.type_name(t, [1])"), "t"),
            Value::string("box".into())
        );
        // predicate.arity/2: inline literal and stored clause value.
        assert_eq!(
            date_i(&run("predicate.arity(n, [x, y]:: x = y end)"), "n"),
            2
        );
        assert_eq!(
            date_i(&run("f = [x]:: x = 1 end, predicate.arity(n, f)"), "n"),
            1
        );
        let steps = run("predicate.arity(n, range.to(0, 10))");
        let err = steps[0].as_ref().unwrap_err();
        let (_, items) = err.resolve_box().unwrap();
        assert_eq!(items[0], Value::string("predicate".into()));
        assert_eq!(items[1], Value::string("box".into()));
        // string.find/slice: byte offsets, boundary failures, empty needle.
        assert_eq!(date_i(&run("string.find(i, \"a,b,c\", \",\", 2)"), "i"), 3);
        assert_eq!(date_i(&run("string.find(i, \"abc\", \"\", 2)"), "i"), 2);
        assert!(run("string.find(i, \"abc\", \"z\")").is_empty());
        assert!(run("string.find(i, \"héllo\", \"l\", 2)").is_empty());
        assert_eq!(
            value_of(&run("string.slice(p, \"héllo\", 1, 3)"), "p"),
            Value::string("é".into())
        );
        assert!(run("string.slice(p, \"héllo\", 0, 2)").is_empty());
        // bytes.of + scalar bitwise ops, including strict throws.
        assert_eq!(
            value_of(&run("bytes.of(b, [104, 105])"), "b"),
            Value::bytes(vec![104, 105])
        );
        assert_eq!(date_i(&run("int.shl(out, 1, 4)"), "out"), 16);
        assert_eq!(date_i(&run("int.shr(out, -4, 1)"), "out"), -2);
        assert_eq!(date_i(&run("int.and(out, 6, 3)"), "out"), 2);
        assert_eq!(date_i(&run("int.or(out, 6, 3)"), "out"), 7);
        assert_eq!(date_i(&run("int.xor(out, 6, 3)"), "out"), 5);
        assert_eq!(date_i(&run("int.not(out, 0)"), "out"), -1);
        assert_eq!(date_i(&run("int.div(out, 7, 3)"), "out"), 2);
        assert_eq!(date_i(&run("int.div(out, -7, 3)"), "out"), -3);
        assert_eq!(date_i(&run("int.div(out, 7, -3)"), "out"), -3);
        assert_eq!(date_i(&run("int.mod(out, 7, 3)"), "out"), 1);
        assert_eq!(date_i(&run("int.mod(out, -7, 3)"), "out"), 2);
        assert_eq!(date_i(&run("int.mod(out, 7, -3)"), "out"), -2);
        let steps = run("int.div(out, 1, 0)");
        let err = steps[0].as_ref().unwrap_err();
        let (_, items) = err.resolve_box().unwrap();
        assert_eq!(items[0], Value::string("non-zero int".into()));
        let steps = run("int.div(out, (-9223372036854775807 - 1), -1)");
        let err = steps[0].as_ref().unwrap_err();
        assert_eq!(err.resolve_string().unwrap(), "integer overflow in int.div");
        let steps = run("bytes.of(b, [256])");
        let err = steps[0].as_ref().unwrap_err();
        let (_, items) = err.resolve_box().unwrap();
        assert_eq!(items[0], Value::string("0-255".into()));
        let steps = run("int.shl(out, 1, 64)");
        let err = steps[0].as_ref().unwrap_err();
        let (_, items) = err.resolve_box().unwrap();
        assert_eq!(items[0], Value::string("0-63".into()));
        fn date_i(steps: &[Result<Vec<(String, Value)>, Value>], name: &str) -> i64 {
            value_of(steps, name).resolve_int().expect("int")
        }
    }

    #[test]
    fn pull_is_not_a_query_pattern_member() {
        // One position only (ADR-0123): the db.pull argument list. As a
        // db.query pattern-list member the box lowers as data (no rewrite —
        // the generic arm) and the unit-entry gate throws does_not_exist:
        // the pattern IS the call, and db.pull is not in the unit's
        // vocabulary (ADR-0041's wrong-heads throw).
        let mut m = attr_fixture();
        let attrs = m.checkout.recorded_attr_ids();
        let items = parse_top("db.query(out, [db.pull(ap.a(), [ap.width(v)])])").unwrap();
        let (predicate, named) = lower_with_attrs(&items, &mut m.idents, &attrs).unwrap();
        let thrown: Value = m.ask(predicate, named).find_map(|s| s.err()).unwrap();
        let (head, _) = thrown.resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
    }
}
