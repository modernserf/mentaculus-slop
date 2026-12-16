//! The source index for file-resident Mentaculus (ADR-0099): the tier-1
//! answer to "where is this name defined?" — top-level entry heads and ident
//! occurrences over a workspace's `.mnt` files, built with the engine's own
//! front end. Two passes, no database: the token stream yields every ident
//! occurrence (name, span), `parse_top` — the exact path the glossary loader
//! takes, not a fork — yields every top-level entry box (name, span, doc).
//!
//! The index is deliberately dumb about resolution: an occurrence resolves to
//! the head whose name matches, anywhere in the workspace — and for a builtin
//! predicate that head is the workspace's documenting entry, whose head is
//! the builtin's own name (glossary.mnt's `db.schema(predicate.builtin())`
//! entries; ADR-0099 as amended 2026-12-08). A reserved name with no
//! workspace head resolves to nothing. The honest presentation of tier 2
//! (DB-resident clauses as `db.entity` views) and of reserved names without
//! a workspace entry stays with the eventual session-backed server; this
//! module only keeps the answer type open.

use crate::ast::{Ast, Spanned};
use crate::lexer::{Span, TokType, lex};
use crate::parser::{ParseError, parse_top};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// Inline document content (ADR-0035's `text.inline` cases) as extracted
/// from a `db.doc` value: string runs and the three markup boxes. Links
/// ([`DocInline::Link`]) keep their rendered runs: the label-less form
/// (ADR-0036, the entity mention) carries the target head as inline code,
/// the labeled form its label runs — hover drops the URL either way, the
/// mention name is what navigation wants.
#[derive(Debug, Clone, PartialEq)]
pub enum DocInline {
    Text(String),
    Em(Vec<DocInline>),
    Strong(Vec<DocInline>),
    Code(String),
    Link(Vec<DocInline>),
}

/// Block document content (ADR-0035's `text.block` cases).
#[derive(Debug, Clone, PartialEq)]
pub enum DocBlock {
    Para(Vec<DocInline>),
    Heading(Vec<DocInline>),
    Items(Vec<Vec<DocInline>>),
}

/// A top-level entry head — the definition target (ADR-0099). `span` is the
/// NAME's byte range (a stropped head's backticks excluded): the range a
/// definition jump lands on and selects.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub name: String,
    pub span: Span,
    /// The entry's `db.doc` paragraphs, when the entry carries a
    /// well-formed one — the hover rider's input.
    pub doc: Option<Vec<DocBlock>>,
}

/// An ident occurrence — the navigation query (ADR-0099). `span` is the
/// token's byte range, backticks INCLUDED on stropped idents, so a cursor
/// anywhere on the token hits it. Every `Ident` token qualifies: head tokens
/// (a head is also an occurrence — definition on a head finds the first
/// head of that name), call sites, and variables alike; the variable-vs-name
/// exactness question stays with tier 2 (ADR-0099).
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    pub name: String,
    pub span: Span,
}

/// One file's index. A file that fails to parse yields its errors and
/// nothing else — its heads and occurrences contribute nothing, and the
/// other files' entries are unaffected (ADR-0099's error posture).
#[derive(Debug, Clone, Default)]
pub struct FileIndex {
    pub heads: Vec<Head>,
    pub occurrences: Vec<Occurrence>,
    pub errors: Vec<ParseError>,
}

impl FileIndex {
    /// The occurrence containing byte offset `offset` (spans are
    /// end-exclusive; occurrences are ordered by construction, so the scan
    /// stops at the last candidate).
    pub fn occurrence_at(&self, offset: usize) -> Option<&Occurrence> {
        self.occurrences
            .iter()
            .rev()
            .find(|o| o.span.start <= offset && offset < o.span.end)
    }

    /// The first head named `name` in this file.
    pub fn head(&self, name: &str) -> Option<&Head> {
        self.heads.iter().find(|h| h.name == name)
    }
}

/// The name's byte range inside an ident token's span: identical to the
/// token span for a bare ident, inset one byte each side for a stropped one
/// (the token span carries the backticks, ADR-0030(7)).
pub fn name_span(src: &str, token_span: Span) -> Span {
    if src.as_bytes().get(token_span.start) == Some(&b'`') {
        Span {
            start: token_span.start + 1,
            end: token_span.end.saturating_sub(1),
        }
    } else {
        token_span
    }
}

/// Index one `.mnt` source. Pass 1 lexes for occurrences; pass 2 runs the
/// glossary loader's parse for heads. `parse_top` fails all-or-nothing (its
/// recovery records errors rather than yielding a partial sequence), so a
/// file with a parse error yields errors only — the diagnostics rider
/// publishes them and definition/hover fall back to the other files.
pub fn index_file(src: &str) -> FileIndex {
    // Pass 1: every ident token is an occurrence. Hard keywords lex to
    // their own token types and `inf`/`nan` to floats, so neither needs
    // filtering here; `_` is an ordinary ident occurrence that simply never
    // resolves (no head is named `_`).
    let occurrences = lex(src)
        .map(|toks| {
            toks.into_iter()
                .filter(|t| t.ty == TokType::Ident)
                .map(|t| Occurrence {
                    name: t.text,
                    span: t.span,
                })
                .collect()
        })
        .unwrap_or_default();

    // Pass 2: top-level entry boxes are heads — the same classification the
    // glossary loader makes (`validator::parse_entries`), so the index and
    // the load agree on what a definition site is.
    match parse_top(src) {
        Ok(top) => {
            let heads = top
                .iter()
                .filter_map(|item| match &item.node {
                    Ast::Box { head, items } => Some(Head {
                        name: head.clone(),
                        span: head_name_span(src, head, item.span),
                        doc: extract_doc(items),
                    }),
                    _ => None,
                })
                .collect();
            FileIndex {
                heads,
                occurrences,
                errors: Vec::new(),
            }
        }
        Err(errors) => FileIndex {
            heads: Vec::new(),
            occurrences: Vec::new(),
            errors,
        },
    }
}

/// The head name's span within a top-level box: the box span starts at the
/// head token (the parser builds `Box` spans head-token first — ident and
/// operator heads alike), so the name is the first `len` bytes, plus two for
/// a stropped head's backticks before the inset.
fn head_name_span(src: &str, head: &str, box_span: Span) -> Span {
    let stropped = src.as_bytes().get(box_span.start) == Some(&b'`');
    let token_len = head.len() + if stropped { 2 } else { 0 };
    name_span(
        src,
        Span {
            start: box_span.start,
            end: box_span.start + token_len,
        },
    )
}

/// Walk an entry's items for its `db.doc` attr — the hover rider's source.
/// The value is `union(string(), list.of(text.block()))` (ADR-0035): a bare
/// string is a one-paragraph document. A malformed doc yields `None` rather
/// than half a document; the validator owns doc-shape diagnostics.
fn extract_doc(items: &[Spanned<Ast>]) -> Option<Vec<DocBlock>> {
    for item in items {
        if let Ast::Box { head, items: args } = &item.node {
            if head == "db.doc" {
                return match args.as_slice() {
                    [value] => doc_blocks(&value.node),
                    _ => None,
                };
            }
        }
    }
    None
}

fn doc_blocks(ast: &Ast) -> Option<Vec<DocBlock>> {
    match ast {
        Ast::Str(s) => Some(vec![DocBlock::Para(vec![DocInline::Text(s.clone())])]),
        Ast::List(blocks) => blocks
            .iter()
            .map(|b| doc_block(&b.node))
            .collect::<Option<Vec<_>>>(),
        _ => None,
    }
}

fn doc_block(ast: &Ast) -> Option<DocBlock> {
    match ast {
        Ast::Box { head, items: args } => match (head.as_str(), args.as_slice()) {
            ("text.para", [only]) => Some(DocBlock::Para(inline_list(&only.node)?)),
            ("text.heading", [only]) => Some(DocBlock::Heading(inline_list(&only.node)?)),
            ("text.items", [only]) => match &only.node {
                Ast::List(sections) => {
                    let mut items = Vec::new();
                    for s in sections {
                        items.push(inline_list(&s.node)?);
                    }
                    Some(DocBlock::Items(items))
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

fn inline_list(ast: &Ast) -> Option<Vec<DocInline>> {
    match ast {
        Ast::List(inlines) => inlines.iter().map(|i| inline(&i.node)).collect(),
        _ => None,
    }
}

fn inline(ast: &Ast) -> Option<DocInline> {
    match ast {
        Ast::Str(s) => Some(DocInline::Text(s.clone())),
        Ast::Box { head, items: args } => match (head.as_str(), args.as_slice()) {
            ("text.em", [only]) => inline_list(&only.node).map(DocInline::Em),
            ("text.strong", [only]) => inline_list(&only.node).map(DocInline::Strong),
            ("text.code", [only]) => match &only.node {
                Ast::Str(s) => Some(DocInline::Code(s.clone())),
                _ => None,
            },
            ("text.link", [target]) => match &target.node {
                // label-less: the entity mention (ADR-0036) — the target
                // head rendered as inline code
                Ast::Box { head, items } if items.is_empty() => {
                    Some(DocInline::Link(vec![DocInline::Code(head.clone())]))
                }
                _ => None,
            },
            ("text.link", [_target, label]) => inline_list(&label.node).map(DocInline::Link),
            _ => None,
        },
        _ => None,
    }
}

/// Render a doc as hover markdown (ADR-0099's rider): headings as `###`,
/// items as bullets, markup as its markdown analogue (`text.code` →
/// backticks, `text.em`/`text.strong` → emphasis), the entity mention as
/// inline code of the mentioned head, labeled links as their label text.
/// String runs pass through unescaped — a raw backtick in a doc string would
/// break a code span, and docs use `text.code` for code, so this is a
/// non-issue for the glossary's own house style.
pub fn render_doc_markdown(doc: &[DocBlock]) -> String {
    let mut out = String::new();
    for block in doc {
        match block {
            DocBlock::Para(inlines) => {
                out.push_str(&inline_markdown(inlines));
                out.push_str("\n\n");
            }
            DocBlock::Heading(inlines) => {
                out.push_str("### ");
                out.push_str(&inline_markdown(inlines));
                out.push_str("\n\n");
            }
            DocBlock::Items(sections) => {
                for section in sections {
                    out.push_str("- ");
                    out.push_str(&inline_markdown(section));
                    out.push('\n');
                }
                out.push('\n');
            }
        }
    }
    out.trim_end().to_string()
}

fn inline_markdown(inlines: &[DocInline]) -> String {
    let mut out = String::new();
    for i in inlines {
        match i {
            DocInline::Text(s) => out.push_str(s),
            DocInline::Em(inner) => {
                out.push('*');
                out.push_str(&inline_markdown(inner));
                out.push('*');
            }
            DocInline::Strong(inner) => {
                out.push_str("**");
                out.push_str(&inline_markdown(inner));
                out.push_str("**");
            }
            DocInline::Code(s) => {
                out.push('`');
                out.push_str(s);
                out.push('`');
            }
            DocInline::Link(runs) => out.push_str(&inline_markdown(runs)),
        }
    }
    out
}

/// The reserved vocabulary (ADR-0023(c)) through the engine's own tables —
/// the core idents (`idents::ALL`) plus the builtin and value head names
/// (`interp::builtins`). The engine pins these names' ids to the UUIDv5
/// derivation, so a workspace head of that name is documentation (an entry
/// like glossary.mnt's `ok(...)`), never a definition site the engine would
/// consult — which is why the server's definition may still jump to it
/// (ADR-0099 as amended 2026-12-08) while hover uses this predicate for its
/// no-entry fallback note.
pub fn is_reserved(name: &str) -> bool {
    crate::interp::builtins::is_reserved(name)
}

/// Whether a directory name is excluded from workspace scanning: VCS and
/// tool metadata (dot-directories) plus build/package outputs that can hold
/// generated copies of `.mnt` sources. `dist/docs/glossary.mnt` is a copy
/// made by `bin/build-dist`; indexing it would let the copy shadow
/// `docs/glossary.mnt` in sorted scan order (`dist/` sorts before `docs/`).
fn is_ignored_dir(name: &OsStr) -> bool {
    matches!(name.to_str(), Some("dist" | "target" | "node_modules"))
        || name.to_str().is_some_and(|n| n.starts_with('.'))
}

/// Whether `path` lies under an ignored directory relative to workspace
/// `root` — the path-level counterpart to the scan's directory pruning,
/// shared with the server's watcher/open paths so a generated copy cannot
/// re-enter the index after startup.
pub fn is_ignored_path(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rel| {
        rel.components()
            .any(|component| matches!(component, Component::Normal(name) if is_ignored_dir(name)))
    })
}

/// Scan `root` recursively for `.mnt` files and index each — the
/// initialize-time workspace scan (ADR-0099). Each triple is
/// (path, source, index): the source rides along because the server needs
/// it for byte-offset → UTF-16 position mapping, and re-reading to recover
/// it is not worth the plumbing when the front end is this fast. Paths are
/// returned sorted, so "first head of this name in scan order" is
/// deterministic across runs. A file that cannot be read as UTF-8 is
/// skipped — it is not Mentaculus source this tool should claim. Ignored
/// directories (see [`is_ignored_dir`]) are pruned.
pub fn scan_workspace(root: &Path) -> Vec<(PathBuf, String, FileIndex)> {
    let mut paths = Vec::new();
    collect_mnt(root, &mut paths);
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let src = std::fs::read_to_string(&path).ok()?;
            let index = index_file(&src);
            Some((path, src, index))
        })
        .collect()
}

fn collect_mnt(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !path.file_name().is_some_and(|name| is_ignored_dir(name)) {
                collect_mnt(&path, out);
            }
        } else if path.extension().is_some_and(|ext| ext == "mnt") {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal but honest DB-notation entry: the code-in-DB shape the
    /// glossary uses (head box, doc attr, clause attr, executable test).
    /// Note the definition is written `head(items)` — a top-level clause
    /// literal (`head()::`) would be a `BoxClause`, which is not an entry.
    const DOUBLE_ENTRY: &str = "\
example.double(
    db.doc(\"Doubles its input.\")
    predicate(out, x)::
        out = x + x
    end
    test()::
        example.double(d, 2)
        test.eq(4, d)
    end
)
";

    #[test]
    fn heads_and_occurrences_on_a_synthetic_file() {
        let index = index_file(DOUBLE_ENTRY);
        // one top-level box: the entry head. The `test()::` clause item is
        // nested, so it is an occurrence site, not a head.
        assert_eq!(
            index
                .heads
                .iter()
                .map(|h| h.name.as_str())
                .collect::<Vec<_>>(),
            ["example.double"]
        );
        // every ident token is an occurrence in order: the head, the attr
        // heads, the clause's params and body (variables included — tier 2's
        // exactness question), the call site, and the test assertions
        let names: Vec<&str> = index.occurrences.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "example.double",
                "db.doc",
                "predicate",
                "out",
                "x",
                "out",
                "x",
                "x",
                "test",
                "example.double",
                "d",
                "test.eq",
                "d"
            ]
        );
        // the head token is itself an occurrence (definition on a head finds
        // the head), and the call site hit-tests by byte offset
        assert_eq!(index.occurrences[0].name, "example.double");
        assert_eq!(index.occurrences[0].span.start, 0);
        let call_site = DOUBLE_ENTRY.find("example.double(d, 2)").unwrap();
        let hit = index.occurrence_at(call_site + 4).unwrap();
        assert_eq!(hit.name, "example.double");
        assert!(index.occurrence_at(call_site - 1).is_none());
    }

    #[test]
    fn head_span_is_the_name_range() {
        let src = "foo.bar(db.doc(\"a foo.bar entity\"))\n";
        let index = index_file(src);
        let head = index.head("foo.bar").unwrap();
        assert_eq!(head.span, Span { start: 0, end: 7 });
        assert_eq!(&src[head.span.start..head.span.end], "foo.bar");
    }

    #[test]
    fn stropped_head_and_stropped_occurrence_spans() {
        // a stropped head: the token span carries the backticks, the head
        // span does not (it is the jump target); a stropped occurrence keeps
        // them, so hit-testing covers the whole token
        let src = "`try`(db.doc(\"reaches the keyword\"))\n";
        let index = index_file(src);
        let head = index.head("try").unwrap();
        assert_eq!(head.span, Span { start: 1, end: 4 });
        assert_eq!(&src[head.span.start..head.span.end], "try");
        let hit = index.occurrence_at(0).unwrap();
        assert_eq!(hit.name, "try");
        assert_eq!(hit.span, Span { start: 0, end: 5 });
        assert!(index.occurrence_at(4).is_some());
        assert!(index.occurrence_at(5).is_none());
    }

    #[test]
    fn operator_head_is_indexed_but_reserved() {
        // the parser classifies `+(...)` as a Box with head "+" (ADR-0024),
        // so the head index carries it — the glossary's operator entries
        // are real heads, and a builtin call resolves to the entry that
        // documents it (ADR-0099 as amended 2026-12-08)
        let src = "+(db.doc(\"addition\"))\n";
        let index = index_file(src);
        assert_eq!(index.heads.len(), 1);
        assert_eq!(index.heads[0].name, "+");
        assert_eq!(index.heads[0].span, Span { start: 0, end: 1 });
        // `+` is still reserved vocabulary: the engine's own tables pin its
        // id, so the glossary entry is documentation, never a definition
        // site the engine would consult
        assert!(is_reserved("+"));
    }

    #[test]
    fn parse_error_yields_diagnostics_only() {
        let src = "good.entry(db.doc(\"x\"))\n\nbroken(::\n";
        let index = index_file(src);
        assert!(index.heads.is_empty());
        assert!(index.occurrences.is_empty());
        assert!(!index.errors.is_empty());
    }

    #[test]
    fn doc_extraction_bare_string_and_blocks() {
        // the bare-string form is a one-paragraph document (ADR-0035)
        let src = "a(db.doc(\"a b entity\"))\n";
        let index = index_file(src);
        let doc = index.head("a").unwrap().doc.as_ref().unwrap();
        assert_eq!(
            doc.as_slice(),
            &[DocBlock::Para(vec![DocInline::Text("a b entity".into())])]
        );
        assert_eq!(render_doc_markdown(doc), "a b entity");

        // the block form: paras, headings, items, and the markup cases
        let src = "\
b(
    db.doc([
        text.heading([\"The \", text.code(\"b\"), \" family\"])
        text.para([
            \"First paragraph, \", text.em([\"emphasized\"]), \" and \",
            text.strong([\"bold \", text.code(\"x\")]), \".\"
        ])
        text.para([\"Mentions \", text.link(example.double()), \" inline.\"])
        text.para([\"Labeled: \", text.link(\"adr/0006.md\", [\"ADR-0006\"]), \" here.\"])
        text.items([[\"one\"], [\"two\"]])
    ])
)
";
        let index = index_file(src);
        let doc = index.head("b").unwrap().doc.as_ref().unwrap();
        let md = render_doc_markdown(doc);
        assert!(md.contains("### The `b` family"));
        assert!(md.contains("First paragraph, *emphasized* and **bold `x`**."));
        // the label-less link (the entity mention, ADR-0036) renders as
        // inline code of the mentioned head; the labeled link renders as its
        // label, target dropped
        assert!(md.contains("Mentions `example.double` inline."));
        assert!(md.contains("Labeled: ADR-0006 here."));
        assert!(md.contains("- one\n- two"));

        // a malformed doc value yields None, not half a document
        let index = index_file("c(db.doc(42))\n");
        assert!(index.head("c").unwrap().doc.is_none());
        // an entry with no doc yields None
        let index = index_file("d(db.schema(predicate.builtin()))\n");
        assert!(index.head("d").unwrap().doc.is_none());
    }

    #[test]
    fn reserved_vocabulary_through_the_engine_tables() {
        // Reserved (ADR-0023(c) through the engine's own tables): the core
        // idents, the fixed operators, the engine value heads — and the
        // native builtin surface. The pin marks the glossary entries as
        // documentation the engine never consults — definition still jumps
        // to them (ADR-0099 as amended 2026-12-08); the glossary entries
        // that migrated to DB-resident clauses (ADR-0025's Tier-M, `test.eq`
        // being one) are NOT reserved and do resolve.
        for name in [
            "db.ident",
            "+",
            "db.error.unhandled",
            "ok",
            "ord.lt",
            "list.collect",
            "string.parse",
            "range.to",
            "apply",
            "catch",
        ] {
            assert!(is_reserved(name), "{name} should be reserved");
        }
        for name in [
            "example.double",
            "test.eq",
            "text.link",
            "color.theme",
            "ui.doc.style.body",
        ] {
            assert!(!is_reserved(name), "{name} should not be reserved");
        }
    }

    #[test]
    fn scan_workspace_is_sorted_and_complete() {
        let dir = std::env::temp_dir().join(format!("mnt-index-scan-{}", std::process::id()));
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.join("b.mnt"), "bb(db.doc(\"b doc\"))\n").unwrap();
        std::fs::write(sub.join("a.mnt"), "aa(db.doc(\"a doc\"))\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "not mentaculus").unwrap();
        let scanned = scan_workspace(&dir);
        let paths: Vec<&Path> = scanned.iter().map(|(p, _, _)| p.as_path()).collect();
        assert_eq!(
            paths,
            [dir.join("b.mnt").as_path(), sub.join("a.mnt").as_path()]
        );
        let (_, a_src, a_index) = scanned
            .iter()
            .find(|(p, _, _)| p.ends_with("a.mnt"))
            .unwrap();
        assert_eq!(a_index.heads.len(), 1);
        assert_eq!(a_index.heads[0].name, "aa");
        assert!(a_src.contains("aa"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_workspace_skips_generated_and_metadata_dirs() {
        // `dist/docs/glossary.mnt` is a generated copy (`bin/build-dist`)
        // and sorts before `docs/glossary.mnt`; it must not enter the scan
        // or later shadow the real source.
        let dir = std::env::temp_dir().join(format!("mnt-index-ignored-{}", std::process::id()));
        for sub in [
            "docs",
            "dist/docs",
            "target/debug",
            "node_modules/pkg",
            ".git",
            ".jj",
        ] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let write = |rel: &str| std::fs::write(dir.join(rel), "x(db.doc(\"x\"))\n").unwrap();
        write("docs/glossary.mnt");
        for rel in [
            "dist/docs/glossary.mnt",
            "target/debug/gen.mnt",
            "node_modules/pkg/pkg.mnt",
            ".git/hooks.mnt",
            ".jj/jj.mnt",
        ] {
            write(rel);
        }
        let scanned = scan_workspace(&dir);
        let paths: Vec<PathBuf> = scanned.iter().map(|(p, _, _)| p.clone()).collect();
        assert_eq!(paths, [dir.join("docs/glossary.mnt")]);
        assert!(is_ignored_path(&dir, &dir.join("dist/docs/glossary.mnt")));
        assert!(is_ignored_path(&dir, &dir.join(".git/hooks.mnt")));
        assert!(!is_ignored_path(&dir, &dir.join("docs/glossary.mnt")));
        // only components under the root count: a root that itself lives
        // under a directory named `dist` is still scanned
        assert!(!is_ignored_path(&dir, &dir.join("top.mnt")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn glossary_smoke_test_heads_match_the_loader() {
        // Drift guard: the index's heads over docs/glossary.mnt are exactly
        // the loader's entries — same parse path (`parse_top`), same
        // classification. Plus a known head and a healthy occurrence count.
        let src = std::fs::read_to_string(crate::validator::GLOSSARY_PATH)
            .expect("docs/glossary.mnt is readable");
        let index = index_file(&src);
        let loader = crate::validator::parse_entries(&src).expect("glossary parses");
        assert_eq!(index.heads.len(), loader.len());
        for (head, entry) in index.heads.iter().zip(&loader) {
            assert_eq!(Some(head.name.clone()), entry.head);
            assert!(head.span.start < head.span.end);
            // every head name span actually reads the head name out of the
            // source — the byte math is honest even for stropped heads
            assert_eq!(&src[head.span.start..head.span.end], head.name.as_str());
        }
        // a spot check: the double example the docs cite, and its doc
        let double = index.head("example.double").expect("example.double exists");
        assert!(double.doc.is_some());
        // occurrences strictly outnumber heads (call sites exist), and every
        // occurrence's span reads its own name (modulo the stropping
        // backticks) — the index is well-formed
        assert!(index.occurrences.len() > index.heads.len());
        for o in &index.occurrences {
            assert!(o.span.start < o.span.end);
            let token = &src[o.span.start..o.span.end];
            assert_eq!(token.trim_matches('`'), o.name.as_str());
        }
    }
}
