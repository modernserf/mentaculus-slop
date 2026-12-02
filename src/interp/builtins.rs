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
/// source of truth for what is a builtin predicate: docs/glossary.mnt marks every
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
    "range",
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
    // view.source's cell renderer. Feeds the lowering collision check and
    // seeds the printer.
    "string.render",
    // The read half of the round-trip contract (ADR-0063): source text →
    // the stored form — ok(goal(clause, names)) / ok(definition(name,
    // clause)) / the structured parse-error values. Pure; joins the
    // lowering collision check and the printer seeding like its write-
    // style sibling.
    "string.parse",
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
    "string.split",
    "string.join",
    "string.trim",
    "string.trim_start",
    "string.trim_end",
    "string.pad_start",
    "string.pad_end",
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
    // The parsing family (stdlib.md "Parsing", #43): the span computation
    // and the parser-value combinators. The combinators are native by
    // necessity, not just by the ADR-0025 audit: a glossary-clause
    // implementation would need an inline clause closing over the
    // combinator's arguments, and inline-clause bodies are wholly
    // clause-local (open question 57 — the list/map vocabulary's reason,
    // shared). Each constructs a parser box wrapping an engine-materialized
    // clause; `parse.run` invokes the wrapped clause through `call_clause`.
    // All feed the lowering collision check and seed the printer.
    "span.of",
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
    // The list and map operation vocabulary (stdlib.md "Lists"/"Maps"):
    // deterministic accessors plus the two generators `list.member`/`map.item`
    // (Cont::ListItems/MapItems — the range/db.datom resume contract). All
    // feed the lowering collision check and seed the printer.
    "list.length",
    "list.first",
    "list.rest",
    "list.append",
    "list.at",
    "list.index",
    "list.member",
    "list.reverse",
    "list.sort",
    "list.concat",
    "list.map",
    "list.filter",
    "map.length",
    "map.member",
    "map.get",
    "map.put",
    "map.remove",
    "map.item",
    "map.keys",
    "map.values",
    "map.items",
    // The ordering vocabulary (stdlib.md "Ordering", ADR-0037): predicates
    // over the STANDARD value ordering (the type-tag-first total order that
    // sorts map keys and indexes — not the numeric infix comparisons,
    // ADR-0024). The family has no strict input slots — every value admits
    // the ordering, so there is no type to mismatch; only unresolved inputs
    // fail. `ord.cmp` is the family's one engine head — the primitive the
    // rest of the family is written over: the wrappers and selectors are
    // DB-resident glossary clauses (docs/glossary.mnt, the
    // boolean/option/result path, ADR-0038), and the case heads stay in
    // VALUE_HEAD_NAMES so the ordering values remain core-seeded.
    "ord.cmp",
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
    // The standard doc view (browser.md "Views"; wave 4 item 7.8): db.doc
    // structured text (ADR-0035) laid out as an element tree — the view-side
    // currency the reference compositor paints. One engine head: run-aware
    // wrapping (words span run boundaries) is hot layout, and the role
    // styles it references are glossary data (ui.doc.style.*), so the head
    // is reserved exactly like ord.cmp's.
    "ui.doc.view",
];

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

/// `range/2` — `range(out, range_value)`: membership/iteration over a range
/// carried as a value (ADR-0017 §3 usage sketch). The value must be a
/// `range.to`-headed two-item box (§4: `range.through` is predicate-level only —
/// a `range/2` hit on one is a dispatch miss on the value form, not a
/// reinterpretation); anything else throws `type_mismatch("range",
/// received)`. Item bounds follow the value stance (§5): unbound max item =
/// infinite; unbound min item has no enumeration start → the same throw as
/// the predicate form.
pub fn range_member(m: &mut Machine, args: &[Term], cont: Option<&Cont>) -> Flow {
    let rv = match materialize(&m.subst, &args[1]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    // Match the box head **by name** through the session ident table. Both
    // range-value provenances resolve: machine-materialized values bake the
    // UUIDv5 derivation (predicate_value, interp/unify.rs) while glossary-stored
    // values carry the loader's minted v7 id (`range.to` is a recorded
    // entry) — both sync to the same name, so both are range values. A pure
    // uuid match would silently reject every stored one.
    let (min, max) = match &*rv.0 {
        ValueData::Box { id, items }
            if m.idents.name(id) == Some("range.to") && items.len() == 2 =>
        {
            let min_v = deref_value(&m.subst, &items[0]);
            let min = match &*min_v.0 {
                ValueData::Int(x) => *x,
                // Partially-ground value (ADR-0017 §5) with no enumeration
                // start — the same pinned stance as the predicate form.
                ValueData::Var { .. } => {
                    return Flow::Throw(type_mismatch("number", "var"));
                }
                _ => return Flow::Throw(type_mismatch("range", rv.type_name())),
            };
            let max_v = deref_value(&m.subst, &items[1]);
            let max = match &*max_v.0 {
                ValueData::Int(x) => Some(*x),
                ValueData::Var { .. } => None, // infinite ceiling (§5)
                _ => return Flow::Throw(type_mismatch("range", rv.type_name())),
            };
            (min, max)
        }
        // Wrong head, wrong item count, non-box, unbound value: not a
        // well-formed range value.
        _ => return Flow::Throw(type_mismatch("range", rv.type_name())),
    };
    range_yield(m, &args[0], min, max, false, cont)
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
/// source-style sibling of [`string_display`] — `view.source`'s cell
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
    let mut idents = m.idents.clone();
    let (predicate, named) = match crate::interp::lower::lower(&items, &mut idents) {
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

/// The pad fill: whole grapheme clusters of `pad_str`, cycled, truncated
/// to exactly `gap` clusters (never a split cluster). `None` when
/// `pad_str` has no clusters — the caller fails the predicate (the emptiness
/// rule) when a gap actually needs filling.
fn pad_fill(pad_str: &str, gap: usize) -> Option<String> {
    let clusters: Vec<&str> = pad_str.graphemes(true).collect();
    if clusters.is_empty() {
        return None;
    }
    let mut out = String::new();
    for i in 0..gap {
        out.push_str(clusters[i % clusters.len()]);
    }
    Some(out)
}

/// `string.split/3` — `string.split(out, s, sep)`: the pieces of `s`
/// between occurrences of `sep` (stdlib.md "Strings"). Byte-exact,
/// left-to-right, non-overlapping matches — the only reading under which
/// `string.join` inverts `split`; the piece count is the occurrence
/// count plus one, so adjacent separators yield empty middle pieces, a
/// leading/trailing separator yields a leading/trailing empty piece, and
/// an absent separator yields the whole string as the one piece. The
/// empty separator splits between each grapheme — the pieces are the
/// clusters, exactly `string.graphemes` (the empty string has no
/// graphemes, so it splits to the empty list). Strict string slots.
pub fn string_split(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let sep = match string_operand(m, &args[2]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let pieces: im::Vector<Value> = if sep.is_empty() {
        // The grapheme reading: the pieces are the clusters — exactly
        // string.graphemes (the empty string has none).
        s.graphemes(true)
            .map(|g| Value::string(g.to_string()))
            .collect()
    } else {
        // match_indices is exactly the left-to-right non-overlapping
        // scan the round-trip invariant needs.
        let mut pieces = im::Vector::new();
        let mut last = 0;
        for (i, _) in s.match_indices(&sep) {
            pieces.push_back(Value::string(s[last..i].to_string()));
            last = i + sep.len();
        }
        pieces.push_back(Value::string(s[last..].to_string()));
        pieces
    };
    unify_out(m, &args[0], Value::list(pieces))
}

/// `string.join/3` — `string.join(out, list, sep)`: the list's string
/// items with `sep` between neighbors (stdlib.md "Strings"). Strict
/// throughout: a non-list list slot or a non-string separator throws the
/// family `type_mismatch`, and so does a non-string ITEM (the
/// `list.concat` item discipline). The empty list joins to the empty
/// string; the empty separator is plain concatenation. Join inverts
/// split — the family's defining property.
pub fn string_join(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let sep = match string_operand(m, &args[2]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let mut out = String::new();
    for (k, item) in items.iter().enumerate() {
        let ValueData::String(part) = &*item.0 else {
            return Flow::Throw(type_mismatch("string", item.type_name()));
        };
        if k > 0 {
            out.push_str(&sep);
        }
        out.push_str(part);
    }
    unify_out(m, &args[0], Value::string(out))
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

/// `string.pad_start/4` — `string.pad_start(out, s, len, pad_str)`: `s`
/// padded on the left to `len` graphemes (the user-facing unit) with
/// whole clusters of `pad_str`, cycled and truncated to fill exactly
/// (stdlib.md "Strings"). `len ≤ string.length(s)` leaves `s` unchanged
/// — the predicate is total, negatives included. An empty `pad_str` with an
/// actual gap fails the predicate (the emptiness rule); a non-int `len`
/// throws `type_mismatch("number", received)` (the `list.at` bound
/// discipline).
pub fn string_pad_start(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let len = match int_operand(m, &args[2]) {
        Ok(l) => l,
        Err(f) => return f,
    };
    let pad = match string_operand(m, &args[3]) {
        Ok(p) => p,
        Err(f) => return f,
    };
    let slen = s.graphemes(true).count();
    let gap = match usize::try_from(len) {
        Ok(l) if l > slen => l - slen,
        _ => return unify_out(m, &args[0], Value::string(s)), // total: the no-op
    };
    let Some(fill) = pad_fill(&pad, gap) else {
        return Flow::Fail; // empty pad_str with an actual gap: the emptiness rule
    };
    unify_out(m, &args[0], Value::string(format!("{fill}{s}")))
}

/// `string.pad_end/4` — the mirrored form: padded on the right, under
/// `string.pad_start`'s rules (grapheme width, whole-cluster fill,
/// total no-op at `len ≤ string.length(s)`, the emptiness rule on an
/// empty `pad_str` with an actual gap).
pub fn string_pad_end(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let len = match int_operand(m, &args[2]) {
        Ok(l) => l,
        Err(f) => return f,
    };
    let pad = match string_operand(m, &args[3]) {
        Ok(p) => p,
        Err(f) => return f,
    };
    let slen = s.graphemes(true).count();
    let gap = match usize::try_from(len) {
        Ok(l) if l > slen => l - slen,
        _ => return unify_out(m, &args[0], Value::string(s)), // total: the no-op
    };
    let Some(fill) = pad_fill(&pad, gap) else {
        return Flow::Fail; // empty pad_str with an actual gap: the emptiness rule
    };
    unify_out(m, &args[0], Value::string(format!("{s}{fill}")))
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
fn base64_encode(b: &[u8]) -> String {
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

/// The span box value (glossary `span`, db.shape([int(), int(), int()])):
/// byte offset (0-based), line and column (1-based, counted in bytes).
fn span_value(offset: i64, line: i64, col: i64) -> Value {
    Value::box_(
        crate::idents::id("span"),
        vec![Value::int(offset), Value::int(line), Value::int(col)],
    )
}

/// Construct the parser value `parser(clause(params, predicates))` and unify it
/// into `out`. The clause materializes through `materialize` (the
/// predicate_value path — each body predicate becomes its call-box value), which is
/// exactly the value shape a written `[params]:: … end` literal compiles
/// to; the parser head is the reserved `parser` derivation, so written and
/// constructed parser values are one value form.
fn construct_parser(m: &mut Machine, out: &Term, params: Vec<Term>, body: Vec<Predicate>) -> Flow {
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

/// `span.of/3` — `span.of(out, s, offset)`: the line/column of byte
/// `offset` in `s` (glossary `span.of`). The span conventions (stdlib.md
/// "Parsing"): LF is the line separator; no normalization (a CR before LF
/// counts as a column byte); a tab counts one byte; offset and column
/// count bytes. Bounds are `[0, s.len()]` — offset = length is the EOF
/// position (a parse failure can occur at end of input, and
/// `parser.fail`/`parser.literal` span the empty input at offset 0);
/// negative or beyond fails the predicate — zero solutions, the ordinary
/// signal, lift via option/result for the exceptional reading. Non-string
/// input throws type_mismatch("string", received); a non-int offset throws
/// type_mismatch("number", received) (the bytes.at bound discipline).
pub fn span_of(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let s = match string_operand(m, &args[1]) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let ov = match materialize(&m.subst, &args[2]) {
        Some(v) => deref_value(&m.subst, &v),
        None => return Flow::Fail,
    };
    let ValueData::Int(offset) = &*ov.0 else {
        return Flow::Throw(type_mismatch("number", ov.type_name()));
    };
    if *offset < 0 || *offset as usize > s.len() {
        return Flow::Fail;
    }
    let off = *offset as usize;
    let before = &s.as_bytes()[..off];
    let line = 1 + before.iter().filter(|&&b| b == b'\n').count() as i64;
    let col = match before.iter().rposition(|&b| b == b'\n') {
        Some(i) => (off - i) as i64, // bytes since the LF
        None => off as i64 + 1,
    };
    unify_out(m, &args[0], span_value(*offset, line, col))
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

/// `list.length/2` — the item count, O(1).
pub fn list_length(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    unify_out(m, &args[0], Value::int(items.len() as i64))
}

/// `list.first/2` — the first item; empty list → predicate failure (zero
/// solutions — the ordinary signal; lift via `option` when a value is
/// wanted).
pub fn list_first(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    match items.front() {
        Some(v) => unify_out(m, &args[0], v.clone()),
        None => Flow::Fail,
    }
}

/// `list.rest/2` — all but the first item; empty list → predicate failure.
pub fn list_rest(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    if items.is_empty() {
        return Flow::Fail;
    }
    unify_out(
        m,
        &args[0],
        Value::list(items.iter().skip(1).cloned().collect::<im::Vector<_>>()),
    )
}

/// `list.append/3` — `out` is `a` followed by `b`.
pub fn list_append(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let a = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let b = match list_items(m, &args[2]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    unify_out(
        m,
        &args[0],
        Value::list(a.iter().chain(b.iter()).cloned().collect::<im::Vector<_>>()),
    )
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

/// `list.index/3` — the 0-based position of the FIRST item equal to `x`
/// (exact value equality, var-trail ids included); absent → predicate failure.
/// The reverse mode of `list.at`; deterministic, no choicepoint.
pub fn list_index(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[2]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let x = match ground_probe(m, &args[1]) {
        Ok(x) => x,
        Err(f) => return f,
    };
    for (k, item) in items.iter().enumerate() {
        if *item == x {
            return unify_out(m, &args[0], Value::int(k as i64));
        }
    }
    Flow::Fail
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

/// `list.reverse/2`.
pub fn list_reverse(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    unify_out(
        m,
        &args[0],
        Value::list(items.iter().rev().cloned().collect::<im::Vector<_>>()),
    )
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

/// `list.concat/2` — flatten one level: `out` is the elements of every
/// item of `lists`, in order. Every element of `lists` must itself be a
/// list (a non-list element throws `type_mismatch("list", received)`).
pub fn list_concat(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let lists = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let mut out = im::Vector::new();
    for l in lists.iter() {
        let d = deref_value(&m.subst, l);
        match &*d.0 {
            ValueData::Box { id, items } if *id == crate::idents::LIST => {
                out.extend(items.iter().cloned());
            }
            _ => return Flow::Throw(type_mismatch("list", d.type_name())),
        }
    }
    unify_out(m, &args[0], Value::list(out))
}

/// `list.map/3` — `list.map(out, l, f)`: apply the function clause `f` to
/// each item in order, collecting its outputs. `f` is a two-parameter
/// `[out, x]::` clause — the `parser.map` convention (stdlib.md
/// "Parsing"), output first: `x` receives the item, every solution's `out`
/// is collected (a multi-solution `f` contributes all its outputs, in
/// order; an item for which `f` has zero solutions contributes nothing —
/// the collect filter reading). The arity-unification reading: any other
/// parameter count fails the predicate (the `apply` explicit-length-check
/// precedent). Function arguments ride [`collect_clause`] — inline clause
/// literal or a variable bound to a stored clause value — the same forms
/// `list.collect` accepts.
///
/// Per element: bind the input alias, enumerate `f`'s body via
/// `for_each_solution` (a body throw propagates as-is), collect the
/// resolved head materializations, then rewind the subst — the element's
/// bindings must not leak into the next element's enumeration.
pub fn list_map(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let cc = match ClauseCall::prepare(m, &args[2]) {
        Ok(ok) => ok,
        Err(v) => return Flow::Throw(v),
    };
    let ClauseCall {
        params,
        body,
        captures,
    } = cc;
    if params.len() != 2 {
        return Flow::Fail; // the [out, x]:: function shape
    }
    // Aliases (both fresh → the unifies always succeed); params/body are
    // already alpha-renamed by ClauseCall::prepare.
    let out_elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    let in_elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    {
        let (Some(ov), Some(pv)) = (
            materialize(&m.subst, &out_elem),
            materialize(&m.subst, &params[0]),
        ) else {
            return Flow::Fail;
        };
        if !unify_values(&mut m.subst, &ov, &pv) {
            return Flow::Fail; // unreachable (both fresh), kept total
        }
        let (Some(iv), Some(pv)) = (
            materialize(&m.subst, &in_elem),
            materialize(&m.subst, &params[1]),
        ) else {
            return Flow::Fail;
        };
        if !unify_values(&mut m.subst, &iv, &pv) {
            return Flow::Fail;
        }
    }
    // Lexical capture (ADR-0033): alias every capture slot with its caller
    // term before enumeration.
    if let Flow::Fail = bind_captures(m, &captures) {
        return Flow::Fail;
    }
    let mut collected = im::Vector::new();
    for item in items.iter() {
        // `snap` clones AFTER the aliases: rewinding restores them too.
        let snap = m.subst.clone();
        if !unify_term_value(&mut m.subst, &in_elem, item) {
            m.subst = snap;
            continue; // unreachable (fresh var vs stored value), kept total
        }
        let enumerated = m.for_each_solution(body.clone(), vec![out_elem.clone()]);
        if let Err(v) = enumerated {
            return propagate_or_cancel(v);
        }
        for (_, values) in enumerated.unwrap() {
            if let Some(Some(v)) = values.into_iter().next() {
                collected.push_back(v);
            }
        }
        m.subst = snap;
    }
    unify_out(m, &args[0], Value::list(collected))
}

/// `list.filter/3` — `list.filter(out, l, p)`: keep the items for which
/// the predicate clause `p` succeeds. `p` is a ONE-parameter predicate clause
/// `[x]::` — `x` receives the item; the item is kept iff `p` has at least
/// one solution for it (solutions beyond the first are consumed, not
/// propagated — the `test.ok` counting semantics). Other parameter counts
/// fail the predicate (the arity-unification reading).
pub fn list_filter(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let items = match list_items(m, &args[1]) {
        Ok(items) => items,
        Err(f) => return f,
    };
    let cc = match ClauseCall::prepare(m, &args[2]) {
        Ok(ok) => ok,
        Err(v) => return Flow::Throw(v),
    };
    let ClauseCall {
        params,
        body,
        captures,
    } = cc;
    if params.len() != 1 {
        return Flow::Fail; // the [x]:: predicate shape
    }
    let elem = Term::Var {
        name: None,
        id: VarId::fresh(),
    };
    {
        let (Some(ev), Some(pv)) = (
            materialize(&m.subst, &elem),
            materialize(&m.subst, &params[0]),
        ) else {
            return Flow::Fail;
        };
        if !unify_values(&mut m.subst, &ev, &pv) {
            return Flow::Fail;
        }
    }
    // Lexical capture (ADR-0033): alias every capture slot with its caller
    // term before enumeration.
    if let Flow::Fail = bind_captures(m, &captures) {
        return Flow::Fail;
    }
    let mut kept = im::Vector::new();
    for item in items.iter() {
        let snap = m.subst.clone();
        if !unify_term_value(&mut m.subst, &elem, item) {
            m.subst = snap;
            continue;
        }
        let enumerated = m.for_each_solution(body.clone(), Vec::new());
        let solutions = match enumerated {
            Err(v) => return propagate_or_cancel(v),
            Ok(entries) => entries.len(),
        };
        m.subst = snap;
        if solutions >= 1 {
            kept.push_back(item.clone());
        }
    }
    unify_out(m, &args[0], Value::list(kept))
}

/// `map.length/2` — the entry count (set members included).
pub fn map_length(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entries = match map_entries(m, &args[1]) {
        Ok(entries) => entries,
        Err(f) => return f,
    };
    unify_out(m, &args[0], Value::int(entries.len() as i64))
}

/// `map.member/2` — presence test (set members included). A RESOLVED key
/// tests by exact equality (deterministic — keys are unique). An UNRESOLVED
/// key reads existentially: succeeds iff the map has at least one entry,
/// binding nothing (the unification-consistent generalization — any value
/// unifies with an unbound key) — which makes `map.member(_, m)` the
/// non-empty test.
pub fn map_member(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entries = match map_entries(m, &args[1]) {
        Ok(entries) => entries,
        Err(f) => return f,
    };
    let Some(kv) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail; // non-ground map key: predicate failure (ADR-0004)
    };
    let k = deref_value(&m.subst, &kv);
    if resolved(&m.subst, &k) {
        return if entries.get(&k).is_some() {
            Flow::Proceed
        } else {
            Flow::Fail
        };
    }
    if entries.is_empty() {
        Flow::Fail
    } else {
        Flow::Proceed
    }
}

/// `map.get/3` — the option reading (the ok/fail value triple; the
/// `string.utf8.decode` precedent — the outcome is a VALUE, so callers
/// branch on it instead of losing the solution): `out` is `ok(v)` for a
/// pair entry, `fail()` when the key is absent OR a key-only set member
/// (nothing is stored under it). Always exactly one solution; distinguish
/// absence from set-membership via `map.member`. The key must be ground
/// (`ground_probe`).
pub fn map_get(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entries = match map_entries(m, &args[1]) {
        Ok(entries) => entries,
        Err(f) => return f,
    };
    let k = match ground_probe(m, &args[2]) {
        Ok(k) => k,
        Err(f) => return f,
    };
    let out = match entries.get(&k) {
        Some(Some(v)) => ok_value(v.clone()),
        _ => fail_value(),
    };
    unify_out(m, &args[0], out)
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

/// `map.values/2` — the pair values in key order (set members excluded —
/// they have no value).
pub fn map_values(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entries = match map_entries(m, &args[1]) {
        Ok(entries) => entries,
        Err(f) => return f,
    };
    let values: im::Vector<Value> = entries.values().flatten().cloned().collect();
    unify_out(m, &args[0], Value::list(values))
}

/// `map.items/2` — EVERY entry as a `[k, v]` list in key order, lossless:
/// a key-only set member's item is `[k, fail()]` (the option reading of its
/// absent value — the same `fail()` `map.get` returns). `map.item`
/// enumerates pairs only; `map.keys` enumerates all keys.
pub fn map_items(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let entries = match map_entries(m, &args[1]) {
        Ok(entries) => entries,
        Err(f) => return f,
    };
    let items: im::Vector<Value> = entries
        .iter()
        .map(|(k, v)| Value::list(vec![k.clone(), v.clone().unwrap_or_else(fail_value)]))
        .collect();
    unify_out(m, &args[0], Value::list(items))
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
// glossary clauses over it (docs/glossary.mnt, the boolean/option/result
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
        let (Some(e), Some(a)) = (triple_items[0].ref_id(), triple_items[1].ref_id()) else {
            let offending = if triple_items[0].ref_id().is_none() {
                &triple_items[0]
            } else {
                &triple_items[1]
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
        let (Some(e), Some(a)) = (quad_items[1].ref_id(), quad_items[2].ref_id()) else {
            let offending = if quad_items[1].ref_id().is_none() {
                &quad_items[1]
            } else {
                &quad_items[2]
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
// pinned by the doc golden (docs/screenshots/doc.bmp).

/// The doc view's layout constants (ADR-0056): the sizes the
/// `ui.doc.style.*` entities carry — body 1×, headings 2× of the app face's
/// native line height; keep the two in sync, the entities are the
/// restyling surface and these are the measuring surface. Every other
/// spacing derives from the published metrics: gaps and indents in body
/// line multiples, the link underline on the baseline row.
const DOC_BODY_SIZE: f64 = 16.0;
const DOC_HEADING_SIZE: f64 = 32.0;

/// The view's layout resources: the published metrics for the two roles
/// plus the derived spacings (one body line between blocks and after a
/// heading, a two-line item indent, a 3/8-line bullet dash).
struct DocLayout {
    body: crate::render::font::FontMetrics,
    heading: crate::render::font::FontMetrics,
    gap: f64,
    heading_extra: f64,
    indent: f64,
    bullet_len: f64,
}

fn doc_layout() -> DocLayout {
    let body = crate::render::font::bundled_metrics("headline", DOC_BODY_SIZE);
    let heading = crate::render::font::bundled_metrics("headline", DOC_HEADING_SIZE);
    let line = body.line_height;
    DocLayout {
        gap: line,
        heading_extra: line,
        indent: 2.0 * line,
        bullet_len: 0.375 * line,
        body,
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
    ui_position: uuid::Uuid,
    ui_size: uuid::Uuid,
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
}

fn doc_vocab(m: &Machine) -> Result<DocVocab, Flow> {
    let get = |name: &str| -> Result<uuid::Uuid, Flow> {
        m.checkout
            .entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string()))
            .first()
            .copied()
            .ok_or_else(|| Flow::Throw(does_not_exist("ui.doc.view", 3)))
    };
    Ok(DocVocab {
        section: get("ui.section")?,
        text: get("ui.text")?,
        line: get("ui.line")?,
        rect: get("ui.rect")?,
        ui_position: get("ui.position")?,
        ui_size: get("ui.size")?,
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
    })
}

fn doc_pos(vocab: &DocVocab, x: f64, y: f64) -> Value {
    Value::box_(vocab.ui_position, vec![Value::float(x), Value::float(y)])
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

/// A block section at `(0, y)` sized `(width, h)` over `children`.
fn doc_block_el(vocab: &DocVocab, y: f64, width: f64, h: f64, children: Vec<Value>) -> Value {
    Value::box_(
        vocab.section,
        vec![
            doc_props(vec![
                (vocab.section_position, doc_pos(vocab, 0.0, y)),
                (
                    vocab.section_size,
                    Value::box_(vocab.ui_size, vec![Value::float(width), Value::float(h)]),
                ),
            ]),
            Value::list(children),
        ],
    )
}

/// Flattens one inline-content value into (grapheme, role) glyphs. `role`
/// is the enclosing role: em/strong are identity (inherit), code forces
/// Code (verbatim), link forces Link for its label runs.
fn doc_flatten_inline(
    m: &mut Machine,
    v: &Value,
    role: DocRole,
    vocab: &DocVocab,
    out: &mut Vec<DocGlyph>,
) -> Result<(), Flow> {
    match &*v.0 {
        // the plain run — the common case
        ValueData::String(s) => {
            for g in s.graphemes(true) {
                out.push(DocGlyph {
                    g: g.to_string(),
                    role,
                });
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
                    out.push(DocGlyph {
                        g: g.to_string(),
                        role: DocRole::Code,
                    });
                }
                return Ok(());
            }
            if *id == vocab.link {
                return match owned.len() {
                    1 => {
                        let label = doc_link_target_label(m, &owned[0])?;
                        for g in label.graphemes(true) {
                            out.push(DocGlyph {
                                g: g.to_string(),
                                role: DocRole::Link,
                            });
                        }
                        Ok(())
                    }
                    2 => doc_flatten_list(m, &owned[1], DocRole::Link, vocab, out),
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
                return doc_flatten_list(m, slot, role, vocab, out);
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
    vocab: &DocVocab,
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
        doc_flatten_inline(m, &it, role, vocab, out)?;
    }
    Ok(())
}

/// Parses the normalized document (block list) into typed blocks.
fn doc_blocks(m: &mut Machine, doc: &Value, vocab: &DocVocab) -> Result<Vec<DocBlock>, Flow> {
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
            doc_flatten_list(m, slot, DocRole::Body, vocab, &mut glyphs)?;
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
                doc_flatten_list(m, &item, DocRole::Body, vocab, &mut glyphs)?;
                parsed.push(glyphs);
            }
            blocks.push(DocBlock::Items(parsed));
        } else {
            return Err(Flow::Throw(type_mismatch("document block", b.type_name())));
        }
    }
    Ok(blocks)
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
            let role = cur.last().unwrap().role;
            cur.push(DocGlyph {
                g: " ".to_string(),
                role,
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

/// Lays one block out as a section at `(0, y)`; returns the element and the
/// block's height.
fn doc_layout_block(
    vocab: &DocVocab,
    layout: &DocLayout,
    block: &DocBlock,
    y: f64,
    width: f64,
) -> (Value, f64) {
    match block {
        DocBlock::Para(glyphs) => {
            let lines = doc_wrap(glyphs, &layout.body, width);
            let h = lines.len() as f64 * layout.body.line_height;
            let mut els = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                els.extend(doc_line_elements(
                    &layout.body,
                    line,
                    0.0,
                    i as f64 * layout.body.line_height,
                    vocab.style_body,
                    vocab,
                ));
            }
            (doc_block_el(vocab, y, width, h, els), h)
        }
        DocBlock::Heading(glyphs) => {
            let lines = doc_wrap(glyphs, &layout.heading, width);
            let h = lines.len() as f64 * layout.heading.line_height;
            let mut els = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                els.extend(doc_line_elements(
                    &layout.heading,
                    line,
                    0.0,
                    i as f64 * layout.heading.line_height,
                    vocab.style_heading,
                    vocab,
                ));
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
                    els.extend(doc_line_elements(
                        &layout.body,
                        line,
                        layout.indent,
                        iy + i as f64 * layout.body.line_height,
                        vocab.style_body,
                        vocab,
                    ));
                }
                iy += lines.len() as f64 * layout.body.line_height;
            }
            (doc_block_el(vocab, y, width, iy, els), iy)
        }
    }
}

/// `ui.doc.view/3` — `ui.doc.view(out, doc, width)`: `doc` is the
/// *normalized* document form (a block list; callers lift bare strings with
/// `text.of` first, ADR-0035), `width` the column in logical pixels. Binds
/// `out` to one `ui.section` element — position (0,0), size
/// `(width, computed height)`, children one section per block — ready to
/// splice into a parent's children list.
pub fn ui_doc_view(m: &mut Machine, args: &[Term], _cont: Option<&Cont>) -> Flow {
    let Some(doc) = materialize(&m.subst, &args[1]) else {
        return Flow::Fail;
    };
    let doc = deref_value(&m.subst, &doc);
    let Some(wv) = materialize(&m.subst, &args[2]) else {
        return Flow::Fail;
    };
    let wv = deref_value(&m.subst, &wv);
    let ValueData::Float(width) = &*wv.0 else {
        return Flow::Throw(type_mismatch("float", wv.type_name()));
    };
    if !width.is_finite() || *width < 0.0 {
        return Flow::Throw(type_mismatch("non-negative float width", "out of range"));
    }
    let width = *width;
    let vocab = match doc_vocab(m) {
        Ok(v) => v,
        Err(f) => return f,
    };
    let blocks = match doc_blocks(m, &doc, &vocab) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let mut children = Vec::new();
    let mut y = 0.0;
    let layout = doc_layout();
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            y += layout.gap;
            if matches!(block, DocBlock::Heading(_)) {
                y += layout.heading_extra;
            }
        }
        let (el, h) = doc_layout_block(&vocab, &layout, block, y, width);
        children.push(el);
        y += h;
    }
    let root = doc_block_el(&vocab, 0.0, width, y, children);
    let Some(out) = materialize(&m.subst, &args[0]) else {
        return Flow::Fail;
    };
    if unify_values(&mut m.subst, &out, &root) {
        Flow::Proceed
    } else {
        Flow::Fail
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::lower::lower;
    use crate::parser::parse_top;

    /// Lower + run a source snippet, collecting (bindings | throw) per step.
    fn run(src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let mut machine = Machine::new();
        let (predicate, named) = lower(&items, &mut machine.idents).expect("lower failed");
        machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect()
    }

    #[test]
    fn string_concat_binds_and_checks() {
        // happy path (the transcript's entry)
        let steps = run(r#"string.concat(out, "foo", "bar"), log(out)"#);
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(Value::string("foobar".into()))
        );
        // bound-out check: ground out unifies or fails
        assert_eq!(run(r#"string.concat("foobar", "foo", "bar")"#).len(), 1);
        assert!(run(r#"string.concat("nope", "foo", "bar")"#).is_empty());
        // non-string operand throws (deref'd var operand reports its binding)
        let mismatch = |src: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string("string".into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        mismatch("string.concat(out, 1, \"b\")", "int");
        mismatch(r#"string.concat(out, "a", [1])"#, "box");
        mismatch("string.concat(out, u, \"b\")", "var");
        // strictness is reached after deref: a var chain to a string works
        let steps = run(r#"a = "x", b = a, string.concat(out, b, "y")"#);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(Value::string("xy".into()))
        );
    }

    #[test]
    fn string_utf8_round_trips_text_and_bytes() {
        // encode: the trivial half — always one solution for a string
        let steps = run("string.utf8.encode(out, \"hi\")");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(Value::bytes([0x68, 0x69]))
        );
        // encode through a var chain (deref discipline, string.concat's)
        let steps = run("a = \"x\", string.utf8.encode(out, a)");
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(Value::bytes([0x78]))
        );
        // empty string → empty bytes (the `$` literal's round-trip closure)
        assert_eq!(run("string.utf8.encode(out, \"\")").len(), 1);
        // decode: the option reading — ok(string) / fail(), one solution
        let steps = run("string.utf8.decode(out, $6869)");
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(ok_value(Value::string("hi".into())))
        );
        // empty bytes are valid UTF-8: ok("")
        let steps = run("string.utf8.decode(out, $)");
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(ok_value(Value::string("".into())))
        );
        // invalid UTF-8 (a lone continuation byte) → the fail() value,
        // never a throw: one solution, out bound to fail()
        let steps = run("string.utf8.decode(out, $ff)");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "out").map(|(_, v)| v.clone()),
            Some(fail_value())
        );
        // the full round-trip in one predicate: text → bytes → text
        let steps = run(
            "string.utf8.encode(b, \"h\u{e9}llo\"), string.utf8.decode(out, b), test.eq(out, ok(\"h\u{e9}llo\"))",
        );
        assert_eq!(steps.len(), 1);
        // wrong input types throw the operation families' type_mismatch
        let mismatch = |src: &str, expected: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string(expected.into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        mismatch("string.utf8.encode(out, 1)", "string", "int");
        mismatch("string.utf8.decode(out, \"hi\")", "bytes", "string");
        mismatch("string.utf8.decode(out, 1)", "bytes", "int");
        // an unresolved input is the var-received throw (the string.concat
        // discipline: strictness is reached after deref)
        mismatch("string.utf8.encode(out, u)", "string", "var");
        mismatch("string.utf8.decode(out, u)", "bytes", "var");
    }

    // ---- The grapheme view (stdlib.md "Strings", #49) ----

    #[test]
    fn string_length_counts_graphemes_not_bytes_or_codepoints() {
        // ascii: graphemes = codepoints = bytes
        let steps = run("string.length(n, \"hello\")");
        assert_eq!(steps.len(), 1);
        assert_eq!(bound(&steps, "n"), Value::int(5));
        // the empty string: 0, and the predicate succeeds (emptiness is closed)
        assert_eq!(bound(&run("string.length(n, \"\")"), "n"), Value::int(0));
        // a combining sequence is ONE cluster: 2 codepoints, 3 bytes
        assert_eq!(
            bound(&run("string.length(n, \"e\u{301}\")"), "n"),
            Value::int(1)
        );
        // CRLF is one cluster (UAX #29 GB3; the concrete syntax has no
        // \r escape, so the fixture is built Rust-side)
        let crlf = "\r\n";
        assert_eq!(
            bound(&run(&format!("string.length(n, \"{crlf}\")")), "n"),
            Value::int(1)
        );
        // a ZWJ family emoji: 1 cluster over 7 codepoints / 25 bytes
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
        assert_eq!(
            bound(&run(&format!("string.length(n, \"{family}\")")), "n"),
            Value::int(1)
        );
        // a regional-indicator flag: 1 cluster over 2 codepoints / 8 bytes
        assert_eq!(bound(&run("string.length(n, \"🇺🇸\")"), "n"), Value::int(1));
        // the bound-out check unifies or fails (no solution, never a throw)
        assert_eq!(run("string.length(5, \"hello\")").len(), 1);
        assert!(run("string.length(4, \"hello\")").is_empty());
        // non-string input throws the family type_mismatch; a deref'd
        // unbound var reports var; strictness is reached after deref
        let mismatch = |src: &str, received: &str| {
            let steps = run(src);
            let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
            assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
            assert_eq!(items[0], Value::string("string".into()), "{src}");
            assert_eq!(items[1], Value::string(received.into()), "{src}");
        };
        mismatch("string.length(n, 1)", "int");
        mismatch(r#"string.length(n, [1])"#, "box");
        mismatch("string.length(n, u)", "var");
        let steps = run("a = \"x\", b = a, string.length(n, b)");
        assert_eq!(bound(&steps, "n"), Value::int(1));
    }

    #[test]
    fn string_graphemes_enumerates_clusters_in_order() {
        // ascii splits per character, in order
        let steps = run("string.graphemes(gs, \"ab\")");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            bound(&steps, "gs"),
            Value::list(vec![Value::string("a".into()), Value::string("b".into())])
        );
        // the empty string → the empty list (closed under emptiness)
        assert_eq!(
            bound(&run("string.graphemes(gs, \"\")"), "gs"),
            Value::list(vec![])
        );
        // a combining sequence stays ONE element — the exact substring it
        // covers (byte-exactness of the elements)
        let steps = run("string.graphemes(gs, \"e\u{301}x\")");
        assert_eq!(
            bound(&steps, "gs"),
            Value::list(vec![
                Value::string("e\u{301}".into()),
                Value::string("x".into())
            ])
        );
        // CRLF is one element (UAX #29 GB3)
        let crlf = "\r\n";
        let steps = run(&format!("string.graphemes(gs, \"a{crlf}b\")"));
        assert_eq!(
            bound(&steps, "gs"),
            Value::list(vec![
                Value::string("a".into()),
                Value::string("\r\n".into()),
                Value::string("b".into())
            ])
        );
        // the pinned-cluster consistency: list.length over the result is
        // the cluster count, and string.concat folded over the elements
        // (list.at the two, then concat) is the identity — the round trip
        // in one predicate. Machine-level assertions: the plain run() machine
        // has no glossary loaded, so test.eq does not dispatch here (the
        // glossary entry's test() attr is the executable-docs version)
        let steps = run(
            "string.graphemes(gs, \"日本\"), list.length(n, gs), list.at(g1, gs, 0), list.at(g2, gs, 1), string.concat(back, g1, g2)",
        );
        assert_eq!(steps.len(), 1);
        assert_eq!(bound(&steps, "n"), Value::int(2));
        assert_eq!(bound(&steps, "back"), Value::string("日本".into()));
        // non-string input throws (the family type_mismatch, string.length's)
        let steps = run("string.graphemes(gs, 1)");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("string".into()));
        assert_eq!(items[1], Value::string("int".into()));
    }

    #[test]
    fn string_split_pieces_and_the_grapheme_reading() {
        // the occurrences+1 invariant: plain, adjacent, leading, trailing
        assert_eq!(
            bound(&run("string.split(parts, \"a,b,c\", \",\")"), "parts"),
            listv(vec![
                Value::string("a".into()),
                Value::string("b".into()),
                Value::string("c".into())
            ])
        );
        assert_eq!(
            bound(&run("string.split(parts, \"a,,b\", \",\")"), "parts"),
            listv(vec![
                Value::string("a".into()),
                Value::string("".into()),
                Value::string("b".into())
            ])
        );
        assert_eq!(
            bound(&run("string.split(parts, \",a\", \",\")"), "parts"),
            listv(vec![Value::string("".into()), Value::string("a".into())])
        );
        assert_eq!(
            bound(&run("string.split(parts, \"a,\", \",\")"), "parts"),
            listv(vec![Value::string("a".into()), Value::string("".into())])
        );
        // an absent separator: the whole string is the one piece; a
        // multi-char separator is byte-exact
        assert_eq!(
            bound(&run("string.split(parts, \"abc\", \",\")"), "parts"),
            listv(vec![Value::string("abc".into())])
        );
        assert_eq!(
            bound(&run("string.split(parts, \"a::b::c\", \"::\")"), "parts"),
            listv(vec![
                Value::string("a".into()),
                Value::string("b".into()),
                Value::string("c".into())
            ])
        );
        // non-overlapping left-to-right: the only reading under which
        // join inverts split
        assert_eq!(
            bound(&run("string.split(parts, \"aaa\", \"aa\")"), "parts"),
            listv(vec![Value::string("".into()), Value::string("a".into())])
        );
        let steps = run("string.split(parts, \"a,,b\", \",\"), string.join(back, parts, \",\")");
        assert_eq!(bound(&steps, "back"), Value::string("a,,b".into()));
        // the empty separator: the pieces ARE the clusters — exactly
        // string.graphemes (grapheme-correct, never UTF-16 units: the
        // flag is one piece, not two surrogates); the empty string has
        // no graphemes, so it splits to the empty list
        let flag = "\u{1F1FA}\u{1F1F8}";
        let steps = run(&format!("string.split(parts, \"{flag}\", \"\")"));
        assert_eq!(
            bound(&steps, "parts"),
            listv(vec![Value::string(flag.into())])
        );
        assert_eq!(
            bound(&run("string.split(parts, \"\", \"\")"), "parts"),
            listv(vec![])
        );
        // bound-out check; wrong types throw
        assert_eq!(run("string.split([\"a\"], \"a\", \",\")").len(), 1);
        assert!(run("string.split(2, \"a,b\", \",\")").is_empty());
        type_error("string.split(parts, 1, \",\")", "string", "int");
        type_error(r#"string.split(parts, "a", [1])"#, "string", "box");
        type_error("string.split(parts, u, \",\")", "string", "var");
    }

    #[test]
    fn string_join_items_separator_and_inversion() {
        assert_eq!(
            bound(&run("string.join(s, [\"a\", \"b\", \"c\"], \",\")"), "s"),
            Value::string("a,b,c".into())
        );
        // a single item carries no separator; the empty list joins to the
        // empty string; the empty separator is plain concatenation
        assert_eq!(
            bound(&run("string.join(s, [\"abc\"], \",\")"), "s"),
            Value::string("abc".into())
        );
        assert_eq!(
            bound(&run("string.join(s, [], \",\")"), "s"),
            Value::string("".into())
        );
        assert_eq!(
            bound(&run("string.join(s, [\"a\", \"b\"], \"\")"), "s"),
            Value::string("ab".into())
        );
        // join inverts split — the family's defining property
        let steps = run("string.split(parts, \"a,,b\", \",\"), string.join(back, parts, \",\")");
        assert_eq!(bound(&steps, "back"), Value::string("a,,b".into()));
        // bound-out check
        assert_eq!(run("string.join(\"a,b\", [\"a\", \"b\"], \",\")").len(), 1);
        assert!(run("string.join(\"nope\", [\"a\", \"b\"], \",\")").is_empty());
        // strict everywhere: non-list slot, non-string separator, and
        // the non-string ITEM (the list.concat item discipline)
        type_error("string.join(s, u, \",\")", "list", "var");
        type_error("string.join(s, [\"a\"], 2)", "string", "int");
        type_error("string.join(s, [\"a\", 2], \",\")", "string", "int");
    }

    #[test]
    fn string_trim_family_white_space_clusters() {
        let trim = |s: &str| {
            let src = format!("string.trim(t, \"{s}\")");
            bound(&run(&src), "t")
        };
        // ascii ends, interior whitespace kept, all-whitespace and empty
        assert_eq!(trim("  hi  "), Value::string("hi".into()));
        assert_eq!(trim("  a  b  "), Value::string("a  b".into()));
        assert_eq!(trim(" "), Value::string("".into()));
        assert_eq!(trim(""), Value::string("".into()));
        assert_eq!(trim("hi"), Value::string("hi".into()));
        // pinned members beyond ASCII: NBSP (U+00A0), ideographic space
        // (U+3000), tab/LF/CR; the concrete syntax has no escapes, so the
        // fixtures are built Rust-side
        let nbsp = "\u{A0}";
        assert_eq!(trim(&format!("{nbsp}x{nbsp}")), Value::string("x".into()));
        assert_eq!(trim("\u{3000}x\u{3000}"), Value::string("x".into()));
        assert_eq!(trim("\t\nx\r\n"), Value::string("x".into()));
        // a NON-member is kept: U+2011 (non-breaking hyphen) is not
        // White_Space
        assert_eq!(trim("\u{2011}x"), Value::string("\u{2011}x".into()));
        // the grapheme-wise rule: a space carrying a combining mark is
        // ONE cluster and is not ENTIRELY White_Space — it stays
        let marked = " \u{301}";
        assert_eq!(
            trim(&format!("{marked}x")),
            Value::string(format!("{marked}x"))
        );
        // the one-sided variants
        assert_eq!(
            bound(&run("string.trim_start(t, \"  hi  \")"), "t"),
            Value::string("hi  ".into())
        );
        assert_eq!(
            bound(&run("string.trim_end(t, \"  hi  \")"), "t"),
            Value::string("  hi".into())
        );
        // wrong type throws
        type_error("string.trim(t, 1)", "string", "int");
    }

    #[test]
    fn string_pad_family_grapheme_width_truncation_totals() {
        // cycle + truncate to fill exactly
        assert_eq!(
            bound(&run("string.pad_start(p, \"abc\", 5, \"xy\")"), "p"),
            Value::string("xyabc".into())
        );
        assert_eq!(
            bound(&run("string.pad_start(p, \"a\", 5, \"xy\")"), "p"),
            Value::string("xyxya".into())
        );
        assert_eq!(
            bound(&run("string.pad_end(p, \"a\", 5, \"xy\")"), "p"),
            Value::string("axyxy".into())
        );
        // total: len ≤ length is the ordinary no-op — a negative len
        // included (unary negation; no negative literal syntax needed)
        assert_eq!(
            bound(&run("string.pad_start(p, \"abc\", 3, \"xy\")"), "p"),
            Value::string("abc".into())
        );
        assert_eq!(
            bound(&run("string.pad_start(p, \"abcdef\", 2, \"xy\")"), "p"),
            Value::string("abcdef".into())
        );
        let steps = run("-(n, 3), string.pad_start(p, \"abc\", n, \"xy\")");
        assert_eq!(bound(&steps, "p"), Value::string("abc".into()));
        // the fill never splits a cluster: the flag is ONE grapheme, so
        // width 3 = two pad clusters + the flag
        let flag = "\u{1F1FA}\u{1F1F8}";
        let steps = run(&format!("string.pad_start(p, \"{flag}\", 3, \"ab\")"));
        assert_eq!(bound(&steps, "p"), Value::string(format!("ab{flag}")));
        // empty pad_str with an actual gap FAILS (the emptiness rule);
        // with no gap it is the ordinary no-op
        assert!(run("string.pad_start(p, \"a\", 3, \"\")").is_empty());
        assert!(run("string.pad_end(p, \"a\", 3, \"\")").is_empty());
        assert_eq!(
            bound(&run("string.pad_start(p, \"abc\", 3, \"\")"), "p"),
            Value::string("abc".into())
        );
        // bound-out check; the non-int len throws the bound discipline;
        // wrong types throw
        assert_eq!(
            run("string.pad_start(\"xyabc\", \"abc\", 5, \"xy\")").len(),
            1
        );
        assert!(run("string.pad_start(\"nope\", \"abc\", 5, \"xy\")").is_empty());
        type_error(
            "string.pad_start(p, \"abc\", \"x\", \"y\")",
            "number",
            "string",
        );
        type_error("string.pad_start(p, 1, 3, \"y\")", "string", "int");
        type_error("string.pad_start(p, \"abc\", 5, 1)", "string", "int");
    }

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

    // ---- The bytes operation family (ADR-0028) ----

    #[test]
    fn bytes_accessors_bind_check_and_fail_bounds() {
        // length: the byte count, the empty value included
        let steps = run("bytes.length(out, $6869)");
        assert_eq!(steps.len(), 1);
        assert_eq!(bound(&steps, "out"), Value::int(2));
        assert_eq!(run("bytes.length(out, $)").len(), 1);
        // concat: binary, identity both ways over the empty value; the
        // bound-out check unifies or fails
        let steps = run("bytes.concat(out, $68, $69)");
        assert_eq!(steps.len(), 1);
        assert_eq!(bound(&steps, "out"), Value::bytes([0x68, 0x69]));
        assert_eq!(run("bytes.concat(out, $6869, $)").len(), 1);
        assert_eq!(run("bytes.concat($6869, $68, $69)").len(), 1);
        assert!(run("bytes.concat($00, $68, $69)").is_empty());
        // at: the 0-based byte as an int; bounds fail the predicate
        let steps = run("bytes.at(out, $6869, 1)");
        assert_eq!(steps.len(), 1);
        assert_eq!(bound(&steps, "out"), Value::int(0x69));
        assert!(run("bytes.at(out, $6869, 2)").is_empty());
        assert!(run("bytes.at(out, $6869, -1)").is_empty());
        assert!(run("bytes.at(out, $, 0)").is_empty());
        type_error("bytes.at(out, $6869, \"x\")", "number", "string");
        // slice: half-open, exact bounds, no clamping; start = end is empty
        let steps = run("bytes.slice(out, $6869, 1, 2)");
        assert_eq!(bound(&steps, "out"), Value::bytes([0x69]));
        let steps = run("bytes.slice(out, $a9f4f00f, 2, 4)");
        assert_eq!(bound(&steps, "out"), Value::bytes([0xf0, 0x0f]));
        assert_eq!(run("bytes.slice(out, $6869, 1, 1)").len(), 1);
        assert!(run("bytes.slice(out, $6869, 1, 3)").is_empty()); // end beyond
        assert!(run("bytes.slice(out, $6869, 2, 1)").is_empty()); // start > end
        assert!(run("bytes.slice(out, $6869, -1, 2)").is_empty()); // negative
        type_error("bytes.slice(out, $6869, \"a\", 2)", "number", "string");
        // strict input slots on every accessor (the string.concat discipline;
        // a deref'd unbound operand reports var — strictness after deref)
        type_error("bytes.length(out, \"x\")", "bytes", "string");
        type_error("bytes.concat(out, 1, $)", "bytes", "int");
        type_error("bytes.slice(out, 1, 0, 0)", "bytes", "int");
        type_error("bytes.length(out, u)", "bytes", "var");
        // a var chain to bytes works
        let steps = run("b = $68, bytes.concat(out, b, $69)");
        assert_eq!(bound(&steps, "out"), Value::bytes([0x68, 0x69]));
    }

    #[test]
    fn bytes_encodings_pin_canonical_forms_and_round_trip() {
        // hex encode: canonical lowercase, separator-free; the printer
        // agreement pin — `$` + encode == the printer's rendering
        let steps = run("bytes.hex.encode(out, $a9f4f00f)");
        assert_eq!(bound(&steps, "out"), Value::string("a9f4f00f".into()));
        let steps = run("bytes.hex.encode(enc, $6869), string.display(disp, $6869)");
        let enc = bound(&steps, "enc");
        let ValueData::String(enc_text) = &*enc.0 else {
            panic!("hex.encode binds a string")
        };
        assert_eq!(bound(&steps, "disp"), Value::string(format!("${enc_text}")));
        // hex decode: case-insensitive in, canonical bytes out; checked —
        // odd length and non-hex digits bind fail(), the empty string ok($)
        assert_eq!(
            bound(&run("bytes.hex.decode(out, \"FF\")"), "out"),
            ok_value(Value::bytes([0xff]))
        );
        assert_eq!(
            bound(&run("bytes.hex.decode(out, \"\")"), "out"),
            ok_value(Value::bytes([]))
        );
        assert_eq!(
            bound(&run("bytes.hex.decode(out, \"6\")"), "out"),
            fail_value()
        );
        assert_eq!(
            bound(&run("bytes.hex.decode(out, \"6g\")"), "out"),
            fail_value()
        );
        // `_` is source sugar, not an encoding property — rejected even at
        // an even length
        assert_eq!(
            bound(&run("bytes.hex.decode(out, \"_6869_\")"), "out"),
            fail_value()
        );
        // hex round-trip identity over a corpus including the empty value
        for lit in ["$", "$00", "$ff", "$a9f4f00f", "$68c3a96c6c6f"] {
            let src = format!(
                "bytes.hex.encode(e, {lit}), bytes.hex.decode(out, e), test.eq(out, ok({lit}))"
            );
            assert_eq!(run(&src).len(), 1, "{lit}");
        }
        // base64: RFC 4648 test vectors — every pad shape plus the empty
        assert_eq!(
            bound(&run("bytes.base64.encode(out, $666f6f)"), "out"),
            Value::string("Zm9v".into())
        );
        assert_eq!(
            bound(&run("bytes.base64.encode(out, $66)"), "out"),
            Value::string("Zg==".into())
        );
        assert_eq!(
            bound(&run("bytes.base64.encode(out, $666f)"), "out"),
            Value::string("Zm8=".into())
        );
        assert_eq!(
            bound(&run("bytes.base64.encode(out, $)"), "out"),
            Value::string("".into())
        );
        // base64 decode: strict canonical — bad length, whitespace, and
        // non-canonical trailing bits (either pad shape) all bind fail()
        assert_eq!(
            bound(&run("bytes.base64.decode(out, \"Zm9v\")"), "out"),
            ok_value(Value::bytes([0x66, 0x6f, 0x6f]))
        );
        assert_eq!(
            bound(&run("bytes.base64.decode(out, \"\")"), "out"),
            ok_value(Value::bytes([]))
        );
        for bad in ["Zm9", "Zm9v ", "Zm9=", "Zh=="] {
            let src = format!("bytes.base64.decode(out, \"{bad}\")");
            assert_eq!(bound(&run(&src), "out"), fail_value(), "{bad}");
        }
        // base64 round-trip identity over the same corpus shapes
        for lit in ["$", "$66", "$666f", "$666f6f", "$68c3a96c6c6f20e28692"] {
            let src = format!(
                "bytes.base64.encode(e, {lit}), bytes.base64.decode(out, e), test.eq(out, ok({lit}))"
            );
            assert_eq!(run(&src).len(), 1, "{lit}");
        }
        // the decodes parse a carrier string: a wrong type throws (the
        // string.utf8.decode split — malformed content is the checked case)
        type_error("bytes.hex.decode(out, $68)", "string", "bytes");
        type_error("bytes.base64.decode(out, 1)", "string", "int");
        type_error("bytes.hex.decode(out, u)", "string", "var");
        // the encoders are strict bytes
        type_error("bytes.hex.encode(out, \"68\")", "bytes", "string");
        type_error("bytes.base64.encode(out, 1)", "bytes", "int");
    }

    // ---- The runtime type-check predicates (int/string/map/box) ----

    #[test]
    fn type_checks_accept_their_type_and_fail_others() {
        // accept: the named type proceeds — one solution, no throw. Lists
        // are boxes (box/1 accepts them, any shape, empty included); maps
        // take pairs and set members alike.
        for src in [
            "int(1)",
            "float(1.5)",
            r#"string("hello")"#,
            "bytes($6869)",
            "bytes($)",
            "map({1, 2, 3})",
            "map({1 => 10})",
            "map({})",
            "box([1, 2, 3])",
            "box([])",
            "box(foo(1))",
            // checks read through bindings (the deref discipline)
            "x = 1, int(x)",
            r#"a = s, s = "hi", string(a)"#,
        ] {
            assert_eq!(run(src).len(), 1, "{src}");
        }
        // fail: another type, another collection's sugar, an unresolved
        // argument. `is_empty` pins the whole convention at once — a throw
        // would surface as one Err step, so these assert zero solutions
        // without a throw (mismatch is the no answer, never an error).
        for src in [
            r#"int("hello")"#,
            "int([1])", // a list is a box, not an int
            "string(1)",
            "bytes(1)",
            r#"bytes("hi")"#,
            "map([1, 2, 3])", // a list is a box, not a map
            "box(1)",
            "box({1, 2})",   // a map is not a box
            "int(x)",        // unresolved: nothing to check → fail
            "int(x), x = 1", // order-sensitive: the check sees the var
        ] {
            assert!(run(src).is_empty(), "{src}");
        }
        // arity miss is the ordinary dispatch-miss throw
        let steps = run("int(1, 2)");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items[0], Value::string("int".into()));
        assert_eq!(items[1], Value::int(2));
    }

    // ---- box/3: the box value's structural view ----

    #[test]
    fn box3_constructs_destructures_and_checks() {
        // construction: unresolved v binds to id + items — the id slot is
        // the 0-item entity-reference form
        let steps = run("box(b, range.to(), [0, 10])");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "b").map(|(_, v)| v.clone()),
            Some(Value::box_(
                crate::idents::id("range.to"),
                vec![Value::int(0), Value::int(10)]
            ))
        );
        // decomposition: resolved v unifies both slots — tag is the 0-item
        // entity ref, items the list
        let steps = run("box(range.to(0, 10), tag, items)");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "tag").map(|(_, v)| v.clone()),
            Some(Value::box_(crate::idents::id("range.to"), Vec::new()))
        );
        assert_eq!(
            b.iter().find(|(n, _)| n == "items").map(|(_, v)| v.clone()),
            Some(Value::list(vec![Value::int(0), Value::int(10)]))
        );
        // partially-ground v unifies item-wise
        let steps = run("box(range.to(x, 10), range.to(), [0, 10])");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "x").map(|(_, v)| v.clone()),
            Some(Value::int(0))
        );
        // lists are boxes: decomposing yields the list() id; constructing
        // over list() rebuilds the list
        let steps = run("box([1, 2], tag, items)");
        assert_eq!(steps.len(), 1);
        let b = steps[0].as_ref().unwrap();
        assert_eq!(
            b.iter().find(|(n, _)| n == "tag").map(|(_, v)| v.clone()),
            Some(Value::box_(crate::idents::LIST, Vec::new()))
        );
        assert_eq!(run("box(l, list(), [1, 2])").len(), 1);
        // check mode: all three ground — holds, and misses on a mismatch
        assert_eq!(run("box(range.to(0, 10), range.to(), [0, 10])").len(), 1);
        assert!(run("box(range.to(0, 10), range.to(), [0, 1])").is_empty());
        // the never-throws discipline: every ill-shaped or unresolved slot
        // is a plain failure — is_empty pins it at once (a throw would
        // surface as one Err step)
        for src in [
            "box(_, range.to(0, 10), [0, 10])", // compound box value: not an entity ref
            "box(_, range.to(), range.to(0, 10))", // items: a box, not a list
            "box(_, 1, [0])",                   // id: not a box at all
            "box(_, {1}, [0])",                 // a map is not a box
            r#"box("hello", _, _)"#,            // v: not a box → unification fails
            "box(_, id, [0])",                  // construct: unresolved id — no id to read
            "box(_, range.to(), items)",        // construct: unresolved items
            "box(x, tag, items), x = range.to(0, 10)", // order-sensitive like the type checks
        ] {
            assert!(run(src).is_empty(), "{src}");
        }
        // arity miss stays the ordinary dispatch-miss throw
        let steps = run("box(v, [1])");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.does_not_exist"));
        assert_eq!(items[0], Value::string("box".into()));
        assert_eq!(items[1], Value::int(2));
    }

    // ---- Phase ④: throw/1 + the does_not_exist box ----

    #[test]
    fn throw_carries_any_value() {
        // a box (the bar("error") idiom — predicate-shaped data, never dispatched)
        let steps = run("throw(bar(\"error\"))");
        assert_eq!(
            steps[0].as_ref().unwrap_err(),
            &Value::box_(
                crate::idents::id("bar"),
                vec![Value::string("error".into())]
            )
        );
        // a plain int
        let steps = run("throw(42)");
        assert_eq!(steps[0].as_ref().unwrap_err(), &Value::int(42));
        // a standard error box
        let steps = run("throw(db.error.type_mismatch(\"int\", \"string\"))");
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"));
        assert_eq!(items[0], Value::string("int".into()));
        // computed payload: a var bound at run time (ADR-0011 decision 6)
        let steps = run("p = \"boom\", throw(p)");
        assert_eq!(
            steps[0].as_ref().unwrap_err(),
            &Value::string("boom".into())
        );
    }

    #[test]
    fn non_ground_map_payload_fails_the_throw() {
        // the None-materialization pin: a map-shaped payload with a
        // non-ground key cannot be produced — the throw FAILS (ADR-0004's
        // dynamic rule), it does not throw
        assert!(run("throw({_, 1})").is_empty());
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

    // ---- The list and map operation vocabulary ----

    /// The named binding of the first solution, or panic.
    fn bound(steps: &[Result<Vec<(String, Value)>, Value>], name: &str) -> Value {
        steps[0]
            .as_ref()
            .unwrap()
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("no binding {name:?}"))
    }

    /// Every solution's named binding, in solution order (generators).
    fn all_bound(steps: &[Result<Vec<(String, Value)>, Value>], name: &str) -> Vec<Value> {
        steps
            .iter()
            .map(|s| {
                s.as_ref()
                    .unwrap()
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| panic!("no binding {name:?}"))
            })
            .collect()
    }

    /// The first solution throws `db.error.type_mismatch(expected, received)`.
    fn type_error(src: &str, expected: &str, received: &str) {
        let steps = run(src);
        let (head, items) = steps[0].as_ref().unwrap_err().resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("db.error.type_mismatch"), "{src}");
        assert_eq!(items[0], Value::string(expected.into()), "{src}");
        assert_eq!(items[1], Value::string(received.into()), "{src}");
    }

    fn listv(xs: Vec<Value>) -> Value {
        Value::list(xs)
    }

    #[test]
    fn list_length_first_rest_append() {
        assert_eq!(bound(&run("list.length(n, [1, 2, 3])"), "n"), Value::int(3));
        assert_eq!(run("list.length(2, [1, 2])").len(), 1); // bound-out check
        assert!(run("list.length(3, [1, 2])").is_empty());
        assert_eq!(bound(&run("list.first(x, [10, 20])"), "x"), Value::int(10));
        assert!(run("list.first(x, [])").is_empty()); // empty → zero solutions
        assert_eq!(
            bound(&run("list.rest(r, [1, 2, 3])"), "r"),
            listv(vec![Value::int(2), Value::int(3)])
        );
        assert_eq!(bound(&run("list.rest(r, [1])"), "r"), listv(Vec::new()));
        assert!(run("list.rest(r, [])").is_empty());
        assert_eq!(
            bound(&run("list.append(out, [1], [2, 3])"), "out"),
            listv(vec![Value::int(1), Value::int(2), Value::int(3)])
        );
        assert_eq!(
            bound(&run("list.append(out, [], [])"), "out"),
            listv(Vec::new())
        );
        // strict input slots: non-list throws type_mismatch("list", received)
        type_error("list.length(n, \"s\")", "list", "string");
        type_error("list.length(n, foo(1))", "list", "box");
        type_error("list.length(n, u)", "list", "var");
        type_error("list.first(x, {})", "list", "map");
        type_error("list.rest(r, 1)", "list", "int");
    }

    #[test]
    fn list_at_index_reverse_sort() {
        assert_eq!(
            bound(&run("list.at(x, [10, 20, 30], 1)"), "x"),
            Value::int(20)
        );
        assert_eq!(run("list.at(30, [10, 20, 30], 2)").len(), 1);
        assert!(run("list.at(x, [10], 1)").is_empty()); // out of bounds
        // negative index: the folded literal, directly in argument position
        // (commas are hard boundaries — `parses_comma_is_a_hard_boundary`)
        assert!(run("list.at(x, [10], -1)").is_empty()); // out of bounds
        type_error("list.at(x, [10], \"0\")", "number", "string");
        type_error("list.at(x, [10], u)", "number", "var");
        // index: FIRST match, exact equality
        assert_eq!(
            bound(&run("list.index(i, 20, [10, 20, 20])"), "i"),
            Value::int(1)
        );
        assert!(run("list.index(i, 99, [10, 20])").is_empty());
        assert_eq!(run("list.index(1, 20, [10, 20, 20])").len(), 1);
        assert_eq!(
            bound(&run("list.reverse(r, [1, 2, 3])"), "r"),
            listv(vec![Value::int(3), Value::int(2), Value::int(1)])
        );
        // sort rides the STANDARD order (type-tag-first): ints before strings
        assert_eq!(
            bound(&run("list.sort(s, [\"b\", 1, \"a\", 2])"), "s"),
            listv(vec![
                Value::int(1),
                Value::int(2),
                Value::string("a".into()),
                Value::string("b".into()),
            ])
        );
        assert_eq!(run("list.sort([1, 2], [2, 1])").len(), 1);
    }

    #[test]
    fn list_member_tests_and_enumerates() {
        // ground probe: the test reading, no choicepoint
        assert_eq!(run("list.member(2, [1, 2, 1])").len(), 1);
        assert!(run("list.member(3, [1, 2, 1])").is_empty());
        // unbound probe: enumerate in order, duplicates preserved
        assert_eq!(
            all_bound(&run("list.member(x, [1, 2, 1])"), "x"),
            vec![Value::int(1), Value::int(2), Value::int(1)]
        );
        // partially-ground probe: binds per candidate, skips non-matching
        assert_eq!(
            all_bound(&run("list.member([a, 2], [[1, 2], [3, 4], [5, 2]])"), "a"),
            vec![Value::int(1), Value::int(5)]
        );
        // enumeration composes with the collect mechanism
        assert_eq!(
            bound(
                &run("list.collect(out, [x]:: list.member(x, [1, 2]) end)"),
                "out"
            ),
            listv(vec![Value::int(1), Value::int(2)])
        );
        type_error("list.member(1, \"s\")", "list", "string");
    }

    #[test]
    fn list_concat_flattens_one_level() {
        assert_eq!(
            bound(&run("list.concat(out, [[1], [2, 3], []])"), "out"),
            listv(vec![Value::int(1), Value::int(2), Value::int(3)])
        );
        assert_eq!(
            bound(&run("list.concat(out, [])"), "out"),
            listv(Vec::new())
        );
        // every element must be a list
        type_error("list.concat(out, [[1], 2])", "list", "int");
    }

    #[test]
    fn list_map_applies_the_function_clause() {
        let sq = "[y, x]:: y = x * x end";
        assert_eq!(
            bound(
                &run(format!("list.map(out, [1, 2, 3], {sq})").as_str()),
                "out"
            ),
            listv(vec![Value::int(1), Value::int(4), Value::int(9)])
        );
        // multi-solution function: every output collected, in order
        let multi = "[y, x]:: range.to(y, 0, x) end";
        assert_eq!(
            bound(
                &run(format!("list.map(out, [1, 2], {multi})").as_str()),
                "out"
            ),
            listv(vec![Value::int(0), Value::int(0), Value::int(1)])
        );
        // zero-solution element contributes nothing (the collect filter reading)
        let partial = "[y, x]:: >(x, 1), y = x end";
        assert_eq!(
            bound(
                &run(format!("list.map(out, [1, 2, 3], {partial})").as_str()),
                "out"
            ),
            listv(vec![Value::int(2), Value::int(3)])
        );
        // the stored-clause-value form: a var bound to a clause value via =
        assert_eq!(
            bound(
                &run("f = [y, x]:: y = x + x end, list.map(out, [1, 2], f)"),
                "out"
            ),
            listv(vec![Value::int(2), Value::int(4)])
        );
        // wrong parameter count fails the predicate (the [out, x]:: shape)
        assert!(run("list.map(out, [1], [x]:: x = 1 end)").is_empty());
        // a body throw propagates as-is
        let steps = run("list.map(out, [7], [y, x]:: throw(x) end)");
        assert_eq!(steps[0].as_ref().unwrap_err(), &Value::int(7));
        type_error("list.map(out, \"s\", [y, x]:: y = x end)", "list", "string");
    }

    #[test]
    fn list_filter_keeps_the_survivors() {
        assert_eq!(
            bound(
                &run("list.filter(out, [1, 2, 3, 4], [x]:: >(x, 2) end)"),
                "out"
            ),
            listv(vec![Value::int(3), Value::int(4)])
        );
        assert_eq!(
            bound(&run("list.filter(out, [1, 2], [x]:: >(x, 9) end)"), "out"),
            listv(Vec::new())
        );
        // multi-solution pred: the item is kept ONCE (solutions consumed,
        // not propagated — the test.ok counting semantics)
        assert_eq!(
            bound(
                &run("list.filter(out, [1, 2], [x]:: range.to(y, 0, x) end)"),
                "out"
            ),
            listv(vec![Value::int(1), Value::int(2)])
        );
        assert!(run("list.filter(out, [1], [x, y]:: x = y end)").is_empty());
    }

    #[test]
    fn map_length_member_get() {
        assert_eq!(
            bound(&run("map.length(n, {1 => 10, 2})"), "n"),
            Value::int(2)
        );
        assert_eq!(bound(&run("map.length(n, {})"), "n"), Value::int(0));
        type_error("map.length(n, [1])", "map", "box");
        type_error("map.length(n, \"s\")", "map", "string");
        // member: ground key tests (set members included)
        assert_eq!(run("map.member(1, {1 => 10, 2})").len(), 1);
        assert!(run("map.member(9, {1 => 10})").is_empty());
        assert_eq!(run("map.member(2, {1 => 10, 2})").len(), 1);
        // non-ground key: the existential reading — the non-empty test
        assert_eq!(run("map.member(k, {1 => 10})").len(), 1);
        assert!(run("map.member(k, {})").is_empty());
        assert_eq!(run("map.member(_, {1 => 10})").len(), 1);
        assert!(run("map.member(_, {})").is_empty());
        // get: the ok/fail option reading (absent and set-member both fail())
        assert_eq!(
            bound(&run("map.get(out, {1 => 10, 2}, 1)"), "out"),
            Value::box_(crate::idents::OK, vec![Value::int(10)])
        );
        assert_eq!(
            bound(&run("map.get(out, {1 => 10, 2}, 2)"), "out"),
            Value::box_(crate::idents::FAIL, Vec::new())
        );
        assert_eq!(
            bound(&run("map.get(out, {1 => 10}, 9)"), "out"),
            Value::box_(crate::idents::FAIL, Vec::new())
        );
        assert_eq!(run("map.get(ok(10), {1 => 10}, 1)").len(), 1);
        assert!(run("map.get(ok(11), {1 => 10}, 1)").is_empty());
        assert!(run("map.get(fail(), {1 => 10}, 2)").len() == 1);
        // the key must be ground
        type_error("map.get(out, {1 => 10}, k)", "ground", "var");
        type_error("map.get(out, \"s\", 1)", "map", "string");
    }

    #[test]
    fn map_put_remove() {
        // insert; the input map is untouched (immutable values)
        let steps = run("m = {1 => 10}, map.put(out, m, 2, 20)");
        assert_eq!(
            bound(&steps, "m"),
            Value::map(im::ordmap! {Value::int(1) => Some(Value::int(10))})
        );
        assert_eq!(
            bound(&steps, "out"),
            Value::map(im::ordmap! {
                Value::int(1) => Some(Value::int(10)),
                Value::int(2) => Some(Value::int(20))
            })
        );
        // replace (the map.collect last-wins rule)
        assert_eq!(
            bound(&run("map.put(out, {1 => 10}, 1, 99)"), "out"),
            Value::map(im::ordmap! {Value::int(1) => Some(Value::int(99))})
        );
        // putting over a set member gives it a value
        assert_eq!(
            bound(&run("map.put(out, {1}, 1, 5)"), "out"),
            Value::map(im::ordmap! {Value::int(1) => Some(Value::int(5))})
        );
        // non-ground key: insertion failure is GOAL failure (ADR-0004)
        assert!(run("map.put(out, {}, k, 1)").is_empty());
        // remove: pair and set member keys; absent key is a no-op
        assert_eq!(
            bound(&run("map.remove(out, {1 => 10, 2 => 20}, 1)"), "out"),
            Value::map(im::ordmap! {Value::int(2) => Some(Value::int(20))})
        );
        assert_eq!(
            bound(&run("map.remove(out, {1 => 10, 2}, 2)"), "out"),
            Value::map(im::ordmap! {Value::int(1) => Some(Value::int(10))})
        );
        assert_eq!(
            bound(&run("map.remove(out, {1 => 10}, 9)"), "out"),
            Value::map(im::ordmap! {Value::int(1) => Some(Value::int(10))})
        );
        type_error("map.remove(out, {1 => 10}, k)", "ground", "var");
    }

    #[test]
    fn map_item_enumerates_pairs_in_key_order() {
        // both probes unbound: every pair, in key order
        let steps = run("map.item(k, v, {2 => 20, 1 => 10})");
        assert_eq!(all_bound(&steps, "k"), vec![Value::int(1), Value::int(2)]);
        assert_eq!(all_bound(&steps, "v"), vec![Value::int(10), Value::int(20)]);
        // ground key: deterministic — at most the one entry
        assert_eq!(
            bound(&run("map.item(2, v, {1 => 10, 2 => 20})"), "v"),
            Value::int(20)
        );
        assert_eq!(run("map.item(2, 20, {1 => 10, 2 => 20})").len(), 1);
        assert!(run("map.item(9, v, {1 => 10, 2 => 20})").is_empty());
        // set members have no value: item is pairs only
        assert!(run("map.item(2, v, {1 => 10, 2})").is_empty());
        // ground value, unbound key: the matching entry
        assert_eq!(
            bound(&run("map.item(k, 20, {1 => 10, 2 => 20})"), "k"),
            Value::int(2)
        );
        // partially-ground key: binds per candidate
        let steps = run("map.item([1, x], v, {[1, 2] => 10, [3, 4] => 20})");
        assert_eq!(all_bound(&steps, "x"), vec![Value::int(2)]);
        assert_eq!(all_bound(&steps, "v"), vec![Value::int(10)]);
        type_error("map.item(k, v, [1])", "map", "box");
    }

    #[test]
    fn map_keys_values_items() {
        assert_eq!(
            bound(&run("map.keys(out, {2, 1 => 10})"), "out"),
            listv(vec![Value::int(1), Value::int(2)]) // set members included
        );
        assert_eq!(bound(&run("map.keys(out, {})"), "out"), listv(Vec::new()));
        assert_eq!(
            bound(&run("map.values(out, {2, 1 => 10})"), "out"),
            listv(vec![Value::int(10)]) // pairs only
        );
        // items: EVERY entry, lossless — a set member's value is fail()
        assert_eq!(
            bound(&run("map.items(out, {2, 1 => 10})"), "out"),
            listv(vec![
                listv(vec![Value::int(1), Value::int(10)]),
                listv(vec![
                    Value::int(2),
                    Value::box_(crate::idents::FAIL, Vec::new())
                ]),
            ])
        );
    }

    // ---- The ordering vocabulary (stdlib.md "Ordering", ADR-0037) ----

    /// The ordering case values (the 0-item ADR-0037 enum cases).
    fn ordv(name: &str) -> Value {
        Value::box_(crate::idents::id(name), Vec::new())
    }

    /// The `run` harness over the real glossary — the DB-resident path: the
    /// ord.* wrappers and selectors are glossary clauses over the native
    /// `ord.cmp` (ADR-0038, the boolean/option/result landing path), so
    /// their tests ask against a machine whose basis holds the loaded
    /// glossary (the run_loaded precedent in machine.rs's tests).
    fn run_loaded(src: &str) -> Vec<Result<Vec<(String, Value)>, Value>> {
        let items = parse_top(src).expect("parse failed");
        let mut machine = Machine::new();
        let glossary = std::fs::read_to_string(crate::validator::GLOSSARY_PATH).unwrap();
        crate::glossary::load_glossary_into(
            &mut machine.db,
            &mut machine.checkout,
            &glossary,
            None,
            crate::db::TxStamp::Fresh,
        )
        .expect("glossary load failed");
        let ident_datoms: Vec<Datom> = machine
            .checkout
            .datoms(None, Some(crate::idents::DB_IDENT), None)
            .collect();
        for d in ident_datoms {
            if let Ok(name) = d.value.resolve_string() {
                machine.idents.register_entity(d.entity, name);
            }
        }
        let (predicate, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("lower failed");
        machine
            .ask(predicate, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect()
    }

    #[test]
    fn ord_cmp_standard_ordering() {
        // cmp: the three-way enum result, numeric and cross-tag
        assert_eq!(bound(&run("ord.cmp(o, 1, 2)"), "o"), ordv("ord.lt"));
        assert_eq!(bound(&run("ord.cmp(o, 2, 1)"), "o"), ordv("ord.gt"));
        assert_eq!(bound(&run("ord.cmp(o, 1, 1)"), "o"), ordv("ord.eq"));
        // ints precede floats wholesale (tag order — never numeric across
        // tags): 1 before 1.5, and 1.5 after 2 despite being numerically less
        assert_eq!(bound(&run("ord.cmp(o, 1, 1.5)"), "o"), ordv("ord.lt"));
        assert_eq!(bound(&run("ord.cmp(o, 1.5, 2)"), "o"), ordv("ord.gt"));
        // the heterogeneous reading the infix operators refuse:
        // ints precede strings (type-tag-first)
        assert_eq!(bound(&run("ord.cmp(o, 1, \"a\")"), "o"), ordv("ord.lt"));
        // NaN's fixed placement: canonical NaN sorts greatest (total_cmp)
        assert_eq!(bound(&run("ord.cmp(o, nan, 1)"), "o"), ordv("ord.gt"));
        assert_eq!(bound(&run("ord.cmp(o, nan, nan)"), "o"), ordv("ord.eq"));
        // out slots check when bound
        assert_eq!(run("ord.cmp(ord.lt(), 1, 2)").len(), 1);
        assert!(run("ord.cmp(ord.gt(), 1, 2)").is_empty());
        // unresolved input fails (the family's only failure mode)
        assert!(run("ord.cmp(o, u, 1)").is_empty());
        assert_eq!(run("u = 0, ord.cmp(o, u, 1)").len(), 1);
    }

    #[test]
    fn ord_wrappers_are_clauses_over_cmp() {
        // the DB-resident definitions (docs/glossary.mnt, ADR-0038): the
        // wrappers and selectors ask the loaded glossary, not this file
        // min/max: tie takes the FIRST argument (ord-equal means =-equal)
        assert_eq!(bound(&run_loaded("ord.min(m, 2, 1)"), "m"), Value::int(1));
        assert_eq!(bound(&run_loaded("ord.max(m, 2, 1)"), "m"), Value::int(2));
        assert_eq!(
            bound(&run_loaded("ord.min(m, \"a\", 1)"), "m"),
            Value::int(1)
        );
        assert_eq!(
            bound(&run_loaded("ord.max(m, \"a\", 1)"), "m"),
            Value::string("a".into())
        );
        assert_eq!(bound(&run_loaded("ord.min(m, 7, 7)"), "m"), Value::int(7));
        assert!(run_loaded("ord.min(m, u, 1)").is_empty());
        // a bare session can compare but not ask: the wrappers are glossary
        // clauses, absent before a load (the does-not-exist throw)
        assert!(run("ord.lt(1, 2)").into_iter().all(|s| s.is_err()));
        // the wrappers: subject-first, never throw, heterogeneous reading
        assert_eq!(run_loaded("ord.lt(1, 2)").len(), 1);
        assert!(run_loaded("ord.lt(2, 1)").is_empty());
        assert_eq!(run_loaded("ord.le(1, 1)").len(), 1);
        assert!(run_loaded("ord.le(2, 1)").is_empty());
        assert_eq!(run_loaded("ord.gt(\"a\", 1)").len(), 1); // strings after ints
        assert!(run_loaded("ord.gt(1, \"a\")").is_empty());
        assert_eq!(run_loaded("ord.ge(2, 2)").len(), 1);
        assert!(run_loaded("ord.lt(1, u)").is_empty());
        // no strict input slots: a non-numeric operand is ordinary data
        assert_eq!(run_loaded("ord.lt(1, \"a\")").len(), 1);
    }

    #[test]
    fn ord_enum_type_edges() {
        // the core-seeded graph (ADR-0037 decision 1): each case joins the
        // enum twice — db.schema membership and db.schema.extends — and the
        // enum itself extends db.type (the ADR-0016 decision-6 shape)
        let cases = ["ord.lt", "ord.eq", "ord.gt"];
        for case in cases {
            let runs = run(&format!(
                "db.datom({case}(), db.schema(), m), db.datom({case}(), db.schema.extends(), m2)"
            ));
            assert_eq!(
                (bound(&runs, "m"), bound(&runs, "m2")),
                (ordv("ord.ordering"), ordv("ord.ordering"))
            );
        }
        let runs = run(
            "db.datom(ord.ordering(), db.schema(), s), db.datom(ord.ordering(), db.schema.extends(), t)",
        );
        assert_eq!(bound(&runs, "s"), ordv("db.schema"));
        assert_eq!(
            bound(&runs, "t"),
            Value::box_(crate::idents::id("db.type"), Vec::new())
        );
    }

    // ---- The parsing family (stdlib.md "Parsing", #43) ----

    /// The engine-built span value (the reserved `span` derivation).
    fn spanv(offset: i64, line: i64, col: i64) -> Value {
        Value::box_(
            crate::idents::id("span"),
            vec![Value::int(offset), Value::int(line), Value::int(col)],
        )
    }

    /// fail(db.error.parse(span, expected)) — the parser failure value.
    fn fail_parse(span: Value, expected: &str) -> Value {
        Value::box_(
            crate::idents::FAIL,
            vec![Value::box_(
                crate::idents::id("db.error.parse"),
                vec![span, Value::string(expected.to_string())],
            )],
        )
    }

    /// ok([value, rest]) — the parser clause contract's success shape.
    fn ok_pair(a: Value, b: Value) -> Value {
        Value::box_(crate::idents::OK, vec![listv(vec![a, b])])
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
    fn span_of_computes_lines_columns_and_fails_out_of_bounds() {
        // after the LF: line 2, column 1
        assert_eq!(
            bound(&run("span.of(sp, \"a\\nbc\", 2)"), "sp"),
            spanv(2, 2, 1)
        );
        // offset == length is the EOF position
        assert_eq!(bound(&run("span.of(sp, \"ab\", 2)"), "sp"), spanv(2, 1, 3));
        // the empty string at offset 0 (the parser family's empty-input span)
        assert_eq!(bound(&run("span.of(sp, \"\", 0)"), "sp"), spanv(0, 1, 1));
        // a tab counts one byte; columns count bytes
        assert_eq!(
            bound(&run("span.of(sp, \"a\\tb\", 2)"), "sp"),
            spanv(2, 1, 3)
        );
        // CRLF: no normalization — the CR is a column byte (no \r escape in
        // the concrete syntax, so the fixture is built Rust-side)
        let crlf = "\r\n";
        assert_eq!(
            bound(&run(&format!("span.of(sp, \"{crlf}\", 1)")), "sp"),
            spanv(1, 1, 2)
        );
        // byte addressing: héllo's é is bytes 1-2, so offset 2 is column 3
        assert_eq!(
            bound(&run("span.of(sp, \"héllo\", 2)"), "sp"),
            spanv(2, 1, 3)
        );
        // the bound-out check unifies or fails
        assert_eq!(run("span.of(span(0, 1, 1), \"ab\", 0)").len(), 1);
        assert!(run("span.of(span(2, 1, 3), \"ab\", 0)").is_empty());
        // beyond the length fails the predicate (zero solutions, never a throw)
        assert!(run("span.of(sp, \"ab\", 3)").is_empty());
        // strict slots: non-string input, non-int offset
        type_error("span.of(sp, 1, 0)", "string", "int");
        type_error("span.of(sp, \"ab\", \"x\")", "number", "string");
    }

    #[test]
    fn parser_literal_matches_byte_exact_prefixes() {
        run("parser.literal(p, \"ab\")");
        let steps = run("parser.literal(p, \"ab\"), parse.run(out, p, \"abc\")");
        assert_eq!(steps.len(), 1, "the parser contract is deterministic");
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(Value::string("ab".into()), Value::string("c".into()))
        );
        // mismatch: the fail value carries the match-start span and the
        // literal itself as the expected description
        let steps = run("parser.literal(p, \"ab\"), parse.run(out, p, \"xb\")");
        assert_eq!(bound(&steps, "out"), fail_parse(spanv(0, 1, 1), "ab"));
        // input shorter than the literal: the same fail-value path
        let steps = run("parser.literal(p, \"abc\"), parse.run(out, p, \"ab\")");
        assert_eq!(bound(&steps, "out"), fail_parse(spanv(0, 1, 1), "abc"));
        // the empty literal matches without consuming — the identity
        let steps = run("parser.literal(p, \"\"), parse.run(out, p, \"hi\")");
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(Value::string("".into()), Value::string("hi".into()))
        );
        // byte-exactness over multibyte UTF-8
        let steps = run("parser.literal(p, \"héllo\"), parse.run(out, p, \"héllo!\")");
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(Value::string("héllo".into()), Value::string("!".into()))
        );
        // strict string slot
        type_error("parser.literal(p, 1)", "string", "int");
    }

    #[test]
    fn parser_succeed_and_fail_contracts() {
        let steps = run("parser.succeed(p, 42), parse.run(out, p, \"hi\")");
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(Value::int(42), Value::string("hi".into()))
        );
        // succeed on the empty input: consumes nothing, rest = ""
        let steps = run("parser.succeed(p, \"x\"), parse.run(out, p, \"\")");
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(Value::string("x".into()), Value::string("".into()))
        );
        // fail at the current offset — including the EOF position on ""
        let steps = run("parser.fail(p, \"digit\"), parse.run(out, p, \"a\")");
        assert_eq!(bound(&steps, "out"), fail_parse(spanv(0, 1, 1), "digit"));
        let steps = run("parser.fail(p, \"digit\"), parse.run(out, p, \"\")");
        assert_eq!(bound(&steps, "out"), fail_parse(spanv(0, 1, 1), "digit"));
        // strict string expected
        type_error("parser.fail(p, 1)", "string", "int");
    }

    #[test]
    fn parser_seq_pairs_and_reports_the_failing_side() {
        run("parser.literal(pa, \"a\"), parser.literal(pb, \"b\")");
        let steps = run(
            "parser.literal(pa, \"a\"), parser.literal(pb, \"b\"), parser.seq(ps, pa, pb), parse.run(out, ps, \"abc\")",
        );
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(
                listv(vec![Value::string("a".into()), Value::string("b".into())]),
                Value::string("c".into())
            )
        );
        // b fails at offset 1: the error travels with the offset
        let steps = run(
            "parser.literal(pa, \"a\"), parser.literal(pb, \"b\"), parser.seq(ps, pa, pb), parse.run(out, ps, \"ax\")",
        );
        assert_eq!(bound(&steps, "out"), fail_parse(spanv(1, 1, 2), "b"));
        // a fails: a's failure value passes through
        let steps = run(
            "parser.literal(pa, \"a\"), parser.literal(pb, \"b\"), parser.seq(ps, pa, pb), parse.run(out, ps, \"x\")",
        );
        assert_eq!(bound(&steps, "out"), fail_parse(spanv(0, 1, 1), "a"));
    }

    #[test]
    fn parser_alt_tries_b_and_reports_a_on_both_failing() {
        run("parser.literal(pa, \"a\"), parser.literal(pb, \"b\")");
        let cases = [
            (
                "ax",
                ok_pair(Value::string("a".into()), Value::string("x".into())),
            ),
            (
                "bx",
                ok_pair(Value::string("b".into()), Value::string("x".into())),
            ),
        ];
        for (input, expected) in cases {
            let steps = run(&format!(
                "parser.literal(pa, \"a\"), parser.literal(pb, \"b\"), parser.alt(alt, pa, pb), parse.run(out, alt, \"{input}\")"
            ));
            assert_eq!(bound(&steps, "out"), expected, "{input}");
        }
        // both fail: A's error, not b's
        let steps = run(
            "parser.literal(pa, \"a\"), parser.literal(pb, \"b\"), parser.alt(alt, pa, pb), parse.run(out, alt, \"x\")",
        );
        assert_eq!(bound(&steps, "out"), fail_parse(spanv(0, 1, 1), "a"));
    }

    #[test]
    fn parser_map_transforms_via_the_clause() {
        // inline clause literal, the [out2, value]:: function shape
        let steps = run(
            "parser.literal(pm, \"a\"), parser.map(mp, pm, [out2, x]:: string.concat(out2, x, \"!\") end), parse.run(out, mp, \"ab\")",
        );
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(Value::string("a!".into()), Value::string("b".into()))
        );
        // p's failure passes through; f never runs
        let steps = run(
            "parser.literal(pm, \"a\"), parser.map(mp, pm, [out2, x]:: string.concat(out2, x, \"!\") end), parse.run(out, mp, \"b\")",
        );
        assert_eq!(bound(&steps, "out"), fail_parse(spanv(0, 1, 1), "a"));
        // an f with the wrong parameter count fails the predicate (zero solutions)
        assert!(run(
            "parser.literal(pm, \"a\"), parser.map(mp, pm, [o]:: =(o, 1) end), parse.run(out, mp, \"ab\")"
        )
        .is_empty());
        // a non-clause f throws the collect-clause type_mismatch
        type_error(
            "parser.literal(pm, \"a\"), parser.map(mp, pm, 5)",
            "predicate",
            "int",
        );
    }

    #[test]
    fn parser_many_stops_at_failure_and_guards_progress() {
        let steps =
            run("parser.literal(pm, \"a\"), parser.many(mm, pm), parse.run(out, mm, \"aab\")");
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(
                listv(vec![Value::string("a".into()), Value::string("a".into())]),
                Value::string("b".into())
            )
        );
        // zero matches: ok([[], rest])
        let steps =
            run("parser.literal(pm, \"a\"), parser.many(mm, pm), parse.run(out, mm, \"b\")");
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(listv(vec![]), Value::string("b".into()))
        );
        // the progress guard: an empty literal succeeds without consuming —
        // many binds the no-progress fail value at the stuck offset
        let steps = run("parser.literal(em, \"\"), parser.many(mm, em), parse.run(out, mm, \"x\")");
        assert_eq!(
            bound(&steps, "out"),
            fail_parse(spanv(0, 1, 1), "parser.many: no progress")
        );
        // composed: many over seq+alt (the hoisted style — nested parser.*
        // calls in argument slots are call-box data, not parsers)
        let steps = run(
            "parser.literal(la, \"a\"), parser.literal(lb, \"b\"), parser.literal(lc, \"c\"), parser.alt(al, lb, lc), parser.seq(sq, la, al), parser.many(mpairs, sq), parse.run(pairs, mpairs, \"abac!\")",
        );
        assert_eq!(
            bound(&steps, "pairs"),
            ok_pair(
                listv(vec![
                    listv(vec![Value::string("a".into()), Value::string("b".into())]),
                    listv(vec![Value::string("a".into()), Value::string("c".into())]),
                ]),
                Value::string("!".into())
            )
        );
        // strict parser slot
        type_error("parser.many(mm, 5)", "parser", "int");
    }

    #[test]
    fn parse_run_strict_slots_and_written_parsers() {
        run("parser.literal(p, \"a\")");
        // strict input slot
        type_error(
            "parser.literal(p, \"a\"), parse.run(out, p, 1)",
            "string",
            "int",
        );
        // strict parser slot: non-box, non-parser box, 1-item list, wrong-arity clause
        type_error("parse.run(out, 5, \"a\")", "parser", "int");
        type_error("parse.run(out, ok(1), \"a\")", "parser", "box");
        type_error("parse.run(out, [1], \"a\")", "parser", "box");
        type_error(
            "parse.run(out, parser(x):: ok(1) end, \"a\")",
            "parser",
            "box",
        );
        // a WRITTEN parser value — the parser-headed box wrapping an
        // anonymous clause literal with the [rest, out] contract — runs
        // exactly as a constructed one (a bare clause value is a 2-item
        // box: not a parser, rejected)
        let steps =
            run("parse.run(out, parser([rest, res]:: res = ok([\"u\", rest]) end), \"in\")");
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(Value::string("u".into()), Value::string("in".into()))
        );
        // a bare clause value is a 2-item box — not a parser — rejected
        type_error(
            "parse.run(out, [rest, res]:: res = ok([\"u\", rest]) end, \"in\")",
            "parser",
            "box",
        );
    }

    #[test]
    fn parser_values_compose_via_the_splat() {
        // @g(args) hoists g(t, args) — the splat SUPPLIES the out slot
        // (ADR-0013, out-first ADR-0006) — so the leaf constructors compose
        // inline. The combinator call itself must be a predicate: nested in an
        // argument slot it is its call box — data, not a parser.
        let steps = run(
            "parser.seq(ps, @parser.literal(\"a\"), @parser.literal(\"b\")), parse.run(out, ps, \"abc\")",
        );
        assert_eq!(
            bound(&steps, "out"),
            ok_pair(
                listv(vec![Value::string("a".into()), Value::string("b".into())]),
                Value::string("c".into())
            )
        );
        // the nested call-box form rejects as the parser slot's mismatch
        type_error(
            "parse.run(out, parser.seq(ps, @parser.literal(\"a\"), @parser.literal(\"b\")), \"abc\")",
            "parser",
            "box",
        );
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
}
