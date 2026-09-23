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
    /// stay present in `docs/database.md`. Extended for ADR-0009
    /// (`docs/adr/0009-explicit-retraction.md`): the retired auto-retraction
    /// phrasing ("retract-on-write") must stay absent from living docs, and the
    /// explicit-retraction phrasing must stay present in `docs/database.md`.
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

        // (a) forbidden: index-as-constraint terminology (ADR-0007 retired it),
        // and the retired database-wide retention phrasing (ADR-0008 replaced
        // it with the per-basis invariant and per-branch reachability), plus
        // the retired auto-retraction phrasing for `db.constraint.one`
        // (ADR-0009 replaced it with explicit retraction, verified at commit)
        let forbidden = [
            "db.index.unique",
            "db.index.single",
            "index membership and log retention",
            "retract-on-write",
        ];
        for (path, text) in &sources {
            for banned in forbidden {
                assert!(
                    !text.contains(banned),
                    "{} contains forbidden retired string {banned:?}",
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
            "index membership of a materialized view and the view's basis are the same decision",
            "retention follows per-branch reachability",
            // ADR-0009: explicit retraction, verified at commit
            "explicit retraction",
            "verified against the basis at commit",
        ];
        for marker in required {
            assert!(
                db_doc.to_lowercase().contains(&marker.to_lowercase()),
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

        // (d) required decision marker in DESIGN.md's open-questions table:
        // row 35 (undo under branching) must reflect the ADR-0009 decision.
        let design_open = design
            .split("## Open Questions")
            .nth(1)
            .and_then(|rest| rest.split("## Architecture Decision Summary").next())
            .expect("DESIGN.md Open Questions table found");
        let row_35 = design_open
            .lines()
            .find(|l| l.starts_with("| 35 |"))
            .expect("DESIGN.md open-questions row 35 present");
        assert!(
            row_35.contains("ADR-0009"),
            "DESIGN.md open-questions row 35 does not reference ADR-0009"
        );
        assert!(
            row_35.starts_with("| 35 | Undo under branching:"),
            "DESIGN.md open-questions row 35 must keep its title"
        );
    }

    /// AC.1 — ADR-0009 (explicit retraction for `db.constraint.one`) exists,
    /// follows the template's section structure, and is listed in DESIGN.md's
    /// ADR index.
    #[test]
    fn adr_0009_recorded() {
        let adr = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/docs/adr/0009-explicit-retraction.md"
        ))
        .expect("docs/adr/0009-explicit-retraction.md exists");
        for heading in ["## Context", "## Decision", "## Consequences"] {
            assert!(
                adr.contains(heading),
                "ADR-0009 is missing template section heading {heading:?}"
            );
        }
        let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
            .expect("can read docs/DESIGN.md");
        assert!(
            design.contains("adr/0009-explicit-retraction.md"),
            "DESIGN.md's ADR index does not list ADR-0009"
        );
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

    /// AC.1 — ADR-0008 (branching transaction log) exists, follows the
    /// template's section structure, and is listed in DESIGN.md's ADR index.
    #[test]
    fn adr_0008_recorded() {
        let adr = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/docs/adr/0008-branching-transaction-log.md"
        ))
        .expect("docs/adr/0008-branching-transaction-log.md exists");
        for heading in ["## Context", "## Decision", "## Consequences"] {
            assert!(
                adr.contains(heading),
                "ADR-0008 is missing template section heading {heading:?}"
            );
        }
        let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
            .expect("can read docs/DESIGN.md");
        assert!(
            design.contains("adr/0008-branching-transaction-log.md"),
            "DESIGN.md's ADR index does not list ADR-0008"
        );
    }

    /// AC.3 — the branching-log vocabulary from ADR-0008 has glossary entries.
    #[test]
    fn glossary_branching_terms() {
        let glossary =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/glossary.md"))
                .expect("can read docs/glossary.md");
        for term in ["commit(", "branch(", "basis(", "checkout("] {
            assert!(
                glossary.contains(term),
                "glossary.md is missing a db-notation entry for {term:?}"
            );
        }
    }

    /// AC.4 — DESIGN.md's consolidated open-questions table stays in sync with
    /// docs/database.md's Open Questions section, checked by key-phrase
    /// matching in both directions (database.md questions must appear in the
    /// table; table rows owned by database.md must appear in database.md).
    #[test]
    fn design_open_questions_sync() {
        let db_doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/database.md"))
            .expect("can read docs/database.md");
        let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
            .expect("can read docs/DESIGN.md");
        let db_open = db_doc
            .split("## Open Questions")
            .nth(1)
            .expect("database.md Open Questions section found");
        let design_open = design
            .split("## Open Questions")
            .nth(1)
            .and_then(|rest| rest.split("## Architecture Decision Summary").next())
            .expect("DESIGN.md Open Questions table found");

        // First two words of a question, lowercased: the key phrase.
        let key = |s: &str| -> String {
            let words: Vec<&str> = s
                .split(|c: char| !c.is_alphanumeric() && c != '/' && c != '-')
                .filter(|w| !w.is_empty())
                .collect();
            words
                .iter()
                .take(2)
                .map(|w| w.to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join(" ")
        };

        // (a) every database.md open question appears in the DESIGN.md table
        for line in db_open.lines().filter(|l| l.starts_with("- **")) {
            let title = line
                .trim_start_matches("- **")
                .split("**")
                .next()
                .expect("bold title found");
            let k = key(title);
            assert!(
                design_open.to_lowercase().contains(&k),
                "DESIGN.md open-questions table is missing database.md question {title:?}"
            );
        }

        // (b) every non-resolved DESIGN.md row owned by database.md appears in
        // database.md's Open Questions
        for line in design_open
            .lines()
            .filter(|l| l.starts_with("| ") && !l.contains("|---"))
        {
            let cells: Vec<&str> = line.split('|').collect();
            if cells.len() < 4 {
                continue;
            }
            let question = cells[2].trim();
            if question.starts_with("**Resolved**") {
                continue;
            }
            if cells[3].trim() != "database.md" {
                continue;
            }
            let k = key(question);
            assert!(
                db_open.to_lowercase().contains(&k),
                "database.md Open Questions is missing DESIGN.md table row {question:?}"
            );
        }
    }
}
