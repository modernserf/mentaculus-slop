//! Mentaculus front end: lexer → parser → DB-notation validator.
//!
//! The glossary lint (glossary open question #17, first slice) now runs over a
//! real parse tree: `validator::lint_glossary` parses `docs/glossary.md`'s
//! entry fences with the recursive-descent parser and applies the semantic
//! checks in `validator.rs`.

#![cfg_attr(not(test), allow(dead_code))] // pipeline is test-driven for now

mod ast;
mod lexer;
mod parser;
mod validator;

fn main() {
    println!("Hello, world!");
}

#[cfg(test)]
mod tests {
    use super::validator::{lint_glossary, GLOSSARY_PATH};

    /// AC.4 — the validator passes on the current glossary through the new
    /// parser pipeline.
    #[test]
    fn glossary_lint() {
        if let Err(e) = lint_glossary() {
            panic!("glossary lint failed: {e}");
        }
    }

    /// AC.6 — no legacy string-scanner symbols remain in `src/main.rs`
    /// (read-own-source pattern, same as reading GLOSSARY_PATH).
    #[test]
    fn no_legacy_scanners() {
        let src = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/main.rs"
        ))
        .expect("can read own source");
        // assembled so this very list doesn't trip the check
        let banned = [
            format!("parse_{}", "entries"),
            format!("item_{}", "heads"),
            format!("split_{}", "items"),
            format!("referenced_{}", "idents"),
            format!("has_{}", "item"),
            concat!("MUST_HAVE", "_SHAPE").to_string(),
        ];
        for banned in banned {
            assert!(
                !src.contains(banned.as_str()),
                "legacy scanner symbol {banned} still present in src/main.rs"
            );
        }
        // keep GLOSSARY_PATH referenced from main too
        assert!(GLOSSARY_PATH.ends_with("glossary.md"));
    }
}
