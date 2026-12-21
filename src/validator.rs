//! DB-notation semantic checks over the parsed AST — a thin port of the old
//! string-level glossary lint (glossary open question #17, first slice), plus
//! the structured-text check over `db.doc` values (ADR-0035): a bare string
//! or a well-formed block list.
//!
//! Deeper validation (type-expression grammar per ADR-0003, full structural
//! shape conformance) is deliberately deferred to a follow-up pass.

use crate::ast::Ast;
use crate::diag::Diagnostic;
use crate::lexer::Span;
use crate::parser::{ParseError, parse_top};
use std::collections::{HashMap, HashSet};

/// Attrs/items an entry may use. Item heads must be in this set.
pub const KNOWN_ITEMS: &[&str] = &[
    // The meta-attrs every entry may use. Instance-data item heads (a demo
    // scene entity carrying `ui.rect.position(...)` values) instead ride the
    // defined-entry rule at check 2 — no listing here, ever.
    "db.constraint",
    "db.doc",
    "db.namespace",
    "db.error.message",
    // The `db.id` pseudo-attr (ADR-0050 decision 5): reader-consumed, never
    // stored — the lint checks its shape here and skips it in the ident
    // walk; presence/forbidden/collision rules are the loader's.
    "db.id",
    "db.schema",
    "db.schema.attr",
    "db.schema.attr_required",
    "db.schema.extends",
    "db.attr.type",
    "db.shape",
    "db.type.alias",
    "predicate",
    "test",
];

/// Entities whose instances may appear in type-expression position; each must
/// declare membership in `db.type` (directly, or through the schema graph —
/// `db.schema` and `db.schema.extends` edges composed, as the runtime walk
/// does; the metaschema's extends edge makes every schema a type expression).
pub const TYPE_CAPABLE: &[&str] = &[
    "value",
    "int",
    "float",
    "string",
    "bytes",
    "map",
    "box",
    "color",
    "pattern",
    "ui.primitive",
    "db.type",
    "union",
    "list.of",
    "map.of",
    // The callable ref: predicate values are clause boxes, so the
    // predicate-typed attrs (the interface-method pattern) type-check
    // through the closed grammar's predicate() ref.
    "predicate",
    // The structured-text enums appear in type position inside db.doc's
    // attr.type union (ADR-0035).
    "text.block",
    "text.inline",
    // The structured-text inline-content alias (ADR-0298).
    "text.runs",
];

/// Entities that must carry a `db.shape(...)` item. Only presence is checked
/// this pass; exact structural conformance is the follow-up.
pub const MUST_HAVE_SHAPE: &[&str] = &[
    "color.rgba",
    "point",
    "size",
    // The bitmap.size pun (ADR-0131): the attr's value-constructor reading
    // rides the shape, so its presence is pinned.
    "bitmap.size",
    // The structured-text block/inline cases (ADR-0035).
    "text.para",
    "text.heading",
    "text.items",
    "text.em",
    "text.strong",
    "text.code",
    "text.link",
];

/// Structured-text block heads (ADR-0035): the cases of the `text.block` enum.
pub const TEXT_BLOCKS: &[&str] = &["text.para", "text.heading", "text.items"];

/// Structured-text inline markup heads (ADR-0035): the cases of `text.inline`.
/// The entity mention is `text.link`'s label-less one-slot form (ADR-0036):
/// the target is a 0-item box whose head resolution the ident check covers.
pub const TEXT_INLINES: &[&str] = &["text.em", "text.strong", "text.code", "text.link"];

/// A parsed top-level entry: a named box (head ident + items) or an
/// anonymous entry (ADR-0109 — the top-level bare map/set literal, items
/// only, pinned by its `db.id`).
#[derive(Debug, Clone)]
pub struct Entry {
    /// The head ident; `None` for an anonymous entry.
    pub head: Option<String>,
    #[allow(dead_code)] // kept for future diagnostics
    pub span: Span,
    pub items: Vec<crate::ast::Spanned<Ast>>,
}

/// An entry's display name for diagnostics: the head ident, or the
/// anonymous-entry placeholder where a name would go.
pub(crate) fn entry_name(entry: &Entry) -> String {
    entry
        .head
        .clone()
        .unwrap_or_else(|| "<anonymous entry>".to_string())
}

/// Parse a DB-notation fence into entries. Every top-level expression must
/// be an entry box or an anonymous entry (ADR-0109: the bare map/set
/// literal, key-only items — a `=>` pair is rejected here, the layer that
/// shapes the entry form, so loader, linter, and mint refuse it alike).
pub fn parse_entries(text: &str) -> Result<Vec<Entry>, Vec<ParseError>> {
    let top = parse_top(text)?;
    let mut entries = Vec::new();
    let mut errs = Vec::new();
    for e in top {
        match e.node {
            Ast::Box { head, items } => entries.push(Entry {
                head: Some(head),
                span: e.span,
                items,
            }),
            Ast::Map(items) => {
                if let Some(item) = items
                    .iter()
                    .find(|i| matches!(i.node, crate::ast::MapItem::Pair { .. }))
                {
                    errs.push(ParseError {
                        span: item.span,
                        message: "an anonymous entry's items are key-only — a `=>` pair is not an \
                                  attr (name the entry, or drop the pair)"
                            .into(),
                        incomplete: false,
                    });
                    continue;
                }
                entries.push(Entry {
                    head: None,
                    span: e.span,
                    items: items
                        .into_iter()
                        .map(|i| match i.node {
                            crate::ast::MapItem::Bare(bare) => bare,
                            crate::ast::MapItem::Pair { .. } => {
                                unreachable!("pair items filtered above")
                            }
                        })
                        .collect(),
                });
            }
            _ => errs.push(ParseError {
                span: e.span,
                message: "expected a top-level entry box or anonymous entry".into(),
                incomplete: false,
            }),
        }
    }
    if errs.is_empty() {
        Ok(entries)
    } else {
        Err(errs)
    }
}

/// Item head name: a box item's head; clause items classify as `predicate`
/// (anonymous) or their own name (named clause).
fn item_head(item: &Ast) -> Option<String> {
    match item {
        Ast::Box { head, .. } => Some(head.clone()),
        Ast::ListClause(_, _) => Some("predicate".to_string()),
        Ast::BoxClause(name, _, _) => Some(name.clone()),
        _ => None,
    }
}

/// Collect the head of every box in `ast`, recursively (into clause bodies,
/// lists, maps, operands — matching the old scanner's behavior). Note this
/// intentionally includes known attr heads (`db.doc`, `db.schema`, …) and
/// heads inside type expressions like `db.shape([int(), ...])`, so referenced
/// type names must themselves be defined entries — same strictness as the
/// old string-level lint. Relaxing this (e.g. exempting KNOWN_ITEMS) is a
/// follow-up decision.
fn collect_box_heads(ast: &crate::ast::Spanned<Ast>, out: &mut Vec<(String, Span)>) {
    let span = ast.span;
    match &ast.node {
        Ast::Box { head, items } => {
            out.push((head.clone(), span));
            for i in items {
                collect_box_heads(i, out);
            }
        }
        Ast::List(items) => {
            for i in items {
                collect_box_heads(i, out);
            }
        }
        Ast::Map(items) => {
            for i in items {
                match &i.node {
                    crate::ast::MapItem::Bare(e) => collect_box_heads(e, out),
                    // ADR-0005: pair keys and values are both expression
                    // positions, so both sides' box heads count as references.
                    crate::ast::MapItem::Pair { key, value } => {
                        collect_box_heads(key, out);
                        collect_box_heads(value, out);
                    }
                }
            }
        }
        Ast::ListClause(_, body) => {
            for i in body {
                collect_box_heads(i, out);
            }
        }
        Ast::BoxClause(_, params, body) => {
            for i in params.iter().chain(body.iter()) {
                collect_box_heads(i, out);
            }
        }
        Ast::BinaryOp { op, lhs, rhs } => {
            out.push((op.clone(), span));
            collect_box_heads(lhs, out);
            collect_box_heads(rhs, out);
        }
        // Prefix ops (`@`, unary `-`) are operator-entity references too
        // (ADR-0024).
        Ast::PrefixOp { op, operand } => {
            out.push((op.clone(), span));
            collect_box_heads(operand, out);
        }
        Ast::ListComp { predicates, .. }
        | Ast::SetComp { predicates, .. }
        | Ast::MapComp { predicates, .. } => {
            for g in predicates {
                collect_box_heads(g, out);
            }
        }
        _ => {}
    }
}

fn box_heads_in(items: &[crate::ast::Spanned<Ast>]) -> Vec<(String, Span)> {
    let mut out = Vec::new();
    for i in items {
        collect_box_heads(i, &mut out);
    }
    out
}

fn box_head_names_in(items: &[crate::ast::Spanned<Ast>]) -> Vec<String> {
    box_heads_in(items)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// Validate one inline-content list (ADR-0035): items are string runs or
/// inline markup boxes with well-formed slots (the entity mention is
/// `text.link`'s label-less form, ADR-0036 — head resolution is the ident
/// check's job).
fn validate_inline_list(
    items: &[crate::ast::Spanned<Ast>],
    ctx: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for item in items {
        match &item.node {
            Ast::Str(_) => {}
            Ast::Box { head, items: args } => match head.as_str() {
                "text.em" | "text.strong" => {
                    if args.len() != 1 {
                        diagnostics.push(Diagnostic::error(
                            item.span,
                            "doc-form",
                            format!("{ctx}: {}() takes exactly one inline-content list", head),
                        ));
                        continue;
                    }
                    match &args[0].node {
                        Ast::List(inner) => {
                            validate_inline_list(inner, &format!("{ctx}: {head}()"), diagnostics)
                        }
                        _ => diagnostics.push(Diagnostic::error(
                            args[0].span,
                            "doc-form",
                            format!("{ctx}: {head}() slot must be an inline-content list"),
                        )),
                    }
                }
                "text.code" => {
                    if args.len() != 1 || !matches!(&args[0].node, Ast::Str(_)) {
                        diagnostics.push(Diagnostic::error(
                            item.span,
                            "doc-form",
                            format!(
                                "{ctx}: text.code() takes exactly one string (no markup inside code)"
                            ),
                        ));
                    }
                }
                "text.link" => match args.len() {
                    // Label-less form: the entity mention (ADR-0036). The
                    // target must be a 0-item box (no type expression
                    // distinguishes one — the uuid caveat, ADR-0019); its
                    // head resolution is the ident check's job.
                    1 => {
                        if !matches!(&args[0].node, Ast::Box { items, .. } if items.is_empty()) {
                            diagnostics.push(Diagnostic::error(
                                args[0].span,
                                "doc-form",
                                format!(
                                    "{ctx}: text.link() with one slot must target a 0-item box (the labeled form takes a label list)"
                                ),
                            ));
                        }
                    }
                    2 => match &args[1].node {
                        Ast::List(inner) => validate_inline_list(
                            inner,
                            &format!("{ctx}: text.link() label"),
                            diagnostics,
                        ),
                        _ => diagnostics.push(Diagnostic::error(
                            args[1].span,
                            "doc-form",
                            format!("{ctx}: text.link() label slot must be an inline-content list"),
                        )),
                    },
                    _ => diagnostics.push(Diagnostic::error(
                        item.span,
                        "doc-form",
                        format!("{ctx}: text.link() takes a target, or a target and a label list"),
                    )),
                },
                h => diagnostics.push(Diagnostic::error(
                    item.span,
                    "doc-form",
                    format!(
                        "{ctx}: unknown inline head {h}() (expected {})",
                        TEXT_INLINES.join("/")
                    ),
                )),
            },
            _ => diagnostics.push(Diagnostic::error(
                item.span,
                "doc-form",
                format!("{ctx}: inline items must be strings or inline markup boxes"),
            )),
        }
    }
}

/// Validate one block list (ADR-0035): every block is a known block-case box
/// whose slots are well-formed inline content.
fn validate_block_list(
    blocks: &[crate::ast::Spanned<Ast>],
    ctx: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for block in blocks {
        match &block.node {
            Ast::Box { head, items: args } if head == "text.para" || head == "text.heading" => {
                if args.len() != 1 {
                    diagnostics.push(Diagnostic::error(
                        block.span,
                        "doc-form",
                        format!("{ctx}: {head}() takes exactly one inline-content list"),
                    ));
                    continue;
                }
                match &args[0].node {
                    Ast::List(inlines) => {
                        validate_inline_list(inlines, &format!("{ctx}: {head}()"), diagnostics)
                    }
                    _ => diagnostics.push(Diagnostic::error(
                        args[0].span,
                        "doc-form",
                        format!("{ctx}: {head}() slot must be an inline-content list"),
                    )),
                }
            }
            Ast::Box { head, items: args } if head == "text.items" => {
                if args.len() != 1 {
                    diagnostics.push(Diagnostic::error(
                        block.span,
                        "doc-form",
                        format!("{ctx}: text.items() takes exactly one list of items"),
                    ));
                    continue;
                }
                match &args[0].node {
                    Ast::List(sections) => {
                        for s in sections {
                            match &s.node {
                                Ast::List(inlines) => validate_inline_list(
                                    inlines,
                                    &format!("{ctx}: text.items() item"),
                                    diagnostics,
                                ),
                                _ => diagnostics.push(Diagnostic::error(
                                    s.span,
                                    "doc-form",
                                    format!(
                                        "{ctx}: text.items() items must be inline-content lists"
                                    ),
                                )),
                            }
                        }
                    }
                    _ => diagnostics.push(Diagnostic::error(
                        args[0].span,
                        "doc-form",
                        format!("{ctx}: text.items() slot must be a list of items"),
                    )),
                }
            }
            Ast::Box { head, .. } => diagnostics.push(Diagnostic::error(
                block.span,
                "doc-form",
                format!(
                    "{ctx}: unknown block head {head}() (expected {})",
                    TEXT_BLOCKS.join("/")
                ),
            )),
            _ => diagnostics.push(Diagnostic::error(
                block.span,
                "doc-form",
                format!("{ctx}: blocks must be boxes"),
            )),
        }
    }
}

/// Validate entries: every named entry has `db.doc` (anonymous entries are
/// instance data — ADR-0109 — and are exempt); item heads are known; every
/// referenced ident resolves; type-capable entities are `db.type` members;
/// shape-required entities carry `db.shape`; `db.doc` values are strings or
/// well-formed structured-text block lists (ADR-0035); `ui.view.param`
/// declarations are well-shaped boxes naming `db.attr()` members (ADR-0080).
pub fn validate(entries: &[Entry]) -> Result<(), String> {
    errors_result(validate_diagnostics(entries))
}

/// Validate entries and return spanned diagnostics rather than a joined
/// string — the ADR-0238 currency the CLI, LSP, and deeper-validation track
/// consume.
pub fn validate_diagnostics(entries: &[Entry]) -> Vec<Diagnostic> {
    validate_impl(entries, entries.len())
}

/// Validate data-only entries: everything `validate` checks except the
/// `db.doc` presence requirement. Application data may document itself
/// only where it has something to say — vocabulary still must define its
/// entries; data can just be data.
pub fn validate_data(entries: &[Entry]) -> Result<(), String> {
    errors_result(validate_data_diagnostics(entries))
}

/// Data-only validation diagnostics (the `db.doc` presence exemption).
pub fn validate_data_diagnostics(entries: &[Entry]) -> Vec<Diagnostic> {
    validate_impl(entries, 0)
}

/// Validate the glossary entries together with the demo data file's
/// entries: heads and idents resolve against the union (the data file
/// rides the vocabulary), while the `db.doc` presence rule applies to the
/// glossary entries only ([`validate_data`]'s exemption, scoped by file).
pub fn validate_glossary_and_data(glossary: &[Entry], data: &[Entry]) -> Result<(), String> {
    errors_result(validate_glossary_and_data_diagnostics(glossary, data))
}

/// Glossary-plus-data validation diagnostics.
pub fn validate_glossary_and_data_diagnostics(
    glossary: &[Entry],
    data: &[Entry],
) -> Vec<Diagnostic> {
    let mut all = glossary.to_vec();
    all.extend_from_slice(data);
    validate_impl(&all, glossary.len())
}

fn errors_result(diagnostics: Vec<Diagnostic>) -> Result<(), String> {
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics
            .into_iter()
            .map(|d| d.message)
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

/// Validate one alias target as a ground closed type expression: box refs
/// (with constructor arities and alias refs taking zero arguments),
/// fixed-length list expressions, no bare variables. Membership of the refs
/// in `db.type` is the usage gate's job.
fn check_alias_type_expr(
    node: &crate::ast::Spanned<Ast>,
    ctx: &str,
    alias_names: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    match &node.node {
        Ast::List(items) => {
            for child in items {
                check_alias_type_expr(child, ctx, alias_names, errors);
            }
        }
        Ast::Box { head, items } => {
            if alias_names.contains(head) && !items.is_empty() {
                errors.push(Diagnostic::error(
                    node.span,
                    "alias-definition",
                    format!(
                        "{ctx}: alias ref {head}() takes no arguments (aliases are non-parameterized)"
                    ),
                ));
            }
            match head.as_str() {
                "list.of" => {
                    if items.len() != 1 {
                        errors.push(Diagnostic::error(
                            node.span,
                            "alias-definition",
                            format!(
                                "{ctx}: list.of() takes exactly one type expression (got {})",
                                items.len()
                            ),
                        ));
                    }
                }
                "map.of" => {
                    if items.len() != 2 {
                        errors.push(Diagnostic::error(
                            node.span,
                            "alias-definition",
                            format!(
                                "{ctx}: map.of() takes exactly two type expressions (got {})",
                                items.len()
                            ),
                        ));
                    }
                }
                "union" => {
                    if items.is_empty() {
                        errors.push(Diagnostic::error(
                            node.span,
                            "alias-definition",
                            format!("{ctx}: union() takes at least one type expression"),
                        ));
                    }
                }
                "value" | "int" | "float" | "string" | "bytes" | "box" | "list" | "map"
                | "predicate" | "db.type" => {
                    if !items.is_empty() {
                        errors.push(Diagnostic::error(
                            node.span,
                            "alias-definition",
                            format!("{ctx}: {head}() takes no arguments in type position"),
                        ));
                    }
                }
                _ => {}
            }
            for child in items {
                check_alias_type_expr(child, ctx, alias_names, errors);
            }
        }
        Ast::Ident(name) => errors.push(Diagnostic::error(
            node.span,
            "alias-definition",
            format!("{ctx}: bare variable {name} is not a ground type expression"),
        )),
        _ => errors.push(Diagnostic::error(
            node.span,
            "alias-definition",
            format!(
                "{ctx}: malformed type expression (expected a box ref, fixed-length list, or schema ref)"
            ),
        )),
    }
}

/// Recursively reject alias refs carrying arguments in a type-position value
/// (aliases are non-parameterized).
fn check_alias_ref_args(
    node: &crate::ast::Spanned<Ast>,
    ctx: &str,
    alias_names: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    match &node.node {
        Ast::Box { head, items } => {
            if alias_names.contains(head) && !items.is_empty() {
                errors.push(Diagnostic::error(
                    node.span,
                    "alias-definition",
                    format!(
                        "{ctx}: alias ref {head}() takes no arguments (aliases are non-parameterized)"
                    ),
                ));
            }
            for child in items {
                check_alias_ref_args(child, ctx, alias_names, errors);
            }
        }
        Ast::List(items) => {
            for child in items {
                check_alias_ref_args(child, ctx, alias_names, errors);
            }
        }
        Ast::Map(items) => {
            for item in items {
                match &item.node {
                    crate::ast::MapItem::Bare(e) => {
                        check_alias_ref_args(e, ctx, alias_names, errors)
                    }
                    crate::ast::MapItem::Pair { key, value } => {
                        check_alias_ref_args(key, ctx, alias_names, errors);
                        check_alias_ref_args(value, ctx, alias_names, errors);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Every alias head named in a target expression (for cycle detection).
fn collect_alias_refs(
    node: &crate::ast::Spanned<Ast>,
    alias_names: &HashSet<String>,
    out: &mut Vec<String>,
) {
    match &node.node {
        Ast::Box { head, items } => {
            if alias_names.contains(head) {
                out.push(head.clone());
            }
            for child in items {
                collect_alias_refs(child, alias_names, out);
            }
        }
        Ast::List(items) => {
            for child in items {
                collect_alias_refs(child, alias_names, out);
            }
        }
        _ => {}
    }
}

fn alias_reaches_cycle(
    name: &str,
    graph: &HashMap<String, Vec<String>>,
    visiting: &mut HashSet<String>,
    done: &mut HashSet<String>,
) -> bool {
    if done.contains(name) {
        return false;
    }
    if !visiting.insert(name.to_string()) {
        return true;
    }
    let mut cyclic = false;
    if let Some(nexts) = graph.get(name) {
        for next in nexts {
            if alias_reaches_cycle(next, graph, visiting, done) {
                cyclic = true;
                break;
            }
        }
    }
    visiting.remove(name);
    if !cyclic {
        done.insert(name.to_string());
    }
    cyclic
}

fn validate_impl(entries: &[Entry], doc_required_up_to: usize) -> Vec<Diagnostic> {
    let mut errors: Vec<Diagnostic> = Vec::new();
    // Named heads only: an anonymous entry has no name to resolve item
    // heads against (and none of its items' heads can be empty either).
    let heads: Vec<&str> = entries.iter().filter_map(|e| e.head.as_deref()).collect();

    for (index, entry) in entries.iter().enumerate() {
        let name = entry_name(entry);
        // 1. db.doc presence (vocabulary only — data entries are exempt,
        // anonymous entries are instance data wherever they appear)
        if index < doc_required_up_to
            && entry.head.is_some()
            && !entry
                .items
                .iter()
                .any(|i| matches!(&i.node, Ast::Box { head, .. } if head == "db.doc"))
        {
            errors.push(Diagnostic::error(
                entry.span,
                "missing-doc",
                format!("entry {name} is missing db.doc"),
            ));
        }
        // 1b. db.doc values (ADR-0035): a string, or a well-formed block list.
        for item in &entry.items {
            if let Ast::Box { head, items } = &item.node {
                if head != "db.doc" {
                    continue;
                }
                if items.len() != 1 {
                    errors.push(Diagnostic::error(
                        item.span,
                        "doc-form",
                        format!(
                            "entry {name} has a db.doc item with {} values (expected exactly one)",
                            items.len()
                        ),
                    ));
                    continue;
                }
                match &items[0].node {
                    Ast::Str(_) => {}
                    Ast::List(blocks) => validate_block_list(
                        blocks,
                        &format!("entry {name}'s structured db.doc"),
                        &mut errors,
                    ),
                    _ => errors.push(Diagnostic::error(
                        items[0].span,
                        "doc-form",
                        format!(
                            "entry {name}'s db.doc must be a string or a block list (ADR-0035)"
                        ),
                    )),
                }
            }
        }
        // 1c. db.shape arities distinct (ADR-0036): a shape datom governs
        // boxes of one arity — its type list's length — so an entity carries
        // at most one shape per arity; two of the same length are an
        // ambiguity — rejected, never silently picked (the multi-clause
        // dispatch ambiguity's shape-analog; ADR-0048 retired the error case
        // with its thrower, the rule stands).
        let mut shape_arities: Vec<usize> = Vec::new();
        for item in &entry.items {
            if let Ast::Box { head, items } = &item.node {
                if head != "db.shape" {
                    continue;
                }
                if items.len() != 1 {
                    errors.push(Diagnostic::error(
                        item.span,
                        "shape-arity",
                        format!(
                            "entry {name} has a db.shape item with {} values (expected exactly one type list)",
                            items.len()
                        ),
                    ));
                    continue;
                }
                if let Ast::List(inner) = &items[0].node {
                    let arity = inner.len();
                    if shape_arities.contains(&arity) {
                        errors.push(Diagnostic::error(
                            item.span,
                            "shape-arity",
                            format!(
                                "entry {name} declares two db.shape datoms of arity {arity} (at most one shape per arity, ADR-0036)"
                            ),
                        ));
                    } else {
                        shape_arities.push(arity);
                    }
                }
            }
        }
        // 2. every top-level item head is a known meta-attr or a defined
        // entry — the latter admits instance data (a scene entity carrying
        // its attr values as items); unknown heads still fail, and check 3
        // independently requires every referenced ident to resolve
        for item in &entry.items {
            match item_head(&item.node) {
                Some(h) if KNOWN_ITEMS.contains(&h.as_str()) || heads.contains(&h.as_str()) => {}
                Some(h) => errors.push(Diagnostic::error(
                    item.span,
                    "unknown-item-head",
                    format!("entry {name} uses unknown item head {h}()"),
                )),
                None => errors.push(Diagnostic::error(
                    item.span,
                    "item-shape",
                    format!("entry {name} has an item that is not a box or clause"),
                )),
            }
        }
        // 2b. db.id shape (ADR-0050 decision 5): at most one, exactly one
        // string argument. Presence/reserved/collision rules are the
        // loader's (entry-level semantics, not fence-observable — doc
        // fences' examples carry no ids and are parse/lint only).
        let mut seen_db_id = false;
        for item in &entry.items {
            let Ast::Box { head, items: args } = &item.node else {
                continue;
            };
            if head != "db.id" {
                continue;
            }
            if seen_db_id {
                errors.push(Diagnostic::error(
                    item.span,
                    "db-id-form",
                    format!("entry {name} carries two db.id items (at most one)"),
                ));
            }
            seen_db_id = true;
            if args.len() != 1 || !matches!(&args[0].node, Ast::Str(_)) {
                errors.push(Diagnostic::error(
                    item.span,
                    "db-id-form",
                    format!(
                        "entry {name}'s db.id takes exactly one string (the uuid in canonical form)"
                    ),
                ));
            }
        }
        // 3. ident resolution: every referenced box head is a defined entry.
        // Operators are entries like any other (ADR-0024) — symbol heads
        // (`+(a, b)`) resolve against the glossary's operator entities, no
        // exemption, so dropping an entry fails the lint. First-level
        // `db.id` items are exempt: the pseudo-attr is reader-consumed
        // metadata, not a reference (ADR-0050).
        for item in &entry.items {
            if matches!(&item.node, Ast::Box { head, .. } if head == "db.id") {
                continue;
            }
            for (ident, span) in box_heads_in(std::slice::from_ref(item)) {
                if !heads.contains(&ident.as_str()) {
                    errors.push(Diagnostic::error(
                        span,
                        "undefined-ident",
                        format!("entry {name} references undefined ident {ident}()"),
                    ));
                }
            }
        }
    }

    // db.type membership closure, composed like the runtime walk
    // (type.check.reaches): from a direct db.schema membership, follow
    // db.schema and db.schema.extends edges — cycle-safe — until db.type
    // appears. Only the db.schema metaschema carries a db.type extends
    // edge; every other schema (and every member of one, e.g. value()'s
    // primitives) reaches it through the metaclass edge.
    // Anonymous entries never key these maps meaningfully (the lookups are
    // by named entity), so they fold under the empty-string key.
    let mut direct_schemas: HashMap<&str, Vec<String>> = HashMap::new();
    let mut extends_edges: HashMap<&str, Vec<String>> = HashMap::new();
    for entry in entries {
        let key = entry.head.as_deref().unwrap_or("");
        for item in &entry.items {
            if let Ast::Box { head, items } = &item.node {
                let refs = box_head_names_in(items);
                match head.as_str() {
                    "db.schema" => direct_schemas.entry(key).or_default().extend(refs),
                    "db.schema.extends" => extends_edges.entry(key).or_default().extend(refs),
                    _ => {}
                }
            }
        }
    }
    let reaches = |schema: &str, target: &str| -> bool {
        let mut seen: HashSet<String> = HashSet::new();
        let mut stack = vec![schema.to_string()];
        while let Some(s) = stack.pop() {
            if s == target {
                return true;
            }
            // let-chain: mark visited, then expand both edge types
            if seen.insert(s.clone()) {
                if let Some(next) = extends_edges.get(s.as_str()) {
                    stack.extend(next.iter().cloned());
                }
                if let Some(next) = direct_schemas.get(s.as_str()) {
                    stack.extend(next.iter().cloned());
                }
            }
        }
        false
    };
    // Named type aliases (ADR-0298): discover alias heads from the
    // `db.type.alias` attr items, validate each definition's shape and
    // ground target expression, require the alias entity itself to reach
    // `db.type`, and reject alias cycles. The usage gate below also scans
    // the target (the attr joins the type-position scan) so every ref in
    // it must be a `db.type` member.
    let alias_names: HashSet<String> = entries
        .iter()
        .filter_map(|e| {
            let head = e.head.as_ref()?;
            let has_alias_item = e
                .items
                .iter()
                .any(|i| matches!(&i.node, Ast::Box { head, .. } if head == "db.type.alias"));
            has_alias_item.then(|| head.clone())
        })
        .collect();
    let alias_entries: HashMap<String, Span> = entries
        .iter()
        .filter_map(|e| {
            let head = e.head.as_ref()?;
            alias_names.contains(head).then(|| (head.clone(), e.span))
        })
        .collect();
    let mut alias_graph: HashMap<String, Vec<String>> = HashMap::new();
    for entry in entries {
        let Some(name) = entry.head.as_deref() else {
            continue;
        };
        let alias_items: Vec<&crate::ast::Spanned<Ast>> = entry
            .items
            .iter()
            .filter(|i| matches!(&i.node, Ast::Box { head, .. } if head == "db.type.alias"))
            .collect();
        if alias_items.is_empty() {
            continue;
        }
        if alias_items.len() > 1 {
            errors.push(Diagnostic::error(
                entry.span,
                "alias-definition",
                format!(
                    "alias definition {name}() carries {} db.type.alias items (expected exactly one)",
                    alias_items.len()
                ),
            ));
        }
        let item = alias_items[0];
        let Ast::Box { items, .. } = &item.node else {
            unreachable!();
        };
        if items.len() != 1 {
            errors.push(Diagnostic::error(
                item.span,
                "alias-definition",
                format!(
                    "alias definition {name}() has a db.type.alias item with {} values (expected exactly one type expression)",
                    items.len()
                ),
            ));
        } else {
            check_alias_type_expr(
                &items[0],
                &format!("alias definition {name}()'s target"),
                &alias_names,
                &mut errors,
            );
            let mut refs = Vec::new();
            collect_alias_refs(&items[0], &alias_names, &mut refs);
            alias_graph.insert(name.to_string(), refs);
        }
        let empty: Vec<String> = Vec::new();
        let schemas = direct_schemas.get(name).unwrap_or(&empty);
        if !schemas.iter().any(|s| reaches(s, "db.type")) {
            errors.push(Diagnostic::error(
                entry.span,
                "alias-definition",
                format!(
                    "alias entity {name}() is not a member of db.type() (directly or through the schema graph)"
                ),
            ));
        }
    }
    for (name, span) in &alias_entries {
        let mut visiting = HashSet::new();
        let mut done = HashSet::new();
        if alias_reaches_cycle(name, &alias_graph, &mut visiting, &mut done) {
            errors.push(Diagnostic::error(
                *span,
                "alias-definition",
                format!(
                    "alias definition {name}() is cyclic (alias targets must form an acyclic chain)"
                ),
            ));
        }
    }

    for name in TYPE_CAPABLE {
        let entry = match entries.iter().find(|e| e.head.as_deref() == Some(*name)) {
            Some(e) => e,
            None => {
                errors.push(Diagnostic::error(
                    Span { start: 0, end: 0 },
                    "type-membership",
                    format!("type-capable entity {name}() has no glossary entry"),
                ));
                continue;
            }
        };
        let empty: Vec<String> = Vec::new();
        let schemas = direct_schemas
            .get(entry.head.as_deref().unwrap_or(""))
            .unwrap_or(&empty);
        if !schemas.iter().any(|s| reaches(s, "db.type")) {
            errors.push(Diagnostic::error(
                entry.span,
                "type-membership",
                format!(
                    "type-capable entity {name}() is not a member of db.type() (directly or through the schema graph)"
                ),
            ));
        }
    }
    // No reverse check: since db.schema extends db.type, every schema ref is
    // a type expression, so a literal reverse assertion would be vacuous.

    // 4b. Usage gate: every entity head used in type position — inside a
    // db.attr.type / db.shape / ui.view.of / db.create.type value — must be
    // a db.type member (directly or through the schema graph). A ref in
    // type position is a declaration that its instances appear there, so
    // usage and the marker may not drift apart (ADR-0294): point() in a
    // db.attr.type must be as checkable as the marker says.
    for entry in entries {
        let name = entry_name(entry);
        for item in &entry.items {
            let Ast::Box { head, items } = &item.node else {
                continue;
            };
            let attr = match head.as_str() {
                "db.attr.type" | "db.shape" | "ui.view.of" | "db.create.type" | "db.type.alias" => {
                    head.as_str()
                }
                _ => continue,
            };
            let refs: HashSet<String> = box_head_names_in(items).into_iter().collect();
            for r in refs {
                if !heads.contains(&r.as_str()) || reaches(r.as_str(), "db.type") {
                    continue; // undefined idents are the ident check's finding
                }
                errors.push(Diagnostic::error(
                    item.span,
                    "type-membership",
                    format!(
                        "type-position ref {r}() (in {name}'s {attr}) is not a member of db.type() (directly or through the schema graph)"
                    ),
                ));
            }
            if attr != "db.type.alias" {
                check_alias_ref_args(
                    item,
                    &format!("entry {name}'s {attr}"),
                    &alias_names,
                    &mut errors,
                );
            }
        }
    }

    // 5. shape presence (minimal this pass)
    for name in MUST_HAVE_SHAPE {
        let entry = match entries.iter().find(|e| e.head.as_deref() == Some(*name)) {
            Some(e) => e,
            None => {
                errors.push(Diagnostic::error(
                    Span { start: 0, end: 0 },
                    "shape-required",
                    format!("expected entry {name}() in glossary"),
                ));
                continue;
            }
        };
        if !entry
            .items
            .iter()
            .any(|i| matches!(&i.node, Ast::Box { head, .. } if head == "db.shape"))
        {
            errors.push(Diagnostic::error(
                entry.span,
                "shape-required",
                format!("entry {name}() lacks a db.shape(...) item"),
            ));
        }
    }

    // 6. ui.view.param declarations name attr entities (ADR-0080): the param
    // interface is declared data, so the validator polices it — the db.type
    // closure check's shape. The item spelling is attr(value): the value must
    // be a ui.view.param box (one or two items — the per-arity shapes) whose
    // first item is a 0-item box naming an entry that is a member of
    // db.attr(), directly or through the schema graph. Contract, not gate:
    // the check covers the declaration's shape only — nothing here rejects an
    // undeclared param attr or an undeclared morph attr.
    for entry in entries {
        let name = entry_name(entry);
        for item in &entry.items {
            let Ast::Box { head, items } = &item.node else {
                continue;
            };
            if head != "ui.view.param" {
                continue;
            }
            let [only] = items.as_slice() else {
                errors.push(Diagnostic::error(
                    item.span,
                    "view-param",
                    format!(
                        "entry {name}'s ui.view.param item must carry exactly one value (the declaration box)"
                    ),
                ));
                continue;
            };
            let Ast::Box {
                head: decl_head,
                items: decl_args,
            } = &only.node
            else {
                errors.push(Diagnostic::error(
                    only.span,
                    "view-param",
                    format!(
                        "entry {name}'s ui.view.param value must be a ui.view.param(attr) / ui.view.param(attr, default) box"
                    ),
                ));
                continue;
            };
            if decl_head != "ui.view.param" || decl_args.is_empty() || decl_args.len() > 2 {
                errors.push(Diagnostic::error(
                    only.span,
                    "view-param",
                    format!(
                        "entry {name}'s ui.view.param value must be a ui.view.param(attr) / ui.view.param(attr, default) box (got {}() with {} items)",
                        decl_head,
                        decl_args.len()
                    ),
                ));
                continue;
            }
            let Ast::Box {
                head: attr_head,
                items: attr_args,
            } = &decl_args[0].node
            else {
                errors.push(Diagnostic::error(
                    decl_args[0].span,
                    "view-param",
                    format!(
                        "entry {name}'s ui.view.param attr slot must be a 0-item box naming the param attr"
                    ),
                ));
                continue;
            };
            if !attr_args.is_empty() {
                errors.push(Diagnostic::error(
                    decl_args[0].span,
                    "view-param",
                    format!(
                        "entry {name}'s ui.view.param names {attr_head}() with arguments (the attr slot is a 0-item box)"
                    ),
                ));
                continue;
            }
            let empty: Vec<String> = Vec::new();
            let schemas = direct_schemas.get(attr_head.as_str()).unwrap_or(&empty);
            if !schemas.iter().any(|s| reaches(s, "db.attr")) {
                errors.push(Diagnostic::error(
                    decl_args[0].span,
                    "view-param",
                    format!(
                        "entry {name}'s ui.view.param names {attr_head}(), which is not a member of db.attr() (directly or through the schema graph)"
                    ),
                ));
            }
        }
    }

    // 7. Namespace existence (ADR-0047 as amended by ADR-0306): every
    // dotted entry's immediate parent must be a namespace node — an entry
    // carrying `db.schema(db.namespace())`. Only the immediate parent is
    // checked: every dotted namespace node is itself subject to the same
    // rule, so a present parent is evidence for the whole ancestor chain.
    let namespace_nodes: HashSet<&str> = entries
        .iter()
        .filter(|e| {
            e.head.is_some()
                && e.items.iter().any(|i| {
                    matches!(
                        &i.node,
                        Ast::Box { head, items }
                            if head == "db.schema"
                                && matches!(&items[..], [only]
                                    if matches!(&only.node,
                                        Ast::Box { head: nh, items: ni }
                                            if nh == "db.namespace" && ni.is_empty()))
                    )
                })
        })
        .filter_map(|e| e.head.as_deref())
        .collect();
    for entry in entries {
        let Some(name) = entry.head.as_deref() else {
            continue;
        };
        let Some((expected, _leaf)) = name.rsplit_once('.') else {
            continue;
        };
        if !namespace_nodes.contains(expected)
            && !crate::interp::builtins::is_reserved_prefix(expected)
        {
            errors.push(Diagnostic::error(
                entry.span,
                "namespace-exists",
                format!("entry {name} references missing namespace prefix {expected}"),
            ));
        }
    }

    errors
}

/// Split a markdown document into the bodies of its ``` code fences.
/// Errors on an unterminated fence (an opening ``` with no closer), so a
/// truncated doc can't silently drop entries.
pub fn code_fences(doc: &str) -> Result<Vec<&str>, String> {
    if doc.matches("```").count() % 2 != 0 {
        return Err("unterminated code fence (odd number of ``` markers)".into());
    }
    let mut fences = Vec::new();
    let mut rest = doc;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let line_end = after.find('\n').map(|i| i + 1).unwrap_or(0);
        let body = &after[line_end..];
        match body.find("```") {
            Some(end) => {
                fences.push(&body[..end]);
                rest = &body[end + 3..];
            }
            None => break,
        }
    }
    Ok(fences)
}

/// The standard-library source directory (`mnt/stdlib/`, ADR-0230).
pub const STDLIB_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/mnt/stdlib");

/// The standard-library files, in load order. The loader batches all of them
/// into one transaction (order-independent pass 1 then pass 2), so the order
/// here is for diagnostics and determinism rather than resolution.
pub const STDLIB_FILES: &[&str] = &["core.mnt", "db.mnt", "ui.mnt", "media.mnt", "repl.mnt"];

/// The demo data file (`mnt/demo.mnt`): the demo namespace's entities —
/// vocabulary's data-shaped counterpart. Validated with [`validate_data`]
/// (db.doc optional), loaded seed-once by the runtime.
pub const DEMO_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/mnt/demo.mnt");

/// Read the standard-library sources as `(repo-relative path, text)` pairs.
/// The relative path is what rides `LoadError::InSource` diagnostics.
pub fn read_stdlib_sources() -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::with_capacity(STDLIB_FILES.len());
    for file in STDLIB_FILES {
        let rel = format!("mnt/stdlib/{file}");
        let path = format!("{STDLIB_DIR}/{file}");
        let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {rel}: {e}"))?;
        out.push((rel, text));
    }
    Ok(out)
}

/// The standard-library sources joined into one text (for the single-source
/// lint/parser readers and tests; production boot uses the named multi-source
/// loader so diagnostics carry file paths).
pub fn read_stdlib_text() -> Result<String, String> {
    Ok(read_stdlib_sources()?
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Read the demo source from disk.
pub fn read_demo_text() -> Result<String, String> {
    std::fs::read_to_string(DEMO_PATH).map_err(|e| format!("cannot read mnt/demo.mnt: {e}"))
}

fn parse_entries_at(path: &str, data: &str) -> Result<Vec<Entry>, String> {
    parse_entries(data).map_err(|e| {
        e.iter()
            .map(|e| {
                format!(
                    "{path}: parse error at byte {}: {}",
                    e.span.start, e.message
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn stdlib_entries() -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    for (path, text) in read_stdlib_sources()? {
        entries.extend(parse_entries_at(&path, &text)?);
    }
    Ok(entries)
}

/// The runtime fixture source (`src/test_fixtures.mnt`, ADR-0171): the
/// test-only `fixture.*` world the headless driver tests assemble against.
/// Loaded beside the glossary by `glossary::fixture_machine`; never bundled
/// into the browser boot and never part of the demo content.
#[cfg(test)]
pub const FIXTURE_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/test_fixtures.mnt");

/// Full pipeline: parse every standard-library source directly (pure
/// DB-notation — no markdown fences) and validate the union.
pub fn lint_glossary() -> Result<(), String> {
    errors_result(lint_glossary_diagnostics()?)
}

/// [`lint_glossary`] returning spanned diagnostics (ADR-0238).
pub fn lint_glossary_diagnostics() -> Result<Vec<Diagnostic>, String> {
    let entries = stdlib_entries()?;
    if entries.is_empty() {
        return Err("no entries parsed from stdlib".into());
    }
    let diags = validate_diagnostics(&entries);
    Ok(diags)
}

/// Full pipeline for the demo data file: parse `mnt/demo.mnt` and validate
/// against the union with the standard library — the demo entries reference
/// the vocabulary, so their idents (and their db.doc prose's text.* shapes)
/// resolve against both; the db.doc presence rule stays scoped to the stdlib
/// ([`validate_data`]'s exemption, scoped by file).
pub fn lint_demo() -> Result<(), String> {
    errors_result(lint_demo_diagnostics()?)
}

/// [`lint_demo`] returning spanned diagnostics (ADR-0238).
pub fn lint_demo_diagnostics() -> Result<Vec<Diagnostic>, String> {
    let base = stdlib_entries()?;
    let doc = read_demo_text()?;
    let data = parse_entries_at("mnt/demo.mnt", &doc)?;
    if data.is_empty() {
        return Err("no entries parsed from the demo data file".into());
    }
    let diags = validate_glossary_and_data_diagnostics(&base, &data);
    Ok(diags)
}

/// Validate DB-notation example fences embedded in a markdown doc: parse
/// every code fence and validate the example entries *together with* the
/// real glossary entries, so idents must resolve against the authoritative
/// definitions (doc-example drift check). Used for fenced examples in the
/// markdown docs — the glossary data file itself is plain DB notation and
/// goes through `lint_glossary`.
pub fn lint_doc_entries(doc: &str) -> Result<(), String> {
    errors_result(lint_doc_entries_diagnostics(doc)?)
}

/// [`lint_doc_entries`] returning spanned diagnostics (spans are into the
/// fence snippets, not the enclosing document).
pub fn lint_doc_entries_diagnostics(doc: &str) -> Result<Vec<Diagnostic>, String> {
    let entries = stdlib_entries()?;
    lint_doc_entries_with_diagnostics(&entries, doc)
}

/// Like `lint_doc_entries`, but against an explicit base entry set
/// (hermetic for tests and future callers).
pub fn lint_doc_entries_with(base: &[Entry], doc: &str) -> Result<(), String> {
    errors_result(lint_doc_entries_with_diagnostics(base, doc)?)
}

/// [`lint_doc_entries_with`] returning spanned diagnostics.
pub fn lint_doc_entries_with_diagnostics(
    base: &[Entry],
    doc: &str,
) -> Result<Vec<Diagnostic>, String> {
    let fences = code_fences(doc)?;
    let mut entries: Vec<Entry> = base.to_vec();
    for fence in &fences {
        entries.extend(parse_entries(fence).map_err(|e| {
            e.iter()
                .map(|e| format!("parse error at byte {}: {}", e.span.start, e.message))
                .collect::<Vec<_>>()
                .join("\n")
        })?);
    }
    if entries.len() == base.len() {
        return Err("no entries parsed from doc".into());
    }
    Ok(validate_diagnostics(&entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(text: &str) -> Vec<Entry> {
        parse_entries(text).unwrap_or_else(|e| panic!("parse failed: {e:?}"))
    }

    #[test]
    fn validator_seeded_faults() {
        // well-formed baseline
        let ok = infra();
        assert!(validate(&ok).is_ok(), "baseline: {:?}", validate(&ok));

        // fault 1: missing db.doc
        let mut e = entries("foo(db.schema(color()))");
        let mut all = ok.clone();
        all.append(&mut e);
        assert!(validate(&all).unwrap_err().contains("missing db.doc"));

        // fault 2: unknown item head
        let mut e = entries("foo(db.doc(\"x\") db.bogus(\"y\"))");
        let mut all = ok.clone();
        all.append(&mut e);
        assert!(
            validate(&all)
                .unwrap_err()
                .contains("unknown item head db.bogus")
        );

        // fault 3: undefined ident reference (inside a clause body, too)
        let mut e = entries("foo(db.doc(\"x\") db.schema(nonexistent()))");
        let mut all = ok.clone();
        all.append(&mut e);
        assert!(
            validate(&all)
                .unwrap_err()
                .contains("undefined ident nonexistent")
        );
        let mut e = entries("foo(db.doc(\"x\") test():: ghost() end)");
        let mut all = ok.clone();
        all.append(&mut e);
        assert!(
            validate(&all)
                .unwrap_err()
                .contains("undefined ident ghost")
        );

        // fault 3b: operator heads are entries like any other (ADR-0024) —
        // the old builtin exemption is gone, so an operator reference without
        // its entry is an undefined ident, and defining the entry resolves it
        let text = concat!(
            "db.doc(db.doc(\"doc\"))\n",
            "test(db.doc(\"t\"))\n",
            "foo(db.doc(\"x\") test():: *(p, 2, 3), ghost() end)\n",
        );
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("undefined ident ghost"), "{errs}");
        assert!(errs.contains("undefined ident *"), "{errs}");
        let mut es = entries(text);
        es.extend(entries(
            "*(\n    db.doc(\"multiplication\")\n    db.schema(predicate())\n)\n",
        ));
        let errs = validate(&es).unwrap_err();
        assert!(errs.contains("undefined ident ghost"), "{errs}");
        assert!(!errs.contains("undefined ident *"), "{errs}");

        // fault 4: type-capable entity not a member of db.type
        let text = "value(db.doc(\"v\"))\nint(db.doc(\"i\") db.schema(value()))\n";
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("not a member of db.type"), "{errs}");

        // fault 5: shape presence
        let text = "color.rgba(db.doc(\"c\"))\n";
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("lacks a db.shape"), "{errs}");

        // fault 6 (ADR-0035): structured db.doc values are checked
        // 6a: unknown block head
        let text = concat!("foo(db.doc([text.paragraph([\"x\"])]))\n");
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("unknown block head text.paragraph"), "{errs}");
        // 6b: text.code slot must be a string (here: a markup box, not a string)
        let mut all = infra();
        all.extend(entries(
            "foo(db.doc([text.para([text.code(text.em([\"x\"]))])]))\n",
        ));
        let errs = validate(&all).unwrap_err();
        assert!(
            errs.contains("text.code() takes exactly one string"),
            "{errs}"
        );
        // 6c: para slot must be an inline-content list
        let mut all = infra();
        all.extend(entries("foo(db.doc([text.para(\"plain string\")]))\n"));
        let errs = validate(&all).unwrap_err();
        assert!(
            errs.contains("text.para() slot must be an inline-content list"),
            "{errs}"
        );
        // 6d: db.doc neither string nor list
        let text = "foo(db.doc(42))\n";
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("string or a block list"), "{errs}");
        // 6e: well-formed structured docs pass (all three blocks, all
        // inline forms — string runs, markup, code, labeled link, the
        // label-less mention form)
        let mut all = infra();
        all.extend(entries(concat!(
            "foo(db.doc([\n",
            "    text.heading([\"A section\"])\n",
            "    text.para([\"plain \", text.em([\"emphasis\"]), \" and \", text.strong([\"strong\"]),\n",
            "        \" and \", text.code(\"code(x)\"), \", a mention \", text.link(string()), \", and \",\n",
            "        text.link(\"stdlib.md § Bytes\", [\"bytes in stdlib.md\"]), \".\"])\n",
            "    text.items([[\"one\"], [\"two \", text.code(\"2\")]])\n",
            "]))\n",
        )));
        assert!(validate(&all).is_ok(), "6e: {:?}", validate(&all));
        // 6f (ADR-0036): the bare 0-item box is no longer a run — the
        // mention must be the label-less text.link form
        let mut all = infra();
        all.extend(entries("foo(db.doc([text.para([\"x \", string()])]))\n"));
        let errs = validate(&all).unwrap_err();
        assert!(errs.contains("unknown inline head string()"), "{errs}");
        // 6g: the label-less form's target must be a 0-item box
        let mut all = infra();
        all.extend(entries(
            "foo(db.doc([text.para([text.link(\"doc.md § S\")])]))\n",
        ));
        let errs = validate(&all).unwrap_err();
        assert!(errs.contains("must target a 0-item box"), "{errs}");
        // 6h: label-less mention of a defined entity passes
        let mut all = infra();
        all.extend(entries("foo(db.doc([text.para([text.link(int())])]))\n"));
        assert!(validate(&all).is_ok(), "6h: {:?}", validate(&all));
    }

    #[test]
    fn validator_diagnostics_carry_spans() {
        let entries = entries("foo(db.doc(\"x\") ghost())\n");
        let diags = validate_diagnostics(&entries);
        assert!(!diags.is_empty());
        let undefined = diags
            .iter()
            .find(|d| d.rule == "undefined-ident" && d.message.contains("ghost"))
            .expect("undefined ident diagnostic");
        assert_eq!(undefined.severity, crate::diag::Severity::Error);
        let text = "foo(db.doc(\"x\") ghost())\n";
        assert_eq!(
            &text[undefined.span.start..undefined.span.end],
            "ghost()",
            "diagnostic span points at the offending box"
        );
    }

    #[test]
    fn validator_shape_arities_distinct() {
        // ADR-0036: at most one db.shape per arity; the infra baseline
        // carries text.link's arity-1 and arity-2 shapes and passes.
        assert!(
            validate(&infra()).is_ok(),
            "infra with per-arity shapes: {:?}",
            validate(&infra())
        );
        // two same-length shapes are the ambiguity analog (rejected, never
        // silently picked)
        let text = concat!("color.rgba(db.doc(\"c\") db.shape([int()]) db.shape([string()]))\n");
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("two db.shape datoms of arity 1"), "{errs}");
    }

    #[test]
    fn validator_alias_definitions() {
        // the infra baseline carries db.type.alias and text.runs; a valid
        // ground compound alias definition passes
        let mut ok = infra();
        ok.extend(entries(concat!(
            "alias.x(db.doc(\"ax\") db.schema(db.type()) db.type.alias(union(int(), list.of(string()))))\n",
        )));
        assert!(validate(&ok).is_ok(), "valid alias: {:?}", validate(&ok));

        // malformed shape: zero or multiple target values
        let mut bad = infra();
        bad.extend(entries(
            "alias.x(db.doc(\"ax\") db.schema(db.type()) db.type.alias())\n",
        ));
        let errs = validate(&bad).unwrap_err();
        assert!(
            errs.contains("has a db.type.alias item with 0 values"),
            "{errs}"
        );

        let mut bad = infra();
        bad.extend(entries(
            "alias.x(db.doc(\"ax\") db.schema(db.type()) db.type.alias(int()) db.type.alias(string()))\n",
        ));
        let errs = validate(&bad).unwrap_err();
        assert!(errs.contains("carries 2 db.type.alias items"), "{errs}");

        // malformed targets: non-expression, bare variable, constructor arity
        let mut bad = infra();
        bad.extend(entries(
            "alias.x(db.doc(\"ax\") db.schema(db.type()) db.type.alias(42))\n",
        ));
        let errs = validate(&bad).unwrap_err();
        assert!(errs.contains("malformed type expression"), "{errs}");

        let mut bad = infra();
        bad.extend(entries(
            "alias.x(db.doc(\"ax\") db.schema(db.type()) db.type.alias(t))\n",
        ));
        let errs = validate(&bad).unwrap_err();
        assert!(errs.contains("bare variable t"), "{errs}");

        let mut bad = infra();
        bad.extend(entries(
            "alias.x(db.doc(\"ax\") db.schema(db.type()) db.type.alias(list.of()))\n",
        ));
        let errs = validate(&bad).unwrap_err();
        assert!(errs.contains("list.of() takes exactly one"), "{errs}");

        let mut bad = infra();
        bad.extend(entries(
            "alias.x(db.doc(\"ax\") db.schema(db.type()) db.type.alias(int(1)))\n",
        ));
        let errs = validate(&bad).unwrap_err();
        assert!(errs.contains("int() takes no arguments"), "{errs}");

        // alias ref with args in a definition and in type position
        let mut bad = infra();
        bad.extend(entries(concat!(
            "alias.a(db.doc(\"a\") db.schema(db.type()) db.type.alias(int()))\n",
            "alias.b(db.doc(\"b\") db.schema(db.type()) db.type.alias(alias.a(1)))\n",
        )));
        let errs = validate(&bad).unwrap_err();
        assert!(
            errs.contains("alias ref alias.a() takes no arguments"),
            "{errs}"
        );

        let mut bad = infra();
        bad.extend(entries(concat!(
            "alias.a(db.doc(\"a\") db.schema(db.type()) db.type.alias(int()))\n",
            "thing(db.doc(\"t\") db.schema(db.type()) db.shape([alias.a(1)]))\n",
        )));
        let errs = validate(&bad).unwrap_err();
        assert!(
            errs.contains("alias ref alias.a() takes no arguments"),
            "{errs}"
        );

        // refs inside the target must reach db.type; the alias entity too
        let mut bad = infra();
        bad.extend(entries(concat!(
            "alias.x(db.doc(\"ax\") db.schema(db.type()) db.type.alias(not.a.type()))\n",
            "not.a.type(db.doc(\"n\"))\n",
        )));
        let errs = validate(&bad).unwrap_err();
        assert!(errs.contains("not.a.type()"), "{errs}");
        assert!(errs.contains("not a member of db.type()"), "{errs}");

        let mut bad = infra();
        bad.extend(entries("alias.x(db.doc(\"ax\") db.type.alias(int()))\n"));
        let errs = validate(&bad).unwrap_err();
        assert!(
            errs.contains("alias entity alias.x() is not a member of db.type()"),
            "{errs}"
        );

        // cyclic alias chains are rejected
        let mut bad = infra();
        bad.extend(entries(concat!(
            "alias.a(db.doc(\"a\") db.schema(db.type()) db.type.alias(alias.b()))\n",
            "alias.b(db.doc(\"b\") db.schema(db.type()) db.type.alias(alias.a()))\n",
        )));
        let errs = validate(&bad).unwrap_err();
        assert!(errs.contains("is cyclic"), "{errs}");
    }

    #[test]
    fn validator_ui_view_param_declarations() {
        // ADR-0080: the declaration is data the validator polices — the
        // db.type closure check's shape. Well-formed 1-item and 2-item
        // declarations naming db.attr() members pass.
        let mut ok = infra();
        ok.extend(entries(concat!(
            "ui.view.param(db.doc(\"param declaration attr\") db.schema(db.attr()) db.shape([db.attr()]) db.shape([db.attr(), value()]))\n",
            "some.attr(db.doc(\"an attr\") db.schema(db.attr()))\n",
            "some.view(db.doc(\"a view\") db.schema(db.schema())\n",
            "    ui.view.param(ui.view.param(some.attr()))\n",
            "    ui.view.param(ui.view.param(some.attr(), 1)))\n",
        )));
        assert!(validate(&ok).is_ok(), "ok: {:?}", validate(&ok));

        // fault: the attr slot names a non-attr entity
        let text = concat!(
            "ui.view.param(db.doc(\"p\") db.schema(db.attr()))\n",
            "not.attr(db.doc(\"not an attr\") db.schema(db.schema()))\n",
            "some.view(db.doc(\"a view\") ui.view.param(ui.view.param(not.attr())))\n",
        );
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("not a member of db.attr()"), "{errs}");

        // fault: the value is not a ui.view.param box
        let text = concat!(
            "ui.view.param(db.doc(\"p\") db.schema(db.attr()))\n",
            "some.attr(db.doc(\"an attr\") db.schema(db.attr()))\n",
            "some.view(db.doc(\"a view\") ui.view.param(some.attr()))\n",
        );
        let errs = validate(&entries(text)).unwrap_err();
        assert!(
            errs.contains("must be a ui.view.param(attr) / ui.view.param(attr, default) box"),
            "{errs}"
        );

        // fault: wrong arity on the declaration box (three items)
        let text = concat!(
            "ui.view.param(db.doc(\"p\") db.schema(db.attr()))\n",
            "some.attr(db.doc(\"an attr\") db.schema(db.attr()))\n",
            "some.view(db.doc(\"a view\") ui.view.param(ui.view.param(some.attr(), 1, 2)))\n",
        );
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("got ui.view.param() with 3 items"), "{errs}");

        // fault: the attr slot is not a 0-item box
        let text = concat!(
            "ui.view.param(db.doc(\"p\") db.schema(db.attr()))\n",
            "some.attr(db.doc(\"an attr\") db.schema(db.attr()))\n",
            "some.view(db.doc(\"a view\") ui.view.param(ui.view.param(some.attr(1))))\n",
        );
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("with arguments"), "{errs}");

        // fault: the attr slot is not a box at all
        let text = concat!(
            "ui.view.param(db.doc(\"p\") db.schema(db.attr()))\n",
            "some.view(db.doc(\"a view\") ui.view.param(ui.view.param(42)))\n",
        );
        let errs = validate(&entries(text)).unwrap_err();
        assert!(errs.contains("attr slot must be a 0-item box"), "{errs}");
    }

    /// Minimal self-contained entry set: infrastructure + every TYPE_CAPABLE
    /// entity + the shape-required entities, all as valid stubs.
    fn infra() -> Vec<Entry> {
        entries(concat!(
            "value(db.doc(\"top type\") db.schema(db.schema()) db.schema.extends(db.type()))\n",
            "int(db.doc(\"i\") db.schema(value()))\n",
            "float(db.doc(\"f\") db.schema(value()))\n",
            "string(db.doc(\"s\") db.schema(value()))\n",
            "bytes(db.doc(\"b\") db.schema(value()))\n",
            "map(db.doc(\"m\") db.schema(value()) db.schema(db.namespace()))\n",
            "box(db.doc(\"bx\") db.schema(value()))\n",
            "color(db.doc(\"c\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "pattern(db.doc(\"p\") db.schema(db.schema()))\n",
            "list(db.doc(\"l\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "bitmap(db.doc(\"bm\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "text(db.doc(\"tx\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "db(db.doc(\"d\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "ui(db.doc(\"ui\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "ui.view(db.doc(\"uv\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "range(db.doc(\"r\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "some(db.doc(\"sm\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "alias(db.doc(\"al\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "test(db.doc(\"tst\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "ui.primitive(db.doc(\"ui\") db.schema(db.schema()))\n",
            "db.type(db.doc(\"t\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "union(db.doc(\"u\") db.schema(db.type()))\n",
            "list.of(db.doc(\"lo\") db.schema(db.type()))\n",
            "map.of(db.doc(\"mo\") db.schema(db.type()))\n",
            "predicate(db.doc(\"p\") db.schema(db.type()))\n",
            "<(db.doc(\"lt\"))\n",
            ">=(db.doc(\"ge\"))\n",
            "color.rgba(db.doc(\"rgba\") db.schema(color()) db.shape([int(), int(), int(), float()]))\n",
            "point(db.doc(\"pos\") db.shape([float(), float()]))\n",
            "size(db.doc(\"sz\") db.shape([float(), float()]))\n",
            "bitmap.size(db.doc(\"bs\") db.schema(db.attr()) db.attr.type(bitmap.size()) db.shape([int(), int()]))\n",
            "db.doc(db.doc(\"doc\") db.schema(db.attr()))\n",
            "db.attr(db.doc(\"attr\") db.schema(db.schema()) db.schema(db.namespace()))\n",
            "db.attr.type(db.doc(\"at\") db.schema(db.attr()))\n",
            "db.type.alias(db.doc(\"ta\") db.schema(db.attr()) db.attr.type(db.type()))\n",
            "db.schema.attr(db.doc(\"sa\") db.schema(db.attr()))\n",
            "db.schema.extends(db.doc(\"se\") db.schema(db.attr()))\n",
            "db.shape(db.doc(\"sh\") db.schema(db.attr()))\n",
            "db.schema(db.doc(\"sc\") db.schema(db.schema()) db.schema(db.attr()) db.schema.attr(db.schema.attr()) db.schema.extends(db.type()) db.schema(db.namespace()))\n",
            "db.namespace(db.doc(\"ns\") db.schema(db.schema()) db.schema(predicate()))\n",
            "text.block(db.doc(\"tb\") db.schema(db.schema()) db.schema.extends(db.type()))\n",
            "text.inline(db.doc(\"ti\") db.schema(db.schema()) db.schema.extends(db.type()))\n",
            "text.para(db.doc(\"tp\") db.schema(text.block()) db.shape([text.runs()]))\n",
            "text.heading(db.doc(\"th\") db.schema(text.block()) db.shape([text.runs()]))\n",
            "text.items(db.doc(\"titems\") db.schema(text.block()) db.shape([list.of(text.runs())]))\n",
            "text.em(db.doc(\"tem\") db.schema(text.inline()) db.shape([text.runs()]))\n",
            "text.strong(db.doc(\"ts\") db.schema(text.inline()) db.shape([text.runs()]))\n",
            "text.code(db.doc(\"tc\") db.schema(text.inline()) db.shape([string()]))\n",
            "text.link(db.doc(\"tl\") db.schema(text.inline()) db.shape([value()]) db.shape([value(), text.runs()]))\n",
            "text.runs(db.doc(\"tr\") db.schema(db.type()) db.type.alias(list.of(union(string(), text.inline()))))\n",
        ))
    }

    #[test]
    fn clause_items_classify_as_goal_heads() {
        let mut es = infra();
        es.extend(entries(concat!(
            "predicate(db.doc(\"a predicate\") db.schema(db.attr()))\n",
            "test(db.doc(\"a test\") db.schema(db.attr()))\n",
            "ok(db.doc(\"ok\") db.schema(predicate()))\n",
            "test.ok(db.doc(\"assert ok\") db.schema(db.attr()))\n",
            "<(db.doc(\"lt\"))\n",
            ">=(db.doc(\"ge\"))\n",
            "range.to(\n",
            "    db.doc(\"half-open range\")\n",
            "    [out, min, max]:: out >= min out < max end\n",
            "    test():: test.ok(ok()) end\n",
            ")\n",
        )));
        assert!(validate(&es).is_ok(), "{:?}", validate(&es));
    }

    #[test]
    fn anonymous_entries_validate() {
        // ADR-0109: the top-level bare map/set literal is an entry — a
        // headless `Entry` whose items are the attrs, pinned by its `db.id`.
        // Parse: key-only items land as items, the head is None.
        let es = entries(concat!(
            "{\n",
            "    db.id(\"01a23790-0000-7000-8000-0000000000b1\")\n",
            "    db.doc(\"an instance datum\")\n",
            "    some.attr(42)\n",
            "}\n",
        ));
        assert_eq!(es.len(), 1);
        assert_eq!(es[0].head, None);
        assert_eq!(es[0].items.len(), 3);

        // db.doc is optional on anonymous entries — instance data wherever
        // it appears (the fence path validates with db.doc required, the
        // headless form exempt).
        let mut all = infra();
        all.extend(entries(concat!(
            "some.attr(db.doc(\"an attr\") db.schema(db.attr()))\n",
            "{\n",
            "    db.id(\"01a23790-0000-7000-8000-0000000000b2\")\n",
            "    some.attr(42)\n",
            "}\n",
        )));
        assert!(validate(&all).is_ok(), "{:?}", validate(&all));

        // A `=>` pair item is rejected at parse — an entry is a set of
        // attrs; a mixed form would make the brace's reading ambiguous.
        let errs = parse_entries("{ a => b }").unwrap_err();
        assert!(
            errs.iter().any(|e| e.message.contains("key-only")),
            "{errs:?}"
        );

        // The item-head and ident-resolution rules carry over: an unknown
        // item head and an undefined reference both fail, diagnosed against
        // the anonymous-entry placeholder.
        let mut all = infra();
        all.extend(entries(
            "{ db.id(\"01a23790-0000-7000-8000-0000000000b3\") db.bogus(\"y\") }\n",
        ));
        let errs = validate(&all).unwrap_err();
        assert!(errs.contains("unknown item head db.bogus"), "{errs}");
        let mut all = infra();
        all.extend(entries(
            "{ db.id(\"01a23790-0000-7000-8000-0000000000b4\") db.doc(\"x\") ghost() }\n",
        ));
        let errs = validate(&all).unwrap_err();
        assert!(errs.contains("undefined ident ghost"), "{errs}");

        // db.id keeps its shape check (at most one, exactly one string).
        let mut all = infra();
        all.extend(entries(concat!(
            "{ db.id(\"01a23790-0000-7000-8000-0000000000b5\") db.id(\"01a23790-0000-7000-8000-0000000000b6\") }\n",
        )));
        let errs = validate(&all).unwrap_err();
        assert!(errs.contains("two db.id items"), "{errs}");

        // Clause items compile-shape fine: an anonymous clause is the
        // `predicate` attr (the item compiler is head-agnostic, ADR-0109).
        let mut all = infra();
        all.extend(entries(concat!(
            "predicate(db.doc(\"a predicate\") db.schema(db.attr()))\n",
            "ok(db.doc(\"ok\") db.schema(predicate()))\n",
            "{\n",
            "    db.id(\"01a23790-0000-7000-8000-0000000000b7\")\n",
            "    [out]:: ok(out) end\n",
            "}\n",
        )));
        assert!(validate(&all).is_ok(), "{:?}", validate(&all));
    }

    #[test]
    fn collects_box_heads_inside_pairs() {
        // ADR-0005: box heads in pair keys and values are still ident
        // references — collect_box_heads recurses into both sides, so an
        // undefined head inside a pair is reported exactly like one anywhere
        // else (glossary lint behavior unchanged).
        let mut es = infra();
        es.extend(entries(concat!(
            "foo(db.doc(\"x\") db.shape({ghost() => 1, w => phantom()}))\n",
        )));
        let errs = validate(&es).unwrap_err();
        assert!(errs.contains("undefined ident ghost"), "{errs}");
        assert!(errs.contains("undefined ident phantom"), "{errs}");
    }

    #[test]
    fn namespace_rules_report_missing_prefix() {
        // Missing immediate parent namespace node.
        let es = entries("foo.bar(db.doc(\"x\"))\n");
        let diags = validate_diagnostics(&es);
        assert!(
            diags.iter().any(|d| d.rule == "namespace-exists"
                && d.message.contains("missing namespace prefix foo")),
            "{diags:?}"
        );
        // A plain ident entry for foo is not enough: the immediate parent
        // must carry db.schema(db.namespace()).
        let es = entries("foo(db.doc(\"f\"))\nfoo.bar(db.doc(\"x\"))\n");
        let diags = validate_diagnostics(&es);
        assert!(
            diags.iter().any(|d| d.rule == "namespace-exists"
                && d.message.contains("missing namespace prefix foo")),
            "{diags:?}"
        );
        // A namespace node satisfies the rule; only the immediate parent is
        // needed because the dotted parent carries the same marker.
        let es = entries(concat!(
            "foo(db.doc(\"f\") db.schema(db.namespace()))\n",
            "foo.bar(db.doc(\"x\"))\n",
        ));
        let diags = validate_diagnostics(&es);
        assert!(
            diags.iter().all(|d| d.rule != "namespace-exists"),
            "{diags:?}"
        );
    }

    #[test]
    fn glossary_lint() {
        if let Err(e) = lint_glossary() {
            panic!("glossary lint failed: {e}");
        }
    }

    #[test]
    fn code_fences_extraction() {
        let doc = "prose\n```\nfoo(db.doc(\"a\"))\n```\nmore\n```\nbar(db.doc(\"b\"))\n```\n";
        let fences = code_fences(doc).unwrap();
        assert_eq!(fences.len(), 2);
        assert_eq!(fences[0], "foo(db.doc(\"a\"))\n");
        assert_eq!(fences[1], "bar(db.doc(\"b\"))\n");
    }

    #[test]
    fn code_fences_unterminated() {
        let err = code_fences("```\nfoo(db.doc(\"a\"))\n").unwrap_err();
        assert!(err.contains("unterminated"), "{err}");
    }

    #[test]
    fn lint_doc_entries_fixture() {
        // hermetic: validate example fences against a minimal base entry set
        let base = infra();
        let doc = "text\n```\nint(db.doc(\"i again\") db.schema(value()))\n```\n";
        assert!(
            lint_doc_entries_with(&base, doc).is_ok(),
            "{:?}",
            lint_doc_entries_with(&base, doc)
        );
        // drift: an undefined ident inside an example fence is reported
        let bad = "text\n```\nint(db.doc(\"i again\") db.schema(ghost()))\n```\n";
        let errs = lint_doc_entries_with(&base, bad).unwrap_err();
        assert!(errs.contains("undefined ident ghost"), "{errs}");
    }
}
