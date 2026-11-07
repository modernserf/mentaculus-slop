//! Load `docs/glossary.mnt` into the in-memory `Db` as datoms.
//!
//! Two passes: pass 1 mints an entity id for every top-level entry head that
//! does not already resolve (pending map → core idents → existing `db.ident`
//! datoms), emitting its `db.ident` datom; pass 2 compiles each entry's
//! attr items into values and collects the data datoms. The whole glossary
//! goes in as one transaction, so the load is atomic.
//!
//! Entity ids minted here are fresh `uuid::Uuid::now_v7()` values — they are
//! NOT recomputable from the name (unlike the core idents' UUIDv5 scheme), so
//! reloading the glossary into a fresh `Db` mints different ids. Resolution
//! therefore always goes through the stored `db.ident` datoms, never through
//! recomputation: the loader itself resolves via `id_existing` below, and the
//! session resolves through the ident table synced from those same datoms
//! (ADR-0023).
//!
//! Validation (schema conformance, lint) is out of scope for this slice; the
//! existing `validator` checks run separately in tests.

use crate::ast::Ast;
use crate::db::{Datom, Db, Op, TxError};
use crate::lexer::Span;
use crate::parser::ParseError;
use crate::value::Value;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub enum LoadError {
    Parse(Vec<ParseError>),
    /// A second-level item is not a one-item box (attr head + single value).
    NotAnAttrBox {
        span: Span,
    },
    /// A name that must already resolve (an attr head, or a box head inside a
    /// value) has no id: it is neither a core ident nor a minted entry.
    UnknownIdent {
        name: String,
        span: Span,
    },
    /// A value expression this loader does not yet compile (bare idents,
    /// clauses, comprehensions, operators).
    UnsupportedExpr {
        span: Span,
    },
    Transact(TxError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadSummary {
    pub entities_minted: usize,
    /// Datoms handed to the transaction (attr datoms + `db.ident` datoms for
    /// minted entities; the per-tx `db.tx.command` datom is added by
    /// `Db::transact` itself).
    pub datoms_inserted: usize,
}

pub fn load_glossary(db: &mut Db, text: &str) -> Result<LoadSummary, LoadError> {
    let mut checkout = db.checkout();
    load_glossary_into(db, &mut checkout, text)
}

/// [`load_glossary`] against a caller-owned checkout — the session path:
/// the REPL's live basis (`machine.checkout`) is the transaction's target,
/// so the loaded datoms are visible to the session's reads without a
/// re-materialization.
pub fn load_glossary_into(
    db: &mut Db,
    checkout: &mut crate::db::Checkout,
    text: &str,
) -> Result<LoadSummary, LoadError> {
    let entries = crate::validator::parse_entries(text).map_err(LoadError::Parse)?;

    let mut pending: HashMap<String, uuid::Uuid> = HashMap::new();
    let mut minted = 0;
    let mut datoms: Vec<Datom> = Vec::new();

    // Pass 1: every top-level head gets an id (existing or freshly minted).
    // Resolved names are hoisted into the pending map so pass 2 can use it
    // as its single name→id table.
    for entry in &entries {
        if let Some(id) = id_existing(db, &pending, &entry.head) {
            pending.insert(entry.head.clone(), id);
        } else {
            mint_new(&mut pending, &mut minted, &mut datoms, &entry.head);
        }
    }

    // Pass 2: compile each attr item into a data datom.
    for entry in &entries {
        let entity = pending
            .get(&entry.head)
            .copied()
            .expect("pass 1 minted every head");
        for item in &entry.items {
            let Ast::Box { head, items } = &item.node else {
                return Err(LoadError::NotAnAttrBox { span: item.span });
            };
            if items.len() != 1 {
                return Err(LoadError::NotAnAttrBox { span: item.span });
            }
            let attribute =
                id_existing(db, &pending, head).ok_or_else(|| LoadError::UnknownIdent {
                    name: head.clone(),
                    span: item.span,
                })?;
            let value = compile_value(db, &pending, &items[0].node, items[0].span)?;
            datoms.push(Datom {
                entity,
                attribute,
                op: Op::Assert,
                value,
                tx: uuid::Uuid::nil(),
            });
        }
    }

    let inserted = datoms.len();
    // one transaction over the caller's checkout: the whole glossary load
    // is atomic (constraint checks included; the loaded idents carry no
    // constraints)
    db.transact(checkout, uuid::Uuid::nil(), datoms)
        .map_err(LoadError::Transact)?;
    Ok(LoadSummary {
        entities_minted: minted,
        datoms_inserted: inserted,
    })
}

/// Mint a fresh v7 id for an unresolved name and record its `db.ident`
/// datom.
fn mint_new(
    pending: &mut HashMap<String, uuid::Uuid>,
    minted: &mut usize,
    datoms: &mut Vec<Datom>,
    name: &str,
) -> uuid::Uuid {
    // Fresh v7: not recomputable from the name (see module docs) — reload
    // into a fresh Db mints different ids; resolution goes through the db.
    let id = uuid::Uuid::now_v7();
    pending.insert(name.to_string(), id);
    *minted += 1;
    datoms.push(Datom {
        entity: id,
        attribute: crate::idents::DB_IDENT,
        op: Op::Assert,
        value: Value::string(name.to_string()),
        tx: uuid::Uuid::nil(),
    });
    id
}

/// Resolve without minting: pending map → core idents → existing `db.ident`
/// datoms. Returns `None` if the name has no entity yet.
fn id_existing(db: &Db, pending: &HashMap<String, uuid::Uuid>, name: &str) -> Option<uuid::Uuid> {
    if let Some(id) = pending.get(name) {
        return Some(*id);
    }
    if let Some((_, id)) = crate::idents::ALL.iter().find(|(n, _)| *n == name) {
        return Some(*id);
    }
    db.entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string()))
        .first()
        .copied()
}

/// Compile a value-position AST node into a `Value`.
fn compile_value(
    db: &Db,
    pending: &HashMap<String, uuid::Uuid>,
    node: &Ast,
    span: Span,
) -> Result<Value, LoadError> {
    match node {
        Ast::Int(i) => Ok(Value::int(*i)),
        Ast::Float(f) => Ok(Value::float(*f)),
        Ast::Str(s) => Ok(Value::string(s.clone())),
        Ast::Box { head, items } => {
            let id = id_existing(db, pending, head).ok_or_else(|| LoadError::UnknownIdent {
                name: head.clone(),
                span,
            })?;
            let mut compiled = im::Vector::new();
            for item in items {
                compiled.push_back(compile_value(db, pending, &item.node, item.span)?);
            }
            Ok(Value::box_(id, compiled))
        }
        Ast::List(items) => {
            let mut compiled = im::Vector::new();
            for item in items {
                compiled.push_back(compile_value(db, pending, &item.node, item.span)?);
            }
            Ok(Value::list(compiled))
        }
        Ast::Map(items) => {
            let mut map = im::OrdMap::new();
            for item in items {
                match &item.node {
                    crate::ast::MapItem::Bare(key) => {
                        map.insert(compile_value(db, pending, &key.node, key.span)?, None);
                    }
                    crate::ast::MapItem::Pair { key, value } => {
                        map.insert(
                            compile_value(db, pending, &key.node, key.span)?,
                            Some(compile_value(db, pending, &value.node, value.span)?),
                        );
                    }
                }
            }
            Ok(Value::map(map))
        }
        // Deferred node types: the current glossary contains none. (The
        // final `@( ... )` entry parses as a plain box with head "@" via the
        // parser's operator-as-box-head lookahead; a future parser change to
        // a PrefixOp node would move it to this error path.)
        _ => Err(LoadError::UnsupportedExpr { span }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(db: &mut Db, text: &str) -> LoadSummary {
        load_glossary(db, text).unwrap_or_else(|e| panic!("load failed: {e:?}"))
    }

    fn id_of(db: &Db, name: &str) -> uuid::Uuid {
        db.entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string()))
            .first()
            .copied()
            .unwrap_or_else(|| panic!("no ident {name}"))
    }

    #[test]
    fn load_real_glossary() {
        let text = std::fs::read_to_string(crate::validator::GLOSSARY_PATH).unwrap();
        let mut db = Db::new();
        let before = db.datoms().count();
        let top_level_items = crate::validator::parse_entries(&text)
            .unwrap()
            .iter()
            .map(|e| e.items.len())
            .sum::<usize>();
        let summary = load(&mut db, &text);
        let delta = db.datoms().count() - before;
        // one attr datom per top-level item + one db.ident per minted entity
        // + one db.tx.command datom (identical datoms would dedup in the
        // BTreeSet log; the glossary has no duplicates)
        assert_eq!(
            delta,
            top_level_items + summary.entities_minted + 1,
            "summary: {summary:?}, top-level items: {top_level_items}"
        );
    }

    #[test]
    fn entry_idents_resolve() {
        let text = std::fs::read_to_string(crate::validator::GLOSSARY_PATH).unwrap();
        let entries = crate::validator::parse_entries(&text).unwrap();
        let mut db = Db::new();
        load(&mut db, &text);
        for entry in &entries {
            assert!(
                !db.entities_by_value(crate::idents::DB_IDENT, &Value::string(entry.head.clone()))
                    .is_empty(),
                "entry {} unresolved",
                entry.head
            );
        }
        // entries sharing names with core idents map to the exact core ids
        for (name, ident) in crate::idents::ALL {
            if entries.iter().any(|e| e.head == *name) {
                assert_eq!(id_of(&db, name), ident, "core ident {name} reminted");
            }
        }
    }

    #[test]
    fn entry_attrs_stored() {
        let text = std::fs::read_to_string(crate::validator::GLOSSARY_PATH).unwrap();
        let mut db = Db::new();
        load(&mut db, &text);
        let int = id_of(&db, "int");
        let db_doc = id_of(&db, "db.doc");
        let db_schema = id_of(&db, "db.schema");
        let value = id_of(&db, "value");

        let docs = db.attr_values(int, db_doc);
        assert_eq!(docs, vec![Value::string("a signed integer.".to_string())]);

        // db.schema(value()) stores the item value: box(value, [])
        let schemas = db.attr_values(int, db_schema);
        assert_eq!(schemas, vec![Value::box_(value, vec![])]);
    }

    #[test]
    fn single_tx_atomic() {
        let text = std::fs::read_to_string(crate::validator::GLOSSARY_PATH).unwrap();
        let mut db = Db::new();
        let before: std::collections::BTreeSet<Datom> = db.datoms().cloned().collect();
        load(&mut db, &text);
        let new: Vec<&Datom> = db.datoms().filter(|d| !before.contains(d)).collect();
        assert!(!new.is_empty());
        let txs: std::collections::BTreeSet<uuid::Uuid> = new.iter().map(|d| d.tx).collect();
        assert_eq!(txs.len(), 1, "load spanned multiple transactions");
    }

    #[test]
    fn rejects_malformed_shapes() {
        // unparseable / non-box top-level node
        let mut db = Db::new();
        let err = load_glossary(&mut db, "42");
        assert!(matches!(err, Err(LoadError::Parse(_))), "{err:?}");
        // multi-item attr box
        let err = load_glossary(
            &mut db,
            "db.doc(db.doc(\"doc\"))\nfoo(db.doc(\"x\") db.schema(value() value()))",
        )
        .unwrap_err();
        assert!(matches!(err, LoadError::NotAnAttrBox { .. }), "{err:?}");
        // value referencing an unknown ident (db.doc defined first so the
        // attr head itself resolves)
        let err = load_glossary(
            &mut db,
            "db.doc(db.doc(\"doc\"))\ndb.schema(db.schema(db.schema()))\nfoo(db.doc(\"x\") db.schema(ghost()))",
        )
        .unwrap_err();
        match err {
            LoadError::UnknownIdent { name, .. } => assert_eq!(name, "ghost"),
            other => panic!("expected UnknownIdent, got {other:?}"),
        }
    }
}
