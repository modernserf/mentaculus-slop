#![cfg_attr(not(test), allow(dead_code))] // glossary lint below is test-only

use std::collections::{HashMap, HashSet};

fn main() {
    println!("Hello, world!");
}

/// Glossary lint: validates `docs/glossary.md` entries without a DB engine.
///
/// This is the first slice of glossary open question #17 (validating glossary
/// entries): a lightweight, string/paren-level scanner over the code fences,
/// no dependencies. It checks:
///
/// 1. Every entry has a `db.doc` attr.
/// 2. Entry syntax is well-formed: balanced parens and strings; each entry
///    is exactly one top-level box; item heads are known attrs.
/// 3. Every ident referenced in item position resolves to an entry defined
///    in the file (catches typos like a nonexistent `set.of`).
/// 4. Type invariants (ADR-0003): `color.rgba` and `ui.position` carry
///    `db.shape(...)`; type-expression-capable entities carry
///    `db.schema(db.type())`.

const GLOSSARY_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/glossary.md");

/// Attrs/items an entry may use. Item heads must be in this set.
const KNOWN_ITEMS: &[&str] = &[
    "db.doc",
    "db.schema",
    "db.schema.attr",
    "db.schema.extends",
    "db.attr.type",
    "db.shape",
    "goal",
    "test",
];

/// Entities whose instances may appear in type-expression position; each must
/// declare `db.schema(db.type())`.
const TYPE_CAPABLE: &[&str] = &[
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
];

/// Entities that must carry an explicit positional `db.shape([...])` attr,
/// with the exact expected shape text. Entities documented as shape-less
/// (list, clause, image, pattern) are intentionally absent. Note: db.shape
/// holds one datom whose value is a list of type expressions.
const MUST_HAVE_SHAPE: &[(&str, &str)] = &[
    ("color.rgba", "db.shape([int(), int(), int(), float()])"),
    ("ui.position", "db.shape([float(), float()])"),
];

fn code_fences(doc: &str) -> Vec<&str> {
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
    fences
}

/// A parsed top-level entry box: its head ident and its items (the text
/// inside the parentheses).
#[derive(Debug)]
struct Entry {
    head: String,
    items: String,
}

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-'
}

/// Split a fence's text into top-level entry boxes. Errors on unbalanced
/// parens or trailing junk that isn't an entry.
fn parse_entries(text: &str) -> Result<Vec<Entry>, String> {
    let s = text.as_bytes();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < s.len() {
        // skip whitespace and comments between entries
        while i < s.len() && (s[i].is_ascii_whitespace() || starts_comment(s, i)) {
            if starts_comment(s, i) {
                while i < s.len() && s[i] != b'\n' {
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
        if i >= s.len() {
            break;
        }
        // parse head ident
        let head_start = i;
        while i < s.len() && is_ident_char(s[i]) {
            i += 1;
        }
        if head_start == i {
            return Err(format!(
                "unexpected character {:?} at byte {} (expected an entry head ident)",
                s[i] as char, i
            ));
        }
        let head = text[head_start..i].to_string();
        // parse the parenthesized body
        if i >= s.len() || s[i] != b'(' {
            return Err(format!("entry {head}: expected '(' after head ident"));
        }
        let body_start = i + 1;
        let mut depth: i64 = 1;
        let mut in_string = false;
        let mut j = body_start;
        while j < s.len() {
            let c = s[j];
            if in_string {
                if c == b'\\' {
                    j += 1;
                } else if c == b'"' {
                    in_string = false;
                }
            } else {
                match c {
                    b'"' => in_string = true,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            j += 1;
        }
        if depth != 0 {
            return Err(format!("entry {head}: unbalanced parentheses"));
        }
        if in_string {
            return Err(format!("entry {head}: unterminated string literal"));
        }
        entries.push(Entry {
            head,
            items: text[body_start..j].to_string(),
        });
        i = j + 1;
    }
    Ok(entries)
}

fn starts_comment(s: &[u8], i: usize) -> bool {
    i + 1 < s.len() && s[i] == b'/' && s[i + 1] == b'/'
}

/// Collect every ident followed by `(` at top level of `items` (depth 0) —
/// the entry's item heads, skipping string and comment contents.
fn item_heads(items: &str) -> Vec<String> {
    let s = items.as_bytes();
    let mut heads = Vec::new();
    let mut depth: i64 = 0;
    let mut in_string = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if in_string {
            match c {
                b'\\' => i += 1,
                b'"' => in_string = false,
                _ => {}
            }
            i += 1;
            continue;
        }
        match c {
            b'"' => in_string = true,
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'/' if starts_comment(s, i) => {
                while i < s.len() && s[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            _ => {
                if depth == 0 && is_ident_char(c) {
                    let start = i;
                    while i < s.len() && is_ident_char(s[i]) {
                        i += 1;
                    }
                    if i < s.len() && s[i] == b'(' {
                        heads.push(items[start..i].to_string());
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    heads
}

/// Split an entry's items into (head, body) pairs — head ident and the text
/// inside its parentheses — for top-level items only.
fn split_items(items: &str) -> Vec<(String, String)> {
    let s = items.as_bytes();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    let mut depth: i64 = 0;
    let mut in_string = false;
    while i < s.len() {
        let c = s[i];
        if in_string {
            match c {
                b'\\' => i += 1,
                b'"' => in_string = false,
                _ => {}
            }
            i += 1;
            continue;
        }
        match c {
            b'"' => in_string = true,
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'/' if starts_comment(s, i) => {
                while i < s.len() && s[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            _ => {
                if depth == 0 && is_ident_char(c) {
                    let start = i;
                    while i < s.len() && is_ident_char(s[i]) {
                        i += 1;
                    }
                    if i < s.len() && s[i] == b'(' {
                        let head = items[start..i].to_string();
                        let body_start = i + 1;
                        let mut d: i64 = 1;
                        let mut instr = false;
                        let mut j = body_start;
                        while j < s.len() {
                            let b = s[j];
                            if instr {
                                if b == b'\\' {
                                    j += 1;
                                } else if b == b'"' {
                                    instr = false;
                                }
                            } else {
                                match b {
                                    b'"' => instr = true,
                                    b'(' => d += 1,
                                    b')' => {
                                        d -= 1;
                                        if d == 0 {
                                            break;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            j += 1;
                        }
                        out.push((head, items[body_start..j].to_string()));
                        depth = 0;
                        i = j + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Collect every ident followed by `(` in `text`, skipping string and
/// comment contents.
fn referenced_idents(text: &str) -> Vec<String> {
    let s = text.as_bytes();
    let mut idents = Vec::new();
    let mut i = 0;
    let mut in_string = false;
    while i < s.len() {
        let c = s[i];
        if in_string {
            match c {
                b'\\' => i += 1,
                b'"' => in_string = false,
                _ => {}
            }
            i += 1;
            continue;
        }
        match c {
            b'"' => {
                in_string = true;
                i += 1;
            }
            b'/' if starts_comment(s, i) => {
                while i < s.len() && s[i] != b'\n' {
                    i += 1;
                }
            }
            _ => {
                if is_ident_char(c) {
                    let start = i;
                    while i < s.len() && is_ident_char(s[i]) {
                        i += 1;
                    }
                    // a reference is an ident immediately followed by '('
                    if i < s.len() && s[i] == b'(' {
                        idents.push(text[start..i].to_string());
                    }
                } else {
                    i += 1;
                }
            }
        }
    }
    idents
}

fn has_item(entry: &Entry, head: &str) -> bool {
    // item occurrences are idents at item boundaries followed by '('
    referenced_idents(&entry.items).iter().any(|id| id == head)
}

fn lint_glossary() -> Result<(), String> {
    let doc = std::fs::read_to_string(GLOSSARY_PATH)
        .map_err(|e| format!("cannot read {GLOSSARY_PATH}: {e}"))?;

    // The first fence is the entry-format example (uses placeholder idents);
    // every later fence is real entries.
    let fences = code_fences(&doc);
    if fences.len() < 2 {
        return Err("expected at least two code fences (format example + entries)".into());
    }
    let mut entries: Vec<Entry> = Vec::new();
    for fence in &fences[1..] {
        entries.extend(parse_entries(fence)?);
    }
    if entries.is_empty() {
        return Err("no entries parsed from glossary".into());
    }

    let heads: Vec<&str> = entries.iter().map(|e| e.head.as_str()).collect();

    for entry in &entries {
        // 1. db.doc presence
        if !has_item(entry, "db.doc") {
            return Err(format!("entry {} is missing db.doc", entry.head));
        }
        // 2. every top-level item head is a known attr
        for head in item_heads(&entry.items) {
            if !KNOWN_ITEMS.contains(&head.as_str()) {
                return Err(format!(
                    "entry {} uses unknown item head {}()",
                    entry.head, head
                ));
            }
        }
        // 3. ident resolution: every referenced ident is defined
        for ident in referenced_idents(&entry.items) {
            if !heads.contains(&ident.as_str()) {
                return Err(format!(
                    "entry {} references undefined ident {}()",
                    entry.head, ident
                ));
            }
        }
    }

    // 4. type invariants (ADR-0003): membership in db.type, direct or
    // inherited through db.schema.extends, as a transitive closure.
    let mut direct_schemas: HashMap<&str, Vec<String>> = HashMap::new();
    let mut extends_edges: HashMap<&str, Vec<String>> = HashMap::new();
    for entry in &entries {
        for (head, body) in split_items(&entry.items) {
            let refs = referenced_idents(&body);
            match head.as_str() {
                "db.schema" => direct_schemas.entry(entry.head.as_str()).or_default().extend(refs),
                "db.schema.extends" => extends_edges.entry(entry.head.as_str()).or_default().extend(refs),
                _ => {}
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
            if seen.insert(s.clone()) {
                if let Some(next) = extends_edges.get(s.as_str()) {
                    stack.extend(next.iter().cloned());
                }
            }
        }
        false
    };
    for name in TYPE_CAPABLE {
        let entry = entries.iter().find(|e| e.head == *name).ok_or_else(|| {
            format!("type-capable entity {name}() has no glossary entry")
        })?;
        let empty: Vec<String> = Vec::new();
        let schemas = direct_schemas.get(entry.head.as_str()).unwrap_or(&empty);
        let is_type = schemas.iter().any(|s| reaches(s, "db.type"));
        if !is_type {
            return Err(format!(
                "type-capable entity {name}() is not a member of db.type() (directly or via db.schema.extends)"
            ));
        }
    }
    // No reverse check: since db.schema extends db.type, every schema ref is
    // a type expression, so a literal reverse assertion would be vacuous.
    for (name, shape) in MUST_HAVE_SHAPE {
        let entry = entries
            .iter()
            .find(|e| e.head == *name)
            .ok_or_else(|| format!("expected entry {name}() in glossary"))?;
        if !entry.items.contains(shape) {
            return Err(format!("entry {name}() lacks the expected {shape}(...)"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glossary_lint() {
        if let Err(e) = lint_glossary() {
            panic!("glossary lint failed: {e}");
        }
    }

    #[test]
    fn parse_rejects_unbalanced_parens() {
        assert!(parse_entries("foo(db.doc(\"hi\")").is_err());
        assert!(parse_entries("foo(db.doc(\"hi\")))").is_err());
        assert!(parse_entries("foo(db.doc(\"unterminated)").is_err());
    }

    #[test]
    fn parse_accepts_escaped_quotes_in_strings() {
        let entries = parse_entries("clause(db.doc(\"a \\\"clause\\\" box\"))").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].head, "clause");
    }

    #[test]
    fn referenced_idents_skip_strings_and_comments() {
        let refs = referenced_idents("db.doc(\"union(int(), string())\") // box(x())");
        assert_eq!(refs, vec!["db.doc".to_string()]);
    }
}
