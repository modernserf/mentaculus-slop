//! Static HTML renderer for the glossary data file — a dev tool, not the
//! browser track's doc view (ADR-0035 §8 is a Db-backed view over live
//! values; this renders the checked-in `mnt/stdlib/` sources to one HTML
//! file for reading in a browser).
//!
//! Runs over the parse tree (`validator::parse_entries`), not the loaded
//! `Db`: the AST keeps clause literals in their source shape
//! (`test():: … end`, not the compiled `clause(params, predicates)` box)
//! and entity names as plain strings, which is all this renderer needs.
//!
//! Document shape: one `<section id="<ident>">` per entity, in source
//! order; `<h1>` the entity ident; `<h2>` per distinct attr, linked to the
//! attr's own entity section, followed by one rendered value per attr
//! occurrence (source order). `db.doc` values render as structured-text
//! HTML (ADR-0035): `text.para` → `<p>`, `text.heading` → `<h3>`,
//! `text.items` → `<ul>`, `text.em`/`text.strong`/`text.code` →
//! `<em>`/`<strong>`/`<code>`. Every other attr value renders as a
//! `<pre><code>` block in concrete syntax.
//!
//! Links: a `text.link` with a 0-item box target renders as an in-page
//! `#fragment` link — but only when the named entity exists in the file
//! (unknown heads fall back to inert `<code>`). The label-less one-slot
//! form is the entity mention (ADR-0036): its label synthesizes from the
//! target's head. A `text.link` with a string target (the docs'
//! file-plus-section spelling) renders with the raw target as `href` and
//! `class="doc"`: broken by design in this pass, marked so a later pass
//! can find and resolve them.
//!
//! Invocation: `cargo run -- render-glossary [input [output]]` — defaults
//! all `mnt/stdlib/*.mnt` sources → `target/glossary.html` (gitignored with
//! the rest of `target/`).

use crate::ast::{Ast, MapItem, Spanned};
use crate::interp::printer::{quote, render_bytes, render_float};
use crate::validator::parse_entries;
use std::collections::HashSet;

/// Default output path — inside `target/`, so the generated file is
/// gitignored with the build artifacts.
pub const DEFAULT_OUTPUT: &str = "target/glossary.html";

/// CLI entry: render `input` to `output` (default [`DEFAULT_OUTPUT`]).
/// Returns a one-line summary on success.
pub fn run(input: &str, output: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(input).map_err(|e| format!("cannot read {input}: {e}"))?;
    write_html(&text, output)
}

/// CLI entry for the default multi-file standard library: render all
/// `mnt/stdlib/*.mnt` sources to `output`.
pub fn run_stdlib(output: &str) -> Result<String, String> {
    let text = crate::validator::read_stdlib_text()?;
    write_html(&text, output)
}

fn write_html(text: &str, output: &str) -> Result<String, String> {
    let html = render_html(text)?;
    if let Some(dir) = std::path::Path::new(output).parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    std::fs::write(output, &html).map_err(|e| format!("cannot write {output}: {e}"))?;
    Ok(format!(
        "rendered {} entities -> {output}",
        html.matches("<section ").count()
    ))
}

/// Render the whole glossary source to one HTML document.
pub fn render_html(text: &str) -> Result<String, String> {
    let entries = parse_entries(text)
        .map_err(|errs| format!("{} parse error(s):\n  {}", errs.len(), format_errors(&errs)))?;
    let names: HashSet<&str> = entries.iter().filter_map(|e| e.head.as_deref()).collect();
    let mut out = String::from(HTML_HEAD);
    for entry in &entries {
        render_entry(entry, &names, &mut out);
    }
    out.push_str("</main>\n</body>\n</html>\n");
    Ok(out)
}

fn format_errors(errs: &[crate::parser::ParseError]) -> String {
    errs.iter()
        .map(|e| format!("{} (offset {})", e.message, e.span.start))
        .collect::<Vec<_>>()
        .join("\n  ")
}

const HTML_HEAD: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Mentaculus Glossary</title>
<style>
body { font-family: system-ui, sans-serif; margin: 2rem auto; max-width: 60rem; padding: 0 1rem; line-height: 1.5; color: #1a1a1a; }
h1 { font-size: 1.5rem; margin: 0.2rem 0; }
h2 { font-size: 1.05rem; margin: 1.3rem 0 0.3rem; }
h3 { font-size: 1rem; margin: 1.1rem 0 0.3rem; }
section { margin: 2.5rem 0; padding-top: 0.5rem; border-top: 1px solid #ddd; }
pre { background: #f6f6f6; padding: 0.5rem 0.75rem; border-radius: 4px; overflow-x: auto; margin: 0.3rem 0; }
code { font-family: ui-monospace, monospace; font-size: 0.9em; }
a { color: #0b62a4; text-decoration: none; }
a:hover { text-decoration: underline; }
</style>
</head>
<body>
<main>
"#;

// ---------------------------------------------------------------- entries

fn render_entry(entry: &crate::validator::Entry, names: &HashSet<&str>, out: &mut String) {
    // Group items by attr head, preserving first-appearance order of the
    // attr and source order of the values.
    let mut attrs: Vec<(String, Vec<&Spanned<Ast>>)> = Vec::new();
    for item in &entry.items {
        let (attr, value) = match &item.node {
            // Attr box: `db.doc(…)` — head names the attr, items are values.
            Ast::Box { head, .. } => (head.clone(), item),
            // Anonymous clause literal → the `predicate` attr.
            Ast::ListClause(..) => ("predicate".to_string(), item),
            // Named clause literal → the attr named by its head.
            Ast::BoxClause(name, ..) => (name.clone(), item),
            other => {
                // The loader rejects anything else as an attr item; the
                // renderer fails the same way rather than guessing.
                panic!(
                    "glossary render: entry {} has a non-attr item: {other:?}",
                    crate::validator::entry_name(entry)
                );
            }
        };
        match attrs.last_mut() {
            Some((head, values)) if *head == attr => values.push(value),
            // Consecutive runs only: the glossary never interleaves attrs,
            // and a repeat later would just start a second h2 for the name.
            _ => attrs.push((attr, vec![value])),
        }
    }

    // The renderer runs over the glossary (named entries only — the data
    // files are not rendered), but the headless form is handled honestly:
    // an anonymous entry renders under a placeholder anchor.
    let name = entry
        .head
        .clone()
        .unwrap_or_else(|| "<anonymous entry>".to_string());
    out.push_str(&format!("<section id=\"{}\">\n", esc(&name)));
    out.push_str(&format!("<h1>{}</h1>\n", esc(&name)));
    for (attr, values) in &attrs {
        render_attr(attr, values, names, out);
    }
    out.push_str("</section>\n");
}

fn render_attr(attr: &str, values: &[&Spanned<Ast>], names: &HashSet<&str>, out: &mut String) {
    if names.contains(attr) {
        out.push_str(&format!("<h2><a href=\"#{0}\">{0}</a></h2>\n", esc(attr)));
    } else {
        out.push_str(&format!("<h2>{}</h2>\n", esc(attr)));
    }
    for value in values {
        match &value.node {
            // Attr box: its items are the attr's values (one per box).
            Ast::Box { items, .. } => {
                for v in items {
                    render_value(attr, &v.node, names, out);
                }
            }
            // Clause literal — rendered in its source shape.
            Ast::ListClause(..) | Ast::BoxClause(..) | Ast::VarClause(..) => {
                out.push_str(&format!(
                    "<pre><code>{}</code></pre>\n",
                    esc(&syntax(&value.node))
                ));
            }
            // Unreachable: render_entry only classifies the forms above.
            other => panic!("glossary render: non-attr item: {other:?}"),
        }
    }
}

fn render_value(attr: &str, value: &Ast, names: &HashSet<&str>, out: &mut String) {
    // Documents are keyed by attr, not by value shape: a list value under
    // db.shape is data, not a document.
    if attr == "db.doc" {
        doc_html(value, names, out);
    } else {
        out.push_str(&format!(
            "<pre><code>{}</code></pre>\n",
            esc(&syntax(value))
        ));
    }
}

// ------------------------------------------------- structured text (db.doc)

/// Render a `db.doc` value: a bare string is a one-paragraph document
/// (ADR-0035(6)); the block form is a list of `text.*` boxes.
fn doc_html(doc: &Ast, names: &HashSet<&str>, out: &mut String) {
    match doc {
        Ast::Str(s) => {
            out.push_str(&format!("<p>{}</p>\n", esc(s)));
        }
        Ast::List(blocks) => {
            for block in blocks {
                block_html(&block.node, names, out);
            }
        }
        other => {
            // Unreachable for a validated glossary; render as code, not panic.
            out.push_str(&format!(
                "<pre><code>{}</code></pre>\n",
                esc(&syntax(other))
            ));
        }
    }
}

fn block_html(block: &Ast, names: &HashSet<&str>, out: &mut String) {
    match block {
        Ast::Box { head, items } if head == "text.para" && items.len() == 1 => {
            out.push_str("<p>");
            inlines_html(&items[0].node, names, out);
            out.push_str("</p>\n");
        }
        Ast::Box { head, items } if head == "text.heading" && items.len() == 1 => {
            // h1 = entity, h2 = attr, so a document heading is an h3.
            out.push_str("<h3>");
            inlines_html(&items[0].node, names, out);
            out.push_str("</h3>\n");
        }
        Ast::Box { head, items } if head == "text.items" && items.len() == 1 => {
            out.push_str("<ul>\n");
            if let Ast::List(entries) = &items[0].node {
                for entry in entries {
                    out.push_str("<li>");
                    inlines_html(&entry.node, names, out);
                    out.push_str("</li>\n");
                }
            } else {
                out.push_str("<li>");
                inlines_html(&items[0].node, names, out);
                out.push_str("</li>\n");
            }
            out.push_str("</ul>\n");
        }
        other => {
            out.push_str(&format!(
                "<pre><code>{}</code></pre>\n",
                esc(&syntax(other))
            ));
        }
    }
}

/// Render an inline-content list (runs) — also each `text.items` entry.
fn inlines_html(inline: &Ast, names: &HashSet<&str>, out: &mut String) {
    match inline {
        Ast::List(runs) => {
            for run in runs {
                inline_html(&run.node, names, out);
            }
        }
        other => inline_html(other, names, out),
    }
}

fn inline_html(run: &Ast, names: &HashSet<&str>, out: &mut String) {
    match run {
        Ast::Str(s) => out.push_str(&esc(s)),
        Ast::Box { head, items } if head == "text.em" && items.len() == 1 => {
            out.push_str("<em>");
            inlines_html(&items[0].node, names, out);
            out.push_str("</em>");
        }
        Ast::Box { head, items } if head == "text.strong" && items.len() == 1 => {
            out.push_str("<strong>");
            inlines_html(&items[0].node, names, out);
            out.push_str("</strong>");
        }
        Ast::Box { head, items } if head == "text.code" && items.len() == 1 => {
            out.push_str("<code>");
            match &items[0].node {
                // The verbatim slot is a string (markup structurally
                // impossible, ADR-0035(3)); escape for HTML, don't quote.
                Ast::Str(s) => out.push_str(&esc(s)),
                other => out.push_str(&esc(&syntax(other))),
            }
            out.push_str("</code>");
        }
        Ast::Box { head, items } if head == "text.link" && items.len() == 2 => {
            link_html(&items[0].node, &items[1].node, names, out);
        }
        // Label-less text.link: the entity mention (ADR-0036) — the label
        // synthesizes from the target's head. In-page when the entity
        // exists; inert `<code>` otherwise.
        Ast::Box { head, items } if head == "text.link" && items.len() == 1 => {
            mention_html(&items[0].node, names, out);
        }
        other => {
            // Not a known inline shape: render as verbatim code rather
            // than guessing at markup.
            out.push_str(&format!("<code>{}</code>", esc(&syntax(other))));
        }
    }
}

fn mention_html(target: &Ast, names: &HashSet<&str>, out: &mut String) {
    match target {
        // 0-item box target: in-system navigation — in-page when resolvable.
        Ast::Box { head, items } if items.is_empty() => {
            if names.contains(head.as_str()) {
                out.push_str(&format!(
                    "<a href=\"#{0}\"><code>{0}()</code></a>",
                    esc(head)
                ));
            } else {
                out.push_str(&format!("<code>{0}()</code>", esc(head)));
            }
        }
        // Label synthesis is defined for entity targets only; anything else
        // renders inert (the validator rejects it in checked-in data).
        other => out.push_str(&format!("<code>{}</code>", esc(&syntax(other)))),
    }
}

fn link_html(target: &Ast, label: &Ast, names: &HashSet<&str>, out: &mut String) {
    let mut label_html = String::new();
    inlines_html(label, names, &mut label_html);
    match target {
        // 0-item box target: in-system navigation — in-page when resolvable.
        Ast::Box { head, items } if items.is_empty() && names.contains(head.as_str()) => {
            out.push_str(&format!("<a href=\"#{0}\">{1}</a>", esc(head), label_html));
        }
        // String target: the docs' file-plus-section spelling. Broken in
        // this pass by agreement; class="doc" marks them for the fix-up.
        Ast::Str(s) => {
            out.push_str(&format!(
                "<a class=\"doc\" href=\"{}\">{}</a>",
                esc_attr(s),
                label_html
            ));
        }
        // Unresolvable target: render inert (label only, ADR-0035(7)).
        _ => out.push_str(&label_html),
    }
}

// ------------------------------------------------------- concrete syntax

/// Render a value (or clause) back to concrete syntax for `<pre>` blocks —
/// the round-trip shapes, reusing the printer's canonical leaf forms
/// (string quoting, float/bytes rendering) so output re-parses.
fn syntax(v: &Ast) -> String {
    let mut out = String::new();
    syntax_into(v, &mut out);
    out
}

fn syntax_into(v: &Ast, out: &mut String) {
    match v {
        Ast::Int(i) => out.push_str(&i.to_string()),
        Ast::Float(f) => out.push_str(&render_float(*f)),
        Ast::Str(s) => out.push_str(&quote(s)),
        Ast::Bytes(b) => out.push_str(&render_bytes(b)),
        Ast::Ident(name) => out.push_str(name),
        Ast::List(items) => {
            out.push('[');
            join_syntax(items, out);
            out.push(']');
        }
        Ast::Map(items) => {
            out.push('{');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                match &item.node {
                    MapItem::Bare(key) => syntax_into(&key.node, out),
                    MapItem::Pair { key, value } => {
                        syntax_into(&key.node, out);
                        out.push_str(" => ");
                        syntax_into(&value.node, out);
                    }
                }
            }
            out.push('}');
        }
        Ast::Box { head, items } => {
            out.push_str(head);
            out.push('(');
            join_syntax(items, out);
            out.push(')');
        }
        // `[params]:: body end` — the anonymous clause (the predicate attr).
        Ast::ListClause(params, body) => {
            out.push('[');
            join_syntax(params, out);
            out.push_str("]::");
            clause_body(body, out);
        }
        // `name(params):: body end` — a named clause (e.g. the test attr).
        Ast::BoxClause(name, params, body) => {
            out.push_str(name);
            out.push('(');
            join_syntax(params, out);
            out.push_str(")::");
            clause_body(body, out);
        }
        // `err:: body end` — the bare-head form; never a glossary attr
        // item (the loader rejects it), rendered for completeness.
        Ast::VarClause(head, body) => {
            out.push_str(head);
            out.push_str("::");
            clause_body(body, out);
        }
        Ast::BinaryOp { op, lhs, rhs } => {
            syntax_into(&lhs.node, out);
            out.push(' ');
            out.push_str(op);
            out.push(' ');
            syntax_into(&rhs.node, out);
        }
        Ast::PrefixOp { op, operand } => {
            out.push_str(op);
            syntax_into(&operand.node, out);
        }
        Ast::ListComp {
            binding,
            predicates,
        } => {
            out.push('[');
            syntax_into(&binding.node, out);
            out.push_str(" for ");
            join_syntax(predicates, out);
            out.push(']');
        }
        Ast::SetComp {
            binding,
            predicates,
        } => {
            out.push('{');
            syntax_into(&binding.node, out);
            out.push_str(" for ");
            join_syntax(predicates, out);
            out.push('}');
        }
        Ast::MapComp {
            key,
            value,
            predicates,
        } => {
            out.push('{');
            syntax_into(&key.node, out);
            out.push_str(" => ");
            syntax_into(&value.node, out);
            out.push_str(" for ");
            join_syntax(predicates, out);
            out.push('}');
        }
        Ast::TryAnd { blocks } => {
            out.push_str("try ");
            for (i, block) in blocks.iter().enumerate() {
                if i > 0 {
                    out.push_str(" and ");
                }
                join_syntax(block, out);
            }
            out.push_str(" end");
        }
        Ast::TryThenElse {
            try_block,
            then_block,
            else_block,
        } => {
            out.push_str("try ");
            join_syntax(try_block, out);
            out.push_str(" then ");
            join_syntax(then_block, out);
            if let Some(else_block) = else_block {
                out.push_str(" else ");
                join_syntax(else_block, out);
            }
            out.push_str(" end");
        }
    }
}

fn join_syntax(items: &[Spanned<Ast>], out: &mut String) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        syntax_into(&item.node, out);
    }
}

/// Clause bodies render on their own lines, source-style:
/// `test()::\n    pred\n    pred\nend`.
fn clause_body(body: &[Spanned<Ast>], out: &mut String) {
    for pred in body {
        out.push_str("\n    ");
        syntax_into(&pred.node, out);
    }
    out.push_str("\nend");
}

// ---------------------------------------------------------------- escape

/// Escape text content for HTML.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// Escape an attribute value (adds quote escaping).
fn esc_attr(s: &str) -> String {
    esc(s).replace('"', "&quot;")
}

// ----------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validator::read_stdlib_text;

    fn render(src: &str) -> String {
        render_html(src).unwrap()
    }

    #[test]
    fn renders_entity_sections_in_source_order() {
        let html = render("value(db.doc(\"d\"))\nint(db.doc(\"n\"))\n");
        assert!(html.contains("<section id=\"value\">"));
        assert!(html.contains("<section id=\"int\">"));
        assert!(
            html.find("<section id=\"value\">").unwrap()
                < html.find("<section id=\"int\">").unwrap()
        );
        assert!(html.contains("<h1>value</h1>"));
        assert_eq!(html.matches("<section ").count(), 2);
    }

    #[test]
    fn renders_string_doc_as_one_paragraph_with_escaping() {
        let html = render("x(db.doc(\"a <b> & \\\"c\\\"\"))\n");
        assert!(html.contains("<p>a &lt;b&gt; &amp; \"c\"</p>"));
    }

    #[test]
    fn renders_blocks_inlines_and_mentions() {
        let src = r#"value(
    db.doc([
        text.para(["datum: ", text.link(int()), " and ", text.code("x < y"), ".", text.em("em"), text.strong("s")])
        text.heading(["Ordering"])
        text.items([["plain"], [text.link(float()), " after ", text.code("z")]])
    ])
)
int(db.doc("n"))
float(db.doc("f"))
"#;
        let html = render(src);
        assert!(html.contains("<p>datum: <a href=\"#int\"><code>int()</code></a> and <code>x &lt; y</code>.<em>em</em><strong>s</strong></p>"));
        assert!(html.contains("<h3>Ordering</h3>"));
        // float is a defined entity, so its mention links even in a list item.
        assert!(html.contains(
            "<ul>\n<li>plain</li>\n<li><a href=\"#float\"><code>float()</code></a> after <code>z</code></li>\n</ul>"
        ));
        assert!(html.contains("<section id=\"float\">"));
    }

    #[test]
    fn renders_links_box_targets_in_page_string_targets_marked() {
        let src = r#"value(
    db.doc([
        text.para([text.link(int(), ["the int entity"]), " and ", text.link("db.md § S", ["doc ref"]), " and ", text.link(ghost(), ["mysterious"])])
    ])
)
int(db.doc("n"))
"#;
        let html = render(src);
        // Box target for a known entity: in-page link.
        assert!(html.contains("<a href=\"#int\">the int entity</a>"));
        // String target: raw href, marked broken-for-now.
        assert!(html.contains("<a class=\"doc\" href=\"db.md § S\">doc ref</a>"));
        // Box target for an unknown entity: inert label.
        assert!(html.contains("mysterious"));
        assert!(!html.contains("href=\"#ghost\""));
    }

    #[test]
    fn renders_other_attrs_as_pre_blocks() {
        let src = "x(\n    db.doc(\"d\")\n    db.schema(value())\n    db.schema.extends(db.type())\n)\nvalue(db.doc(\"v\"))\ndb.type(db.doc(\"t\"))\ndb.schema(db.doc(\"s\"))\ndb.schema.extends(db.doc(\"e\"))\n";
        let html = render(src);
        assert!(html.contains("<h2><a href=\"#db.schema\">db.schema</a></h2>"));
        assert!(html.contains("<pre><code>value()</code></pre>"));
        assert!(html.contains("<h2><a href=\"#db.schema.extends\">db.schema.extends</a></h2>"));
        assert!(html.contains("<pre><code>db.type()</code></pre>"));
    }

    #[test]
    fn groups_repeated_attrs_under_one_h2() {
        let src = "int(\n    db.doc(\"n\")\n    db.schema(value())\n    db.schema(predicate.builtin())\n)\nvalue(db.doc(\"v\"))\npredicate.builtin(db.doc(\"p\"))\ndb.schema(db.doc(\"s\"))\n";
        let html = render(src);
        assert_eq!(
            html.matches("<h2><a href=\"#db.schema\">db.schema</a></h2>")
                .count(),
            1
        );
        assert_eq!(html.matches("<pre><code>").count(), 2);
        assert!(html.contains("<pre><code>predicate.builtin()</code></pre>"));
    }

    #[test]
    fn renders_clause_attrs_in_source_shape() {
        let src = "int(\n    db.doc(\"n\")\n\n    test()::\n        test.ok(int(1))\n        test.fail(int(\"hello\"))\n    end\n)\n";
        let html = render(src);
        assert!(html.contains(
            "<pre><code>test()::\n    test.ok(int(1))\n    test.fail(int(\"hello\"))\nend</code></pre>"
        ));
    }

    #[test]
    fn renders_predicate_attr_from_anonymous_clause() {
        let src = "less(\n    db.doc(\"l\")\n    [x, y]::\n        cmp(x, y, lt)\n    end\n)\ncmp(db.doc(\"c\"))\nlt(db.doc(\"lt\"))\npredicate(db.doc(\"p\"))\n";
        let html = render(src);
        assert!(html.contains("<h2><a href=\"#predicate\">predicate</a></h2>"));
        assert!(html.contains("<pre><code>[x, y]::\n    cmp(x, y, lt)\nend</code></pre>"));
    }

    #[test]
    fn renders_lists_maps_and_literals() {
        let src = "x(\n    db.doc(\"d\")\n    db.shape([int(), string()])\n    db.rng({1 => \"a\", 2})\n)\nint(db.doc(\"n\"))\nstring(db.doc(\"s\"))\n";
        let html = render(src);
        assert!(html.contains("<pre><code>[int(), string()]</code></pre>"));
        // `>` escapes inside <pre> too.
        assert!(html.contains("<pre><code>{1 =&gt; \"a\", 2}</code></pre>"));
    }

    #[test]
    fn h2_without_attr_entity_stays_plain() {
        let src = "x(\n    db.doc(\"d\")\n    ghost.attr(value())\n)\nvalue(db.doc(\"v\"))\n";
        let html = render(src);
        assert!(html.contains("<h2>ghost.attr</h2>"));
        assert!(!html.contains("<h2><a href=\"#ghost.attr\""));
    }

    #[test]
    fn parse_errors_are_reported() {
        assert!(render_html("not a box").is_err());
    }

    #[test]
    fn run_writes_the_document() {
        let dir = std::env::temp_dir().join("mentaculus-glossary-html-test");
        let out = dir.join("glossary.html");
        let summary = run_stdlib(out.to_str().unwrap()).unwrap();
        assert!(summary.contains("entities ->"));
        let html = std::fs::read_to_string(&out).unwrap();
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.ends_with("</html>\n"));
        std::fs::remove_dir_all(dir).ok();
    }

    // ------------------------------------------------------ integration

    /// Every in-page link target must name a section: no broken mentions,
    /// no broken box-target links.
    #[test]
    fn real_glossary_fragments_all_resolve() {
        let text = read_stdlib_text().unwrap();
        let html = render_html(&text).unwrap();
        let entries = parse_entries(&text).unwrap();

        // One section per entity, in file order. Heads are escaped in ids
        // (the operator entities `<`/`<=` id as `&lt;`/`&lt;=`).
        assert_eq!(html.matches("<section ").count(), entries.len());
        for entry in &entries {
            let name = crate::validator::entry_name(entry);
            assert!(
                html.contains(&format!("<section id=\"{}\">", esc(&name))),
                "missing section for {name}"
            );
        }

        // Collect href="#…" targets and id="…" anchors.
        let mut targets = Vec::new();
        let mut rest = html.as_str();
        while let Some(pos) = rest.find("href=\"#") {
            let after = &rest[pos + "href=\"#".len()..];
            let end = after.find('"').unwrap();
            targets.push(&after[..end]);
            rest = &after[end..];
        }
        let mut anchors = Vec::new();
        let mut rest = html.as_str();
        while let Some(pos) = rest.find("id=\"") {
            let after = &rest[pos + "id=\"".len()..];
            let end = after.find('"').unwrap();
            anchors.push(&after[..end]);
            rest = &after[end..];
        }
        let anchor_set: HashSet<&str> = anchors.into_iter().collect();
        assert!(
            !targets.is_empty(),
            "glossary should contain entity mentions"
        );
        for target in targets {
            assert!(
                anchor_set.contains(target),
                "broken in-page link: #{target}"
            );
        }
    }
}
