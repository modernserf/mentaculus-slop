//! In-memory database prototype: datom log + EAVT/AEVT views + transactions.
//!
//! See `docs/database.md`. Storage engine is an open question there ("defer
//! to prototype"); this slice is a plain `BTreeSet`-based in-memory store —
//! no persistence, no GC, no branches. Only EAVT (the log order) and AEVT
//! are maintained; VAET waits for ref values; AVET is computed on demand in
//! reads (the opt-in `db.index` policy is a later slice).

use crate::value::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Op {
    Assert,
    Retract,
}

/// One asserted or retracted fact. Ordering (EAVT-style): entity, attribute,
/// op, value, tx — all fields totally ordered because `Value` is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Datom {
    pub entity: uuid::Uuid,
    pub attribute: uuid::Uuid,
    pub op: Op,
    pub value: Value,
    pub tx: uuid::Uuid,
}

/// A currently-asserted fact: the EAV/A projections reads answer over.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CurrentFact {
    entity: uuid::Uuid,
    attribute: uuid::Uuid,
    value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxError {
    /// A datom's value (or a value nested inside a box/map) contains an
    /// id-less var — bindable vars are never storable.
    NonGroundValue {
        entity: uuid::Uuid,
        attribute: uuid::Uuid,
    },
}

#[derive(Debug, Clone)]
pub struct TxId(pub uuid::Uuid);

/// The log (EAVT order via `BTreeSet`) plus the maintained AEVT view.
#[derive(Debug)]
pub struct Db {
    /// The datom log, ordered EAVT-style by `Datom`'s derived order. Set
    /// semantics: identical datoms (same entity/attribute/op/value/tx)
    /// collapse, so a duplicate assert in one tx is one datom.
    datoms: BTreeSet<Datom>,
    /// Currently-asserted facts: asserts add, retracts remove.
    current: BTreeSet<CurrentFact>,
    /// Maintained AEVT view over the full log: attribute → entity → datoms.
    aevt: BTreeMap<uuid::Uuid, BTreeMap<uuid::Uuid, BTreeSet<Datom>>>,
}

impl Default for Db {
    /// A default database is a seeded database — never a seedless one.
    fn default() -> Self {
        Self::new()
    }
}

impl Db {
    /// A fresh database seeded with the core idents: one `db.ident` datom
    /// per `crate::idents::ALL` entry (entity = the ident's id, value = the
    /// name string), transacted through the normal path so it gets a tx id
    /// and lands in the log like any data. The genesis transaction's
    /// command id is `uuid::Uuid::nil()` — the conventional "no triggering
    /// command" marker.
    pub fn new() -> Self {
        let mut db = Self {
            datoms: BTreeSet::new(),
            current: BTreeSet::new(),
            aevt: BTreeMap::new(),
        };
        let seeds: Vec<Datom> = crate::idents::ALL
            .iter()
            .map(|(name, ident)| Datom {
                entity: *ident,
                attribute: crate::idents::DB_IDENT,
                op: Op::Assert,
                value: Value::string((*name).to_string()),
                // overwritten by transact's tx stamping; kept for construction
                tx: uuid::Uuid::nil(),
            })
            .collect();
        db.transact(uuid::Uuid::nil(), seeds)
            .expect("core ident seeding is ground");
        db
    }

    pub fn datoms(&self) -> impl Iterator<Item = &Datom> {
        self.datoms.iter()
    }

    /// Apply one transaction: validate, stamp with a fresh UUIDv7 tx id,
    /// record the triggering command, and insert into log + indexes.
    pub fn transact(&mut self, cmd_id: uuid::Uuid, datoms: Vec<Datom>) -> Result<TxId, TxError> {
        // ground-before-assert: reject id-less vars anywhere in a value
        for d in &datoms {
            if !d.value.ground() {
                return Err(TxError::NonGroundValue {
                    entity: d.entity,
                    attribute: d.attribute,
                });
            }
        }

        let tx = uuid::Uuid::now_v7();
        let mut stamped = Vec::with_capacity(datoms.len());
        for mut d in datoms {
            d.tx = tx;
            stamped.push(d);
        }
        // the command that triggered the transaction is part of it
        stamped.push(Datom {
            entity: tx,
            attribute: crate::idents::DB_TX_COMMAND,
            op: Op::Assert,
            value: Value::bytes(cmd_id.as_bytes()),
            tx,
        });
        // Apply in log order (Datom's derived EAVT order), not submission
        // order — so replaying the log reproduces the same live state by
        // construction, including same-EAV assert/retract pairs in one tx.
        stamped.sort();

        for d in stamped {
            let fact = CurrentFact {
                entity: d.entity,
                attribute: d.attribute,
                value: d.value.clone(),
            };
            match d.op {
                Op::Assert => {
                    self.current.insert(fact);
                }
                Op::Retract => {
                    self.current.remove(&fact);
                }
            }
            self.aevt
                .entry(d.attribute)
                .or_default()
                .entry(d.entity)
                .or_default()
                .insert(d.clone());
            self.datoms.insert(d);
        }
        Ok(TxId(tx))
    }

    // reads

    /// Entities with any currently-asserted datom on `attr` (EAVT scan).
    pub fn entities_with(&self, attr: uuid::Uuid) -> Vec<uuid::Uuid> {
        let mut ents: Vec<uuid::Uuid> = self
            .current
            .iter()
            .filter(|f| f.attribute == attr)
            .map(|f| f.entity)
            .collect();
        ents.sort();
        ents.dedup();
        ents
    }

    /// Currently-asserted values of `attr` on `entity` (EAVT).
    pub fn attr_values(&self, entity: uuid::Uuid, attr: uuid::Uuid) -> Vec<Value> {
        self.current
            .iter()
            .filter(|f| f.entity == entity && f.attribute == attr)
            .map(|f| f.value.clone())
            .collect()
    }

    /// Entities whose `attr` currently equals `value`. AVET is not a
    /// maintained structure in this slice — the opt-in `db.index` policy is
    /// a later decision — so this answers by scanning the current-fact set
    /// on demand. Only currently-asserted facts are visible (a retracted
    /// fact is invisible to AVET consumers).
    pub fn entities_by_value(&self, attr: uuid::Uuid, value: &Value) -> Vec<uuid::Uuid> {
        let mut ents: Vec<uuid::Uuid> = self
            .current
            .iter()
            .filter(|f| f.attribute == attr && &f.value == value)
            .map(|f| f.entity)
            .collect();
        ents.sort();
        ents.dedup();
        ents
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{Value, VarId};

    const A: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000a001");
    const E1: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000e001");
    const E2: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000e002");

    fn assert_d(entity: uuid::Uuid, value: Value) -> Datom {
        Datom {
            entity,
            attribute: A,
            op: Op::Assert,
            value,
            tx: uuid::Uuid::nil(),
        }
    }

    fn retract_d(entity: uuid::Uuid, value: Value) -> Datom {
        Datom {
            op: Op::Retract,
            ..assert_d(entity, value)
        }
    }

    #[test]
    fn transaction_stamping() {
        let mut db = Db::new();
        let tx1 = db
            .transact(uuid::Uuid::max(), vec![assert_d(E1, Value::int(1))])
            .unwrap();
        let tx2 = db
            .transact(uuid::Uuid::max(), vec![assert_d(E2, Value::int(2))])
            .unwrap();
        // UUIDv7 monotonicity within a process
        assert!(tx2.0 > tx1.0);
        // every datom in the second batch carries the tx id; the command
        // datom is recorded with it (seed datoms carry the genesis tx)
        let log: Vec<&Datom> = db
            .datoms()
            .filter(|d| d.attribute != crate::idents::DB_IDENT)
            .collect();
        assert!(
            log.iter()
                .filter(|d| [E1, E2, tx1.0, tx2.0].contains(&d.entity))
                .all(|d| d.tx == tx1.0 || d.tx == tx2.0)
        );
        let e2: Vec<&&Datom> = log.iter().filter(|d| d.entity == E2).collect();
        assert!(!e2.is_empty() && e2.iter().all(|d| d.tx == tx2.0));
        assert!(
            log.iter()
                .any(|d| d.entity == tx2.0 && d.attribute == crate::idents::DB_TX_COMMAND)
        );
        // cmd id round-trips through the command datom
        let cmd = log
            .iter()
            .find(|d| d.attribute == crate::idents::DB_TX_COMMAND && d.entity == tx2.0)
            .unwrap()
            .value
            .resolve_bytes()
            .unwrap();
        assert_eq!(cmd, uuid::Uuid::max().as_bytes());
    }

    #[test]
    fn rejects_non_ground() {
        let mut db = Db::new();
        // id-less var at top level
        let err = db
            .transact(
                uuid::Uuid::nil(),
                vec![assert_d(E1, Value::var("x".into()))],
            )
            .unwrap_err();
        assert_eq!(
            err,
            TxError::NonGroundValue {
                entity: E1,
                attribute: A
            }
        );
        // id-less var nested in a list box
        let nested = Value::list(vec![Value::int(1), Value::var("y".into())]);
        assert!(
            db.transact(uuid::Uuid::nil(), vec![assert_d(E1, nested)])
                .is_err()
        );
        // id-carrying var references are ground and pass, round-trip unchanged
        let v = Value::var_trail("x".into(), VarId::fresh());
        db.transact(uuid::Uuid::nil(), vec![assert_d(E1, v.clone())])
            .unwrap();
        assert_eq!(db.attr_values(E1, A), vec![v]);
        // nothing was written by the failed transactions
        assert_eq!(db.entities_with(A), vec![E1]);
    }

    #[test]
    fn same_tx_retract_then_assert_applies_in_log_order() {
        // Application order is log order (Assert < Retract on the derived
        // tag), so a log replay and live application agree by construction:
        // same-EAV assert/retract pairs in one tx normalize to
        // assert-then-retract, leaving the fact absent either way.
        let mut db = Db::new();
        db.transact(
            uuid::Uuid::nil(),
            vec![retract_d(E1, Value::int(42)), assert_d(E1, Value::int(42))],
        )
        .unwrap();
        assert!(db.attr_values(E1, A).is_empty());
        // and the mirror case agrees
        let mut db = Db::new();
        db.transact(
            uuid::Uuid::nil(),
            vec![assert_d(E1, Value::int(42)), retract_d(E1, Value::int(42))],
        )
        .unwrap();
        assert!(db.attr_values(E1, A).is_empty());
    }

    #[test]
    fn retract_roundtrip() {
        let mut db = Db::new();
        db.transact(uuid::Uuid::nil(), vec![assert_d(E1, Value::int(42))])
            .unwrap();
        assert_eq!(db.attr_values(E1, A), vec![Value::int(42)]);
        assert_eq!(db.entities_by_value(A, &Value::int(42)), vec![E1]);

        db.transact(uuid::Uuid::nil(), vec![retract_d(E1, Value::int(42))])
            .unwrap();
        assert!(db.attr_values(E1, A).is_empty());
        assert!(db.entities_with(A).is_empty());
        // on-demand AVET agrees with what a log scan gives
        assert_eq!(
            db.entities_by_value(A, &Value::int(42)),
            Vec::<uuid::Uuid>::new()
        );

        // re-assert restores
        db.transact(uuid::Uuid::nil(), vec![assert_d(E1, Value::int(42))])
            .unwrap();
        assert_eq!(db.attr_values(E1, A), vec![Value::int(42)]);
    }

    #[test]
    fn cardinality_many() {
        let mut db = Db::new();
        db.transact(
            uuid::Uuid::nil(),
            vec![
                assert_d(E1, Value::int(1)),
                assert_d(E1, Value::int(2)),
                assert_d(E2, Value::int(3)),
            ],
        )
        .unwrap();
        let mut got: Vec<i64> = db
            .attr_values(E1, A)
            .into_iter()
            .filter_map(|v| v.resolve_int().ok())
            .collect();
        got.sort();
        assert_eq!(got, vec![1, 2]);
        let mut ents = db.entities_with(A);
        ents.sort();
        assert_eq!(ents, vec![E1, E2]);
    }

    #[test]
    fn indexes_match_log_scan() {
        let mut db = Db::new();
        let mut rng_state = 0x2545F4914F6CDD1Du64;
        let mut rand = move || {
            rng_state ^= rng_state << 13;
            rng_state ^= rng_state >> 7;
            rng_state ^= rng_state << 17;
            rng_state
        };
        let ents = [E1, E2, uuid::Uuid::now_v7()];
        let mut expected_datoms = Vec::new();
        let mut expected_txs = Vec::new();
        for _ in 0..40 {
            let n = (rand() % 6) as usize;
            let batch: Vec<Datom> = (0..n)
                .map(|_| {
                    let e = ents[(rand() % 3) as usize];
                    let v = if rand() % 2 == 0 {
                        Value::int((rand() % 8) as i64)
                    } else {
                        Value::string(format!("s{}", rand() % 4))
                    };
                    if rand() % 4 == 0 {
                        retract_d(e, v)
                    } else {
                        assert_d(e, v)
                    }
                })
                .collect();
            expected_datoms.extend(batch.iter().cloned());
            let tx = db.transact(uuid::Uuid::nil(), batch).unwrap();
            expected_txs.push(tx.0);
        }
        // tx ids strictly increase across transactions in a process
        assert!(expected_txs.windows(2).all(|w| w[1] > w[0]));

        // EAVT view (the log) agrees with the brute-force multiset of
        // submitted datoms, comparing the non-tx fields (tx stamping is
        // verified per batch in transaction_stamping)
        let proj = |ds: &[Datom]| -> Vec<(uuid::Uuid, uuid::Uuid, Op, Value)> {
            let mut v: Vec<_> = ds
                .iter()
                .map(|d| (d.entity, d.attribute, d.op, d.value.clone()))
                .collect();
            v.sort();
            v.dedup();
            v
        };
        let mut log: Vec<Datom> = db.datoms().cloned().collect();
        // the per-tx command datoms are extras the raw submissions lack,
        // as are the seeded db.ident datoms from the genesis transaction
        log.retain(|d| {
            d.attribute != crate::idents::DB_TX_COMMAND && d.attribute != crate::idents::DB_IDENT
        });
        assert_eq!(proj(&log), proj(&expected_datoms));

        // AEVT view agrees with a linear scan of the log
        let mut aevt_from_log: BTreeMap<uuid::Uuid, BTreeMap<uuid::Uuid, BTreeSet<Datom>>> =
            BTreeMap::new();
        for d in db.datoms() {
            aevt_from_log
                .entry(d.attribute)
                .or_default()
                .entry(d.entity)
                .or_default()
                .insert(d.clone());
        }
        assert_eq!(db.aevt, aevt_from_log);
    }

    #[test]
    fn ident_seeding() {
        let db = Db::new();
        // all five core names resolve to their static ids
        for (name, ident) in crate::idents::ALL {
            assert_eq!(
                db.entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string())),
                vec![ident]
            );
        }
        // each seeded entity carries exactly the one ident datom
        let count: usize = db
            .datoms()
            .filter(|d| d.attribute == crate::idents::DB_IDENT)
            .count();
        assert_eq!(count, crate::idents::ALL.len());
        // seeded datoms carry a (genesis) tx id
        assert!(
            db.datoms()
                .filter(|d| d.attribute == crate::idents::DB_IDENT)
                .all(|d| d.tx != uuid::Uuid::nil())
        );
        // the genesis tx records the conventional "no triggering command"
        // marker: a nil command id
        let genesis_cmd = db
            .datoms()
            .find(|d| d.attribute == crate::idents::DB_TX_COMMAND)
            .unwrap();
        assert_eq!(
            genesis_cmd.value.resolve_bytes().unwrap(),
            uuid::Uuid::nil().as_bytes()
        );
    }

    #[test]
    fn clause_fresh_vars() {
        let mut db = Db::new();
        // a clause-shaped value: box(head, [head-box, body-list]) with var
        // occurrences carrying freshly allocated ids
        let build_clause = |h0: VarId, x0: VarId, x1: VarId| {
            let head = Value::list(vec![
                Value::string("likes".into()),
                Value::var_trail("H".into(), h0.clone()),
                Value::string("pizza".into()),
            ]);
            let body = Value::list(vec![Value::list(vec![
                Value::string("hungry".into()),
                Value::var_trail("X".into(), x0.clone()),
            ])]);
            Value::box_(
                uuid::Uuid::now_v7(),
                vec![head, body, Value::var_trail("X".into(), x1)],
            )
        };
        let clause = build_clause(VarId::fresh(), VarId::fresh(), VarId::fresh());
        assert!(clause.ground());
        db.transact(uuid::Uuid::nil(), vec![assert_d(E1, clause.clone())])
            .unwrap();

        // repeated assert of the same source clause: fresh ids per write
        let clause2 = build_clause(VarId::fresh(), VarId::fresh(), VarId::fresh());
        db.transact(uuid::Uuid::nil(), vec![assert_d(E1, clause2)])
            .unwrap();

        let stored: Vec<Value> = db.attr_values(E1, A);
        assert_eq!(stored.len(), 2);
        // alpha-renamed: the two writes are not equal, and their var ids are
        // distinct across the two stored clauses
        fn collect_var_ids(v: &Value, ids: &mut Vec<u64>) {
            if let Ok((_, items)) = v.resolve_box() {
                for item in &items {
                    collect_var_ids(item, ids);
                }
            } else if let Ok((_, Some(vid))) = v.resolve_var() {
                ids.push(vid.as_u64());
            }
        }
        let collect = |v: &Value| {
            let mut ids = Vec::new();
            collect_var_ids(v, &mut ids);
            ids
        };
        let ids0 = collect(&stored[0]);
        let ids1 = collect(&stored[1]);
        assert!(ids0.iter().all(|i| !ids1.contains(i)));
        assert_ne!(stored[0], stored[1]);
    }
}
