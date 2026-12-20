//! The statically-defined core ident vocabulary.
//!
//! Each core ident's database id is a UUIDv5 name derived from the fixed
//! Mentaculus namespace: `id(name) == uuid::Uuid::new_v5(&MENTACULUS_NS,
//! name.as_bytes())`. The ids are stable across processes and machines and
//! recomputable from the name, so the name→id map can be seeded into the
//! database as real `db.ident` datoms without any drift between code
//! constants and stored data.
//!
//! The namespace constant is immutable — it anchors identity for every core
//! ident forever; changing it or an ident's name string changes the id and
//! orphans stored data.

/// The fixed Mentaculus UUIDv5 namespace. Never change this value.
pub const MENTACULUS_NS: uuid::Uuid = uuid::uuid!("7d3a1c2e-5b8f-4a6d-9e0c-1f2b3a4c5d6e");

/// Derive an ident id from its name — the single derivation point for
/// name→id lookups.
pub fn id(name: &str) -> uuid::Uuid {
    uuid::Uuid::new_v5(&MENTACULUS_NS, name.as_bytes())
}

/// `db.ident` — maps human-readable names to database ids.
pub const DB_IDENT: uuid::Uuid = uuid::uuid!("ef7ffc56-c67d-59dc-95da-0747129cfcce");
/// `list` — head ident of list boxes (`[a, b, c]` ≡ `list(a, b, c)`).
pub const LIST: uuid::Uuid = uuid::uuid!("4589a49b-e490-5982-99ba-c2e6bdf3ecf9");
/// `clause`.
pub const CLAUSE: uuid::Uuid = uuid::uuid!("bc4cf83f-aaf8-5631-9ef8-87e8ba72af83");
/// `splat`.
pub const SPLAT: uuid::Uuid = uuid::uuid!("73cba93a-8d89-50d3-ab09-1f3fa77f3434");
/// `db.tx.command` — attribute of the per-transaction command datom.
pub const DB_TX_COMMAND: uuid::Uuid = uuid::uuid!("68dfcc4f-d5f3-5cee-b3ff-3d57f3e45a40");
/// `db.tx.at` — attribute of the per-transaction commit timestamp datom
/// (unix milliseconds, stamped at commit; ADR-0206).
pub const DB_TX_AT: uuid::Uuid = uuid::uuid!("f37b28d9-3a0a-5009-a381-34efbb0be7ef");
/// `db.tx.group` — attribute of the per-transaction group-token datom
/// (optional transaction metadata; ADR-0265).
pub const DB_TX_GROUP: uuid::Uuid = uuid::uuid!("142bf2a8-92e8-5a77-8502-bf6cf7662505");
/// `db.constraint` — attribute holding constraint values on an attr entity:
/// `db.constraint(db.constraint.unique())` declares the attr's constraints.
pub const DB_CONSTRAINT: uuid::Uuid = uuid::uuid!("ed30e743-e05e-593f-8b3f-46afe4986a34");
/// `db.constraint.one` — constraint value: at most one value per
/// entity/attr, enforced by explicit retraction (ADR-0009).
pub const DB_CONSTRAINT_ONE: uuid::Uuid = uuid::uuid!("df22c821-a7ca-5e48-b362-0bf7ae521784");
/// `predicate` — attribute holding a clause value: the code-in-DB attr the
/// dispatch fallback executes (ADR-0025; ADR-0048). Core-seeded since
/// stage 3: definitions transact in a bare session, before any glossary load.
pub const PREDICATE: uuid::Uuid = uuid::uuid!("89029206-54e0-5939-8881-61a3693f4c6e");
/// `db.error.message` — attribute holding a clause value: the standard error
/// case's message implementation (the interface-method pattern made
/// literal — computed, never stored; ADR-0016, ADR-0048's message-table
/// migration). The boundary renderer reads it; the boot seeds carry
/// bare-session parity.
pub const DB_ERROR_MESSAGE: uuid::Uuid = uuid::uuid!("62528024-6c65-51af-99ca-420771f7503f");
/// `db.constraint.unique` — constraint value: value unique across entities,
/// enforced by lookup-before-commit via AVET.
pub const DB_CONSTRAINT_UNIQUE: uuid::Uuid = uuid::uuid!("47827c7a-3aed-56b9-9b55-853a827cefe9");
/// `db.index` — attribute holding index-membership values on an attr entity.
pub const DB_INDEX: uuid::Uuid = uuid::uuid!("88354de3-51ff-5ce4-983e-bc0a67178669");
/// `db.index.avet` — index value: AVET maintained for this attr. Deliberately
/// no `db.index.eavt`/`aevt`/`vaet` consts: EAVT/AEVT are always on and VAET
/// is ref-value-driven, so only the opt-in kind needs a name (matching
/// ADR-0007's index kinds minus the unconditional ones).
pub const DB_INDEX_AVET: uuid::Uuid = uuid::uuid!("d578464f-0a8f-59d3-9d6d-ba909bf690c5");
/// `db.attr.type` — attribute holding the attr's type expression. Added so
/// metadata reads are uniform; *enforcement* of types stays out of scope.
pub const DB_ATTR_TYPE: uuid::Uuid = uuid::uuid!("9c8caff9-e814-51c1-878c-5ca8675837d6");
/// `db.attr` — the schema marker box's head: `db.schema(db.attr())` on an
/// entity is what makes it a recorded attr (the schema machinery's reading,
/// and — ADR-0121 — the attr-pattern lowering's head table). The derivation
/// id is the *bare-session* fallback: `db.attr` is not a reserved ident, so
/// a glossary that pins its id in source re-points resolution through the
/// `db.ident` record — the marker probe (`Checkout::recorded_attr_ids`)
/// follows that record and falls back to this constant only when none
/// exists.
pub const DB_ATTR: uuid::Uuid = uuid::uuid!("3bd1e7b7-e562-5355-abc5-65f79b7d6332");
/// `db.schema` — attribute holding schema-membership values on an entity:
/// `db.schema(color.theme())` makes the entity a member of the `color.theme`
/// schema.
pub const DB_SCHEMA: uuid::Uuid = uuid::uuid!("be5d8d95-1b67-5297-ad7c-d079b6be0a24");
/// `db.schema.extends` — attribute holding an extends edge on a schema
/// entity; members of the extending schema are (transitively) members of the
/// extended schema.
pub const DB_SCHEMA_EXTENDS: uuid::Uuid = uuid::uuid!("5522fd1d-0e24-57e8-91ad-313283b5eedc");
/// `db.schema.attr_required` — attribute holding required-attr values on a
/// schema entity: `db.schema.attr_required(color.background())` requires
/// every member of the schema to carry at least one value of the attr.
pub const DB_SCHEMA_ATTR_REQUIRED: uuid::Uuid = uuid::uuid!("bfdcab86-eea1-5c07-b5a3-c7e69460a6d8");
/// `ok` — the ok/fail value triple's success box head (stdlib.md "Booleans,
/// options, and results"). A core ident so stored literals (glossary tests,
/// loaded data) and machine-constructed values share one id — a fork would
/// make `test.eq(v, ok(10))` fail against a constructed `ok(10)`.
pub const OK: uuid::Uuid = uuid::uuid!("78d328a4-b6af-5124-b84f-51e506ac5c99");
/// `fail` — the ok/fail value triple's failure/empty box head; see [`OK`].
pub const FAIL: uuid::Uuid = uuid::uuid!("b0bd6219-d853-5884-a4b1-4c82ce5e9beb");

/// Every core ident as (name, id) pairs — the single source the seeding
/// loop and tests iterate. Adding an ident later is one const plus one row.
pub const ALL: [(&str, uuid::Uuid); 20] = [
    ("db.ident", DB_IDENT),
    ("predicate", PREDICATE),
    ("db.error.message", DB_ERROR_MESSAGE),
    ("list", LIST),
    ("clause", CLAUSE),
    ("splat", SPLAT),
    ("db.tx.command", DB_TX_COMMAND),
    ("db.tx.at", DB_TX_AT),
    ("db.tx.group", DB_TX_GROUP),
    ("db.constraint", DB_CONSTRAINT),
    ("db.constraint.one", DB_CONSTRAINT_ONE),
    ("db.constraint.unique", DB_CONSTRAINT_UNIQUE),
    ("db.index", DB_INDEX),
    ("db.index.avet", DB_INDEX_AVET),
    ("db.attr.type", DB_ATTR_TYPE),
    ("db.schema", DB_SCHEMA),
    ("db.schema.extends", DB_SCHEMA_EXTENDS),
    ("db.schema.attr_required", DB_SCHEMA_ATTR_REQUIRED),
    ("ok", OK),
    ("fail", FAIL),
];

/// Core schema-graph seeds transacted by `Db::new()` as
/// `(entity, db.schema, entity-ref)` datoms: the `db.schema` metaschema is a
/// member of itself (the fixed point), the standard error enum `db.error` is
/// itself a schema, and each standard error case is a member of the enum.
/// Receiver heads read these edges for type-member matching —
/// `catch(db.error(err):: …)` catches any standard error (ADR-0034). The
/// error enum is core because the engine throws those values in a bare
/// session; the ordering enum joins for the same reason (ADR-0037 — the
/// engine constructs `ord.cmp`'s ordering values in a bare session). Every
/// other schema family joins the graph as ordinary data
/// (`:load`, `db.transact`) and is seen by matching the same way.
pub const SCHEMA_MEMBERSHIP_SEEDS: &[(&str, &str)] = &[
    ("db.schema", "db.schema"),
    ("db.error", "db.schema"),
    ("db.error.does_not_exist", "db.error"),
    ("db.error.not_found", "db.error"),
    ("db.error.type_mismatch", "db.error"),
    ("db.error.constraint", "db.error"),
    ("db.error.unhandled", "db.error"),
    ("db.error.wrapped", "db.error"),
    ("db.error.parse", "db.error"),
    ("db.error.multiple_solutions", "db.error"),
    // The storage-failure case (ADR-0050): the environment refused the
    // write — thrown by the durable write path over TxError::Storage.
    ("db.error.storage", "db.error"),
    // The ordering enum (ADR-0037): the engine constructs ordering values in
    // a bare session (ord.cmp's output), so the enum and its three cases
    // join the core graph — the db.error precedent.
    ("ord.ordering", "db.schema"),
    ("ord.lt", "ord.ordering"),
    ("ord.eq", "ord.ordering"),
    ("ord.gt", "ord.ordering"),
];

/// Core schema-graph seeds transacted as `(entity, db.schema.extends,
/// entity-ref)` datoms: the metaschema and the error enum extend `db.type`
/// (their values are thereby type values), and each standard error case
/// extends the enum — the case's values are the enum's values (ADR-0016
/// decision 6's "cases join the enum twice"). Extends is the transitivity
/// edge: a member of a sub-schema is thereby a member of every schema it
/// extends, which is what makes a sub-enum's cases catchable under the root
/// enum's receiver head (ADR-0034).
pub const SCHEMA_EXTENDS_SEEDS: &[(&str, &str)] = &[
    ("db.schema", "db.type"),
    ("db.error", "db.type"),
    ("db.error.does_not_exist", "db.error"),
    ("db.error.not_found", "db.error"),
    ("db.error.type_mismatch", "db.error"),
    ("db.error.constraint", "db.error"),
    ("db.error.unhandled", "db.error"),
    ("db.error.wrapped", "db.error"),
    ("db.error.parse", "db.error"),
    ("db.error.multiple_solutions", "db.error"),
    ("db.error.storage", "db.error"),
    // The ordering enum (ADR-0037): extends db.type (the enum is a type
    // expression), and the cases join twice — each case extends the enum so
    // its values are the enum's values (the ADR-0016 decision-6 shape).
    ("ord.ordering", "db.type"),
    ("ord.lt", "ord.ordering"),
    ("ord.eq", "ord.ordering"),
    ("ord.gt", "ord.ordering"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idents_deterministic() {
        // each committed const equals the v5 recomputation from its name…
        for (name, ident) in ALL {
            assert_eq!(id(name), ident, "const drifted from v5 for {name:?}");
        }
        // …and each individual const matches too
        assert_eq!(id("db.ident"), DB_IDENT);
        assert_eq!(id("list"), LIST);
        assert_eq!(id("clause"), CLAUSE);
        assert_eq!(id("splat"), SPLAT);
        assert_eq!(id("db.tx.command"), DB_TX_COMMAND);
        assert_eq!(id("db.tx.at"), DB_TX_AT);
        assert_eq!(id("db.tx.group"), DB_TX_GROUP);
        assert_eq!(id("db.constraint"), DB_CONSTRAINT);
        assert_eq!(id("db.constraint.one"), DB_CONSTRAINT_ONE);
        assert_eq!(id("db.constraint.unique"), DB_CONSTRAINT_UNIQUE);
        assert_eq!(id("db.index"), DB_INDEX);
        assert_eq!(id("db.index.avet"), DB_INDEX_AVET);
        assert_eq!(id("db.attr.type"), DB_ATTR_TYPE);
        assert_eq!(id("db.attr"), DB_ATTR);
        assert_eq!(id("db.schema"), DB_SCHEMA);
        assert_eq!(id("db.schema.extends"), DB_SCHEMA_EXTENDS);
        assert_eq!(id("db.schema.attr_required"), DB_SCHEMA_ATTR_REQUIRED);
    }

    #[test]
    fn core_idents_are_distinct() {
        for (name, _) in ALL {
            for (other_name, _) in ALL {
                if name != other_name {
                    assert_ne!(id(name), id(other_name));
                }
            }
        }
    }

    #[test]
    fn arbitrary_name_never_collides_with_core() {
        let arbitrary = ["foo", "db", "db.identx", "list ", "", "db.tx.command2"];
        for name in arbitrary {
            for (_, ident) in ALL {
                assert_ne!(id(name), ident);
            }
        }
    }
}
