//! Value rendering back to concrete syntax, plus the session ident table
//! (ADR-0022(f): the printer must round-trip the parser — a standing test
//! target; ADR-0023: the table is bidirectional and drives resolution).
//!
//! Two renderers, distinguished exactly where the phase-1 acceptance
//! transcript requires it:
//!
//! - [`render`] is the round-trip (writeq-style) renderer: strings are
//!   quoted with exactly the lexer's four escapes, so `parse_top(render(v))`
//!   re-lowers to the same structure for any ground value whose form has
//!   syntax. Solution bindings print with this one.
//! - [`render_display`] is the write-style renderer: identical except that a
//!   *top-level* string prints raw. `log/1` output and the REPL `Error:` line
//!   use it — the transcript pins `log("Hello, world!")` to print bare
//!   `Hello, world!` and a dispatch miss to print `Error: oops/1 does not
//!   exist` (the thrown value is a plain string). Nested strings still quote,
//!   keeping error boxes readable and re-parseable.

use crate::idents as core_idents;
use crate::interp::builtins;
use crate::value::{Value, ValueData};
use std::collections::HashMap;

/// Session ident table (ADR-0023): the bidirectional projection of the
/// session database's committed `db.ident` datoms. Two maps:
///
/// - `ids` (name → id) drives **resolution** — which entity a written name
///   denotes (ADR-0023(b): forward hit, else the UUIDv5 derivation as
///   fallback). Maintained only through the sync points (machine boot,
///   `Machine::transact`, REPL `:load`) — never populated independently.
/// - `names` (id → name) drives **rendering** (ADR-0022(f)); unknown uuids
///   render as `<box:id>` — a placeholder that should not occur, since every
///   minted id goes through [`Idents::register`] or the sync.
///
/// Lowering registers every head name it resolves; builtins register theirs
/// at machine startup. The reserved vocabulary (core idents ∪ builtin heads,
/// ADR-0023(c)) always resolves to its UUIDv5 derivation: a `db.ident`
/// record claiming a reserved name renders but never drives resolution.
#[derive(Debug, Default)]
pub struct Idents {
    ids: HashMap<String, uuid::Uuid>,
    names: HashMap<uuid::Uuid, String>,
}

/// The reserved vocabulary of ADR-0023(c): the core idents (`idents::ALL`)
/// plus the builtin heads (`HEAD_NAMES`, `VALUE_HEAD_NAMES`). Reserved names
/// are pinned to the UUIDv5 derivation — the machinery compares those v5
/// constants, and a shadow `db.ident` record must not hijack them. The
/// canonical predicate lives with the lists it names (builtins::is_reserved);
/// the glossary loader consults it too.
fn is_reserved(name: &str) -> bool {
    builtins::is_reserved(name)
}

impl Idents {
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolve `name` to its database id — the resolution rule of ADR-0023(b):
    /// the forward map's id wins (the database's `db.ident` record, or a
    /// prior derivation); an unrecorded name falls back to its UUIDv5
    /// derivation (deterministic, cross-session stable — the phase-② stance,
    /// demoted to fallback). Deriving inserts both maps; a later `db.ident`
    /// record for the same name re-points resolution at the next sync.
    ///
    /// Reserved names (ADR-0023(c)) are seeded with their derivation at boot
    /// and guarded by [`is_reserved`] in [`Idents::register_entity`], so the
    /// forward hit for one is always its own derivation.
    pub fn register(&mut self, name: &str) -> uuid::Uuid {
        if let Some(&id) = self.ids.get(name) {
            // Forward-known (a db.ident record re-pointed the name, or a
            // prior derivation): still seed the derivation's REVERSE entry —
            // predicate_value bakes derivation ids into machine-materialized
            // clause data regardless of forward resolution, and those boxes
            // render/reconstruct by name. Without this, a loaded name's
            // derivation-baked boxes resolve to nothing (the ADR-0025
            // Tier-M migration hit this for the migrated test.* names, but
            // any :load'ed name materialized into clause data had it).
            self.names
                .entry(core_idents::id(name))
                .or_insert_with(|| name.to_string());
            return id;
        }
        let id = core_idents::id(name);
        self.ids.insert(name.to_string(), id);
        self.names.entry(id).or_insert_with(|| name.to_string());
        id
    }

    /// Record an already-minted entity id under `name` — the sync points'
    /// write (phases ⑤/⑥: committed `db.ident` datoms drive both maps).
    /// Both directions are database-wins (ADR-0023(d); renames are metadata
    /// edits — database.md § Ident): the reverse insert overwrites any
    /// literal-derived rendering, and the forward insert re-points the name's
    /// resolution — last-writer-wins per name. Except: a **reserved** name
    /// (ADR-0023(c)) updates rendering only — its resolution stays pinned to
    /// the UUIDv5 derivation, so a shadow record never hijacks builtin
    /// dispatch or the pattern-head check.
    pub fn register_entity(&mut self, id: uuid::Uuid, name: &str) {
        self.names.insert(id, name.to_string());
        if !is_reserved(name) {
            self.ids.insert(name.to_string(), id);
        }
    }

    /// Drop the mapping for a retracted `(e, db.ident, name)` record — the
    /// retract sync's write (ADR-0023(d): the name falls back to its
    /// derivation). Mutual-guard semantics: both maps are dropped only when
    /// they still map to each other (`names[e] == name` **and**
    /// `ids[name] == e`), so a stale retract cannot undo a later re-point,
    /// and a re-pointed-away entity's stale reverse entry does not erase the
    /// new holder's mapping.
    pub fn retract_entity(&mut self, id: uuid::Uuid, name: &str) {
        if self.names.get(&id).map(String::as_str) == Some(name)
            && self.ids.get(name).copied() == Some(id)
        {
            self.names.remove(&id);
            self.ids.remove(name);
        }
    }

    pub fn name(&self, id: &uuid::Uuid) -> Option<&str> {
        self.names.get(id).map(|s| s.as_str())
    }

    /// Read-only forward lookup: the recorded id for `name`, or `None` if
    /// the name is unknown to the session table. Unlike [`Idents::register`]
    /// this never derives — DB-resident dispatch (ADR-0025) resolves call
    /// heads through it, and a miss means no entity (hence no stored
    /// clauses) exists; deriving would mint a phantom id and pollute the
    /// reverse map's rendering.
    pub fn resolve(&self, name: &str) -> Option<uuid::Uuid> {
        self.ids.get(name).copied()
    }
}

/// Round-trip renderer (writeq-style): strings quoted, ready for
/// `parse_top`. Solution bindings render with this.
pub fn render(v: &Value, idents: &Idents) -> String {
    render_value(v, idents, false)
}

/// Display renderer (write-style): a top-level string prints raw; everything
/// else matches [`render`]. `log/1` and the REPL `Error:` line use this.
pub fn render_display(v: &Value, idents: &Idents) -> String {
    render_value(v, idents, true)
}

/// ADR-0026(10): the float literal renderer — shortest-round-trip decimal
/// with a forced decimal point (`1.0`, `-0.0`), `nan`/`inf`/`-inf` for the
/// non-finite literals. The negative-literal fold at parse makes `-inf`
/// and `-0.0` re-parse to the same values.
pub(crate) fn render_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".to_string();
    }
    if f.is_infinite() {
        return if f.is_sign_negative() {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    let s = format!("{f}");
    if s.contains('.') { s } else { format!("{s}.0") }
}

/// ADR-0027: the bytes literal renderer — `$` + lowercase hex, no
/// separators (the canonical form; `_` is source-only), empty bytes as bare
/// `$` (the zero-digit case — round-trip closure). One canonical spelling:
/// parse case-folds, so the rendering always re-parses to the same value.
pub(crate) fn render_bytes(b: &[u8]) -> String {
    let mut s = String::with_capacity(1 + 2 * b.len());
    s.push('$');
    for byte in b {
        s.push_str(&format!("{byte:02x}"));
    }
    s
}

fn render_value(v: &Value, idents: &Idents, display_top: bool) -> String {
    match &*v.0 {
        ValueData::Int(i) => i.to_string(),
        // ADR-0026(10): floats round-trip — Rust's `Display` renders `1.0`
        // as `"1"` (an int-shaped literal), so a decimal point is forced;
        // NaN/±inf render as their reserved literals (ADR-0026(2)).
        // `Display` never uses exponent notation, so the decimal string
        // re-parses to the same value.
        ValueData::Float(f) => render_float(*f),
        ValueData::String(s) => {
            if display_top {
                s.clone()
            } else {
                quote(s)
            }
        }
        // ADR-0027: the bytes literal — canonical lowercase hex, `$`
        // prefix, empty bytes as bare `$`.
        ValueData::Bytes(b) => render_bytes(b),
        ValueData::Box { id, items } if *id == core_idents::LIST => {
            // List sugar renders back as brackets (transcript: log([1, 2, 3])
            // prints `[1, 2, 3]`, not `list(1, 2, 3)`).
            let inner: Vec<String> = items
                .iter()
                .map(|i| render_value(i, idents, false))
                .collect();
            format!("[{}]", inner.join(", "))
        }
        ValueData::Box { id, items } => {
            // ADR-0030(7): known names render in canonical source form —
            // stropped when not bare-eligible. A name with no renderable
            // form (contains a backtick or newline) falls back to the
            // `<box:id>` placeholder: never silently unround-trippable.
            let head = idents
                .name(id)
                .and_then(render_ident_name)
                .unwrap_or_else(|| format!("<box:{id}>"));
            let inner: Vec<String> = items
                .iter()
                .map(|i| render_value(i, idents, false))
                .collect();
            format!("{head}({})", inner.join(", "))
        }
        ValueData::Map(m) => {
            // Printed in sorted (OrdMap) order, not source order.
            let inner: Vec<String> = m
                .iter()
                .map(|(k, v)| match v {
                    Some(val) => format!(
                        "{} => {}",
                        render_value(k, idents, false),
                        render_value(val, idents, false)
                    ),
                    None => render_value(k, idents, false),
                })
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
        // Id-carrying variable references (engine-constructed data — `out`'s
        // keys in `db.query`) render by name. Round-trip exemption, same
        // standing as the `<box:id>` placeholder above: a varref cannot be
        // written in source (a source variable re-parses to a fresh id; the
        // notation question #2/#5 owns that), the name is presentation only,
        // and value equality/ordering is by id — so these renderings are
        // display-convenient, not round-trippable. Id-less vars (never-bound
        // slots) keep rendering `_`.
        ValueData::Var { name, id } => {
            if id.is_some() && name != "_" {
                name.clone()
            } else {
                "_".into()
            }
        }
    }
}

/// The human-facing message for a standard error value (ADR-0016: the
/// message is computed, never stored — dispatch on the case entity).
/// `None` for anything whose head is not a known case: non-standard thrown
/// values render as data at the boundary. Prototype note: the per-case
/// `db.error.message` *predicates* run when the database wires in; this table is
/// the native stand-in (the ADR-0022(e) session-store fork — the third
/// native stand-in after the ident table and the clause store).
///
/// Case messages (the phase-④ pinned strings; slots render display-style —
/// bare strings — via [`render_display`] per slot):
///
/// - `type_mismatch(e, r)` → `type mismatch: expected <e>, received <r>`
/// - `does_not_exist(n, a)` → `<n>/<a> does not exist`
/// - `ambiguous_clause(n, a)` → `<n>/<a> is ambiguous: multiple clauses`
///   (ADR-0025, stage 1 — the DB-clause dispatch fallback's no-silent-pick
///   throw; stage 2's clause choicepoints retire the case's only thrower)
/// - `not_found(v)` → `not found: <v>`
/// - `parse(span, expected)` → `parse error: expected <expected>` (the span
///   slot is not rendered — diagnostics ride open question #43)
/// - `wrapped(ctx, err)` → the *inner* error's message (ADR-0016 decision 4
///   — display-level chain walking; recurse into `error_message`), falling
///   back to rendering `err` as data when it is not standard
/// - `unhandled(v)` → `v` standard → its message (the root wrap must not
///   bury the real error); else the payload rendered bare
/// - `constraint(entity, attr, constraint)` → `constraint violation:
///   <constraint> on <attr>` (phase ⑤ — the write stand-ins' constraint
///   throw; both slots render as values, e.g. `constraint violation:
///   db.constraint.unique() on color.background()`)
pub(crate) fn error_message(v: &Value, idents: &Idents) -> Option<String> {
    let (id, items) = v.resolve_box().ok()?;
    let slot = |i: usize| items.get(i);
    let rendered = |i: usize| slot(i).map(|s| render_display(s, idents));
    match id {
        x if x == crate::idents::id("db.error.type_mismatch") && items.len() == 2 => Some(format!(
            "type mismatch: expected {}, received {}",
            rendered(0)?,
            rendered(1)?
        )),
        x if x == crate::idents::id("db.error.does_not_exist") && items.len() == 2 => {
            let arity = match &*slot(1)?.0 {
                ValueData::Int(a) => a.to_string(),
                _ => render_display(slot(1)?, idents),
            };
            Some(format!("{}/{} does not exist", rendered(0)?, arity))
        }
        x if x == crate::idents::id("db.error.ambiguous_clause") && items.len() == 2 => {
            // Same slots as does_not_exist (ADR-0025, stage 1): name, arity.
            let arity = match &*slot(1)?.0 {
                ValueData::Int(a) => a.to_string(),
                _ => render_display(slot(1)?, idents),
            };
            Some(format!(
                "{}/{} is ambiguous: multiple clauses",
                rendered(0)?,
                arity
            ))
        }
        x if x == crate::idents::id("db.error.not_found") && items.len() == 1 => {
            Some(format!("not found: {}", rendered(0)?))
        }
        x if x == crate::idents::id("db.error.parse") && items.len() == 2 => {
            Some(format!("parse error: expected {}", rendered(1)?))
        }
        x if x == crate::idents::id("db.error.constraint") && items.len() == 3 => {
            // Slots render as values (uuid values render by name when the
            // session table knows them): the constraint first, then the attr.
            Some(format!(
                "constraint violation: {} on {}",
                rendered(2)?,
                rendered(1)?
            ))
        }
        x if x == crate::idents::id("db.error.wrapped") && items.len() == 2 => {
            // The inner error's message; a non-standard inner renders as
            // data (ADR-0016 decision 4 — no walk-the-chain API).
            let inner = slot(1)?;
            Some(error_message(inner, idents).unwrap_or_else(|| render_display(inner, idents)))
        }
        x if x == crate::idents::id("db.error.unhandled") && items.len() == 1 => {
            // The payload's message if standard; else the payload bare (so
            // a plain-string throw keeps its text — the overflow case).
            let payload = slot(0)?;
            Some(error_message(payload, idents).unwrap_or_else(|| render_display(payload, idents)))
        }
        _ => None,
    }
}

/// Quote a string with the lexer's closed escape set (ADR-0030(1)/(2)):
/// the four mnemonic escapes `\"`, `\\`, `\n`, `\t` (the same set
/// `parser::decode_escapes` accepts mnemonically), and `\u{...}` for the
/// remaining control characters — C0 (0x00–0x1F, minus the mnemonic LF and
/// TAB) plus DEL (0x7F), lowercase unpadded hex. Everything else prints as
/// raw UTF-8: reading is byte-exact, so the printed form re-parses to the
/// identical string.
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// ADR-0030(7): the canonical source form of a name — bare when
/// bare-eligible (ident charset, not a hard keyword, not a reserved
/// numeric literal), backtick-stropped otherwise. Names containing a
/// backtick or newline have no round-trippable rendering: they return
/// `None` and callers fall back to the placeholder family (the
/// `<box:id>` standing).
pub fn render_ident_name(name: &str) -> Option<String> {
    if name.contains('`') || name.contains('\n') {
        return None;
    }
    if crate::lexer::bare_ident_eligible(name) {
        Some(name.to_string())
    } else {
        Some(format!("`{name}`"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::lower::lower_term;
    use crate::parser::parse_top;
    use crate::value::Value;

    /// Round-trip one ground value. `idents` must have registered every box
    /// head name the value uses (in the REPL this is the session table,
    /// seeded by machine startup + lowering).
    fn roundtrip(v: Value, idents: &mut Idents) {
        let printed = render(&v, idents);
        // parse_top must accept the rendering...
        let items = parse_top(&printed)
            .unwrap_or_else(|e| panic!("rendering {printed:?} of {v:?} did not parse: {e:?}"));
        // ...and re-lower to the same structure (ground → no vars to bind)
        let t = lower_term(&items[0], idents)
            .unwrap_or_else(|e| panic!("rendering {printed:?} did not lower: {e:?}"));
        let subst = crate::interp::unify::Subst::default();
        let rematerialized = crate::interp::unify::materialize(&subst, &t)
            .unwrap_or_else(|| panic!("re-materialization failed for {printed:?}"));
        assert_eq!(rematerialized, v, "round-trip drifted for {printed:?}");
    }

    fn idents_with(names: &[&str]) -> Idents {
        let mut idents = Idents::new();
        for n in names {
            idents.register(n);
        }
        idents
    }

    #[test]
    fn round_trips_ints() {
        let mut idents = Idents::new();
        roundtrip(Value::int(0), &mut idents);
        roundtrip(Value::int(42), &mut idents);
        roundtrip(Value::int(-7), &mut idents); // unary minus folds back
        roundtrip(Value::int(i64::MAX), &mut idents);
        // i64::MIN is excluded: the front end folds unary minus *after*
        // parsing the positive literal, so 9223372036854775808 overflows —
        // a front-end limitation, not a printer one.
    }

    #[test]
    fn round_trips_floats() {
        // ADR-0026(10): the forced decimal point, the reserved non-finite
        // literals, and the negative fold all make every float value print
        // back to the same value
        let mut idents = Idents::new();
        roundtrip(Value::float(0.0), &mut idents);
        roundtrip(Value::float(-0.0), &mut idents);
        roundtrip(Value::float(1.5), &mut idents);
        roundtrip(Value::float(-1.5), &mut idents);
        roundtrip(Value::float(1.0), &mut idents); // whole floats keep `.0`
        roundtrip(Value::float(f64::NAN), &mut idents); // `nan`
        roundtrip(Value::float(f64::INFINITY), &mut idents); // `inf`
        roundtrip(Value::float(f64::NEG_INFINITY), &mut idents); // `-inf`
        // magnitude extremes: `Display` prints plain decimals (no
        // exponent notation), which the digits.digits lexer accepts
        roundtrip(Value::float(1e300), &mut idents);
        roundtrip(Value::float(5e-324), &mut idents); // smallest subnormal
        // the shortest-round-trip property itself: 0.1 + 0.2 prints its
        // exact value and parses back to it
        roundtrip(Value::float(0.1 + 0.2), &mut idents);
    }

    #[test]
    fn float_rendering_carries_the_decimal_point() {
        // the int-drift guard: Rust's Display would print these without a
        // fractional part, which would re-parse as ints (ADR-0026(10))
        let mut idents = Idents::new();
        assert_eq!(render(&Value::float(1.0), &idents), "1.0");
        assert_eq!(render(&Value::float(-0.0), &idents), "-0.0");
        assert_eq!(render(&Value::float(2.5), &idents), "2.5");
        assert_eq!(render(&Value::float(f64::NAN), &idents), "nan");
        assert_eq!(render(&Value::float(f64::INFINITY), &idents), "inf");
        assert_eq!(render(&Value::float(f64::NEG_INFINITY), &idents), "-inf");
    }

    #[test]
    fn round_trips_bytes() {
        // ADR-0027: every bytes value prints back — `$` alone for empty
        let mut idents = Idents::new();
        roundtrip(Value::bytes([]), &mut idents);
        roundtrip(Value::bytes([0x00]), &mut idents);
        roundtrip(Value::bytes([0xff]), &mut idents);
        roundtrip(Value::bytes([0xa9, 0xf4, 0xf0, 0x0f]), &mut idents);
        roundtrip(Value::bytes(0u32.to_be_bytes()), &mut idents);
    }

    #[test]
    fn bytes_render_canonical_lowercase_hex() {
        // one canonical spelling: lowercase, no separators — input case
        // and `_` separators are parse-time sugar, not value structure
        let idents = Idents::new();
        assert_eq!(render(&Value::bytes([]), &idents), "$",);
        assert_eq!(render(&Value::bytes([0xa9, 0xf4]), &idents), "$a9f4");
        assert_eq!(render(&Value::bytes([0x00, 0xff]), &idents), "$00ff");
    }

    #[test]
    fn round_trips_strings_with_all_escapes() {
        let mut idents = Idents::new();
        roundtrip(Value::string("plain".into()), &mut idents);
        roundtrip(Value::string("say \"hi\"".into()), &mut idents);
        roundtrip(Value::string("back\\slash".into()), &mut idents);
        roundtrip(Value::string("line\nbreak".into()), &mut idents);
        roundtrip(Value::string("tab\there".into()), &mut idents);
        roundtrip(Value::string("all: \"\\ \n\t done".into()), &mut idents);
        roundtrip(Value::string("".into()), &mut idents);
        // ADR-0030(1)/(2): control characters print as \u{...} and re-parse
        // to the identical string — including raw CR, which is legal content
        // (byte-exact reading) but never printed raw
        roundtrip(Value::string("cr\rcarriage".into()), &mut idents);
        roundtrip(Value::string("nul\0del\u{7f}".into()), &mut idents);
        let printed = render(&Value::string("cr\rcarriage".into()), &mut idents);
        assert_eq!(printed, "\"cr\\u{d}carriage\"");
        // non-control Unicode prints raw (byte-exact, no escaping)
        let printed = render(&Value::string("café".into()), &mut idents);
        assert_eq!(printed, "\"café\"");
    }

    #[test]
    fn round_trips_stropped_head_names() {
        // ADR-0030(7): an ident name the bare charset cannot write renders
        // in its canonical stropped form and re-parses to the same name
        let mut idents = Idents::new();
        let id = idents.register("foo-bar");
        let printed = render(&Value::box_(id, vec![Value::int(1)]), &mut idents);
        assert_eq!(printed, "`foo-bar`(1)");
        roundtrip(Value::box_(id, vec![Value::int(1)]), &mut idents);
        // a keyword-named ident stroppifies too
        let id = idents.register("try");
        let printed = render(&Value::box_(id, vec![]), &mut idents);
        assert_eq!(printed, "`try`()");
        roundtrip(Value::box_(id, vec![]), &mut idents);
        // a name with no renderable form falls back to the placeholder
        // family (never silently unround-trippable)
        let id = idents.register("bad`name");
        let printed = render(&Value::box_(id, vec![]), &mut idents);
        assert!(printed.starts_with("<box:"));
    }

    #[test]
    fn round_trips_boxes_including_zero_item_forms() {
        let mut idents = idents_with(&["ok", "fail", "foo.bar", "db.error.type_mismatch"]);
        roundtrip(Value::box_(crate::idents::id("ok"), vec![]), &mut idents);
        roundtrip(Value::box_(crate::idents::id("fail"), vec![]), &mut idents);
        roundtrip(
            Value::box_(
                crate::idents::id("foo.bar"),
                vec![Value::int(123), Value::string("hello".into())],
            ),
            &mut idents,
        );
        roundtrip(
            Value::box_(
                crate::idents::id("db.error.type_mismatch"),
                vec![Value::string("number".into()), Value::string("box".into())],
            ),
            &mut idents,
        );
    }

    #[test]
    fn round_trips_lists() {
        let mut idents = Idents::new();
        roundtrip(Value::list(vec![]), &mut idents);
        roundtrip(
            Value::list(vec![Value::int(1), Value::int(2), Value::int(3)]),
            &mut idents,
        );
        roundtrip(
            Value::list(vec![
                Value::list(vec![Value::int(1)]),
                Value::string("a b".into()),
            ]),
            &mut idents,
        );
    }

    #[test]
    fn round_trips_maps_in_sorted_order() {
        let mut idents = idents_with(&["foo"]);
        // insertion order differs from sorted order; printing is sorted
        let mut m = im::OrdMap::new();
        m.insert(Value::string("zebra".into()), Some(Value::int(1)));
        m.insert(Value::int(2), Some(Value::int(3)));
        m.insert(Value::string("a".into()), None);
        let v = Value::map(m);
        let printed = render(&v, &idents);
        assert_eq!(printed, r#"{2 => 3, "a", "zebra" => 1}"#);
        roundtrip(v, &mut idents);
        // empty map
        roundtrip(Value::map(im::OrdMap::new()), &mut idents);
        // ground box keys compare by identity: identical literals collapse
        let mut m2 = im::OrdMap::new();
        m2.insert(
            Value::box_(crate::idents::id("foo"), vec![Value::int(1)]),
            None,
        );
        roundtrip(Value::map(m2), &mut idents);
    }

    #[test]
    fn display_renderer_bares_top_level_strings_only() {
        let mut idents = Idents::new();
        idents.register("db.error.type_mismatch");
        // top-level string: raw
        assert_eq!(
            render_display(&Value::string("oops/1 does not exist".into()), &idents),
            "oops/1 does not exist"
        );
        // nested strings stay quoted so error boxes stay readable
        let err = Value::box_(
            crate::idents::id("db.error.type_mismatch"),
            vec![Value::string("number".into()), Value::string("box".into())],
        );
        assert_eq!(
            render_display(&err, &idents),
            r#"db.error.type_mismatch("number", "box")"#
        );
        // identical to render() for non-string roots
        assert_eq!(
            render_display(&Value::int(3), &idents),
            render(&Value::int(3), &idents)
        );
    }

    #[test]
    fn unknown_id_renders_placeholder() {
        let id = uuid::Uuid::now_v7();
        let v = Value::box_(id, vec![Value::int(1)]);
        let idents = Idents::new();
        assert_eq!(render(&v, &idents), format!("<box:{id}>(1)"));
    }

    #[test]
    fn round_trips_range_values() {
        // range heads are seeded at machine startup (HEAD_NAMES), so a range
        // carried as a value renders by name (ADR-0017 §3)
        let mut idents = idents_with(&["range.to"]);
        let v = Value::box_(
            crate::idents::id("range.to"),
            vec![Value::int(0), Value::int(10)],
        );
        assert_eq!(render(&v, &idents), "range.to(0, 10)");
        roundtrip(v, &mut idents);
    }

    #[test]
    fn renders_collected_collections_and_round_trips() {
        // the transcript's collected shapes: lists, pair maps, set maps
        let mut idents = Idents::new();
        let l = Value::list(vec![Value::int(1), Value::int(4), Value::int(9)]);
        assert_eq!(render(&l, &idents), "[1, 4, 9]");
        roundtrip(l, &mut idents);
        let mut pair_map = im::OrdMap::new();
        pair_map.insert(Value::int(1), Some(Value::int(1)));
        pair_map.insert(Value::int(2), Some(Value::int(4)));
        let m = Value::map(pair_map);
        assert_eq!(render(&m, &idents), "{1 => 1, 2 => 4}");
        roundtrip(m, &mut idents);
        let mut set = im::OrdMap::new();
        set.insert(Value::int(1), None);
        set.insert(Value::int(2), None);
        set.insert(Value::int(3), None);
        let s = Value::map(set);
        assert_eq!(render(&s, &idents), "{1, 2, 3}");
        roundtrip(s, &mut idents);
    }

    #[test]
    fn varrefs_render_by_name_and_idless_vars_stay_underscore() {
        // Phase ⑤ (ADR-0022(g) as amended): id-carrying variable references
        // render as their name — `out`'s keys in db.query. Round-trip exempt
        // like the `<box:id>` placeholder: a source variable re-parses to a
        // fresh id; name is presentation only, equality/ordering is by id.
        let mut idents = idents_with(&["sky"]);
        let mut m = im::OrdMap::new();
        m.insert(
            Value::var_trail("e".into(), crate::value::VarId::fresh()),
            Some(Value::box_(core_idents::id("sky"), vec![])),
        );
        // the out-map shape: {e => sky()}
        assert_eq!(render(&Value::map(m), &idents), "{e => sky()}");
        // a varref nested in a collected value renders by name too
        let mut m2 = im::OrdMap::new();
        m2.insert(
            Value::int(1),
            Some(Value::var_trail("v".into(), crate::value::VarId::fresh())),
        );
        assert_eq!(render(&Value::map(m2), &idents), "{1 => v}");
        // a materialized placeholder (display name "_") stays `_`
        let mut m3 = im::OrdMap::new();
        m3.insert(
            Value::int(1),
            Some(Value::var_trail("_".into(), crate::value::VarId::fresh())),
        );
        assert_eq!(render(&Value::map(m3), &idents), "{1 => _}");
        // id-less vars (never-bindable, never stored) keep rendering `_`
        let mut m4 = im::OrdMap::new();
        m4.insert(Value::int(1), Some(Value::var("v".into())));
        assert_eq!(render(&Value::map(m4), &idents), "{1 => _}");
    }

    #[test]
    fn register_is_deterministic_and_reversible() {
        let mut idents = Idents::new();
        let a = idents.register("list");
        let b = idents.register("list");
        assert_eq!(a, b);
        assert_eq!(a, core_idents::LIST);
        assert_eq!(idents.name(&a), Some("list"));
    }

    // ---- Phase ④: the native message table + headful clause values ----

    fn err_box(head: &str, items: Vec<Value>) -> Value {
        Value::box_(core_idents::id(head), items)
    }

    #[test]
    fn error_message_covers_every_standard_case() {
        let idents = idents_with(&[
            "db.error.type_mismatch",
            "db.error.does_not_exist",
            "db.error.not_found",
            "db.error.unhandled",
            "db.error.wrapped",
            "db.error.parse",
            "foo",
        ]);
        assert_eq!(
            error_message(
                &err_box(
                    "db.error.type_mismatch",
                    vec![Value::string("int".into()), Value::string("string".into())]
                ),
                &idents
            )
            .unwrap(),
            "type mismatch: expected int, received string"
        );
        assert_eq!(
            error_message(
                &err_box(
                    "db.error.does_not_exist",
                    vec![Value::string("nope".into()), Value::int(1)]
                ),
                &idents
            )
            .unwrap(),
            "nope/1 does not exist"
        );
        // division keeps the doubled slash
        assert_eq!(
            error_message(
                &err_box(
                    "db.error.does_not_exist",
                    vec![Value::string("/".into()), Value::int(3)]
                ),
                &idents
            )
            .unwrap(),
            "//3 does not exist"
        );
        assert_eq!(
            error_message(
                &err_box(
                    "db.error.not_found",
                    vec![Value::box_(core_idents::id("foo"), vec![])]
                ),
                &idents
            )
            .unwrap(),
            "not found: foo()"
        );
        assert_eq!(
            error_message(
                &err_box(
                    "db.error.parse",
                    vec![Value::int(0), Value::string("an expression".into())]
                ),
                &idents
            )
            .unwrap(),
            "parse error: expected an expression",
            "the span slot is not rendered (diagnostics ride #43)"
        );
    }

    #[test]
    fn error_message_walks_wrapped_and_unhandled_chains() {
        let idents = idents_with(&[
            "db.error.type_mismatch",
            "db.error.unhandled",
            "db.error.wrapped",
        ]);
        let inner = err_box(
            "db.error.type_mismatch",
            vec![Value::string("int".into()), Value::string("string".into())],
        );
        // wrapped: the inner error's message (ADR-0016 decision 4 —
        // display-level chain walking, no chain API)
        let wrapped = err_box(
            "db.error.wrapped",
            vec![Value::string("ctx".into()), inner.clone()],
        );
        assert_eq!(
            error_message(&wrapped, &idents).unwrap(),
            "type mismatch: expected int, received string"
        );
        // wrapped over a non-standard inner: the inner renders as data
        let wrapped_odd = err_box(
            "db.error.wrapped",
            vec![Value::string("ctx".into()), Value::int(3)],
        );
        assert_eq!(error_message(&wrapped_odd, &idents).unwrap(), "3");
        // unhandled: standard → its message; non-standard → the payload bare
        let unhandled_std = err_box("db.error.unhandled", vec![inner]);
        assert_eq!(
            error_message(&unhandled_std, &idents).unwrap(),
            "type mismatch: expected int, received string"
        );
        let unhandled_str = err_box(
            "db.error.unhandled",
            vec![Value::string("integer overflow in *".into())],
        );
        assert_eq!(
            error_message(&unhandled_str, &idents).unwrap(),
            "integer overflow in *",
            "the overflow string keeps today's text"
        );
    }

    #[test]
    fn error_message_renders_the_constraint_case() {
        // phase ⑤: the write stand-ins' constraint throw, rendered with the
        // constraint and attr slots as values
        let idents = idents_with(&[
            "db.error.constraint",
            "sea",
            "color.background",
            "db.constraint.unique",
        ]);
        let err = err_box(
            "db.error.constraint",
            vec![
                Value::box_(core_idents::id("sea"), vec![]),
                Value::box_(core_idents::id("color.background"), vec![]),
                Value::box_(core_idents::DB_CONSTRAINT_UNIQUE, vec![]),
            ],
        );
        assert_eq!(
            error_message(&err, &idents).unwrap(),
            "constraint violation: db.constraint.unique() on color.background()"
        );
        // unknown names render as the <box:id> placeholder (same standing as
        // the round-trip exemption — presentation, not notation). The message
        // renders the constraint slot first, then the attr.
        let plain = Idents::new();
        let attr = uuid::Uuid::now_v7();
        let err2 = err_box(
            "db.error.constraint",
            vec![
                Value::box_(uuid::Uuid::now_v7(), vec![]),
                Value::box_(attr, vec![]),
                Value::box_(core_idents::DB_CONSTRAINT_ONE, vec![]),
            ],
        );
        assert_eq!(
            error_message(&err2, &plain).unwrap(),
            format!(
                "constraint violation: <box:{}>() on <box:{attr}>()",
                core_idents::DB_CONSTRAINT_ONE
            )
        );
    }

    #[test]
    fn error_message_is_none_for_non_standard_values() {
        let idents = Idents::new();
        assert_eq!(error_message(&Value::int(1), &idents), None);
        assert_eq!(error_message(&Value::string("boom".into()), &idents), None);
        assert_eq!(
            error_message(
                &Value::box_(core_idents::id("bar"), vec![Value::int(1)]),
                &idents
            ),
            None
        );
        // a known case head with the wrong arity is not the case
        let mut idents = Idents::new();
        idents.register("db.error.type_mismatch");
        assert_eq!(
            error_message(
                &err_box("db.error.type_mismatch", vec![Value::string("int".into())]),
                &idents
            ),
            None
        );
    }

    #[test]
    fn headful_clause_values_render_and_round_trip() {
        // the phase-④ documented shape: bar(m):: ok() end as data is
        // clause(bar(m), [ok()]) — renders by name and round-trips
        let mut idents = idents_with(&["clause", "bar", "ok"]);
        let v = Value::box_(
            core_idents::CLAUSE,
            vec![
                Value::box_(core_idents::id("bar"), vec![Value::string("error".into())]),
                Value::list(vec![Value::box_(core_idents::id("ok"), vec![])]),
            ],
        );
        assert_eq!(render(&v, &idents), "clause(bar(\"error\"), [ok()])");
        roundtrip(v, &mut idents);
        // the anonymous shape is unchanged: clause([params], [predicates])
        let anon = Value::box_(
            core_idents::CLAUSE,
            vec![
                Value::list(vec![Value::var("x".into())]),
                Value::list(vec![]),
            ],
        );
        assert_eq!(render(&anon, &idents), "clause([_], [])");
    }
}
