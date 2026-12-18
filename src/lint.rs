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
use std::collections::HashSet;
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
    check_wave2(&entries, &mut diagnostics);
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
            "singleton-var",
            "unused-param",
            "reserved-shadow",
            "unknown-rule",
        ] {
            assert!(is_rule(expected), "registry missing {expected}");
        }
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
    fn demo_path_is_data_not_vocabulary() {
        let diags = lint_file("mnt/demo.mnt", "a(db.doc(\"bare\"))\n");
        assert!(!diags.iter().any(|d| d.rule == "doc-bare-string"));
        assert!(!diags.iter().any(|d| d.rule == "refs-block"));
    }
}
