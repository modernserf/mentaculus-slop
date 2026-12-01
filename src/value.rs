use std::cmp::Ordering;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

#[derive(Debug)]
pub enum RuntimeError {
    #[cfg_attr(not(test), allow(dead_code))] // fields surface only in tests for now
    ExpectedType {
        expected: &'static str,
        received: &'static str,
    },
}

impl RuntimeError {
    pub fn expected_type(expected: &'static str, received: &'static str) -> Self {
        Self::ExpectedType { expected, received }
    }
}

pub type RunRes<T> = Result<T, RuntimeError>;

/// Identity of a variable reference stored as data. A process-global counter
/// is enough for the prototype: uniqueness within the process suffices, and
/// the unification/trail work this precedes decides the final shape
/// (counter vs uuid).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VarId(u64);

impl VarId {
    /// Allocate a fresh, process-unique id.
    pub fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, AtomicOrdering::Relaxed))
    }

    /// Reconstruct an id from an explicit scope-local counter — the glossary
    /// loader's per-clause-compile numbering (ADR-0025): identical clause
    /// text compiles to identical stored values across loads, which the
    /// loader's idempotence filter (skip-if-present) relies on. Scope-local
    /// ids are safe to store: every consumer of a stored clause alpha-renames
    /// it before unification (`call_clause`), so stored ids never touch
    /// caller state.
    ///
    /// The stored space is disjoint from the live one (the high bit set):
    /// data-side unification touches stored varrefs WITHOUT alpha-renaming
    /// — `db.datom` unifies row values against query variables, `=` compares
    /// them, occurs-check walks them — and a stored `scoped(n)` colliding
    /// with a live `fresh(n)` would alias (equal ids are the same logical
    /// variable) or false-positive the occurs check. `fresh()` counts from
    /// zero and never reaches the stored space; `scoped` is idempotent so
    /// the value encoding's decode (`decode_value` reconstructs varrefs
    /// through this constructor) round-trips the stored id exactly.
    pub fn scoped(n: u64) -> Self {
        Self(n | 0x8000_0000_0000_0000)
    }

    #[cfg_attr(not(test), allow(dead_code))] // consumed by tests for now
    pub fn as_u64(&self) -> u64 {
        self.0
    }
}

/// A first-class value, per `docs/language.md` (taxonomy: primitives, box,
/// map) plus the execution-layer `var`. Lists are boxes: `[a, b, c]` ≡
/// `list(a, b, c)` — a box whose head ident is `list` (see
/// `Value::list`). See `docs/database.md` § Values and groundness for the
/// total-ordering invariant these impls satisfy.
#[derive(Debug, Clone)]
pub enum ValueData {
    Int(i64),
    /// A double-precision float (ADR-0026). Constructed only through
    /// [`Value::float`], which canonicalizes NaN to one payload — so every
    /// total_cmp-based relation below is payload-blind (ADR-0026(5): IEEE
    /// arithmetic's hardware NaNs never enter the value space as distinct
    /// values).
    Float(f64),
    String(String),
    Bytes(Vec<u8>),
    Box {
        id: uuid::Uuid,
        items: im::Vector<Value>,
    },
    /// Map representation per `docs/language.md` § List & Map (sorted,
    /// key + optional value). The doc says `BTreeMap<Value, Option<Value>>`;
    /// `im::OrdMap` is the persistent B-tree equivalent with identical
    /// ordering semantics.
    Map(im::OrdMap<Value, Option<Value>>),
    Var {
        name: String,
        /// `None`: a bindable runtime var (never storable). `Some(id)`:
        /// a variable reference as data — a concrete, ground datum naming a
        /// variable slot; equal ids are the same logical variable and
        /// `name` is presentation only.
        id: Option<VarId>,
    },
}

impl ValueData {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::String(_) => "string",
            Self::Bytes(_) => "bytes",
            Self::Box { .. } => "box",
            Self::Map(_) => "map",
            Self::Var { .. } => "var",
        }
    }
}

// Total equality/ordering per `docs/database.md` § Values and groundness:
// explicitly implemented (never derived — a derived impl on a
// float-carrying enum would be partial/inconsistent for NaN). Type tag
// first (declaration order above), then payload; float payloads order by
// `f64::total_cmp` (IEEE 754 totalOrder) and compare equal exactly when
// `total_cmp` says Equal — so NaN == NaN, `Eq` is reflexive, and `Value`
// `Value` is sound as an `im::OrdMap` key; `0.0` and `-0.0` are distinct
// under both the ordering and the equality (`total_cmp` distinguishes
// them, as IEEE totalOrder does). NaN payloads cannot break this: NaN is
// canonical at construction (ADR-0026(5)), so `total_cmp`'s payload
// sensitivity is unobservable — all NaNs are the one canonical value.
// Vars with ids compare by id only (`name` is
// presentation); id-less vars compare by name (they are never stored).
impl PartialEq for ValueData {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for ValueData {}

impl PartialOrd for ValueData {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ValueData {
    fn cmp(&self, other: &Self) -> Ordering {
        fn tag(v: &ValueData) -> u8 {
            match v {
                ValueData::Int(_) => 0,
                ValueData::Float(_) => 1,
                ValueData::String(_) => 2,
                ValueData::Bytes(_) => 3,
                ValueData::Box { .. } => 4,
                ValueData::Map(_) => 5,
                ValueData::Var { .. } => 6,
            }
        }
        match tag(self).cmp(&tag(other)) {
            Ordering::Equal => {}
            ord => return ord,
        }
        match (self, other) {
            (ValueData::Int(a), ValueData::Int(b)) => a.cmp(b),
            (ValueData::Float(a), ValueData::Float(b)) => a.total_cmp(b),
            (ValueData::String(a), ValueData::String(b)) => a.cmp(b),
            (ValueData::Bytes(a), ValueData::Bytes(b)) => a.cmp(b),
            (ValueData::Box { id: ia, items: sa }, ValueData::Box { id: ib, items: sb }) => {
                ia.cmp(ib).then_with(|| cmp_values(sa, sb))
            }
            (ValueData::Map(a), ValueData::Map(b)) => cmp_maps(a, b),
            (ValueData::Var { name: na, id: ia }, ValueData::Var { name: nb, id: ib }) => {
                match (ia, ib) {
                    (Some(a), Some(b)) => a.cmp(b),
                    (None, None) => na.cmp(nb),
                    // id-carrying (ground) vars sort before id-less ones
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                }
            }
            _ => unreachable!("tags equal but variants differ"),
        }
    }
}

fn cmp_values(a: &im::Vector<Value>, b: &im::Vector<Value>) -> Ordering {
    let (mut ai, mut bi) = (a.iter(), b.iter());
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ord = x.cmp(y);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

fn cmp_maps(
    a: &im::OrdMap<Value, Option<Value>>,
    b: &im::OrdMap<Value, Option<Value>>,
) -> Ordering {
    let (mut ai, mut bi) = (a.iter(), b.iter());
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some((ka, va)), Some((kb, vb))) => {
                let ord = ka.cmp(kb).then_with(|| va.cmp(vb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Value(pub Arc<ValueData>);

impl Value {
    // construct
    pub fn int(int: i64) -> Self {
        Self(Arc::new(ValueData::Int(int)))
    }
    /// Construct a float value (ADR-0026). NaN canonicalizes to the one
    /// canonical payload (`f64::NAN`): hardware NaNs from IEEE arithmetic
    /// (platform-dependent payload and sign) never enter the value space as
    /// distinct values, so `=` (total_cmp equality), map keys, and index
    /// lookups are payload-blind — `x = nan` is the NaN test (ADR-0026(6)),
    /// `-nan` folds to `nan`, and `{nan => a}` holds one key.
    pub fn float(float: f64) -> Self {
        let f = if float.is_nan() { f64::NAN } else { float };
        Self(Arc::new(ValueData::Float(f)))
    }
    pub fn string(str: String) -> Self {
        Self(Arc::new(ValueData::String(str)))
    }
    pub fn bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self(Arc::new(ValueData::Bytes(bytes.into())))
    }
    pub fn box_(id: uuid::Uuid, items: impl Into<im::Vector<Value>>) -> Self {
        Self(Arc::new(ValueData::Box {
            id,
            items: items.into(),
        }))
    }
    /// Build a list value: `[a, b, c]` ≡ `list(a, b, c)` — a box whose head
    /// ident is the shared `list` ident (`crate::idents::LIST`). All list
    /// boxes share the id, so they compare structurally (box ordering is
    /// id-first). Lists report type name `"box"`.
    pub fn list(items: impl Into<im::Vector<Value>>) -> Self {
        Self::box_(crate::idents::LIST, items)
    }
    pub fn map(xs: impl Into<im::OrdMap<Value, Option<Value>>>) -> Self {
        Self(Arc::new(ValueData::Map(xs.into())))
    }
    pub fn var(name: String) -> Self {
        Self(Arc::new(ValueData::Var { name, id: None }))
    }
    pub fn var_trail(name: String, id: VarId) -> Self {
        Self(Arc::new(ValueData::Var { name, id: Some(id) }))
    }

    // extract — the typed accessors are the value model's public surface;
    // the interpreter currently matches on ValueData directly, and the
    // accessors are exercised by their unit tests until later phases adopt
    // them.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn resolve_int(&self) -> RunRes<i64> {
        match self.0.as_ref() {
            ValueData::Int(x) => Ok(*x),
            _ => Err(RuntimeError::expected_type("int", self.0.type_name())),
        }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn resolve_float(&self) -> RunRes<f64> {
        match self.0.as_ref() {
            ValueData::Float(x) => Ok(*x),
            _ => Err(RuntimeError::expected_type("float", self.0.type_name())),
        }
    }
    pub fn resolve_string(&self) -> RunRes<&str> {
        match self.0.as_ref() {
            ValueData::String(x) => Ok(x),
            _ => Err(RuntimeError::expected_type("string", self.0.type_name())),
        }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn resolve_bytes(&self) -> RunRes<&[u8]> {
        match self.0.as_ref() {
            ValueData::Bytes(x) => Ok(x),
            _ => Err(RuntimeError::expected_type("bytes", self.0.type_name())),
        }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn resolve_box(&self) -> RunRes<(uuid::Uuid, im::Vector<Value>)> {
        match self.0.as_ref() {
            ValueData::Box { id, items } => Ok((*id, items.clone())),
            _ => Err(RuntimeError::expected_type("box", self.0.type_name())),
        }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn resolve_map(&self) -> RunRes<im::OrdMap<Value, Option<Value>>> {
        match self.0.as_ref() {
            ValueData::Map(map) => Ok(map.clone()),
            _ => Err(RuntimeError::expected_type("map", self.0.type_name())),
        }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn resolve_var(&self) -> RunRes<(&str, Option<VarId>)> {
        match self.0.as_ref() {
            ValueData::Var { name, id } => Ok((name, id.clone())),
            _ => Err(RuntimeError::expected_type("var", self.0.type_name())),
        }
    }

    // utils
    pub fn type_name(&self) -> &'static str {
        self.0.type_name()
    }

    /// True when no reachable var lacks an id. Id-carrying var references
    /// are ground, storable values; id-less vars are bindable and never
    /// storable (ground-before-assert, `docs/database.md`).
    pub fn ground(&self) -> bool {
        match self.0.as_ref() {
            ValueData::Int(_)
            | ValueData::Float(_)
            | ValueData::String(_)
            | ValueData::Bytes(_) => true,
            ValueData::Box { items, .. } => items.iter().all(|v| v.ground()),
            ValueData::Map(map) => map
                .iter()
                .all(|(k, v)| k.ground() && v.as_ref().map(|v| v.ground()).unwrap_or(true)),
            ValueData::Var { id, .. } => id.is_some(),
        }
    }

    /// True when the value is a 0-item box. Per ADR-0019 (uuid values) a
    /// uuid value is a 0-item box whose tag is the uuid — shape-ambiguous by
    /// design (an empty `list` box reads as a uuid too). The database adopts
    /// this shape as its ref-value convention: every 0-item box indexes into
    /// VAET (see `docs/database.md`, Index membership policy).
    pub fn is_ref(&self) -> bool {
        matches!(self.0.as_ref(), ValueData::Box { items, .. } if items.is_empty())
    }

    /// The uuid of a ref value: the 0-item box's tag.
    pub fn ref_id(&self) -> Option<uuid::Uuid> {
        match self.0.as_ref() {
            ValueData::Box { id, items } if items.is_empty() => Some(*id),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------
// Value codec (ADR-0050's "value encoding"): the lossless binary form a
// durable frame carries a datom's value in.
//
// Encoding is deterministic — same value, same bytes — which is what makes
// frame checksums reproducible and gives the deferred bytecode cache its
// canonical-serialization key (ADR-0048). Maps encode in key order (the
// OrdMap's own iteration order); id-carrying variable references encode id
// and name (the name is presentation — ADR-0048's alpha-renaming discipline
// makes it semantically inert — but keeping it preserves printability of a
// reloaded clause); id-less vars never reach this layer (ground-before-
// assert, checked at `Db::transact`), and the decoder rejects them rather
// than inventing an identity.

/// A decode failure: the encoded bytes are not a value (or are truncated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// The buffer ended mid-value.
    Truncated,
    /// A tag byte outside the encoding's tag set.
    BadTag(u8),
    /// A length prefix overruns the remaining buffer.
    BadLength(u64),
    /// A string payload was not valid UTF-8.
    BadUtf8,
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => write!(f, "truncated value"),
            Self::BadTag(t) => write!(f, "bad value tag {t}"),
            Self::BadLength(n) => write!(f, "length prefix {n} overruns the buffer"),
            Self::BadUtf8 => write!(f, "invalid utf-8 in encoded string"),
        }
    }
}

/// Append the value's encoding to `out`. Inverse of [`decode_value`] with
/// the canonical-bytes property: `decode(encode(v)) == v`, and equal values
/// encode equally (determinism, not just round-trip).
pub fn encode_value(v: &Value, out: &mut Vec<u8>) {
    match v.0.as_ref() {
        ValueData::Int(i) => {
            out.push(0);
            put_u64(out, (*i as u64) ^ 0x8000_0000_0000_0000); // tag-order map: i64 → u64 monotone
        }
        ValueData::Float(f) => {
            out.push(1);
            out.extend_from_slice(&f.to_bits().to_le_bytes());
        }
        ValueData::String(s) => {
            out.push(2);
            put_u64(out, s.len() as u64);
            out.extend_from_slice(s.as_bytes());
        }
        ValueData::Bytes(b) => {
            out.push(3);
            put_u64(out, b.len() as u64);
            out.extend_from_slice(b);
        }
        ValueData::Box { id, items } => {
            out.push(4);
            out.extend_from_slice(id.as_bytes());
            put_u64(out, items.len() as u64);
            for item in items {
                encode_value(item, out);
            }
        }
        ValueData::Map(map) => {
            out.push(5);
            put_u64(out, map.len() as u64);
            // OrdMap iterates in key order — the deterministic layout
            for (k, mv) in map {
                encode_value(k, out);
                match mv {
                    Some(val) => {
                        out.push(1);
                        encode_value(val, out);
                    }
                    None => out.push(0),
                }
            }
        }
        ValueData::Var { name, id } => {
            let Some(id) = id else {
                panic!("id-less var is not encodable (ground-before-assert)")
            };
            out.push(6);
            put_u64(out, id.as_u64());
            put_u64(out, name.len() as u64);
            out.extend_from_slice(name.as_bytes());
        }
    }
}

/// Decode one value from the front of `buf`, returning it and the number of
/// bytes consumed.
pub fn decode_value(buf: &[u8]) -> Result<(Value, usize), CodecError> {
    let (&tag, rest) = buf.split_first().ok_or(CodecError::Truncated)?;
    match tag {
        0 => {
            let (raw, n) = take_u64(rest)?;
            let i = (raw ^ 0x8000_0000_0000_0000) as i64;
            Ok((Value::int(i), n + 1))
        }
        1 => {
            let bytes: [u8; 8] = *rest.first_chunk::<8>().ok_or(CodecError::Truncated)?;
            Ok((Value::float(f64::from_bits(u64::from_le_bytes(bytes))), 9))
        }
        2 => {
            let (len, n) = take_u64(rest)?;
            let end = n
                .checked_add(len as usize)
                .ok_or(CodecError::BadLength(len))?;
            let bytes = rest.get(n..end).ok_or(CodecError::BadLength(len))?;
            let s = std::str::from_utf8(bytes).map_err(|_| CodecError::BadUtf8)?;
            Ok((Value::string(s.to_string()), end + 1))
        }
        3 => {
            let (len, n) = take_u64(rest)?;
            let end = n
                .checked_add(len as usize)
                .ok_or(CodecError::BadLength(len))?;
            let bytes = rest.get(n..end).ok_or(CodecError::BadLength(len))?;
            Ok((Value::bytes(bytes.to_vec()), end + 1))
        }
        4 => {
            let bytes: [u8; 16] = *rest.first_chunk::<16>().ok_or(CodecError::Truncated)?;
            let id = uuid::Uuid::from_bytes(bytes);
            let (count, n) = take_u64(&rest[16..])?;
            let mut pos = 16 + n;
            let mut items = im::Vector::new();
            for _ in 0..count {
                let (item, used) = decode_value(&rest[pos..])?;
                items.push_back(item);
                pos += used;
            }
            Ok((Value::box_(id, items), pos + 1))
        }
        5 => {
            let (count, n) = take_u64(rest)?;
            let mut pos = n;
            let mut map = im::OrdMap::new();
            for _ in 0..count {
                let (k, used) = decode_value(&rest[pos..])?;
                pos += used;
                let (&present, rest2) = rest[pos..].split_first().ok_or(CodecError::Truncated)?;
                pos += 1;
                let v = if present == 1 {
                    let (val, used) = decode_value(rest2)?;
                    pos += used;
                    Some(val)
                } else {
                    None
                };
                map.insert(k, v);
            }
            Ok((Value::map(map), pos + 1))
        }
        6 => {
            let (id, n) = take_u64(rest)?;
            let (name_len, n2) = take_u64(&rest[n..])?;
            let end = n2
                .checked_add(name_len as usize)
                .ok_or(CodecError::BadLength(name_len))?;
            let bytes = rest[n..]
                .get(n2..end)
                .ok_or(CodecError::BadLength(name_len))?;
            let name = std::str::from_utf8(bytes).map_err(|_| CodecError::BadUtf8)?;
            Ok((
                Value::var_trail(name.to_string(), VarId::scoped(id)),
                n + end + 1,
            ))
        }
        other => Err(CodecError::BadTag(other)),
    }
}

fn put_u64(out: &mut Vec<u8>, x: u64) {
    // LEB128 unsigned: the compact, endianness-free varint
    let mut x = x;
    loop {
        let byte = (x & 0x7f) as u8;
        x >>= 7;
        if x == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn take_u64(buf: &[u8]) -> Result<(u64, usize), CodecError> {
    let mut x = 0u64;
    let mut shift = 0;
    for (i, &b) in buf.iter().enumerate() {
        x |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Ok((x, i + 1));
        }
        shift += 7;
        if shift >= 64 {
            return Err(CodecError::BadLength(u64::MAX));
        }
    }
    Err(CodecError::Truncated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use im::ordmap;

    fn err_type(v: &Value, f: impl FnOnce(&Value) -> Result<(), RuntimeError>) -> &'static str {
        match f(v) {
            Err(RuntimeError::ExpectedType { expected, .. }) => expected,
            Ok(_) => panic!("expected type error"),
        }
    }

    #[test]
    fn codec_roundtrip_and_determinism() {
        let mut nested = im::OrdMap::new();
        nested.insert(Value::string("k".into()), Some(Value::int(-3)));
        nested.insert(Value::int(1), None);
        nested.insert(Value::float(f64::NAN), Some(Value::map(nested.clone())));
        let var_id = VarId::scoped(7);
        let vs = vec![
            Value::int(0),
            Value::int(-1),
            Value::int(i64::MIN),
            Value::int(i64::MAX),
            Value::float(-0.0),
            Value::float(f64::NAN),
            Value::float(1.5e300),
            Value::string("héllo \u{1f409}".into()),
            Value::string(String::new()),
            Value::bytes(vec![0u8, 255, 7]),
            Value::bytes(Vec::new()),
            Value::box_(uuid::Uuid::nil(), vec![]),
            Value::list(vec![Value::int(1), Value::list(vec![Value::int(2)])]),
            Value::map(nested),
            Value::var_trail("out".into(), var_id),
        ];
        for v in &vs {
            let mut bytes = Vec::new();
            encode_value(v, &mut bytes);
            let (back, used) = decode_value(&bytes).unwrap();
            assert_eq!(used, bytes.len(), "full consumption for {v:?}");
            assert_eq!(&back, v, "roundtrip");
            // determinism: the same value encodes to the same bytes
            let mut again = Vec::new();
            encode_value(v, &mut again);
            assert_eq!(bytes, again);
        }
        // nested box shares the parent's item identity through the codec
        let deep = Value::list(vec![
            Value::var_trail("x".into(), VarId::scoped(3)),
            Value::var_trail("x".into(), VarId::scoped(3)),
        ]);
        let mut bytes = Vec::new();
        encode_value(&deep, &mut bytes);
        assert_eq!(decode_value(&bytes).unwrap().0, deep);
    }

    #[test]
    fn codec_rejects_truncation_and_idless_vars() {
        let full = {
            let mut b = Vec::new();
            encode_value(&Value::string("abc".into()), &mut b);
            b
        };
        for n in 0..full.len() {
            // every strict prefix is an incomplete value — truncated mid-tag,
            // mid-length, or with a length prefix overrunning what's left
            assert!(decode_value(&full[..n]).is_err(), "prefix of len {n}");
        }
        // bad tag
        assert_eq!(decode_value(&[9, 1]), Err(CodecError::BadTag(9)));
        // id-less vars have no encoding: the constructor is the only way to
        // make one, and encode panics (ground-before-assert should have
        // stopped it at transact)
        let idless = Value::var("x".into());
        let result = std::panic::catch_unwind(move || {
            let mut b = Vec::new();
            encode_value(&idless, &mut b);
        });
        assert!(result.is_err());
    }

    #[test]
    fn value_roundtrip() {
        assert_eq!(Value::int(7).resolve_int().unwrap(), 7);
        assert_eq!(Value::float(2.5).resolve_float().unwrap(), 2.5);
        assert_eq!(Value::string("hi".into()).resolve_string().unwrap(), "hi");
        assert_eq!(Value::bytes([1u8, 2]).resolve_bytes().unwrap(), &[1u8, 2]);

        let (id, items) = Value::list(vec![Value::int(1), Value::int(2)])
            .resolve_box()
            .unwrap();
        assert_eq!(id, crate::idents::LIST); // pins the internal wiring
        assert_eq!(items.len(), 2);
        // lists report type name "box"
        assert_eq!(Value::list(Vec::<Value>::new()).type_name(), "box");

        let m: im::OrdMap<Value, Option<Value>> = ordmap! {Value::int(1) => Some(Value::int(2))};
        assert_eq!(Value::map(m.clone()).resolve_map().unwrap(), m);

        let v = Value::var("x".into());
        let (name, id) = v.resolve_var().unwrap();
        assert_eq!((name, id.clone()), ("x", None));
        assert_eq!(v.type_name(), "var");

        // error paths carry the right expected/received names
        assert_eq!(
            err_type(&Value::int(1), |v| v.resolve_float().map(drop)),
            "float"
        );
        // resolve_map's error must name "map", not "box" (bug fix)
        assert_eq!(
            err_type(&Value::int(1), |v| v.resolve_map().map(drop)),
            "map"
        );
        assert_eq!(
            err_type(&Value::box_(uuid::Uuid::nil(), vec![]), |v| v
                .resolve_int()
                .map(drop)),
            "int"
        );
        assert_eq!(
            err_type(&Value::string("s".into()), |v| v.resolve_bytes().map(drop)),
            "bytes"
        );
        assert_eq!(
            err_type(&Value::int(1), |v| v.resolve_var().map(drop)),
            "var"
        );
        assert_eq!(
            err_type(&Value::float(1.0), |v| v.resolve_string().map(drop)),
            "string"
        );
    }

    #[test]
    fn value_total_order() {
        // tag-first across types
        let mut vs = vec![
            Value::var("z".into()),
            Value::bytes([9u8]),
            Value::string("a".into()),
            Value::map(ordmap! {}),
            Value::int(-5),
            Value::box_(uuid::Uuid::nil(), vec![]),
            Value::float(0.0),
        ];
        let expected = vec![
            Value::int(-5),
            Value::float(0.0),
            Value::string("a".into()),
            Value::bytes([9u8]),
            Value::box_(uuid::Uuid::nil(), vec![]),
            Value::map(ordmap! {}),
            Value::var("z".into()),
        ];
        vs.sort();
        assert_eq!(vs, expected);

        // IEEE totalOrder placement — tested at the ValueData level (raw
        // payloads), since `Value::float` canonicalizes NaN (ADR-0026(5))
        // and the canonical value space has exactly one NaN: the ordering
        // machinery below the canonicalization is what the claims are about.
        let neg_nan = ValueData::Float(-f64::NAN);
        let neg_zero = ValueData::Float(-0.0);
        let pos_zero = ValueData::Float(0.0);
        let nan = ValueData::Float(f64::NAN);
        assert!(neg_nan < neg_zero);
        assert!(neg_zero < pos_zero);
        assert!(pos_zero < nan);

        // equality via total_cmp: NaN == NaN (Eq reflexive). -0.0 and 0.0
        // are NOT equal: total_cmp (IEEE totalOrder) distinguishes them,
        // which also places -0.0 < 0.0 in the ordering
        assert_eq!(Value::float(f64::NAN), Value::float(f64::NAN));
        assert_ne!(neg_zero, pos_zero);

        // NaN is canonical at construction (ADR-0026(5)): every NaN —
        // hardware payload, negated, arithmetic-born — is the one value, so
        // total_cmp equality/ordering/keys are payload-blind.
        assert_eq!(Value::float(-f64::NAN), Value::float(f64::NAN));
        assert_eq!(Value::float(0.0 / 0.0), Value::float(f64::NAN));
        assert_eq!(
            Value::float(f64::NAN.copysign(-1.0)),
            Value::float(f64::NAN)
        );
        // ...and -0.0 stays itself (canonicalization is NaN-only)
        assert_eq!(Value::float(-0.0), Value::float(-0.0));
        assert_ne!(Value::float(-0.0), Value::float(0.0));

        // id-carrying vars: id is identity, name is not
        let id = VarId::fresh();
        assert_eq!(
            Value::var_trail("a".into(), id.clone()),
            Value::var_trail("b".into(), id.clone())
        );
        // different ids differ regardless of name
        assert_ne!(
            Value::var_trail("x".into(), VarId::fresh()),
            Value::var_trail("x".into(), VarId::fresh())
        );
        // id-carrying sorts before id-less
        assert!(Value::var_trail("x".into(), VarId::fresh()) < Value::var("x".into()));

        // list boxes share one ident id, so they compare by items
        let list = |xs: Vec<Value>| Value::list(xs);
        assert_eq!(
            list(vec![Value::int(1), Value::int(2)]),
            list(vec![Value::int(1), Value::int(2)])
        );
        assert!(list(vec![Value::int(1)]) < list(vec![Value::int(1), Value::int(2)]));
        assert!(
            list(vec![Value::int(1), Value::int(2)]) < list(vec![Value::int(1), Value::int(3)])
        );
    }

    #[test]
    fn map_with_value_keys() {
        let mut m = im::OrdMap::new();
        let nested_key = Value::list(vec![Value::int(1), Value::int(2)]);
        m.insert(nested_key.clone(), Some(Value::string("v".into())));
        assert_eq!(m.get(&nested_key), Some(&Some(Value::string("v".into()))));
        // an independently-built list with equal items is the same key
        assert_eq!(
            m.get(&Value::list(vec![Value::int(1), Value::int(2)])),
            Some(&Some(Value::string("v".into())))
        );
        // NaN key is retrievable (reflexive equality)
        m.insert(Value::float(f64::NAN), None);
        assert_eq!(m.get(&Value::float(f64::NAN)), Some(&None));
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn ground_detection() {
        assert!(Value::int(1).ground());
        assert!(Value::float(1.0).ground());
        assert!(Value::string("s".into()).ground());
        assert!(Value::bytes([0u8]).ground());
        assert!(Value::map(ordmap! {}).ground());
        assert!(Value::var_trail("x".into(), VarId::fresh()).ground());

        assert!(!Value::var("x".into()).ground());
        assert!(!Value::list(vec![Value::int(1), Value::var("x".into())]).ground());
        let m: im::OrdMap<Value, Option<Value>> =
            ordmap! {Value::int(1) => Some(Value::var("x".into()))};
        assert!(!Value::map(m).ground());
    }

    #[test]
    fn ref_values_are_zero_item_boxes() {
        // ADR-0019 convention: a uuid value is a 0-item box whose tag is the
        // uuid; the database treats every 0-item box as a ref value.
        let id = uuid::Uuid::now_v7();
        assert!(Value::box_(id, Vec::<Value>::new()).is_ref());
        assert_eq!(Value::box_(id, Vec::<Value>::new()).ref_id(), Some(id));
        // an empty list is a 0-item box — shape-ambiguous by design
        assert!(Value::list(Vec::<Value>::new()).is_ref());
        assert_eq!(
            Value::list(Vec::<Value>::new()).ref_id(),
            Some(crate::idents::LIST)
        );
        // non-empty boxes, primitives, and maps are not refs
        assert!(!Value::box_(id, vec![Value::int(1)]).is_ref());
        assert_eq!(Value::box_(id, vec![Value::int(1)]).ref_id(), None);
        assert!(!Value::int(1).is_ref());
        assert_eq!(Value::int(1).ref_id(), None);
        assert!(!Value::string("s".into()).is_ref());
        assert!(!Value::map(ordmap! {}).is_ref());
    }
}
