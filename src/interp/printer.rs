//! Value rendering back to concrete syntax, plus the session reverse-ident
//! table (ADR-0022(f): the printer must round-trip the parser — a standing
//! test target).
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
use crate::value::{Value, ValueData};
use std::collections::HashMap;

/// Session reverse-ident table: uuid → name. Lowering registers every head
/// name it resolves; builtins register theirs at machine startup. Unknown
/// uuids render as `<box:id>` — a placeholder that should not occur in
/// phase 1, since every minted id goes through [`Idents::register`].
#[derive(Debug, Default)]
pub struct Idents {
    names: HashMap<uuid::Uuid, String>,
}

impl Idents {
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolve `name` to its database id (UUIDv5, deterministic — this
    /// refines ADR-0022(e)'s "mint UUIDv7" wording to match `idents.rs`'s
    /// precedent: stable-across-sessions ids are exactly what the
    /// `db.ident` seeding comment wants) and record the reverse mapping.
    pub fn register(&mut self, name: &str) -> uuid::Uuid {
        let id = core_idents::id(name);
        self.names.entry(id).or_insert_with(|| name.to_string());
        id
    }

    pub fn name(&self, id: &uuid::Uuid) -> Option<&str> {
        self.names.get(id).map(|s| s.as_str())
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

fn render_value(v: &Value, idents: &Idents, display_top: bool) -> String {
    match &*v.0 {
        ValueData::Int(i) => i.to_string(),
        // Unreachable in phase 1 (floats deferred, ADR-0022(c) amendment);
        // kept honest rather than panicking if a future builtin makes one.
        ValueData::Float(f) => f.to_string(),
        ValueData::String(s) => {
            if display_top {
                s.clone()
            } else {
                quote(s)
            }
        }
        // Unreachable in phase 1: no literal syntax (open question #29).
        ValueData::Bytes(_) => "<bytes>".into(),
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
            let head = idents
                .name(id)
                .map(|s| s.to_string())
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
        // Unbound vars render `_`. Id-carrying var references (unresolved
        // materializations) render the same: phase 1 has no syntax that
        // denotes a specific variable slot, and only ground values owe a
        // round-trip.
        ValueData::Var { .. } => "_".into(),
    }
}

/// Quote a string with exactly the lexer's four escapes: `\"`, `\\`, `\n`,
/// `\t` (the same set `parser::decode_escapes` accepts).
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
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
    fn round_trips_strings_with_all_four_escapes() {
        let mut idents = Idents::new();
        roundtrip(Value::string("plain".into()), &mut idents);
        roundtrip(Value::string("say \"hi\"".into()), &mut idents);
        roundtrip(Value::string("back\\slash".into()), &mut idents);
        roundtrip(Value::string("line\nbreak".into()), &mut idents);
        roundtrip(Value::string("tab\there".into()), &mut idents);
        roundtrip(Value::string("all: \"\\ \n\t done".into()), &mut idents);
        roundtrip(Value::string("".into()), &mut idents);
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
    fn var_trail_map_value_renders_underscore() {
        // glossary `map`: values may contain variables — an unbound leaf
        // renders `_` (a collected value may carry var trails)
        let idents = Idents::new();
        let mut m = im::OrdMap::new();
        m.insert(
            Value::int(1),
            Some(Value::var_trail("v".into(), crate::value::VarId::fresh())),
        );
        assert_eq!(render(&Value::map(m), &idents), "{1 => _}");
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
}
