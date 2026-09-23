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
    use super::validator::{GLOSSARY_PATH, lint_glossary};

    /// Doc-drift test for the ADR-0007 terminology decisions
    /// (`docs/adr/0007-ids-and-index-model.md`): forbidden index-as-constraint
    /// strings must stay absent from `docs/`, and the decided terminology must
    /// stay present in `docs/database.md`.
    #[test]
    fn doc_drift_terms() {
        let docs_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/docs");
        let mut sources = Vec::new();
        for entry in std::fs::read_dir(docs_dir).expect("docs dir readable") {
            let entry = entry.expect("docs dir entry readable");
            let path = entry.path();
            if path.is_dir() {
                // ADRs may discuss the retired terminology in the past tense;
                // only the living docs are drift-policed.
                continue;
            }
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("can read {}: {e}", path.display()));
            sources.push((path, text));
        }
        assert!(!sources.is_empty(), "found docs to scan");

        // (a) forbidden: index-as-constraint terminology (ADR-0007 retired it)
        let forbidden = ["db.index.unique", "db.index.single"];
        for (path, text) in &sources {
            for banned in forbidden {
                assert!(
                    !text.contains(banned),
                    "{} contains forbidden index-as-constraint string {banned:?} (retired by ADR-0007)",
                    path.display()
                );
            }
        }

        // (b) required decision markers in docs/database.md
        let db_doc = &sources
            .iter()
            .find(|(p, _)| p.ends_with("database.md"))
            .expect("docs/database.md present")
            .1;
        let required = [
            "UUIDv7",
            "db.constraint.unique",
            "db.constraint.one",
            "materialize before assert",
            "index membership and log retention",
        ];
        for marker in required {
            assert!(
                db_doc.contains(marker),
                "docs/database.md is missing required decision marker {marker:?}"
            );
        }

        // (c) DESIGN.md's glossary table must not define index as a constraint
        let design = &sources
            .iter()
            .find(|(p, _)| p.ends_with("DESIGN.md"))
            .expect("docs/DESIGN.md present")
            .1;
        let glossary_table = design
            .split("## Glossary")
            .nth(1)
            .and_then(|rest| rest.split("## Subsystem Docs").next())
            .expect("DESIGN.md glossary table found");
        for banned in ["a constraint attached", "constraint attached to an attr"] {
            assert!(
                !glossary_table.contains(banned),
                "DESIGN.md glossary table contains index-as-constraint language {banned:?}"
            );
        }
    }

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
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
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
