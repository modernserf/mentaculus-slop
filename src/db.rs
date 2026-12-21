//! In-memory database prototype: TEAV transaction log + per-checkout index
//! views + constraint-checked transactions.
//!
//! See `docs/database.md`. The durable form is the transaction log itself
//! (ADR-0050): everything here is in-memory during execution, with a
//! durable log attaching at session start — one commit, one frame appended
//! to the log file through [`crate::storage::FrameLog`] — and replay
//! rebuilding log + indexes on load through the ordinary write path
//! (constraint verification included, the free integrity audit). This
//! slice's core remains a plain `BTreeSet`-based in-memory log — no GC, no
//! branches. `Db` holds the log (and, when durable, the append handle); a
//! `Checkout` is a materialized index view over a single basis (ADR-0008:
//! index membership of a materialized view and the view's basis are the
//! same decision, so a second basis must not share index state — this
//! slice has exactly one basis, the full log). All four projections are
//! maintained per checkout: EAVT/AEVT always, AVET for attrs declaring
//! `db.index(db.index.avet())` or carrying `db.constraint(db.constraint.unique())`,
//! VAET for ref values (0-item boxes — the ADR-0019 uuid-value convention,
//! adopted here as the prototype's ref-value shape). `db.constraint.one`
//! (explicit retraction, ADR-0009) and `db.constraint.unique`
//! (lookup-before-commit) are verified at transaction boundaries, against
//! the checkout state the transaction commits to.

use crate::value::{Value, ValueData};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// Assert or retract. `Assert` sorts before `Retract`, so a same-EAV
/// assert/retract pair within one transaction normalizes to
/// assert-then-retract — applying the pair nets it to absence, and log
/// replay reproduces that deterministically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Op {
    Assert,
    Retract,
}

/// One asserted or retracted fact: `(op, entity, attribute, value, tx)`.
///
/// Ordering is the log's TEAV order — transaction first, then entity,
/// attribute, value, with `op` as the final tiebreak. Per-transaction
/// batches are contiguous in this order, which is what replay
/// (`Db::checkout`) groups on. `op` never participates in index ordering:
/// index entries are asserted datoms, and each projection orders by its own
/// projected fields.
#[derive(Debug, Clone)]
pub struct Datom {
    pub entity: uuid::Uuid,
    pub attribute: uuid::Uuid,
    pub op: Op,
    pub value: Value,
    pub tx: uuid::Uuid,
}

impl PartialEq for Datom {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Datom {}
impl PartialOrd for Datom {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Datom {
    fn cmp(&self, other: &Self) -> Ordering {
        // TEAV: tx, entity, attribute, value, op (Assert < Retract)
        self.tx
            .cmp(&other.tx)
            .then_with(|| self.entity.cmp(&other.entity))
            .then_with(|| self.attribute.cmp(&other.attribute))
            .then_with(|| self.value.cmp(&other.value))
            .then_with(|| self.op.cmp(&other.op))
    }
}

/// Transaction metadata: attrs of the commit record on the transaction
/// entity itself (the command stamp, the commit timestamp). Excluded from
/// the undo/history data-state projection (ADR-0205/0206).
pub fn is_tx_metadata(d: &Datom) -> bool {
    d.entity == d.tx
        && (d.attribute == crate::idents::DB_TX_COMMAND
            || d.attribute == crate::idents::DB_TX_AT
            || d.attribute == crate::idents::DB_TX_GROUP)
}

/// Define one index projection: a full datom wrapped in the projection's
/// key order. The `Ord` impl compares only the projected fields, in
/// projection order, ending at the asserting tx — so the asserting tx
/// survives in every entry for future `as-of` filtering. `op` never
/// participates (index entries are asserted datoms). Equality is projection
/// equality, consistent with `Ord`, so entries work as `BTreeSet` elements.
macro_rules! projection {
    ($name:ident, $doc:expr, ($($field:ident),+ $(,)?)) => {
        #[doc = $doc]
        #[derive(Debug, Clone)]
        struct $name(Datom);

        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                self.cmp(other) == Ordering::Equal
            }
        }
        impl Eq for $name {}

        impl PartialOrd for $name {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        impl Ord for $name {
            fn cmp(&self, other: &Self) -> Ordering {
                let (a, b) = (&self.0, &other.0);
                ($( &a.$field ),+).cmp(&($( &b.$field ),+))
            }
        }
    };
}

projection!(
    EavtEntry,
    "EAVT projection: (entity, attribute, value, tx).",
    (entity, attribute, value, tx)
);
projection!(
    AevtEntry,
    "AEVT projection: (attribute, entity, value, tx).",
    (attribute, entity, value, tx)
);
projection!(
    AvetEntry,
    "AVET projection: (attribute, value, entity, tx).",
    (attribute, value, entity, tx)
);
projection!(
    VaetEntry,
    "VAET projection: (value, entity, attribute, tx).",
    (value, entity, attribute, tx)
);

/// Entity-reference value: a 0-item box whose tag is the id — the
/// ADR-0019 uuid-value shape, adopted prototype-wide as the ref-value
/// convention (every 0-item box indexes into VAET).
fn ref_value(id: uuid::Uuid) -> Value {
    Value::box_(id, Vec::new())
}

/// A scratch datom for range bounds: asserted, with the given tx. Index
/// entries are asserted datoms, so bounds built from these compare
/// correctly inside a projection's ordering.
fn probe(entity: uuid::Uuid, attribute: uuid::Uuid, value: Value, tx: uuid::Uuid) -> Datom {
    Datom {
        entity,
        attribute,
        op: Op::Assert,
        value,
        tx,
    }
}

/// (lo, hi) datoms bracketing every tx for the retracted (entity, attribute,
/// value): a retract removes every asserted entry with that projection,
/// regardless of which transaction asserted it — a re-asserted value's
/// earlier entry cannot linger.
fn tx_bounds(d: &Datom) -> (Datom, Datom) {
    (
        probe(d.entity, d.attribute, d.value.clone(), uuid::Uuid::nil()),
        probe(d.entity, d.attribute, d.value.clone(), uuid::Uuid::max()),
    )
}

/// The least `Value` (type-tag order: int is the first tag, i64::MIN the
/// first int) — the open lower bound for prefix scans.
fn least_value() -> Value {
    Value::int(i64::MIN)
}

/// Remove every set element in `[lo, hi]`.
fn remove_all<T: Ord + Clone>(set: &mut BTreeSet<T>, lo: T, hi: T) {
    let victims: Vec<T> = set.range(lo..=hi).cloned().collect();
    for v in victims {
        set.remove(&v);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxError {
    /// A datom's value (or a value nested inside a box/map) contains an
    /// id-less var — bindable vars are never storable.
    NonGroundValue {
        entity: uuid::Uuid,
        attribute: uuid::Uuid,
    },
    /// A constraint carried on the attribute rejected the transaction at
    /// commit (path-relative, ADR-0008): `db.constraint.one` requires
    /// explicit retraction (ADR-0009); `db.constraint.unique` requires the
    /// (attr, value) pair to go unclaimed by any other entity post-tx.
    ConstraintViolation {
        entity: uuid::Uuid,
        attribute: uuid::Uuid,
        constraint: ConstraintKind,
    },
    /// The durable log refused the frame (ADR-0050): the commit's write or
    /// fsync failed, so the transaction is not committed — memory applied
    /// nothing (durability-before-visibility: the frame is written before
    /// the indexes see the batch).
    Storage(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintKind {
    /// `db.constraint.one` — at most one value per entity/attr.
    One,
    /// `db.constraint.unique` — value unique across entities.
    Unique,
    /// `db.schema.attr_required` — at least one value per entity/attr for
    /// every required attr of each schema the entity is a member of.
    Required,
    /// `db.attr.type` — the written value does not conform to the attr's
    /// declared type expression (ADR-0295). Like `Required`, the kind's
    /// ident is the declaring attr: `db.attr.type` itself.
    Type,
    /// `db.constraint.namespace` — an asserted dotted `db.ident` record's
    /// immediate parent is not a namespace node (`db.schema(db.namespace())`)
    /// in the post-tx state (ADR-0047 as amended by ADR-0306).
    Namespace,
}

#[derive(Debug, Clone)]
pub struct TxId(pub uuid::Uuid);

/// The tx-id source for one commit (ADR-0050 decisions 3/4). The ordinary
/// commit mints a fresh v7; boot transactions carry deterministic
/// epoch-zero v7-shaped ids (zero timestamp, the boot sequence number in
/// the random fields — recognizable, sortable before every real
/// transaction, stable across boots); replay reuses the logged id through
/// the ordinary write path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxStamp {
    /// A fresh `uuid::Uuid::now_v7()` — the ordinary commit.
    Fresh,
    /// A boot transaction: epoch-zero id with this sequence number.
    Boot(u16),
    /// A replayed frame: the logged tx id, re-run through the ordinary
    /// path (constraint verification included). The frame's batch carries
    /// its own command datom; a replay commit adds none.
    Replay(uuid::Uuid),
}

/// The epoch-zero boot id for boot sequence `seq`: `unix_ts_ms = 0`,
/// version 7 preserved, the sequence number in the `rand_a` field (12
/// bits), variant bits set, `rand_b` zero. Deterministic across boots,
/// sorts before every real transaction (real v7 timestamps are nonzero,
/// keeping ADR-0019's ordering story intact), and stays honest about being
/// synthetic.
pub fn boot_tx_id(seq: u16) -> uuid::Uuid {
    debug_assert!(seq < (1 << 12), "boot sequence overflows rand_a's 12 bits");
    let mut bytes = [0u8; 16];
    bytes[6] = 0x70 | ((seq >> 8) & 0x0f) as u8; // version 7 + rand_a high nibble
    bytes[7] = (seq & 0xff) as u8; // rand_a low byte
    bytes[8] = 0x80; // RFC-4122 variant, rand_b top bits zero
    uuid::Uuid::from_bytes(bytes)
}

/// True when `tx` is an epoch-zero boot id (version 7, zero timestamp) —
/// the marker dev-mode playback skips frames on (ADR-0050 decision 6).
pub fn is_boot_tx(tx: &uuid::Uuid) -> bool {
    tx.get_version_num() == 7 && tx.as_bytes()[..6] == [0u8; 6]
}

/// Post-transaction index/constraint applicability for one attr — evaluated
/// under the tx's final metadata (see `Checkout::meta_snapshot`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct AttrMeta {
    /// AVET maintained: `db.index(db.index.avet())` or a `unique` constraint.
    avet: bool,
    /// `db.constraint(db.constraint.one())` present.
    one: bool,
    /// `db.constraint(db.constraint.unique())` present.
    unique: bool,
    /// `db.constraint(db.constraint.namespace())` present.
    namespace: bool,
}

/// Post-tx `AttrMeta` per attr touched by a transaction's batch.
type MetaSnapshot = BTreeMap<uuid::Uuid, AttrMeta>;

/// Which index serves one datom pattern — the binding-shape dispatch of
/// ADR-0021's middle layer, completed to all eight shapes. Private; `mod
/// tests` asserts on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DatomPlan {
    /// (e,a,v) all bound: exact EAVT membership probe, every asserting tx.
    EavtProbe,
    /// e bound, a bound-or-free, v optionally a filter: EAVT range on the
    /// (e,a) prefix (a two-component prefix beats AEVT's one; both are
    /// complete).
    EavtRange,
    /// (·,a,v) with the attr AVET-declared: exact (a,v) in AVET, entity
    /// ascending. AVET retro-indexes on declaration (ADR-0039), so the
    /// shape is complete over the attr's live datoms.
    Avet,
    /// (·,a,v) without AVET: AEVT range on a + value filter.
    AevtFilter,
    /// (·,a,·): AEVT range on a.
    AevtRange,
    /// (·,·,·) and (·,·,v): full EAVT scan, value filter when bound (VAET
    /// could serve ref values — a possible future refinement, not
    /// implemented).
    Scan,
}

/// A materialized index view over a single basis — current facts only
/// (ADR-0008). Every entry is an `Assert` datom carrying its asserting tx,
/// so entries survive for future `as-of` filtering; op never orders an
/// index. In this slice the only basis is the full log (no branches), and
/// `Db::checkout` materializes it by replaying the log transaction by
/// transaction. The checkout is self-describing: its own metadata attrs'
/// datoms decide AVET membership and constraint applicability, read from
/// these very indexes (no separate cache until a measured need).
#[derive(Debug, Default, PartialEq)]
pub struct Checkout {
    eavt: BTreeSet<EavtEntry>,
    aevt: BTreeSet<AevtEntry>,
    avet: BTreeSet<AvetEntry>,
    vaet: BTreeSet<VaetEntry>,
}

impl Clone for Checkout {
    fn clone(&self) -> Self {
        // ADR-0194: counted so the work-budget tests can tell a shared read
        // snapshot from a deep index copy.
        crate::perf::count::checkout_clone();
        Self {
            eavt: self.eavt.clone(),
            aevt: self.aevt.clone(),
            avet: self.avet.clone(),
            vaet: self.vaet.clone(),
        }
    }
}

impl Checkout {
    /// Apply one transaction's datoms (in TEAV log order) to the indexes.
    ///
    /// Metadata visibility is decided per transaction: the tx's own
    /// `db.index`/`db.constraint` datoms are folded on top of the current
    /// metadata *before* any data datom is applied (post-tx snapshot), so a
    /// transaction that declares `db.index.avet` on an attr and first uses
    /// it lands its data in AVET from that tx on. The same apply detects
    /// each touched attr's pre/post AVET-declaration transition and
    /// backfills on entry or purges on exit (ADR-0039).
    pub fn apply(&mut self, batch: &[Datom]) {
        assert!(
            batch.windows(2).all(|w| w[0] <= w[1]),
            "apply requires the batch in TEAV log order"
        );
        let meta = self.meta_snapshot(batch);
        self.apply_with(batch, &meta);
    }

    fn apply_with(&mut self, batch: &[Datom], meta: &MetaSnapshot) {
        // ADR-0039: AVET membership is a pointwise function of the post-tx
        // basis. Detect metadata transitions per touched attr before any
        // data datom applies: entering AVET backfills the attr's pre-tx
        // live datoms from AEVT; leaving purges its AVET entries.
        let touched_attrs: BTreeSet<uuid::Uuid> = batch
            .iter()
            .filter(|d| {
                d.attribute == crate::idents::DB_INDEX
                    || d.attribute == crate::idents::DB_CONSTRAINT
            })
            .map(|d| d.entity)
            .collect();
        for attr in touched_attrs {
            let pre = self.attr_meta(attr).avet;
            let post = meta.get(&attr).copied().unwrap_or_default().avet;
            if !pre && post {
                self.avet_backfill(attr);
            } else if pre && !post {
                self.avet_purge(attr);
            }
        }
        for d in batch {
            match d.op {
                Op::Assert => {
                    self.eavt.insert(EavtEntry(d.clone()));
                    self.aevt.insert(AevtEntry(d.clone()));
                    if meta.get(&d.attribute).copied().unwrap_or_default().avet {
                        self.avet.insert(AvetEntry(d.clone()));
                    }
                    // VAET is ref-value-driven: every 0-item box indexes (the
                    // ADR-0019 uuid-value convention, docs/database.md).
                    if d.value.is_ref() {
                        self.vaet.insert(VaetEntry(d.clone()));
                    }
                }
                Op::Retract => {
                    // Retraction removes every asserted entry with the same
                    // (entity, attribute, value) — regardless of which tx
                    // asserted it, and regardless of the attr's current
                    // membership policy (absence is a no-op, so ungated
                    // removal keeps stale entries from outliving a dropped
                    // declaration).
                    let (lo, hi) = tx_bounds(d);
                    remove_all(&mut self.eavt, EavtEntry(lo.clone()), EavtEntry(hi.clone()));
                    remove_all(&mut self.aevt, AevtEntry(lo.clone()), AevtEntry(hi.clone()));
                    remove_all(&mut self.avet, AvetEntry(lo.clone()), AvetEntry(hi.clone()));
                    remove_all(&mut self.vaet, VaetEntry(lo), VaetEntry(hi));
                }
            }
        }
    }

    /// Copy every pre-tx live datom on `attr` from AEVT into AVET.
    fn avet_backfill(&mut self, attr: uuid::Uuid) {
        let lo = AevtEntry(probe(
            uuid::Uuid::nil(),
            attr,
            least_value(),
            uuid::Uuid::nil(),
        ));
        let entries: Vec<Datom> = self
            .aevt
            .range(lo..)
            .take_while(|e| e.0.attribute == attr)
            .map(|e| e.0.clone())
            .collect();
        for d in entries {
            self.avet.insert(AvetEntry(d));
        }
    }

    /// Drop every AVET entry for `attr`.
    fn avet_purge(&mut self, attr: uuid::Uuid) {
        let lo = AvetEntry(probe(
            uuid::Uuid::nil(),
            attr,
            least_value(),
            uuid::Uuid::nil(),
        ));
        let victims: Vec<AvetEntry> = self
            .avet
            .range(lo..)
            .take_while(|e| e.0.attribute == attr)
            .cloned()
            .collect();
        for e in victims {
            self.avet.remove(&e);
        }
    }

    /// Post-tx `AttrMeta` for every attr this batch touches, computed from
    /// the checkout's own indexes with the batch's metadata datoms folded
    /// on top in order (the post-tx snapshot).
    fn meta_snapshot(&self, batch: &[Datom]) -> MetaSnapshot {
        let mut attrs: BTreeSet<uuid::Uuid> = batch.iter().map(|d| d.attribute).collect();
        attrs.extend(
            batch
                .iter()
                .filter(|d| {
                    d.attribute == crate::idents::DB_INDEX
                        || d.attribute == crate::idents::DB_CONSTRAINT
                })
                .map(|d| d.entity),
        );
        attrs
            .into_iter()
            .map(|attr| (attr, self.post_tx_meta(attr, batch)))
            .collect()
    }

    /// `attr`'s metadata after `batch` applies: current declared values,
    /// then the batch's own metadata datoms for `attr` folded in log order.
    fn post_tx_meta(&self, attr: uuid::Uuid, batch: &[Datom]) -> AttrMeta {
        let mut index_vals: BTreeSet<Value> = self
            .attr_values(attr, crate::idents::DB_INDEX)
            .into_iter()
            .collect();
        let mut constraint_vals: BTreeSet<Value> = self
            .attr_values(attr, crate::idents::DB_CONSTRAINT)
            .into_iter()
            .collect();
        for d in batch {
            if d.entity != attr {
                continue;
            }
            let set = if d.attribute == crate::idents::DB_INDEX {
                &mut index_vals
            } else if d.attribute == crate::idents::DB_CONSTRAINT {
                &mut constraint_vals
            } else {
                continue;
            };
            match d.op {
                Op::Assert => {
                    set.insert(d.value.clone());
                }
                Op::Retract => {
                    set.remove(&d.value);
                }
            }
        }
        attr_meta_from(&index_vals, &constraint_vals)
    }

    /// `attr`'s current metadata, read from this checkout's own indexes.
    fn attr_meta(&self, attr: uuid::Uuid) -> AttrMeta {
        let index_vals: BTreeSet<Value> = self
            .attr_values(attr, crate::idents::DB_INDEX)
            .into_iter()
            .collect();
        let constraint_vals: BTreeSet<Value> = self
            .attr_values(attr, crate::idents::DB_CONSTRAINT)
            .into_iter()
            .collect();
        attr_meta_from(&index_vals, &constraint_vals)
    }

    /// Verify `db.constraint.one` / `db.constraint.unique` for the stamped
    /// batch against the pre-tx basis (this checkout) and the batch itself,
    /// with constraint applicability evaluated post-tx — a transaction that
    /// declares a constraint and first uses it is checked (and can fail)
    /// under its own declaration.
    fn check_constraints(&self, batch: &[Datom], meta: &MetaSnapshot) -> Result<(), TxError> {
        assert!(
            batch.windows(2).all(|w| w[0] <= w[1]),
            "check_constraints requires the batch in TEAV log order"
        );
        self.check_constraint_one(batch, meta)?;
        self.check_constraint_unique(batch, meta)?;
        self.check_constraint_namespace(batch, meta)?;
        self.check_constraint_required(batch)?;
        self.check_attr_type(batch)?;
        Ok(())
    }

    /// `db.constraint.one` (ADR-0009, explicit retraction): the engine
    /// verifies, never infers.
    fn check_constraint_one(&self, batch: &[Datom], meta: &MetaSnapshot) -> Result<(), TxError> {
        let mut pairs: BTreeSet<(uuid::Uuid, uuid::Uuid)> = BTreeSet::new();
        for d in batch {
            pairs.insert((d.entity, d.attribute));
        }
        for (entity, attribute) in &pairs {
            if !meta.get(attribute).copied().unwrap_or_default().one {
                continue;
            }
            let pre: BTreeSet<Value> = self.attr_values(*entity, *attribute).into_iter().collect();
            let asserted: BTreeSet<Value> = batch
                .iter()
                .filter(|d| d.entity == *entity && d.attribute == *attribute && d.op == Op::Assert)
                .map(|d| d.value.clone())
                .collect();
            let retracted: BTreeSet<Value> = batch
                .iter()
                .filter(|d| d.entity == *entity && d.attribute == *attribute && d.op == Op::Retract)
                .map(|d| d.value.clone())
                .collect();
            // (a) every retract must match a value asserted in the pre-tx
            // basis — or the identical assert in this same tx (the
            // normalized same-EAV pair: the assert is the matching write).
            // A retract of a never-asserted value is rejected even though
            // post-tx state would look valid.
            for v in &retracted {
                if !pre.contains(v) && !asserted.contains(v) {
                    return Err(TxError::ConstraintViolation {
                        entity: *entity,
                        attribute: *attribute,
                        constraint: ConstraintKind::One,
                    });
                }
            }
            // (b) post-tx values on (entity, attr) number at most one —
            // computed by applying the batch in log order, which is what
            // makes the same-EAV pair net to absence rather than presence.
            let mut post = pre;
            for d in batch
                .iter()
                .filter(|d| d.entity == *entity && d.attribute == *attribute)
            {
                match d.op {
                    Op::Assert => {
                        post.insert(d.value.clone());
                    }
                    Op::Retract => {
                        post.remove(&d.value);
                    }
                }
            }
            if post.len() > 1 {
                return Err(TxError::ConstraintViolation {
                    entity: *entity,
                    attribute: *attribute,
                    constraint: ConstraintKind::One,
                });
            }
        }
        Ok(())
    }

    /// `db.constraint.unique`: lookup-before-commit via the checkout's AVET
    /// (unique implies AVET membership, so the lookup structure exists).
    fn check_constraint_unique(&self, batch: &[Datom], meta: &MetaSnapshot) -> Result<(), TxError> {
        // (attr, value) pairs this tx asserts on unique-constrained attrs
        let mut pairs: BTreeSet<(uuid::Uuid, Value)> = BTreeSet::new();
        for d in batch.iter().filter(|d| d.op == Op::Assert) {
            if meta.get(&d.attribute).copied().unwrap_or_default().unique {
                pairs.insert((d.attribute, d.value.clone()));
            }
        }
        for (attribute, value) in &pairs {
            // pre-tx claimants of (attr, value), through the planned
            // lookup. An already-AVET attr answers from AVET (complete by
            // ADR-0039's retro-indexing invariant); a declaration landing in
            // this same tx still has pre-tx metadata, so it plans AEVT+filter
            // and sees the pre-declaration holders.
            let mut post: BTreeSet<uuid::Uuid> = self
                .datoms(None, Some(*attribute), Some(value))
                .map(|d| d.entity)
                .collect();
            // …then the tx's own datoms for this (attr, value) fold on top
            // in log order: same-shape retracts free their entity, same-tx
            // claims count.
            for d in batch
                .iter()
                .filter(|d| d.attribute == *attribute && d.value == *value)
            {
                match d.op {
                    Op::Assert => {
                        post.insert(d.entity);
                    }
                    Op::Retract => {
                        post.remove(&d.entity);
                    }
                }
            }
            for d in batch
                .iter()
                .filter(|d| d.attribute == *attribute && d.value == *value && d.op == Op::Assert)
            {
                if post.iter().any(|e| *e != d.entity) {
                    return Err(TxError::ConstraintViolation {
                        entity: d.entity,
                        attribute: *attribute,
                        constraint: ConstraintKind::Unique,
                    });
                }
            }
        }
        Ok(())
    }

    /// `db.constraint.namespace` (ADR-0047 as amended by ADR-0306): every
    /// asserted dotted `db.ident` record's immediate parent must name an
    /// entity that is a namespace node — carries `db.schema(db.namespace())`
    /// — in the post-tx state. Only the immediate parent is checked: every
    /// dotted namespace node is itself subject to the same rule, so a present
    /// parent is evidence for its whole ancestor chain. Batch-local and
    /// order-independent (the post-tx view folds the whole batch on top of
    /// the basis); retraction is not gated.
    fn check_constraint_namespace(
        &self,
        batch: &[Datom],
        meta: &MetaSnapshot,
    ) -> Result<(), TxError> {
        let ident_attr = crate::idents::DB_IDENT;
        if !meta.get(&ident_attr).copied().unwrap_or_default().namespace {
            return Ok(());
        }
        let asserted: Vec<&Datom> = batch
            .iter()
            .filter(|d| {
                d.op == Op::Assert
                    && d.attribute == ident_attr
                    && d.value
                        .resolve_string()
                        .is_ok_and(|name| name.contains('.'))
            })
            .collect();
        if asserted.is_empty() {
            return Ok(());
        }
        // Post-tx name→entities for db.ident: basis live facts plus this
        // batch's asserts/retracts in log order.
        let mut by_name: BTreeMap<String, BTreeSet<uuid::Uuid>> = BTreeMap::new();
        for d in self.datoms(None, Some(ident_attr), None) {
            if let Ok(name) = d.value.resolve_string() {
                by_name
                    .entry(name.to_string())
                    .or_default()
                    .insert(d.entity);
            }
        }
        for d in batch.iter().filter(|d| d.attribute == ident_attr) {
            let Ok(name) = d.value.resolve_string() else {
                continue;
            };
            let set = by_name.entry(name.to_string()).or_default();
            match d.op {
                Op::Assert => {
                    set.insert(d.entity);
                }
                Op::Retract => {
                    set.remove(&d.entity);
                }
            }
        }
        let schema_box = Value::box_(crate::idents::DB_NAMESPACE, Vec::new());
        for d in asserted {
            let Ok(name) = d.value.resolve_string() else {
                continue;
            };
            let parent = name.rsplit_once('.').map(|(p, _)| p).unwrap_or(name);
            let ok = by_name.get(parent).is_some_and(|entities| {
                entities.iter().any(|entity| {
                    self.post_tx_values(*entity, crate::idents::DB_SCHEMA, batch)
                        .iter()
                        .any(|v| v == &schema_box)
                })
            });
            if !ok {
                return Err(TxError::ConstraintViolation {
                    entity: d.entity,
                    attribute: ident_attr,
                    constraint: ConstraintKind::Namespace,
                });
            }
        }
        Ok(())
    }

    /// `db.schema.attr_required`: every entity that is a post-tx member of
    /// a schema carries at least one post-tx value of every attr the schema
    /// (transitively, via `db.schema.extends`) marks required. Requiredness
    /// is evaluated post-tx — a transaction that declares the requirement
    /// and backfills the values in the same tx is checked against its own
    /// final state, and retracting a declaration frees the value in the
    /// same tx. Unlike the other checks it takes no `MetaSnapshot`:
    /// requiredness is per-schema, not a per-attr flag, so the check
    /// resolves schema state itself. Batch-local by default; a tx that
    /// adds, retracts, or reshapes requiredness (`db.schema.attr_required`)
    /// or membership propagation (`db.schema.extends`) also scans every
    /// current schema member, so a declaration that strands existing
    /// members fails at declaration time (the same completeness backstop
    /// as `check_constraint_unique`'s pre-declaration scan).
    fn check_constraint_required(&self, batch: &[Datom]) -> Result<(), TxError> {
        let mut entities: BTreeSet<uuid::Uuid> = batch.iter().map(|d| d.entity).collect();
        if batch.iter().any(|d| {
            d.attribute == crate::idents::DB_SCHEMA_ATTR_REQUIRED
                || d.attribute == crate::idents::DB_SCHEMA_EXTENDS
        }) {
            entities.extend(self.entities_with(crate::idents::DB_SCHEMA));
        }
        for entity in entities {
            // post-tx memberships; parameterized schema applications
            // (multi-item boxes) have no plain schema entity and are skipped
            let schemas: Vec<uuid::Uuid> = self
                .post_tx_values(entity, crate::idents::DB_SCHEMA, batch)
                .iter()
                .filter_map(|v| v.ref_id())
                .collect();
            if schemas.is_empty() {
                continue;
            }
            let mut required: BTreeSet<uuid::Uuid> = BTreeSet::new();
            for schema in schemas {
                required.extend(self.required_attrs(schema, batch));
            }
            for attr in required {
                if self.post_tx_values(entity, attr, batch).is_empty() {
                    return Err(TxError::ConstraintViolation {
                        entity,
                        attribute: attr,
                        constraint: ConstraintKind::Required,
                    });
                }
            }
        }
        Ok(())
    }

    /// The attrs `schema` requires post-tx: its own `db.schema.attr_required`
    /// refs plus, transitively, those of every schema reachable through
    /// `db.schema.extends` (documented transitive-membership semantics).
    /// Refs naming no existing attr entity stay in the set — required-but-
    /// unsatisfiable, so a typo'd declaration strands its members rather
    /// than silently weakening the check. Loop safety on cyclic extends
    /// graphs comes from the visited-set guard.
    fn required_attrs(&self, schema: uuid::Uuid, batch: &[Datom]) -> BTreeSet<uuid::Uuid> {
        let mut required = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut stack = vec![schema];
        while let Some(s) = stack.pop() {
            if !visited.insert(s) {
                continue;
            }
            for v in self.post_tx_values(s, crate::idents::DB_SCHEMA_ATTR_REQUIRED, batch) {
                if let Some(attr) = v.ref_id() {
                    required.insert(attr);
                }
            }
            for v in self.post_tx_values(s, crate::idents::DB_SCHEMA_EXTENDS, batch) {
                if let Some(parent) = v.ref_id() {
                    stack.push(parent);
                }
            }
        }
        required
    }

    /// `db.attr.type` enforcement (ADR-0295): every asserted datom on an
    /// attr whose post-tx declaration exists must conform to the declared
    /// type expression — the native mirror of the glossary's `type.check`
    /// walk, so the write path and the checker read one grammar and one
    /// schema graph. Like requiredness, the declaration gets a completeness
    /// backstop: a transaction that asserts or retracts a `db.attr.type`
    /// datom re-checks every current value of the affected attrs, so a
    /// declaration that strands nonconforming values fails at declaration
    /// time. Undeclared attrs stay unconstrained; retracts are never
    /// checked (a retraction loosens state, never violates it).
    fn check_attr_type(&self, batch: &[Datom]) -> Result<(), TxError> {
        for d in batch {
            if d.op != Op::Assert {
                continue;
            }
            let decls: Vec<Value> = self
                .post_tx_values(d.attribute, crate::idents::DB_ATTR_TYPE, batch)
                .into_iter()
                .collect();
            if decls.is_empty() {
                continue;
            }
            if !decls
                .iter()
                .any(|e| self.value_conforms(&d.value, e, batch))
            {
                return Err(TxError::ConstraintViolation {
                    entity: d.entity,
                    attribute: d.attribute,
                    constraint: ConstraintKind::Type,
                });
            }
        }
        if batch
            .iter()
            .any(|d| d.attribute == crate::idents::DB_ATTR_TYPE)
        {
            let touched: BTreeSet<uuid::Uuid> = batch
                .iter()
                .filter(|d| d.attribute == crate::idents::DB_ATTR_TYPE)
                .map(|d| d.entity)
                .collect();
            for attr in touched {
                let decls: Vec<Value> = self
                    .post_tx_values(attr, crate::idents::DB_ATTR_TYPE, batch)
                    .into_iter()
                    .collect();
                if decls.is_empty() {
                    continue; // the declaration is gone post-tx: unconstrained
                }
                let retracted: Vec<(uuid::Uuid, Value)> = batch
                    .iter()
                    .filter(|d| d.attribute == attr && d.op == Op::Retract)
                    .map(|d| (d.entity, d.value.clone()))
                    .collect();
                let mut current: Vec<(uuid::Uuid, Value)> = self
                    .datoms(None, Some(attr), None)
                    .map(|d| (d.entity, d.value.clone()))
                    .collect();
                for d in batch
                    .iter()
                    .filter(|d| d.attribute == attr && d.op == Op::Assert)
                {
                    current.push((d.entity, d.value.clone()));
                }
                current.retain(|(e, v)| !retracted.iter().any(|(re, rv)| re == e && rv == v));
                for (ent, v) in current {
                    if !decls.iter().any(|e| self.value_conforms(&v, e, batch)) {
                        return Err(TxError::ConstraintViolation {
                            entity: ent,
                            attribute: attr,
                            constraint: ConstraintKind::Type,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// Does `value` conform to the type expression `expr`? The native
    /// mirror of the closed grammar's `type.check` walk — the write path
    /// cannot call clauses, so the grammar reads here over the same data:
    /// a named alias dereferences before grammar matching (`db.type.alias`
    /// read post-tx, one zero-argument target, chains transitive, cycles
    /// fail); a 0-item expression is the grammar head or a schema ref
    /// (membership for entity values; membership plus the head's `db.shape`
    /// for box values, arity-overloaded — any declared shape may match,
    /// mirroring the checker's every-solution-is-success); a compound
    /// expression is the fixed-length list, `list.of`, `map.of`, or `union`
    /// constructor; anything else falls through to the schema-ref reading
    /// with the expression's slots ignored (the walker never binds them —
    /// the parameterized-schema reading). A ground non-box expression is no
    /// type expression at all and conforms nothing, matching `type.check`.
    fn value_conforms(&self, value: &Value, expr: &Value, batch: &[Datom]) -> bool {
        self.value_conforms_seen(value, expr, batch, &mut std::collections::HashSet::new())
    }

    fn value_conforms_seen(
        &self,
        value: &Value,
        expr: &Value,
        batch: &[Datom],
        seen: &mut std::collections::HashSet<uuid::Uuid>,
    ) -> bool {
        let ValueData::Box {
            id: head,
            items: eitems,
        } = &*expr.0
        else {
            return false;
        };
        // Alias resolution happens before grammar matching: an entity
        // carrying `db.type.alias` is an alias, its ref takes zero
        // arguments, exactly one target is read post-tx, and the visited
        // path set keeps a cycle (direct or through same-value members
        // such as a union arm) from looping — malformed and cyclic targets
        // fail closed. Value-descending constructors below seed a fresh
        // path set so finite recursive shapes (text.runs through a nested
        // text.link label) terminate.
        if let Some(alias_attr) = self.entity_named("db.type.alias", batch) {
            let targets = self.post_tx_values(*head, alias_attr, batch);
            if !targets.is_empty() {
                if targets.len() != 1 || !eitems.is_empty() {
                    return false;
                }
                let Some(target) = targets.iter().next() else {
                    return false;
                };
                if !seen.insert(*head) {
                    return false;
                }
                let conforms = self.value_conforms_seen(value, target, batch, seen);
                seen.remove(head);
                return conforms;
            }
        }
        if eitems.is_empty() {
            return match self.ident_name(*head, batch).as_deref() {
                Some("value") => true, // the top type: every value conforms
                // the type of a type expression: membership is the whole
                // check — the instances are the expression values themselves
                // (entity refs and constructor boxes), so no shape step
                Some("db.type") => match &*value.0 {
                    ValueData::Box { id, .. } => self.schema_reaches(*id, *head, batch),
                    _ => false,
                },
                Some("int") => value.type_name() == "int",
                Some("float") => value.type_name() == "float",
                Some("string") => value.type_name() == "string",
                Some("bytes") => value.type_name() == "bytes",
                Some("box") => value.type_name() == "box",
                // the bare structural list ref: any list value conforms
                // (the fixed-length form is the compound expression)
                Some("list") => {
                    matches!(&*value.0, ValueData::Box { id, .. } if *id == crate::idents::LIST)
                }
                Some("map") => matches!(&*value.0, ValueData::Map(_)),
                Some("predicate") => match &*value.0 {
                    // an inline predicate (a clause box) or a named one —
                    // an entity ref to a predicate-family member (the
                    // stored-query pattern: db.query.filter holds refs)
                    ValueData::Box { id, .. } if *id == crate::idents::CLAUSE => true,
                    ValueData::Box { id, items } if items.is_empty() => {
                        self.schema_reaches(*id, crate::idents::PREDICATE, batch)
                    }
                    _ => false,
                },
                _ => self.schema_ref_conforms(value, *head, batch),
            };
        }
        match self.ident_name(*head, batch).as_deref() {
            Some("list") => {
                let ValueData::Box { id, items } = &*value.0 else {
                    return false;
                };
                if *id != crate::idents::LIST || items.len() != eitems.len() {
                    return false;
                }
                items
                    .iter()
                    .zip(eitems.iter())
                    .all(|(v, e)| self.value_conforms(v, e, batch))
            }
            Some("list.of") if eitems.len() == 1 => {
                let ValueData::Box { id, items } = &*value.0 else {
                    return false;
                };
                if *id != crate::idents::LIST {
                    return false;
                }
                items
                    .iter()
                    .all(|v| self.value_conforms(v, &eitems[0], batch))
            }
            Some("map.of") if eitems.len() == 2 => {
                let ValueData::Map(m) = &*value.0 else {
                    return false;
                };
                m.iter().all(|(k, v)| {
                    self.value_conforms(k, &eitems[0], batch)
                        && v.as_ref()
                            .map_or(true, |vv| self.value_conforms(vv, &eitems[1], batch))
                })
            }
            Some("union") => eitems
                .iter()
                .any(|e| self.value_conforms_seen(value, e, batch, seen)),
            _ => self.schema_ref_conforms(value, *head, batch),
        }
    }

    /// The schema-ref case: an entity value conforms by the composed
    /// membership walk (identity, `db.schema`, `db.schema.extends`);
    /// a box value additionally by its head's declared `db.shape` —
    /// arity-exact against any one of the head's declared shapes (the
    /// arity-overload reading), the shape's expressions walked positionally.
    fn schema_ref_conforms(&self, value: &Value, schema: uuid::Uuid, batch: &[Datom]) -> bool {
        let ValueData::Box { id, items } = &*value.0 else {
            return false; // only boxes can be family members
        };
        if !self.schema_reaches(*id, schema, batch) {
            return false;
        }
        if items.is_empty() {
            return true; // an entity value: membership is the whole check
        }
        // Command-family box values conform by membership alone: a command
        // value is an invocation specification whose slot elision is the
        // applier's convention (ui.picker.command elides the leading subject
        // and the trailing payload; ui.picker.run checks the full arity and
        // throws the standard mismatch) — the shape contract is enforced
        // where the command is applied, not where it is stored.
        let command = self
            .entity_named("db.command", batch)
            .map(|c| self.schema_reaches(schema, c, batch))
            .unwrap_or(false);
        if command {
            return true;
        }
        let Some(shape_attr) = self.entity_named("db.shape", batch) else {
            return false; // no glossary, no shapes: nothing to conform to
        };
        let shapes = self.post_tx_values(*id, shape_attr, batch);
        if shapes.is_empty() {
            return false; // items but no declared shape: no positional contract
        }
        shapes.into_iter().any(|shape| {
            let ValueData::Box {
                id: shape_head,
                items: sexprs,
            } = &*shape.0
            else {
                return false;
            };
            if *shape_head != crate::idents::LIST {
                return false;
            }
            if items.len() != sexprs.len() {
                return false;
            }
            items
                .iter()
                .zip(sexprs.iter())
                .all(|(v, e)| self.value_conforms(v, e, batch))
        })
    }

    /// Does `entity` reach `schema` through the schema graph? The composed
    /// walk — `db.schema` and `db.schema.extends` edges at every step,
    /// cycle-safe — the same walk the glossary's `type.check.reaches` takes,
    /// so the write path and the checker read one graph (ADR-0294).
    fn schema_reaches(&self, start: uuid::Uuid, target: uuid::Uuid, batch: &[Datom]) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![start];
        while let Some(s) = stack.pop() {
            if s == target {
                return true;
            }
            if !seen.insert(s) {
                continue;
            }
            for attr in [crate::idents::DB_SCHEMA, crate::idents::DB_SCHEMA_EXTENDS] {
                for v in self.post_tx_values(s, attr, batch) {
                    if let Some(id) = v.ref_id() {
                        stack.push(id);
                    }
                }
            }
        }
        false
    }

    /// The `db.ident` name of `id`, if any — the grammar heads are glossary
    /// entities, so the checker reads their names instead of hardcoding
    /// uuids (the bare session resolves none, and undeclared data is
    /// unconstrained anyway).
    fn ident_name(&self, id: uuid::Uuid, batch: &[Datom]) -> Option<String> {
        // post-tx: the whole glossary load is one transaction, so a
        // declaration and the `db.ident` datoms naming its grammar heads
        // land in the same batch (ADR-0047(5))
        self.post_tx_values(id, crate::idents::DB_IDENT, batch)
            .into_iter()
            .next()
            .and_then(|v| match &*v.0 {
                ValueData::String(s) => Some(s.clone()),
                _ => None,
            })
    }

    /// The entity whose `db.ident` is `name`, if recorded — post-tx, for the
    /// same one-transaction reason as `ident_name`.
    fn entity_named(&self, name: &str, batch: &[Datom]) -> Option<uuid::Uuid> {
        let target = Value::string(name.to_string());
        let mut found = None;
        for d in self.datoms(None, Some(crate::idents::DB_IDENT), None) {
            if d.value == target {
                found = Some(d.entity);
            }
        }
        for d in batch
            .iter()
            .filter(|d| d.attribute == crate::idents::DB_IDENT)
        {
            if d.value == target && d.op == Op::Assert {
                found = Some(d.entity);
            }
        }
        found
    }

    /// Post-tx values of `attr` on `entity`: the pre-tx basis values folded
    /// with the batch's datoms for that (entity, attr) in log order.
    fn post_tx_values(
        &self,
        entity: uuid::Uuid,
        attr: uuid::Uuid,
        batch: &[Datom],
    ) -> BTreeSet<Value> {
        let mut vals: BTreeSet<Value> = self.attr_values(entity, attr).into_iter().collect();
        for d in batch
            .iter()
            .filter(|d| d.entity == entity && d.attribute == attr)
        {
            match d.op {
                Op::Assert => {
                    vals.insert(d.value.clone());
                }
                Op::Retract => {
                    vals.remove(&d.value);
                }
            }
        }
        vals
    }

    // reads

    /// Currently-asserted values of `attr` on `entity` (EAVT order,
    /// duplicates included). Delegates to the planned lookup's
    /// entity+attribute shape.
    pub fn attr_values(&self, entity: uuid::Uuid, attr: uuid::Uuid) -> Vec<Value> {
        self.datoms(Some(entity), Some(attr), None)
            .map(|d| d.value)
            .collect()
    }

    /// Entities with any currently-asserted datom on `attr` (AEVT). The
    /// lookup's attribute shape streams entities ascending with equal
    /// entities adjacent, so `dedup()` equals the old sort+dedup.
    pub fn entities_with(&self, attr: uuid::Uuid) -> Vec<uuid::Uuid> {
        let mut ents: Vec<uuid::Uuid> = self
            .datoms(None, Some(attr), None)
            .map(|d| d.entity)
            .collect();
        ents.dedup();
        ents
    }

    /// Entities whose `attr` currently equals `value`. Answers via AVET when
    /// the attr maintains it (opt-in `db.index.avet` or a `unique`
    /// constraint), falling back to an AEVT range + value filter otherwise —
    /// the planned lookup's exact dispatch, and today's exact branch. Both
    /// arms stream entities ascending with equal entities adjacent, so
    /// `dedup()` equals the old sort+dedup. Only currently-asserted facts
    /// are visible (a retracted fact is invisible to value-lookup
    /// consumers).
    pub fn entities_by_value(&self, attr: uuid::Uuid, value: &Value) -> Vec<uuid::Uuid> {
        let mut ents: Vec<uuid::Uuid> = self
            .datoms(None, Some(attr), Some(value))
            .map(|d| d.entity)
            .collect();
        ents.dedup();
        ents
    }

    /// The recorded attr ids: every entity carrying `db.schema(db.attr())` —
    /// the attr-pattern lowering's head table (ADR-0121). The marker entity
    /// is whatever `db.attr` resolves to in this checkout — the log's
    /// `db.ident` record when one is minted (the glossary pins
    /// `db.attr`'s id in source), the UUIDv5 derivation otherwise (the
    /// bare-session fallback, where no record exists and resolution
    /// derives). Callers snapshot this once per lowering (the REPL per
    /// buffer, the loader per file compile) and thread it through
    /// `lower::lower_with_attrs`; the loader unions the file's own
    /// declarations into the returned set (a load sees its declared attrs
    /// position-independently — its datoms are not yet in this basis).
    pub fn recorded_attr_ids(&self) -> std::collections::HashSet<uuid::Uuid> {
        let mut markers = self.entities_by_value(
            crate::idents::DB_IDENT,
            &Value::string("db.attr".to_string()),
        );
        if markers.is_empty() {
            markers.push(crate::idents::DB_ATTR);
        }
        let mut attrs = std::collections::HashSet::new();
        for marker in markers {
            attrs.extend(
                self.entities_by_value(crate::idents::DB_SCHEMA, &Value::box_(marker, Vec::new())),
            );
        }
        attrs
    }

    /// The planned datom-pattern lookup (ADR-0021's middle layer): one
    /// lookup implementation serving every engine-internal consumer, and the
    /// substrate under the future `db.datom` predicate. Solutions stream in the
    /// serving index's order, one per stored datom — retracted datoms
    /// absent, no dedup (a value asserted in two transactions with no
    /// intervening retract matches twice, adjacent: tx is the final key
    /// component in every projection; the convenience readers dedup at their
    /// layer). Slots are fully-ground-or-free (`None` = free); a
    /// partially-ground value term cannot drive a B-tree range, so the predicate
    /// layer plans it as a free value slot and unifies per solution — no
    /// unification happens here. A bound-but-unknown attribute is
    /// indistinguishable from an attr with no datoms: zero solutions, never
    /// an error (the predicate layer maps zero solutions to failure). A yielded
    /// `Datom` always has `op == Assert` and carries its asserting tx; the
    /// v1 pattern has no tx slot (ADR-0021: possible later extension).
    pub fn datoms<'s>(
        &'s self,
        entity: Option<uuid::Uuid>,
        attribute: Option<uuid::Uuid>,
        value: Option<&'s Value>,
    ) -> Box<dyn Iterator<Item = Datom> + 's> {
        match self.plan_datom(entity, attribute, value) {
            DatomPlan::EavtProbe => {
                let (e, a) = (entity.unwrap(), attribute.unwrap());
                let v = value.unwrap();
                let lo = EavtEntry(probe(e, a, v.clone(), uuid::Uuid::nil()));
                let hi = EavtEntry(probe(e, a, v.clone(), uuid::Uuid::max()));
                Box::new(self.eavt.range(lo..=hi).map(|en| en.0.clone()))
            }
            DatomPlan::EavtRange => {
                let e = entity.unwrap();
                let lo = EavtEntry(probe(
                    e,
                    attribute.unwrap_or(uuid::Uuid::nil()),
                    least_value(),
                    uuid::Uuid::nil(),
                ));
                Box::new(
                    self.eavt
                        .range(lo..)
                        .take_while(move |en| {
                            en.0.entity == e && attribute.map_or(true, |a| en.0.attribute == a)
                        })
                        .filter(move |en| value.map_or(true, |v| en.0.value == *v))
                        .map(|en| en.0.clone()),
                )
            }
            DatomPlan::Avet => {
                let a = attribute.unwrap();
                let v = value.unwrap();
                let lo = AvetEntry(probe(uuid::Uuid::nil(), a, v.clone(), uuid::Uuid::nil()));
                let hi = AvetEntry(probe(uuid::Uuid::max(), a, v.clone(), uuid::Uuid::max()));
                Box::new(self.avet.range(lo..=hi).map(|en| en.0.clone()))
            }
            // AevtFilter degenerates to AevtRange when the value is free:
            // one streaming body, the filter passing everything.
            DatomPlan::AevtFilter | DatomPlan::AevtRange => {
                let a = attribute.unwrap();
                let lo = AevtEntry(probe(
                    uuid::Uuid::nil(),
                    a,
                    least_value(),
                    uuid::Uuid::nil(),
                ));
                Box::new(
                    self.aevt
                        .range(lo..)
                        .take_while(move |en| en.0.attribute == a)
                        .filter(move |en| value.map_or(true, |v| en.0.value == *v))
                        .map(|en| en.0.clone()),
                )
            }
            DatomPlan::Scan => Box::new(
                self.eavt
                    .iter()
                    .filter(move |en| value.map_or(true, |v| en.0.value == *v))
                    .map(|en| en.0.clone()),
            ),
        }
    }

    /// Binding-shape dispatch for one datom pattern (private; `tests` assert
    /// on it).
    ///
    /// Recursion guard: only the (·,a,v) arm may consult `attr_meta` —
    /// `attr_meta` reads through `attr_values`, whose (e,a,·) shape plans to
    /// `EavtRange`, which never re-enters dispatch with (·,a,v). Keep it
    /// that way or dispatch recurses silently.
    fn plan_datom(
        &self,
        entity: Option<uuid::Uuid>,
        attribute: Option<uuid::Uuid>,
        value: Option<&Value>,
    ) -> DatomPlan {
        match (entity, attribute, value) {
            (Some(_), Some(_), Some(_)) => DatomPlan::EavtProbe,
            (None, Some(a), Some(_)) => {
                if self.attr_meta(a).avet {
                    DatomPlan::Avet
                } else {
                    DatomPlan::AevtFilter
                }
            }
            (Some(_), Some(_), None) => DatomPlan::EavtRange,
            (None, Some(_), None) => DatomPlan::AevtRange,
            (Some(_), None, _) => DatomPlan::EavtRange,
            (None, None, _) => DatomPlan::Scan,
        }
    }
}

/// Post-tx applicability from declared value sets. The known index kind is
/// `db.index.avet` (EAVT/AEVT are unconditional, VAET is ref-value-driven);
/// the known constraint values are `one`, `unique`, and `namespace`.
fn attr_meta_from(index_vals: &BTreeSet<Value>, constraint_vals: &BTreeSet<Value>) -> AttrMeta {
    let unique = constraint_vals.contains(&ref_value(crate::idents::DB_CONSTRAINT_UNIQUE));
    AttrMeta {
        avet: index_vals.contains(&ref_value(crate::idents::DB_INDEX_AVET)) || unique,
        one: constraint_vals.contains(&ref_value(crate::idents::DB_CONSTRAINT_ONE)),
        unique,
        namespace: constraint_vals.contains(&ref_value(crate::idents::DB_CONSTRAINT_NAMESPACE)),
    }
}

/// The transaction log, plus the thin delegations existing call sites read
/// through. The log is the complete, lossless source of truth (ADR-0008);
/// every index view is derived from it. When the session is durable, the
/// log has a twin: the append handle for the frame file, and every commit
/// writes its frame before the indexes see the batch (ADR-0050 — one
/// commit, one frame; durability-before-visibility).
#[derive(Debug)]
pub struct Db {
    /// The datom log, ordered TEAV by `Datom`'s `Ord`. Set semantics:
    /// identical datoms (same tx/entity/attribute/op/value) collapse, which
    /// is correct because applying a duplicate assert is idempotent (set
    /// insert) — a repeated assert in one tx is one datom. Same-EAV
    /// assert/retract pairs are *not* identical (op differs): both are kept,
    /// ordered assert-first by the op tiebreak, so replay nets the pair to
    /// absence exactly as incremental application does.
    log: BTreeSet<Datom>,
    /// Contractual commit order: the transaction ids in the order their
    /// commits landed (boot sequence first, then commit / frame order).
    /// `log` is a BTreeSet ordered by the tx UUID field, which is only
    /// approximate time order; replay, checkout materialization, as-of
    /// reads, and `db.tx.log` walk this vector instead (ADR-0206).
    order: Vec<uuid::Uuid>,
    /// The durable log's append handle, when the session is durable.
    /// `None` — the in-memory sessions the tests and the default REPL run —
    /// commits nowhere and behaves exactly as before.
    sink: Option<Box<dyn crate::storage::LogSink>>,
    /// The engine-side face table (ADR-0078 decision 3): per-instance
    /// derived faces, built lazily, invalidated per commit by the subtree
    /// rule. `RefCell` because the reconciler builds through a shared
    /// `&Machine` while the commit path holds `&mut self`.
    pub(crate) faces: std::cell::RefCell<crate::faces::FaceCache>,
}

impl Default for Db {
    /// A default database is a seeded database — never a seedless one.
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for Db {
    /// The full-value clone behind the ADR-0064 snapshot: the log clones
    /// wholesale; the sink clones through [`LogSink::clone_box`] (a fresh
    /// handle to the same substrate — the snapshot mechanism's only client
    /// clones in-memory machines, whose sink is `None`).
    fn clone(&self) -> Self {
        Db {
            log: self.log.clone(),
            order: self.order.clone(),
            sink: self.sink.as_ref().map(|s| s.clone_box()),
            // derived state rebuilds lazily from the log — a fresh cache,
            // not a copied one
            faces: std::cell::RefCell::default(),
        }
    }
}

impl Db {
    /// A fresh database seeded with the core idents: one `db.ident` datom
    /// per `crate::idents::ALL` entry (entity = the ident's id, value = the
    /// name string), plus the core schema graph — one `db.schema` /
    /// `db.schema.extends` datom per `SCHEMA_MEMBERSHIP_SEEDS` /
    /// `SCHEMA_EXTENDS_SEEDS` entry (entity refs, the edges the receiver
    /// heads' type-member matching walks — ADR-0034; the vocabulary is
    /// ADR-0016's standard error enum). Both batches transact through the
    /// normal path so they get a tx id and land in the log like any data.
    /// The genesis transactions carry no command datom (`None`) — absence
    /// is the conventional "no triggering command" marker (ADR-0049
    /// decision 3) — and boot tx ids (ADR-0050 decision 4): deterministic
    /// epoch-zero ids, sequence numbers 1 and 2, so a durable log's boot
    /// prefix is stable across boots and dev-mode playback (decision 6) is
    /// lossless by determinism.
    pub fn new() -> Self {
        Self::seeded(None)
    }

    /// A fresh, seeded database whose commits append to `sink` — the
    /// durable session's boot path. The sink is attached *before* seeding,
    /// so the boot transactions themselves land in the frame file (the
    /// correctness-mode reload replays them; no source needed).
    pub fn new_durable(sink: impl crate::storage::LogSink + 'static) -> Self {
        Self::seeded(Some(Box::new(sink)))
    }

    /// The unseeded log — the replay constructor's starting point: frames
    /// carry every transaction, boot seeds included, so replay begins from
    /// nothing (ADR-0048's cold-start criterion at the storage layer).
    fn empty() -> Self {
        Self {
            log: BTreeSet::new(),
            order: Vec::new(),
            sink: None,
            faces: std::cell::RefCell::default(),
        }
    }

    /// Shared seeding for [`Db::new`] / [`Db::new_durable`]: the two boot
    /// transactions through the ordinary commit path, stamped `Boot(1)`
    /// (core ident seed) and `Boot(2)` (core schema graph).
    fn seeded(sink: Option<Box<dyn crate::storage::LogSink>>) -> Self {
        let mut db = Self {
            log: BTreeSet::new(),
            order: Vec::new(),
            sink,
            faces: std::cell::RefCell::default(),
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
        db.boot_transact(&mut Checkout::default(), None, seeds, 1)
            .expect("core ident seeding is ground and constraint-clean");
        let schema_seeds: Vec<Datom> = crate::idents::SCHEMA_MEMBERSHIP_SEEDS
            .iter()
            .map(|(entity, schema)| Datom {
                entity: crate::idents::id(entity),
                attribute: crate::idents::DB_SCHEMA,
                op: Op::Assert,
                value: Value::box_(crate::idents::id(schema), Vec::new()),
                // overwritten by transact's tx stamping; kept for construction
                tx: uuid::Uuid::nil(),
            })
            .chain(
                crate::idents::SCHEMA_EXTENDS_SEEDS
                    .iter()
                    .map(|(entity, schema)| Datom {
                        entity: crate::idents::id(entity),
                        attribute: crate::idents::DB_SCHEMA_EXTENDS,
                        op: Op::Assert,
                        value: Value::box_(crate::idents::id(schema), Vec::new()),
                        tx: uuid::Uuid::nil(),
                    }),
            )
            .collect();
        db.boot_transact(&mut Checkout::default(), None, schema_seeds, 2)
            .expect("core schema seeding is ground and constraint-clean");
        db
    }

    /// Iterate the log in TEAV order.
    pub fn datoms(&self) -> impl Iterator<Item = &Datom> {
        self.log.iter()
    }

    /// The transaction ids in contractual commit order (ADR-0206).
    pub(crate) fn tx_order(&self) -> &[uuid::Uuid] {
        &self.order
    }

    /// True when `tx` is a transaction in this log.
    pub(crate) fn has_tx(&self, tx: uuid::Uuid) -> bool {
        self.order.iter().any(|t| *t == tx)
    }

    /// One transaction's recorded datoms in TEAV order, or `None` when the
    /// transaction is not in the log.
    pub(crate) fn tx_batch(&self, tx: uuid::Uuid) -> Option<Vec<Datom>> {
        if !self.has_tx(tx) {
            return None;
        }
        Some(self.log.iter().filter(|d| d.tx == tx).cloned().collect())
    }

    /// One transaction's effect (data) datoms: everything recorded in the
    /// transaction except transaction metadata (`db.tx.command`, `db.tx.at`
    /// on the transaction entity) — the state projection undo and history
    /// walk (ADR-0205/0206).
    pub(crate) fn tx_effect_datoms(&self, tx: uuid::Uuid) -> Option<Vec<Datom>> {
        let batch = self.tx_batch(tx)?;
        Some(batch.into_iter().filter(|d| !is_tx_metadata(d)).collect())
    }

    /// One transaction's stamped commit timestamp in unix milliseconds, or
    /// `None` when the tx or its `db.tx.at` datom is absent (legacy frames
    /// recorded before the stamp landed).
    pub(crate) fn tx_timestamp(&self, tx: uuid::Uuid) -> Option<i64> {
        let batch = self.tx_batch(tx)?;
        batch
            .iter()
            .rev()
            .find(|d| {
                d.op == Op::Assert && d.entity == tx && d.attribute == crate::idents::DB_TX_AT
            })
            .and_then(|d| d.value.resolve_int().ok())
    }

    /// The membership of one `(e, a, v)` triple at the state after `tx`:
    /// walks only the matching datoms in contractual order up to `tx`, so a
    /// bound as-of probe costs a log scan, not a checkout rebuild. `None`
    /// when `tx` is not in the log.
    pub(crate) fn live_at(
        &self,
        entity: uuid::Uuid,
        attribute: uuid::Uuid,
        value: &Value,
        tx: uuid::Uuid,
    ) -> Option<bool> {
        let pos: std::collections::HashMap<uuid::Uuid, usize> = self
            .order
            .iter()
            .enumerate()
            .map(|(i, t)| (*t, i))
            .collect();
        let target_pos = *pos.get(&tx)?;
        let mut hits: Vec<(usize, Op)> = self
            .log
            .iter()
            .filter(|d| d.entity == entity && d.attribute == attribute && d.value == *value)
            .filter_map(|d| {
                pos.get(&d.tx)
                    .filter(|&&p| p <= target_pos)
                    .map(|&p| (p, d.op))
            })
            .collect();
        hits.sort();
        Some(hits.last().is_some_and(|(_, op)| *op == Op::Assert))
    }

    /// Materialize the checkout as of `tx` (inclusive): replay the log in
    /// contractual commit order up to and including `tx`. `None` when `tx`
    /// is not in the log.
    pub(crate) fn checkout_at(&self, tx: uuid::Uuid) -> Option<Checkout> {
        let target_pos = self.order.iter().position(|t| *t == tx)?;
        let by_tx = self.batches_by_tx();
        let mut co = Checkout::default();
        for t in &self.order[..=target_pos] {
            if let Some(batch) = by_tx.get(t) {
                if !batch.is_empty() {
                    co.apply(batch);
                }
            }
        }
        Some(co)
    }

    /// Materialize the default checkout: the index view over the full log,
    /// replayed transaction by transaction (per-tx batches are contiguous
    /// in TEAV order) through `Checkout::apply` — the same
    /// metadata-snapshot path incremental commits take, so bootstrap
    /// transactions replay correctly. Accepted prototype constraint: replay
    /// order is tx-id order, which is causal only because
    /// `uuid::Uuid::now_v7()` is monotonic within a process (ADR-0007: id
    /// order is never causal order); a multi-writer future needs explicit
    /// commit ordering per ADR-0007/0008 — likely a `Vec` of per-tx batches
    /// preserving commit sequence.
    pub fn checkout(&self) -> Checkout {
        crate::perf::count::db_checkout();
        let mut co = Checkout::default();
        let by_tx = self.batches_by_tx();
        for tx in &self.order {
            if let Some(batch) = by_tx.get(tx) {
                if !batch.is_empty() {
                    co.apply(batch);
                }
            }
        }
        co
    }

    /// Group the log's datoms by transaction in TEAV order (the log is
    /// already sorted that way within a tx).
    fn batches_by_tx(&self) -> BTreeMap<uuid::Uuid, Vec<Datom>> {
        let mut by_tx: BTreeMap<uuid::Uuid, Vec<Datom>> = BTreeMap::new();
        for d in &self.log {
            by_tx.entry(d.tx).or_default().push(d.clone());
        }
        by_tx
    }

    /// Apply one transaction: validate, stamp with a fresh UUIDv7 tx id,
    /// record the triggering command, verify constraints, then — only if
    /// every check passes — apply to `checkout`'s indexes and append to the
    /// log as one indivisible step (log append and index application cannot
    /// succeed independently, and a rejected transaction writes nothing).
    ///
    /// The triggering command is a value (ADR-0049 decision 3 — the stamp
    /// `(tx, db.tx.command, command)` is one datom on the transaction
    /// entity; no command entity, no command id, the transaction id the
    /// handle). `None` records no command — the genesis exemption: boot and
    /// seed transactions carry no `db.tx.command` datom, absence being the
    /// conventional "no triggering command" marker (the nil-uuid convention
    /// retired with the id).
    ///
    /// `checkout` must be this log's default checkout (`Db::checkout`) in
    /// this slice: there is one basis, and constraint verification is
    /// path-relative to the basis the transaction commits to (ADR-0008).
    pub fn transact(
        &mut self,
        checkout: &mut Checkout,
        command: Option<Value>,
        datoms: Vec<Datom>,
    ) -> Result<TxId, TxError> {
        self.transact_stamped(checkout, command, None, datoms, TxStamp::Fresh)
    }

    /// Commit one transaction with optional group-token metadata
    /// (ADR-0265): the same path as [`Db::transact`], recording the ground
    /// group token beside the command stamp as `(tx, db.tx.group, token)`.
    pub fn transact_grouped(
        &mut self,
        checkout: &mut Checkout,
        command: Option<Value>,
        group: Option<Value>,
        datoms: Vec<Datom>,
    ) -> Result<TxId, TxError> {
        self.transact_stamped(checkout, command, group, datoms, TxStamp::Fresh)
    }

    /// A boot transaction (ADR-0050 decision 4): the ordinary commit path
    /// with a deterministic epoch-zero tx id carrying `seq`. Boot and seed
    /// transactions carry no command — `command` is `None` at every boot
    /// call site (the genesis exemption, ADR-0049 decision 3).
    pub fn boot_transact(
        &mut self,
        checkout: &mut Checkout,
        command: Option<Value>,
        datoms: Vec<Datom>,
        seq: u16,
    ) -> Result<TxId, TxError> {
        self.transact_stamped(checkout, command, None, datoms, TxStamp::Boot(seq))
    }

    /// Replay one frame (ADR-0050 decision 3): the logged tx id reused
    /// through the ordinary write path — ground check, constraint
    /// verification (the free integrity audit), index application, log
    /// append. The frame's batch arrives exactly as the original commit
    /// stamped it (TEAV-sorted, its `db.tx.command` datom included when it
    /// carried one), so a replay commit adds no command datom and records
    /// no new frame — the log is rebuilt, not re-written.
    pub fn replay_transact(
        &mut self,
        checkout: &mut Checkout,
        datoms: Vec<Datom>,
        tx: uuid::Uuid,
    ) -> Result<TxId, TxError> {
        self.transact_stamped(checkout, None, None, datoms, TxStamp::Replay(tx))
    }

    /// The one commit path. Validate, stamp with the stamp's tx id, record
    /// the triggering command, verify constraints, write the durable frame,
    /// then — only if every step passed — apply to `checkout`'s indexes and
    /// append to the log as one indivisible step (frame, log append and
    /// index application cannot succeed independently; a rejected
    /// transaction writes nothing).
    ///
    /// The triggering command is a value (ADR-0049 decision 3 — the stamp
    /// `(tx, db.tx.command, command)` is one datom on the transaction
    /// entity; no command entity, no command id, the transaction id the
    /// handle). `None` records no command — the genesis exemption: boot and
    /// seed transactions carry no `db.tx.command` datom, absence being the
    /// conventional "no triggering command" marker (the nil-uuid convention
    /// retired with the id). A replay passes `None` too: the frame's batch
    /// already carries its command datom.
    ///
    /// `checkout` must be this log's default checkout (`Db::checkout`) in
    /// this slice: there is one basis, and constraint verification is
    /// path-relative to the basis the transaction commits to (ADR-0008).
    pub(crate) fn transact_stamped(
        &mut self,
        checkout: &mut Checkout,
        command: Option<Value>,
        group: Option<Value>,
        datoms: Vec<Datom>,
        stamp: TxStamp,
    ) -> Result<TxId, TxError> {
        // ground-before-assert: reject id-less vars anywhere in a value
        for d in &datoms {
            if !d.value.ground() {
                return Err(TxError::NonGroundValue {
                    entity: d.entity,
                    attribute: d.attribute,
                });
            }
        }

        let replay = matches!(stamp, TxStamp::Replay(_));
        debug_assert!(
            !replay || (command.is_none() && group.is_none()),
            "a replay frame carries its own metadata datoms"
        );
        if let Some(g) = &group {
            if !g.ground() {
                return Err(TxError::NonGroundValue {
                    entity: uuid::Uuid::nil(),
                    attribute: crate::idents::DB_TX_GROUP,
                });
            }
        }
        let tx = match stamp {
            TxStamp::Fresh => crate::ids::now_v7(),
            TxStamp::Boot(seq) => boot_tx_id(seq),
            TxStamp::Replay(tx) => tx,
        };
        let mut stamped: Vec<Datom> = datoms
            .into_iter()
            .map(|mut d| {
                d.tx = tx;
                d
            })
            .collect();
        // the command that triggered the transaction is part of it — a
        // value stamped directly on the transaction entity (ADR-0049
        // decision 3); boot/seed transactions carry none (None — absence
        // is the marker)
        if let Some(command) = command {
            stamped.push(Datom {
                entity: tx,
                attribute: crate::idents::DB_TX_COMMAND,
                op: Op::Assert,
                value: command,
                tx,
            });
        }
        // Optional group token (ADR-0265): transaction metadata beside the
        // command stamp, excluded from the data-state projection like it.
        if let Some(group) = group {
            stamped.push(Datom {
                entity: tx,
                attribute: crate::idents::DB_TX_GROUP,
                op: Op::Assert,
                value: group,
                tx,
            });
        }
        // Stamped commit time (ADR-0206): a fresh commit records the wall
        // clock; boot transactions record the deterministic epoch zero
        // (matching their epoch-zero tx ids); a replay frame already carries
        // its own stamp and adds none.
        if !replay {
            let at_ms = match stamp {
                TxStamp::Fresh => crate::ids::now_ms() as i64,
                TxStamp::Boot(_) => 0,
                TxStamp::Replay(_) => unreachable!(),
            };
            stamped.push(Datom {
                entity: tx,
                attribute: crate::idents::DB_TX_AT,
                op: Op::Assert,
                value: Value::int(at_ms),
                tx,
            });
        }
        // Constraint checks and index application both see the batch in log
        // order (TEAV), not submission order — so replaying the log
        // reproduces the same checkout state by construction, including
        // same-EAV assert/retract pairs in one tx.
        stamped.sort();

        let meta = checkout.meta_snapshot(&stamped);
        checkout.check_constraints(&stamped, &meta)?;
        // Durability-before-visibility (ADR-0050 decision 3): the frame is
        // written and synced before the indexes see the batch, so a failed
        // write leaves memory unapplied — a non-commit. Replays record no
        // frame: the log is being rebuilt from the frames already written.
        if !replay {
            if let Some(sink) = &mut self.sink {
                sink.append(&crate::storage::Frame {
                    tx,
                    datoms: stamped.clone(),
                })
                .map_err(|e| TxError::Storage(e.to_string()))?;
            }
        }
        checkout.apply_with(&stamped, &meta);
        self.log.extend(stamped.iter().cloned());
        self.order.push(tx);
        // the face table's per-commit invalidation (ADR-0078 decision 3):
        // the same trigger the reconciler's resource-refresh rides, walked
        // over the committed batch against the post-commit checkout
        crate::faces::FaceCache::invalidate(checkout, &self.faces, &stamped);
        Ok(TxId(tx))
    }

    /// Attach the durable log's append handle. Every later commit appends
    /// its frame; the transactions already in memory are not re-recorded
    /// (a reload's replay attaches only after replaying).
    pub fn attach_sink(&mut self, sink: impl crate::storage::LogSink + 'static) {
        self.sink = Some(Box::new(sink));
    }

    /// Rebuild a database from frames (ADR-0050 decision 3): an empty log,
    /// then every frame through the ordinary write path in file order —
    /// commit order — with constraint verification re-run per frame (the
    /// free integrity audit: the checks passed at original commit, so a
    /// failure here names the log's damage instead of silently loading a
    /// lie). Frames carry the boot transactions, so no seeding: a loaded
    /// program runs from the log alone (the cold-start criterion).
    pub fn replay_frames(frames: &[crate::storage::Frame]) -> Result<Self, TxError> {
        let mut db = Self::empty();
        let mut checkout = Checkout::default();
        for frame in frames {
            db.replay_transact(&mut checkout, frame.datoms.clone(), frame.tx)?;
        }
        Ok(db)
    }

    // reads — thin delegations that materialize the default checkout; a
    // held `Checkout` answers without the replay

    /// Entities with any currently-asserted datom on `attr`.
    pub fn entities_with(&self, attr: uuid::Uuid) -> Vec<uuid::Uuid> {
        self.checkout().entities_with(attr)
    }

    /// Currently-asserted values of `attr` on `entity`.
    pub fn attr_values(&self, entity: uuid::Uuid, attr: uuid::Uuid) -> Vec<Value> {
        self.checkout().attr_values(entity, attr)
    }

    /// Entities whose `attr` currently equals `value`.
    pub fn entities_by_value(&self, attr: uuid::Uuid, value: &Value) -> Vec<uuid::Uuid> {
        self.checkout().entities_by_value(attr, value)
    }

    /// The recorded attr ids (see [`Checkout::recorded_attr_ids`]).
    pub fn recorded_attr_ids(&self) -> std::collections::HashSet<uuid::Uuid> {
        self.checkout().recorded_attr_ids()
    }

    /// Resolve a name to its id via the log's `db.ident` datoms (the
    /// name→id projection of the log; derived per call — a maintained
    /// cache waits for a measured need, per the doc's indexes-vs-caches
    /// line). A name retracted later resolves to nothing.
    pub fn ident_id(&self, name: &str) -> Option<uuid::Uuid> {
        let mut found = None;
        for d in &self.log {
            if d.attribute != crate::idents::DB_IDENT {
                continue;
            }
            let matches = d.value.resolve_string().map(|s| s == name).unwrap_or(false);
            if matches {
                match d.op {
                    Op::Assert => found = Some(d.entity),
                    Op::Retract => found = None,
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::idents::{DB_ATTR_TYPE, DB_CONSTRAINT, DB_IDENT};
    use crate::value::{Value, VarId};

    const A: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000a001");
    const E1: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000e001");
    const E2: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000e002");
    /// Attr with no index membership (AVET policy negative control).
    const PLAIN: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000a002");
    /// Attr declared `db.index(db.index.avet())`.
    const DECL: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000a003");
    /// Attr declared `db.constraint(db.constraint.unique())`.
    const UNIQ: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000a004");
    /// Attr for the same-tx metadata bootstrap test (AC.9).
    const BOOT: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000a005");
    /// Attr whose AVET membership is declared mid-workload in
    /// `indexes_match_log_scan`.
    const BWORK: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000b001");

    fn assert_d_on(entity: uuid::Uuid, attribute: uuid::Uuid, value: Value) -> Datom {
        Datom {
            entity,
            attribute,
            op: Op::Assert,
            value,
            tx: uuid::Uuid::nil(),
        }
    }

    fn retract_d_on(entity: uuid::Uuid, attribute: uuid::Uuid, value: Value) -> Datom {
        Datom {
            op: Op::Retract,
            ..assert_d_on(entity, attribute, value)
        }
    }

    fn assert_d(entity: uuid::Uuid, value: Value) -> Datom {
        assert_d_on(entity, A, value)
    }

    fn retract_d(entity: uuid::Uuid, value: Value) -> Datom {
        retract_d_on(entity, A, value)
    }

    /// Assert `(attr, db.index, ref(kind))` — the index-membership metadata
    /// datom. Metadata values are ref values: 0-item boxes tagged with the
    /// named ident (ADR-0019's uuid-value shape).
    fn declare_index(attr: uuid::Uuid, kind: uuid::Uuid) -> Datom {
        Datom {
            entity: attr,
            attribute: crate::idents::DB_INDEX,
            op: Op::Assert,
            value: ref_value(kind),
            tx: uuid::Uuid::nil(),
        }
    }

    fn retract_index(attr: uuid::Uuid, kind: uuid::Uuid) -> Datom {
        Datom {
            op: Op::Retract,
            ..declare_index(attr, kind)
        }
    }

    /// Assert `(attr, db.constraint, ref(kind))`.
    fn declare_constraint(attr: uuid::Uuid, kind: uuid::Uuid) -> Datom {
        Datom {
            entity: attr,
            attribute: crate::idents::DB_CONSTRAINT,
            op: Op::Assert,
            value: ref_value(kind),
            tx: uuid::Uuid::nil(),
        }
    }

    fn violation(entity: uuid::Uuid, attribute: uuid::Uuid, constraint: ConstraintKind) -> TxError {
        TxError::ConstraintViolation {
            entity,
            attribute,
            constraint,
        }
    }

    fn avet_has(co: &Checkout, attribute: uuid::Uuid, value: &Value, entity: uuid::Uuid) -> bool {
        co.avet
            .iter()
            .any(|e| e.0.attribute == attribute && e.0.value == *value && e.0.entity == entity)
    }

    fn vaet_has(co: &Checkout, value: &Value, entity: uuid::Uuid, attribute: uuid::Uuid) -> bool {
        co.vaet
            .iter()
            .any(|e| e.0.value == *value && e.0.entity == entity && e.0.attribute == attribute)
    }

    fn named_id(name: &str) -> uuid::Uuid {
        crate::idents::id(name)
    }

    fn ref_box(name: &str) -> Value {
        ref_value(named_id(name))
    }

    fn box_expr(name: &str, args: Vec<Value>) -> Value {
        Value::box_(named_id(name), args)
    }

    fn alias_attr_id() -> uuid::Uuid {
        named_id("db.type.alias")
    }

    fn alias_datom(alias: &str, target: Value) -> Datom {
        assert_d_on(named_id(alias), alias_attr_id(), target)
    }

    /// Seed the synthetic vocabulary names the alias/conformance tests read
    /// through `db.ident`, with every closed-grammar head a `db.type` member.
    fn seed_alias_vocab(db: &mut Db, co: &mut Checkout) {
        let names = [
            "db.type.alias",
            "db.type",
            "db.shape",
            "db.command",
            "ui.view.of",
            "db.create.type",
            "int",
            "float",
            "string",
            "bytes",
            "value",
            "box",
            "list",
            "map",
            "predicate",
            "list.of",
            "map.of",
            "union",
            "thing",
            "ghost",
            "alias_a",
            "alias_b",
            "alias_c",
            "alias_d",
            "alias_e",
            "alias_f",
            "alias_g",
            "alias_m",
            "alias_bad",
            "alias_nonmember",
        ];
        let mut datoms: Vec<Datom> = names
            .iter()
            .map(|name| assert_d_on(named_id(name), DB_IDENT, Value::string((*name).to_string())))
            .collect();
        for head in [
            "int",
            "float",
            "string",
            "bytes",
            "value",
            "box",
            "list",
            "map",
            "predicate",
            "list.of",
            "map.of",
            "union",
        ] {
            datoms.push(assert_d_on(
                named_id(head),
                crate::idents::DB_SCHEMA,
                ref_box("db.type"),
            ));
        }
        db.transact(co, None, datoms).unwrap();
    }

    /// Define a `db.type.alias` entity and stamp its `db.type` membership.
    fn define_alias(db: &mut Db, co: &mut Checkout, alias: &str, target: Value) {
        db.transact(
            co,
            None,
            vec![
                assert_d_on(
                    named_id(alias),
                    crate::idents::DB_SCHEMA,
                    ref_box("db.type"),
                ),
                alias_datom(alias, target),
            ],
        )
        .unwrap();
    }

    /// The planned lookup's (entity, attribute, value) triples as a set —
    /// for set-comparison against a hand-written scan.
    fn lookup_set(
        co: &Checkout,
        e: Option<uuid::Uuid>,
        a: Option<uuid::Uuid>,
        v: Option<&Value>,
    ) -> BTreeSet<(uuid::Uuid, uuid::Uuid, Value)> {
        co.datoms(e, a, v)
            .map(|d| (d.entity, d.attribute, d.value))
            .collect()
    }

    /// The oracle: a hand-written filtered full-EAVT scan, as a set.
    fn scan_set(
        co: &Checkout,
        keep: impl Fn(&EavtEntry) -> bool,
    ) -> BTreeSet<(uuid::Uuid, uuid::Uuid, Value)> {
        co.eavt
            .iter()
            .filter(|en| keep(en))
            .map(|en| (en.0.entity, en.0.attribute, en.0.value.clone()))
            .collect()
    }

    #[test]
    fn transaction_stamping() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // The command is a value (ADR-0049 decision 3): the generic write
        // stamps its triple list verbatim; here two distinguishable values
        // stand in for the two vocabularies.
        let cmd1 = Value::list(vec![Value::int(1), Value::string("one".into())]);
        let cmd2 = Value::string("the second intent".into());
        let tx1 = db
            .transact(
                &mut co,
                Some(cmd1.clone()),
                vec![assert_d(E1, Value::int(1))],
            )
            .unwrap();
        let tx2 = db
            .transact(
                &mut co,
                Some(cmd2.clone()),
                vec![assert_d(E2, Value::int(2))],
            )
            .unwrap();
        // UUIDv7 monotonicity within a process
        assert!(tx2.0 > tx1.0);
        // every datom in the second batch carries the tx id; the command
        // datom is recorded with it (the genesis transactions carry none —
        // checked in seeds_carry_a_genesis_tx)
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
        // each command value round-trips through its transaction's stamp
        let stamp_of = |tx: uuid::Uuid, log: &[&Datom]| -> Value {
            log.iter()
                .find(|d| d.attribute == crate::idents::DB_TX_COMMAND && d.entity == tx)
                .unwrap()
                .value
                .clone()
        };
        assert_eq!(stamp_of(tx1.0, &log), cmd1);
        assert_eq!(stamp_of(tx2.0, &log), cmd2);
    }

    #[test]
    fn rejects_non_ground() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // id-less var at top level
        let err = db
            .transact(&mut co, None, vec![assert_d(E1, Value::var("x".into()))])
            .unwrap_err();
        assert_eq!(
            err,
            TxError::NonGroundValue {
                entity: E1,
                attribute: A
            }
        );
        // failed transactions write nothing: log and checkout untouched
        let log_len = db.datoms().count();
        let co_before = co.clone();
        // id-less var nested in a list box
        let nested = Value::list(vec![Value::int(1), Value::var("y".into())]);
        assert!(
            db.transact(&mut co, None, vec![assert_d(E1, nested)])
                .is_err()
        );
        assert_eq!(db.datoms().count(), log_len);
        assert_eq!(co, co_before);
        assert_eq!(db.checkout(), co_before);
        // id-carrying var references are ground and pass, round-trip unchanged
        let v = Value::var_trail("x".into(), VarId::fresh());
        db.transact(&mut co, None, vec![assert_d(E1, v.clone())])
            .unwrap();
        assert_eq!(co.attr_values(E1, A), vec![v]);
        // nothing was written by the failed transactions
        assert_eq!(co.entities_with(A), vec![E1]);
    }

    #[test]
    fn same_tx_retract_then_assert_applies_in_log_order() {
        // Application order is log order (TEAV: value first, then the
        // Assert < Retract op tiebreak), so a log replay and live
        // application agree by construction: same-EAV assert/retract pairs
        // in one tx normalize to assert-then-retract, leaving the fact
        // absent either way.
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![retract_d(E1, Value::int(42)), assert_d(E1, Value::int(42))],
        )
        .unwrap();
        assert!(co.attr_values(E1, A).is_empty());
        // and the mirror case agrees
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![assert_d(E1, Value::int(42)), retract_d(E1, Value::int(42))],
        )
        .unwrap();
        assert!(co.attr_values(E1, A).is_empty());
    }

    #[test]
    fn retract_roundtrip() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(&mut co, None, vec![assert_d(E1, Value::int(42))])
            .unwrap();
        assert_eq!(co.attr_values(E1, A), vec![Value::int(42)]);
        assert_eq!(co.entities_by_value(A, &Value::int(42)), vec![E1]);

        db.transact(&mut co, None, vec![retract_d(E1, Value::int(42))])
            .unwrap();
        assert!(co.attr_values(E1, A).is_empty());
        assert!(co.entities_with(A).is_empty());
        // value lookup agrees with what a log scan gives: nothing
        assert_eq!(
            co.entities_by_value(A, &Value::int(42)),
            Vec::<uuid::Uuid>::new()
        );

        // re-assert restores
        db.transact(&mut co, None, vec![assert_d(E1, Value::int(42))])
            .unwrap();
        assert_eq!(co.attr_values(E1, A), vec![Value::int(42)]);
    }

    #[test]
    fn cardinality_many() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![
                assert_d(E1, Value::int(1)),
                assert_d(E1, Value::int(2)),
                assert_d(E2, Value::int(3)),
            ],
        )
        .unwrap();
        let mut got: Vec<i64> = co
            .attr_values(E1, A)
            .into_iter()
            .filter_map(|v| v.resolve_int().ok())
            .collect();
        got.sort();
        assert_eq!(got, vec![1, 2]);
        let mut ents = co.entities_with(A);
        ents.sort();
        assert_eq!(ents, vec![E1, E2]);
    }

    #[test]
    fn indexes_match_log_scan() {
        let mut db = Db::new();
        let mut co = db.checkout();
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
        for i in 0..40 {
            let batch: Vec<Datom> = if i == 20 {
                // mid-stream declaration: AVET membership on BWORK begins
                // with this tx, and ADR-0039 backfills the earlier BWORK
                // datoms into AVET
                let r = vec![declare_index(BWORK, crate::idents::DB_INDEX_AVET)];
                r
            } else {
                let n = (rand() % 6) as usize;
                (0..n)
                    .map(|_| {
                        let e = ents[(rand() % 3) as usize];
                        let a = if rand() % 2 == 0 { A } else { BWORK };
                        let v = match rand() % 4 {
                            0 => Value::int((rand() % 8) as i64),
                            1 => Value::string(format!("s{}", rand() % 4)),
                            // ref value (0-item box) → VAET
                            2 => ref_value(uuid::Uuid::from_u128(rand() as u128)),
                            // non-empty box → not a ref
                            _ => Value::list(vec![Value::int((rand() % 3) as i64)]),
                        };
                        if rand() % 4 == 0 {
                            retract_d_on(e, a, v)
                        } else {
                            assert_d_on(e, a, v)
                        }
                    })
                    .collect()
            };
            expected_datoms.extend(batch.iter().cloned());
            let tx = db.transact(&mut co, None, batch).unwrap();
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
        // as are the genesis seeds — the db.ident name datoms and the core
        // schema-graph edges (db.schema / db.schema.extends); the random
        // batches use only the A / BWORK attrs
        log.retain(|d| {
            d.attribute != crate::idents::DB_TX_COMMAND
                && d.attribute != crate::idents::DB_TX_AT
                && d.attribute != crate::idents::DB_IDENT
                && d.attribute != crate::idents::DB_SCHEMA
                && d.attribute != crate::idents::DB_SCHEMA_EXTENDS
        });
        assert_eq!(proj(&log), proj(&expected_datoms));

        // all four checkout projections agree with an independent fold of
        // the log: per-tx batches in TEAV order, post-tx metadata snapshot
        // per batch, AVET backfilled/purged on metadata transitions, asserts
        // inserted under that batch's policy, retracts removing every
        // matching entry
        let oracle = fold_log_oracle(db.datoms());
        assert_eq!(checkout_tuples(&co), oracle);
        // and per-transaction replay reproduces the incremental checkout
        // exactly
        assert_eq!(co, db.checkout());
    }

    /// The four projections as plain tuples, for comparison against the
    /// independent log fold. Each projection keeps its own key shape: EAVT
    /// and AEVT lead with two uuids (position-dependent meaning), AVET
    /// carries the value second, VAET first.
    type EavtAevtTuples = BTreeSet<(uuid::Uuid, uuid::Uuid, Value, uuid::Uuid)>;
    type AvetTuples = BTreeSet<(uuid::Uuid, Value, uuid::Uuid, uuid::Uuid)>;
    type VaetTuples = BTreeSet<(Value, uuid::Uuid, uuid::Uuid, uuid::Uuid)>;

    fn checkout_tuples(co: &Checkout) -> (EavtAevtTuples, EavtAevtTuples, AvetTuples, VaetTuples) {
        (
            co.eavt
                .iter()
                .map(|e| (e.0.entity, e.0.attribute, e.0.value.clone(), e.0.tx))
                .collect(),
            co.aevt
                .iter()
                .map(|e| (e.0.attribute, e.0.entity, e.0.value.clone(), e.0.tx))
                .collect(),
            co.avet
                .iter()
                .map(|e| (e.0.attribute, e.0.value.clone(), e.0.entity, e.0.tx))
                .collect(),
            co.vaet
                .iter()
                .map(|e| (e.0.value.clone(), e.0.entity, e.0.attribute, e.0.tx))
                .collect(),
        )
    }

    /// An independent re-derivation of the four projections from the log:
    /// group datoms by tx (contiguous in TEAV order), snapshot the tx's
    /// final index/constraint metadata, backfill/purge AVET on declaration
    /// transitions (ADR-0039), then fold the batch — asserts inserted under
    /// that tx's policy, retracts removing every matching entry regardless
    /// of asserting tx. Written against plain tuples so a drift between
    /// `Checkout` and the log's truth cannot hide.
    fn fold_log_oracle<'a>(
        datoms: impl Iterator<Item = &'a Datom>,
    ) -> (EavtAevtTuples, EavtAevtTuples, AvetTuples, VaetTuples) {
        let (mut eavt, mut aevt, mut avet, mut vaet) = (
            EavtAevtTuples::new(),
            EavtAevtTuples::new(),
            AvetTuples::new(),
            VaetTuples::new(),
        );
        let mut index_decls: BTreeSet<(uuid::Uuid, Value)> = BTreeSet::new();
        let mut constraint_decls: BTreeSet<(uuid::Uuid, Value)> = BTreeSet::new();

        fn fold_batch(
            batch: &[Datom],
            eavt: &mut EavtAevtTuples,
            aevt: &mut EavtAevtTuples,
            avet: &mut AvetTuples,
            vaet: &mut VaetTuples,
            index_decls: &mut BTreeSet<(uuid::Uuid, Value)>,
            constraint_decls: &mut BTreeSet<(uuid::Uuid, Value)>,
        ) {
            use crate::idents::{DB_CONSTRAINT, DB_CONSTRAINT_UNIQUE, DB_INDEX, DB_INDEX_AVET};
            let metadata_attrs: BTreeSet<uuid::Uuid> = batch
                .iter()
                .filter(|d| d.attribute == DB_INDEX || d.attribute == DB_CONSTRAINT)
                .map(|d| d.entity)
                .collect();
            let pre: BTreeMap<uuid::Uuid, bool> = metadata_attrs
                .iter()
                .map(|a| {
                    (
                        *a,
                        index_decls.contains(&(*a, ref_value(DB_INDEX_AVET)))
                            || constraint_decls.contains(&(*a, ref_value(DB_CONSTRAINT_UNIQUE))),
                    )
                })
                .collect();
            // post-tx metadata snapshot: the tx's own metadata datoms fold
            // on top of the running declarations before any data datom
            for d in batch {
                let decls = if d.attribute == DB_INDEX {
                    &mut *index_decls
                } else if d.attribute == DB_CONSTRAINT {
                    &mut *constraint_decls
                } else {
                    continue;
                };
                match d.op {
                    Op::Assert => {
                        decls.insert((d.entity, d.value.clone()));
                    }
                    Op::Retract => {
                        decls.remove(&(d.entity, d.value.clone()));
                    }
                }
            }
            let avet_on = |a: uuid::Uuid| {
                index_decls.contains(&(a, ref_value(DB_INDEX_AVET)))
                    || constraint_decls.contains(&(a, ref_value(DB_CONSTRAINT_UNIQUE)))
            };
            // ADR-0039: backfill on false->true, purge on true->false.
            for (a, was) in &pre {
                let now = avet_on(*a);
                if !*was && now {
                    let backfill: Vec<_> = aevt
                        .iter()
                        .filter(|(aa, _, _, _)| *aa == *a)
                        .map(|(aa, e, v, tx)| (*aa, v.clone(), *e, *tx))
                        .collect();
                    avet.extend(backfill);
                } else if *was && !now {
                    avet.retain(|(aa, _, _, _)| *aa != *a);
                }
            }
            for d in batch {
                match d.op {
                    Op::Assert => {
                        eavt.insert((d.entity, d.attribute, d.value.clone(), d.tx));
                        aevt.insert((d.attribute, d.entity, d.value.clone(), d.tx));
                        if avet_on(d.attribute) {
                            avet.insert((d.attribute, d.value.clone(), d.entity, d.tx));
                        }
                        if d.value.is_ref() {
                            vaet.insert((d.value.clone(), d.entity, d.attribute, d.tx));
                        }
                    }
                    Op::Retract => {
                        // remove every entry with the retracted (e, a, v)
                        let (pe, pa, pv) = (d.entity, d.attribute, d.value.clone());
                        eavt.retain(|(e, a, v, _)| !(*e == pe && *a == pa && *v == pv));
                        aevt.retain(|(a, e, v, _)| !(*e == pe && *a == pa && *v == pv));
                        avet.retain(|(a, v, e, _)| !(*e == pe && *a == pa && *v == pv));
                        vaet.retain(|(v, e, a, _)| !(*e == pe && *a == pa && *v == pv));
                    }
                }
            }
        }

        let mut batch: Vec<Datom> = Vec::new();
        let mut cur_tx: Option<uuid::Uuid> = None;
        for d in datoms {
            if cur_tx == Some(d.tx) {
                batch.push(d.clone());
            } else {
                if !batch.is_empty() {
                    fold_batch(
                        &batch,
                        &mut eavt,
                        &mut aevt,
                        &mut avet,
                        &mut vaet,
                        &mut index_decls,
                        &mut constraint_decls,
                    );
                    batch.clear();
                }
                batch.push(d.clone());
                cur_tx = Some(d.tx);
            }
        }
        if !batch.is_empty() {
            fold_batch(
                &batch,
                &mut eavt,
                &mut aevt,
                &mut avet,
                &mut vaet,
                &mut index_decls,
                &mut constraint_decls,
            );
        }
        (eavt, aevt, avet, vaet)
    }

    #[test]
    fn log_replay_matches_incremental_apply() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // tx1: bootstrap — declare AVET on BOOT and first-use it in the
        // same tx
        db.transact(
            &mut co,
            None,
            vec![
                declare_index(BOOT, crate::idents::DB_INDEX_AVET),
                assert_d_on(E1, BOOT, Value::int(1)),
                assert_d_on(E2, BOOT, Value::int(2)),
            ],
        )
        .unwrap();
        // tx2: same-EAV pair normalizes to absence
        db.transact(
            &mut co,
            None,
            vec![
                retract_d_on(E1, BOOT, Value::int(1)),
                assert_d_on(E1, BOOT, Value::int(1)),
            ],
        )
        .unwrap();
        // tx3: replace a value under maintained AVET
        db.transact(
            &mut co,
            None,
            vec![
                retract_d_on(E2, BOOT, Value::int(2)),
                assert_d_on(E2, BOOT, Value::int(3)),
            ],
        )
        .unwrap();
        // tx4: drop the declaration and retract E1's data in the same tx;
        // the exit transition purges the attr's AVET entries (including the
        // backfilled ones), which replay must reproduce
        db.transact(
            &mut co,
            None,
            vec![
                retract_index(BOOT, crate::idents::DB_INDEX_AVET),
                retract_d_on(E1, BOOT, Value::int(1)),
                assert_d_on(E2, BOOT, Value::int(4)),
            ],
        )
        .unwrap();
        assert!(!avet_has(&co, BOOT, &Value::int(1), E1));
        assert!(!avet_has(&co, BOOT, &Value::int(2), E2));
        assert!(!avet_has(&co, BOOT, &Value::int(3), E2));
        assert!(!avet_has(&co, BOOT, &Value::int(4), E2));
        let datoms: Vec<&Datom> = db.datoms().collect();
        assert!(datoms.windows(2).all(|w| w[0].tx <= w[1].tx));
        // full-log replay produces the identical checkout state
        assert_eq!(co, db.checkout());
    }

    #[test]
    fn avet_vaet_membership_policy() {
        let mut db = Db::new();
        let mut co = db.checkout();
        let r = ref_value(E2);
        db.transact(
            &mut co,
            None,
            vec![
                declare_index(DECL, crate::idents::DB_INDEX_AVET),
                declare_constraint(UNIQ, crate::idents::DB_CONSTRAINT_UNIQUE),
                assert_d_on(E1, PLAIN, Value::int(1)),
                assert_d_on(E1, DECL, Value::int(1)),
                assert_d_on(E1, UNIQ, Value::int(1)),
                // ref values (0-item boxes)
                assert_d_on(E1, PLAIN, r.clone()),
                assert_d_on(E1, DECL, r.clone()),
                // non-ref compound and primitive values on the unindexed attr
                assert_d_on(E1, PLAIN, Value::list(vec![Value::int(1)])),
                assert_d_on(E1, PLAIN, Value::string("x".into())),
            ],
        )
        .unwrap();

        // AVET populated only for attrs with AVET membership or a unique
        // constraint
        assert!(avet_has(&co, DECL, &Value::int(1), E1));
        assert!(avet_has(&co, DECL, &r, E1));
        assert!(avet_has(&co, UNIQ, &Value::int(1), E1));
        assert!(!avet_has(&co, PLAIN, &Value::int(1), E1));
        assert!(!avet_has(&co, PLAIN, &r, E1));
        assert!(!avet_has(&co, PLAIN, &Value::string("x".into()), E1));
        // VAET only for ref values — on any attr
        assert!(vaet_has(&co, &r, E1, PLAIN));
        assert!(vaet_has(&co, &r, E1, DECL));
        assert!(!vaet_has(&co, &Value::int(1), E1, PLAIN));
        assert!(!vaet_has(&co, &Value::string("x".into()), E1, PLAIN));
        assert!(!vaet_has(&co, &Value::list(vec![Value::int(1)]), E1, PLAIN));
        // metadata datoms are data too: their ref values land in VAET (the
        // db.index attr itself has no AVET membership)
        assert!(vaet_has(
            &co,
            &ref_value(crate::idents::DB_INDEX_AVET),
            DECL,
            crate::idents::DB_INDEX
        ));
        // reads agree either way
        assert_eq!(co.entities_by_value(DECL, &Value::int(1)), vec![E1]);
        assert_eq!(co.entities_by_value(UNIQ, &Value::int(1)), vec![E1]);
        assert_eq!(co.entities_by_value(PLAIN, &Value::int(1)), vec![E1]);
        assert!(
            co.entities_by_value(PLAIN, &Value::string("x".into()))
                .contains(&E1)
        );
    }

    #[test]
    fn constraint_one_requires_explicit_retraction() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![declare_constraint(A, crate::idents::DB_CONSTRAINT_ONE)],
        )
        .unwrap();
        // first value on the entity: fine
        db.transact(&mut co, None, vec![assert_d(E1, Value::int(1))])
            .unwrap();
        // a second value without carrying the retract: rejected
        let err = db
            .transact(&mut co, None, vec![assert_d(E1, Value::int(2))])
            .unwrap_err();
        assert_eq!(err, violation(E1, A, ConstraintKind::One));
        // atomicity: the rejection wrote nothing
        assert_eq!(co.attr_values(E1, A), vec![Value::int(1)]);
        // carrying the correct retract succeeds
        db.transact(
            &mut co,
            None,
            vec![retract_d(E1, Value::int(1)), assert_d(E1, Value::int(2))],
        )
        .unwrap();
        assert_eq!(co.attr_values(E1, A), vec![Value::int(2)]);
        // the same-EAV assert+retract pair is exempt from the
        // matching-retract rule (the assert is the matching write) and nets
        // to absence
        db.transact(
            &mut co,
            None,
            vec![assert_d(E1, Value::int(9)), retract_d(E1, Value::int(9))],
        )
        .unwrap();
        assert_eq!(co.attr_values(E1, A), vec![Value::int(2)]);
        // cardinality one is per (entity, attr): another entity carries its
        // own value
        db.transact(&mut co, None, vec![assert_d(E2, Value::int(7))])
            .unwrap();
        assert_eq!(co.attr_values(E2, A), vec![Value::int(7)]);
    }

    #[test]
    fn constraint_one_rejects_mismatched_retract() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![declare_constraint(A, crate::idents::DB_CONSTRAINT_ONE)],
        )
        .unwrap();
        db.transact(&mut co, None, vec![assert_d(E1, Value::int(1))])
            .unwrap();
        let log_len = db.datoms().count();
        let co_before = co.clone();
        // a retract of a never-asserted value: post-tx state would look
        // valid (the retract is a no-op), but ADR-0009 verification rejects
        // the mismatched retraction
        let err = db
            .transact(&mut co, None, vec![retract_d(E1, Value::int(99))])
            .unwrap_err();
        assert_eq!(err, violation(E1, A, ConstraintKind::One));
        // atomicity: log and checkout untouched
        assert_eq!(db.datoms().count(), log_len);
        assert_eq!(co, co_before);
        assert_eq!(db.checkout(), co_before);
    }

    #[test]
    fn constraint_unique_rejects_collision() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![declare_constraint(
                UNIQ,
                crate::idents::DB_CONSTRAINT_UNIQUE,
            )],
        )
        .unwrap();
        db.transact(&mut co, None, vec![assert_d_on(E1, UNIQ, Value::int(1))])
            .unwrap();
        let log_len = db.datoms().count();
        let co_before = co.clone();
        // a collision from another entity: rejected
        let err = db
            .transact(&mut co, None, vec![assert_d_on(E2, UNIQ, Value::int(1))])
            .unwrap_err();
        assert_eq!(err, violation(E2, UNIQ, ConstraintKind::Unique));
        assert_eq!(db.datoms().count(), log_len);
        assert_eq!(co, co_before);
        // distinct values succeed
        db.transact(&mut co, None, vec![assert_d_on(E2, UNIQ, Value::int(2))])
            .unwrap();
        // same-entity re-assert after retract succeeds
        db.transact(
            &mut co,
            None,
            vec![
                retract_d_on(E1, UNIQ, Value::int(1)),
                assert_d_on(E1, UNIQ, Value::int(5)),
            ],
        )
        .unwrap();
        // a value transfer in one tx (retract here, assert there) succeeds
        db.transact(
            &mut co,
            None,
            vec![
                retract_d_on(E1, UNIQ, Value::int(5)),
                assert_d_on(E2, UNIQ, Value::int(5)),
            ],
        )
        .unwrap();
        assert_eq!(co.attr_values(E2, UNIQ), vec![Value::int(2), Value::int(5)]);
        // two entities claiming the same fresh value in one tx: rejected
        let log_len = db.datoms().count();
        let co_before = co.clone();
        let err = db
            .transact(
                &mut co,
                None,
                vec![
                    assert_d_on(E1, UNIQ, Value::int(8)),
                    assert_d_on(E2, UNIQ, Value::int(8)),
                ],
            )
            .unwrap_err();
        assert_eq!(err, violation(E1, UNIQ, ConstraintKind::Unique));
        assert_eq!(db.datoms().count(), log_len);
        assert_eq!(co, co_before);
        assert_eq!(db.checkout(), co_before);
    }

    #[test]
    fn failed_tx_leaves_log_and_checkout_untouched() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![
                declare_constraint(A, crate::idents::DB_CONSTRAINT_ONE),
                declare_constraint(UNIQ, crate::idents::DB_CONSTRAINT_UNIQUE),
                assert_d(E1, Value::int(1)),
                assert_d_on(E2, UNIQ, Value::int(1)),
            ],
        )
        .unwrap();
        let log_len = db.datoms().count();
        let co_before = co.clone();
        // non-ground rejection
        assert!(
            db.transact(&mut co, None, vec![assert_d(E1, Value::var("x".into()))])
                .is_err()
        );
        // constraint-one rejection
        assert!(
            db.transact(&mut co, None, vec![assert_d(E1, Value::int(2))])
                .is_err()
        );
        // constraint-unique rejection
        assert!(
            db.transact(&mut co, None, vec![assert_d_on(E1, UNIQ, Value::int(1))])
                .is_err()
        );
        // every failure left both the log and the checkout untouched, and
        // the log-derived view still agrees
        assert_eq!(db.datoms().count(), log_len);
        assert_eq!(co, co_before);
        assert_eq!(db.checkout(), co_before);
        // the delegating Db reads answer identically to the checkout's
        assert_eq!(db.entities_with(A), co_before.entities_with(A));
        assert_eq!(db.attr_values(E1, A), co_before.attr_values(E1, A));
        assert_eq!(
            db.entities_by_value(A, &Value::int(1)),
            co_before.entities_by_value(A, &Value::int(1))
        );
    }

    #[test]
    fn namespace_constraint_checks_immediate_parent_batch_locally() {
        let mut db = Db::new();
        let mut co = db.checkout();
        let ns_box = Value::box_(crate::idents::DB_NAMESPACE, Vec::new());
        db.transact(
            &mut co,
            None,
            vec![
                declare_constraint(DB_IDENT, crate::idents::DB_CONSTRAINT_NAMESPACE),
                assert_d_on(E1, DB_IDENT, Value::string("foo".into())),
                assert_d_on(E1, crate::idents::DB_SCHEMA, ns_box.clone()),
            ],
        )
        .unwrap();
        // A recorded namespace parent satisfies the constraint.
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(E2, DB_IDENT, Value::string("foo.bar".into()))],
        )
        .unwrap();
        // Missing immediate parent namespace is rejected.
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(E2, DB_IDENT, Value::string("baz.qux".into()))],
            )
            .unwrap_err();
        assert_eq!(err, violation(E2, DB_IDENT, ConstraintKind::Namespace));
        // A plain ident parent is not a namespace node.
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(
                    E2,
                    DB_IDENT,
                    Value::string("foo.baz.qux".into()),
                )],
            )
            .unwrap_err();
        assert_eq!(err, violation(E2, DB_IDENT, ConstraintKind::Namespace));
        // Batch-local: a namespace node and its dotted child in the same
        // transaction satisfy the rule regardless of order.
        let e3 = uuid::uuid!("00000000-0000-0000-0000-00000000e003");
        db.transact(
            &mut co,
            None,
            vec![
                assert_d_on(E2, DB_IDENT, Value::string("alpha.beta".into())),
                assert_d_on(e3, DB_IDENT, Value::string("alpha".into())),
                assert_d_on(e3, crate::idents::DB_SCHEMA, ns_box),
            ],
        )
        .unwrap();
        // Retraction is not gated.
        db.transact(
            &mut co,
            None,
            vec![retract_d_on(E1, DB_IDENT, Value::string("foo".into()))],
        )
        .unwrap();
    }

    #[test]
    fn constraint_unique_catches_predeclaration_values() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // value asserted while the attr is unconstrained: no AVET entry is
        // created yet (the attr is not declared)
        db.transact(&mut co, None, vec![assert_d_on(E1, UNIQ, Value::int(1))])
            .unwrap();
        assert!(!avet_has(&co, UNIQ, &Value::int(1), E1));
        // declaring the constraint in a later tx must not open a bypass:
        // the collision with the pre-declaration value is still rejected
        let err = db
            .transact(
                &mut co,
                None,
                vec![
                    declare_constraint(UNIQ, crate::idents::DB_CONSTRAINT_UNIQUE),
                    assert_d_on(E2, UNIQ, Value::int(1)),
                ],
            )
            .unwrap_err();
        assert_eq!(err, violation(E2, UNIQ, ConstraintKind::Unique));
        // atomicity: the collision wrote nothing
        assert!(co.attr_values(E2, UNIQ).is_empty());
        // declaring without a colliding write commits, and the declaration
        // backfills the pre-declaration value into AVET (ADR-0039)
        db.transact(
            &mut co,
            None,
            vec![declare_constraint(
                UNIQ,
                crate::idents::DB_CONSTRAINT_UNIQUE,
            )],
        )
        .unwrap();
        assert!(avet_has(&co, UNIQ, &Value::int(1), E1));
        // the pre-declaration holder re-asserting its own value is not a
        // collision, and its value is still visible
        db.transact(&mut co, None, vec![assert_d_on(E1, UNIQ, Value::int(1))])
            .unwrap();
        assert_eq!(co.entities_by_value(UNIQ, &Value::int(1)), vec![E1]);
    }

    /// Schema entity whose members must carry `A`.
    const SCHEMA: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000c001");
    /// Second schema entity (extends parent / requires `B` scenarios).
    const SCHEMA2: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000c002");
    /// Third schema entity (extends-edge and cycle scenarios).
    const SCHEMA3: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000c003");
    /// Conforming member entity.
    const MEMBER: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000e010");
    /// Stranded member entity (lacks a required value).
    // const STRANDED: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000e011");
    /// Non-member entity (requiredness negative control).
    const OUTSIDER: uuid::Uuid = uuid::uuid!("00000000-0000-0000-0000-00000000e012");

    /// Assert `(entity, db.schema, ref(schema))` — a schema-membership datom.
    fn declare_membership(entity: uuid::Uuid, schema: uuid::Uuid) -> Datom {
        Datom {
            entity,
            attribute: crate::idents::DB_SCHEMA,
            op: Op::Assert,
            value: ref_value(schema),
            tx: uuid::Uuid::nil(),
        }
    }

    /// Assert `(schema, db.schema.attr_required, ref(attr))`.
    fn declare_required(schema: uuid::Uuid, attr: uuid::Uuid) -> Datom {
        Datom {
            entity: schema,
            attribute: crate::idents::DB_SCHEMA_ATTR_REQUIRED,
            op: Op::Assert,
            value: ref_value(attr),
            tx: uuid::Uuid::nil(),
        }
    }

    fn retract_required(schema: uuid::Uuid, attr: uuid::Uuid) -> Datom {
        Datom {
            op: Op::Retract,
            ..declare_required(schema, attr)
        }
    }

    /// Assert `(child, db.schema.extends, ref(parent))`.
    fn declare_extends(child: uuid::Uuid, parent: uuid::Uuid) -> Datom {
        Datom {
            entity: child,
            attribute: crate::idents::DB_SCHEMA_EXTENDS,
            op: Op::Assert,
            value: ref_value(parent),
            tx: uuid::Uuid::nil(),
        }
    }

    #[test]
    fn required_satisfied_commits() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(&mut co, None, vec![declare_required(SCHEMA, A)])
            .unwrap();
        // membership and the required value land in the same tx
        db.transact(
            &mut co,
            None,
            vec![
                declare_membership(MEMBER, SCHEMA),
                assert_d_on(MEMBER, A, Value::int(1)),
            ],
        )
        .unwrap();
        assert_eq!(co.attr_values(MEMBER, A), vec![Value::int(1)]);
    }

    #[test]
    fn required_missing_rejected() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(&mut co, None, vec![declare_required(SCHEMA, A)])
            .unwrap();
        let log_len = db.datoms().count();
        let co_before = co.clone();
        let err = db
            .transact(&mut co, None, vec![declare_membership(MEMBER, SCHEMA)])
            .unwrap_err();
        assert_eq!(err, violation(MEMBER, A, ConstraintKind::Required));
        // atomicity: the rejection wrote nothing
        assert_eq!(db.datoms().count(), log_len);
        assert_eq!(co, co_before);
    }

    #[test]
    fn required_retract_last_value_rejected() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![
                declare_required(SCHEMA, A),
                declare_membership(MEMBER, SCHEMA),
                assert_d_on(MEMBER, A, Value::int(1)),
            ],
        )
        .unwrap();
        let err = db
            .transact(&mut co, None, vec![retract_d_on(MEMBER, A, Value::int(1))])
            .unwrap_err();
        assert_eq!(err, violation(MEMBER, A, ConstraintKind::Required));
        assert_eq!(co.attr_values(MEMBER, A), vec![Value::int(1)]);
    }

    #[test]
    fn required_transitive_via_extends() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // SCHEMA2 extends SCHEMA1; SCHEMA1 requires A. No members yet, so
        // the declaration-changing txs pass their own scans.
        db.transact(
            &mut co,
            None,
            vec![
                declare_required(SCHEMA, A),
                declare_extends(SCHEMA2, SCHEMA),
            ],
        )
        .unwrap();
        // a member of the extending schema lacking the inherited value:
        // rejected
        let err = db
            .transact(&mut co, None, vec![declare_membership(MEMBER, SCHEMA2)])
            .unwrap_err();
        assert_eq!(err, violation(MEMBER, A, ConstraintKind::Required));
        // carrying the inherited required value: commits
        db.transact(
            &mut co,
            None,
            vec![
                declare_membership(MEMBER, SCHEMA2),
                assert_d_on(MEMBER, A, Value::int(5)),
            ],
        )
        .unwrap();
        assert_eq!(co.attr_values(MEMBER, A), vec![Value::int(5)]);
    }

    #[test]
    fn required_declaration_stranding_members_rejected() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // a member exists before the requirement is declared
        db.transact(&mut co, None, vec![declare_membership(MEMBER, SCHEMA)])
            .unwrap();
        let err = db
            .transact(&mut co, None, vec![declare_required(SCHEMA, A)])
            .unwrap_err();
        assert_eq!(err, violation(MEMBER, A, ConstraintKind::Required));
        assert!(co.attr_values(MEMBER, A).is_empty());
    }

    #[test]
    fn required_declaration_with_backfill_commits() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(&mut co, None, vec![declare_membership(MEMBER, SCHEMA)])
            .unwrap();
        // declaration and backfill in one tx: the scan sees post-tx state
        db.transact(
            &mut co,
            None,
            vec![
                declare_required(SCHEMA, A),
                assert_d_on(MEMBER, A, Value::int(2)),
            ],
        )
        .unwrap();
        assert_eq!(co.attr_values(MEMBER, A), vec![Value::int(2)]);
    }

    #[test]
    fn required_non_members_unaffected() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![
                declare_required(SCHEMA, A),
                declare_membership(MEMBER, SCHEMA),
                assert_d_on(MEMBER, A, Value::int(1)),
            ],
        )
        .unwrap();
        // an entity with no membership: unconstrained on any attr
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(OUTSIDER, PLAIN, Value::int(9))],
        )
        .unwrap();
        assert_eq!(co.attr_values(OUTSIDER, PLAIN), vec![Value::int(9)]);
        // a conforming member touching an unrelated attr: unconstrained
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(MEMBER, PLAIN, Value::int(7))],
        )
        .unwrap();
        assert_eq!(co.attr_values(MEMBER, PLAIN), vec![Value::int(7)]);
    }

    #[test]
    fn required_extends_edge_stranding_members_rejected() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(&mut co, None, vec![declare_required(SCHEMA, A)])
            .unwrap();
        // SCHEMA2 has a member lacking A before the extends edge lands
        db.transact(&mut co, None, vec![declare_membership(MEMBER, SCHEMA2)])
            .unwrap();
        let err = db
            .transact(&mut co, None, vec![declare_extends(SCHEMA2, SCHEMA)])
            .unwrap_err();
        assert_eq!(err, violation(MEMBER, A, ConstraintKind::Required));
    }

    #[test]
    fn required_declaration_retract_allows_value_retraction() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![
                declare_required(SCHEMA, A),
                declare_membership(MEMBER, SCHEMA),
                assert_d_on(MEMBER, A, Value::int(1)),
            ],
        )
        .unwrap();
        // retracting the declaration frees the value in the same tx
        db.transact(
            &mut co,
            None,
            vec![
                retract_required(SCHEMA, A),
                retract_d_on(MEMBER, A, Value::int(1)),
            ],
        )
        .unwrap();
        assert!(co.attr_values(MEMBER, A).is_empty());
        // and now a fresh value retraction would be a plain no-op write
        db.transact(&mut co, None, vec![assert_d_on(MEMBER, A, Value::int(2))])
            .unwrap();
        assert_eq!(co.attr_values(MEMBER, A), vec![Value::int(2)]);
    }

    #[test]
    fn required_extends_cycle_conforming_commits() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // SCHEMA2 extends SCHEMA; SCHEMA requires A, SCHEMA2 requires B;
        // SCHEMA3 requires C. MEMBER of SCHEMA carries all three: once the
        // cycle closes, transitive membership makes every schema's
        // requirements reach every member.
        db.transact(
            &mut co,
            None,
            vec![
                declare_required(SCHEMA, A),
                declare_required(SCHEMA2, BWORK),
                declare_required(SCHEMA3, PLAIN),
                declare_extends(SCHEMA2, SCHEMA),
                declare_membership(MEMBER, SCHEMA),
                assert_d_on(MEMBER, A, Value::int(1)),
                assert_d_on(MEMBER, BWORK, Value::int(2)),
                assert_d_on(MEMBER, PLAIN, Value::int(3)),
            ],
        )
        .unwrap();
        // closing the cycle (SCHEMA extends SCHEMA3): the visited-set guard
        // keeps the traversal finite, and MEMBER — a transitive member of
        // the whole cycle — already carries every required value, so the
        // conforming cycle commits
        db.transact(&mut co, None, vec![declare_extends(SCHEMA, SCHEMA3)])
            .unwrap();
        assert_eq!(co.attr_values(MEMBER, A), vec![Value::int(1)]);
    }

    #[test]
    fn required_extends_cycle_stranding_members_rejected() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // SCHEMA2 extends SCHEMA; SCHEMA requires A, SCHEMA2 requires B;
        // MEMBER of SCHEMA carries A but not B.
        db.transact(
            &mut co,
            None,
            vec![
                declare_required(SCHEMA, A),
                declare_required(SCHEMA2, BWORK),
                declare_extends(SCHEMA2, SCHEMA),
                declare_membership(MEMBER, SCHEMA),
                assert_d_on(MEMBER, A, Value::int(1)),
            ],
        )
        .unwrap();
        // closing the cycle would make B required on SCHEMA's members,
        // stranding MEMBER: rejected by the global scan
        let err = db
            .transact(&mut co, None, vec![declare_extends(SCHEMA, SCHEMA2)])
            .unwrap_err();
        assert_eq!(err, violation(MEMBER, BWORK, ConstraintKind::Required));
    }

    #[test]
    fn required_dangling_ref_strands_member() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // required-attr ref that names no existing attr entity: required-
        // but-unsatisfiable, so the member is stranded rather than the
        // check silently weakening
        let dangling = uuid::uuid!("00000000-0000-0000-0000-00000000d001");
        db.transact(&mut co, None, vec![declare_required(SCHEMA, dangling)])
            .unwrap();
        let err = db
            .transact(
                &mut co,
                None,
                vec![
                    declare_membership(MEMBER, SCHEMA),
                    assert_d_on(MEMBER, A, Value::int(1)),
                ],
            )
            .unwrap_err();
        assert_eq!(err, violation(MEMBER, dangling, ConstraintKind::Required));
    }

    #[test]
    fn required_parameterized_membership_skipped() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(&mut co, None, vec![declare_required(SCHEMA, A)])
            .unwrap();
        // a membership value that is a multi-item box (a parameterized
        // schema application) has no plain schema entity: the check skips
        // it, so the entity commits without the required value
        let parameterized = Value::list(im::vector![ref_value(SCHEMA)]);
        db.transact(
            &mut co,
            None,
            vec![
                assert_d_on(MEMBER, crate::idents::DB_SCHEMA, parameterized),
                assert_d_on(MEMBER, PLAIN, Value::int(7)),
            ],
        )
        .unwrap();
        assert!(co.attr_values(MEMBER, A).is_empty());
    }

    #[test]
    fn same_tx_metadata_bootstrap() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // AC.9: one tx that both declares db.index.avet on a previously
        // unindexed attr and asserts data on it produces correct AVET
        // entries — the data lands in AVET from that tx on
        db.transact(
            &mut co,
            None,
            vec![
                declare_index(BOOT, crate::idents::DB_INDEX_AVET),
                assert_d_on(E1, BOOT, Value::int(1)),
                assert_d_on(E2, BOOT, Value::int(2)),
            ],
        )
        .unwrap();
        assert!(avet_has(&co, BOOT, &Value::int(1), E1));
        assert!(avet_has(&co, BOOT, &Value::int(2), E2));
        assert_eq!(co.entities_by_value(BOOT, &Value::int(1)), vec![E1]);
        // and the bootstrap replay correctly
        assert_eq!(co, db.checkout());

        // constraint enforcement also applies from the declaring tx on: a
        // unique bootstrap that collides in the declaring tx is rejected
        let mut db = Db::new();
        let mut co = db.checkout();
        let err = db
            .transact(
                &mut co,
                None,
                vec![
                    declare_constraint(UNIQ, crate::idents::DB_CONSTRAINT_UNIQUE),
                    assert_d_on(E1, UNIQ, Value::int(1)),
                    assert_d_on(E2, UNIQ, Value::int(1)),
                ],
            )
            .unwrap_err();
        assert_eq!(err, violation(E1, UNIQ, ConstraintKind::Unique));

        // and a cardinality-one bootstrap that writes two values in the
        // declaring tx is rejected
        let mut db = Db::new();
        let mut co = db.checkout();
        let err = db
            .transact(
                &mut co,
                None,
                vec![
                    declare_constraint(A, crate::idents::DB_CONSTRAINT_ONE),
                    assert_d(E1, Value::int(1)),
                    assert_d(E1, Value::int(2)),
                ],
            )
            .unwrap_err();
        assert_eq!(err, violation(E1, A, ConstraintKind::One));
    }

    #[test]
    fn ident_seeding() {
        let db = Db::new();
        let co = db.checkout();
        // all eleven core names resolve to their static ids, including the
        // new constraint/index metadata idents
        for (name, ident) in crate::idents::ALL {
            assert_eq!(
                co.entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string())),
                vec![ident]
            );
            assert_eq!(db.ident_id(name), Some(ident));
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
        // the genesis transactions carry NO command datom — absence is the
        // conventional "no triggering command" marker (ADR-0049 decision 3)
        assert!(
            db.datoms()
                .find(|d| d.attribute == crate::idents::DB_TX_COMMAND)
                .is_none()
        );
    }

    #[test]
    fn clause_fresh_vars() {
        let mut db = Db::new();
        let mut co = db.checkout();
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
        db.transact(&mut co, None, vec![assert_d(E1, clause.clone())])
            .unwrap();

        // repeated assert of the same source clause: fresh ids per write
        let clause2 = build_clause(VarId::fresh(), VarId::fresh(), VarId::fresh());
        db.transact(&mut co, None, vec![assert_d(E1, clause2)])
            .unwrap();

        let stored: Vec<Value> = co.attr_values(E1, A);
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

    #[test]
    fn datom_plan_dispatch() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![
                declare_index(DECL, crate::idents::DB_INDEX_AVET),
                declare_constraint(UNIQ, crate::idents::DB_CONSTRAINT_UNIQUE),
            ],
        )
        .unwrap();
        let v = Value::int(1);

        // all three bound: exact EAVT probe
        assert_eq!(
            co.plan_datom(Some(E1), Some(PLAIN), Some(&v)),
            DatomPlan::EavtProbe
        );

        // (·,a,v): the declared-vs-undeclared divergence — AVET when the
        // attr declares it (a unique constraint counts as declared), AEVT
        // range + filter otherwise; an unknown attr uuid defaults to no
        // membership
        assert_eq!(co.plan_datom(None, Some(DECL), Some(&v)), DatomPlan::Avet);
        assert_eq!(co.plan_datom(None, Some(UNIQ), Some(&v)), DatomPlan::Avet);
        assert_eq!(
            co.plan_datom(None, Some(PLAIN), Some(&v)),
            DatomPlan::AevtFilter
        );
        let unknown = uuid::uuid!("00000000-0000-0000-0000-00000000ff01");
        assert_eq!(
            co.plan_datom(None, Some(unknown), Some(&v)),
            DatomPlan::AevtFilter
        );

        // (e,a,·): EAVT range on the (e,a) prefix; (·,a,·): AEVT range
        assert_eq!(
            co.plan_datom(Some(E1), Some(PLAIN), None),
            DatomPlan::EavtRange
        );
        assert_eq!(co.plan_datom(None, Some(PLAIN), None), DatomPlan::AevtRange);

        // entity bound: EAVT range regardless of a/v groundness
        assert_eq!(
            co.plan_datom(Some(E1), None, Some(&v)),
            DatomPlan::EavtRange
        );
        assert_eq!(co.plan_datom(Some(E1), None, None), DatomPlan::EavtRange);

        // nothing (or only a value) bound: scan
        assert_eq!(co.plan_datom(None, None, Some(&v)), DatomPlan::Scan);
        assert_eq!(co.plan_datom(None, None, None), DatomPlan::Scan);
    }

    #[test]
    fn planned_lookup_matches_scan() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // metadata before any data datoms (the avet_vaet_membership_policy
        // idiom), so AVET holds every value of DECL and UNIQ (unique implies
        // AVET); pre-declaration backfill is pinned separately by
        // avet_retro_indexes_on_declaration_and_purges_on_retraction
        db.transact(
            &mut co,
            None,
            vec![
                declare_index(DECL, crate::idents::DB_INDEX_AVET),
                declare_constraint(UNIQ, crate::idents::DB_CONSTRAINT_UNIQUE),
            ],
        )
        .unwrap();
        // mixed workload: multiple entities/attrs, multi-valued attrs, refs
        db.transact(
            &mut co,
            None,
            vec![
                assert_d_on(E1, PLAIN, Value::int(1)),
                assert_d_on(E1, PLAIN, Value::int(2)),
                assert_d_on(E2, PLAIN, Value::int(1)),
                assert_d_on(E1, DECL, Value::string("x".into())),
                assert_d_on(E2, DECL, Value::string("x".into())),
                assert_d_on(E1, UNIQ, Value::int(7)),
                assert_d_on(E1, A, ref_value(E2)),
            ],
        )
        .unwrap();
        // retract + re-assert after retract
        db.transact(
            &mut co,
            None,
            vec![
                retract_d_on(E1, PLAIN, Value::int(2)),
                assert_d_on(E1, PLAIN, Value::int(3)),
            ],
        )
        .unwrap();
        // duplicate asserts across txs (same holder re-asserts UNIQ's value:
        // not a collision; PLAIN is unconstrained)
        db.transact(
            &mut co,
            None,
            vec![
                assert_d_on(E1, UNIQ, Value::int(7)),
                assert_d_on(E2, PLAIN, Value::int(1)),
                assert_d_on(E2, DECL, Value::string("y".into())),
            ],
        )
        .unwrap();

        let one = Value::int(1);
        let seven = Value::int(7);
        let x = Value::string("x".into());

        // every shape set-compares equal to a hand-written filtered EAVT
        // scan
        assert_eq!(
            lookup_set(&co, Some(E1), Some(PLAIN), Some(&one)),
            scan_set(&co, |en| en.0.entity == E1
                && en.0.attribute == PLAIN
                && en.0.value == one)
        ); // EavtProbe
        assert_eq!(
            lookup_set(&co, None, Some(PLAIN), Some(&one)),
            scan_set(&co, |en| en.0.attribute == PLAIN && en.0.value == one)
        ); // AevtFilter
        assert_eq!(
            lookup_set(&co, None, Some(DECL), Some(&x)),
            scan_set(&co, |en| en.0.attribute == DECL && en.0.value == x)
        ); // Avet (db.index.avet)
        assert_eq!(
            lookup_set(&co, None, Some(UNIQ), Some(&seven)),
            scan_set(&co, |en| en.0.attribute == UNIQ && en.0.value == seven)
        ); // Avet (unique ⇒ AVET)
        assert_eq!(
            lookup_set(&co, Some(E1), Some(PLAIN), None),
            scan_set(&co, |en| en.0.entity == E1 && en.0.attribute == PLAIN)
        ); // EavtRange (e,a)
        assert_eq!(
            lookup_set(&co, None, Some(PLAIN), None),
            scan_set(&co, |en| en.0.attribute == PLAIN)
        ); // AevtRange
        assert_eq!(
            lookup_set(&co, Some(E1), None, Some(&one)),
            scan_set(&co, |en| en.0.entity == E1 && en.0.value == one)
        ); // EavtRange (e, filter)
        assert_eq!(
            lookup_set(&co, Some(E1), None, None),
            scan_set(&co, |en| en.0.entity == E1)
        ); // EavtRange (e only)
        assert_eq!(
            lookup_set(&co, None, None, Some(&one)),
            scan_set(&co, |en| en.0.value == one)
        ); // Scan (value filter)
        assert_eq!(lookup_set(&co, None, None, None), scan_set(&co, |_| true)); // Scan

        // contract §2.2: a fresh never-declared attr uuid and a
        // never-asserted value yield empty iterators — zero solutions, no
        // error — in every shape
        let ghost_attr = uuid::uuid!("00000000-0000-0000-0000-00000000ff02");
        let ghost_value = Value::string("never asserted".into());
        for (e, a, v) in [
            (None, Some(ghost_attr), None),
            (None, Some(ghost_attr), Some(&ghost_value)),
            (Some(E1), Some(ghost_attr), None),
            (Some(E1), Some(ghost_attr), Some(&ghost_value)),
            (Some(E1), Some(ghost_attr), Some(&x)),
            (Some(E1), None, Some(&ghost_value)),
            (None, None, Some(&ghost_value)),
        ] {
            assert!(
                co.datoms(e, a, v).next().is_none(),
                "expected zero solutions for the ghost shape ({e:?}, {a:?}, value)"
            );
        }
    }

    #[test]
    fn planned_lookup_order() {
        let mut db = Db::new();
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![
                declare_index(DECL, crate::idents::DB_INDEX_AVET),
                // scrambled assert order; lookups must stream in index order
                assert_d_on(E1, PLAIN, Value::int(3)),
                assert_d_on(E1, PLAIN, Value::int(1)),
                assert_d_on(E2, PLAIN, Value::int(0)),
                assert_d_on(E2, PLAIN, Value::int(1)),
                assert_d_on(E1, PLAIN, Value::int(2)),
                assert_d_on(E2, DECL, Value::int(7)),
                assert_d_on(E1, DECL, Value::int(7)),
            ],
        )
        .unwrap();

        // EavtRange: value ascending within the (e,a) prefix
        let vals: Vec<i64> = co
            .datoms(Some(E1), Some(PLAIN), None)
            .filter_map(|d| d.value.resolve_int().ok())
            .collect();
        assert_eq!(vals, vec![1, 2, 3]);

        // Avet: entities ascending for a fixed (a,v)
        let ents: Vec<uuid::Uuid> = co
            .datoms(None, Some(DECL), Some(&Value::int(7)))
            .map(|d| d.entity)
            .collect();
        assert_eq!(ents, vec![E1, E2]);

        // AevtRange: entity ascending, then value
        let got: Vec<(uuid::Uuid, i64)> = co
            .datoms(None, Some(PLAIN), None)
            .map(|d| (d.entity, d.value.resolve_int().unwrap()))
            .collect();
        assert_eq!(got, vec![(E1, 1), (E1, 2), (E1, 3), (E2, 0), (E2, 1)]);

        // AevtFilter: entity ascending for a fixed (a,v)
        let ents: Vec<uuid::Uuid> = co
            .datoms(None, Some(PLAIN), Some(&Value::int(1)))
            .map(|d| d.entity)
            .collect();
        assert_eq!(ents, vec![E1, E2]);

        // Scan: full EAVT order — the collected (e,a,v) triples are sorted
        let all: Vec<(uuid::Uuid, uuid::Uuid, Value)> = co
            .datoms(None, None, None)
            .map(|d| (d.entity, d.attribute, d.value))
            .collect();
        let mut sorted = all.clone();
        sorted.sort();
        assert_eq!(all, sorted);

        // value-only scan: EAVT order restricted to the value
        let sevens: Vec<(uuid::Uuid, uuid::Uuid)> = co
            .datoms(None, None, Some(&Value::int(7)))
            .map(|d| (d.entity, d.attribute))
            .collect();
        assert_eq!(sevens, vec![(E1, DECL), (E2, DECL)]);
    }

    #[test]
    fn avet_retro_indexes_on_declaration_and_purges_on_retraction() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // values asserted while the attr is undeclared
        let tx1 = db
            .transact(
                &mut co,
                None,
                vec![
                    assert_d_on(E1, BWORK, Value::int(1)),
                    assert_d_on(E2, BWORK, Value::int(1)),
                ],
            )
            .unwrap();
        assert!(!avet_has(&co, BWORK, &Value::int(1), E1));
        assert_eq!(co.entities_by_value(BWORK, &Value::int(1)), vec![E1, E2]);

        // declaring AVET backfills the pre-declaration datoms and indexes
        // the same tx's new assertion; the (·,a,v) shape is complete.
        db.transact(
            &mut co,
            None,
            vec![
                declare_index(BWORK, crate::idents::DB_INDEX_AVET),
                assert_d_on(E1, BWORK, Value::int(2)),
            ],
        )
        .unwrap();
        assert!(avet_has(&co, BWORK, &Value::int(1), E1));
        assert!(avet_has(&co, BWORK, &Value::int(1), E2));
        assert!(avet_has(&co, BWORK, &Value::int(2), E1));
        let v1 = Value::int(1);
        assert_eq!(co.plan_datom(None, Some(BWORK), Some(&v1)), DatomPlan::Avet);
        assert_eq!(
            co.datoms(None, Some(BWORK), Some(&Value::int(1)))
                .map(|d| d.entity)
                .collect::<Vec<_>>(),
            vec![E1, E2]
        );

        // a checkout over a basis before the declaration never backfills
        let early = db.checkout_at(tx1.0).unwrap();
        assert!(!avet_has(&early, BWORK, &Value::int(1), E1));
        assert_eq!(early.entities_by_value(BWORK, &Value::int(1)), vec![E1, E2]);

        // retracting the declaration purges every AVET entry for the attr
        db.transact(
            &mut co,
            None,
            vec![retract_index(BWORK, crate::idents::DB_INDEX_AVET)],
        )
        .unwrap();
        assert!(!avet_has(&co, BWORK, &Value::int(1), E1));
        assert!(!avet_has(&co, BWORK, &Value::int(1), E2));
        assert!(!avet_has(&co, BWORK, &Value::int(2), E1));
        assert_eq!(co.entities_by_value(BWORK, &Value::int(1)), vec![E1, E2]);

        // re-declaration backfills again
        db.transact(
            &mut co,
            None,
            vec![declare_index(BWORK, crate::idents::DB_INDEX_AVET)],
        )
        .unwrap();
        assert!(avet_has(&co, BWORK, &Value::int(1), E1));
        assert!(avet_has(&co, BWORK, &Value::int(1), E2));
        assert!(avet_has(&co, BWORK, &Value::int(2), E1));
        assert_eq!(co, db.checkout());
    }

    #[test]
    fn planned_lookup_duplicate_asserts() {
        let mut db = Db::new();
        let mut co = db.checkout();
        // same (e,a,v) asserted in two txs with no intervening retract
        // (PLAIN carries no cardinality constraint)
        let tx1 = db
            .transact(&mut co, None, vec![assert_d_on(E1, PLAIN, Value::int(42))])
            .unwrap();
        let tx2 = db
            .transact(&mut co, None, vec![assert_d_on(E1, PLAIN, Value::int(42))])
            .unwrap();

        // the exact probe yields two solutions, adjacent, in tx order (tx is
        // the final EAVT key component) — per-datom semantics, no dedup
        let sols: Vec<Datom> = co
            .datoms(Some(E1), Some(PLAIN), Some(&Value::int(42)))
            .collect();
        assert_eq!(sols.len(), 2);
        assert_eq!(sols[0].tx, tx1.0);
        assert_eq!(sols[1].tx, tx2.0);

        // the convenience reader keeps both, unchanged from today
        assert_eq!(
            co.attr_values(E1, PLAIN),
            vec![Value::int(42), Value::int(42)]
        );
    }

    // ---- durable log (ADR-0050): boot ids, frames, replay ----

    fn tmplog(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mentaculus-db-{name}-{}",
            uuid::Uuid::now_v7().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("session.mntlog")
    }

    #[test]
    fn boot_tx_ids_are_epoch_zero_v7() {
        let b1 = boot_tx_id(1);
        let b2 = boot_tx_id(2);
        // version 7 preserved, zero timestamp, sequence distinguishable
        assert_eq!(b1.get_version_num(), 7);
        assert_eq!(b2.get_version_num(), 7);
        assert!(is_boot_tx(&b1));
        assert!(is_boot_tx(&b2));
        assert_ne!(b1, b2);
        assert_eq!(boot_tx_id(1), b1, "deterministic across boots");
        // they sort before every real transaction (real v7 timestamps are
        // nonzero), keeping the log's TEAV order = commit order
        let real = uuid::Uuid::now_v7();
        assert!(!is_boot_tx(&real));
        assert!(b1 < real);
        assert!(b2 < real);
    }

    #[test]
    fn fresh_durable_boot_records_exactly_the_boot_frames() {
        let path = tmplog("boot-frames");
        let (frames, log) = crate::storage::FrameLog::open(&path).unwrap();
        assert!(frames.is_empty());
        let mut db = Db::new_durable(log);
        let checkout = db.checkout();
        // the machine-level message seed (Boot 3) rides the same rule; here
        // just commit one user transaction through the ordinary path
        let mut co = checkout;
        db.transact(
            &mut co,
            None,
            vec![Datom {
                entity: E1,
                attribute: DB_IDENT,
                op: Op::Assert,
                value: Value::string("user tx".to_string()),
                tx: uuid::Uuid::nil(),
            }],
        )
        .unwrap();
        drop(db);
        let (frames, _) = crate::storage::FrameLog::open(&path).unwrap();
        assert_eq!(frames.len(), 3, "Boot 1, Boot 2, and the user frame");
        assert!(is_boot_tx(&frames[0].tx));
        assert!(is_boot_tx(&frames[1].tx));
        assert!(!is_boot_tx(&frames[2].tx));
        // boot frames carry no command datom (the genesis exemption); the
        // user frame here carries none either (None passed)
        for f in &frames {
            assert!(
                !f.datoms
                    .iter()
                    .any(|d| d.attribute == crate::idents::DB_TX_COMMAND)
            );
        }
    }

    #[test]
    fn replay_frames_rebuilds_the_log() {
        let path = tmplog("replay");
        let (_, log) = crate::storage::FrameLog::open(&path).unwrap();
        let mut db = Db::new_durable(log);
        let mut co = db.checkout();
        let t1 = db
            .transact(
                &mut co,
                Some(Value::string("the command".to_string())),
                vec![
                    Datom {
                        entity: E1,
                        attribute: DB_IDENT,
                        op: Op::Assert,
                        value: Value::string("persisted".to_string()),
                        tx: uuid::Uuid::nil(),
                    },
                    Datom {
                        entity: E1,
                        attribute: PLAIN,
                        op: Op::Assert,
                        value: Value::int(7),
                        tx: uuid::Uuid::nil(),
                    },
                ],
            )
            .unwrap();
        // a same-EAV assert/retract pair nets to absence in the tx — replay
        // must reproduce exactly that
        let t2 = db
            .transact(
                &mut co,
                None,
                vec![
                    Datom {
                        entity: E1,
                        attribute: PLAIN,
                        op: Op::Assert,
                        value: Value::int(7),
                        tx: uuid::Uuid::nil(),
                    },
                    Datom {
                        entity: E1,
                        attribute: PLAIN,
                        op: Op::Retract,
                        value: Value::int(7),
                        tx: uuid::Uuid::nil(),
                    },
                ],
            )
            .unwrap();
        drop(db);

        let (frames, _) = crate::storage::FrameLog::open(&path).unwrap();
        assert_eq!(frames.len(), 4); // Boot 1, Boot 2, t1, t2
        let replayed = Db::replay_frames(&frames).unwrap();
        // log identity: same datoms, same order, the logged ids reused (not
        // re-minted)
        let original_log: Vec<Datom> = {
            let (frames2, _) = crate::storage::FrameLog::open(&path).unwrap();
            let db = Db::replay_frames(&frames2).unwrap();
            db.datoms().cloned().collect()
        };
        let replayed_log: Vec<Datom> = replayed.datoms().cloned().collect();
        assert_eq!(original_log, replayed_log);
        let original = Db::replay_frames(&frames).unwrap();
        let both = vec![original, replayed];
        for db in &both {
            let co = db.checkout();
            assert_eq!(
                co.attr_values(E1, DB_IDENT),
                vec![Value::string("persisted".to_string())]
            );
            assert_eq!(co.attr_values(E1, PLAIN), Vec::<Value>::new());
            assert_eq!(db.ident_id("persisted"), Some(E1));
        }
        // the command stamp replayed with its transaction
        assert_eq!(t1.0, frames[2].tx);
        assert_eq!(t2.0, frames[3].tx);
        let cmds: Vec<Value> = both[1]
            .checkout()
            .attr_values(frames[2].tx, crate::idents::DB_TX_COMMAND);
        assert_eq!(cmds, vec![Value::string("the command".to_string())]);
    }

    #[test]
    fn contractual_order_drives_checkout_and_as_of_reads() {
        // Two frames whose tx UUIDs sort opposite to their commit order:
        // commit order, not UUID order, decides the state.
        let hi = uuid::uuid!("f0000000-0000-7000-8000-000000000001");
        let lo = uuid::uuid!("10000000-0000-7000-8000-000000000002");
        let make = |tx: uuid::Uuid, op: Op, value: i64| Datom {
            entity: E1,
            attribute: PLAIN,
            op,
            value: Value::int(value),
            tx,
        };
        let frames = vec![
            crate::storage::Frame {
                tx: hi,
                datoms: vec![make(hi, Op::Assert, 1)],
            },
            crate::storage::Frame {
                tx: lo,
                datoms: {
                    let mut v = vec![make(lo, Op::Retract, 1), make(lo, Op::Assert, 2)];
                    v.sort();
                    v
                },
            },
        ];
        let db = Db::replay_frames(&frames).unwrap();
        // contractual order: hi then lo -> value 1 retracted, value 2 live
        assert_eq!(db.tx_order(), &[hi, lo]);
        let co = db.checkout();
        assert_eq!(co.attr_values(E1, PLAIN), vec![Value::int(2)]);
        // as-of after hi sees value 1; after lo sees value 2 only
        assert_eq!(db.live_at(E1, PLAIN, &Value::int(1), hi), Some(true));
        assert_eq!(db.live_at(E1, PLAIN, &Value::int(1), lo), Some(false));
        assert_eq!(db.live_at(E1, PLAIN, &Value::int(2), hi), Some(false));
        assert_eq!(db.live_at(E1, PLAIN, &Value::int(2), lo), Some(true));
        let co_hi = db.checkout_at(hi).unwrap();
        assert_eq!(co_hi.attr_values(E1, PLAIN), vec![Value::int(1)]);
        let co_lo = db.checkout_at(lo).unwrap();
        assert_eq!(co_lo.attr_values(E1, PLAIN), vec![Value::int(2)]);
        // tx effect reads exclude metadata (none on raw replay frames) and
        // preserve the recorded ops
        let effects = db.tx_effect_datoms(lo).unwrap();
        assert_eq!(effects.len(), 2);
        assert!(
            effects
                .iter()
                .any(|d| d.op == Op::Retract && d.value == Value::int(1))
        );
        assert!(
            effects
                .iter()
                .any(|d| d.op == Op::Assert && d.value == Value::int(2))
        );
    }

    #[test]
    fn timestamp_stamp_is_deterministic_on_boot_preserved_on_replay_and_excluded_from_effects() {
        let mut db = Db::new();
        let mut co = db.checkout();
        let boot = db.tx_order()[0];
        assert_eq!(db.tx_timestamp(boot), Some(0));
        let tx = db
            .transact(
                &mut co,
                Some(Value::string("cmd".into())),
                vec![assert_d(E1, Value::int(1))],
            )
            .unwrap();
        assert!(db.tx_timestamp(tx.0).unwrap() > 0);
        // effect datoms exclude both command and timestamp metadata
        let effects = db.tx_effect_datoms(tx.0).unwrap();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].value, Value::int(1));
        // bound as-of probes at the previous tx and the target tx
        let prev = db.tx_order()[db.tx_order().len() - 2];
        assert_eq!(db.live_at(E1, A, &Value::int(1), prev), Some(false));
        assert_eq!(db.live_at(E1, A, &Value::int(1), tx.0), Some(true));
        // a replay frame carrying a timestamp keeps it verbatim
        let fixed = uuid::uuid!("20000000-0000-7000-8000-000000000009");
        let frame = crate::storage::Frame {
            tx: fixed,
            datoms: {
                let mut v = vec![
                    Datom {
                        entity: E2,
                        attribute: PLAIN,
                        op: Op::Assert,
                        value: Value::int(7),
                        tx: fixed,
                    },
                    Datom {
                        entity: fixed,
                        attribute: crate::idents::DB_TX_AT,
                        op: Op::Assert,
                        value: Value::int(12345),
                        tx: fixed,
                    },
                ];
                v.sort();
                v
            },
        };
        let replayed = Db::replay_frames(&[frame]).unwrap();
        assert_eq!(replayed.tx_timestamp(fixed), Some(12345));
    }

    #[test]
    fn alias_conformance_dereferences_compounds_chains_and_later_targets() {
        let mut db = Db::new();
        let mut co = db.checkout();
        seed_alias_vocab(&mut db, &mut co);
        // db.type.alias's own value is a type expression: declared db.type()
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(
                alias_attr_id(),
                DB_ATTR_TYPE,
                ref_box("db.type"),
            )],
        )
        .unwrap();
        let compound = box_expr(
            "list.of",
            vec![box_expr("union", vec![ref_box("string"), ref_box("int")])],
        );
        define_alias(&mut db, &mut co, "alias_a", compound.clone());
        define_alias(&mut db, &mut co, "alias_b", ref_box("alias_a"));
        define_alias(&mut db, &mut co, "alias_c", ref_box("alias_b"));
        db.transact(
            &mut co,
            None,
            vec![
                assert_d_on(A, DB_ATTR_TYPE, ref_box("alias_c")),
                assert_d_on(
                    E1,
                    A,
                    Value::list(vec![Value::int(1), Value::string("s".into())]),
                ),
            ],
        )
        .unwrap();
        // a member outside the compound target is rejected
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(E2, A, Value::list(vec![Value::float(1.5)]))],
            )
            .unwrap_err();
        assert_eq!(err, violation(E2, A, ConstraintKind::Type));

        // a target changed in a later transaction governs subsequent writes
        db.transact(
            &mut co,
            None,
            vec![
                Datom {
                    entity: named_id("alias_a"),
                    attribute: alias_attr_id(),
                    op: Op::Retract,
                    value: compound,
                    tx: uuid::Uuid::nil(),
                },
                alias_datom("alias_a", ref_box("string")),
            ],
        )
        .unwrap();
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(E2, A, Value::string("now string".into()))],
        )
        .unwrap();
        let err = db
            .transact(&mut co, None, vec![assert_d_on(E1, A, Value::int(7))])
            .unwrap_err();
        assert_eq!(err, violation(E1, A, ConstraintKind::Type));
    }

    #[test]
    fn aliases_work_across_all_type_holding_attrs() {
        let mut db = Db::new();
        let mut co = db.checkout();
        seed_alias_vocab(&mut db, &mut co);
        db.transact(
            &mut co,
            None,
            vec![
                assert_d_on(alias_attr_id(), DB_ATTR_TYPE, ref_box("db.type")),
                assert_d_on(named_id("ui.view.of"), DB_ATTR_TYPE, ref_box("db.type")),
                assert_d_on(named_id("db.create.type"), DB_ATTR_TYPE, ref_box("db.type")),
            ],
        )
        .unwrap();
        define_alias(&mut db, &mut co, "alias_a", ref_box("int"));

        // db.attr.type: an alias declaration enforces the target on writes
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(A, DB_ATTR_TYPE, ref_box("alias_a"))],
        )
        .unwrap();
        db.transact(&mut co, None, vec![assert_d_on(E1, A, Value::int(1))])
            .unwrap();
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(E2, A, Value::string("x".into()))],
            )
            .unwrap_err();
        assert_eq!(err, violation(E2, A, ConstraintKind::Type));

        // db.shape: a schema ref's shape item resolves the alias
        let thing = named_id("thing");
        let shape_attr = named_id("db.shape");
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(
                thing,
                shape_attr,
                Value::list(vec![ref_box("alias_a")]),
            )],
        )
        .unwrap();
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(PLAIN, DB_ATTR_TYPE, ref_box("thing"))],
        )
        .unwrap();
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(
                E1,
                PLAIN,
                Value::box_(thing, vec![Value::int(3)]),
            )],
        )
        .unwrap();
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(
                    E2,
                    PLAIN,
                    Value::box_(thing, vec![Value::string("bad".into())]),
                )],
            )
            .unwrap_err();
        assert_eq!(err, violation(E2, PLAIN, ConstraintKind::Type));

        // ui.view.of / db.create.type: alias ref boxes conform to db.type()
        db.transact(
            &mut co,
            None,
            vec![
                assert_d_on(E1, named_id("ui.view.of"), ref_box("alias_a")),
                assert_d_on(E1, named_id("db.create.type"), ref_box("alias_a")),
            ],
        )
        .unwrap();
        let ghost = ref_box("ghost");
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(E2, named_id("ui.view.of"), ghost.clone())],
            )
            .unwrap_err();
        assert_eq!(
            err,
            violation(E2, named_id("ui.view.of"), ConstraintKind::Type)
        );
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(E2, named_id("db.create.type"), ghost)],
            )
            .unwrap_err();
        assert_eq!(
            err,
            violation(E2, named_id("db.create.type"), ConstraintKind::Type)
        );
    }

    #[test]
    fn alias_cycles_and_malformed_definitions_fail_closed() {
        let mut db = Db::new();
        let mut co = db.checkout();
        seed_alias_vocab(&mut db, &mut co);
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(
                alias_attr_id(),
                DB_ATTR_TYPE,
                ref_box("db.type"),
            )],
        )
        .unwrap();

        // direct cycle: a -> a()
        define_alias(&mut db, &mut co, "alias_a", ref_box("alias_a"));
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(A, DB_ATTR_TYPE, ref_box("alias_a"))],
        )
        .unwrap();
        let err = db
            .transact(&mut co, None, vec![assert_d_on(E1, A, Value::int(1))])
            .unwrap_err();
        assert_eq!(err, violation(E1, A, ConstraintKind::Type));

        // indirect cycle through a union still satisfies a non-cyclic arm
        define_alias(
            &mut db,
            &mut co,
            "alias_b",
            box_expr("union", vec![ref_box("alias_c"), ref_box("int")]),
        );
        define_alias(&mut db, &mut co, "alias_c", ref_box("alias_b"));
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(PLAIN, DB_ATTR_TYPE, ref_box("alias_b"))],
        )
        .unwrap();
        db.transact(&mut co, None, vec![assert_d_on(E1, PLAIN, Value::int(2))])
            .unwrap();
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(E2, PLAIN, Value::string("no".into()))],
            )
            .unwrap_err();
        assert_eq!(err, violation(E2, PLAIN, ConstraintKind::Type));

        // a bare two-alias cycle fails closed: both entities are db.type
        // members before either target names the other
        db.transact(
            &mut co,
            None,
            vec![
                assert_d_on(
                    named_id("alias_e"),
                    crate::idents::DB_SCHEMA,
                    ref_box("db.type"),
                ),
                assert_d_on(
                    named_id("alias_f"),
                    crate::idents::DB_SCHEMA,
                    ref_box("db.type"),
                ),
            ],
        )
        .unwrap();
        define_alias(&mut db, &mut co, "alias_e", ref_box("alias_f"));
        define_alias(&mut db, &mut co, "alias_f", ref_box("alias_e"));
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(BWORK, DB_ATTR_TYPE, ref_box("alias_e"))],
        )
        .unwrap();
        let err = db
            .transact(&mut co, None, vec![assert_d_on(E1, BWORK, Value::int(1))])
            .unwrap_err();
        assert_eq!(err, violation(E1, BWORK, ConstraintKind::Type));

        // multiple alias targets are malformed and fail closed
        define_alias(&mut db, &mut co, "alias_m", ref_box("int"));
        db.transact(
            &mut co,
            None,
            vec![alias_datom("alias_m", ref_box("string"))],
        )
        .unwrap();
        let extra_m = uuid::uuid!("00000000-0000-0000-0000-00000000a0f8");
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(extra_m, DB_ATTR_TYPE, ref_box("alias_m"))],
        )
        .unwrap();
        let err = db
            .transact(&mut co, None, vec![assert_d_on(E1, extra_m, Value::int(1))])
            .unwrap_err();
        assert_eq!(err, violation(E1, extra_m, ConstraintKind::Type));

        // alias ref with arguments is malformed
        define_alias(&mut db, &mut co, "alias_g", ref_box("int"));
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(
                BOOT,
                DB_ATTR_TYPE,
                box_expr("alias_g", vec![ref_box("int")]),
            )],
        )
        .unwrap();
        let err = db
            .transact(&mut co, None, vec![assert_d_on(E1, BOOT, Value::int(1))])
            .unwrap_err();
        assert_eq!(err, violation(E1, BOOT, ConstraintKind::Type));

        // malformed constructor arity inside a target fails conformance
        define_alias(&mut db, &mut co, "alias_bad", box_expr("list.of", vec![]));
        let extra = uuid::uuid!("00000000-0000-0000-0000-00000000a0f9");
        db.transact(
            &mut co,
            None,
            vec![assert_d_on(extra, DB_ATTR_TYPE, ref_box("alias_bad"))],
        )
        .unwrap();
        let err = db
            .transact(
                &mut co,
                None,
                vec![assert_d_on(E1, extra, Value::list(vec![Value::int(1)]))],
            )
            .unwrap_err();
        assert_eq!(err, violation(E1, extra, ConstraintKind::Type));

        // malformed non-box target: in a fresh store without the alias attr
        // type declaration the write lands, and the walker still fails closed
        let mut db2 = Db::new();
        let mut co2 = db2.checkout();
        seed_alias_vocab(&mut db2, &mut co2);
        define_alias(&mut db2, &mut co2, "alias_nonmember", Value::int(5));
        db2.transact(
            &mut co2,
            None,
            vec![assert_d_on(A, DB_ATTR_TYPE, ref_box("alias_nonmember"))],
        )
        .unwrap();
        let err = db2
            .transact(&mut co2, None, vec![assert_d_on(E1, A, Value::int(1))])
            .unwrap_err();
        assert_eq!(err, violation(E1, A, ConstraintKind::Type));
    }

    #[test]
    fn replay_is_a_loud_integrity_audit() {
        // a frame whose datoms violate a constraint the original commit
        // passed — tampered bytes — fails the replay loudly instead of
        // silently loading a lie (ADR-0050 decision 7)
        let path = tmplog("audit");
        let (_, log) = crate::storage::FrameLog::open(&path).unwrap();
        let mut db = Db::new_durable(log);
        let mut co = db.checkout();
        // declare a unique attr; E1 claims the value
        db.transact(
            &mut co,
            None,
            vec![
                Datom {
                    entity: UNIQ,
                    attribute: DB_CONSTRAINT,
                    op: Op::Assert,
                    value: Value::box_(crate::idents::DB_CONSTRAINT_UNIQUE, Vec::new()),
                    tx: uuid::Uuid::nil(),
                },
                Datom {
                    entity: E1,
                    attribute: UNIQ,
                    op: Op::Assert,
                    value: Value::int(1),
                    tx: uuid::Uuid::nil(),
                },
            ],
        )
        .unwrap();
        // a second tx, another entity, a DIFFERENT value — commits clean
        db.transact(
            &mut co,
            None,
            vec![Datom {
                entity: E2,
                attribute: UNIQ,
                op: Op::Assert,
                value: Value::int(2),
                tx: uuid::Uuid::nil(),
            }],
        )
        .unwrap();
        drop(db);
        let (mut frames, _) = crate::storage::FrameLog::open(&path).unwrap();
        // tamper the last frame's bytes: the value becomes 1 — colliding
        // with E1's claim from the earlier transaction
        let last = frames.last_mut().unwrap();
        last.datoms[0].value = Value::int(1);
        match Db::replay_frames(&frames) {
            Err(TxError::ConstraintViolation {
                constraint: ConstraintKind::Unique,
                ..
            }) => {}
            other => panic!("expected a loud unique violation, got {other:?}"),
        }
    }
}
