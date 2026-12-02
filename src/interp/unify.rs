//! Unification and term materialization over the machine's substitution map
//! (ADR-0022(b)/(c)).
//!
//! The engine materializes both sides to `Value`s and unifies those: an
//! unbound `Term::Var` materializes to `Value::var_trail(name, id)`, which
//! unifies through the same substitution map the machine owns. This keeps one
//! representation for structure walking (occurs check, map keys) at the cost
//! of a clone per unification — acceptable for the prototype tree-walker.
//!
//! Pins implemented here (ADR-0022(c)): occurs check **on**; map
//! unification is the placeholder stance for question #31 (equal ground key
//! sets, pairwise values, non-ground key → failure, map vs non-map →
//! failure); numerics are strict (no cross-type unification — `1` does not
//! unify with `1.0`). Floats unify by the value ordering: `total_cmp`
//! Equal, NaN included (`nan = nan` succeeds — the placement pinned by
//! database.md and ADR-0026(6); `x = nan` is the NaN test). `==` — the
//! IEEE-strict numeric equality — is NOT this; it lives in `builtins::num_eq`.

use crate::interp::ir::{Predicate, Term};
use crate::value::{Value, ValueData, VarId};

/// The machine's substitution map. `im::HashMap` so choicepoint snapshots
/// and `!=`'s throwaway attempt are O(1) clones.
pub type Subst = im::HashMap<VarId, Value>;

/// Materialize an IR term to a value, resolving bound variables through
/// `subst`. `None` means *predicate failure* (never a throw): the only failing
/// case in phase 1 is a map whose materialized key is not ground — ADR-0004
/// grounds keys at insertion, and `_` keys are fresh but still non-ground.
pub fn materialize(subst: &Subst, t: &Term) -> Option<Value> {
    match t {
        Term::Int(i) => Some(Value::int(*i)),
        Term::Float(f) => Some(Value::float(*f)),
        Term::Str(s) => Some(Value::string(s.clone())),
        Term::Bytes(b) => Some(Value::bytes(b.clone())),
        Term::Var { name, id } => Some(subst.get(id).cloned().unwrap_or_else(|| {
            Value::var_trail(name.clone().unwrap_or_else(|| "_".into()), id.clone())
        })),
        Term::Box { head, items } => {
            let mut vs = im::Vector::new();
            for item in items {
                vs.push_back(materialize(subst, item)?);
            }
            Some(Value::box_(*head, vs))
        }
        Term::Map { entries } => {
            let mut m = im::OrdMap::new();
            for (k, v) in entries {
                let kv = materialize(subst, k)?;
                if !resolved(subst, &kv) {
                    return None; // ADR-0004: keys ground at insertion
                }
                let vv = match v {
                    Some(t) => Some(materialize(subst, t)?),
                    None => None,
                };
                // Identical materialized keys collapse to one entry — box
                // keys compare by entity identity (ADR-0004).
                m.insert(kv, vv);
            }
            Some(Value::map(m))
        }
        Term::Clause {
            head,
            params,
            body,
            capture_slots,
            captures,
        } => {
            // language.md § Clause: a clause is a `clause` box of three boxes
            // (ADR-0033's serialization). Headful forms (`h(p):: body end` /
            // `err:: body end`) materialize to `clause(head, [predicates],
            // [captures])` — the documented named shape, the head box folding
            // its params. Anonymous forms stay `clause([params], [predicates],
            // [captures])`. The third item is the capture pairs — each a
            // 2-item list `[slot, caller_term]` — frozen: a bound slot
            // materializes its binding (a value), an unbound one stays a
            // detached trail; the caller term materializes the same way.
            // Data is environment-free: the pairs record the linkage so the
            // DB round trip can re-link (value_to_term is id-preserving and
            // stored_clause_body renames the whole reconstruction with one
            // map), never to carry a live environment.
            let mut gs = im::Vector::new();
            for g in body {
                gs.push_back(predicate_value(subst, g)?);
            }
            let mut cs = im::Vector::new();
            for (slot, term) in capture_slots.iter().zip(captures.iter()) {
                let (Some(sv), Some(tv)) = (materialize(subst, slot), materialize(subst, term))
                else {
                    return None;
                };
                cs.push_back(Value::list(vec![sv, tv]));
            }
            match head {
                Some(h) => Some(Value::box_(
                    crate::idents::CLAUSE,
                    vec![materialize(subst, h)?, Value::list(gs), Value::list(cs)],
                )),
                None => {
                    let mut ps = im::Vector::new();
                    for p in params {
                        ps.push_back(materialize(subst, p)?);
                    }
                    Some(Value::box_(
                        crate::idents::CLAUSE,
                        vec![Value::list(ps), Value::list(gs), Value::list(cs)],
                    ))
                }
            }
        }
    }
}

fn predicate_value(subst: &Subst, g: &Predicate) -> Option<Value> {
    match g {
        Predicate::Call { head, args } => {
            let mut items = im::Vector::new();
            for a in args {
                items.push_back(materialize(subst, a)?);
            }
            Some(Value::box_(crate::idents::id(head), items))
        }
        Predicate::Conj(gs) => {
            let mut items = im::Vector::new();
            for g in gs {
                items.push_back(predicate_value(subst, g)?);
            }
            Some(Value::list(items))
        }
        Predicate::IfElse {
            try_predicates,
            then_predicates,
            else_predicates,
        } => {
            // An IfElse inside a clause viewed as *data* materializes as
            // its serialization box — `try_then_else(tryBlock, thenBlock,
            // elseBlock)`, three list items, each block a list of predicate
            // values (the `Predicate::Conj` precedent). It never *runs* from a
            // value.
            let mut items = im::Vector::new();
            for block in [try_predicates, then_predicates, else_predicates] {
                let mut blk = im::Vector::new();
                for g in block {
                    blk.push_back(predicate_value(subst, g)?);
                }
                items.push_back(Value::list(blk));
            }
            Some(Value::box_(crate::idents::id("try_then_else"), items))
        }
        Predicate::Witness { .. } => {
            // Unreachable: the marker exists only inside a running IfElse's
            // spliced deque, never in clause data (lowering never produces
            // it).
            debug_assert!(false, "Witness in clause data");
            None
        }
        Predicate::Yield => {
            // Unreachable: the marker exists only inside a running send
            // splice, never in clause data (lowering never produces it —
            // the Witness discipline).
            debug_assert!(false, "Yield in clause data");
            None
        }
        Predicate::Catch {
            pattern,
            handler_body,
            body,
        } => {
            // A Catch inside a clause viewed as *data* materializes as its
            // call box — `catch(clause(patternValue, [handler predicate values]),
            // [body predicate values])` (the documented handler-as-clause value
            // shape, hand-constructed the way the Define arm is; the
            // IfElse precedent). It never *runs* from a value.
            let pv = materialize(subst, pattern)?;
            let mut hb = im::Vector::new();
            for g in handler_body {
                hb.push_back(predicate_value(subst, g)?);
            }
            let mut bs = im::Vector::new();
            for g in body {
                bs.push_back(predicate_value(subst, g)?);
            }
            Some(Value::box_(
                crate::idents::id("catch"),
                vec![
                    Value::box_(crate::idents::CLAUSE, vec![pv, Value::list(hb)]),
                    Value::list(bs),
                ],
            ))
        }
        Predicate::Provide {
            pattern,
            handler_body,
            body,
        } => {
            // A Provide inside a clause viewed as *data* materializes as its
            // call box — `provide(clause(patternValue, [handler predicate
            // values]), [body predicate values])` — the Catch arm's shape,
            // send-side (ADR-0034/0044). It never *runs* from a value.
            let pv = materialize(subst, pattern)?;
            let mut hb = im::Vector::new();
            for g in handler_body {
                hb.push_back(predicate_value(subst, g)?);
            }
            let mut bs = im::Vector::new();
            for g in body {
                bs.push_back(predicate_value(subst, g)?);
            }
            Some(Value::box_(
                crate::idents::id("provide"),
                vec![
                    Value::box_(crate::idents::CLAUSE, vec![pv, Value::list(hb)]),
                    Value::list(bs),
                ],
            ))
        }
        Predicate::HandlerExit { .. } => {
            // Unreachable: the marker exists only inside a running send
            // splice, never in clause data (lowering never produces it —
            // the Witness discipline).
            debug_assert!(false, "HandlerExit in clause data");
            None
        }
        Predicate::ProvideExit { .. } => {
            // Same discipline as HandlerExit.
            debug_assert!(false, "ProvideExit in clause data");
            None
        }
        Predicate::Define { name, clause } => {
            // A definition inside a clause viewed as *data* materializes as
            // its documented box (language.md § Clause literals — the named
            // form desugars to `clause(name(params), [...predicates...])`):
            // parameters under a box headed by the clause name. Materializing
            // never registers — registration happens only when the machine
            // runs the predicate. (The stored clause now carries the same head box
            // in its `head` field, so materializing the stored term and this
            // hand-construction agree.)
            let Term::Clause { params, body, .. } = clause else {
                // Unreachable: lowering guarantees `Term::Clause` (debug-
                // asserted at the machine). None = predicate failure.
                return None;
            };
            let mut ps = im::Vector::new();
            for p in params {
                ps.push_back(materialize(subst, p)?);
            }
            let mut gs = im::Vector::new();
            for g in body {
                gs.push_back(predicate_value(subst, g)?);
            }
            Some(Value::box_(
                crate::idents::CLAUSE,
                vec![
                    Value::box_(crate::idents::id(name), ps),
                    Value::list(gs),
                    // Capture pairs (ADR-0033): definitions are
                    // definition-like — no captures.
                    Value::list(im::Vector::new()),
                ],
            ))
        }
    }
}

/// Chase variable bindings along the spine until an unbound var or a
/// non-var. The result may still be an unbound var leaf; variables *inside*
/// the returned structure are not chased (they are unresolved leaves —
/// binding happens through `subst`, never by rewriting values). For fully
/// resolved output (solution display) use [`resolve_value`].
pub fn deref_value(subst: &Subst, v: &Value) -> Value {
    let mut cur = v.clone();
    while let ValueData::Var { id: Some(id), .. } = &*cur.0 {
        match subst.get(id) {
            Some(bound) => cur = bound.clone(),
            None => return cur,
        }
    }
    cur
}

/// Fully resolve a value: chase the spine like [`deref_value`] and recurse
/// into box items and map entries, so variables bound *after* a
/// unification still show their final bindings (`a = foo(b, b), b = 2`
/// reports `a = foo(2, 2)`, not `foo(_, _)`). Unbound leaves stay
/// `var_trail` and render `_`. Termination is guaranteed by the occurs
/// check being on — the substitution can never be cyclic.
pub fn resolve_value(subst: &Subst, v: &Value) -> Value {
    match &*v.0 {
        ValueData::Var { id: Some(_), .. } => {
            let d = deref_value(subst, v);
            if matches!(&*d.0, ValueData::Var { .. }) {
                d // bottomed out at an unbound leaf
            } else {
                resolve_value(subst, &d)
            }
        }
        // id-less vars are unbindable and never arise in phase 1; pass through
        ValueData::Var { id: None, .. } => v.clone(),
        ValueData::Box { id, items } => {
            let resolved: im::Vector<Value> =
                items.iter().map(|i| resolve_value(subst, i)).collect();
            Value::box_(*id, resolved)
        }
        ValueData::Map(m) => {
            let mut out = im::OrdMap::new();
            for (k, val) in m.iter() {
                // Keys were ground-checked at insertion (ADR-0004), so
                // resolution cannot merge keys; should that ever change,
                // insert-overwrite is the collapse rule (identical box keys
                // denote one key).
                let rk = resolve_value(subst, k);
                let rv = val.as_ref().map(|v| resolve_value(subst, v));
                out.insert(rk, rv);
            }
            Value::map(out)
        }
        _ => v.clone(),
    }
}

/// True when the value contains no unresolved variable leaf anywhere.
/// Callers use this for ADR-0004 key groundness *after* materialization:
/// every subst-resolvable var is already resolved, so any remaining var leaf
/// (id-carrying or not) is a bindable/unresolved variable. `map.collect`
/// shares it for its per-solution key check (a non-ground key contributes
/// nothing — ADR-0004's dynamic insertion failure).
pub(crate) fn resolved(subst: &Subst, v: &Value) -> bool {
    match &*v.0 {
        ValueData::Var { .. } => false,
        ValueData::Box { items, .. } => items.iter().all(|i| resolved(subst, i)),
        ValueData::Map(m) => m.iter().all(|(k, val)| {
            resolved(subst, k) && val.as_ref().map(|v| resolved(subst, v)).unwrap_or(true)
        }),
        _ => true,
    }
}

/// True when the value is storable in the transaction-log sense: a var leaf
/// must carry a SCOPED id (the stored id space — ADR-0059 decision 5's high
/// bit), the discriminator between a stored varref (ground, storable data —
/// a parsed clause value's variables) and a live unmaterialized variable (a
/// trail from the running substitution — unscoped, never storable). This is
/// the write gates' check, not `resolved()`: the define migration (ADR-0063
/// decision 5) gave varrefs-as-data their first producer, retiring the old
/// premise that any surviving var leaf is unmaterialized. The store's own
/// `ground()` stays as the final gate; this decides the predicate-layer
/// rejection so an unbound trail still throws while parsed code commits.
pub(crate) fn storable(v: &Value) -> bool {
    match &*v.0 {
        ValueData::Var { id: Some(id), .. } => id.as_u64() & 0x8000_0000_0000_0000 != 0,
        ValueData::Var { id: None, .. } => false,
        ValueData::Box { items, .. } => items.iter().all(storable),
        ValueData::Map(m) => m
            .iter()
            .all(|(k, val)| storable(k) && val.as_ref().map(storable).unwrap_or(true)),
        _ => true,
    }
}

/// Unify two materialized values, mutating `subst` on success. On failure no
/// partial bindings persist beyond what the caller snapshots — the machine
/// wraps every call in an `im` snapshot, and `!=` takes its own throwaway
/// snapshot.
pub fn unify_values(subst: &mut Subst, a: &Value, b: &Value) -> bool {
    let a = deref_value(subst, a);
    let b = deref_value(subst, b);
    match (&*a.0, &*b.0) {
        (ValueData::Var { id: Some(ia), .. }, ValueData::Var { id: Some(ib), .. }) => {
            if ia == ib {
                true
            } else {
                subst.insert(ia.clone(), b.clone());
                true
            }
        }
        (ValueData::Var { id: Some(ia), .. }, _) => {
            if occurs(subst, ia, &b) {
                false
            } else {
                subst.insert(ia.clone(), b.clone());
                true
            }
        }
        (_, ValueData::Var { id: Some(ib), .. }) => {
            if occurs(subst, ib, &a) {
                false
            } else {
                subst.insert(ib.clone(), a.clone());
                true
            }
        }
        // A bindable var with no id cannot arise from phase-1 lowering
        // (every IR var carries a VarId); it is never unifiable.
        (ValueData::Var { id: None, .. }, _) | (_, ValueData::Var { id: None, .. }) => false,
        (ValueData::Int(x), ValueData::Int(y)) => x == y,
        // Floats unify by the value ordering (ADR-0026(6)): total_cmp Equal,
        // NaN included (canonical — one payload since Value::float
        // canonicalizes; `nan = nan` succeeds). Deliberately NOT IEEE `==`:
        // that strict reading is the separate `==` predicate (zeros collapse
        // there, `-0.0 == 0.0`, while the ordering distinguishes them).
        (ValueData::Float(x), ValueData::Float(y)) => x.total_cmp(y) == std::cmp::Ordering::Equal,
        (ValueData::String(x), ValueData::String(y)) => x == y,
        (ValueData::Bytes(x), ValueData::Bytes(y)) => x == y,
        (ValueData::Box { id: ia, items: sa }, ValueData::Box { id: ib, items: sb }) => {
            // Box identity is id identity (name identity, ADR-0004); items
            // unify pairwise, same length required.
            ia == ib
                && sa.len() == sb.len()
                && sa
                    .iter()
                    .zip(sb.iter())
                    .all(|(x, y)| unify_values(subst, x, y))
        }
        (ValueData::Map(ma), ValueData::Map(mb)) => {
            // ADR-0022(c) placeholder for question #31: equal key sets,
            // pairwise values; any non-ground key on either side fails.
            if ma.len() != mb.len() {
                return false;
            }
            if !ma.iter().chain(mb.iter()).all(|(k, _)| resolved(subst, k)) {
                return false;
            }
            for (ka, va) in ma.iter() {
                match mb.get(ka) {
                    None => return false,
                    Some(vb) => match (va, vb) {
                        (None, None) => {}
                        (Some(x), Some(y)) => {
                            if !unify_values(subst, x, y) {
                                return false;
                            }
                        }
                        _ => return false,
                    },
                }
            }
            true
        }
        // Map vs non-map, box vs non-box, strict numerics across types: fail.
        _ => false,
    }
}

/// Unify a pattern `Term` against a materialized `Value` (the catch
/// handler's head against a thrown payload, phase ④). Materialize the
/// pattern against `subst` (bound vars resolve; unbound ones become
/// trail-var leaves — the same discipline as `call_clause`'s param unify)
/// and hand both sides to [`unify_values`], which binds through the shared
/// occurs check. `None` (a map-shaped pattern whose key is non-ground)
/// fails per ADR-0004 — the same reading `unify2` takes. Thrown payloads
/// may carry trail vars; because there is no renaming, a pattern var and a
/// same-id payload var **alias** (variable identity is preserved across a
/// throw — the phase-④ pin: Prolog's ball reading). Never stretch
/// `value_to_term` here — it `debug_assert`s id-less var leaves and is the
/// Value→Term direction this wrapper doesn't need. Patterns are never
/// clause-shaped (lowering accepts only a box head or a bare variable), so
/// no `Term::Clause` arm is needed; a thrown clause *value* unifies as the
/// ordinary box it is.
pub(crate) fn unify_term_value(subst: &mut Subst, term: &Term, value: &Value) -> bool {
    let Some(v) = materialize(subst, term) else {
        return false;
    };
    unify_values(subst, &v, value)
}

/// Occurs check (ADR-0022(c): on): does `target` occur anywhere inside `v`,
/// chasing bindings? Cyclic terms cannot be constructed with persistent
/// collections, and `X = foo(X)` would loop the walker — hence no flag.
fn occurs(subst: &Subst, target: &VarId, v: &Value) -> bool {
    match &*v.0 {
        ValueData::Var { id: Some(_), .. } => {
            let d = deref_value(subst, v);
            match &*d.0 {
                // deref bottomed out at an unbound leaf: compare ids
                ValueData::Var { id: Some(xid), .. } => xid == target,
                _ => occurs(subst, target, &d),
            }
        }
        // id-less vars are never bindable and contain no slot to occur in
        ValueData::Var { id: None, .. } => false,
        ValueData::Box { items, .. } => items.iter().any(|i| occurs(subst, target, i)),
        ValueData::Map(m) => m.iter().any(|(k, val)| {
            occurs(subst, target, k)
                || val
                    .as_ref()
                    .map(|v| occurs(subst, target, v))
                    .unwrap_or(false)
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(name: &str) -> Term {
        Term::Var {
            name: Some(name.into()),
            id: VarId::fresh(),
        }
    }

    fn tbox(head: &str, items: Vec<Term>) -> Term {
        Term::Box {
            head: crate::idents::id(head),
            items,
        }
    }

    #[test]
    fn occurs_check_rejects_self_embedding() {
        let mut subst = Subst::default();
        let x = var("x");
        let xv = materialize(&subst, &x).unwrap();
        // X = foo(X) fails, and binds nothing
        let foo_x = tbox("foo", vec![x.clone()]);
        let fv = materialize(&subst, &foo_x).unwrap();
        assert!(!unify_values(&mut subst, &xv, &fv));
        assert!(subst.is_empty());
        // X = foo(Y) succeeds
        let foo_y = tbox("foo", vec![var("y")]);
        let fy = materialize(&subst, &foo_y).unwrap();
        assert!(unify_values(&mut subst, &xv, &fy));
    }

    #[test]
    fn var_chains_chase_to_the_final_binding() {
        let mut subst = Subst::default();
        let x = var("x");
        let y = var("y");
        let (xv, yv) = (
            materialize(&subst, &x).unwrap(),
            materialize(&subst, &y).unwrap(),
        );
        assert!(unify_values(&mut subst, &xv, &yv)); // x → y
        // x = 3 now binds y through the chain
        let xv2 = materialize(&subst, &x).unwrap();
        assert!(unify_values(&mut subst, &xv2, &Value::int(3)));
        let yv2 = deref_value(&subst, &materialize(&subst, &y).unwrap());
        assert_eq!(yv2, Value::int(3));
    }

    #[test]
    fn box_id_mismatch_fails() {
        let mut subst = Subst::default();
        let a = materialize(&subst, &tbox("foo", vec![Term::Int(1)])).unwrap();
        let b = materialize(&subst, &tbox("bar", vec![Term::Int(1)])).unwrap();
        assert!(!unify_values(&mut subst, &a, &b));
        // same id, differing arity
        let c = materialize(&subst, &tbox("foo", vec![Term::Int(1), Term::Int(2)])).unwrap();
        assert!(!unify_values(&mut subst, &a, &c));
        // same id and items unify
        let d = materialize(&subst, &tbox("foo", vec![Term::Int(1)])).unwrap();
        assert!(unify_values(&mut subst, &a, &d));
    }

    #[test]
    fn map_unification_placeholder_stance() {
        fn mv(subst: &Subst, t: &Term) -> Value {
            materialize(subst, t).unwrap()
        }
        let kv = |k: i64, v: Option<i64>| Term::Map {
            entries: vec![(Term::Int(k), v.map(Term::Int))],
        };
        let mut subst = Subst::default();
        // equal keys, values unify
        let (ka, kb) = (mv(&subst, &kv(1, Some(2))), mv(&subst, &kv(1, Some(2))));
        assert!(unify_values(&mut subst, &ka, &kb));
        // differing keys fail
        let (kc, kd) = (mv(&subst, &kv(1, None)), mv(&subst, &kv(2, None)));
        assert!(!unify_values(&mut subst, &kc, &kd));
        // differing value counts for the same key fail
        let (ke, kf) = (mv(&subst, &kv(1, None)), mv(&subst, &kv(1, Some(1))));
        assert!(!unify_values(&mut subst, &ke, &kf));
        // map vs non-map fails
        let kg = mv(&subst, &kv(1, None));
        assert!(!unify_values(&mut subst, &kg, &Value::int(1)));
        // a non-ground key fails, on whichever side it appears (ADR-0004;
        // question #31 placeholder): a term-side `{X => 1}` cannot even be
        // materialized...
        let x_key = Term::Map {
            entries: vec![(var("x"), Some(Term::Int(1)))],
        };
        assert_eq!(materialize(&subst, &x_key), None);
        // ...and a value-side map with an unresolved var key fails unification
        let mut with_var_key = im::OrdMap::new();
        with_var_key.insert(Value::var("x".into()), Some(Value::int(1)));
        let mut ground = im::OrdMap::new();
        ground.insert(Value::int(1), Some(Value::int(2)));
        assert!(!unify_values(
            &mut subst,
            &Value::map(with_var_key),
            &Value::map(ground)
        ));
        // materializing a map with a `_` key fails outright
        let underscore_key = Term::Map {
            entries: vec![(
                Term::Var {
                    name: None,
                    id: VarId::fresh(),
                },
                None,
            )],
        };
        assert_eq!(materialize(&subst, &underscore_key), None);
    }

    #[test]
    fn strict_numerics_and_atoms() {
        let mut subst = Subst::default();
        assert!(unify_values(&mut subst, &Value::int(1), &Value::int(1)));
        assert!(!unify_values(&mut subst, &Value::int(1), &Value::int(2)));
        assert!(unify_values(
            &mut subst,
            &Value::string("a".into()),
            &Value::string("a".into())
        ));
        assert!(!unify_values(
            &mut subst,
            &Value::string("a".into()),
            &Value::string("b".into())
        ));
        // int never unifies across types (strict; box vs int here)
        assert!(!unify_values(
            &mut subst,
            &Value::int(1),
            &Value::string("1".into())
        ));
    }

    #[test]
    fn materialization_resolves_and_collapses_keys() {
        let mut subst = Subst::default();
        let x = var("x");
        let xv = materialize(&subst, &x).unwrap();
        assert!(unify_values(&mut subst, &xv, &Value::int(7)));
        // {x => 1} materializes to {7 => 1}
        let t = Term::Map {
            entries: vec![(x.clone(), Some(Term::Int(1)))],
        };
        let v = materialize(&subst, &t).unwrap();
        let mut expect = im::OrdMap::new();
        expect.insert(Value::int(7), Some(Value::int(1)));
        assert_eq!(v, Value::map(expect));
        // duplicate materialized keys collapse to one entry (ADR-0004)
        let y = var("y");
        let yv = materialize(&subst, &y).unwrap();
        assert!(unify_values(&mut subst, &yv, &Value::int(7)));
        let dup = Term::Map {
            entries: vec![(x, Some(Term::Int(1))), (y, Some(Term::Int(1)))],
        };
        let v = materialize(&subst, &dup).unwrap();
        assert_eq!(v.resolve_map().unwrap().len(), 1);
    }

    #[test]
    fn resolve_value_chases_bindings_inside_structures() {
        let mut subst = Subst::default();
        let b = var("b");
        // a = foo(b, b): a's binding holds unresolved b leaves
        let a = var("a");
        let av = materialize(&subst, &a).unwrap();
        let foo_bb = materialize(&subst, &tbox("foo", vec![b.clone(), b.clone()])).unwrap();
        assert!(unify_values(&mut subst, &av, &foo_bb));
        // before b is bound, the leaves render unresolved
        let a_bound = subst.get(&var_id(&a)).cloned().unwrap();
        assert_eq!(
            resolve_value(&subst, &a_bound)
                .resolve_box()
                .unwrap()
                .1
                .iter()
                .map(|v| v.type_name().to_string())
                .collect::<Vec<_>>(),
            vec!["var", "var"]
        );
        // b = 2 — a deep resolve now shows foo(2, 2)
        let bv = materialize(&subst, &b).unwrap();
        assert!(unify_values(&mut subst, &bv, &Value::int(2)));
        let resolved = resolve_value(&subst, &a_bound);
        assert_eq!(
            resolved,
            Value::box_(crate::idents::id("foo"), vec![Value::int(2), Value::int(2)])
        );
        // unbound leaves stay unresolved (render _)
        let c = var("c");
        let list_c = Value::list(vec![materialize(&subst, &c).unwrap()]);
        assert!(matches!(
            &*resolve_value(&subst, &list_c).0,
            crate::value::ValueData::Box { items, .. } if matches!(&*items[0].0, crate::value::ValueData::Var { .. })
        ));
        // deep resolve of a var bound through a var chain
        let y = var("y");
        let yv = materialize(&subst, &y).unwrap();
        assert!(unify_values(&mut subst, &yv, &Value::int(9)));
        assert_eq!(resolve_value(&subst, &yv), Value::int(9));
    }

    /// The VarId of a term-level var (test helper).
    fn var_id(t: &Term) -> crate::value::VarId {
        match t {
            Term::Var { id, .. } => id.clone(),
            other => panic!("expected a var term, got {other:?}"),
        }
    }

    #[test]
    fn unify_term_value_matrix() {
        // phase ④: the catch handler's head pattern against a thrown payload
        let mut subst = Subst::default();
        // pattern var ← ground payload
        let pat = var("m");
        assert!(unify_term_value(&mut subst, &pat, &Value::int(42)));
        assert_eq!(materialize(&subst, &pat), Some(Value::int(42)));
        // bound pattern term ← payload (the box folding its bound param)
        let bar_m = tbox("bar", vec![pat.clone()]);
        assert!(unify_term_value(
            &mut subst,
            &bar_m,
            &Value::box_(crate::idents::id("bar"), vec![Value::int(42)])
        ));
        // shape mismatch bubbles (no match)
        let mut s2 = Subst::default();
        assert!(!unify_term_value(
            &mut s2,
            &tbox("bar", vec![var("m")]),
            &Value::int(1)
        ));
        // arity mismatch bubbles
        assert!(!unify_term_value(
            &mut s2,
            &tbox("bar", vec![var("m")]),
            &Value::box_(crate::idents::id("bar"), vec![Value::int(1), Value::int(2)])
        ));
        // head mismatch bubbles
        assert!(!unify_term_value(
            &mut s2,
            &tbox("bar", vec![var("m")]),
            &Value::box_(crate::idents::id("baz"), vec![Value::int(1)])
        ));
        // nested boxes and maps unify structurally
        let mut s3 = Subst::default();
        let inner = var("v");
        let pat_map = Term::Map {
            entries: vec![(Term::Int(1), Some(inner.clone()))],
        };
        let payload = Value::box_(
            crate::idents::id("wrap"),
            vec![Value::map({
                let mut m = im::OrdMap::new();
                m.insert(Value::int(1), Some(Value::string("x".into())));
                m
            })],
        );
        assert!(unify_term_value(
            &mut s3,
            &tbox("wrap", vec![pat_map.clone()]),
            &payload
        ));
        assert_eq!(
            materialize(&s3, &inner),
            Some(Value::string("x".into())),
            "nested pattern var bound through box + map"
        );
        // a non-ground map key fails per ADR-0004 (materialization None)
        let mut s4 = Subst::default();
        let bad_key = Term::Map {
            entries: vec![(var("k"), Some(Term::Int(1)))],
        };
        assert!(!unify_term_value(&mut s4, &bad_key, &Value::int(1)));
        // occurs check: pattern var inside its own payload fails, binds nothing
        let mut s5 = Subst::default();
        let x = var("x");
        let xv = materialize(&s5, &x).unwrap();
        assert!(!unify_term_value(
            &mut s5,
            &x,
            &Value::box_(crate::idents::id("foo"), vec![xv])
        ));
        assert!(s5.is_empty());
        // the identity pin: a payload carrying a trail var ALIASES the
        // pattern var (no rename, no copy — binding one binds the other)
        let mut s6 = Subst::default();
        let err = var("err");
        let what = Value::var_trail("what".into(), VarId::fresh());
        assert!(unify_term_value(&mut s6, &err, &what));
        // err is now the same slot as what: binding err binds what
        let err_v = materialize(&s6, &err).unwrap();
        assert!(unify_values(&mut s6, &err_v, &Value::int(7)));
        assert_eq!(deref_value(&s6, &what), Value::int(7));
    }

    #[test]
    fn catch_goal_materializes_as_the_catch_call_box_and_renames_whole() {
        // phase ④: a Catch inside a clause viewed as *data* materializes as
        // its call box — catch(clause(bar(m), [predicate values]), [body predicate
        // values]) — and a clause call alpha-renames a Catch like anything
        // else: the pattern and both predicate vectors rename with the shared
        // map, so enclosing-scope co-reference survives the call
        let subst = Subst::default();
        let m = var("m");
        let catch = Predicate::Catch {
            pattern: tbox("bar", vec![m.clone()]),
            handler_body: vec![Predicate::Call {
                head: "=".into(),
                args: vec![var("x"), m.clone()],
            }],
            body: vec![Predicate::Call {
                head: "throw".into(),
                args: vec![m.clone()],
            }],
        };
        let clause = Term::Clause {
            head: None,
            params: vec![var("out")],
            body: vec![catch],
            capture_slots: Vec::new(),
            captures: Vec::new(),
        };
        // materialize: the catch call box with the handler-as-clause shape
        let v = materialize(&subst, &clause).unwrap();
        let (id, items) = v.resolve_box().unwrap();
        assert_eq!(id, crate::idents::CLAUSE);
        let (_, body) = items[1].resolve_box().unwrap();
        assert_eq!(body.len(), 1);
        let (catch_head, catch_items) = body[0].resolve_box().unwrap();
        assert_eq!(catch_head, crate::idents::id("catch"));
        assert_eq!(catch_items.len(), 2);
        let (h0, i0) = catch_items[0].resolve_box().unwrap();
        assert_eq!(h0, crate::idents::CLAUSE, "the handler is a clause box");
        let (pat_head, _) = i0[0].resolve_box().unwrap();
        assert_eq!(pat_head, crate::idents::id("bar"));
        let (h1, i1) = catch_items[1].resolve_box().unwrap();
        assert_eq!(h1, crate::idents::LIST);
        assert_eq!(i1.len(), 1, "one body predicate value");
        // rename: one shared map covers pattern + handler body + body — the
        // co-referential m stays co-referential (one fresh id everywhere)
        let mut map = std::collections::HashMap::new();
        let renamed = crate::interp::machine::rename_term(&mut map, &clause);
        let Term::Clause { body: rb, .. } = &renamed else {
            panic!("expected a clause term")
        };
        let Predicate::Catch {
            pattern,
            handler_body,
            body,
        } = &rb[0]
        else {
            panic!("expected Catch")
        };
        let Term::Box {
            items: pat_items, ..
        } = pattern
        else {
            panic!("expected a box pattern")
        };
        let Term::Var { id: pat_id, .. } = &pat_items[0] else {
            panic!("expected a var")
        };
        let Predicate::Call { args, .. } = &handler_body[0] else {
            panic!("expected a call")
        };
        let Term::Var { id: hb_id, .. } = &args[1] else {
            panic!("expected a var")
        };
        let Predicate::Call { args, .. } = &body[0] else {
            panic!("expected a call")
        };
        let Term::Var { id: body_id, .. } = &args[0] else {
            panic!("expected a var")
        };
        assert_eq!(pat_id, hb_id);
        assert_eq!(pat_id, body_id, "one shared fresh id across all three");
        assert_ne!(pat_id, &m_id_of(&m), "renamed away from the original");
    }

    /// The VarId of a term-level var (test helper).
    fn m_id_of(t: &Term) -> crate::value::VarId {
        match t {
            Term::Var { id, .. } => id.clone(),
            other => panic!("expected a var term, got {other:?}"),
        }
    }

    #[test]
    fn clause_materializes_to_the_documented_box() {
        let subst = Subst::default();
        let p = var("out");
        let clause = Term::Clause {
            head: None,
            params: vec![p.clone()],
            capture_slots: Vec::new(),
            captures: Vec::new(),
            body: vec![
                Predicate::Call {
                    head: ">=".into(),
                    args: vec![p.clone(), Term::Int(0)],
                },
                Predicate::Call {
                    head: "<".into(),
                    args: vec![p.clone(), Term::Int(10)],
                },
            ],
        };
        let v = materialize(&subst, &clause).unwrap();
        let (id, items) = v.resolve_box().unwrap();
        assert_eq!(id, crate::idents::CLAUSE);
        assert_eq!(
            items.len(),
            3,
            "params, predicates, capture pairs (ADR-0033)"
        );
        let (params_head, _) = items[0].resolve_box().unwrap();
        assert_eq!(params_head, crate::idents::LIST);
        // body predicates materialize as their operator boxes
        let (_, body) = items[1].resolve_box().unwrap();
        let (first_goal_head, _) = body[0].resolve_box().unwrap();
        assert_eq!(first_goal_head, crate::idents::id(">="));
    }

    #[test]
    fn if_else_goal_materializes_as_the_try_then_else_call_box() {
        // an IfElse inside a clause viewed as *data* materializes as its
        // call box — try_then_else(tryBlock, thenBlock, elseBlock), three
        // list items, each block a list of predicate values (the Conj
        // precedent). It never *runs* from a value.
        let subst = Subst::default();
        let a = var("a");
        let if_else = Predicate::IfElse {
            try_predicates: vec![Predicate::Call {
                head: ">".into(),
                args: vec![a.clone(), Term::Int(0)],
            }],
            then_predicates: vec![Predicate::Call {
                head: "=".into(),
                args: vec![a.clone(), Term::Str("pos".into())],
            }],
            else_predicates: vec![],
        };
        let clause = Term::Clause {
            head: None,
            params: vec![a.clone()],
            body: vec![if_else],
            capture_slots: Vec::new(),
            captures: Vec::new(),
        };
        let v = materialize(&subst, &clause).unwrap();
        let (id, items) = v.resolve_box().unwrap();
        assert_eq!(id, crate::idents::CLAUSE);
        let (_, body) = items[1].resolve_box().unwrap();
        assert_eq!(body.len(), 1);
        let (head, blocks) = body[0].resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("try_then_else"));
        assert_eq!(blocks.len(), 3);
        for block in &blocks {
            let (block_head, _) = block.resolve_box().unwrap();
            assert_eq!(block_head, crate::idents::LIST);
        }
        let (_, try_block) = blocks[0].resolve_box().unwrap();
        let (predicate_head, _) = try_block[0].resolve_box().unwrap();
        assert_eq!(predicate_head, crate::idents::id(">"));
        // the empty else block is an empty list
        let (_, else_block) = blocks[2].resolve_box().unwrap();
        assert!(else_block.is_empty());
    }

    #[test]
    fn define_goal_materializes_as_the_named_clause_box() {
        // a `Predicate::Define` inside a clause viewed as *data* materializes to
        // its documented box (language.md § Clause literals — the named form
        // desugars to `clause(name(params), [...])`): the parameters under a
        // box headed by the clause name. Materializing never registers —
        // registration happens only when the machine runs the predicate.
        let subst = Subst::default();
        let x = var("x");
        let define = Predicate::Define {
            name: "inner".into(),
            clause: Term::Clause {
                head: None,
                params: vec![x.clone()],
                body: vec![Predicate::Call {
                    head: "ok".into(),
                    args: vec![],
                }],
                capture_slots: Vec::new(),
                captures: Vec::new(),
            },
        };
        let outer = Term::Clause {
            head: None,
            params: vec![x.clone()],
            body: vec![define],
            capture_slots: Vec::new(),
            captures: Vec::new(),
        };
        let v = materialize(&subst, &outer).unwrap();
        let (id, items) = v.resolve_box().unwrap();
        assert_eq!(id, crate::idents::CLAUSE);
        // outer's params stay a plain list (anonymous clause literal form)
        let (outer_params_head, _) = items[0].resolve_box().unwrap();
        assert_eq!(outer_params_head, crate::idents::LIST);
        // the Define predicate in the body: clause(inner(x), [ok()])
        let (_, body) = items[1].resolve_box().unwrap();
        assert_eq!(body.len(), 1);
        let (inner_head, inner_items) = body[0].resolve_box().unwrap();
        assert_eq!(inner_head, crate::idents::CLAUSE);
        let (named_head, named_params) = inner_items[0].resolve_box().unwrap();
        assert_eq!(named_head, crate::idents::id("inner"));
        assert_eq!(named_params.len(), 1);
        let (_, inner_body) = inner_items[1].resolve_box().unwrap();
        let (ok_head, _) = inner_body[0].resolve_box().unwrap();
        assert_eq!(ok_head, crate::idents::id("ok"));
    }
}
