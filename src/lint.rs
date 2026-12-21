//! The static `.mnt` lint (ADR-0238): a warning pass over a registry of named
//! rules, silenced only by `// lint:allow <rule>[,<rule>…]` comment directives
//! whose forward attachment (the formatter's trivia model) is their scope.
//!
//! Workshop boundaries: the validator owns *wrong* (errors, load-blocking);
//! the lint owns *unidiomatic* (warnings, deniable at the gate); the drift
//! tests stay repository documentation sync. The registry below is data so
//! `mentaculus lint --list` enumerates it and a directive naming an unknown
//! rule fires the `unknown-rule` meta-rule.

use crate::ast::{Ast, MapItem, Spanned};
use crate::diag::Diagnostic;
use crate::interp::lower;
use crate::interp::printer::Idents;
use crate::lexer::{Comment, Span, Tok, TokType, Trivia, lex};
use crate::validator::{Entry, parse_entries};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One registered lint rule: its frozen kebab-case name (directives embed
/// it) and a one-line human description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub name: &'static str,
    pub description: &'static str,
}

/// The rule registry (ADR-0238 decision 2). Names are frozen API.
pub const RULES: &[Rule] = &[
    Rule {
        name: "sort-order",
        description: "entries are sorted by ident within each vocabulary file",
    },
    Rule {
        name: "refs-block",
        description: "a // Refs: run precedes each vocabulary entry; referenced doc paths exist",
    },
    Rule {
        name: "doc-bare-string",
        description: "vocabulary db.doc values use the block form, not a bare string",
    },
    Rule {
        name: "splat-in-test",
        description: "splat-hoisted calls (@head(...)) never sit inside test.ok/test.fail arguments",
    },
    Rule {
        name: "splat-slot",
        description: "a splat-hoisted call's producer binds through its head slot (output-first, ADR-0117)",
    },
    Rule {
        name: "splat-idiom",
        description: "a bind-once/read-once output variable uses the splat idiom in splat-eligible positions (ADR-0117)",
    },
    Rule {
        name: "singleton-var",
        description: "a variable occurs only once in a clause (typo class; _-prefixed exempt)",
    },
    Rule {
        name: "unused-param",
        description: "a clause head parameter is never used in the clause body (_-prefixed exempt)",
    },
    Rule {
        name: "reserved-shadow",
        description: "an entry head or db.ident claim names the reserved vocabulary",
    },
    Rule {
        name: "unknown-rule",
        description: "a // lint:allow directive names a rule outside the registry",
    },
    Rule {
        name: "namespace-exists",
        description: "a dotted entry's immediate parent is a namespace node (db.schema(db.namespace()))",
    },
];

/// All registered rules, in registry order.
pub fn rules() -> &'static [Rule] {
    RULES
}

/// Whether `name` is a registered lint rule.
pub fn is_rule(name: &str) -> bool {
    RULES.iter().any(|r| r.name == name)
}

/// One `// lint:allow` directive occurrence and its forward-attachment scope.
#[derive(Debug, Clone)]
struct Directive {
    allowed: Vec<String>,
    scope: Option<Span>,
}

/// A comment with its formatter-model attachment target (the byte offset of
/// the token it is attached to; `None` at EOF).
#[derive(Debug, Clone)]
struct AttachedComment {
    comment: Comment,
    target: Option<usize>,
}

fn count_newlines(s: &str) -> usize {
    s.bytes().filter(|&b| b == b'\n').count()
}

/// Compute comment attachment using the formatter's model (ADR-0235 decision
/// 2): comments in a gap attach forward to the next token; a comment starting
/// on the same line as the preceding token attaches backward to it (the
/// trailing exception). The target is the token's start byte offset, which
/// the directive scope maps to its enclosing entry or attr.
fn attached_comments(src: &str, toks: &[Tok]) -> Vec<AttachedComment> {
    let mut tokens: Vec<&Tok> = Vec::new();
    let mut gaps: Vec<Trivia> = Vec::new();
    let mut pending = Trivia::default();
    for t in toks {
        if t.ty == TokType::Separator {
            pending.comments.extend(t.trivia.comments.clone());
            pending.newlines += t.trivia.newlines;
            pending.commas += t.trivia.commas;
        } else {
            gaps.push(std::mem::take(&mut pending));
            tokens.push(t);
        }
    }
    gaps.push(pending);
    let n = tokens.len();
    let mut out = Vec::new();
    for (gi, trivia) in gaps.iter().enumerate() {
        let comments = &trivia.comments;
        if comments.is_empty() {
            continue;
        }
        let prev = gi.checked_sub(1).map(|i| tokens[i]);
        let next = tokens.get(gi).copied();
        let mut ci = 0usize;
        if let Some(prev) = prev {
            let c0 = &comments[0];
            if count_newlines(&src[prev.span.end..c0.span.start]) == 0 {
                out.push(AttachedComment {
                    comment: c0.clone(),
                    target: Some(prev.span.start),
                });
                ci = 1;
            }
        }
        for c in &comments[ci..] {
            out.push(AttachedComment {
                comment: c.clone(),
                target: next.map(|t| t.span.start),
            });
        }
    }
    let _ = n;
    out
}

/// Parse one comment as a `// lint:allow ...` directive, returning the named
/// rules (or `None` when the comment is not a directive).
fn parse_directive_text(text: &str) -> Option<Vec<String>> {
    let rest = text.strip_prefix("//")?.trim_start();
    let after = rest.strip_prefix("lint:allow")?;
    if !after.is_empty() && !after.starts_with(char::is_whitespace) {
        return None;
    }
    let body = after.trim();
    if body.is_empty() {
        return Some(Vec::new());
    }
    Some(
        body.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    )
}

/// The forward-attachment scope of a comment attached to `target`: the whole
/// entry when attached to the entry's first token, or the enclosing attr item
/// when attached inside one (ADR-0238 decision 4).
fn attachment_scope(entries: &[Entry], target: usize) -> Option<Span> {
    let entry = entries
        .iter()
        .find(|e| e.span.start <= target && target < e.span.end)?;
    if target == entry.span.start {
        return Some(entry.span);
    }
    for item in &entry.items {
        if item.span.start <= target && target < item.span.end {
            // A directive before an attr attaches to the attr's first token;
            // directives deeper inside the attr still scope to the enclosing
            // attr (the only attr-level granularity the ADR defines).
            return Some(item.span);
        }
    }
    Some(entry.span)
}

fn collect_directives(
    entries: &[Entry],
    attached: &[AttachedComment],
) -> (Vec<Directive>, Vec<Diagnostic>) {
    let mut directives = Vec::new();
    let mut diagnostics = Vec::new();
    for a in attached {
        let Some(names) = parse_directive_text(&a.comment.text) else {
            continue;
        };
        if names.is_empty() {
            diagnostics.push(Diagnostic::warning(
                a.comment.span,
                "unknown-rule",
                "// lint:allow directive names no rule",
            ));
            continue;
        }
        for name in &names {
            if !is_rule(name) {
                diagnostics.push(Diagnostic::warning(
                    a.comment.span,
                    "unknown-rule",
                    format!("unknown lint rule {name:?} in // lint:allow directive"),
                ));
            }
        }
        directives.push(Directive {
            allowed: names,
            scope: a.target.and_then(|off| attachment_scope(entries, off)),
        });
    }
    (directives, diagnostics)
}

fn span_contains(scope: Span, inner: Span) -> bool {
    let inner_start = inner.start.min(inner.end);
    let inner_end = inner.start.max(inner.end);
    scope.start <= inner_start && inner_end <= scope.end
}

fn head_span(entry: &Entry) -> Span {
    if let Some(head) = &entry.head {
        Span {
            start: entry.span.start,
            end: entry.span.start + head.len(),
        }
    } else {
        entry.span
    }
}

fn is_vocabulary_path(path: &Path) -> bool {
    // demo.mnt is application data, not vocabulary; the stdlib files (and
    // arbitrary `.mnt` sources linted standalone) are vocabulary.
    path.file_name().and_then(|n| n.to_str()) != Some("demo.mnt")
}

fn check_sort_order(entries: &[Entry], out: &mut Vec<Diagnostic>) {
    let mut prev: Option<&str> = None;
    for entry in entries {
        let Some(name) = entry.head.as_deref() else {
            continue;
        };
        if let Some(prev_name) = prev
            && name < prev_name
        {
            out.push(Diagnostic::warning(
                head_span(entry),
                "sort-order",
                format!("entry {name}() is out of sort order (comes after {prev_name}())"),
            ));
        }
        prev = Some(name);
    }
}

/// Extract path-like `.md` references from one Refs comment line.
fn ref_path_tokens(text: &str) -> Vec<(&str, usize)> {
    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i] as char;
        let token_char = c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-');
        if !token_char {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() {
            let c = bytes[i] as char;
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-') {
                i += 1;
            } else {
                break;
            }
        }
        let tok = &text[start..i];
        if tok.ends_with(".md") {
            tokens.push((tok, start));
        }
    }
    tokens
}

fn candidate_ref_paths(token: &str) -> Vec<String> {
    if let Some(rest) = token.strip_prefix("adr/") {
        vec![format!("docs/adr/{rest}")]
    } else if let Some(rest) = token.strip_prefix("adr-") {
        // The corpus's `adr-0201-....md` shorthand names the ADR file.
        vec![format!("docs/adr/{rest}")]
    } else if token.starts_with("docs/") {
        vec![token.to_string()]
    } else {
        vec![format!("docs/{token}")]
    }
}

fn ref_exists(token: &str, roots: &[PathBuf]) -> bool {
    candidate_ref_paths(token)
        .iter()
        .any(|rel| roots.iter().any(|root| root.join(rel).is_file()))
}

fn resolution_roots(path: &Path) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR"))];
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let dir = abs.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut cur = dir.as_path();
    loop {
        if !roots.iter().any(|r| r == cur) {
            roots.push(cur.to_path_buf());
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    roots
}

fn check_refs_block(
    entries: &[Entry],
    attached: &[AttachedComment],
    path: &Path,
    out: &mut Vec<Diagnostic>,
) {
    let roots = resolution_roots(path);
    for entry in entries {
        let Some(name) = entry.head.as_deref() else {
            continue;
        };
        let run: Vec<&Comment> = attached
            .iter()
            .filter(|a| a.target == Some(entry.span.start))
            .map(|a| &a.comment)
            .collect();
        let has_refs = run.iter().any(|c| {
            c.text
                .strip_prefix("//")
                .is_some_and(|r| r.trim_start().starts_with("Refs:"))
        });
        if !has_refs {
            out.push(Diagnostic::warning(
                head_span(entry),
                "refs-block",
                format!("entry {name}() has no // Refs: run above it"),
            ));
            continue;
        }
        let mut in_refs = false;
        for c in run {
            let after_slashes = c.text.strip_prefix("//").unwrap_or(&c.text);
            let trimmed = after_slashes.trim_start();
            if trimmed.starts_with("Refs:") {
                in_refs = true;
            } else if in_refs && after_slashes.starts_with("   ") {
                // continuation line of the Refs run
            } else {
                in_refs = false;
            }
            if !in_refs {
                continue;
            }
            let text = after_slashes;
            for (tok, offset) in ref_path_tokens(text) {
                if !ref_exists(tok, &roots) {
                    let token_start = c
                        .text
                        .strip_prefix("//")
                        .and_then(|rest| rest.find(tok))
                        .map(|i| c.span.start + 2 + i)
                        .unwrap_or(c.span.start);
                    let _ = offset;
                    out.push(Diagnostic::warning(
                        Span {
                            start: token_start,
                            end: token_start + tok.len(),
                        },
                        "refs-block",
                        format!("referenced path {tok:?} does not exist on disk"),
                    ));
                }
            }
        }
    }
}

fn check_doc_bare_string(entries: &[Entry], out: &mut Vec<Diagnostic>) {
    for entry in entries {
        let Some(name) = entry.head.as_deref() else {
            continue;
        };
        for item in &entry.items {
            if let Ast::Box { head, items } = &item.node
                && head == "db.doc"
                && items.len() == 1
                && matches!(items[0].node, Ast::Str(_))
            {
                out.push(Diagnostic::warning(
                    item.span,
                    "doc-bare-string",
                    format!(
                        "entry {name}'s db.doc is a bare string; use the block form (text.para([...]))"
                    ),
                ));
            }
        }
    }
}

fn walk_ast<'a>(ast: &'a Spanned<Ast>, f: &mut impl FnMut(&'a Spanned<Ast>)) {
    f(ast);
    match &ast.node {
        Ast::List(items) => {
            for i in items {
                walk_ast(i, f);
            }
        }
        Ast::Map(items) => {
            for i in items {
                match &i.node {
                    MapItem::Bare(e) => walk_ast(e, f),
                    MapItem::Pair { key, value } => {
                        walk_ast(key, f);
                        walk_ast(value, f);
                    }
                }
            }
        }
        Ast::Box { items, .. } => {
            for i in items {
                walk_ast(i, f);
            }
        }
        Ast::ListClause(params, body) => {
            for i in params.iter().chain(body.iter()) {
                walk_ast(i, f);
            }
        }
        Ast::BoxClause(_, params, body) => {
            for i in params.iter().chain(body.iter()) {
                walk_ast(i, f);
            }
        }
        Ast::VarClause(_, body) => {
            for i in body {
                walk_ast(i, f);
            }
        }
        Ast::BinaryOp { lhs, rhs, .. } => {
            walk_ast(lhs, f);
            walk_ast(rhs, f);
        }
        Ast::PrefixOp { operand, .. } => walk_ast(operand, f),
        Ast::ListComp {
            binding,
            predicates,
        }
        | Ast::SetComp {
            binding,
            predicates,
        } => {
            walk_ast(binding, f);
            for p in predicates {
                walk_ast(p, f);
            }
        }
        Ast::MapComp {
            key,
            value,
            predicates,
        } => {
            walk_ast(key, f);
            walk_ast(value, f);
            for p in predicates {
                walk_ast(p, f);
            }
        }
        Ast::TryAnd { blocks } => {
            for b in blocks {
                for i in b {
                    walk_ast(i, f);
                }
            }
        }
        Ast::TryThenElse {
            try_block,
            then_block,
            else_block,
        } => {
            for i in try_block.iter().chain(then_block.iter()) {
                walk_ast(i, f);
            }
            if let Some(else_block) = else_block {
                for i in else_block {
                    walk_ast(i, f);
                }
            }
        }
        _ => {}
    }
}

fn collect_splats<'a>(ast: &'a Spanned<Ast>, out: &mut Vec<Span>) {
    walk_ast(ast, &mut |node| {
        if let Ast::PrefixOp { op, .. } = &node.node
            && op == "@"
        {
            out.push(node.span);
        }
    });
}

fn check_splat_in_test(entries: &[Entry], out: &mut Vec<Diagnostic>) {
    for entry in entries {
        for item in &entry.items {
            walk_ast(item, &mut |node| {
                if let Ast::Box { head, items } = &node.node
                    && (head == "test.ok" || head == "test.fail")
                {
                    for arg in items {
                        let mut splats = Vec::new();
                        collect_splats(arg, &mut splats);
                        for span in splats {
                            out.push(Diagnostic::warning(
                                span,
                                "splat-in-test",
                                format!(
                                    "splat-hoisted call inside {head}() argument (ADR-0117 forbids splats inside test.ok/test.fail)"
                                ),
                            ));
                        }
                    }
                }
            });
        }
    }
}

fn check_splat_slot(entries: &[Entry], out: &mut Vec<Diagnostic>) {
    for entry in entries {
        for item in &entry.items {
            walk_ast(item, &mut |node| {
                if let Ast::PrefixOp { op, operand } = &node.node
                    && op == "@"
                    && let Ast::Box { head, .. } = &operand.node
                    && crate::interp::builtins::is_splat_denied_head(head)
                {
                    out.push(Diagnostic::warning(
                        node.span,
                        "splat-slot",
                        format!(
                            "splat @{head}(...) does not bind through {head}'s head slot (ADR-0117: splat only output-first producers)"
                        ),
                    ));
                }
            });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplatReadPlace {
    Allowed,
    Exempt,
}

#[derive(Debug, Clone)]
struct SplatReadMeta {
    place: SplatReadPlace,
    cmp_sibling: Option<String>,
    unify_other_head: Option<String>,
}

impl SplatReadMeta {
    fn allowed() -> Self {
        Self {
            place: SplatReadPlace::Allowed,
            cmp_sibling: None,
            unify_other_head: None,
        }
    }

    fn exempt() -> Self {
        Self {
            place: SplatReadPlace::Exempt,
            cmp_sibling: None,
            unify_other_head: None,
        }
    }
}

#[derive(Debug, Clone)]
enum SplatOccKind {
    Head,
    Bind { call_head: String },
    Read(SplatReadMeta),
    PatternBind,
}

#[derive(Debug, Clone)]
struct SplatOcc {
    span: Span,
    order: usize,
    item_id: usize,
    path: Vec<usize>,
    kind: SplatOccKind,
}

#[derive(Debug, Default)]
struct SplatIdiomClause {
    occs: HashMap<String, Vec<SplatOcc>>,
    bound: HashSet<String>,
    order: usize,
    item_id: usize,
    branch_id: usize,
}

fn is_splat_underscore(name: &str) -> bool {
    name == "_" || name.starts_with('_')
}

fn is_comparison_op(op: &str) -> bool {
    matches!(op, "=" | "==" | "!=" | "<" | ">" | "<=" | ">=")
}

fn is_nonproducer_call_head(head: &str) -> bool {
    matches!(
        head,
        "=" | "=="
            | "!="
            | "<"
            | ">"
            | "<="
            | ">="
            | "test.ok"
            | "test.fail"
            | "test.eq"
            | "catch"
            | "provide"
    )
}

impl SplatIdiomClause {
    fn record(
        &mut self,
        name: &str,
        span: Span,
        kind: SplatOccKind,
        item_id: usize,
        path: &[usize],
    ) {
        if is_splat_underscore(name) {
            return;
        }
        self.order += 1;
        let occ = SplatOcc {
            span,
            order: self.order,
            item_id,
            path: path.to_vec(),
            kind,
        };
        self.occs.entry(name.to_string()).or_default().push(occ);
    }

    fn mark_bound(&mut self, name: &str) {
        if !is_splat_underscore(name) {
            self.bound.insert(name.to_string());
        }
    }

    fn record_outer_captures(&mut self, e: &Spanned<Ast>, item_id: usize, path: &[usize]) {
        match &e.node {
            Ast::Ident(name) => {
                if self.bound.contains(name) {
                    self.record(
                        name,
                        e.span,
                        SplatOccKind::Read(SplatReadMeta::exempt()),
                        item_id,
                        path,
                    );
                }
            }
            Ast::List(items) => {
                for i in items {
                    self.record_outer_captures(i, item_id, path);
                }
            }
            Ast::Map(items) => {
                for i in items {
                    match &i.node {
                        MapItem::Bare(k) => self.record_outer_captures(k, item_id, path),
                        MapItem::Pair { key, value } => {
                            self.record_outer_captures(key, item_id, path);
                            self.record_outer_captures(value, item_id, path);
                        }
                    }
                }
            }
            Ast::Box { items, .. } => {
                for i in items {
                    self.record_outer_captures(i, item_id, path);
                }
            }
            Ast::ListClause(params, body) => {
                for p in params.iter().chain(body.iter()) {
                    self.record_outer_captures(p, item_id, path);
                }
            }
            Ast::BoxClause(_, params, body) => {
                for p in params.iter().chain(body.iter()) {
                    self.record_outer_captures(p, item_id, path);
                }
            }
            Ast::VarClause(_, body) => {
                for p in body {
                    self.record_outer_captures(p, item_id, path);
                }
            }
            Ast::BinaryOp { lhs, rhs, .. } => {
                self.record_outer_captures(lhs, item_id, path);
                self.record_outer_captures(rhs, item_id, path);
            }
            Ast::PrefixOp { operand, .. } => {
                self.record_outer_captures(operand, item_id, path);
            }
            Ast::ListComp {
                binding,
                predicates,
            }
            | Ast::SetComp {
                binding,
                predicates,
            } => {
                self.record_outer_captures(binding, item_id, path);
                for p in predicates {
                    self.record_outer_captures(p, item_id, path);
                }
            }
            Ast::MapComp {
                key,
                value,
                predicates,
            } => {
                self.record_outer_captures(key, item_id, path);
                self.record_outer_captures(value, item_id, path);
                for p in predicates {
                    self.record_outer_captures(p, item_id, path);
                }
            }
            Ast::TryAnd { blocks } => {
                for b in blocks {
                    for i in b {
                        self.record_outer_captures(i, item_id, path);
                    }
                }
            }
            Ast::TryThenElse {
                try_block,
                then_block,
                else_block,
            } => {
                for i in try_block.iter().chain(then_block.iter()) {
                    self.record_outer_captures(i, item_id, path);
                }
                if let Some(else_block) = else_block {
                    for i in else_block {
                        self.record_outer_captures(i, item_id, path);
                    }
                }
            }
            _ => {}
        }
    }

    fn remember_anonymous_clause(
        &mut self,
        params: &[Spanned<Ast>],
        body: &[Spanned<Ast>],
        item_id: usize,
        path: &[usize],
    ) {
        for p in params.iter().chain(body.iter()) {
            self.record_outer_captures(p, item_id, path);
        }
    }

    fn visit_head_param(
        &mut self,
        e: &Spanned<Ast>,
        item_id: usize,
        path: &[usize],
        out: &mut Vec<Diagnostic>,
    ) {
        match &e.node {
            Ast::Ident(name) => {
                self.record(name, e.span, SplatOccKind::Head, item_id, path);
                self.mark_bound(name);
            }
            Ast::List(items) => {
                for i in items {
                    self.visit_head_param(i, item_id, path, out);
                }
            }
            Ast::Map(items) => {
                for i in items {
                    match &i.node {
                        MapItem::Bare(k) => self.visit_head_param(k, item_id, path, out),
                        MapItem::Pair { key, value } => {
                            self.visit_head_param(key.as_ref(), item_id, path, out);
                            self.visit_head_param(value.as_ref(), item_id, path, out);
                        }
                    }
                }
            }
            Ast::Box { items, .. } => {
                for i in items {
                    self.visit_head_param(i, item_id, path, out);
                }
            }
            Ast::ListClause(params, body) => {
                self.remember_anonymous_clause(params, body, item_id, path);
                analyze_splat_clause(params, body, out);
            }
            Ast::BoxClause(_, params, body) => analyze_splat_clause(params, body, out),
            Ast::VarClause(_, body) => analyze_splat_clause(&[], body, out),
            Ast::BinaryOp { lhs, rhs, .. } => {
                self.visit_head_param(lhs, item_id, path, out);
                self.visit_head_param(rhs, item_id, path, out);
            }
            Ast::PrefixOp { operand, .. } => {
                self.visit_head_param(operand, item_id, path, out);
            }
            Ast::ListComp {
                binding,
                predicates,
            }
            | Ast::SetComp {
                binding,
                predicates,
            } => {
                self.visit_head_param(binding, item_id, path, out);
                let params = std::slice::from_ref(binding.as_ref());
                self.remember_anonymous_clause(params, predicates, item_id, path);
                analyze_splat_clause(params, predicates, out);
            }
            Ast::MapComp {
                key,
                value,
                predicates,
            } => {
                self.visit_head_param(key, item_id, path, out);
                self.visit_head_param(value, item_id, path, out);
                let params = [key.as_ref().clone(), value.as_ref().clone()];
                self.remember_anonymous_clause(&params, predicates, item_id, path);
                analyze_splat_clause(&params, predicates, out);
            }
            Ast::TryAnd { blocks } => {
                for b in blocks {
                    for i in b {
                        self.visit_head_param(i, item_id, path, out);
                    }
                }
            }
            Ast::TryThenElse {
                try_block,
                then_block,
                else_block,
            } => {
                for i in try_block.iter().chain(then_block.iter()) {
                    self.visit_head_param(i, item_id, path, out);
                }
                if let Some(else_block) = else_block {
                    for i in else_block {
                        self.visit_head_param(i, item_id, path, out);
                    }
                }
            }
            _ => {}
        }
    }

    fn process_sequence(
        &mut self,
        items: &[Spanned<Ast>],
        path: &[usize],
        out: &mut Vec<Diagnostic>,
    ) {
        for item in items {
            self.item_id += 1;
            let id = self.item_id;
            self.process_goal_item(item, id, path, out);
        }
    }

    fn next_branch(&mut self) -> usize {
        self.branch_id += 1;
        self.branch_id
    }

    fn process_goal_item(
        &mut self,
        item: &Spanned<Ast>,
        item_id: usize,
        path: &[usize],
        out: &mut Vec<Diagnostic>,
    ) {
        match &item.node {
            Ast::TryAnd { blocks } => {
                for block in blocks {
                    let seg = self.next_branch();
                    let mut p = path.to_vec();
                    p.push(seg);
                    self.process_sequence(block, &p, out);
                }
            }
            Ast::TryThenElse {
                try_block,
                then_block,
                else_block,
            } => {
                let t = self.next_branch();
                let mut tp = path.to_vec();
                tp.push(t);
                self.process_sequence(try_block, &tp, out);
                let th = self.next_branch();
                let mut thp = path.to_vec();
                thp.push(th);
                self.process_sequence(then_block, &thp, out);
                if let Some(else_block) = else_block {
                    let e = self.next_branch();
                    let mut ep = path.to_vec();
                    ep.push(e);
                    self.process_sequence(else_block, &ep, out);
                }
            }
            Ast::Box { head, items } if head == "catch" || head == "provide" => {
                if let Some(handler) = items.first() {
                    match &handler.node {
                        Ast::BoxClause(_, params, body) => {
                            self.remember_anonymous_clause(params, body, item_id, path);
                            analyze_splat_clause(params, body, out);
                        }
                        Ast::ListClause(params, body) => {
                            self.remember_anonymous_clause(params, body, item_id, path);
                            analyze_splat_clause(params, body, out);
                        }
                        Ast::VarClause(_, body) => {
                            self.remember_anonymous_clause(&[], body, item_id, path);
                            analyze_splat_clause(&[], body, out);
                        }
                        _ => {}
                    }
                }
                if let Some(Ast::List(body_items)) = items.get(1).map(|i| &i.node) {
                    let seg = self.next_branch();
                    let mut p = path.to_vec();
                    p.push(seg);
                    self.process_sequence(body_items, &p, out);
                }
            }
            Ast::BoxClause(_, params, body) => {
                analyze_splat_clause(params, body, out);
            }
            Ast::ListClause(params, body) => {
                self.remember_anonymous_clause(params, body, item_id, path);
                analyze_splat_clause(params, body, out);
            }
            Ast::VarClause(_, body) => {
                analyze_splat_clause(&[], body, out);
            }
            Ast::Box { head, items } => {
                if head == "test.ok" || head == "test.fail" {
                    for arg in items {
                        self.visit_expr_with_meta(
                            arg,
                            item_id,
                            path,
                            true,
                            false,
                            SplatReadMeta::exempt(),
                            out,
                        );
                    }
                    return;
                }
                if head == "test.eq" && items.len() == 2 {
                    let lhs_sib = match &items[1].node {
                        Ast::Ident(n) => Some(n.clone()),
                        _ => None,
                    };
                    let rhs_sib = match &items[0].node {
                        Ast::Ident(n) => Some(n.clone()),
                        _ => None,
                    };
                    let lhs_unify = match &items[1].node {
                        Ast::Box { head, .. } if head == "ok" || head == "fail" => {
                            Some(head.clone())
                        }
                        _ => None,
                    };
                    let rhs_unify = match &items[0].node {
                        Ast::Box { head, .. } if head == "ok" || head == "fail" => {
                            Some(head.clone())
                        }
                        _ => None,
                    };
                    let mut lm = SplatReadMeta::allowed();
                    lm.cmp_sibling = lhs_sib;
                    lm.unify_other_head = lhs_unify;
                    let mut rm = SplatReadMeta::allowed();
                    rm.cmp_sibling = rhs_sib;
                    rm.unify_other_head = rhs_unify;
                    self.visit_pattern_with_meta(&items[0], item_id, path, false, lm, out);
                    self.visit_pattern_with_meta(&items[1], item_id, path, false, rm, out);
                    return;
                }
                let producer = !is_nonproducer_call_head(head)
                    && !crate::interp::builtins::is_splat_denied_head(head);
                if let Some(first) = items.first() {
                    if producer {
                        if let Ast::Ident(name) = &first.node
                            && !is_splat_underscore(name)
                        {
                            if self.bound.contains(name) {
                                self.record(
                                    name,
                                    first.span,
                                    SplatOccKind::Read(SplatReadMeta::allowed()),
                                    item_id,
                                    path,
                                );
                            } else {
                                self.record(
                                    name,
                                    first.span,
                                    SplatOccKind::Bind {
                                        call_head: head.clone(),
                                    },
                                    item_id,
                                    path,
                                );
                                self.mark_bound(name);
                            }
                        } else {
                            self.visit_pattern_with_meta(
                                first,
                                item_id,
                                path,
                                false,
                                SplatReadMeta::allowed(),
                                out,
                            );
                        }
                    } else if is_comparison_op(head) {
                        self.visit_pattern_with_meta(
                            first,
                            item_id,
                            path,
                            false,
                            SplatReadMeta::allowed(),
                            out,
                        );
                    } else {
                        self.visit_expr_with_meta(
                            first,
                            item_id,
                            path,
                            false,
                            false,
                            SplatReadMeta::allowed(),
                            out,
                        );
                    }
                }
                for arg in items.iter().skip(1) {
                    self.visit_expr_with_meta(
                        arg,
                        item_id,
                        path,
                        false,
                        false,
                        SplatReadMeta::allowed(),
                        out,
                    );
                }
            }
            Ast::BinaryOp { op, lhs, rhs } if is_comparison_op(op) => {
                let lhs_sib = match &rhs.node {
                    Ast::Ident(n) => Some(n.clone()),
                    _ => None,
                };
                let rhs_sib = match &lhs.node {
                    Ast::Ident(n) => Some(n.clone()),
                    _ => None,
                };
                let lhs_unify = if op == "=" {
                    match &rhs.node {
                        Ast::Box { head, .. } if head == "ok" || head == "fail" => {
                            Some(head.clone())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let rhs_unify = if op == "=" {
                    match &lhs.node {
                        Ast::Box { head, .. } if head == "ok" || head == "fail" => {
                            Some(head.clone())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let mut lm = SplatReadMeta::allowed();
                lm.cmp_sibling = lhs_sib;
                lm.unify_other_head = lhs_unify;
                let mut rm = SplatReadMeta::allowed();
                rm.cmp_sibling = rhs_sib;
                rm.unify_other_head = rhs_unify;
                if op == "=" {
                    self.visit_pattern_with_meta(lhs, item_id, path, false, lm, out);
                    self.visit_pattern_with_meta(rhs, item_id, path, false, rm, out);
                } else {
                    self.visit_expr_with_meta(lhs, item_id, path, false, false, lm, out);
                    self.visit_expr_with_meta(rhs, item_id, path, false, false, rm, out);
                }
            }
            Ast::BinaryOp { lhs, rhs, .. } => {
                self.visit_expr_with_meta(
                    lhs,
                    item_id,
                    path,
                    false,
                    false,
                    SplatReadMeta::allowed(),
                    out,
                );
                self.visit_expr_with_meta(
                    rhs,
                    item_id,
                    path,
                    false,
                    false,
                    SplatReadMeta::allowed(),
                    out,
                );
            }
            Ast::PrefixOp { op, operand } if op == "@" => {
                self.visit_expr_with_meta(
                    operand,
                    item_id,
                    path,
                    false,
                    false,
                    SplatReadMeta::allowed(),
                    out,
                );
            }
            Ast::PrefixOp { operand, .. } => {
                self.visit_expr_with_meta(
                    operand,
                    item_id,
                    path,
                    false,
                    false,
                    SplatReadMeta::allowed(),
                    out,
                );
            }
            Ast::ListComp {
                binding,
                predicates,
            }
            | Ast::SetComp {
                binding,
                predicates,
            } => {
                let params = std::slice::from_ref(binding.as_ref());
                self.remember_anonymous_clause(params, predicates, item_id, path);
                analyze_splat_clause(params, predicates, out);
            }
            Ast::MapComp {
                key,
                value,
                predicates,
            } => {
                let params = [key.as_ref().clone(), value.as_ref().clone()];
                self.remember_anonymous_clause(&params, predicates, item_id, path);
                analyze_splat_clause(&params, predicates, out);
            }
            Ast::Ident(name) => {
                self.record(
                    name,
                    item.span,
                    SplatOccKind::Read(SplatReadMeta::exempt()),
                    item_id,
                    path,
                );
            }
            _ => {
                self.visit_expr_with_meta(
                    item,
                    item_id,
                    path,
                    false,
                    false,
                    SplatReadMeta::allowed(),
                    out,
                );
            }
        }
    }

    fn visit_expr_with_meta(
        &mut self,
        e: &Spanned<Ast>,
        item_id: usize,
        path: &[usize],
        in_assertion: bool,
        direct_exempt: bool,
        meta: SplatReadMeta,
        out: &mut Vec<Diagnostic>,
    ) {
        let effective = if in_assertion || direct_exempt {
            SplatReadMeta {
                place: SplatReadPlace::Exempt,
                ..meta
            }
        } else {
            meta
        };
        match &e.node {
            Ast::Ident(name) => {
                self.record(name, e.span, SplatOccKind::Read(effective), item_id, path);
            }
            Ast::List(items) => {
                for i in items {
                    self.visit_expr_with_meta(
                        i,
                        item_id,
                        path,
                        in_assertion,
                        false,
                        SplatReadMeta::allowed(),
                        out,
                    );
                }
            }
            Ast::Map(items) => {
                for i in items {
                    match &i.node {
                        MapItem::Bare(k) => self.visit_expr_with_meta(
                            k,
                            item_id,
                            path,
                            in_assertion,
                            false,
                            SplatReadMeta::allowed(),
                            out,
                        ),
                        MapItem::Pair { key, value } => {
                            self.visit_expr_with_meta(
                                key,
                                item_id,
                                path,
                                in_assertion,
                                false,
                                SplatReadMeta::allowed(),
                                out,
                            );
                            self.visit_expr_with_meta(
                                value,
                                item_id,
                                path,
                                in_assertion,
                                false,
                                SplatReadMeta::allowed(),
                                out,
                            );
                        }
                    }
                }
            }
            Ast::Box { items, .. } => {
                for i in items {
                    self.visit_expr_with_meta(
                        i,
                        item_id,
                        path,
                        in_assertion,
                        true,
                        SplatReadMeta::allowed(),
                        out,
                    );
                }
            }
            Ast::ListClause(params, body) => {
                self.remember_anonymous_clause(params, body, item_id, path);
                analyze_splat_clause(params, body, out);
            }
            Ast::BoxClause(_, params, body) => analyze_splat_clause(params, body, out),
            Ast::VarClause(_, body) => analyze_splat_clause(&[], body, out),
            Ast::BinaryOp { op, lhs, rhs } => {
                let lhs_sib = if is_comparison_op(op) {
                    match &rhs.node {
                        Ast::Ident(n) => Some(n.clone()),
                        _ => None,
                    }
                } else {
                    None
                };
                let rhs_sib = if is_comparison_op(op) {
                    match &lhs.node {
                        Ast::Ident(n) => Some(n.clone()),
                        _ => None,
                    }
                } else {
                    None
                };
                let lhs_unify = if op == "=" {
                    match &rhs.node {
                        Ast::Box { head, .. } if head == "ok" || head == "fail" => {
                            Some(head.clone())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let rhs_unify = if op == "=" {
                    match &lhs.node {
                        Ast::Box { head, .. } if head == "ok" || head == "fail" => {
                            Some(head.clone())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let mut lm = SplatReadMeta::allowed();
                lm.cmp_sibling = lhs_sib;
                lm.unify_other_head = lhs_unify;
                let mut rm = SplatReadMeta::allowed();
                rm.cmp_sibling = rhs_sib;
                rm.unify_other_head = rhs_unify;
                self.visit_expr_with_meta(lhs, item_id, path, in_assertion, false, lm, out);
                self.visit_expr_with_meta(rhs, item_id, path, in_assertion, false, rm, out);
            }
            Ast::PrefixOp { op, operand } => {
                if op == "@"
                    && let Ast::Box { items, .. } = &operand.node
                {
                    for i in items {
                        self.visit_expr_with_meta(
                            i,
                            item_id,
                            path,
                            in_assertion,
                            false,
                            SplatReadMeta::allowed(),
                            out,
                        );
                    }
                } else {
                    self.visit_expr_with_meta(
                        operand,
                        item_id,
                        path,
                        in_assertion,
                        false,
                        SplatReadMeta::allowed(),
                        out,
                    );
                }
            }
            Ast::ListComp {
                binding,
                predicates,
            }
            | Ast::SetComp {
                binding,
                predicates,
            } => {
                let params = std::slice::from_ref(binding.as_ref());
                self.remember_anonymous_clause(params, predicates, item_id, path);
                analyze_splat_clause(params, predicates, out);
            }
            Ast::MapComp {
                key,
                value,
                predicates,
            } => {
                let params = [key.as_ref().clone(), value.as_ref().clone()];
                self.remember_anonymous_clause(&params, predicates, item_id, path);
                analyze_splat_clause(&params, predicates, out);
            }
            Ast::TryAnd { blocks } => {
                for block in blocks {
                    let seg = self.next_branch();
                    let mut p = path.to_vec();
                    p.push(seg);
                    self.process_sequence(block, &p, out);
                }
            }
            Ast::TryThenElse {
                try_block,
                then_block,
                else_block,
            } => {
                let t = self.next_branch();
                let mut tp = path.to_vec();
                tp.push(t);
                self.process_sequence(try_block, &tp, out);
                let th = self.next_branch();
                let mut thp = path.to_vec();
                thp.push(th);
                self.process_sequence(then_block, &thp, out);
                if let Some(else_block) = else_block {
                    let e = self.next_branch();
                    let mut ep = path.to_vec();
                    ep.push(e);
                    self.process_sequence(else_block, &ep, out);
                }
            }
            _ => {}
        }
    }

    fn visit_pattern_with_meta(
        &mut self,
        e: &Spanned<Ast>,
        item_id: usize,
        path: &[usize],
        direct_exempt: bool,
        meta: SplatReadMeta,
        out: &mut Vec<Diagnostic>,
    ) {
        let effective = if direct_exempt {
            SplatReadMeta {
                place: SplatReadPlace::Exempt,
                ..meta
            }
        } else {
            meta
        };
        match &e.node {
            Ast::Ident(name) => {
                if is_splat_underscore(name) {
                    return;
                }
                if self.bound.contains(name) {
                    self.record(name, e.span, SplatOccKind::Read(effective), item_id, path);
                } else {
                    self.record(name, e.span, SplatOccKind::PatternBind, item_id, path);
                    self.mark_bound(name);
                }
            }
            Ast::List(items) => {
                for i in items {
                    self.visit_pattern_with_meta(
                        i,
                        item_id,
                        path,
                        false,
                        SplatReadMeta::allowed(),
                        out,
                    );
                }
            }
            Ast::Map(items) => {
                for i in items {
                    match &i.node {
                        MapItem::Bare(k) => self.visit_pattern_with_meta(
                            k,
                            item_id,
                            path,
                            false,
                            SplatReadMeta::allowed(),
                            out,
                        ),
                        MapItem::Pair { key, value } => {
                            self.visit_pattern_with_meta(
                                key,
                                item_id,
                                path,
                                false,
                                SplatReadMeta::allowed(),
                                out,
                            );
                            self.visit_pattern_with_meta(
                                value,
                                item_id,
                                path,
                                false,
                                SplatReadMeta::allowed(),
                                out,
                            );
                        }
                    }
                }
            }
            Ast::Box { items, .. } => {
                for i in items {
                    self.visit_pattern_with_meta(
                        i,
                        item_id,
                        path,
                        true,
                        SplatReadMeta::allowed(),
                        out,
                    );
                }
            }
            Ast::ListClause(params, body) => {
                self.remember_anonymous_clause(params, body, item_id, path);
                analyze_splat_clause(params, body, out);
            }
            Ast::BoxClause(_, params, body) => analyze_splat_clause(params, body, out),
            Ast::VarClause(_, body) => analyze_splat_clause(&[], body, out),
            Ast::BinaryOp { lhs, rhs, .. } => {
                self.visit_pattern_with_meta(
                    lhs,
                    item_id,
                    path,
                    false,
                    SplatReadMeta::allowed(),
                    out,
                );
                self.visit_pattern_with_meta(
                    rhs,
                    item_id,
                    path,
                    false,
                    SplatReadMeta::allowed(),
                    out,
                );
            }
            Ast::PrefixOp { op, operand } => {
                if op == "@" {
                    self.visit_expr_with_meta(
                        operand,
                        item_id,
                        path,
                        false,
                        false,
                        SplatReadMeta::allowed(),
                        out,
                    );
                } else {
                    self.visit_pattern_with_meta(
                        operand,
                        item_id,
                        path,
                        false,
                        SplatReadMeta::allowed(),
                        out,
                    );
                }
            }
            Ast::ListComp {
                binding,
                predicates,
            }
            | Ast::SetComp {
                binding,
                predicates,
            } => {
                let params = std::slice::from_ref(binding.as_ref());
                self.remember_anonymous_clause(params, predicates, item_id, path);
                analyze_splat_clause(params, predicates, out);
            }
            Ast::MapComp {
                key,
                value,
                predicates,
            } => {
                let params = [key.as_ref().clone(), value.as_ref().clone()];
                self.remember_anonymous_clause(&params, predicates, item_id, path);
                analyze_splat_clause(&params, predicates, out);
            }
            _ => {}
        }
    }

    fn finish(self, out: &mut Vec<Diagnostic>) {
        struct Candidate {
            name: String,
            bind_span: Span,
            bind_head: String,
            read_meta: SplatReadMeta,
            bind_order: usize,
            bind_item: usize,
            bind_path: Vec<usize>,
            read_order: usize,
            read_item: usize,
            read_path: Vec<usize>,
        }
        let mut raw: Vec<Candidate> = Vec::new();
        for (name, occs) in &self.occs {
            if occs.len() != 2 {
                continue;
            }
            let bind = occs
                .iter()
                .find(|o| matches!(o.kind, SplatOccKind::Bind { .. }));
            let read = occs
                .iter()
                .find(|o| matches!(o.kind, SplatOccKind::Read(_)));
            let (Some(bind), Some(read)) = (bind, read) else {
                continue;
            };
            let SplatOccKind::Bind { call_head } = &bind.kind else {
                unreachable!()
            };
            let SplatOccKind::Read(read_meta) = &read.kind else {
                unreachable!()
            };
            if bind.order >= read.order {
                continue;
            }
            if bind.item_id == read.item_id {
                continue;
            }
            if bind.path != read.path {
                continue;
            }
            if read_meta.place != SplatReadPlace::Allowed {
                continue;
            }
            raw.push(Candidate {
                name: name.clone(),
                bind_span: bind.span,
                bind_head: call_head.clone(),
                read_meta: read_meta.clone(),
                bind_order: bind.order,
                bind_item: bind.item_id,
                bind_path: bind.path.clone(),
                read_order: read.order,
                read_item: read.item_id,
                read_path: read.path.clone(),
            });
        }
        raw.sort_by_key(|c| (c.bind_span.start, c.bind_span.end));
        let raw_names: HashSet<String> = raw.iter().map(|c| c.name.clone()).collect();
        for c in raw {
            // Not a comparison/equality pair between two such bindings.
            if let Some(sib) = &c.read_meta.cmp_sibling
                && raw_names.contains(sib)
            {
                continue;
            }
            // Not an option-unwrap two-step (`ok(v) = opt` / `opt = ok(v)`).
            if let Some(head) = &c.read_meta.unify_other_head
                && (head == "ok" || head == "fail")
            {
                continue;
            }
            let _ = (
                &c.bind_order,
                &c.bind_item,
                &c.bind_path,
                &c.read_order,
                &c.read_item,
                &c.read_path,
            );
            out.push(Diagnostic::warning(
                c.bind_span,
                "splat-idiom",
                format!(
                    "variable {} is bound once by {}() and read once; use a splat (@{}()) or keep it with // lint:allow splat-idiom (ADR-0117)",
                    c.name, c.bind_head, c.bind_head
                ),
            ));
        }
    }
}

fn analyze_splat_clause(params: &[Spanned<Ast>], body: &[Spanned<Ast>], out: &mut Vec<Diagnostic>) {
    let mut analyzer = SplatIdiomClause::default();
    for p in params {
        analyzer.visit_head_param(p, 0, &[], out);
    }
    analyzer.process_sequence(body, &[], out);
    analyzer.finish(out);
}

fn scan_item_for_splat_clauses(ast: &Spanned<Ast>, out: &mut Vec<Diagnostic>) {
    match &ast.node {
        Ast::ListClause(params, body) => analyze_splat_clause(params, body, out),
        Ast::BoxClause(_, params, body) => analyze_splat_clause(params, body, out),
        Ast::VarClause(_, body) => analyze_splat_clause(&[], body, out),
        Ast::ListComp {
            binding,
            predicates,
        }
        | Ast::SetComp {
            binding,
            predicates,
        } => {
            let params = std::slice::from_ref(binding.as_ref());
            analyze_splat_clause(params, predicates, out);
        }
        Ast::MapComp {
            key,
            value,
            predicates,
        } => {
            let params = [key.as_ref().clone(), value.as_ref().clone()];
            analyze_splat_clause(&params, predicates, out);
        }
        Ast::List(items) => {
            for i in items {
                scan_item_for_splat_clauses(i, out);
            }
        }
        Ast::Map(items) => {
            for i in items {
                match &i.node {
                    MapItem::Bare(k) => scan_item_for_splat_clauses(k, out),
                    MapItem::Pair { key, value } => {
                        scan_item_for_splat_clauses(key, out);
                        scan_item_for_splat_clauses(value, out);
                    }
                }
            }
        }
        Ast::Box { items, .. } => {
            for i in items {
                scan_item_for_splat_clauses(i, out);
            }
        }
        Ast::BinaryOp { lhs, rhs, .. } => {
            scan_item_for_splat_clauses(lhs, out);
            scan_item_for_splat_clauses(rhs, out);
        }
        Ast::PrefixOp { operand, .. } => scan_item_for_splat_clauses(operand, out),
        Ast::TryAnd { blocks } => {
            for b in blocks {
                for i in b {
                    scan_item_for_splat_clauses(i, out);
                }
            }
        }
        Ast::TryThenElse {
            try_block,
            then_block,
            else_block,
        } => {
            for i in try_block.iter().chain(then_block.iter()) {
                scan_item_for_splat_clauses(i, out);
            }
            if let Some(else_block) = else_block {
                for i in else_block {
                    scan_item_for_splat_clauses(i, out);
                }
            }
        }
        _ => {}
    }
}

fn check_splat_idiom(entries: &[Entry], out: &mut Vec<Diagnostic>) {
    for entry in entries {
        for item in &entry.items {
            scan_item_for_splat_clauses(item, out);
        }
    }
}

/// Namespace existence (ADR-0047 as amended by ADR-0306): every dotted
/// entry's immediate parent must be a namespace node — an entry carrying
/// `db.schema(db.namespace())`. Only the immediate parent is checked: every
/// dotted namespace node is itself checked, so presence implies the chain.
fn marks_namespace(entry: &Entry) -> bool {
    entry.items.iter().any(|i| {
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
}

fn check_namespace(
    entries: &[Entry],
    extra_namespaces: &HashSet<String>,
    out: &mut Vec<Diagnostic>,
) {
    let mut namespaces: HashSet<&str> = entries
        .iter()
        .filter(|e| marks_namespace(e))
        .filter_map(|e| e.head.as_deref())
        .collect();
    for name in extra_namespaces {
        namespaces.insert(name.as_str());
    }
    for entry in entries {
        let Some(name) = entry.head.as_deref() else {
            continue;
        };
        let Some((expected, _leaf)) = name.rsplit_once('.') else {
            continue;
        };
        if !namespaces.contains(expected) && !crate::interp::builtins::is_reserved_prefix(expected)
        {
            out.push(Diagnostic::warning(
                head_span(entry),
                "namespace-exists",
                format!("entry {name} references missing namespace prefix {expected}"),
            ));
        }
    }
}

/// The complete wave-1 syntactic pass over parsed entries.
fn check_wave1(
    path: &Path,
    entries: &[Entry],
    attached: &[AttachedComment],
    out: &mut Vec<Diagnostic>,
) {
    let vocabulary = is_vocabulary_path(path);
    if vocabulary {
        check_sort_order(entries, out);
        check_refs_block(entries, attached, path, out);
        check_doc_bare_string(entries, out);
    }
    check_splat_in_test(entries, out);
    check_splat_slot(entries, out);
}

fn has_db_schema(entry: &Entry) -> bool {
    entry
        .items
        .iter()
        .any(|i| matches!(&i.node, Ast::Box { head, .. } if head == "db.schema"))
}

fn has_builtin_marker(entry: &Entry) -> bool {
    entry.items.iter().any(|i| {
        if let Ast::Box { head, items } = &i.node
            && head == "db.schema"
        {
            return items.iter().any(
                |arg| matches!(&arg.node, Ast::Box { head, .. } if head == "predicate.builtin"),
            );
        }
        false
    })
}

fn has_db_attr_schema(entry: &Entry) -> bool {
    entry.items.iter().any(|i| {
        if let Ast::Box { head, items } = &i.node
            && head == "db.schema"
        {
            return items
                .iter()
                .any(|arg| matches!(&arg.node, Ast::Box { head, .. } if head == "db.attr"));
        }
        false
    })
}

fn has_db_doc(entry: &Entry) -> bool {
    entry
        .items
        .iter()
        .any(|i| matches!(&i.node, Ast::Box { head, .. } if head == "db.doc"))
}

fn is_reserved_documentation(entry: &Entry) -> bool {
    let Some(head) = entry.head.as_deref() else {
        return false;
    };
    if has_builtin_marker(entry) {
        return true;
    }
    // The stdlib's canonical documentation entries for core idents, value
    // heads, and schema/attr types carry a db.schema marker (or are value/core
    // docs); they are the vocabulary's own documentation, not a user shadow.
    if !crate::interp::builtins::HEAD_NAMES.contains(&head)
        && (has_db_schema(entry)
            || (has_db_doc(entry)
                && (crate::interp::builtins::VALUE_HEAD_NAMES.contains(&head)
                    || crate::idents::ALL.iter().any(|(n, _)| *n == head))))
    {
        return true;
    }
    false
}

fn check_reserved_shadow(entries: &[Entry], out: &mut Vec<Diagnostic>) {
    for entry in entries {
        if let Some(head) = entry.head.as_deref()
            && crate::interp::builtins::is_reserved(head)
            && !is_reserved_documentation(entry)
        {
            out.push(Diagnostic::warning(
                head_span(entry),
                "reserved-shadow",
                format!(
                    "entry head {head}() names the reserved vocabulary (ADR-0023(c)); resolution stays pinned to its derivation"
                ),
            ));
        }
    }
}

/// Wave 2: the binding-walk rules (`singleton-var`, `unused-param`) ride the
/// lowerer's resolution walk as a diagnostics side-channel, plus the
/// reserved-vocabulary shadow check over entry heads and `db.ident` claims.
fn check_wave2(entries: &[Entry], out: &mut Vec<Diagnostic>) {
    check_reserved_shadow(entries, out);
    let mut idents = Idents::new();
    let mut attrs = HashSet::new();
    for entry in entries {
        if let Some(head) = entry.head.as_deref() {
            let id = idents.register(head);
            if has_db_attr_schema(entry) {
                attrs.insert(id);
            }
        }
    }
    let attrs = attrs.into_iter().collect::<HashSet<_>>();
    for entry in entries {
        out.extend(lower::collect_lint_diagnostics(
            &entry.items,
            &mut idents,
            &attrs,
        ));
    }
}

/// Lint one `.mnt` source file: parse errors first (as `Error` diagnostics),
/// then the registry's rules, with `// lint:allow` suppression applied to
/// lint warnings by forward-attachment scope.
pub fn lint_file(path: impl AsRef<Path>, src: &str) -> Vec<Diagnostic> {
    let path = path.as_ref();
    let entries = match parse_entries(src) {
        Ok(entries) => entries,
        Err(errs) => {
            return errs
                .into_iter()
                .map(|e| Diagnostic::error(e.span, "parse", e.message))
                .collect();
        }
    };
    let toks = match lex(src) {
        Ok(toks) => toks,
        Err(e) => {
            return vec![Diagnostic::error(e.span, "parse", e.message)];
        }
    };
    let attached = attached_comments(src, &toks);
    let (directives, mut diagnostics) = collect_directives(&entries, &attached);
    check_wave1(path, &entries, &attached, &mut diagnostics);
    let mut extra_namespaces: HashSet<String> = HashSet::new();
    if !path.as_os_str().is_empty()
        && let Ok(sources) = crate::validator::read_stdlib_sources()
    {
        for (_, text) in sources {
            if let Ok(es) = parse_entries(&text) {
                for e in es {
                    if marks_namespace(&e)
                        && let Some(head) = e.head
                    {
                        extra_namespaces.insert(head);
                    }
                }
            }
        }
    }
    check_namespace(&entries, &extra_namespaces, &mut diagnostics);
    check_wave2(&entries, &mut diagnostics);
    check_splat_idiom(&entries, &mut diagnostics);
    apply_suppression(&directives, &mut diagnostics);
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end));
    diagnostics
}

/// Lint a source string with no path context (vocabulary rules apply).
pub fn lint_source(src: &str) -> Vec<Diagnostic> {
    lint_file("", src)
}

fn apply_suppression(directives: &[Directive], diagnostics: &mut Vec<Diagnostic>) {
    diagnostics.retain(|d| {
        if d.severity != crate::diag::Severity::Warning {
            return true;
        }
        if d.rule == "unknown-rule" || d.rule == "parse" {
            return true;
        }
        !directives.iter().any(|dir| {
            dir.allowed.iter().any(|r| r == &d.rule)
                && dir.scope.is_some_and(|scope| span_contains(scope, d.span))
        })
    });
}

/// Default corpus files as `(display_path, absolute_path)` pairs: the stdlib
/// sources in load order followed by the demo data file.
pub fn default_corpus_files() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for file in crate::validator::STDLIB_FILES {
        let rel = format!("mnt/stdlib/{file}");
        let path = PathBuf::from(crate::validator::STDLIB_DIR).join(file);
        out.push((rel, path));
    }
    out.push((
        "mnt/demo.mnt".to_string(),
        PathBuf::from(crate::validator::DEMO_PATH),
    ));
    out
}

/// The set of rules the CLI denies (promotes to errors).
#[derive(Debug, Clone, Default)]
pub struct DenySet {
    pub all: bool,
    pub rules: HashSet<String>,
}

impl DenySet {
    pub fn denies(&self, rule: &str) -> bool {
        self.all || self.rules.contains(rule)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_names_are_kebab_and_unique() {
        let mut seen = HashSet::new();
        for r in RULES {
            assert!(seen.insert(r.name), "duplicate rule {}", r.name);
            assert!(
                r.name.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "rule {} is not kebab-case",
                r.name
            );
        }
        for expected in [
            "sort-order",
            "refs-block",
            "doc-bare-string",
            "splat-in-test",
            "splat-slot",
            "splat-idiom",
            "singleton-var",
            "unused-param",
            "reserved-shadow",
            "unknown-rule",
            "namespace-exists",
        ] {
            assert!(is_rule(expected), "registry missing {expected}");
        }
    }

    #[test]
    fn namespace_rules_flag_missing_prefix_and_suppress() {
        let src = "// Refs: database.md\nfoo.bar(db.doc([text.para([\"x\"])]))\n";
        let diags = lint_source(src);
        assert!(
            diags.iter().any(|d| d.rule == "namespace-exists"
                && d.message.contains("missing namespace prefix foo")),
            "{diags:?}"
        );
        let ok = "// Refs: database.md\nfoo(db.doc([text.para([\"f\"])]) db.schema(db.namespace()))\nfoo.bar(db.doc([text.para([\"x\"])]))\n";
        let diags = lint_source(ok);
        assert!(
            !diags.iter().any(|d| d.rule == "namespace-exists"),
            "{diags:?}"
        );
        let suppressed = "// lint:allow namespace-exists\n// Refs: database.md\nfoo.bar(db.doc([text.para([\"x\"])]))\n";
        let diags = lint_source(suppressed);
        assert!(
            !diags.iter().any(|d| d.rule == "namespace-exists"),
            "{diags:?}"
        );
    }

    #[test]
    fn sort_order_flags_out_of_order_entry() {
        let src = "b(db.doc([text.para([\"b\"])]))\na(db.doc([text.para([\"a\"])]))\n";
        let diags = lint_source(src);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "sort-order" && d.message.contains("a")),
            "{diags:?}"
        );
    }

    #[test]
    fn refs_block_requires_run_for_vocabulary_entries() {
        let src = "a(db.doc([text.para([\"a\"])]))\n";
        let diags = lint_source(src);
        assert!(diags.iter().any(|d| d.rule == "refs-block"), "{diags:?}");
    }

    #[test]
    fn refs_block_checks_paths_exist() {
        let src = "// Refs: adr/9999-nope.md (ADR-9999)\na(db.doc([text.para([\"a\"])]))\n";
        let diags = lint_source(src);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "refs-block" && d.message.contains("9999-nope")),
            "{diags:?}"
        );
    }

    #[test]
    fn doc_bare_string_warns_and_block_form_passes() {
        let src = "// Refs: stdlib.md\na(db.doc(\"bare\"))\n";
        let diags = lint_source(src);
        assert!(
            diags.iter().any(|d| d.rule == "doc-bare-string"),
            "{diags:?}"
        );
        let ok = "// Refs: stdlib.md\na(db.doc([text.para([\"block\"])]))\n";
        assert!(!lint_source(ok).iter().any(|d| d.rule == "doc-bare-string"));
    }

    #[test]
    fn splat_in_test_flags_splat_inside_assertion_argument() {
        let src = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: test.ok(@list.length(xs) > 1) end)\n";
        let diags = lint_source(src);
        assert!(diags.iter().any(|d| d.rule == "splat-in-test"), "{diags:?}");
    }

    #[test]
    fn directive_suppression_is_scoped_by_attachment() {
        // Entry-level directive covers the whole entry.
        let src = "// lint:allow doc-bare-string\n// Refs: stdlib.md\na(db.doc(\"bare\"))\n";
        assert!(!lint_source(src).iter().any(|d| d.rule == "doc-bare-string"));
        // A directive attached to the next entry does not cover the prior one.
        let src = "// Refs: stdlib.md\na(db.doc(\"bare\"))\n// lint:allow doc-bare-string\n// Refs: stdlib.md\nb(db.doc(\"bare\"))\n";
        let diags = lint_source(src);
        let bare: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == "doc-bare-string")
            .collect();
        assert_eq!(bare.len(), 1, "{diags:?}");
    }

    #[test]
    fn unknown_directive_rule_fires_meta_rule() {
        let src =
            "// lint:allow no-such-rule\n// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]))\n";
        let diags = lint_source(src);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "unknown-rule" && d.message.contains("no-such-rule")),
            "{diags:?}"
        );
    }

    #[test]
    fn attr_level_directive_covers_one_attr() {
        // Put a directive before the first attr: attach target is the item's
        // start inside the entry.
        let src = "// Refs: stdlib.md\na(\n    // lint:allow doc-bare-string\n    db.doc(\"bare\")\n    db.doc(\"other\")\n)\n";
        let diags = lint_source(src);
        let bare = diags.iter().filter(|d| d.rule == "doc-bare-string").count();
        assert_eq!(bare, 1, "{diags:?}");
    }

    #[test]
    fn wave2_singleton_var_and_unused_param() {
        let src = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) [out, unused]:: out = 1, helper(single) end)\n";
        let diags = lint_source(src);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "singleton-var" && d.message.contains("single")),
            "{diags:?}"
        );
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "unused-param" && d.message.contains("unused")),
            "{diags:?}"
        );
        // `_`-prefixed names are the placeholder convention and exempt
        let quiet = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) [out, _unused]:: out = 1, helper(_single) end)\n";
        let diags = lint_source(quiet);
        assert!(
            !diags
                .iter()
                .any(|d| d.rule == "singleton-var" || d.rule == "unused-param"),
            "{diags:?}"
        );
    }

    #[test]
    fn wave2_reserved_shadow_flags_head_and_ident_claim() {
        let head = "// Refs: stdlib.md\nlog(db.doc([text.para([\"shadow\"])]))\n";
        let diags = lint_source(head);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "reserved-shadow" && d.message.contains("log")),
            "{diags:?}"
        );
        let claim = "// Refs: stdlib.md\nfoo(db.doc([text.para([\"x\"])]) db.ident(\"ok\"))\n";
        let diags = lint_source(claim);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "reserved-shadow" && d.message.contains("ok")),
            "{diags:?}"
        );
    }

    #[test]
    fn wave2_directive_suppression() {
        let src = "// Refs: stdlib.md\n// lint:allow singleton-var,unused-param\na(db.doc([text.para([\"x\"])]) [out, unused]:: out = 1, helper(single) end)\n";
        let diags = lint_source(src);
        assert!(
            !diags
                .iter()
                .any(|d| d.rule == "singleton-var" || d.rule == "unused-param"),
            "{diags:?}"
        );
    }

    #[test]
    fn splat_slot_flags_denied_heads_and_passes_user_clauses() {
        let hazard = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: test.eq(@db.datom(m, a), x) end)\n";
        let diags = lint_source(hazard);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "splat-slot" && d.message.contains("db.datom")),
            "{diags:?}"
        );
        let box_read = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: foo(@box(v, h, items), x) end)\n";
        let diags = lint_source(box_read);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "splat-slot" && d.message.contains("box")),
            "{diags:?}"
        );
        let user = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: foo(@my.producer(x)) end)\n";
        assert!(!lint_source(user).iter().any(|d| d.rule == "splat-slot"));
    }

    #[test]
    fn splat_slot_suppression() {
        let src = "// lint:allow splat-slot\n// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: test.eq(@db.datom(m, a), x) end)\n";
        assert!(!lint_source(src).iter().any(|d| d.rule == "splat-slot"));
    }

    #[test]
    fn splat_idiom_flags_signature_conversion() {
        let src = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: list.length(n, xs) test.eq(n, 3) end)\n";
        let diags = lint_source(src);
        assert!(
            diags
                .iter()
                .any(|d| d.rule == "splat-idiom" && d.message.contains("n")),
            "{diags:?}"
        );
    }

    #[test]
    fn splat_idiom_keeps_comparison_pair() {
        let src = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: list.length(n1, xs) list.length(n2, ys) test.eq(n1, n2) end)\n";
        let diags = lint_source(src);
        assert!(!diags.iter().any(|d| d.rule == "splat-idiom"), "{diags:?}");
        let unify = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) [n1, n2]:: list.length(n1, xs) list.length(n2, ys) n1 = n2 end)\n";
        let diags = lint_source(unify);
        assert!(!diags.iter().any(|d| d.rule == "splat-idiom"), "{diags:?}");
    }

    #[test]
    fn splat_idiom_keeps_option_unwrap_two_steps() {
        let pattern = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: map.get(ok(size), props, key) test.eq(size, 3) end)\n";
        let diags = lint_source(pattern);
        assert!(!diags.iter().any(|d| d.rule == "splat-idiom"), "{diags:?}");
        let two_step = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: map.get(opt, props, key) ok(size) = opt test.eq(size, 3) end)\n";
        let diags = lint_source(two_step);
        assert!(!diags.iter().any(|d| d.rule == "splat-idiom"), "{diags:?}");
    }

    #[test]
    fn splat_idiom_keeps_conditionality_mismatch() {
        let src = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: try list.length(n, xs) then ok() else ok() end test.eq(n, 3) end)\n";
        let diags = lint_source(src);
        assert!(!diags.iter().any(|d| d.rule == "splat-idiom"), "{diags:?}");
        let inside = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: list.length(n, xs) try test.eq(n, 3) then ok() else ok() end end)\n";
        let diags = lint_source(inside);
        assert!(!diags.iter().any(|d| d.rule == "splat-idiom"), "{diags:?}");
    }

    #[test]
    fn splat_idiom_exempts_head_params_and_tree_items() {
        let head =
            "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) [n]:: list.length(n, xs) end)\n";
        assert!(!lint_source(head).iter().any(|d| d.rule == "splat-idiom"));
        let tree = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: list.length(n, xs) tree = ui.section(props, n) end)\n";
        let diags = lint_source(tree);
        assert!(!diags.iter().any(|d| d.rule == "splat-idiom"), "{diags:?}");
    }

    #[test]
    fn splat_idiom_exempts_assertion_wrapper_reads() {
        let src = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: list.length(n, xs) test.ok(n > 0) end)\n";
        let diags = lint_source(src);
        assert!(!diags.iter().any(|d| d.rule == "splat-idiom"), "{diags:?}");
    }

    #[test]
    fn splat_idiom_readability_directive_and_formatter_idempotence() {
        let src = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: list.length(n, xs) test.eq(n, 3) end)\n";
        let suppressed = "// lint:allow splat-idiom\n// Refs: stdlib.md\na(db.doc([text.para([\"x\"])]) test():: list.length(n, xs) test.eq(n, 3) end)\n";
        assert!(
            !lint_source(suppressed)
                .iter()
                .any(|d| d.rule == "splat-idiom")
        );
        // Attr-level directive inside the entry covers the test attr.
        let attr = "// Refs: stdlib.md\na(db.doc([text.para([\"x\"])])\n    // lint:allow splat-idiom\n    test():: list.length(n, xs) test.eq(n, 3) end)\n";
        assert!(!lint_source(attr).iter().any(|d| d.rule == "splat-idiom"));
        let formatted = crate::formatter::format_source(suppressed).expect("formats");
        assert!(formatted.contains("// lint:allow splat-idiom"));
        assert_eq!(
            crate::formatter::format_source(&formatted).expect("reformats"),
            formatted
        );
        let _ = src;
    }

    #[test]
    fn demo_path_is_data_not_vocabulary() {
        let diags = lint_file("mnt/demo.mnt", "a(db.doc(\"bare\"))\n");
        assert!(!diags.iter().any(|d| d.rule == "doc-bare-string"));
        assert!(!diags.iter().any(|d| d.rule == "refs-block"));
    }
}
