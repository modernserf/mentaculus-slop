//! Load `docs/glossary.mnt` into the in-memory `Db` as datoms.
//!
//! Two passes: pass 1 mints an entity id for every top-level entry head that
//! does not already resolve (pending map → core idents → existing `db.ident`
//! datoms), emitting its `db.ident` datom; pass 2 compiles each entry's
//! attr items into values and collects the data datoms. The whole glossary
//! goes in as one transaction, so the load is atomic.
//!
//! Attr items are attr boxes (`db.doc("…")`) or clause literals: an
//! anonymous clause (`[params]:: body end`) is the `goal` attr; a named one
//! (`test():: body end`) is the attr named by its head, the paren items
//! being the clause's params (language.md § Glossary entry format). Clause
//! literals compile to the documented `clause(params, goals)` box value
//! with clause-scoped fresh variables — see [`compile_clause`].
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

use crate::ast::{Ast, Spanned};
use crate::db::{Datom, Db, Op, TxError};
use crate::lexer::Span;
use crate::parser::ParseError;
use crate::value::Value;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub enum LoadError {
    Parse(Vec<ParseError>),
    /// A second-level item is neither an attr box (head + single value) nor
    /// a clause literal, or an attr box with the wrong number of values.
    NotAnAttrBox {
        span: Span,
    },
    /// A bare-head clause literal (`err:: body end`) used as a second-level
    /// item: the head is a variable pattern, not an attr name (ADR-0016's
    /// form is the catch handler, not a DB-notation item).
    BareHeadItem {
        span: Span,
    },
    /// A name that must already resolve (an attr head, or a box head inside a
    /// value) has no id: it is neither a core ident nor a minted entry.
    UnknownIdent {
        name: String,
        span: Span,
    },
    /// A value expression this loader does not yet compile. In value
    /// position (attr values): bare idents, clause literals, comprehensions,
    /// operators. Inside clause-literal terms: brace maps, nested clause
    /// literals, comprehensions.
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
            // An item is an (attr, value) pair: an attr box (`db.doc("…")`),
            // an anonymous clause item (attr `goal`), or a named clause item
            // (attr = the head name; the paren items are the clause's
            // params — language.md § Glossary entry format's `test()::`
            // example, `clause([], …)`).
            let (head, value) = match &item.node {
                Ast::Box { head, items } => {
                    let only = match items.as_slice() {
                        [only] => only,
                        _ => return Err(LoadError::NotAnAttrBox { span: item.span }),
                    };
                    let value = compile_value(db, &pending, &only.node, only.span)?;
                    (head.clone(), value)
                }
                Ast::ListClause(params, body) => (
                    "goal".to_string(),
                    compile_clause(db, &pending, params, body)?,
                ),
                Ast::BoxClause(name, params, body) => {
                    (name.clone(), compile_clause(db, &pending, params, body)?)
                }
                // `err:: body end` — the head is a variable pattern, not a
                // name: there is no attr for it (ADR-0016's form is the
                // catch handler, not a DB-notation item).
                Ast::VarClause(_, _) => {
                    return Err(LoadError::BareHeadItem { span: item.span });
                }
                _ => return Err(LoadError::NotAnAttrBox { span: item.span }),
            };
            let attribute =
                id_existing(db, &pending, &head).ok_or_else(|| LoadError::UnknownIdent {
                    name: head.clone(),
                    span: item.span,
                })?;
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

/// Compile a clause-literal item into its value form: `clause(params, goals)`
/// — a box headed by the `clause` ident, a params list, then a body list of
/// goal values (language.md § Glossary entry format: `[out, min, max]:: …
/// end` → `clause([out, min, max], [>=(out, min), <(out, max)])`; the named
/// attr form `test():: … end` → `clause([], [test.ok(…), …])`, the paren
/// items being the clause's params).
///
/// Variables are fresh per clause, in one scope, exactly as the interpreter's
/// lowering scopes a clause literal (`lower_clause`): each name mints one
/// `VarId` on first occurrence (params lower first) and every later
/// occurrence of the name — in the params or the body — reuses it; `_` is a
/// fresh unnamed var per occurrence. Head resolution inside the clause
/// follows the session rule of ADR-0023(b) — see [`resolve_clause_head`].
fn compile_clause(
    db: &Db,
    pending: &HashMap<String, uuid::Uuid>,
    params: &[Spanned<Ast>],
    body: &[Spanned<Ast>],
) -> Result<Value, LoadError> {
    let mut scope: HashMap<String, crate::value::VarId> = HashMap::new();
    let mut params_v = im::Vector::new();
    for p in params {
        params_v.push_back(compile_clause_term(
            db, pending, &mut scope, &p.node, p.span,
        )?);
    }
    let mut goals_v = im::Vector::new();
    for g in body {
        goals_v.push_back(compile_clause_term(
            db, pending, &mut scope, &g.node, g.span,
        )?);
    }
    Ok(Value::box_(
        crate::idents::CLAUSE,
        vec![Value::list(params_v), Value::list(goals_v)],
    ))
}

/// A term inside a clause literal: a value with variables allowed and
/// clause-scope resolution (see [`compile_clause`]).
fn compile_clause_term(
    db: &Db,
    pending: &HashMap<String, uuid::Uuid>,
    scope: &mut HashMap<String, crate::value::VarId>,
    node: &Ast,
    span: Span,
) -> Result<Value, LoadError> {
    match node {
        Ast::Int(i) => Ok(Value::int(*i)),
        Ast::Float(f) => Ok(Value::float(*f)),
        Ast::Str(s) => Ok(Value::string(s.clone())),
        // `_` is a fresh unnamed var per occurrence — the placeholder
        // precedent (`fresh_unnamed`); unnamed vars render as `_`
        // (materialize's convention).
        Ast::Ident(name) if name == "_" => {
            Ok(Value::var_trail("_".into(), crate::value::VarId::fresh()))
        }
        Ast::Ident(name) => {
            let id = scope.get(name).cloned().unwrap_or_else(|| {
                let id = crate::value::VarId::fresh();
                scope.insert(name.clone(), id.clone());
                id
            });
            Ok(Value::var_trail(name.clone(), id))
        }
        Ast::Box { head, items } => {
            let id = resolve_clause_head(db, pending, head)?;
            let mut compiled = im::Vector::new();
            for item in items {
                compiled.push_back(compile_clause_term(
                    db, pending, scope, &item.node, item.span,
                )?);
            }
            Ok(Value::box_(id, compiled))
        }
        Ast::List(items) => {
            let mut compiled = im::Vector::new();
            for item in items {
                compiled.push_back(compile_clause_term(
                    db, pending, scope, &item.node, item.span,
                )?);
            }
            Ok(Value::list(compiled))
        }
        // Operator goals compile to operator boxes — `out >= min` is
        // `>=(out, min)` (language.md: infix is sugar over the box; ADR-0012).
        Ast::BinaryOp { op, lhs, rhs } => {
            let id = resolve_clause_head(db, pending, op)?;
            Ok(Value::box_(
                id,
                vec![
                    compile_clause_term(db, pending, scope, &lhs.node, lhs.span)?,
                    compile_clause_term(db, pending, scope, &rhs.node, rhs.span)?,
                ],
            ))
        }
        Ast::PrefixOp { op, operand } => {
            let id = resolve_clause_head(db, pending, op)?;
            Ok(Value::box_(
                id,
                vec![compile_clause_term(
                    db,
                    pending,
                    scope,
                    &operand.node,
                    operand.span,
                )?],
            ))
        }
        // Brace maps, nested clause literals, comprehensions: not yet
        // compiled in clause terms (none appear in the current glossary;
        // extend here when one is needed).
        _ => Err(LoadError::UnsupportedExpr { span }),
    }
}

/// Head resolution inside a clause literal: the ADR-0023(b) session rule —
/// a recorded name (core ident or `db.ident` datom, via pass 1's pending
/// map) uses its entity id; an unrecorded name falls back to the UUIDv5
/// derivation. Operator heads have no entity anywhere, so they land on the
/// derivation — the same id `goal_value` bakes when the machine materializes
/// a goal as data (interp/unify.rs), keeping glossary-loaded clause values
/// and machine-materialized ones identical. Typos in named heads (`tes.ok`)
/// are caught earlier by the validator lint, which requires clause-body box
/// heads to be defined entries.
fn resolve_clause_head(
    db: &Db,
    pending: &HashMap<String, uuid::Uuid>,
    name: &str,
) -> Result<uuid::Uuid, LoadError> {
    Ok(id_existing(db, pending, name).unwrap_or_else(|| crate::idents::id(name)))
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
    fn loads_clause_items() {
        // language.md § Glossary entry format's example: a goal clause
        // (anonymous) and a named test clause on one entity, compiled to the
        // documented `clause(params, goals)` box values.
        let text = concat!(
            "db.doc(db.doc(\"doc attr\") db.schema(db.attr()))\n",
            "db.attr(db.doc(\"attr schema\") db.schema(db.schema()))\n",
            "db.schema(db.doc(\"schema attr\") db.schema(db.attr()))\n",
            "goal(db.doc(\"a goal attr\") db.schema(db.attr()))\n",
            "test(db.doc(\"a test attr\") db.schema(db.attr()))\n",
            "test.ok(db.doc(\"assert ok\") db.schema(goal()))\n",
            "test.fail(db.doc(\"assert fail\") db.schema(goal()))\n",
            "range.to(\n",
            "    db.doc(\"half-open range\")\n",
            "    [out, min, max]::\n",
            "        out >= min\n",
            "        out < max\n",
            "    end\n",
            "\n",
            "    test()::\n",
            "        test.ok(range.to(5, 0, 10))\n",
            "        test.fail(range.to(20, 0, 10))\n",
            "    end\n",
            ")\n",
        );
        let mut db = Db::new();
        load(&mut db, &text);
        let rt = id_of(&db, "range.to");
        let test_ok = id_of(&db, "test.ok");
        let test_fail = id_of(&db, "test.fail");

        // the goal clause: clause([out, min, max], [>=(out, min), <(out, max)])
        let goal = id_of(&db, "goal");
        let goal_clauses = db.attr_values(rt, goal);
        assert_eq!(goal_clauses.len(), 1);
        let (head, items) = goal_clauses[0].resolve_box().unwrap();
        assert_eq!(head, crate::idents::CLAUSE);
        assert_eq!(items.len(), 2);
        let params = items[0].resolve_box().unwrap().1; // list box
        assert_eq!(params.len(), 3);
        let var_name = |v: &Value| v.resolve_var().unwrap().0.to_string();
        assert_eq!(var_name(&params[0]), "out");
        assert_eq!(var_name(&params[1]), "min");
        assert_eq!(var_name(&params[2]), "max");
        let body = items[1].resolve_box().unwrap().1; // list box
        assert_eq!(body.len(), 2);
        // body goals are operator boxes whose var occurrences share the
        // params' fresh ids (one scope per clause)
        let (ge_head, ge_items) = body[0].resolve_box().unwrap();
        assert_eq!(ge_head, crate::idents::id(">="));
        assert_eq!(ge_items[0], params[0]);
        assert_eq!(ge_items[1], params[1]);
        let (lt_head, lt_items) = body[1].resolve_box().unwrap();
        assert_eq!(lt_head, crate::idents::id("<"));
        assert_eq!(lt_items[0], params[0]);
        assert_eq!(lt_items[1], params[2]);

        // the test clause: clause([], [test.ok(range.to(5, 0, 10)),
        // test.fail(range.to(20, 0, 10))])
        let test = id_of(&db, "test");
        let test_clauses = db.attr_values(rt, test);
        assert_eq!(test_clauses.len(), 1);
        let (head, items) = test_clauses[0].resolve_box().unwrap();
        assert_eq!(head, crate::idents::CLAUSE);
        assert_eq!(items.len(), 2);
        let params = items[0].resolve_box().unwrap().1;
        assert_eq!(params.len(), 0, "`test()` carries no clause params");
        let body = items[1].resolve_box().unwrap().1;
        assert_eq!(body.len(), 2);
        let (ok_head, ok_items) = body[0].resolve_box().unwrap();
        assert_eq!(ok_head, test_ok);
        let (call_head, call_args) = ok_items[0].resolve_box().unwrap();
        assert_eq!(call_head, rt);
        let ints: Vec<i64> = call_args.iter().map(|v| v.resolve_int().unwrap()).collect();
        assert_eq!(ints, vec![5, 0, 10]);
        let (fail_head, fail_items) = body[1].resolve_box().unwrap();
        assert_eq!(fail_head, test_fail);
        let (call_head, call_args) = fail_items[0].resolve_box().unwrap();
        assert_eq!(call_head, rt);
        let ints: Vec<i64> = call_args.iter().map(|v| v.resolve_int().unwrap()).collect();
        assert_eq!(ints, vec![20, 0, 10]);
    }

    #[test]
    fn rejects_bare_head_clause_items() {
        // `err:: body end` — the bare-head clause literal is the catch
        // handler form (ADR-0016), not a DB-notation item: its head is a
        // variable pattern, so there is no attr name to bind the value to.
        let mut db = Db::new();
        let err = load_glossary(
            &mut db,
            "db.doc(db.doc(\"doc\"))\nfoo(db.doc(\"x\") err:: ok() end)",
        )
        .unwrap_err();
        let LoadError::BareHeadItem { span } = err else {
            panic!("expected BareHeadItem, got {err:?}")
        };
        // the span points at the item (after foo's db.doc item)
        assert!(span.start > "db.doc(db.doc(\"doc\"))\nfoo(db.doc(\"x\")".len());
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
