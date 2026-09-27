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

/// Every core ident as (name, id) pairs — the single source the seeding
/// loop and tests iterate. Adding an ident later is one const plus one row.
pub const ALL: [(&str, uuid::Uuid); 5] = [
    ("db.ident", DB_IDENT),
    ("list", LIST),
    ("clause", CLAUSE),
    ("splat", SPLAT),
    ("db.tx.command", DB_TX_COMMAND),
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
