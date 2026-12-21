//! Load the standard-library sources (`mnt/stdlib/*.mnt`) into the in-memory `Db` as datoms.
//!
//! Two passes: pass 1 gives every top-level entry an entity id — named
//! heads resolve (reserved vocabulary → pending map → core idents →
//! existing `db.ident` datoms — reserved names always take their pinned
//! UUIDv5 derivation, `builtins::is_reserved`, so loader-compiled values
//! carry the same ids the engine constructs) and emit their `db.ident`
//! datom, while anonymous entries (ADR-0109) pin the `db.id` they carry and
//! emit nothing; pass 2 compiles each entry's attr items into values and
//! collects the data datoms. A multi-source load parses each named source,
//! runs one shared pass 1 and one shared pass 2 across the combined entries
//! (ADR-0047(5), ADR-0230), and commits the whole batch as one transaction, so
//! the load is atomic and cross-file references need no load-order rule.
//!
//! Attr items are attr boxes (`db.doc("…")`) or clause literals: an
//! anonymous clause (`[params]:: body end`) is the `predicate` attr; a named one
//! (`test():: body end`) is the attr named by its head, the paren items
//! being the clause's params (language.md § Glossary entry format). Clause
//! literals compile to the documented `clause(params, predicates)` box value
//! with clause-scoped fresh variables — see [`compile_clause`] — and
//! comprehensions inside them compile per their desugaring (ADR-0014): the
//! collect call hoists as a preceding stored predicate, a fresh unnamed output
//! var spliced into the argument slot. Splats compile per ADR-0013 under the
//! same hoist discipline (the splatted call lifts to a preceding stored
//! predicate under a fresh unnamed var), so stored clauses match the
//! interpreter's lowering shape-for-shape.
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

/// One named DB-notation source in a multi-file load. The path rides only
/// error attribution (`LoadError::InSource`); an empty path means an
/// unattributed single-source load.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub path: &'a str,
    pub text: &'a str,
}

#[derive(Debug, Clone)]
pub enum LoadError {
    /// An error attributed to one named source of a multi-file load.
    InSource {
        path: String,
        error: Box<LoadError>,
    },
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
    /// A value expression this loader does not yet compile — attr values are
    /// data, so value position rejects bare idents, clause literals,
    /// comprehensions, and operators (the splat included: it compiles only
    /// in clause-literal terms, the ADR-0013 arm).
    UnsupportedExpr {
        span: Span,
    },
    /// A splat (`@`) over something other than a predicate call — the
    /// lowering's `SplatNotACall` (interp/lower.rs), mirrored: ADR-0013
    /// defines splat only over predicate calls.
    SplatNotACall {
        span: Span,
    },
    /// A `db.datom/1` pattern head (or a `db.query` pattern-list member
    /// head taken as one, ADR-0120) with no recorded ident — the loader's
    /// mirror of the lowering's strict attr-head errors (ADR-0121): the
    /// sugar's only reading is the datom pattern, so an unknown head fails
    /// the load.
    AttrPatternHeadUnknown {
        name: String,
        span: Span,
    },
    /// A `db.datom/1` pattern head that resolves to a recorded ident whose
    /// entity is not a recorded attr. Same strict reading as
    /// [`LoadError::AttrPatternHeadUnknown`].
    AttrPatternHeadNotAttr {
        name: String,
        span: Span,
    },
    /// A `db.datom/1` argument that is not an attr-headed box (a variable,
    /// a literal — box-pattern heads are idents, ADR-0031), or an attr
    /// pattern with more than the two slots (entity, value).
    AttrPatternShape {
        span: Span,
        detail: String,
    },
    /// A non-reserved entry carries no `db.id` — every non-reserved entry
    /// must state its entity id explicitly in source (ADR-0050 decision 5).
    MissingDbId {
        head: String,
        span: Span,
    },
    /// A reserved-vocabulary head carries `db.id`: its pinned UUIDv5
    /// derivation is the single source of its id, and a source claim would
    /// fork the vocabulary (ADR-0050 decision 5).
    ForbiddenDbId {
        head: String,
        span: Span,
    },
    /// The `db.id(...)` pseudo-attr is malformed: not exactly one string,
    /// not a parseable uuid, or a degenerate uuid (nil / all-max).
    BadDbId {
        span: Span,
        detail: String,
    },
    /// Two `db.id` items on one entry — the id appears at most once.
    DuplicateDbId {
        span: Span,
    },
    /// The entry's `db.id` collides with another entry's id in this file,
    /// or with a core ident's pinned derivation.
    DbIdCollision {
        head: String,
        span: Span,
        other: String,
    },
    /// The entry's `db.id` disagrees with the id the database already
    /// records for the name — a fork between source and log that the load
    /// refuses rather than silently re-pointing (ADR-0050 decision 5: the
    /// source is authoritative for boot, but a live record wins its own
    /// consistency; resolve the fork explicitly).
    DbIdMismatch {
        head: String,
        span: Span,
        recorded: uuid::Uuid,
        source: uuid::Uuid,
    },
    /// An anonymous entry (ADR-0109) carries no `db.id` — without a pinned
    /// id it has no reload identity at all, so it is required exactly as on
    /// a named entry (ADR-0050 decision 5's discipline, headless).
    AnonymousMissingDbId {
        span: Span,
    },
    /// An anonymous entry's `db.id` collides with another claim in this
    /// file (another anonymous entry, a named entry, or a core ident's
    /// pinned derivation) — the same fork the named collision check
    /// refuses.
    AnonymousDbIdCollision {
        span: Span,
        other: String,
    },
    /// A dotted `db.ident` record asserted by this load has a proper prefix
    /// with no recorded ident in the post-batch state (ADR-0047(2), ADR-0306).
    MissingNamespacePrefix {
        head: String,
        prefix: String,
        span: Span,
    },
    Transact(TxError),
}

impl LoadError {
    /// A one-line message (position, when known, is [`LoadError::position`] —
    /// the caller formats both together).
    pub fn message(&self) -> String {
        match self {
            LoadError::InSource { path, error } => format!("{path}: {}", error.message()),
            LoadError::Parse(_) => "could not parse".to_string(),
            LoadError::NotAnAttrBox { .. } => {
                "entry item is not an attr: expected `attr(value)` or a clause literal".to_string()
            }
            LoadError::UnknownIdent { name, .. } => format!("undefined ident {name}"),
            LoadError::UnsupportedExpr { .. } => {
                "unsupported expression (attr values are data: bare idents, clause literals, \
                 comprehensions, and operators do not compile in value position)"
                    .to_string()
            }
            LoadError::SplatNotACall { .. } => "splat (@) must wrap a predicate call".to_string(),
            LoadError::AttrPatternHeadUnknown { name, .. } => format!(
                "datom pattern head `{name}` does not resolve to a recorded ident"
            ),
            LoadError::AttrPatternHeadNotAttr { name, .. } => format!(
                "datom pattern head `{name}` resolves but is not a recorded attr"
            ),
            LoadError::AttrPatternShape { detail, .. } => {
                format!("malformed datom pattern: {detail}")
            }
            LoadError::MissingDbId { head, .. } => format!(
                "entry {head} carries no db.id — every non-reserved entry must state its entity id in source (ADR-0050); run `mentaculus mint <file>` to assign ids"
            ),
            LoadError::ForbiddenDbId { head, .. } => format!(
                "reserved head {head} must not carry db.id — its pinned derivation is the single source of its id (ADR-0050)"
            ),
            LoadError::BadDbId { detail, .. } => format!("db.id is not usable: {detail}"),
            LoadError::DuplicateDbId { .. } => {
                "entry carries two db.id items — at most one (ADR-0050)".to_string()
            }
            LoadError::DbIdCollision { head, other, .. } => {
                format!("entry {head}'s db.id collides with {other}'s id")
            }
            LoadError::DbIdMismatch {
                head,
                recorded,
                source,
                ..
            } => format!(
                "entry {head}'s db.id ({source}) disagrees with the recorded id ({recorded}) — resolve the fork before loading"
            ),
            LoadError::AnonymousMissingDbId { .. } => {
                "an anonymous entry carries no db.id — every entry must state its entity id in source \
                 (ADR-0109); run `mentaculus mint <file>` to assign ids"
                    .to_string()
            }
            LoadError::AnonymousDbIdCollision { other, .. } => {
                format!("an anonymous entry's db.id collides with {other}'s id")
            }
            LoadError::MissingNamespacePrefix { head, prefix, .. } => format!(
                "dotted ident {head} is missing namespace prefix {prefix}"
            ),
            LoadError::BareHeadItem { .. } => {
                "bare-head clause literal (`err:: … end`) is not an entry item — \
                 it is the catch handler form (ADR-0016)"
                    .to_string()
            }
            LoadError::Transact(e) => format!("transaction rejected: {e:?}"),
        }
    }

    /// The source position the error points at, when it has one (parse
    /// errors carry their own list; the caller renders those separately).
    pub fn position(&self) -> Option<Span> {
        match self {
            LoadError::Parse(_) => None,
            LoadError::NotAnAttrBox { span }
            | LoadError::UnknownIdent { span, .. }
            | LoadError::UnsupportedExpr { span }
            | LoadError::SplatNotACall { span }
            | LoadError::AttrPatternHeadUnknown { span, .. }
            | LoadError::AttrPatternHeadNotAttr { span, .. }
            | LoadError::AttrPatternShape { span, .. }
            | LoadError::MissingDbId { span, .. }
            | LoadError::ForbiddenDbId { span, .. }
            | LoadError::BadDbId { span, .. }
            | LoadError::DuplicateDbId { span }
            | LoadError::DbIdCollision { span, .. }
            | LoadError::DbIdMismatch { span, .. }
            | LoadError::AnonymousMissingDbId { span }
            | LoadError::AnonymousDbIdCollision { span, .. }
            | LoadError::MissingNamespacePrefix { span, .. }
            | LoadError::BareHeadItem { span } => Some(*span),
            LoadError::Transact(_) => None,
            LoadError::InSource { error, .. } => error.position(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadSummary {
    pub entities_minted: usize,
    /// Reserved-vocabulary entries (ADR-0023(c), `builtins::is_reserved`):
    /// their entity id IS the pinned UUIDv5 derivation (never minted), and
    /// their `db.ident` datom is a registration — derivable, stable across
    /// loads — not a mint.
    pub entities_registered: usize,
    /// Datoms handed to the transaction: `db.ident` datoms for minted and
    /// registered entities, attr datoms after the ADR-0025 idempotence
    /// filter (an (entity, attr) already holding the value contributes
    /// nothing; a differing prior value contributes its Retract plus the new
    /// Assert — so a re-load of unchanged text carries zero data datoms).
    /// The per-tx `db.tx.command` datom is added by `Db::transact` itself.
    pub datoms_inserted: usize,
    /// Anonymous entries (ADR-0109): their `db.id` was pinned and their
    /// attrs landed, but no `db.ident` datom was emitted — the entity is
    /// referenced by lookup and never by name. Counted separately so
    /// minted/registered keep their meanings.
    pub entities_anonymous: usize,
}

pub fn load_glossary(db: &mut Db, text: &str) -> Result<LoadSummary, LoadError> {
    let mut checkout = db.checkout();
    load_glossary_into(db, &mut checkout, text, None, crate::db::TxStamp::Fresh)
}

/// Load several named sources as one atomic transaction: parse each source
/// into entries (keeping its path for error attribution), then run one
/// shared pass 1 across every entry and one shared pass 2 — so cross-file
/// forward references and mutual references (core ↔ db) resolve without a
/// load-order dependency and without a header table. The whole batch commits
/// in one transaction (ADR-0047(5), ADR-0230).
pub fn load_sources(db: &mut Db, sources: &[Source<'_>]) -> Result<LoadSummary, LoadError> {
    let mut checkout = db.checkout();
    load_sources_into(db, &mut checkout, sources, None, crate::db::TxStamp::Fresh)
}

fn attributed(path: &str, error: LoadError) -> LoadError {
    if path.is_empty() {
        error
    } else {
        LoadError::InSource {
            path: path.to_string(),
            error: Box::new(error),
        }
    }
}

/// [`load_glossary`] against a caller-owned checkout — the session path:
/// the REPL's live basis (`machine.checkout`) is the transaction's target,
/// so the loaded datoms are visible to the session's reads without a
/// re-materialization. Single-source convenience wrapper over
/// [`load_sources_into`].
pub fn load_glossary_into(
    db: &mut Db,
    checkout: &mut crate::db::Checkout,
    text: &str,
    command: Option<Value>,
    stamp: crate::db::TxStamp,
) -> Result<LoadSummary, LoadError> {
    load_sources_into(db, checkout, &[Source { path: "", text }], command, stamp)
}

/// [`load_sources`] against a caller-owned checkout — the session path.
pub fn load_sources_into(
    db: &mut Db,
    checkout: &mut crate::db::Checkout,
    sources: &[Source<'_>],
    command: Option<Value>,
    stamp: crate::db::TxStamp,
) -> Result<LoadSummary, LoadError> {
    let mut entries: Vec<(usize, crate::validator::Entry)> = Vec::new();
    for (si, source) in sources.iter().enumerate() {
        let parsed = crate::validator::parse_entries(source.text)
            .map_err(|e| attributed(source.path, LoadError::Parse(e)))?;
        for entry in parsed {
            entries.push((si, entry));
        }
    }

    // The basis's existing `db.ident` records, scanned ONCE per load (the
    // compile path resolves names through `id_existing`; without this seed
    // every miss fell back to `Db::entities_by_value`, whose `Db::checkout()`
    // replays the whole log — the 10-37s demo compile that motivated this
    // workstream). The scan order is AEVT (attribute, entity ascending), the
    // same order `entities_by_value().first()` answered in, so a shadowed
    // name keeps its first-entity resolution. Reserved vocabulary and core
    // idents keep their higher-precedence rules (`is_reserved` / `idents::ALL`)
    // and are NOT seeded into `pending`, preserving `id_existing`'s exact
    // precedence: reserved → pending → core idents → basis.
    let mut basis_ident_entities: HashMap<String, Vec<uuid::Uuid>> = HashMap::new();
    for d in checkout.datoms(None, Some(crate::idents::DB_IDENT), None) {
        if let Ok(name) = d.value.resolve_string() {
            basis_ident_entities
                .entry(name.to_string())
                .or_default()
                .push(d.entity);
        }
    }
    let mut pending: HashMap<String, uuid::Uuid> = HashMap::new();
    for (name, entities) in &basis_ident_entities {
        let core = crate::idents::ALL.iter().any(|(n, _)| n == name);
        if !core && !crate::interp::builtins::is_reserved(name) {
            pending.insert(name.clone(), entities[0]);
        }
    }
    let mut minted = 0;
    let mut registered = 0;
    let mut anonymous = 0;
    let mut datoms: Vec<Datom> = Vec::new();
    // Dotted identities newly asserted/re-pointed by this load — checked for
    // proper-prefix existence once every source's pass 1 has resolved
    // (batch-local, order-independent; ADR-0047(2), ADR-0306).
    let mut asserted_dotted: Vec<(usize, String, Span)> = Vec::new();

    // The `db.id` ledger for this file: id → head, for the collision check
    // (two entries claiming one id is a fork the load refuses — ADR-0050
    // decision 5's rules). The glossary and demo load into one machine but
    // get one ledger per call here; the
    // `sources_loaded_together_have_disjoint_db_ids` drift test closes that
    // cross-file gap.
    let mut claimed: HashMap<uuid::Uuid, String> = HashMap::new();
    for (name, ident) in crate::idents::ALL {
        claimed.insert(ident, format!("core ident {name}"));
    }

    // Pass 1: every top-level entry gets an id (explicit in source, existing,
    // registered, or — never, anymore — freshly minted at load). Reserved-
    // vocabulary heads (ADR-0023(c)) take their pinned UUIDv5 derivation —
    // the same id the engine constructs with, so loader-compiled values and
    // engine-constructed values are one value form — and their `db.ident`
    // datom is emitted as a registration (the id is derivable, so the datom
    // is stable metadata, identical across loads); they must NOT carry
    // `db.id`, whose claim would fork the vocabulary. Every other NAMED head
    // is REQUIRED to carry `db.id(...)` (ADR-0050 decision 5): the source is
    // the authoritative record of the id, consumed by the reader — never
    // stored (the `db.ident` datom is the name→id mapping; a second stored
    // copy is drift bait). The explicit id must agree with an existing
    // resolution of the name (a disagreement is a fork the load refuses).
    // Resolved names are hoisted into the pending map so pass 2 can use it
    // as its single name→id table. Anonymous entries (ADR-0109) take the
    // same discipline headless: `db.id` required, the same collision ledger,
    // and NOTHING else — no `db.ident` datom, no pending entry; the entity
    // is referenced by lookup and never by name.
    let mut entity_ids: Vec<uuid::Uuid> = Vec::with_capacity(entries.len());
    for (si, entry) in &entries {
        let path = sources[*si].path;
        let explicit = extract_db_id(&entry.items).map_err(|e| attributed(path, e))?;
        let Some(head) = &entry.head else {
            // Anonymous entry (ADR-0109): `db.id` is the whole identity —
            // pinned, collision-checked against the same ledger, and the
            // only thing pass 2 needs. No ident datom is emitted.
            let Some((id, _id_span)) = explicit else {
                return Err(attributed(
                    path,
                    LoadError::AnonymousMissingDbId { span: entry.span },
                ));
            };
            if let Some(other) = claimed.get(&id) {
                return Err(attributed(
                    path,
                    LoadError::AnonymousDbIdCollision {
                        span: entry.span,
                        other: other.clone(),
                    },
                ));
            }
            claimed.insert(id, "an anonymous entry".to_string());
            entity_ids.push(id);
            anonymous += 1;
            continue;
        };
        if crate::interp::builtins::is_reserved(head) {
            if let Some((_id, id_span)) = explicit {
                return Err(attributed(
                    path,
                    LoadError::ForbiddenDbId {
                        head: head.clone(),
                        span: id_span,
                    },
                ));
            }
            let id = crate::idents::id(head);
            pending.insert(head.clone(), id);
            // The registration is stable metadata (identical across loads) —
            // but the core vocabulary is ALSO seeded by `Db::new()` at every
            // boot, so the datom may already be live: emit only when absent,
            // or a re-load would stack duplicate datoms for `db.datom` to
            // match twice (the idempotence filter's concern, one pass
            // earlier). The ADR-0048 stage-3 seeding of `predicate` is what
            // surfaced this — the first reserved head whose ident datom the
            // reload fixtures re-load against.
            let already = basis_ident_entities
                .get(head)
                .is_some_and(|entities| entities.contains(&id));
            if !already {
                datoms.push(Datom {
                    entity: id,
                    attribute: crate::idents::DB_IDENT,
                    op: Op::Assert,
                    value: Value::string(head.clone()),
                    tx: uuid::Uuid::nil(),
                });
                if head.contains('.') {
                    asserted_dotted.push((*si, head.clone(), entry.span));
                }
                registered += 1;
            }
            entity_ids.push(id);
        } else {
            // Non-reserved: `db.id` is required, explicit, and — when the
            // name already resolves — must agree with the recorded id
            // (ADR-0050 decision 5's rules; a disagreement is a source/log
            // fork the load refuses rather than re-pointing).
            let Some((id, _id_span)) = explicit else {
                return Err(attributed(
                    path,
                    LoadError::MissingDbId {
                        head: head.clone(),
                        span: entry.span,
                    },
                ));
            };
            if let Some(other) = claimed.get(&id) {
                return Err(attributed(
                    path,
                    LoadError::DbIdCollision {
                        head: head.clone(),
                        span: entry.span,
                        other: other.clone(),
                    },
                ));
            }
            match id_existing(db, &pending, head) {
                Some(existing) if existing != id => {
                    return Err(attributed(
                        path,
                        LoadError::DbIdMismatch {
                            head: head.clone(),
                            span: entry.span,
                            recorded: existing,
                            source: id,
                        },
                    ));
                }
                // already recorded under this id: the name resolves, no new
                // `db.ident` datom (the "already" guard — same rationale as
                // the registration path above)
                Some(_) => {}
                None => {
                    datoms.push(Datom {
                        entity: id,
                        attribute: crate::idents::DB_IDENT,
                        op: Op::Assert,
                        value: Value::string(head.clone()),
                        tx: uuid::Uuid::nil(),
                    });
                    if head.contains('.') {
                        asserted_dotted.push((*si, head.clone(), entry.span));
                    }
                    minted += 1;
                }
            }
            claimed.insert(id, head.clone());
            pending.insert(head.clone(), id);
            entity_ids.push(id);
        }
    }

    // Namespace prefix existence (ADR-0047 as amended by ADR-0306): every
    // newly asserted dotted `db.ident` needs its immediate parent to be a
    // namespace node — an entity carrying `db.schema(db.namespace())` — in
    // the post-batch state. Only the immediate parent is checked: every
    // dotted namespace node is itself subject to the same rule, so a present
    // parent is evidence for the whole ancestor chain. The namespace set is
    // order-independent across the whole batch (all named source entries),
    // plus the basis's existing namespace nodes. Retractions are not gated.
    if !asserted_dotted.is_empty() {
        let mut namespace_nodes: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let namespace_box = Value::box_(crate::idents::DB_NAMESPACE, Vec::new());
        for entity in checkout.entities_by_value(crate::idents::DB_SCHEMA, &namespace_box) {
            for (name, entities) in &basis_ident_entities {
                if entities.contains(&entity) {
                    namespace_nodes.insert(name.clone());
                }
            }
        }
        for (_si, entry) in &entries {
            let Some(head) = &entry.head else {
                continue;
            };
            let marks_namespace = entry.items.iter().any(|item| {
                matches!(
                    &item.node,
                    Ast::Box { head: h, items }
                        if h == "db.schema"
                            && matches!(&items[..], [only]
                                if matches!(&only.node,
                                    Ast::Box { head: nh, items: ni }
                                        if nh == "db.namespace" && ni.is_empty()))
                )
            });
            if marks_namespace {
                namespace_nodes.insert(head.clone());
            }
        }
        for (si, head, span) in &asserted_dotted {
            let parent = head
                .rsplit_once('.')
                .map(|(p, _)| p)
                .unwrap_or(head.as_str());
            if !namespace_nodes.contains(parent)
                && !crate::interp::builtins::is_reserved_prefix(parent)
            {
                return Err(attributed(
                    sources[*si].path,
                    LoadError::MissingNamespacePrefix {
                        head: head.clone(),
                        prefix: parent.to_string(),
                        span: *span,
                    },
                ));
            }
        }
    }

    // The attr-pattern head table (ADR-0121): the load target's recorded
    // attrs (the basis's `db.schema(db.attr())` entities) plus this file's
    // own declarations — position-independent, since a pass-2 clause may sit
    // before the entry that declares the attr it reads, and the file's
    // staged datoms are not yet in the basis the compilation resolves
    // against. Threaded into compile_clause_term so both compilers (this
    // one and interp/lower.rs) validate pattern heads against the same
    // shape of table.
    let mut attr_ids = checkout.recorded_attr_ids();
    for (i, (_si, entry)) in entries.iter().enumerate() {
        for item in &entry.items {
            if let Ast::Box { head, items } = &item.node {
                let is_attr_marker = head == "db.schema"
                    && matches!(&items[..], [only]
                        if matches!(&only.node,
                            Ast::Box { head: ah, items: ai } if ah == "db.attr" && ai.is_empty()));
                if is_attr_marker {
                    attr_ids.insert(entity_ids[i]);
                }
            }
        }
    }

    // Pass 2: compile each attr item into a staged (entity, attr, value)
    // triple; the idempotence diff below turns the staged set into datoms.
    let mut staged: Vec<(uuid::Uuid, uuid::Uuid, Value)> = Vec::new();
    for (i, (si, entry)) in entries.iter().enumerate() {
        let path = sources[*si].path;
        // The entity id comes from pass 1's aligned vector — named entries
        // resolved or minted, anonymous entries pinned (ADR-0109) — so this
        // item walk is head-agnostic: the same compilation serves both
        // forms.
        let entity = entity_ids[i];
        for item in &entry.items {
            // The `db.id` pseudo-attr was consumed in pass 1 (ADR-0050
            // decision 5) — it never compiles to a datom.
            if matches!(&item.node, Ast::Box { head, .. } if head == "db.id") {
                continue;
            }
            // An item is an (attr, value) pair: an attr box (`db.doc("…")`),
            // an anonymous clause item (attr `predicate`), or a named clause item
            // (attr = the head name; the paren items are the clause's
            // params — language.md § Glossary entry format's `test()::`
            // example, `clause([], …)`).
            let (head, value) = match &item.node {
                Ast::Box { head, items } => {
                    let only = match items.as_slice() {
                        [only] => only,
                        _ => {
                            return Err(attributed(
                                path,
                                LoadError::NotAnAttrBox { span: item.span },
                            ));
                        }
                    };
                    let value = compile_value(db, &pending, &only.node, only.span)
                        .map_err(|e| attributed(path, e))?;
                    (head.clone(), value)
                }
                Ast::ListClause(params, body) => {
                    let mut counter = 0u64;
                    (
                        "predicate".to_string(),
                        compile_clause(
                            db,
                            &pending,
                            &attr_ids,
                            params,
                            body,
                            &mut counter,
                            &[],
                            &mut Vec::new(),
                        )
                        .map_err(|e| attributed(path, e))?,
                    )
                }
                Ast::BoxClause(name, params, body) => {
                    let mut counter = 0u64;
                    (
                        name.clone(),
                        compile_clause(
                            db,
                            &pending,
                            &attr_ids,
                            params,
                            body,
                            &mut counter,
                            &[],
                            &mut Vec::new(),
                        )
                        .map_err(|e| attributed(path, e))?,
                    )
                }
                // `err:: body end` — the head is a variable pattern, not a
                // name: there is no attr for it (ADR-0016's form is the
                // catch handler, not a DB-notation item).
                Ast::VarClause(_, _) => {
                    return Err(attributed(
                        path,
                        LoadError::BareHeadItem { span: item.span },
                    ));
                }
                _ => {
                    return Err(attributed(
                        path,
                        LoadError::NotAnAttrBox { span: item.span },
                    ));
                }
            };
            let attribute = id_existing(db, &pending, &head).ok_or_else(|| {
                attributed(
                    path,
                    LoadError::UnknownIdent {
                        name: head.clone(),
                        span: item.span,
                    },
                )
            })?;
            staged.push((entity, attribute, value));
        }
    }

    // ADR-0025, idempotent load — per-(entity, attr) set diff. The staged
    // items group by key (first-seen order preserved); against the current
    // basis: values the file carries but the basis lacks are asserted, values
    // the basis holds but the file doesn't are retracted (ADR-0009's
    // carry-the-retract discipline, all in this one transaction), and
    // values present on both sides are untouched — re-asserting one would
    // make db.datom match it twice (database.md: "asserted in two
    // transactions ... matches twice"), and a same-(e,a,v) retract +
    // re-assert in one tx is impossible by construction anyway (TEAV orders
    // Assert before Retract as the final tiebreak, so replay would end
    // retracted). The diff is per KEY, not per item: repeated attrs
    // (`db.index`, `db.schema`, `db.schema.attr_required`, …) hold several
    // values on one (entity, attr), so a per-item pass would retract each
    // earlier value as the next one arrives. Re-loading an edited file
    // therefore replaces exactly the changed attrs — the development loop,
    // and what keeps one predicate() clause per (entity, arity) for the dispatch
    // fallback (ADR-0025). Duplicate values within one file dedupe silently
    // (a repeated identical datom carries no information); renamed-away
    // entities are out of scope: a head name change is a new entity, the
    // old one lingers (append-only log; no tombstone story in this slice).
    let mut order: Vec<(uuid::Uuid, uuid::Uuid)> = Vec::new();
    let mut grouped: HashMap<(uuid::Uuid, uuid::Uuid), Vec<Value>> = HashMap::new();
    for (entity, attribute, value) in staged {
        match grouped.entry((entity, attribute)) {
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                let values = slot.get_mut();
                if !values.contains(&value) {
                    values.push(value);
                }
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(vec![value]);
                order.push((entity, attribute));
            }
        }
    }
    for (entity, attribute) in order {
        let news = &grouped[&(entity, attribute)];
        let prior = checkout.attr_values(entity, attribute);
        for p in &prior {
            if !news.contains(p) {
                datoms.push(Datom {
                    entity,
                    attribute,
                    op: Op::Retract,
                    value: p.clone(),
                    tx: uuid::Uuid::nil(),
                });
            }
        }
        for v in news {
            if !prior.contains(v) {
                datoms.push(Datom {
                    entity,
                    attribute,
                    op: Op::Assert,
                    value: v.clone(),
                    tx: uuid::Uuid::nil(),
                });
            }
        }
    }

    let inserted = datoms.len();
    // one transaction over the caller's checkout: the whole glossary load
    // is atomic (constraint checks included; the loaded idents carry no
    // constraints). The load's command is its provenance when the caller
    // has one to give — the REPL's `:load` stamps the loaded path (the
    // boundary-internal write path, ADR-0049 decisions 3/5); engine-internal
    // loads (tests, doc fixtures) carry none, absence being the marker.
    db.transact_stamped(checkout, command, None, datoms, stamp)
        .map_err(LoadError::Transact)?;
    Ok(LoadSummary {
        entities_minted: minted,
        entities_registered: registered,
        entities_anonymous: anonymous,
        datoms_inserted: inserted,
    })
}

/// Resolve without minting: reserved vocabulary → pending map → core
/// idents → basis `db.ident` records (pre-seeded into `pending` by
/// [`load_glossary_into`] from its one checkout scan). Returns `None` if the
/// name has no entity yet.
///
/// The reserved vocabulary (ADR-0023(c), `builtins::is_reserved`) resolves
/// FIRST and always to its pinned UUIDv5 derivation: the engine constructs
/// values with those v5 constants (error boxes, parser values, span boxes,
/// predicate_value's baked predicate boxes), so loader-compiled values — test-body
/// assertions, clause-literal call heads — must carry the same ids or
/// written-vs-constructed equality forks. Without this check the pass-1
/// pending map would hand reserved names freshly minted v7 ids (they are
/// ordinary entries too), and every `test.eq` comparing a written
/// `db.error.parse(...)`/`span(...)`/parser value against an
/// engine-constructed one would fail on the head id. Non-reserved names
/// keep the existing chain — entity ids for glossary entries mint fresh
/// and resolution goes through the db.
fn id_existing(_db: &Db, pending: &HashMap<String, uuid::Uuid>, name: &str) -> Option<uuid::Uuid> {
    if crate::interp::builtins::is_reserved(name) {
        return Some(crate::idents::id(name));
    }
    if let Some(id) = pending.get(name) {
        return Some(*id);
    }
    if let Some((_, id)) = crate::idents::ALL.iter().find(|(n, _)| *n == name) {
        return Some(*id);
    }
    // Everything the basis recorded was seeded into `pending` before pass 1
    // (reserved/core names excluded — they resolved above); a miss here is a
    // name with no entity yet. No per-lookup checkout replay.
    None
}

/// The `db.id(...)` pseudo-attr, consumed by the reader (ADR-0050 decision
/// 5): at most one per entry, exactly one string argument, a parseable
/// non-degenerate uuid. `None` — the entry carries none (legal only for
/// reserved heads, checked by the caller). The id is consumed, never
/// stored: the `db.ident` datom already carries the name→id mapping.
pub(crate) fn extract_db_id(
    items: &[Spanned<Ast>],
) -> Result<Option<(uuid::Uuid, Span)>, LoadError> {
    let mut found = None;
    for item in items {
        let Ast::Box { head, items: args } = &item.node else {
            continue;
        };
        if head != "db.id" {
            continue;
        }
        if found.is_some() {
            return Err(LoadError::DuplicateDbId { span: item.span });
        }
        let [arg] = args.as_slice() else {
            return Err(LoadError::BadDbId {
                span: item.span,
                detail: "expected exactly one string argument".to_string(),
            });
        };
        let Ast::Str(s) = &arg.node else {
            return Err(LoadError::BadDbId {
                span: item.span,
                detail: "the id is a uuid in canonical string form".to_string(),
            });
        };
        let id = uuid::Uuid::parse_str(s).map_err(|e| LoadError::BadDbId {
            span: item.span,
            detail: format!("not a uuid: {e}"),
        })?;
        if id.is_nil() || id.as_u128() == u128::MAX {
            return Err(LoadError::BadDbId {
                span: item.span,
                detail: "nil and all-max ids are not usable".to_string(),
            });
        }
        found = Some((id, item.span));
    }
    Ok(found)
}

/// The `mint` fixup mode (ADR-0050 decision 5, the `render-demo --bless`
/// precedent): parse the definition file, assign a fresh v7 id to every
/// non-reserved entry lacking one, and rewrite the file inserting a
/// `db.id("...")` line as the entry's first item. Idempotent: entries
/// already carrying ids (and reserved heads, which must not carry one)
/// are left untouched. Minted ids are checked against the file's own
/// claims and the core ident derivations; a collision aborts before any
/// write. Anonymous entries (ADR-0109) mint like any other — the id line
/// goes just inside the `{`. Assumes the house layout — the entry's `(`
/// ends its head line — which is the only layout the minted files have.
/// Returns a summary line; the file is rewritten in place.
pub fn mint_db_ids(path: &std::path::Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let entries = crate::validator::parse_entries(&text).map_err(|errs| {
        errs.iter()
            .map(|e| format!("parse error at byte {}: {}", e.span.start, e.message))
            .collect::<Vec<_>>()
            .join("\n")
    })?;

    let mut claimed: HashMap<uuid::Uuid, String> = HashMap::new();
    for (name, ident) in crate::idents::ALL {
        claimed.insert(ident, format!("core ident {name}"));
    }

    // (byte offset after the head's `(`, the id line to insert)
    let mut inserts: Vec<(usize, String)> = Vec::new();
    let mut minted = 0usize;
    let mut present = 0usize;
    let mut reserved = 0usize;
    for entry in &entries {
        // Anonymous entries (ADR-0109) mint like any other — the id line
        // goes just inside the `{` — and can never be reserved vocabulary
        // (no name to reserve).
        if entry
            .head
            .as_deref()
            .is_some_and(crate::interp::builtins::is_reserved)
        {
            reserved += 1;
            continue;
        }
        let label = entry
            .head
            .clone()
            .unwrap_or_else(|| "an anonymous entry".to_string());
        match extract_db_id(&entry.items).map_err(|e| e.message())? {
            Some((id, _)) => {
                present += 1;
                if let Some(other) = claimed.get(&id) {
                    return Err(format!(
                        "refusing {}: entry {}'s db.id collides with {}",
                        path.display(),
                        label,
                        other
                    ));
                }
                claimed.insert(id, label);
            }
            None => {
                let id = crate::ids::now_v7();
                claimed.insert(id, label);
                // The id line's insertion point: after the head's `(`
                // (search from the head start — only whitespace can sit
                // between them), or for an anonymous entry just inside the
                // `{` (the map span starts at the brace).
                let at = match &entry.head {
                    Some(_) => {
                        let from = entry.span.start;
                        let open = text[from..]
                            .find('(')
                            .expect("entry box has an opening paren")
                            + from;
                        open + 1
                    }
                    None => entry.span.start + 1,
                };
                inserts.push((at, format!("\n    db.id(\"{}\")", id.hyphenated())));
                minted += 1;
            }
        }
    }

    if !inserts.is_empty() {
        // reverse document order: earlier offsets stay valid
        inserts.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let mut text = text;
        for (at, line) in inserts {
            text.insert_str(at, &line);
        }
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(format!(
        "{}: {} entries — {} minted, {} carried ids, {} reserved (untouched)",
        path.display(),
        entries.len(),
        minted,
        present,
        reserved
    ))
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
        Ast::Bytes(b) => Ok(Value::bytes(b.clone())),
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

/// Compile a clause-literal item into its value form: `clause(params, predicates)`
/// — a box headed by the `clause` ident, a params list, then a body list of
/// predicate values (language.md § Glossary entry format: `[out, min, max]:: …
/// end` → `clause([out, min, max], [>=(out, min), <(out, max)])`; the named
/// attr form `test():: … end` → `clause([], [test.ok(…), …])`, the paren
/// items being the clause's params).
///
/// Variables are scoped per clause, exactly as the interpreter's lowering
/// scopes a clause literal (`lower_clause`): each name mints one `VarId` on
/// first occurrence and every later occurrence of the name — in the params
/// or the body — reuses it; `_` is a fresh unnamed var per occurrence. The
/// ids come from a per-clause-compile counter (ADR-0025), so identical text
/// compiles to identical stored values across loads; every runtime consumer
/// alpha-renames before unification, so scope-local numbers are safe to
/// store. Head resolution inside the clause
/// follows the session rule of ADR-0023(b) — see [`resolve_clause_head`].
#[allow(clippy::too_many_arguments)]
fn compile_clause(
    db: &Db,
    pending: &HashMap<String, uuid::Uuid>,
    // The attr-pattern head table (ADR-0121): the load target's recorded
    // attrs plus this file's own declarations — the pass-1 prepass built it.
    attrs: &std::collections::HashSet<uuid::Uuid>,
    params: &[Spanned<Ast>],
    body: &[Spanned<Ast>],
    counter: &mut u64,
    // ADR-0033: the enclosing-scope chain (innermost first) an anonymous
    // clause literal captures over — empty for definition-level compiles
    // (definitions are environment-free; the capture walk inside their
    // bodies stops at this boundary because the chain holds only the
    // scopes this compile passes down).
    outer_scopes: &[HashMap<String, crate::value::VarId>],
    captures: &mut Vec<(Value, Value)>,
) -> Result<Value, LoadError> {
    // The var-id counter (ADR-0025): deterministic per-clause-compile
    // numbering, so identical clause text compiles to identical stored
    // values across loads — the idempotence filter's skip-if-present rule
    // depends on it. The counter is THREADed through nested clause
    // literals and comprehension binding clauses: their variables are
    // distinct values (their scope maps stay nested, per the
    // interpreter's per-clause-literal rule), and value_to_term re-embeds
    // stored ids live, so two scopes sharing a number would merge two
    // distinct variables at reconstruction. One counter per top-level
    // clause compile, continuing through every nesting level.
    let mut scope: HashMap<String, crate::value::VarId> = HashMap::new();
    let mut params_v = im::Vector::new();
    // Parameter hoists (a computing head like `n * n` or a pair side `v + 1`)
    // collect here and splice AFTER the body predicates — the interpreter's
    // end placement, now with a stored-predicate equivalent. Params share the
    // clause scope (body-bound names co-refer), and the outer chain threads:
    // a param may capture like any free name.
    let mut param_hoists = Vec::new();
    for p in params {
        params_v.push_back(compile_clause_term(
            db,
            pending,
            attrs,
            &mut scope,
            counter,
            &mut param_hoists,
            outer_scopes,
            captures,
            &p.node,
            p.span,
        )?);
    }
    let mut preds_v = im::Vector::new();
    for g in body {
        // ADR-0013/0014 splice discipline: comprehension/splat hoists land
        // immediately before the enclosing predicate — the item's hoists push
        // first, then the predicate itself. Siblings accumulate left-to-right;
        // a comprehension nested inside this item's own clause bodies
        // splices innermost-first (its compile_clause call applies the same
        // rule recursively).
        let mut hoisted = Vec::new();
        let predicate = compile_clause_term(
            db,
            pending,
            attrs,
            &mut scope,
            counter,
            &mut hoisted,
            outer_scopes,
            captures,
            &g.node,
            g.span,
        )?;
        for h in hoisted {
            preds_v.push_back(h);
        }
        preds_v.push_back(predicate);
    }
    // End placement: the params' computing hoists run after the body
    // predicates (the interpreter's clause-head application order).
    for h in param_hoists {
        preds_v.push_back(h);
    }
    // Capture pairs (ADR-0033): empty for definition-level compiles (the
    // chain this compile was given is what its nested literals capture over;
    // the definition itself captures nothing), the recorded pairs for a
    // capturing literal compile.
    let mut pairs = im::Vector::new();
    for (slot, term) in captures.drain(..) {
        pairs.push_back(Value::list(vec![slot, term]));
    }
    Ok(Value::box_(
        crate::idents::CLAUSE,
        vec![
            Value::list(params_v),
            Value::list(preds_v),
            Value::list(pairs),
        ],
    ))
}

/// A term inside a clause literal: a value with variables allowed and
/// clause-scope resolution (see [`compile_clause`]).
#[allow(clippy::too_many_arguments)]
/// The attr-headed datom pattern's three stored values (ADR-0120, mechanism
/// ADR-0121): entity first, the 0-item attr box in the middle, value last —
/// exactly the predicate value the three-arg spelling stores, so the sugar
/// never reaches storage (the splat/comprehension discipline). Slot count
/// 0–2; an absent slot is a fresh unnamed variable of this clause's scope
/// (`db.datom(width())` stores `db.datom(_, width(), _)`). Strict: the
/// one-argument position has no other reading, so unknown and non-attr
/// heads fail the load, mirroring the interpreter's lowering errors.
#[allow(clippy::too_many_arguments)]
fn compile_datom_pattern_args(
    db: &Db,
    pending: &HashMap<String, uuid::Uuid>,
    attrs: &std::collections::HashSet<uuid::Uuid>,
    scope: &mut HashMap<String, crate::value::VarId>,
    counter: &mut u64,
    hoisted: &mut Vec<Value>,
    outer_scopes: &[HashMap<String, crate::value::VarId>],
    captures: &mut Vec<(Value, Value)>,
    pattern: &Spanned<Ast>,
    span: Span,
) -> Result<Vec<Value>, LoadError> {
    let Ast::Box { head, items } = &pattern.node else {
        // Box-pattern heads are idents (ADR-0031): a variable or literal
        // argument is not a pattern — the head-wildcard shapes stay on
        // `db.datom/3`.
        return Err(LoadError::AttrPatternShape {
            span,
            detail:
                "the pattern must be an attr-headed box (no head wildcards — those stay on db.datom/3)"
                    .into(),
        });
    };
    if items.len() > 2 {
        return Err(LoadError::AttrPatternShape {
            span,
            detail: "an attr pattern has at most two slots: entity, then value".into(),
        });
    }
    let attr_id = match id_existing(db, pending, head) {
        Some(id) if attrs.contains(&id) => id,
        Some(_) => {
            return Err(LoadError::AttrPatternHeadNotAttr {
                name: head.clone(),
                span,
            });
        }
        None => {
            return Err(LoadError::AttrPatternHeadUnknown {
                name: head.clone(),
                span,
            });
        }
    };
    let fresh = |counter: &mut u64| {
        let id = crate::value::VarId::scoped(*counter);
        *counter += 1;
        Value::var_trail("_".into(), id)
    };
    let mut args = Vec::with_capacity(3);
    match items.first() {
        Some(e) => args.push(compile_clause_term(
            db,
            pending,
            attrs,
            scope,
            counter,
            hoisted,
            outer_scopes,
            captures,
            &e.node,
            e.span,
        )?),
        None => args.push(fresh(counter)),
    }
    args.push(Value::box_(attr_id, Vec::new()));
    match items.get(1) {
        Some(v) => args.push(compile_clause_term(
            db,
            pending,
            attrs,
            scope,
            counter,
            hoisted,
            outer_scopes,
            captures,
            &v.node,
            v.span,
        )?),
        None => args.push(fresh(counter)),
    }
    Ok(args)
}

fn compile_clause_term(
    db: &Db,
    pending: &HashMap<String, uuid::Uuid>,
    // The attr-pattern head table (ADR-0121) — see compile_clause.
    attrs: &std::collections::HashSet<uuid::Uuid>,
    scope: &mut HashMap<String, crate::value::VarId>,
    counter: &mut u64,
    hoisted: &mut Vec<Value>,
    // ADR-0033: the enclosing-scope chain (innermost first) and the pair
    // sink for this compile — captures append here, the owning clause
    // compile drains them into its box's third item.
    outer_scopes: &[HashMap<String, crate::value::VarId>],
    captures: &mut Vec<(Value, Value)>,
    node: &Ast,
    span: Span,
) -> Result<Value, LoadError> {
    // the clause scope's reproducible var-id allocation (ADR-0025)
    let next_var = |counter: &mut u64| {
        let id = crate::value::VarId::scoped(*counter);
        *counter += 1;
        id
    };
    match node {
        Ast::Int(i) => Ok(Value::int(*i)),
        Ast::Float(f) => Ok(Value::float(*f)),
        Ast::Bytes(b) => Ok(Value::bytes(b.clone())),
        Ast::Str(s) => Ok(Value::string(s.clone())),
        // `_` is a fresh unnamed var per occurrence — the placeholder
        // precedent (`fresh_unnamed`); unnamed vars render as `_`
        // (materialize's convention).
        Ast::Ident(name) if name == "_" => Ok(Value::var_trail("_".into(), next_var(counter))),
        Ast::Ident(name) => {
            if let Some(id) = scope.get(name) {
                return Ok(Value::var_trail(name.clone(), id.clone()));
            }
            // ADR-0033 capture: a top-scope miss walks the enclosing-scope
            // chain (innermost first). A hit captures: the lowerer-minted
            // slot enters this clause's scope under the name (later
            // occurrences co-refer), the pair (slot, caller term) records
            // for the clause box's third item, and the SLOT is returned —
            // call time unifies slot ↔ caller term. A full miss mints
            // clause-locally (the Prolog rule).
            if let Some(id) = outer_scopes.iter().find_map(|s| s.get(name).cloned()) {
                let slot = next_var(counter);
                scope.insert(name.clone(), slot.clone());
                captures.push((
                    Value::var_trail(name.clone(), slot.clone()),
                    Value::var_trail(name.clone(), id),
                ));
                return Ok(Value::var_trail(name.clone(), slot));
            }
            let id = next_var(counter);
            scope.insert(name.clone(), id.clone());
            Ok(Value::var_trail(name.clone(), id))
        }
        // The catch special form (ADR-0016 §7): predicate-position
        // `catch(handler, [body...])` stores as its call box with the
        // handler-as-clause-value shape — and the handler and the body
        // compile in the CURRENT scope, mirroring `lower_catch` ("nothing
        // pushes a scope"): the handler body must co-refer with the
        // enclosing clause's variables (`err:: out = fail(err) end` binds
        // the clause's `out`), and the machine's materialized catch box
        // serializes handler predicates with the enclosing clause's var ids
        // (unify.rs's Catch arm — "a stored literal and a
        // machine-materialized one are identical"). The generic box path
        // would hand the handler to the clause-literal arms (fresh scope —
        // the clause-literal precedent), breaking both. Pattern hoists
        // flush to the caller's `hoisted` (before the catch predicate —
        // lower_catch's flush); handler-body and catch-body hoists stay
        // inside their own predicate lists (the interpreter's hb/body splice).
        Ast::Box { head, items } if head == "catch" => {
            if items.len() != 2 {
                return Err(LoadError::UnsupportedExpr { span });
            }
            let id = resolve_clause_head(db, pending, head)?;
            let handler = match &items[0].node {
                Ast::BoxClause(name, params, body) => {
                    let head_id = resolve_clause_head(db, pending, name)?;
                    let mut pat_items = im::Vector::new();
                    for p in params {
                        pat_items.push_back(compile_clause_term(
                            db,
                            pending,
                            attrs,
                            scope,
                            counter,
                            hoisted,
                            outer_scopes,
                            captures,
                            &p.node,
                            p.span,
                        )?);
                    }
                    Value::box_(
                        crate::idents::CLAUSE,
                        vec![
                            Value::box_(head_id, pat_items),
                            compile_goal_list(
                                db,
                                pending,
                                attrs,
                                scope,
                                counter,
                                outer_scopes,
                                captures,
                                body,
                            )?,
                        ],
                    )
                }
                Ast::VarClause(name, body) => {
                    // the bare-variable head pins into the current scope
                    // (named_var's reuse-if-recorded rule), so the handler
                    // body co-refers with it and with the enclosing clause
                    let head_var = if name == "_" {
                        Value::var_trail("_".into(), next_var(counter))
                    } else if let Some(id) = scope.get(name) {
                        Value::var_trail(name.clone(), id.clone())
                    } else {
                        let id = next_var(counter);
                        scope.insert(name.clone(), id.clone());
                        Value::var_trail(name.clone(), id)
                    };
                    Value::box_(
                        crate::idents::CLAUSE,
                        vec![
                            head_var,
                            compile_goal_list(
                                db,
                                pending,
                                attrs,
                                scope,
                                counter,
                                outer_scopes,
                                captures,
                                body,
                            )?,
                        ],
                    )
                }
                _ => {
                    return Err(LoadError::UnsupportedExpr {
                        span: items[0].span,
                    });
                }
            };
            let Ast::List(body_predicates) = &items[1].node else {
                return Err(LoadError::UnsupportedExpr {
                    span: items[1].span,
                });
            };
            Ok(Value::box_(
                id,
                vec![
                    handler,
                    compile_goal_list(
                        db,
                        pending,
                        attrs,
                        scope,
                        counter,
                        outer_scopes,
                        captures,
                        body_predicates,
                    )?,
                ],
            ))
        }
        // The provide special form (ADR-0034/0044): `provide(handler, [body…])`
        // stores as its call box — `provide(clause(pattern, [handler predicate
        // values]), [body predicate values])` — the machine-materialized shape
        // (unify.rs's Provide arm), which `stored_predicates` reconstructs
        // from. The handler compiles in the CURRENT scope (the catch arm's
        // discipline: the handler body co-refers with the enclosing clause's
        // variables — a receiver head's pattern pins by unification, capture
        // pairs would detach); the two-item handler clause (pattern +
        // predicates) is the serialization, never the three-item general
        // shape. An anonymous `[params]::` handler mirrors the lowering's
        // rejection — there is no head pattern to unify against.
        Ast::Box { head, items } if head == "provide" => {
            if items.len() != 2 {
                return Err(LoadError::UnsupportedExpr { span });
            }
            let provide_id = resolve_clause_head(db, pending, "provide")?;
            let handler = match &items[0].node {
                Ast::BoxClause(name, params, body) => {
                    let head_id = resolve_clause_head(db, pending, name)?;
                    let mut pat_items = im::Vector::new();
                    for p in params {
                        pat_items.push_back(compile_clause_term(
                            db,
                            pending,
                            attrs,
                            scope,
                            counter,
                            hoisted,
                            outer_scopes,
                            captures,
                            &p.node,
                            p.span,
                        )?);
                    }
                    Value::box_(
                        crate::idents::CLAUSE,
                        vec![
                            Value::box_(head_id, pat_items),
                            compile_goal_list(
                                db,
                                pending,
                                attrs,
                                scope,
                                counter,
                                outer_scopes,
                                captures,
                                body,
                            )?,
                        ],
                    )
                }
                Ast::VarClause(name, body) => {
                    let head_var = if name == "_" {
                        Value::var_trail("_".into(), next_var(counter))
                    } else if let Some(id) = scope.get(name) {
                        Value::var_trail(name.clone(), id.clone())
                    } else {
                        let id = next_var(counter);
                        scope.insert(name.clone(), id.clone());
                        Value::var_trail(name.clone(), id)
                    };
                    Value::box_(
                        crate::idents::CLAUSE,
                        vec![
                            head_var,
                            compile_goal_list(
                                db,
                                pending,
                                attrs,
                                scope,
                                counter,
                                outer_scopes,
                                captures,
                                body,
                            )?,
                        ],
                    )
                }
                Ast::ListClause(_, _) => {
                    return Err(LoadError::UnsupportedExpr {
                        span: items[0].span,
                    });
                }
                _ => {
                    return Err(LoadError::UnsupportedExpr {
                        span: items[0].span,
                    });
                }
            };
            let Ast::List(body_predicates) = &items[1].node else {
                return Err(LoadError::UnsupportedExpr {
                    span: items[1].span,
                });
            };
            Ok(Value::box_(
                provide_id,
                vec![
                    handler,
                    compile_goal_list(
                        db,
                        pending,
                        attrs,
                        scope,
                        counter,
                        outer_scopes,
                        captures,
                        body_predicates,
                    )?,
                ],
            ))
        }
        // The try-block constructs (ADR-0030(6)): the keyword syntax stores
        // as its serialization box — `try_and(aBlock, bBlock)` /
        // `try_then_else(tryBlock, thenBlock, elseBlock)`, the shapes
        // `stored_predicates` reconstructs from. Blocks compile in the
        // CURRENT scope (the blocks-share-the-enclosing-scope discipline,
        // mirroring lowering); the else-less form stores an empty third
        // list (the lowering's empty-else precedent). Blocks are
        // goal lists, not clause bodies — no fresh scope.
        Ast::TryAnd { blocks } => {
            let id = resolve_clause_head(db, pending, "try_and")?;
            let mut compiled = im::Vector::new();
            for block in blocks {
                compiled.push_back(compile_goal_list(
                    db,
                    pending,
                    attrs,
                    scope,
                    counter,
                    outer_scopes,
                    captures,
                    block,
                )?);
            }
            Ok(Value::box_(id, compiled))
        }
        Ast::TryThenElse {
            try_block,
            then_block,
            else_block,
        } => {
            let id = resolve_clause_head(db, pending, "try_then_else")?;
            let empty: Vec<Spanned<Ast>> = Vec::new();
            let else_items = else_block.as_deref().unwrap_or(&empty);
            Ok(Value::box_(
                id,
                im::vector![
                    compile_goal_list(
                        db,
                        pending,
                        attrs,
                        scope,
                        counter,
                        outer_scopes,
                        captures,
                        try_block,
                    )?,
                    compile_goal_list(
                        db,
                        pending,
                        attrs,
                        scope,
                        counter,
                        outer_scopes,
                        captures,
                        then_block,
                    )?,
                    compile_goal_list(
                        db,
                        pending,
                        attrs,
                        scope,
                        counter,
                        outer_scopes,
                        captures,
                        else_items,
                    )?,
                ],
            ))
        }
        // The attr-headed datom pattern (ADR-0120, mechanism ADR-0121):
        // `db.datom(p)` with p an attr-headed box lowers to the identical
        // three-arg stored predicate value — the loader compiles to values,
        // so this is where the interpreter's lowering rewrite lands on the
        // storage side. Strict: unknown and non-attr heads fail the load.
        Ast::Box { head, items } if head == "db.datom" && items.len() == 1 => {
            let args = compile_datom_pattern_args(
                db,
                pending,
                attrs,
                scope,
                counter,
                hoisted,
                outer_scopes,
                captures,
                &items[0],
                items[0].span,
            )?;
            let id = resolve_clause_head(db, pending, head)?;
            Ok(Value::box_(id, args))
        }
        // `db.query` pattern lists admit attr-headed members by the same
        // rewrite (ADR-0120): a member whose head resolves to a recorded
        // attr compiles to the canonical db.datom/3 box; a `db.datom` box
        // is already canonical; anything else compiles as data and the
        // unit-entry validation keeps its strictness (ADR-0041's "wrong
        // heads throw", which filter patterns will extend — the
        // disambiguation stays static, attr resolution wins). A non-literal
        // pattern argument has nothing to classify statically — the generic
        // arm compiles it as data.
        Ast::Box { head, items }
            if head == "db.query" && items.len() == 2 && matches!(&items[1].node, Ast::List(_)) =>
        {
            let out = compile_clause_term(
                db,
                pending,
                attrs,
                scope,
                counter,
                hoisted,
                outer_scopes,
                captures,
                &items[0].node,
                items[0].span,
            )?;
            let Ast::List(members) = &items[1].node else {
                unreachable!("guard matched a list literal");
            };
            let mut compiled = im::Vector::new();
            for member in members {
                let attr_headed = matches!(&member.node,
                    Ast::Box { head: mh, .. }
                        if mh != "db.datom"
                            && id_existing(db, pending, mh)
                                .is_some_and(|id| attrs.contains(&id)));
                if attr_headed {
                    let args = compile_datom_pattern_args(
                        db,
                        pending,
                        attrs,
                        scope,
                        counter,
                        hoisted,
                        outer_scopes,
                        captures,
                        member,
                        member.span,
                    )?;
                    compiled.push_back(Value::box_(
                        resolve_clause_head(db, pending, "db.datom")?,
                        args,
                    ));
                } else {
                    compiled.push_back(compile_clause_term(
                        db,
                        pending,
                        attrs,
                        scope,
                        counter,
                        hoisted,
                        outer_scopes,
                        captures,
                        &member.node,
                        member.span,
                    )?);
                }
            }
            let id = resolve_clause_head(db, pending, head)?;
            Ok(Value::box_(id, im::vector![out, Value::list(compiled)]))
        }
        Ast::Box { head, items } => {
            let id = resolve_clause_head(db, pending, head)?;
            let mut compiled = im::Vector::new();
            for item in items {
                compiled.push_back(compile_clause_term(
                    db,
                    pending,
                    attrs,
                    scope,
                    counter,
                    hoisted,
                    outer_scopes,
                    captures,
                    &item.node,
                    item.span,
                )?);
            }
            Ok(Value::box_(id, compiled))
        }
        Ast::List(items) => {
            let mut compiled = im::Vector::new();
            for item in items {
                compiled.push_back(compile_clause_term(
                    db,
                    pending,
                    attrs,
                    scope,
                    counter,
                    hoisted,
                    outer_scopes,
                    captures,
                    &item.node,
                    item.span,
                )?);
            }
            Ok(Value::list(compiled))
        }
        // Operator predicates compile to operator boxes — `out >= min` is
        // `>=(out, min)` (language.md: infix is sugar over the box; ADR-0012).
        // Comparisons are 2-arg predicates: the box IS the predicate. Additive and
        // multiplicative ops in expression position are sugar for the
        // splat-hoisted output-first call (ADR-0012/0013): `prod = 2 * 3`
        // stores as hoisted *(out, 2, 3) then =(prod, out), out a fresh
        // unnamed var in this clause's scope (the comprehension arm's
        // fresh-var precedent). Nested splats land innermost-first — the
        // rhs compiles before the outer hoist pushes.
        Ast::BinaryOp { op, lhs, rhs } => {
            let id = resolve_clause_head(db, pending, op)?;
            let l = compile_clause_term(
                db,
                pending,
                attrs,
                scope,
                counter,
                hoisted,
                outer_scopes,
                captures,
                &lhs.node,
                lhs.span,
            )?;
            let r = compile_clause_term(
                db,
                pending,
                attrs,
                scope,
                counter,
                hoisted,
                outer_scopes,
                captures,
                &rhs.node,
                rhs.span,
            )?;
            if matches!(op.as_str(), "=" | "==" | "!=" | "<" | ">" | "<=" | ">=") {
                Ok(Value::box_(id, vec![l, r]))
            } else {
                let out = Value::var_trail("_".into(), next_var(counter));
                hoisted.push(Value::box_(id, vec![out.clone(), l, r]));
                Ok(out)
            }
        }
        // The splat (ADR-0013): `@predicate(args...)` hoists the call with a
        // fresh unnamed output var — this clause's scope, the comprehension
        // arm's precedent — spliced into the call's first argument slot, then
        // substitutes the var. Item operands compile first, so sibling splats
        // land left-to-right and nested splats innermost-first (the BinaryOp
        // arm's discipline), matching the interpreter's `splat` lowering
        // shape-for-shape. A splat over a non-call compiles the operand first
        // (its own hoists and errors surface) and then rejects — the lowering's
        // `SplatNotACall` — so a splatted non-call fails the load instead of
        // storing silently-wrong data. `@catch(h, [g])` stores the plain
        // `catch(out, h, [g])` call box: the handler compiles through the
        // clause-literal arms (the lowering's clause-literal precedent), and
        // catch has no dispatch arm (machine.rs) — the pinned dispatch-miss,
        // identical here. The `@(...)` operator-as-box-head form (the parser's
        // carve-out: an operator followed by `(` is a box) never reaches this
        // arm — it stores as the inert box, both here and in the lowering.
        Ast::PrefixOp { op, operand } if op == "@" => match &operand.node {
            Ast::Box { head, items } => {
                let out = Value::var_trail("_".into(), next_var(counter));
                let mut args = im::Vector::new();
                args.push_back(out.clone());
                for item in items {
                    args.push_back(compile_clause_term(
                        db,
                        pending,
                        attrs,
                        scope,
                        counter,
                        hoisted,
                        outer_scopes,
                        captures,
                        &item.node,
                        item.span,
                    )?);
                }
                hoisted.push(Value::box_(resolve_clause_head(db, pending, head)?, args));
                Ok(out)
            }
            _ => {
                compile_clause_term(
                    db,
                    pending,
                    attrs,
                    scope,
                    counter,
                    hoisted,
                    outer_scopes,
                    captures,
                    &operand.node,
                    operand.span,
                )?;
                Err(LoadError::SplatNotACall { span })
            }
        },
        Ast::PrefixOp { op, operand } => {
            let id = resolve_clause_head(db, pending, op)?;
            let t = compile_clause_term(
                db,
                pending,
                attrs,
                scope,
                counter,
                hoisted,
                outer_scopes,
                captures,
                &operand.node,
                operand.span,
            )?;
            // Unary minus is the output-first negation call (ADR-0026(9)):
            // prefix `-x` splat-hoists -(out, x) — the additive/multiplicative
            // arm's discipline, mirrored so stored clauses match interpreter
            // lowering. The splat (`@`) has its own arm above. Every other
            // prefix operator stays an inert 1-item box.
            if op == "-" {
                let out = Value::var_trail("_".into(), next_var(counter));
                hoisted.push(Value::box_(id, vec![out.clone(), t]));
                Ok(out)
            } else {
                Ok(Value::box_(id, vec![t]))
            }
        }
        // ADR-0014 comprehension desugaring, in stored-predicate form:
        // `[x for predicates]` is exactly `@list.collect([x]:: predicates end)` — a
        // fresh output var (this clause's scope, unnamed: the splat's
        // `fresh_unnamed` precedent) spliced into the argument slot, with
        // the collect call pushed onto `hoisted` for the caller to splice
        // immediately before the enclosing predicate. The inline clause compiles
        // through `compile_clause` — its own fresh scope, so binding slots
        // are comprehension-local (the interpreter's per-clause-literal
        // scope rule); its body predicates splice their own hoists innermost-
        // first. Map/set forms go over `map.collect` — a one-parameter
        // clause is the key-only (set) form, two parameters the pair form
        // (ADR-0005).
        Ast::ListComp {
            binding,
            predicates,
        } => {
            let out = Value::var_trail("_".into(), next_var(counter));
            let mut chain = Vec::with_capacity(outer_scopes.len() + 1);
            chain.push(scope.clone());
            chain.extend(outer_scopes.iter().cloned());
            let mut comp_captures: Vec<(Value, Value)> = Vec::new();
            let clause = compile_clause(
                db,
                pending,
                attrs,
                std::slice::from_ref(&**binding),
                predicates,
                counter,
                &chain,
                &mut comp_captures,
            )?;
            hoisted.push(Value::box_(
                resolve_clause_head(db, pending, "list.collect")?,
                vec![out.clone(), clause],
            ));
            Ok(out)
        }
        Ast::SetComp {
            binding,
            predicates,
        } => {
            let out = Value::var_trail("_".into(), next_var(counter));
            let mut chain = Vec::with_capacity(outer_scopes.len() + 1);
            chain.push(scope.clone());
            chain.extend(outer_scopes.iter().cloned());
            let mut comp_captures: Vec<(Value, Value)> = Vec::new();
            let clause = compile_clause(
                db,
                pending,
                attrs,
                std::slice::from_ref(&**binding),
                predicates,
                counter,
                &chain,
                &mut comp_captures,
            )?;
            hoisted.push(Value::box_(
                resolve_clause_head(db, pending, "map.collect")?,
                vec![out.clone(), clause],
            ));
            Ok(out)
        }
        Ast::MapComp {
            key,
            value,
            predicates,
        } => {
            let out = Value::var_trail("_".into(), next_var(counter));
            // the pair sides are two clause-head parameter slots (ADR-0015);
            // cloned here only to fit compile_clause's slice-of-nodes shape
            let params = vec![(**key).clone(), (**value).clone()];
            let mut chain = Vec::with_capacity(outer_scopes.len() + 1);
            chain.push(scope.clone());
            chain.extend(outer_scopes.iter().cloned());
            let mut comp_captures: Vec<(Value, Value)> = Vec::new();
            let clause = compile_clause(
                db,
                pending,
                attrs,
                &params,
                predicates,
                counter,
                &chain,
                &mut comp_captures,
            )?;
            hoisted.push(Value::box_(
                resolve_clause_head(db, pending, "map.collect")?,
                vec![out.clone(), clause],
            ));
            Ok(out)
        }
        // Brace maps in value position: the compile_value arm, clause-scoped
        // — keys and values are terms (variables allowed in values; keys
        // ground at insertion is the runtime rule, ADR-0004, not a load-time
        // check, mirroring compile_value). Nested comprehension hoists splice
        // into the enclosing predicate via the threaded `hoisted`.
        Ast::Map(items) => {
            let mut map = im::OrdMap::new();
            for item in items {
                match &item.node {
                    crate::ast::MapItem::Bare(key) => {
                        map.insert(
                            compile_clause_term(
                                db,
                                pending,
                                attrs,
                                scope,
                                counter,
                                hoisted,
                                outer_scopes,
                                captures,
                                &key.node,
                                key.span,
                            )?,
                            None,
                        );
                    }
                    crate::ast::MapItem::Pair { key, value } => {
                        map.insert(
                            compile_clause_term(
                                db,
                                pending,
                                attrs,
                                scope,
                                counter,
                                hoisted,
                                outer_scopes,
                                captures,
                                &key.node,
                                key.span,
                            )?,
                            Some(compile_clause_term(
                                db,
                                pending,
                                attrs,
                                scope,
                                counter,
                                hoisted,
                                outer_scopes,
                                captures,
                                &value.node,
                                value.span,
                            )?),
                        );
                    }
                }
            }
            Ok(Value::map(map))
        }
        // Clause literals in value position: the three headful/anonymous
        // forms compile to their documented value shapes — the same shapes
        // `materialize` produces for lowered clause literals (interp/unify.rs),
        // so a stored literal and a machine-materialized one are identical.
        // The body compiles through `compile_clause` — its own fresh scope
        // (the per-clause-literal rule), hoists spliced into the literal's
        // own body.
        Ast::ListClause(params, body) => {
            // Anonymous clause literal in value position (ADR-0033): captures
            // over this scope plus the enclosing chain; compile_clause emits
            // the pairs as the box's third item.
            let mut chain = Vec::with_capacity(outer_scopes.len() + 1);
            chain.push(scope.clone());
            chain.extend(outer_scopes.iter().cloned());
            let mut lit_captures: Vec<(Value, Value)> = Vec::new();
            compile_clause(
                db,
                pending,
                attrs,
                params,
                body,
                counter,
                &chain,
                &mut lit_captures,
            )
        }
        Ast::BoxClause(name, params, body) => {
            // named form: the head box folds its params
            // (`some.clause(x):: … end` → clause(some.clause(x), [predicates]))
            // — its own scope map; the counter threads (distinct ids across
            // nesting levels, one deterministic sequence per top-level clause)
            let mut scope2 = HashMap::new();
            let mut literal_captures: Vec<(Value, Value)> = Vec::new();
            let mut head_items = im::Vector::new();
            // Head-param hoists splice at the body's end (end placement).
            let mut head_hoists = Vec::new();
            for p in params {
                head_items.push_back(compile_clause_term(
                    db,
                    pending,
                    attrs,
                    &mut scope2,
                    counter,
                    &mut head_hoists,
                    &[],
                    &mut Vec::new(),
                    &p.node,
                    p.span,
                )?);
            }
            let head = Value::box_(resolve_clause_head(db, pending, name)?, head_items);
            let mut body_v = im::Vector::new();
            for g in body {
                let mut hoisted2 = Vec::new();
                let predicate = compile_clause_term(
                    db,
                    pending,
                    attrs,
                    &mut scope2,
                    counter,
                    &mut hoisted2,
                    // Definition-like: no capture at this literal's own
                    // level; its nested literals capture over scope2 via
                    // their own chain construction (ADR-0033's boundary).
                    &[],
                    &mut literal_captures,
                    &g.node,
                    g.span,
                )?;
                for h in hoisted2 {
                    body_v.push_back(h);
                }
                body_v.push_back(predicate);
            }
            for h in head_hoists {
                body_v.push_back(h);
            }
            let mut pairs = im::Vector::new();
            for (slot, term) in literal_captures.drain(..) {
                pairs.push_back(Value::list(vec![slot, term]));
            }
            Ok(Value::box_(
                crate::idents::CLAUSE,
                vec![head, Value::list(body_v), Value::list(pairs)],
            ))
        }
        Ast::VarClause(name, body) => {
            // bare-variable head (`err:: … end` — the ADR-0016 catch-all
            // handler form): the head slot is the pattern var itself; the
            // handler body co-refers with it (one scope, like the
            // interpreter's handler-scope pin) — its own scope map; the
            // counter threads. Definition-like: no capture at this literal's
            // own level (ADR-0033's boundary).
            let mut scope2 = HashMap::new();
            let mut literal_captures: Vec<(Value, Value)> = Vec::new();
            let head_var = if name == "_" {
                Value::var_trail("_".into(), next_var(counter))
            } else {
                let id = next_var(counter);
                scope2.insert(name.clone(), id.clone());
                Value::var_trail(name.clone(), id)
            };
            let mut body_v = im::Vector::new();
            for g in body {
                let mut hoisted2 = Vec::new();
                let predicate = compile_clause_term(
                    db,
                    pending,
                    attrs,
                    &mut scope2,
                    counter,
                    &mut hoisted2,
                    &[],
                    &mut literal_captures,
                    &g.node,
                    g.span,
                )?;
                for h in hoisted2 {
                    body_v.push_back(h);
                }
                body_v.push_back(predicate);
            }
            let mut pairs = im::Vector::new();
            for (slot, term) in literal_captures.drain(..) {
                pairs.push_back(Value::list(vec![slot, term]));
            }
            Ok(Value::box_(
                crate::idents::CLAUSE,
                vec![head_var, Value::list(body_v), Value::list(pairs)],
            ))
        } // The match above is now exhaustive over the Ast: every concrete-
          // syntax node compiles in clause terms — splat included (the
          // ADR-0013 arm above; the inert `@(...)` box-head form is the
          // generic Box arm, per the parser's carve-out). A new Ast variant
          // fails compilation here, forcing an explicit compile_clause_term
          // decision.
    }
}

/// A predicate list compiled in the given scope — the catch special form's
/// handler-body and body lists: each predicate's own hoists splice immediately
/// before it (the enclosing-predicate splice discipline), the predicates themselves
/// in order. `compile_clause_term` per element; the caller's `hoisted`
/// stays untouched (pattern hoists flush there, never body hoists).
fn compile_goal_list(
    db: &Db,
    pending: &HashMap<String, uuid::Uuid>,
    attrs: &std::collections::HashSet<uuid::Uuid>,
    scope: &mut HashMap<String, crate::value::VarId>,
    counter: &mut u64,
    outer_scopes: &[HashMap<String, crate::value::VarId>],
    captures: &mut Vec<(Value, Value)>,
    body: &[Spanned<Ast>],
) -> Result<Value, LoadError> {
    let mut body_v = im::Vector::new();
    for g in body {
        let mut inner = Vec::new();
        let predicate = compile_clause_term(
            db,
            pending,
            attrs,
            scope,
            counter,
            &mut inner,
            outer_scopes,
            captures,
            &g.node,
            g.span,
        )?;
        for h in inner {
            body_v.push_back(h);
        }
        body_v.push_back(predicate);
    }
    Ok(Value::list(body_v))
}

/// Head resolution inside a clause literal: the ADR-0023(b) session rule —
/// a recorded name (core ident or `db.ident` datom, via pass 1's pending
/// map) uses its entity id; an unrecorded name falls back to the UUIDv5
/// derivation. Operator heads have no entity anywhere, so they land on the
/// derivation — the same id `predicate_value` bakes when the machine materializes
/// a predicate as data (interp/unify.rs), keeping glossary-loaded clause values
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

// ---- The glossary test runner (test-only) ----
//
// The executable-test-suite harness: the `test()` attr clauses glossary
// entries carry (language.md § Glossary entry format) are *the* unit tests
// of the entities they document. The runner loads glossary text through the
// normal loader into a fresh session machine, syncs the `db.ident` datoms
// into the session ident table (the REPL's `:load` walk — this is what lets
// the stored clause values' glossary-minted v7 head ids resolve by name),
// then runs every `test`-attr clause through the machine.
//
// Per test: ≥ 1 solution without a throw → pass; a thrown `report` value
// (the test builtins' assertion failure) fails with its message slot; any
// other throw fails with its rendered error; zero solutions fail plainly.
//
// Effects: writes already run — `db.transact`/`db.retract` dispatch through
// the base command handler on the session basis (ADR-0049; the loaded file
// IS the fixture). `random` draws from the machine's splitmix64 source;
// `uuid.now`/tx ids stamp clock UUIDv7s (`ids::now_v7`) — fresh regardless
// of position, so only db state and `random` draws carry order dependence.
// ADR-0064's per-test rollback snapshots db/checkouts/idents/rng/scheduler
// residue around each clause (a full-value `Machine` clone), so the
// fixture rule is "mint fresh, touch nothing shared" and there is no
// manual state restoration. `random` is re-seeded per test: tests are
// order-independent and a `random`-using test is repeatable. A test
// pinning specific random values provides a handler over the head instead
// (ADR-0018's seeded-handler pattern); the runner never establishes
// handlers — the base environment is the test environment.
/// Load each source in order into a fresh machine and sync the session
/// ident table (the `:load` walk, ADR-0023(a)). Panics on a load failure
/// (callers feed it known-good text; load errors are the loader's own
/// tests' business). The shared setup for every glossary-consuming runner
/// — the test-attr runner and the screenshot runner (`render-demo --bless`,
/// so this is runtime code, not test code). Multi-source callers load the
/// vocabulary first so a later source's idents resolve against it.
#[cfg(test)]
pub(crate) fn load_machine_with(texts: &[&str]) -> crate::interp::machine::Machine {
    let mut m = crate::interp::machine::Machine::new();
    for text in texts {
        load_glossary_into(
            &mut m.db,
            &mut m.checkout,
            text,
            None,
            crate::db::TxStamp::Fresh,
        )
        .unwrap_or_else(|e| panic!("glossary load failed: {e:?}"));
    }
    finish_machine(m)
}

/// Load groups of named sources into a fresh machine: each group is one
/// combined multi-source transaction, groups commit in order. The boot's
/// stdlib is one group (one transaction, order-independent entries), the
/// demo or fixture is a later group.
pub(crate) fn load_machine_with_sources(
    groups: &[&[Source<'_>]],
) -> crate::interp::machine::Machine {
    let mut m = crate::interp::machine::Machine::new();
    for group in groups {
        load_sources_into(
            &mut m.db,
            &mut m.checkout,
            group,
            None,
            crate::db::TxStamp::Fresh,
        )
        .unwrap_or_else(|e| panic!("glossary load failed: {e:?}"));
    }
    finish_machine(m)
}

fn finish_machine(mut m: crate::interp::machine::Machine) -> crate::interp::machine::Machine {
    // The bundled faces seed as database content (ADR-0078 decision 2):
    // one anonymous character entity per compiled glyph. No-op on loads
    // without the font vocabulary (a non-glossary text set).
    crate::faces::seed_faces(&mut m.db, &mut m.checkout)
        .unwrap_or_else(|e| panic!("face seed failed: {e}"));
    // The direct load bypasses the command channel (the boundary-internal
    // write path, ADR-0049 decision 5), so the running
    // task's read snapshot must be advanced by hand (ADR-0045 decision
    // 6's own-write rule — the loader IS this machine's writer).
    m.view = std::sync::Arc::new(m.checkout.clone());
    // the `:load` walk: sync every db.ident datom into the session
    // ident table so stored clause values' v7 head ids resolve by name
    for d in m
        .checkout
        .datoms(None, Some(crate::idents::DB_IDENT), None)
        .collect::<Vec<_>>()
    {
        if let Ok(name) = d.value.resolve_string() {
            m.idents.register_entity(d.entity, name);
        }
    }
    m
}

/// The native harness's setup: the disk glossary plus the disk demo data
/// file, loaded in order onto one fresh machine — the vocabulary first, so
/// the demo entries' idents resolve against it. Reading from disk (not the
/// bundled constants) keeps the dev loop rebuild-free; the drift tests
/// keep the bundled copies honest by construction (they ARE the files).
/// Panics on a load failure (same contract as [`load_machine_with`]).
pub(crate) fn load_disk_machine() -> crate::interp::machine::Machine {
    crate::perf::count::disk_load();
    let stdlib_pairs = crate::validator::read_stdlib_sources().expect("stdlib readable");
    let demo = crate::validator::read_demo_text().expect("demo data readable");
    let stdlib: Vec<Source> = stdlib_pairs
        .iter()
        .map(|(path, text)| Source {
            path: path.as_str(),
            text: text.as_str(),
        })
        .collect();
    let demo_sources = [Source {
        path: "mnt/demo.mnt",
        text: demo.as_str(),
    }];
    load_machine_with_sources(&[&stdlib, &demo_sources])
}

/// The run-shared template fixture (ADR-0087): the disk machine loaded once
/// per run and cloned per test/scene (~0.2ms) instead of re-derived
/// (~2.16s of interpreter work). A clone of the just-loaded template is
/// semantically indistinguishable from a fresh load — [`load_disk_machine`]
/// is a pure function of the two disk files — and every caller receives a
/// private machine it may mutate freely. The template is never handed out
/// by reference (the lock guards it); dev-loop freshness is unchanged, as
/// the one disk read happens per run.
pub(crate) fn template_machine() -> crate::interp::machine::Machine {
    static TEMPLATE: std::sync::OnceLock<std::sync::Mutex<crate::interp::machine::Machine>> =
        std::sync::OnceLock::new();
    TEMPLATE
        .get_or_init(|| std::sync::Mutex::new(load_disk_machine()))
        .lock()
        .expect("template machine lock poisoned")
        .clone()
}

/// The runtime fixture template (ADR-0171): the disk glossary plus the
/// test-only fixture source (`src/test_fixtures.mnt`), loaded once per run
/// and cloned per driver test. The fixture machine is the machinery tests'
/// world — `ui.screen.root`, the fixture board and morphs, and the fixture
/// views — deliberately NOT the demo: the demo namespace is application
/// content, and a demo edit must not break a machinery claim. Loading rides
/// the ordinary loader path (so the fixture entries get the same parse and
/// validator coverage as any source) and the same one-load-per-run template
/// seam as [`template_machine`].
#[cfg(test)]
pub(crate) fn fixture_machine() -> crate::interp::machine::Machine {
    static TEMPLATE: std::sync::OnceLock<std::sync::Mutex<crate::interp::machine::Machine>> =
        std::sync::OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let stdlib_pairs = crate::validator::read_stdlib_sources().expect("stdlib readable");
            let fixture = std::fs::read_to_string(crate::validator::FIXTURE_PATH)
                .expect("fixture source readable");
            let stdlib: Vec<Source> = stdlib_pairs
                .iter()
                .map(|(path, text)| Source {
                    path: path.as_str(),
                    text: text.as_str(),
                })
                .collect();
            let fixture_sources = [Source {
                path: "src/test_fixtures.mnt",
                text: fixture.as_str(),
            }];
            std::sync::Mutex::new(load_machine_with_sources(&[&stdlib, &fixture_sources]))
        })
        .lock()
        .expect("fixture machine lock poisoned")
        .clone()
}

#[cfg(test)]
pub(crate) mod test_runner {
    use super::load_machine_with;
    use crate::interp::printer;

    /// One glossary test's outcome. `entity` is the tested entry's
    /// `db.ident` name; `clause` the test clause rendered as data; `desc`
    /// the test's description when the attr carries one (ADR-0072: the
    /// clause's one ground string parameter), None for the unnamed
    /// `test()` form.
    #[derive(Debug)]
    pub(crate) struct TestOutcome {
        pub entity: String,
        pub clause: String,
        pub desc: Option<String>,
        pub passed: bool,
        pub detail: Option<String>,
    }

    use crate::interp::builtins::test_throw_detail;

    /// Load `text` and run every `test` attr clause, in EAVT datom order.
    /// Panics on a load failure (the harness's input is known-good; load
    /// errors are the loader's own tests' business).
    pub(crate) fn run_test_attrs(texts: &[&str]) -> Vec<TestOutcome> {
        let mut m = load_machine_with(texts);
        // the `test` attr entity: resolve through the loaded db.ident datoms
        let test_attr = m
            .checkout
            .entities_by_value(
                crate::idents::DB_IDENT,
                &crate::value::Value::string("test".into()),
            )
            .first()
            .copied()
            .unwrap_or_else(|| panic!("glossary defines no `test` attr"));
        let datoms: Vec<_> = m.checkout.datoms(None, Some(test_attr), None).collect();
        datoms
            .into_iter()
            .map(|d| {
                let entity = m
                    .idents
                    .name(&d.entity)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("<entity {}>", d.entity));
                let clause = printer::render_display(&d.value, &m.idents);
                // ADR-0072: one ground string parameter is the test's
                // description — peeled here for the report lines, and the
                // body below runs like the zero-parameter form's.
                let desc = crate::interp::builtins::stored_test_description(&d.value);
                // ADR-0064: every test runs against a snapshot of the
                // pristine post-load machine, and its writes — db, entropy
                // draws, ident registrations, scheduler residue — are
                // restored before the next test. Independence is machinery,
                // not discipline; the outcome is captured before the
                // restore so failure details render against the failing
                // state.
                let snap = m.snapshot();
                // The verdict: a reason string on failure, None on pass.
                let verdict = match crate::interp::builtins::stored_clause_body(&m, &d.value) {
                    Err(v) => Some(format!(
                        "test clause is not runnable: {}",
                        test_throw_detail(&mut m, &v)
                    )),
                    Ok((params, _body, ..)) if !params.is_empty() && desc.is_none() => {
                        // the loader's `test()` form compiles to
                        // `clause([], …)`; a parameterized test clause has
                        // no call arguments to unify, so it is not runnable
                        // as written — the one exception being the
                        // description shape (ADR-0072: one ground string
                        // parameter), which `desc` already peeled and whose
                        // body runs like the zero-parameter form's
                        Some(format!(
                            "test clause has {} parameters (expected none, or one description string)",
                            params.len()
                        ))
                    }
                    Ok((_, body, ..)) => match m.for_each_solution(body, Vec::new()) {
                        Err(v) => Some(test_throw_detail(&mut m, &v)),
                        Ok(entries) => {
                            if entries.is_empty() {
                                Some("test clause had no solutions".to_string())
                            } else {
                                None
                            }
                        }
                    },
                };
                m.restore(snap);
                TestOutcome {
                    entity,
                    clause,
                    desc,
                    passed: verdict.is_none(),
                    detail: verdict,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{ValueData, VarId};

    /// The message-table drift test (ADR-0048): the boot-seeded message
    /// clauses (printer.rs's MESSAGE_CLAUSES_SOURCE, loaded by
    /// `Machine::new`) and the real glossary's case entries are the same
    /// text compiled twice — value equality is the pin. A value drift shows
    /// up as the real load retracting and re-asserting the message attr
    /// (byte inequality); this test reads the seeded values, loads the real
    /// glossary over them, and asserts every case's `db.error.message` attr
    /// came through untouched.
    #[test]
    fn message_clauses_match_the_boot_seeds() {
        use crate::interp::machine::Machine;
        let mut m = Machine::new();
        let cases = [
            "db.error.type_mismatch",
            "db.error.does_not_exist",
            "db.error.not_found",
            "db.error.parse",
            "db.error.constraint",
            "db.error.unhandled",
            "db.error.wrapped",
        ];
        let seeded: Vec<_> = cases
            .iter()
            .map(|c| {
                m.checkout
                    .attr_values(crate::idents::id(c), crate::idents::DB_ERROR_MESSAGE)
            })
            .collect();
        for (c, v) in cases.iter().zip(&seeded) {
            assert_eq!(v.len(), 1, "{c} carries exactly one seeded message clause");
        }
        // the real glossary loads over the seeds
        let text = crate::validator::read_stdlib_text().unwrap();
        crate::glossary::load_glossary_into(
            &mut m.db,
            &mut m.checkout,
            &text,
            None,
            crate::db::TxStamp::Fresh,
        )
        .expect("real glossary load failed");
        for (c, before) in cases.iter().zip(&seeded) {
            let after = m
                .checkout
                .attr_values(crate::idents::id(c), crate::idents::DB_ERROR_MESSAGE);
            assert_eq!(
                before, &after,
                "message-clause drift on {c}: the glossary's compiled item differs from the boot seed"
            );
        }
        // behavioral parity: the renderer answers over the loaded glossary
        let err = crate::interp::builtins::does_not_exist("nope", 1);
        assert_eq!(
            m.standard_error_message(&err).unwrap(),
            "nope/1 does not exist"
        );
    }

    fn load(db: &mut Db, text: &str) -> LoadSummary {
        load_glossary(db, text).unwrap_or_else(|e| panic!("load failed: {e:?}"))
    }

    fn id_of(db: &Db, name: &str) -> uuid::Uuid {
        db.entities_by_value(crate::idents::DB_IDENT, &Value::string(name.to_string()))
            .first()
            .copied()
            .unwrap_or_else(|| panic!("no ident {name}"))
    }

    const RELOAD_FIXTURE_V1: &str = r#"
predicate(db.doc("the predicate attr"))
db.doc(db.id("3d70f5bc-445a-5fd7-8051-a72dbccbc9f3") db.doc("the doc attr"))
db.attr(db.id("4c0dcac5-731b-5890-9949-35f983123de8") db.doc("attr schema"))
dbl(
    db.id("8d814548-2a8f-5743-842a-0088ec5d5f6c")
    db.doc("version one: doubling")
    [out, n]::
        out = n + n
    end
)
"#;

    const RELOAD_FIXTURE_V2: &str = r#"
predicate(db.doc("the predicate attr"))
db.doc(db.id("3d70f5bc-445a-5fd7-8051-a72dbccbc9f3") db.doc("the doc attr"))
db.attr(db.id("4c0dcac5-731b-5890-9949-35f983123de8") db.doc("attr schema"))
dbl(
    db.id("8d814548-2a8f-5743-842a-0088ec5d5f6c")
    db.doc("version two: squaring")
    [out, n]::
        out = n * n
    end
)
"#;

    #[test]
    fn reload_of_unchanged_text_carries_no_datoms() {
        // ADR-0025 idempotent load: every (entity, attr) already holds the
        // value the second load would assert, so the second transaction is a
        // no-op — no duplicate datoms for db.datom to match twice
        let mut db = Db::new();
        let first = load(&mut db, RELOAD_FIXTURE_V1);
        assert!(first.datoms_inserted > 0);
        let second = load(&mut db, RELOAD_FIXTURE_V1);
        assert_eq!(second.datoms_inserted, 0);
        assert_eq!(second.entities_minted, 0);
        // and the entity holds exactly one predicate() datom
        let e = id_of(&db, "dbl");
        let predicate_attr = id_of(&db, "predicate");
        assert_eq!(db.attr_values(e, predicate_attr).len(), 1);
    }

    #[test]
    fn reload_replaces_an_edited_clause() {
        // the development loop: load, edit the file, re-load — the edited
        // predicate() attr replaces (the retract carried in the same transaction,
        // ADR-0009's discipline), it does not stack
        let mut db = Db::new();
        load(&mut db, RELOAD_FIXTURE_V1);
        let e = id_of(&db, "dbl");
        let predicate_attr = id_of(&db, "predicate");
        let second = load(&mut db, RELOAD_FIXTURE_V2);
        // two retracts (doc + predicate) + two asserts
        assert_eq!(second.datoms_inserted, 4);
        let predicates = db.attr_values(e, predicate_attr);
        assert_eq!(
            predicates.len(),
            1,
            "the edited clause replaced, not stacked"
        );
        // the surviving clause is version two: both versions store the same
        // two-predicate splat-hoisted shape (hoisted op, then =(out, fresh)), so
        // distinguish by the hoisted predicate's head — `*`'s derivation, not `+`'s
        let (_, items) = predicates[0].resolve_box().unwrap();
        let crate::value::ValueData::Box { items: body, .. } = &*items[1].0 else {
            panic!("clause body not a list")
        };
        assert_eq!(body.len(), 2);
        let crate::value::ValueData::Box {
            id: hoisted_head, ..
        } = &*body[0].0
        else {
            panic!("body predicate not a box")
        };
        assert_eq!(*hoisted_head, crate::idents::id("*"));
    }

    #[test]
    fn reload_preserves_repeated_attrs() {
        // the diff is per (entity, attr), not per item: a repeated attr
        // (several values on one entity — the db.index / db.schema shape)
        // must survive a re-load intact, and drop exactly the values the
        // edited file no longer carries
        let text_v1 = concat!(
            "predicate(db.doc(\"g\"))\n",
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000a4\") db.doc(\"d\"))\n",
            "idx.v(db.id(\"a1400000-0000-4000-8000-0000000000a5\") db.doc(\"a repeated attr\"))\n",
            "one(db.id(\"a1400000-0000-4000-8000-0000000000d1\") db.doc(\"1\"))\n",
            "two(db.id(\"a1400000-0000-4000-8000-0000000000d2\") db.doc(\"2\"))\n",
            "idx(db.id(\"a1400000-0000-4000-8000-0000000000d3\")\n",
            "    db.doc(\"multi-valued\") db.schema(db.namespace())\n",
            "    idx.v(one())\n",
            "    idx.v(two())\n",
            ")\n",
        );
        let text_v2 = concat!(
            "predicate(db.doc(\"g\"))\n",
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000a4\") db.doc(\"d\"))\n",
            "idx.v(db.id(\"a1400000-0000-4000-8000-0000000000a5\") db.doc(\"a repeated attr\"))\n",
            "one(db.id(\"a1400000-0000-4000-8000-0000000000d1\") db.doc(\"1\"))\n",
            "two(db.id(\"a1400000-0000-4000-8000-0000000000d2\") db.doc(\"2\"))\n",
            "idx(db.id(\"a1400000-0000-4000-8000-0000000000d3\")\n",
            "    db.doc(\"multi-valued\") db.schema(db.namespace())\n",
            "    idx.v(one())\n",
            ")\n",
        );
        let mut db = Db::new();
        load(&mut db, text_v1);
        let idx = id_of(&db, "idx");
        let attr = id_of(&db, "idx.v");
        // unchanged re-load: the repeated attr survives untouched, 0 datoms
        let second = load(&mut db, text_v1);
        assert_eq!(second.datoms_inserted, 0);
        assert_eq!(db.attr_values(idx, attr).len(), 2);
        // edited re-load: one value gone — exactly one retract, no assert
        let third = load(&mut db, text_v2);
        assert_eq!(third.datoms_inserted, 1);
        assert_eq!(db.attr_values(idx, attr).len(), 1);
    }

    #[test]
    fn probe_real_result_clause() {
        let text = crate::validator::read_stdlib_text().unwrap();
        let mut db = Db::new();
        load(&mut db, &text);
        let result = id_of(&db, "result");
        let predicate = id_of(&db, "predicate");
        let predicates = db.attr_values(result, predicate);
        for g in &predicates {
            eprintln!("raw: {g:?}");
        }
    }

    #[test]
    fn load_real_glossary() {
        let text = crate::validator::read_stdlib_text().unwrap();
        let mut db = Db::new();
        let before = db.datoms().count();
        let summary = load(&mut db, &text);
        let delta = db.datoms().count() - before;
        // the load's log delta is exactly the idempotence diff — one datom
        // per staged assert/retract. The load carries no command datom (an
        // engine-internal load — absence is the marker, ADR-0049 decision
        // 3); the REPL's `:load` would stamp its path. Against a fresh
        // (core-seeded) basis the diff also RETRACTS
        // core schema-graph seed edges where the glossary's minted ids
        // disagree with the derivations (database-wins, ADR-0023(d):
        // db.error and db.type are non-reserved names, so the glossary
        // mints fresh entities and replaces the derivation-id seed edges on
        // the reserved case entities), and seed datoms the file carries
        // identically (db.schema's self-membership) skip the assert.
        // the load transaction also stamps its commit time (db.tx.at,
        // ADR-0206) — one metadata datom beyond the staged data diff
        assert_eq!(delta, summary.datoms_inserted + 1, "summary: {summary:?}");
        // and every retract touches only a core-seed schema edge — the load
        // never retracts anything else from a fresh basis
        let new_datoms: Vec<&Datom> = db.datoms().skip(before).collect();
        assert_eq!(new_datoms.len(), delta);
        for d in &new_datoms {
            assert!(
                d.op != Op::Retract
                    || d.attribute == crate::idents::DB_SCHEMA
                    || d.attribute == crate::idents::DB_SCHEMA_EXTENDS,
                "unexpected retract: {d:?}"
            );
        }
    }

    #[test]
    fn entry_idents_resolve() {
        let text = crate::validator::read_stdlib_text().unwrap();
        let entries = crate::validator::parse_entries(&text).unwrap();
        let mut db = Db::new();
        load(&mut db, &text);
        for entry in &entries {
            let Some(name) = &entry.head else {
                continue; // the glossary is all named entries
            };
            assert!(
                !db.entities_by_value(crate::idents::DB_IDENT, &Value::string(name.clone()))
                    .is_empty(),
                "entry {name} unresolved"
            );
        }
        // entries sharing names with core idents map to the exact core ids
        for (name, ident) in crate::idents::ALL {
            if entries.iter().any(|e| e.head.as_deref() == Some(name)) {
                assert_eq!(id_of(&db, name), ident, "core ident {name} reminted");
            }
        }
    }

    #[test]
    fn entry_attrs_stored() {
        let text = crate::validator::read_stdlib_text().unwrap();
        let mut db = Db::new();
        load(&mut db, &text);
        let int = id_of(&db, "int");
        let db_doc = id_of(&db, "db.doc");
        let db_schema = id_of(&db, "db.schema");
        let value = id_of(&db, "value");

        let docs = db.attr_values(int, db_doc);
        // int's db.doc is the structured-text form (ADR-0035): one para whose
        // runs are prose, a text.code run for the int() self-reference, more
        // prose, a text.code run for the int(x) predicate form, and the
        // closing prose. (External references -- database.md, stdlib.md --
        // live in the `// Refs:` comment above the entry, not in db.doc.)
        let list = id_of(&db, "list");
        let para = id_of(&db, "text.para");
        let code = id_of(&db, "text.code");
        let expected_doc = Value::box_(
            list,
            vec![Value::box_(
                para,
                vec![Value::box_(
                    list,
                    vec![
                        Value::string(
                            "a signed integer. Overloaded by arity: as a type expression, ".to_string(),
                        ),
                        Value::box_(code, vec![Value::string("int()".to_string())]),
                        Value::string(" matches every int value".to_string()),
                        Value::string("; as a predicate, ".to_string()),
                        Value::box_(code, vec![Value::string("int(x)".to_string())]),
                        Value::string(concat!(
                            " is the runtime check -- succeeds iff x derefs to an int value. Never ",
                            "throws: another type fails the predicate, as does an unresolved argument -- ",
                            "an unbound variable has no type to check yet, so the check is ",
                            "order-sensitive."
                        ).to_string()),
                    ],
                )],
            )],
        );
        assert_eq!(docs, vec![expected_doc]);

        // db.schema items store their item values: box(value, []) — plus the
        // predicate.builtin marker (int is a builtin predicate: the runtime check)
        let predicate_builtin = id_of(&db, "predicate.builtin");
        let schemas = db.attr_values(int, db_schema);
        assert_eq!(
            schemas,
            vec![
                Value::box_(value, vec![]),
                Value::box_(predicate_builtin, vec![]),
                Value::box_(crate::idents::DB_NAMESPACE, vec![]),
            ]
        );
    }

    #[test]
    fn loads_clause_items() {
        // language.md § Glossary entry format's example: a predicate clause
        // (anonymous) and a named test clause on one entity, compiled to the
        // documented `clause(params, predicates)` box values.
        let text = concat!(
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d0\") db.doc(\"doc attr\") db.schema(db.attr()))\n",
            "db.attr(db.id(\"a1400000-0000-4000-8000-0000000000d1\") db.doc(\"attr schema\") db.schema(db.schema()))\n",
            "db.schema(db.doc(\"schema attr\") db.schema(db.attr()))\n",
            "predicate(db.doc(\"a predicate attr\") db.schema(db.attr()))\n",
            "test(db.id(\"a1400000-0000-4000-8000-0000000000d2\") db.doc(\"a test attr\") db.schema(db.attr()))\n",
            "test.ok(db.id(\"a1400000-0000-4000-8000-0000000000d3\") db.doc(\"assert ok\") db.schema(predicate()))\n",
            "test.fail(db.id(\"a1400000-0000-4000-8000-0000000000d4\") db.doc(\"assert fail\") db.schema(predicate()))\n",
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

        // the predicate clause: clause([out, min, max], [>=(out, min), <(out, max)])
        let predicate = id_of(&db, "predicate");
        let predicate_clauses = db.attr_values(rt, predicate);
        assert_eq!(predicate_clauses.len(), 1);
        let (head, items) = predicate_clauses[0].resolve_box().unwrap();
        assert_eq!(head, crate::idents::CLAUSE);
        assert_eq!(
            items.len(),
            3,
            "params, predicates, capture pairs (ADR-0033)"
        );
        let (caps_h, caps_i) = items[2].resolve_box().unwrap();
        assert_eq!(caps_h, crate::idents::LIST);
        assert!(caps_i.is_empty(), "definitions capture nothing");
        let params = items[0].resolve_box().unwrap().1; // list box
        assert_eq!(params.len(), 3);
        let var_name = |v: &Value| v.resolve_var().unwrap().0.to_string();
        assert_eq!(var_name(&params[0]), "out");
        assert_eq!(var_name(&params[1]), "min");
        assert_eq!(var_name(&params[2]), "max");
        let body = items[1].resolve_box().unwrap().1; // list box
        assert_eq!(body.len(), 2);
        // body predicates are operator boxes whose var occurrences share the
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
        assert_eq!(
            items.len(),
            3,
            "params, predicates, capture pairs (ADR-0033)"
        );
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
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d5\") db.doc(\"doc\"))\nfoo(db.id(\"a1400000-0000-4000-8000-0000000000d6\") db.doc(\"x\") err:: ok() end)",
        )
        .unwrap_err();
        let LoadError::BareHeadItem { span } = err else {
            panic!("expected BareHeadItem, got {err:?}")
        };
        // the span points at the item (after foo's db.doc item)
        assert!(span.start > "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d5\") db.doc(\"doc\"))\nfoo(db.id(\"a1400000-0000-4000-8000-0000000000d6\") db.doc(\"x\")".len());
    }

    // ADR-0109 fixtures: `db.doc`/`db.attr` named entries to resolve item
    // heads against, a named neighbor to point at, and the anonymous
    // transcript-style datum pinned by its id.
    const ANON_BASE: &str = concat!(
        "predicate(db.doc(\"the predicate attr\"))\n",
        "db.doc(db.id(\"3d70f5bc-445a-5fd7-8051-a72dbccbc9f3\") db.doc(\"the doc attr\"))\n",
        "db.attr(db.id(\"4c0dcac5-731b-5890-9949-35f983123de8\") db.doc(\"attr schema\"))\n",
        "dbl(db.id(\"8d814548-2a8f-5743-842a-0088ec5d5f6c\") db.doc(\"named neighbor\"))\n",
    );
    const ANON_ENTRY_ID: &str = "01a23790-0000-7000-8000-0000000000b1";

    fn anon_entry(doc: &str) -> String {
        format!(
            concat!(
                "{{\n",
                "    db.id(\"{}\")\n",
                "    db.doc(\"{}\")\n",
                "    db.attr(dbl())\n",
                "}}\n",
            ),
            ANON_ENTRY_ID, doc
        )
    }

    fn anon_entity() -> uuid::Uuid {
        uuid::Uuid::parse_str(ANON_ENTRY_ID).unwrap()
    }

    #[test]
    fn anonymous_entry_loads_without_an_ident() {
        // ADR-0109: the items land on the pinned id; NO `db.ident` datom is
        // emitted — the entity is referenced by lookup and never by name.
        let mut db = Db::new();
        let summary = load(
            &mut db,
            &format!("{ANON_BASE}{}", anon_entry("an instance datum")),
        );
        assert_eq!(summary.entities_anonymous, 1);
        assert_eq!(summary.entities_minted, 3);
        let e = anon_entity();
        let db_ident = crate::idents::DB_IDENT;
        assert!(
            db.attr_values(e, db_ident).is_empty(),
            "an anonymous entry must not carry a db.ident datom"
        );
        // the attrs are readable by lookup over the pinned id
        let db_doc = id_of(&db, "db.doc");
        assert_eq!(
            db.attr_values(e, db_doc),
            vec![Value::string("an instance datum".to_string())]
        );
        let db_attr = id_of(&db, "db.attr");
        let dbl = id_of(&db, "dbl");
        assert_eq!(
            db.attr_values(e, db_attr),
            vec![Value::box_(dbl, Vec::new())]
        );
    }

    #[test]
    fn anonymous_entry_reloads_idempotent_and_replaces() {
        // The ADR-0048 `:load` discipline verbatim, keyed on the pinned id:
        // an unchanged re-load carries zero datoms; an edited one replaces
        // the entity's attrs in one transaction. An anonymous entry never
        // mints at load.
        let text = format!("{ANON_BASE}{}", anon_entry("version one"));
        let mut db = Db::new();
        load(&mut db, &text);
        let second = load(&mut db, &text);
        assert_eq!(second.datoms_inserted, 0);
        assert_eq!(second.entities_minted, 0);
        assert_eq!(second.entities_anonymous, 1);

        // the edit: same pinned id, changed db.doc value
        let edited = format!("{ANON_BASE}{}", anon_entry("version two"));
        let third = load(&mut db, &edited);
        assert_eq!(third.datoms_inserted, 2, "one retract + one assert");
        let e = anon_entity();
        let db_doc = id_of(&db, "db.doc");
        assert_eq!(
            db.attr_values(e, db_doc),
            vec![Value::string("version two".to_string())]
        );
    }

    #[test]
    fn anonymous_entry_clause_items_compile() {
        // The item compiler is head-agnostic (ADR-0109): an anonymous
        // clause item is the `predicate` attr of the pinned entity, exactly
        // as on a named entry.
        let text = format!(
            "{ANON_BASE}{}",
            concat!(
                "{\n",
                "    db.id(\"01a23790-0000-7000-8000-0000000000b1\")\n",
                "    [out, n]::\n",
                "        out = n + n\n",
                "    end\n",
                "}\n",
            )
        );
        let mut db = Db::new();
        load(&mut db, &text);
        let e = anon_entity();
        let predicate = id_of(&db, "predicate");
        let clauses = db.attr_values(e, predicate);
        assert_eq!(clauses.len(), 1);
        let (head, items) = clauses[0].resolve_box().unwrap();
        assert_eq!(head, crate::idents::CLAUSE);
        assert_eq!(items.len(), 3, "params, predicates, capture pairs");
        let params = items[0].resolve_box().unwrap().1;
        assert_eq!(params.len(), 2);
    }

    #[test]
    fn anonymous_entry_requires_and_pins_its_id() {
        // No `db.id` — the entry has no reload identity; the load refuses.
        let mut db = Db::new();
        let err = load_glossary(&mut db, &format!("{ANON_BASE}{{ db.doc(\"x\") }}\n")).unwrap_err();
        assert!(
            matches!(err, LoadError::AnonymousMissingDbId { .. }),
            "{err:?}"
        );
        assert!(err.message().contains("anonymous"));

        // A colliding id — anonymous vs anonymous, and anonymous vs named —
        // is the same fork the named check refuses.
        let mut db = Db::new();
        let text = format!(
            "{ANON_BASE}{}{{\n    db.id(\"{}\")\n}}\n",
            anon_entry("first"),
            ANON_ENTRY_ID
        );
        let err = load_glossary(&mut db, &text).unwrap_err();
        assert!(
            matches!(err, LoadError::AnonymousDbIdCollision { .. }),
            "{err:?}"
        );
        let mut db = Db::new();
        let text =
            format!("{ANON_BASE}{{\n    db.id(\"8d814548-2a8f-5743-842a-0088ec5d5f6c\")\n}}\n");
        let err = load_glossary(&mut db, &text).unwrap_err();
        let LoadError::AnonymousDbIdCollision { other, .. } = err else {
            panic!("expected AnonymousDbIdCollision, got {err:?}")
        };
        assert_eq!(other, "dbl");
    }

    #[test]
    fn anonymous_entry_pair_items_are_a_parse_error() {
        // A `=>` pair inside an anonymous entry is a load error (a Parse
        // error from parse_entries), not datoms-of-something-else.
        let mut db = Db::new();
        let err = load_glossary(&mut db, &format!("{ANON_BASE}{{ a => dbl() }}\n")).unwrap_err();
        let LoadError::Parse(errors) = err else {
            panic!("expected a parse error, got {err:?}")
        };
        assert!(
            errors.iter().any(|e| e.message.contains("key-only")),
            "{errors:?}"
        );
    }

    #[test]
    fn mint_assigns_anonymous_ids_inside_the_brace() {
        // ADR-0109's `--mint` fixup: the id line goes just inside the `{`;
        // a second run is a no-op (idempotence); a pre-seeded collision is
        // refused before any write.
        let dir = std::env::temp_dir().join(format!("mentaculus-mint-anon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("anon.mnt");
        std::fs::write(&path, format!("{ANON_BASE}{{\n    db.doc(\"x\")\n}}\n")).unwrap();

        let line = mint_db_ids(&path).unwrap();
        assert!(line.contains("1 minted"), "{line}");
        let text = std::fs::read_to_string(&path).unwrap();
        let marker = format!("{{\n    db.id(\"");
        assert!(
            text.contains(&marker),
            "id line not inside the brace: {text}"
        );
        // the file loads
        let mut db = Db::new();
        load(&mut db, &text);

        // idempotent: everything carries ids now
        let line = mint_db_ids(&path).unwrap();
        assert!(line.contains("0 minted"), "{line}");
        let again = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, again, "a second mint rewrote the file");

        // collision: two entries claiming one id refuse before any write
        let id = uuid::Uuid::parse_str(ANON_ENTRY_ID).unwrap();
        let collision = format!(
            concat!(
                "db.doc(db.id(\"3d70f5bc-445a-5fd7-8051-a72dbccbc9f3\") db.doc(\"d\"))\n",
                "foo(db.id(\"{}\") db.doc(\"y\"))\n",
                "{{\n",
                "    db.id(\"{}\")\n",
                "}}\n",
            ),
            id.hyphenated(),
            id.hyphenated()
        );
        let cpath = dir.join("collision.mnt");
        std::fs::write(&cpath, collision).unwrap();
        let err = mint_db_ids(&cpath).unwrap_err();
        assert!(err.contains("collides"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// One `db.id` ledger over sources that load into one machine. The
    /// loader's own ledger is per call, so this drift helper is what catches
    /// a vocabulary entry and a demo entry claiming one pinned id.
    fn cross_file_db_id_collisions(sources: &[(&str, &str)]) -> Result<(), String> {
        let mut claims: HashMap<uuid::Uuid, String> = HashMap::new();
        for (source, text) in sources {
            let entries = crate::validator::parse_entries(text)
                .unwrap_or_else(|errors| panic!("{source} failed to parse: {errors:?}"));
            for entry in entries {
                let Some((id, _span)) = extract_db_id(&entry.items)
                    .unwrap_or_else(|e| panic!("{source} has an invalid db.id: {e:?}"))
                else {
                    continue;
                };
                let claim = format!("{source}:{}", crate::validator::entry_name(&entry));
                if let Some(first) = claims.insert(id, claim.clone()) {
                    return Err(format!("db.id {id} claimed by both {first} and {claim}"));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn sources_loaded_together_have_disjoint_db_ids() {
        let stdlib = crate::validator::read_stdlib_sources().unwrap();
        let demo = crate::validator::read_demo_text().unwrap();
        let mut sources: Vec<(&str, &str)> = stdlib
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        sources.push(("mnt/demo.mnt", demo.as_str()));
        if let Err(e) = cross_file_db_id_collisions(&sources) {
            panic!("the boot sources alias an entity: {e}");
        }
    }

    #[test]
    fn cross_file_db_id_check_catches_a_collision() {
        let shared = "01a2400a-0000-7000-8000-0000000000f1";
        let first = format!("first(db.id(\"{shared}\") db.doc(\"first\"))\n");
        let second = format!("second(db.id(\"{shared}\") db.doc(\"second\"))\n");
        let err = cross_file_db_id_collisions(&[("first.mnt", &first), ("second.mnt", &second)])
            .expect_err("a shared pinned id must be refused");
        assert!(err.contains("first.mnt:first"), "{err}");
        assert!(err.contains("second.mnt:second"), "{err}");

        let other = "second(db.id(\"01a2400a-0000-7000-8000-0000000000f2\") db.doc(\"second\"))\n";
        cross_file_db_id_collisions(&[("first.mnt", &first), ("second.mnt", &other)])
            .expect("distinct ids pass");
    }

    #[test]
    fn single_tx_atomic() {
        let text = crate::validator::read_stdlib_text().unwrap();
        let mut db = Db::new();
        let before: std::collections::BTreeSet<Datom> = db.datoms().cloned().collect();
        load(&mut db, &text);
        let new: Vec<&Datom> = db.datoms().filter(|d| !before.contains(d)).collect();
        assert!(!new.is_empty());
        let txs: std::collections::BTreeSet<uuid::Uuid> = new.iter().map(|d| d.tx).collect();
        assert_eq!(txs.len(), 1, "load spanned multiple transactions");
    }

    #[test]
    fn catch_handler_compiles_in_the_enclosing_scope() {
        // The catch special form (ADR-0016 §7; lower_catch's "nothing pushes
        // a scope" stance): the handler clause and the catch body compile in
        // the CURRENT clause scope — the handler body co-refers with the
        // enclosing clause's variables (`err:: out = fail(err) end` binds
        // the clause's `out`) and with its own head pattern var — so the
        // stored shape matches the machine's materialized catch box, which
        // serializes handler predicates with the enclosing clause's var ids
        // (unify.rs's Catch arm: "enclosing-scope co-reference survives").
        // The generic clause-literal arms keep their fresh scopes (the
        // clause-literal precedent) — only the catch handler is pinned.
        let text = concat!(
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d7\") db.doc(\"doc\"))\n",
            "predicate(db.doc(\"g\"))\n",
            "fail(db.doc(\"f\"))\n",
            "result(db.id(\"a1400000-0000-4000-8000-0000000000d8\")\n",
            "    db.doc(\"lift\")\n",
            "    [out, predicate]::\n",
            "        catch(err:: out = fail(err) end, [out = ok()])\n",
            "    end\n",
            ")\n",
        );
        let mut db = Db::new();
        load(&mut db, &text);
        let result = id_of(&db, "result");
        let predicate = id_of(&db, "predicate");
        let clause = crate::idents::CLAUSE;
        let predicates = db.attr_values(result, predicate);
        assert_eq!(predicates.len(), 1);
        let (_, items) = predicates[0].resolve_box().unwrap();
        // params list: [out, predicate] — two clause-scope vars
        let (_, params) = items[0].resolve_box().unwrap();
        assert_eq!(params.len(), 2);
        let out_id = match &*params[0].0 {
            crate::value::ValueData::Var { id: Some(id), .. } => id.clone(),
            other => panic!("expected a var param, got {other:?}"),
        };
        // body: [catch(handlerClause, [body predicates])]
        let (_, body) = items[1].resolve_box().unwrap();
        assert_eq!(body.len(), 1);
        let (catch_head, catch_items) = body[0].resolve_box().unwrap();
        assert_eq!(catch_head, crate::idents::id("catch"));
        assert_eq!(catch_items.len(), 2);
        // the handler: clause(errVar, [=(out_id, fail(errVar))]) — the
        // handler body's `out` IS the enclosing clause's param var, and the
        // handler head var co-refers with its body's `err`
        let (h, hitems) = catch_items[0].resolve_box().unwrap();
        assert_eq!(h, clause);
        let err_id = match &*hitems[0].0 {
            crate::value::ValueData::Var { id: Some(id), .. } => id.clone(),
            other => panic!("expected a var pattern, got {other:?}"),
        };
        let (_, handler_predicates) = hitems[1].resolve_box().unwrap();
        assert_eq!(handler_predicates.len(), 1);
        let (eq_head, eq_args) = handler_predicates[0].resolve_box().unwrap();
        assert_eq!(
            eq_head,
            crate::idents::id("="),
            "=(out, fail(err)) — re-embedded by name"
        );
        assert_eq!(
            &*eq_args[0].0,
            &crate::value::ValueData::Var {
                name: "out".to_string(),
                id: Some(out_id),
            },
            "the handler body binds the ENCLOSING clause's out"
        );
        let (fail_head, fail_items) = eq_args[1].resolve_box().unwrap();
        assert_eq!(fail_head, id_of(&db, "fail"));
        assert_eq!(
            &*fail_items[0].0,
            &crate::value::ValueData::Var {
                name: "err".into(),
                id: Some(err_id),
            },
            "the handler body co-refers with its own head pattern var"
        );
        // the catch body compiled in the same scope too
        let (_, catch_body) = catch_items[1].resolve_box().unwrap();
        assert_eq!(catch_body.len(), 1);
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
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d9\") db.doc(\"doc\"))\nfoo(db.id(\"a1400000-0000-4000-8000-0000000000da\") db.doc(\"x\") db.schema(value() value()))",
        )
        .unwrap_err();
        assert!(matches!(err, LoadError::NotAnAttrBox { .. }), "{err:?}");
        // value referencing an unknown ident (db.doc defined first so the
        // attr head itself resolves)
        let err = load_glossary(
            &mut db,
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d9\") db.doc(\"doc\"))\ndb.schema(db.schema(db.schema()))\nfoo(db.id(\"a1400000-0000-4000-8000-0000000000da\") db.doc(\"x\") db.schema(ghost()))",
        )
        .unwrap_err();
        match err {
            LoadError::UnknownIdent { name, .. } => assert_eq!(name, "ghost"),
            other => panic!("expected UnknownIdent, got {other:?}"),
        }
    }

    #[test]
    fn clause_items_load_as_clause_values() {
        // the language.md § Glossary entry format example: the anonymous
        // clause is the `predicate` attr, the named one the `test` attr; both
        // compile to the documented clause(params, predicates) box
        let text = concat!(
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d9\") db.doc(\"doc\"))\n",
            "predicate(db.doc(\"g\"))\n",
            "test(db.id(\"a1400000-0000-4000-8000-0000000000db\") db.doc(\"t\"))\n",
            "range.to(\n",
            "    db.doc(\"half-open range\")\n",
            "    [out, min, max]::\n",
            "        out >= min\n",
            "        out < max\n",
            "    end\n",
            "    test()::\n",
            "        test.ok(range.to(5, 0, 10))\n",
            "        test.fail(range.to(20, 0, 10))\n",
            "    end\n",
            ")\n",
        );
        let mut db = Db::new();
        load(&mut db, &text);
        let range = id_of(&db, "range.to");
        let predicate = id_of(&db, "predicate");
        let test = id_of(&db, "test");
        let clause = id_of(&db, "clause");
        let list = crate::idents::LIST;

        // the predicate attr: clause([out, min, max], [>=(out, min), <(out, max)])
        let predicates = db.attr_values(range, predicate);
        assert_eq!(predicates.len(), 1);
        let (head, items) = predicates[0].resolve_box().unwrap();
        assert_eq!(head, clause);
        assert_eq!(
            items.len(),
            3,
            "params, predicates, capture pairs (ADR-0033)"
        );
        let (ph, pitems) = items[0].resolve_box().unwrap();
        assert_eq!(ph, list);
        assert_eq!(pitems.len(), 3, "three parameter vars");
        let (gh, gitems) = items[1].resolve_box().unwrap();
        assert_eq!(gh, list);
        assert_eq!(gitems.len(), 2, "two body predicates");

        // the test attr: clause([], [test.ok(...), test.fail(...)]) — and the
        // test.ok/range.to box heads match the same ids (one entity per name,
        // whether minted v7 or UUIDv5 fallback for builtin heads)
        let tests = db.attr_values(range, test);
        assert_eq!(tests.len(), 1);
        let (_, titems) = tests[0].resolve_box().unwrap();
        let (_, tbody) = titems[1].resolve_box().unwrap();
        assert_eq!(tbody.len(), 2);
        let (okh, _) = tbody[0].resolve_box().unwrap();
        // `test.ok` is not an entry of this synthetic glossary — the head id
        // is the UUIDv5 fallback (which is what the builtin dispatches by)
        assert_eq!(okh, crate::idents::id("test.ok"));
        let (rth, rargs) = {
            let (_, ok_args) = tbody[0].resolve_box().unwrap();
            ok_args[0].resolve_box().unwrap()
        };
        assert_eq!(rth, id_of(&db, "range.to"));
        assert_eq!(rargs.len(), 3);
    }

    #[test]
    fn comprehensions_compile_to_hoisted_collects() {
        // ADR-0014's desugaring in stored-predicate form: `[x for predicates]` inside
        // a clause item splices a list.collect call (fresh output var, the
        // inline clause as a value) immediately before the enclosing predicate,
        // with the same var in the argument slot. The binding slot is
        // comprehension-local — its own clause scope, alpha-renamed at call.
        let text = concat!(
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d9\") db.doc(\"doc\"))\n",
            "list.collect(db.doc(\"lc\"))\n",
            "predicate(db.doc(\"g\"))\n",
            "ok(db.doc(\"o\"))\n",
            "foo(db.id(\"a1400000-0000-4000-8000-0000000000dc\") db.doc(\"f\")\n",
            "    [x]::\n",
            "        test.eq(x, [x for ok()])\n",
            "    end\n",
            ")\n",
        );
        let mut db = Db::new();
        load(&mut db, &text);
        let foo = id_of(&db, "foo");
        let predicate = id_of(&db, "predicate");
        let lc = id_of(&db, "list.collect");

        let clauses = db.attr_values(foo, predicate);
        assert_eq!(clauses.len(), 1);
        let (_, items) = clauses[0].resolve_box().unwrap();
        let (_, body) = items[1].resolve_box().unwrap();
        // hoist first, enclosing predicate second (the ADR-0013/0014 splice)
        assert_eq!(body.len(), 2, "{body:?}");
        let (collect_head, collect_args) = body[0].resolve_box().unwrap();
        assert_eq!(collect_head, lc);
        let (_, inner_clause) = collect_args[1].resolve_box().unwrap();
        let (_, inner_params) = inner_clause[0].resolve_box().unwrap();
        assert_eq!(inner_params.len(), 1);
        let (_, inner_body) = inner_clause[1].resolve_box().unwrap();
        assert_eq!(inner_body.len(), 1, "ok() enumerates the comprehension");
        let (eqh, eq_args) = body[1].resolve_box().unwrap();
        assert_eq!(eqh, crate::idents::id("test.eq"));
        let x_outer = match &*eq_args[0].0 {
            crate::value::ValueData::Var { id: Some(id), .. } => id.clone(),
            other => panic!("expected a var, got {other:?}"),
        };
        let x_inner = match &*inner_params[0].0 {
            crate::value::ValueData::Var { id: Some(id), .. } => id.clone(),
            other => panic!("expected a var, got {other:?}"),
        };
        // Binding slots are comprehension-local *scopes* (ADR-0015): the
        // embedded clause compiled with its own scope map and alpha-renames
        // at call, so it never co-refers with the outer x. The loader's var
        // ids are one deterministic sequence per top-level clause (ADR-0025),
        // continuing through nesting — allocation order: outer x = 0, the
        // collect's output var = 1, the comprehension's binding x = 2 — which
        // is what makes identical text compile to identical stored values
        // (the idempotence filter's untouched-side rule) while keeping
        // distinct variables distinct.
        assert_eq!(x_outer.as_u64(), VarId::scoped(0).as_u64());
        assert_eq!(x_inner.as_u64(), VarId::scoped(2).as_u64());
        // the collect's output var is the same value in both spliced slots
        let out_slot = match &*collect_args[0].0 {
            crate::value::ValueData::Var { id: Some(id), .. } => id.clone(),
            other => panic!("expected a var, got {other:?}"),
        };
        let eq_slot = match &*eq_args[1].0 {
            crate::value::ValueData::Var { id: Some(id), .. } => id.clone(),
            other => panic!("expected a var, got {other:?}"),
        };
        assert_eq!(out_slot, eq_slot);
        assert_eq!(
            collect_args[0],
            Value::var_trail("_".into(), out_slot.clone()),
            "the output var is unnamed (the fresh_unnamed precedent)"
        );
    }

    // ---- Splat compilation (ADR-0013 in stored-predicate form) ----

    const SPLAT_FIXTURE: &str = r#"
predicate(db.doc("the predicate attr"))
db.doc(db.id("3d70f5bc-445a-5fd7-8051-a72dbccbc9f3") db.doc("the doc attr"))
test(db.id("e82b0600-0a64-53cf-b4d5-fd0e4787a86b") db.doc("the test attr"))
probe(
    db.id("50b7d3d3-f578-54e3-a895-430d37892fdd")
    db.doc("identity, for the splat tests: probe(out, x) holds when out = x")
    [out, x]::
        out = x
    end
)
splat(db.doc("splat fixture family"))
splat.basic(
    db.id("656ffe98-b33a-5a8e-ad7e-8ee09495c3b0")
    db.doc("expression-position splat")
    test()::
        =(@probe(9), 9)
    end
)
splat.siblings(
    db.id("b2c63a81-7624-59b4-8529-b3e9086fc18a")
    db.doc("two sibling splats in one call")
    [r]::
        pair(@probe(1), @probe(2))
    end
)
splat.nested(
    db.id("d3a8fdff-bc6b-5803-a197-5239c1cbcc24")
    db.doc("a splat inside a splat")
    [r]::
        pair(@probe(@probe(1)))
    end
)
splat.operator(
    db.id("3a4cd6e2-4fbd-5bc3-a2b1-7049718c8dc6")
    db.doc("splat over an operator box head")
    [r]::
        =(@+(2, 3), 5)
    end
)
splat.whole(
    db.id("d52d09a3-796c-572d-8d31-30534e5f44f0")
    db.doc("a splat as the whole item")
    [r]::
        @+(2, 3)
    end
)
splat.composed(
    db.id("ca67aded-a833-5146-bace-c9d0e4254ccf")
    db.doc("a comprehension beside a splat")
    [r]::
        pair(@probe(1), [m for probe(m, 0)])
    end
)
splat.param(
    db.id("9f464269-ea2d-544f-8227-2cc752adddb8")
    db.doc("a splat in a parameter slot")
    [out, @probe(x)]::
        out = x
    end
)
"#;

    /// The stored body list of an entity's single clause-valued attr.
    fn stored_body(db: &Db, entity: &str, attr: &str) -> Vec<Value> {
        let clauses = db.attr_values(id_of(db, entity), id_of(db, attr));
        assert_eq!(clauses.len(), 1, "one {attr} clause on {entity}");
        let (_, items) = clauses[0].resolve_box().unwrap();
        let (_, body) = items[1].resolve_box().unwrap();
        body.iter().cloned().collect()
    }

    /// The var slot of a stored var value, asserting its name (splat output
    /// vars are the unnamed `_` like every loader fresh var; named params
    /// keep their source name).
    fn var_slot(v: &Value, expect_name: &str) -> crate::value::VarId {
        match &*v.0 {
            crate::value::ValueData::Var { name, id: Some(id) } => {
                assert_eq!(name, expect_name, "{v:?}");
                id.clone()
            }
            other => panic!("expected var {expect_name}, got {other:?}"),
        }
    }

    #[test]
    fn splats_compile_to_hoisted_calls() {
        // ADR-0013's rewrite in stored form: `=(@probe(9), 9)` compiles to the
        // hoisted probe call (fresh unnamed output var in the first slot) then
        // the enclosing predicate with the same var substituted — the
        // interpreter's lowering shape-for-shape. The hoisted head resolves
        // through the pending map (probe's minted entry id), the splat's
        // fresh var is the deterministic counter's next id.
        let mut db = Db::new();
        load(&mut db, SPLAT_FIXTURE);
        let body = stored_body(&db, "splat.basic", "test");
        assert_eq!(body.len(), 2, "{body:?}");
        let (probe_head, probe_args) = body[0].resolve_box().unwrap();
        assert_eq!(probe_head, id_of(&db, "probe"));
        assert_eq!(probe_args.len(), 2);
        let slot = var_slot(&probe_args[0], "_");
        assert_eq!(
            slot.as_u64(),
            VarId::scoped(0).as_u64(),
            "the splat's fresh var, minted first"
        );
        assert_eq!(probe_args[1], Value::int(9));
        let (eq_head, eq_args) = body[1].resolve_box().unwrap();
        // `=` is reserved: the hoisted-substituting predicate resolves to the
        // pinned derivation, same id the engine constructs with
        assert_eq!(eq_head, crate::idents::id("="));
        assert_eq!(eq_args[0], Value::var_trail("_".into(), slot.clone()));
        assert_eq!(eq_args[1], Value::int(9));
    }

    #[test]
    fn sibling_and_nested_splats_hoist_in_order() {
        // Sibling splats land left-to-right, nested splats innermost-first —
        // the lowering's textual order, pinned here against the loader's
        // deterministic var-id sequence (params first, then each splat's
        // output var in encounter order).
        let mut db = Db::new();
        load(&mut db, SPLAT_FIXTURE);

        // pair(@probe(1), @probe(2)) → probe(t1, 1), probe(t2, 2), pair(t1, t2)
        let body = stored_body(&db, "splat.siblings", "predicate");
        assert_eq!(body.len(), 3, "{body:?}");
        let t1 = {
            let (head, args) = body[0].resolve_box().unwrap();
            assert_eq!(head, id_of(&db, "probe"));
            assert_eq!(args[1], Value::int(1));
            var_slot(&args[0], "_")
        };
        let t2 = {
            let (head, args) = body[1].resolve_box().unwrap();
            assert_eq!(head, id_of(&db, "probe"));
            assert_eq!(args[1], Value::int(2));
            var_slot(&args[0], "_")
        };
        let (pair_head, pair_args) = body[2].resolve_box().unwrap();
        assert_eq!(
            pair_head,
            crate::idents::id("pair"),
            "unrecorded heads take the derivation"
        );
        assert_eq!(pair_args[0], Value::var_trail("_".into(), t1.clone()));
        assert_eq!(pair_args[1], Value::var_trail("_".into(), t2.clone()));
        assert_eq!(t1.as_u64(), VarId::scoped(1).as_u64());
        assert_eq!(t2.as_u64(), VarId::scoped(2).as_u64());

        // pair(@probe(@probe(1))) → probe(t2, 1), probe(t1, t2), pair(t1) —
        // the inner splat's hoist lands first though its var minted second
        let body = stored_body(&db, "splat.nested", "predicate");
        assert_eq!(body.len(), 3, "{body:?}");
        let t2 = {
            let (head, args) = body[0].resolve_box().unwrap();
            assert_eq!(head, id_of(&db, "probe"));
            assert_eq!(args[1], Value::int(1));
            var_slot(&args[0], "_")
        };
        let t1 = {
            let (head, args) = body[1].resolve_box().unwrap();
            assert_eq!(head, id_of(&db, "probe"));
            assert_eq!(
                var_slot(&args[1], "_"),
                t2,
                "the outer splat consumed the inner splat's output"
            );
            var_slot(&args[0], "_")
        };
        let (pair_head, pair_args) = body[2].resolve_box().unwrap();
        assert_eq!(pair_head, crate::idents::id("pair"));
        assert_eq!(
            pair_args,
            im::vector![Value::var_trail("_".into(), t1.clone())]
        );
        assert_eq!(
            t1.as_u64(),
            VarId::scoped(1).as_u64(),
            "the outer splat's var minted first"
        );
        assert_eq!(
            t2.as_u64(),
            VarId::scoped(2).as_u64(),
            "the inner splat's var minted second"
        );
    }

    #[test]
    fn splat_placements_match_the_lowering() {
        // Operator box heads, whole-item splats, comprehensions under splats,
        // and parameter-slot splats — each stores exactly the interpreter's
        // lowering shape.
        let mut db = Db::new();
        load(&mut db, SPLAT_FIXTURE);

        // =(@+(2, 3), 5) → +(t, 2, 3), =(t, 5); `+` is reserved, so the
        // hoisted head is the derivation id the arithmetic builtin dispatches by
        let body = stored_body(&db, "splat.operator", "predicate");
        assert_eq!(body.len(), 2);
        let (plus_head, plus_args) = body[0].resolve_box().unwrap();
        assert_eq!(plus_head, crate::idents::id("+"));
        assert_eq!(plus_args[1], Value::int(2));
        assert_eq!(plus_args[2], Value::int(3));
        let slot = var_slot(&plus_args[0], "_");
        let (eq_head, eq_args) = body[1].resolve_box().unwrap();
        assert_eq!(eq_head, crate::idents::id("="));
        assert_eq!(eq_args[0], Value::var_trail("_".into(), slot.clone()));
        assert_eq!(eq_args[1], Value::int(5));

        // @+(2, 3) as the whole item: the lift IS the predicate — the hoisted
        // call, then the discarded fresh var trailing as a trivially-true item
        // (the whole-item comprehension's stored shape)
        let body = stored_body(&db, "splat.whole", "predicate");
        assert_eq!(body.len(), 2, "{body:?}");
        let (head, args) = body[0].resolve_box().unwrap();
        assert_eq!(head, crate::idents::id("+"));
        let slot = var_slot(&args[0], "_");
        assert_eq!(body[1], Value::var_trail("_".into(), slot));

        // pair(@probe(1), [m for probe(m, 0)]): sibling hoists share one
        // chain — the splat lands first (left-to-right), the comprehension's
        // collect second (ADR-0013/0014 compose on the same hoist chain),
        // then the enclosing pair with both fresh vars
        let body = stored_body(&db, "splat.composed", "predicate");
        assert_eq!(body.len(), 3, "{body:?}");
        let splat_slot = {
            let (head, args) = body[0].resolve_box().unwrap();
            assert_eq!(head, id_of(&db, "probe"));
            assert_eq!(args[1], Value::int(1));
            var_slot(&args[0], "_")
        };
        let (collect_head, collect_args) = body[1].resolve_box().unwrap();
        assert_eq!(collect_head, crate::idents::id("list.collect"));
        let collect_slot = var_slot(&collect_args[0], "_");
        let (pair_head, pair_args) = body[2].resolve_box().unwrap();
        assert_eq!(pair_head, crate::idents::id("pair"));
        assert_eq!(pair_args[0], Value::var_trail("_".into(), splat_slot));
        assert_eq!(pair_args[1], Value::var_trail("_".into(), collect_slot));

        // [out, @probe(x)]:: out = x end: the param splat's hoist fuses to
        // the END of the stored body (the lowering's clause-head placement)
        let body = stored_body(&db, "splat.param", "predicate");
        assert_eq!(body.len(), 2, "{body:?}");
        let (eq_head, eq_args) = body[0].resolve_box().unwrap();
        assert_eq!(eq_head, crate::idents::id("="));
        let out = var_slot(&eq_args[0], "out");
        let x = var_slot(&eq_args[1], "x");
        let (probe_head, probe_args) = body[1].resolve_box().unwrap();
        assert_eq!(probe_head, id_of(&db, "probe"));
        assert_eq!(
            var_slot(&probe_args[0], "_").as_u64(),
            VarId::scoped(1).as_u64(),
            "param hoist var, after out"
        );
        assert_eq!(probe_args[1], Value::var_trail("x".into(), x.clone()));
        assert_eq!(out.as_u64(), VarId::scoped(0).as_u64());
        assert_eq!(x.as_u64(), VarId::scoped(2).as_u64());
    }

    #[test]
    fn splat_over_a_non_call_fails_the_load() {
        // ADR-0013 defines splat over predicate calls only: `@x` compiles its
        // operand first, then rejects — the lowering's SplatNotACall, so a
        // splatted non-call fails the load instead of storing wrong data.
        let text = concat!(
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d9\") db.doc(\"doc\"))\n",
            "probe(db.id(\"a1400000-0000-4000-8000-0000000000dd\") db.doc(\"p\") test():: =(@x, 1) end)\n",
        );
        let err = load_glossary(&mut Db::new(), text).unwrap_err();
        assert_eq!(err.message(), "splat (@) must wrap a predicate call");
        assert!(matches!(err, LoadError::SplatNotACall { .. }));
        // splat over a list literal is the same rejection (only a call box
        // lifts — the comprehension form is its own node)
        let text = concat!(
            "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d9\") db.doc(\"doc\"))\n",
            "probe(db.id(\"a1400000-0000-4000-8000-0000000000dd\") db.doc(\"p\") test():: =(@[1, 2], 1) end)\n",
        );
        assert!(matches!(
            load_glossary(&mut Db::new(), text),
            Err(LoadError::SplatNotACall { .. })
        ));
    }

    #[test]
    fn splat_fixture_reload_is_idempotent() {
        // the deterministic counter makes identical splat text compile to
        // identical stored values, so a re-load contributes no datoms (the
        // ADR-0025 idempotence filter's untouched-side rule)
        let mut db = Db::new();
        load(&mut db, SPLAT_FIXTURE);
        let second = load(&mut db, SPLAT_FIXTURE);
        assert_eq!(second.datoms_inserted, 0);
    }

    #[test]
    fn glossary_test_attrs_pass() {
        // the executable-test-suite pin: every `test()` attr in the real
        // glossary — and in the demo data file, whose entries ride the same
        // machinery — passes, and range.to's documented clause is among
        // them. The one exception is deliberate: the test gallery's
        // specimen (ADR-0071, amended) carries a failing test attr — the
        // gallery's failing-row depiction — and pins its verdict here
        // instead of the pass assertion.
        let text = crate::validator::read_stdlib_text().unwrap();
        let demo = crate::validator::read_demo_text().unwrap();
        let (outcomes, counts) =
            crate::perf::count::record(|| super::test_runner::run_test_attrs(&[&text, &demo]));
        // ADR-0194's deterministic work budget: the runner's solver work
        // stays in the measured envelope, forks share view handles, read-only
        // solving never replays the log, and deep checkout clones come only
        // from the deliberate snapshot/own-write paths and the ask that runs
        // each test attr (one checkout materialization per ask), with small
        // headroom.
        assert_eq!(
            counts.db_checkouts, 1,
            "the test runner's boot materializes the basis once: {counts:?}"
        );
        assert_eq!(
            counts.disk_loads, 0,
            "no disk load in run_test_attrs: {counts:?}"
        );
        assert!(
            counts.forks > 0,
            "the glossary tests must exercise forking: {counts:?}"
        );
        assert!(
            counts.view_clones >= counts.forks,
            "every fork must share a view handle: {counts:?}"
        );
        assert!(
            counts.checkout_clones <= counts.snapshots + counts.writes + counts.asks + 64,
            "fork/checkpoint paths deep-cloned the checkout (expected only snapshots, own writes, the per-ask materialization, and small headroom): {counts:?}"
        );
        // ADR-0226/0227/0228/0229: the theme2 encoding, bitmap-editor
        // controls, and palette test attrs move the measured envelope to
        // ~113.1k; ADR-0265/0266/0267 add the group undo, span, burst-helper,
        // and editor-grouping tests, moving it to ~134k. The budget carries
        // ADR-0313/0314/0315 add the selection-set and marquee test attrs,
        // moving it to ~163k; the budget carries headroom.
        assert!(
            counts.solver_steps <= 175_000,
            "the glossary test attrs exceeded their step budget: {counts:?}"
        );
        assert!(!outcomes.is_empty(), "the glossary carries no test attrs");
        // The one deliberate exception (ADR-0071, amended): the test
        // gallery's specimen carries a failing test attr on purpose — the
        // gallery board's failing-row depiction IS the fixture. Its tests
        // still run here (they are part of the suite), but the pass
        // assertion exempts the entity and pins the depicted verdicts
        // instead: two passing rows and one failing row whose detail is
        // the exact message the golden renders. An edit that changes the
        // depicted outcome re-fails this pin, so the golden cannot drift
        // silently.
        let specimen: Vec<_> = outcomes
            .iter()
            .filter(|o| o.entity == "demo.test.specimen")
            .collect();
        let others = outcomes
            .iter()
            .filter(|o| o.entity != "demo.test.specimen")
            .collect::<Vec<_>>();
        assert_eq!(
            specimen.len(),
            3,
            "the gallery specimen's test attrs must all run: {specimen:?}"
        );
        assert_eq!(
            specimen.iter().filter(|o| o.passed).count(),
            2,
            "the specimen depicts two passing rows: {specimen:?}"
        );
        // ADR-0072: the specimen's tests are described — the gallery's
        // rows carry these strings, so the pin covers them verbatim beside
        // the verdicts. The order is EAVT datom order, which sorts
        // same-(entity, attr) values by value: the descriptions order
        // alphabetically, not in source order — the same order the view's
        // rows render in.
        let descs: Vec<_> = specimen.iter().map(|o| o.desc.as_deref()).collect();
        assert_eq!(
            descs,
            vec![
                Some("concatenation joins words"),
                Some("the deliberate fail"),
                Some("two by three is six")
            ],
            "the specimen's descriptions are the strings the golden renders: {specimen:?}"
        );
        let failed: Vec<_> = specimen.iter().filter(|o| !o.passed).collect();
        assert_eq!(
            failed.len(),
            1,
            "the specimen depicts exactly one failing row: {specimen:?}"
        );
        assert_eq!(
            failed[0].detail.as_deref(),
            Some("test.eq: expected 3, received 4"),
            "the depicted failure detail is the message the golden renders"
        );
        for o in &others {
            assert!(
                o.passed,
                "{}: {} → {}",
                o.entity,
                o.desc.as_deref().unwrap_or(o.clause.as_str()),
                o.detail.as_deref().unwrap_or("")
            );
        }
        assert!(
            outcomes.iter().any(|o| o.entity == "range.to"),
            "range.to's documented test clause must run: {outcomes:?}"
        );
        assert!(
            outcomes.iter().any(|o| o.entity.starts_with("demo.")),
            "the demo data file's test attrs must run alongside the glossary's: {outcomes:?}"
        );
    }

    #[test]
    fn rollback_restores_state_between_tests() {
        // ADR-0064's behavior pin: the first test's writes are invisible to
        // the second. Under the pre-rollback shared machine this observer
        // failed — the writer's datom was still there — so the suite's
        // order independence is pinned here, not just arranged.
        let real = crate::validator::read_stdlib_text().unwrap();
        let text = real
            + "\nrollback_writer(db.id(\"a1400000-0000-4000-8000-0000000000b1\") db.doc(\"w\") test():: uuid.now(e) db.transact(_, [[e, ui.morph.value(), \"x\"]]) test.ok(db.datom(e, ui.morph.value(), \"x\")) end)\n"
            + "rollback_observer(db.id(\"a1400000-0000-4000-8000-0000000000b2\") db.doc(\"o\") test():: test.fail(db.datom(rollback_writer(), ui.morph.value(), \"x\")) end)\n";
        let outcomes = super::test_runner::run_test_attrs(&[&text]);
        for o in &outcomes {
            assert!(
                o.passed,
                "{}: {}",
                o.entity,
                o.detail.as_deref().unwrap_or("")
            );
        }
    }

    #[test]
    fn runner_reports_failures_with_details() {
        // the real glossary (the test.* clauses are DB-resident and must be
        // loadable for the synthetic failures to dispatch) plus a synthetic
        // appendix: one passing test, one assertion failure of each polarity,
        // one zero-solution clause (unrecorded `fail` head → the UUIDv5
        // fallback → the builtin)
        let real = crate::validator::read_stdlib_text().unwrap();
        let text = real
            + "\npassing(db.id(\"a1400000-0000-4000-8000-0000000000a1\") db.doc(\"p\") test():: test.ok(ok()) end)\n"
            + "failing(db.id(\"a1400000-0000-4000-8000-0000000000a2\") db.doc(\"f\")\n"
            + "    test():: test.ok(fail()) end\n"
            + "    test():: test.fail(ok()) end\n"
            + ")\n"
            + "zero(db.id(\"a1400000-0000-4000-8000-0000000000a3\") db.doc(\"z\") test():: fail() end)\n";
        let outcomes = super::test_runner::run_test_attrs(&[&text]);
        let by_entity = |name: &str| -> Vec<&test_runner::TestOutcome> {
            outcomes.iter().filter(|o| o.entity == name).collect()
        };
        let by_entity_len = |name: &str| outcomes.iter().filter(|o| o.entity == name).count();
        // the appendix rides on the real glossary (the test.* clauses are
        // DB-resident there), so the run covers every entry — the synthetic
        // entities must each appear exactly once
        assert_eq!(by_entity_len("passing"), 1);
        assert_eq!(by_entity_len("zero"), 1);
        assert_eq!(by_entity("passing")[0].passed, true);
        // EAVT datom order is by value, not by appearance — pick the two
        // `failing` outcomes by their report messages, not by position
        let failed: Vec<_> = by_entity("failing")
            .into_iter()
            .map(|o| o.detail.as_deref().unwrap())
            .collect();
        assert!(
            failed.contains(&"test.ok: fail() had no solutions"),
            "{failed:?}"
        );
        assert!(
            failed.contains(&"test.fail: ok() had 1 solution"),
            "{failed:?}"
        );
        for o in by_entity("failing") {
            assert!(!o.passed);
        }
        let zero = &by_entity("zero")[0];
        assert_eq!(zero.detail.as_deref(), Some("test clause had no solutions"));
    }

    // ---- the attr-headed datom pattern in the loader (ADR-0120/0121) ----

    /// A fixture in the tests' house style: a pinned `db.attr` entity, a
    /// recorded attr `probe.count`, and two plain entities.
    const ATTR_PATTERN_FIXTURE: &str = concat!(
        "db.doc(db.id(\"a1400000-0000-4000-8000-0000000000d9\") db.doc(\"doc attr\") db.schema(db.attr()))\n",
        "db.attr(db.id(\"a1400000-0000-4000-8000-0000000000d1\") db.doc(\"attr schema\") db.schema(db.schema()))\n",
        "probe(db.id(\"a1400000-0000-4000-8000-0000000000e0\") db.doc(\"probe family\") db.schema(db.namespace()))\n",
        "probe.count(db.id(\"a1400000-0000-4000-8000-0000000000e1\") db.doc(\"count attr\") db.schema(db.attr()))\n",
        "probe.thing(db.id(\"a1400000-0000-4000-8000-0000000000e2\") db.doc(\"thing\"))\n",
    );

    #[test]
    fn attr_pattern_clauses_store_canonical_datom_calls() {
        // The sugar compiles to the identical db.datom/3 predicate values —
        // the loader side of the storage discipline (ADR-0120). The clause
        // references the attr BEFORE its declaring entry is irrelevant here
        // (the fixture precedes), but the position-independence of the
        // prepass still holds: the clause sits in the reader entry, the
        // declarations in the fixture's first entries. Two-slot and one-slot
        // forms plus an attr-headed db.query member, one mixed member.
        let text = format!(
            "{}{}",
            ATTR_PATTERN_FIXTURE,
            concat!(
                "probe.reader(db.id(\"a1400000-0000-4000-8000-0000000000e3\")\n",
                "    db.doc(\"reads the count attr\")\n",
                "    [w, v]::\n",
                "        db.datom(probe.count(w, v))\n",
                "        db.datom(probe.count(w))\n",
                "        db.query(out, [probe.count(w, v), db.datom(w, probe.count(), v)])\n",
                "    end\n",
                ")\n",
            )
        );
        let mut db = Db::new();
        load(&mut db, &text);
        let reader = id_of(&db, "probe.reader");
        let predicate_attr = id_of(&db, "predicate");
        let count = id_of(&db, "probe.count");
        // db.datom is a reserved head: its id is the pinned derivation
        // (no ident datom exists in this fixture — registration rides the
        // glossary's own db.datom entry, absent here).
        let datom = crate::idents::id("db.datom");
        let clause = db.attr_values(reader, predicate_attr).remove(0);
        let (_, items) = clause.resolve_box().unwrap();
        let ValueData::Box {
            id: list_id,
            items: preds,
        } = &*items[1].0
        else {
            panic!("clause predicates list");
        };
        assert_eq!(*list_id, crate::idents::LIST);
        let mut canonical = 0;
        let mut query_members = 0;
        let query_id = crate::idents::id("db.query");
        let check_datom = |id: &uuid::Uuid, items: &im::Vector<Value>| {
            assert_eq!(*id, datom, "canonical head");
            assert_eq!(items.len(), 3, "canonical arity");
            let ValueData::Box {
                id: attr_id,
                items: attr_items,
            } = &*items[1].0
            else {
                panic!("attr slot is a box");
            };
            assert_eq!(*attr_id, count, "the attr box rides in the middle");
            assert!(attr_items.is_empty(), "0-item attr box");
        };
        for pred in preds {
            if let ValueData::Box { id, items } = &*pred.0 {
                if *id == datom {
                    canonical += 1;
                    check_datom(id, items);
                } else if *id == query_id {
                    // the pattern list is the query box's second item; its
                    // attr-headed member lowered to the canonical box too
                    let ValueData::Box {
                        id: list_id,
                        items: members,
                    } = &*items[1].0
                    else {
                        panic!("query pattern list");
                    };
                    assert_eq!(*list_id, crate::idents::LIST);
                    let ValueData::Box { id, items } = &*members[0].0 else {
                        panic!("member is a box");
                    };
                    check_datom(id, items);
                    query_members += 1;
                }
            }
        }
        assert_eq!(canonical, 2, "the two sugar goals");
        assert_eq!(query_members, 1, "the attr-headed query member");
        // ...and the head table resolves through the same marker the
        // compilation used (the fixture's pinned db.attr entity).
        let attrs = db.recorded_attr_ids();
        assert!(attrs.contains(&count), "probe.count is a recorded attr");
    }

    #[test]
    fn attr_pattern_head_errors_fail_the_load() {
        let mut db = Db::new();
        load(&mut db, ATTR_PATTERN_FIXTURE);
        // Unknown head: strict load error.
        let err = load_glossary(
            &mut db,
            &format!(
                "{}{}",
                ATTR_PATTERN_FIXTURE,
                "probe.reader(db.id(\"a1400000-0000-4000-8000-0000000000e3\") db.doc(\"x\") [w]:: db.datom(probe.nosuch(w)) end)\n"
            ),
        )
        .unwrap_err();
        match err {
            LoadError::AttrPatternHeadUnknown { name, .. } => assert_eq!(name, "probe.nosuch"),
            other => panic!("expected AttrPatternHeadUnknown, got {other:?}"),
        }
        // Recorded ident, not a recorded attr.
        let err = load_glossary(
            &mut db,
            &format!(
                "{}{}",
                ATTR_PATTERN_FIXTURE,
                "probe.reader(db.id(\"a1400000-0000-4000-8000-0000000000e3\") db.doc(\"x\") [w]:: db.datom(probe.thing(w)) end)\n"
            ),
        )
        .unwrap_err();
        match err {
            LoadError::AttrPatternHeadNotAttr { name, .. } => assert_eq!(name, "probe.thing"),
            other => panic!("expected AttrPatternHeadNotAttr, got {other:?}"),
        }
        // Variable head: not a pattern (no head wildcards on the sugar).
        let err = load_glossary(
            &mut db,
            &format!(
                "{}{}",
                ATTR_PATTERN_FIXTURE,
                "probe.reader(db.id(\"a1400000-0000-4000-8000-0000000000e3\") db.doc(\"x\") [w]:: db.datom(p) end)\n"
            ),
        )
        .unwrap_err();
        assert!(matches!(err, LoadError::AttrPatternShape { .. }), "{err:?}");
        // Slot count 0-2.
        let err = load_glossary(
            &mut db,
            &format!(
                "{}{}",
                ATTR_PATTERN_FIXTURE,
                "probe.reader(db.id(\"a1400000-0000-4000-8000-0000000000e3\") db.doc(\"x\") [w]:: db.datom(probe.count(a, b, c)) end)\n"
            ),
        )
        .unwrap_err();
        assert!(matches!(err, LoadError::AttrPatternShape { .. }), "{err:?}");
    }

    // ---- the row read: db.pull as DB-resident clauses (ADR-0123, ADR-0125) ----

    /// A standalone twin of the shipped db.pull entry (the real one lives
    /// in the stdlib and needs the full vocabulary): the attr-pattern
    /// fixture, data rows, and the clause implementation under probe.pull.
    fn pull_fixture() -> String {
        format!(
            "{}{}",
            ATTR_PATTERN_FIXTURE,
            concat!(
                "test(db.id(\"a1400000-0000-4000-8000-0000000000da\") db.doc(\"t\") db.schema(db.attr()))\n",
                "probe.mark(db.id(\"a1400000-0000-4000-8000-0000000000f1\") db.doc(\"m\") db.schema(db.attr()))\n",
                "probe.a(db.id(\"a1400000-0000-4000-8000-0000000000eb\") db.doc(\"a\") probe.count(10) probe.count(30) probe.mark(\"here\"))\n",
                "probe.b(db.id(\"a1400000-0000-4000-8000-0000000000ec\") db.doc(\"b\") probe.count(20))\n",
                "probe.pull(\n",
                "    db.id(\"a1400000-0000-4000-8000-0000000000fa\")\n",
                "    db.doc(\"the row read\")\n",
                "    db.schema(predicate())\n",
                "    [e, members]::\n",
                "        try list.cons(members, p, rest)\n",
                "        then\n",
                "            try box(p, a, [v])\n",
                "            then\n",
                "                db.datom(e, a, v)\n",
                "                probe.pull(e, rest)\n",
                "            else\n",
                "                box(p, a, [])\n",
                "                db.datom(e, a, _)\n",
                "                probe.pull(e, rest)\n",
                "            end\n",
                "        else\n",
                "            members = []\n",
                "        end\n",
                "    end\n",
                ")\n",
                "probe.row(db.id(\"a1400000-0000-4000-8000-0000000000ed\") db.doc(\"row reader\") [e, v]:: probe.pull(e, [probe.count(v), probe.mark()]) end\n",
                "    test():: probe.row(probe.a(), x), x = 10 end\n",
                "    test():: try probe.row(probe.b(), v) then 1 = 2 else 1 = 1 end end)\n",
                "probe.gen(db.id(\"a1400000-0000-4000-8000-0000000000ee\") db.doc(\"generator reader\") [vs]:: vs = [c for probe.pull(probe.a(), [probe.count(c)])] end\n",
                "    test():: probe.gen(vs), vs = [10, 30] end)\n",
                "probe.any(db.id(\"a1400000-0000-4000-8000-0000000000ef\") db.doc(\"enumeration reader\") [e]:: probe.pull(e, [probe.count(10), probe.mark()]) end\n",
                "    test():: probe.any(e), e = probe.a() end)\n",
            )
        )
    }

    #[test]
    fn pull_entry_stores_clauses_and_the_call_box() {
        // ADR-0125's inverted storage story: db.pull is a dispatched
        // predicate, so the call box IS the stored shape — a caller clause
        // stores the probe.pull box verbatim (no rewrite), and the entry
        // carries its clause family as predicate() attrs.
        let mut db = Db::new();
        load(&mut db, &pull_fixture());
        let pull = id_of(&db, "probe.pull");
        let predicate_attr = id_of(&db, "predicate");
        let clauses = db.attr_values(pull, predicate_attr);
        assert_eq!(
            clauses.len(),
            1,
            "one clause: the member-shape dispatch lives inside it"
        );
        let reader = id_of(&db, "probe.row");
        let clause = db.attr_values(reader, predicate_attr).remove(0);
        let (_, items) = clause.resolve_box().unwrap();
        let ValueData::Box {
            id: list_id,
            items: preds,
        } = &*items[1].0
        else {
            panic!("clause predicates list");
        };
        assert_eq!(*list_id, crate::idents::LIST);
        assert_eq!(preds.len(), 1, "the pull call survives as the goal");
        let (head, call) = preds[0].resolve_box().unwrap();
        assert_eq!(head, pull, "the db.pull box stored verbatim");
        assert_eq!(call.len(), 2, "the two-argument call shape");
    }

    #[test]
    fn pull_behavior_pins() {
        // The clause implementation's behavior face, run through the
        // glossary test runner: the core equivalence, strict absence, the
        // generator's index order, the variable-entity enumeration, and —
        // new with the clause shape — computed member lists.
        let text = format!(
            "{}{}",
            pull_fixture(),
            concat!(
                "probe.comp(db.id(\"a1400000-0000-4000-8000-0000000000f2\") db.doc(\"computed list\")\n",
                "    test():: ps = [probe.count(10)], probe.pull(probe.a(), ps) end)\n",
            )
        );
        let outcomes = crate::glossary::test_runner::run_test_attrs(&[&text]);
        assert_eq!(outcomes.len(), 5, "all pins ran");
        for o in &outcomes {
            assert!(o.passed, "{}: {:?}", o.entity, o.detail);
        }
    }

    #[test]
    fn pull_member_failures_are_silent() {
        // ADR-0125's honest error posture (the deferred loudness work
        // starts from this baseline): member heads ride db.datom/3's
        // fail-never reading, and a member that matches no clause shape
        // fails the clause family — so an unknown head, a recorded
        // non-attr head, a two-slot member (an explicit entity), and a
        // non-box member all yield zero solutions with no throw. The load
        // does not warn: the defined-entry lint does not reach inside
        // call-argument list literals.
        let text = format!(
            "{}{}",
            pull_fixture(),
            concat!(
                "probe.typo(db.id(\"a1400000-0000-4000-8000-0000000001a1\") db.doc(\"t\")\n",
                "    test():: try probe.pull(probe.a(), [probe.nosuch(c)]) then 1 = 2 else 1 = 1 end end)\n",
                "probe.notattr(db.id(\"a1400000-0000-4000-8000-0000000001a2\") db.doc(\"n\")\n",
                "    test():: try probe.pull(probe.a(), [probe.thing(c)]) then 1 = 2 else 1 = 1 end end)\n",
                "probe.twoslot(db.id(\"a1400000-0000-4000-8000-0000000001a3\") db.doc(\"2\")\n",
                "    test():: try probe.pull(probe.a(), [probe.count(probe.b(), c)]) then 1 = 2 else 1 = 1 end end)\n",
                "probe.notbox(db.id(\"a1400000-0000-4000-8000-0000000001a4\") db.doc(\"x\")\n",
                "    test():: try probe.pull(probe.a(), [7]) then 1 = 2 else 1 = 1 end end)\n",
            )
        );
        let outcomes = crate::glossary::test_runner::run_test_attrs(&[&text]);
        // the fixture's own four pins plus the four silent-fail probes
        assert_eq!(outcomes.len(), 8, "all pins ran");
        for o in &outcomes {
            assert!(
                o.passed && o.detail.is_none(),
                "{}: silent fail expected, got {:?}",
                o.entity,
                o.detail
            );
        }
    }

    /// Existing `db.ident` records resolve from the loader's one basis scan
    /// (ADR-0193): a later load referencing a prior file's entity resolves to
    /// that entity id in both value and attr position, emits no duplicate
    /// ident, and remains idempotent.
    #[test]
    fn existing_ident_resolves_across_loads_from_the_basis_scan() {
        let helper_id = "a1400000-0000-4000-8000-000000000201";
        let attr_id = "a1400000-0000-4000-8000-000000000202";
        let consumer_id = "a1400000-0000-4000-8000-000000000203";
        let first = format!(
            "db.doc(db.id(\"3d70f5bc-445a-5fd7-8051-a72dbccbc9f3\") db.doc(\"the doc attr\"))\n\
             helper(db.id(\"{helper_id}\") db.doc(\"helper\"))\n\
             my(db.id(\"a1400000-0000-4000-8000-000000000204\") db.doc(\"my family\") db.schema(db.namespace()))\n\
             my.attr(db.id(\"{attr_id}\") db.doc(\"attr\"))\n"
        );
        let second = format!(
            "consumer(db.id(\"{consumer_id}\") db.doc(\"consumer\") db.schema(helper()) my.attr(\"v\"))\n"
        );
        let mut db = Db::new();
        load(&mut db, &first);
        let helper = id_of(&db, "helper");
        let my_attr = id_of(&db, "my.attr");
        let before = db.datoms().count();
        let second_summary = load(&mut db, &second);
        // Only the consumer's ident + its two attrs land: the helper reference
        // emitted no new ident and the existing attr head resolved in place.
        assert_eq!(second_summary.entities_minted, 1);
        assert_eq!(
            db.entities_by_value(crate::idents::DB_IDENT, &Value::string("helper".into())),
            vec![helper]
        );
        let consumer = id_of(&db, "consumer");
        assert_eq!(
            db.attr_values(consumer, my_attr),
            vec![Value::string("v".into())]
        );
        assert_eq!(
            db.attr_values(consumer, crate::idents::DB_SCHEMA),
            vec![Value::box_(helper, Vec::new())]
        );
        let third_summary = load(&mut db, &format!("{first}{second}"));
        assert_eq!(third_summary.datoms_inserted, 0);
        assert!(db.datoms().count() >= before);
    }

    /// A source `db.id` disagreeing with the first existing `db.ident` record
    /// is the same fork refusal as before (ADR-0050 decision 5), and the
    /// shadow rule stays first-entity in AEVT order — matching
    /// `entities_by_value().first()`.
    #[test]
    fn shadowed_ident_mismatch_forks_and_first_entity_wins() {
        let first = uuid::Uuid::parse_str("a1400000-0000-4000-8000-000000000211").unwrap();
        let second = uuid::Uuid::parse_str("a1400000-0000-4000-8000-000000000212").unwrap();
        assert!(first < second);
        let mut db = Db::new();
        let mut checkout = db.checkout();
        let ident_datoms: Vec<Datom> = [first, second]
            .into_iter()
            .map(|entity| Datom {
                entity,
                attribute: crate::idents::DB_IDENT,
                op: Op::Assert,
                value: Value::string("shadowed".into()),
                tx: uuid::Uuid::nil(),
            })
            .collect();
        db.transact(&mut checkout, None, ident_datoms)
            .expect("duplicate ident names are not constraint-checked");

        let mismatch = format!("shadowed(db.id(\"{second}\"))\n");
        let err = load_glossary(&mut db, &mismatch).unwrap_err();
        match err {
            LoadError::DbIdMismatch {
                recorded, source, ..
            } => {
                assert_eq!(recorded, first);
                assert_eq!(source, second);
            }
            other => panic!("expected DbIdMismatch, got {other:?}"),
        }

        let agrees = format!("shadowed(db.id(\"{first}\"))\n");
        let summary = load(&mut db, &agrees);
        assert_eq!(summary.entities_minted, 0);
        assert_eq!(
            db.entities_by_value(crate::idents::DB_IDENT, &Value::string("shadowed".into())),
            vec![first, second]
        );
    }

    #[test]
    fn multi_source_load_resolves_mutual_references_and_attributes_errors() {
        // ADR-0230: one shared pass 1 + one shared pass 2 across named
        // sources — core/db-style mutual references resolve in either file
        // order, as one transaction, and errors name the offending source.
        let a = "alpha(\n    db.id(\"a1400000-0000-4000-8000-000000000301\")\n    rel(beta())\n)\n";
        let b = "beta(\n    db.id(\"a1400000-0000-4000-8000-000000000302\")\n    rel(alpha())\n)\nrel(db.id(\"a1400000-0000-4000-8000-000000000304\"))\n";
        for order in [
            [
                Source {
                    path: "mnt/stdlib/a.mnt",
                    text: a,
                },
                Source {
                    path: "mnt/stdlib/b.mnt",
                    text: b,
                },
            ],
            [
                Source {
                    path: "mnt/stdlib/b.mnt",
                    text: b,
                },
                Source {
                    path: "mnt/stdlib/a.mnt",
                    text: a,
                },
            ],
        ] {
            let mut db = Db::new();
            let before: std::collections::BTreeSet<Datom> = db.datoms().cloned().collect();
            let summary = load_sources(&mut db, &order).expect("mutual references resolve");
            assert_eq!(summary.entities_minted, 3);
            assert!(
                id_of(&db, "alpha")
                    == uuid::Uuid::parse_str("a1400000-0000-4000-8000-000000000301").unwrap()
            );
            assert!(
                id_of(&db, "beta")
                    == uuid::Uuid::parse_str("a1400000-0000-4000-8000-000000000302").unwrap()
            );
            let txs: std::collections::BTreeSet<uuid::Uuid> = db
                .datoms()
                .filter(|d| !before.contains(d))
                .map(|d| d.tx)
                .collect();
            assert_eq!(txs.len(), 1, "the whole source batch is one transaction");
        }

        // A pass-2 error in the second source carries its path.
        let bad =
            "broken(\n    db.id(\"a1400000-0000-4000-8000-000000000303\")\n    rel(missing())\n)\n";
        let good = "alpha(\n    db.id(\"a1400000-0000-4000-8000-000000000305\")\n    rel(alpha())\n)\nrel(db.id(\"a1400000-0000-4000-8000-000000000306\"))\n";
        let err = load_sources(
            &mut Db::new(),
            &[
                Source {
                    path: "mnt/stdlib/good.mnt",
                    text: good,
                },
                Source {
                    path: "mnt/stdlib/bad.mnt",
                    text: bad,
                },
            ],
        )
        .unwrap_err();
        match &err {
            LoadError::InSource { path, .. } => assert_eq!(path, "mnt/stdlib/bad.mnt"),
            other => panic!("expected source-attributed error, got {other:?}"),
        }
        assert!(
            err.message().starts_with("mnt/stdlib/bad.mnt: "),
            "{}",
            err.message()
        );
    }

    #[test]
    fn multi_source_load_rejects_cross_file_db_id_collisions() {
        let shared = "a1400000-0000-4000-8000-000000000311";
        let one = format!("one(db.id(\"{shared}\"))\n");
        let two = format!("two(db.id(\"{shared}\"))\n");
        let err = load_sources(
            &mut Db::new(),
            &[
                Source {
                    path: "mnt/stdlib/one.mnt",
                    text: &one,
                },
                Source {
                    path: "mnt/stdlib/two.mnt",
                    text: &two,
                },
            ],
        )
        .unwrap_err();
        assert!(err.message().contains("collides"), "{}", err.message());
    }

    #[test]
    fn namespace_prefixes_are_batch_local_and_order_independent() {
        let parent =
            "foo(db.id(\"a1400000-0000-4000-8000-000000000401\") db.schema(db.namespace()))\n";
        let child = "foo.bar(db.id(\"a1400000-0000-4000-8000-000000000402\"))\n";
        for order in [[parent, child], [child, parent]] {
            let mut db = Db::new();
            load_sources(
                &mut db,
                &[
                    Source {
                        path: "mnt/stdlib/a.mnt",
                        text: order[0],
                    },
                    Source {
                        path: "mnt/stdlib/b.mnt",
                        text: order[1],
                    },
                ],
            )
            .expect("parent-first and child-first both satisfy the batch-local check");
            let parent_id = id_of(&db, "foo");
            let child_id = id_of(&db, "foo.bar");
            let co = db.checkout();
            assert!(
                co.attr_values(parent_id, crate::idents::DB_SCHEMA)
                    .contains(&Value::box_(crate::idents::DB_NAMESPACE, Vec::new()))
            );
            assert!(
                co.datoms(Some(child_id), Some(crate::idents::DB_IDENT), None)
                    .next()
                    .is_some()
            );
        }
    }

    #[test]
    fn missing_namespace_prefix_is_rejected() {
        let child = "foo.bar(db.id(\"a1400000-0000-4000-8000-000000000403\") )\n";
        let err = load_sources(
            &mut Db::new(),
            &[Source {
                path: "mnt/stdlib/missing.mnt",
                text: child,
            }],
        )
        .unwrap_err();
        assert!(
            err.message().contains("missing namespace prefix foo"),
            "{}",
            err.message()
        );
        match err {
            LoadError::InSource { path, error } => {
                assert_eq!(path, "mnt/stdlib/missing.mnt");
                match *error {
                    LoadError::MissingNamespacePrefix { head, prefix, .. } => {
                        assert_eq!(head, "foo.bar");
                        assert_eq!(prefix, "foo");
                    }
                    other => panic!("expected MissingNamespacePrefix, got {other:?}"),
                }
            }
            other => panic!("expected attributed MissingNamespacePrefix, got {other:?}"),
        }
        // A plain ident parent with no db.schema(db.namespace()) marker is
        // not a namespace node, so it does not satisfy the rule.
        let plain = "foo(db.id(\"a1400000-0000-4000-8000-000000000404\"))\n\
foo.bar(db.id(\"a1400000-0000-4000-8000-000000000405\"))\n";
        let err = load_glossary(&mut Db::new(), plain).unwrap_err();
        assert!(
            err.message().contains("missing namespace prefix foo"),
            "{}",
            err.message()
        );
    }

    #[test]
    fn only_the_immediate_parent_namespace_is_checked() {
        // foo.bar is recorded but not a namespace node: foo.bar.baz's
        // immediate parent fails even though foo is a namespace node.
        let text = "foo(db.id(\"a1400000-0000-4000-8000-000000000406\") db.schema(db.namespace()))\n\
foo.bar(db.id(\"a1400000-0000-4000-8000-000000000407\"))\n\
foo.bar.baz(db.id(\"a1400000-0000-4000-8000-000000000408\"))\n";
        let err = load_glossary(&mut Db::new(), text).unwrap_err();
        match err {
            LoadError::MissingNamespacePrefix { head, prefix, .. } => {
                assert_eq!(head, "foo.bar.baz");
                assert_eq!(prefix, "foo.bar");
            }
            other => panic!("expected MissingNamespacePrefix for immediate parent, got {other:?}"),
        }
    }

    #[test]
    fn re_point_is_refused_and_parent_retraction_is_not_gated() {
        let parent =
            "foo(db.id(\"a1400000-0000-4000-8000-000000000409\") db.schema(db.namespace()))\n";
        let child = "foo.bar(db.id(\"a1400000-0000-4000-8000-000000000410\"))\n";
        let mut db = Db::new();
        load(&mut db, &format!("{parent}{child}"));
        let parent_id = id_of(&db, "foo");
        let child_id = id_of(&db, "foo.bar");

        // A re-point through the source path is still refused as a fork.
        let repointed = "foo.bar(db.id(\"a1400000-0000-4000-8000-000000000411\"))\n";
        let err = load_glossary(&mut db, repointed).unwrap_err();
        assert!(
            matches!(err, LoadError::DbIdMismatch { .. }),
            "expected DbIdMismatch, got {err:?}"
        );

        // Retracting the parent's ident record is not gated; the child's
        // ident record survives.
        let mut co = db.checkout();
        db.transact(
            &mut co,
            None,
            vec![Datom {
                entity: parent_id,
                attribute: crate::idents::DB_IDENT,
                op: Op::Retract,
                value: Value::string("foo".to_string()),
                tx: uuid::Uuid::nil(),
            }],
        )
        .expect("retraction is not gated");
        assert!(
            co.datoms(Some(child_id), Some(crate::idents::DB_IDENT), None)
                .next()
                .is_some()
        );
        assert_eq!(db.ident_id("foo"), None, "the parent chain is broken");
    }

    #[test]
    fn backfilled_corpus_reload_is_idempotent_and_namespace_queryable() {
        let pairs = crate::validator::read_stdlib_sources().expect("stdlib readable");
        let sources: Vec<Source> = pairs
            .iter()
            .map(|(path, text)| Source {
                path: path.as_str(),
                text: text.as_str(),
            })
            .collect();
        let demo = crate::validator::read_demo_text().expect("demo readable");
        let demo_sources = [Source {
            path: "mnt/demo.mnt",
            text: demo.as_str(),
        }];
        let mut db = Db::new();
        let first_stdlib = load_sources(&mut db, &sources).expect("stdlib load");
        assert!(first_stdlib.datoms_inserted > 0);
        load_sources(&mut db, &demo_sources).expect("demo load");
        let second_stdlib = load_sources(&mut db, &sources).expect("stdlib reload");
        assert_eq!(
            second_stdlib.datoms_inserted, 0,
            "unchanged corpus re-loads cleanly"
        );
        let second_demo = load_sources(&mut db, &demo_sources).expect("demo reload");
        assert_eq!(
            second_demo.datoms_inserted, 0,
            "unchanged demo re-loads cleanly"
        );
        let co = db.checkout();
        let namespace_nodes = co.entities_by_value(
            crate::idents::DB_SCHEMA,
            &Value::box_(crate::idents::DB_NAMESPACE, Vec::new()),
        );
        assert!(
            namespace_nodes.contains(&db.ident_id("db").expect("db node recorded")),
            "namespace nodes carry db.schema(db.namespace())"
        );
        assert!(namespace_nodes.contains(&db.ident_id("db.attr").unwrap()));
    }

    /// ADR-0194's loader work budget: compiling into a populated basis does
    /// one checkout materialization at the public wrapper's entry and never
    /// replays the log per identifier lookup or deep-clones the caller's
    /// checkout (the ADR-0193 root cause 1 regression).
    #[test]
    fn loader_compiles_without_checkout_replay() {
        let glossary = crate::validator::read_stdlib_text().unwrap();
        let demo = crate::validator::read_demo_text().unwrap();
        let mut db = Db::new();
        load_glossary(&mut db, &glossary).expect("glossary load");
        let (summary, counts) =
            crate::perf::count::record(|| load_glossary(&mut db, &demo).expect("demo load"));
        assert!(
            summary.datoms_inserted > 0,
            "the demo compile must reach the transaction, not short-circuit"
        );
        assert_eq!(
            counts.db_checkouts, 1,
            "the loader must materialize the basis once at entry, not per lookup: {counts:?}"
        );
        assert_eq!(
            counts.checkout_clones, 0,
            "the loader compiles against the caller's checkout without cloning it: {counts:?}"
        );
        assert_eq!(
            counts.disk_loads, 0,
            "no disk load in a text load: {counts:?}"
        );
    }

    /// Perf probe (ADR-0194): fresh disk-template load time and work counts.
    /// Timing is reported here, never asserted.
    #[test]
    #[ignore = "perf probe, not an assertion; run with --ignored"]
    fn bench_template_load() {
        let n: u32 = 3;
        let mut datoms = 0;
        let (_, counts) = crate::perf::count::record(|| {
            let t0 = std::time::Instant::now();
            for _ in 0..n {
                let m = load_disk_machine();
                datoms = m.checkout.datoms(None, None, None).count();
            }
            println!(
                "template load: {:?}/load ({datoms} datoms)",
                t0.elapsed() / n
            );
        });
        println!("template load work: {counts:?}");
    }

    /// Perf probe (ADR-0194): the glossary test-attr runner (load + every
    /// test clause) average wall and work counts.
    #[test]
    #[ignore = "perf probe, not an assertion; run with --ignored"]
    fn bench_glossary_test_attrs() {
        let text = crate::validator::read_stdlib_text().unwrap();
        let demo = crate::validator::read_demo_text().unwrap();
        let n: u32 = 3;
        let (outcomes, counts) = crate::perf::count::record(|| {
            let t0 = std::time::Instant::now();
            let mut outcomes = 0;
            for _ in 0..n {
                outcomes = super::test_runner::run_test_attrs(&[&text, &demo]).len();
            }
            println!(
                "glossary test attrs: {:?}/run ({outcomes} outcomes)",
                t0.elapsed() / n
            );
            outcomes
        });
        println!(
            "glossary test attrs work (total, {n} runs): {counts:?} ({outcomes} outcomes/run)"
        );
    }
}
