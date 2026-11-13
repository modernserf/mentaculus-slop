//! Drift guard between the VSCode TextMate grammar (`editors/vscode/`) and
//! the lexer (ADR-0042). The grammar's closed word sets must match
//! `lexer::KEYWORDS` and the reserved float literals exactly, and the
//! extension manifest must wire the grammar to `.mnt`. JSON-shape checks
//! only — the highlight behavior itself is tested npm-side with
//! `vscode-tmgrammar-test` (see `editors/vscode/README.md`).

use serde_json::Value;
use std::fs;
use std::path::Path;

const GRAMMAR_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/editors/vscode/syntaxes/mentaculus.tmLanguage.json"
);
const MANIFEST_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/editors/vscode/package.json");

fn load(path: &str) -> Value {
    let text =
        fs::read_to_string(Path::new(path)).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path} is not valid JSON: {e}"))
}

/// The words inside the pattern's leading `(?:…)` alternation, sorted.
fn alternation(pattern: &str) -> Vec<String> {
    let start = pattern
        .find("(?:")
        .expect("pattern carries an (?:…) alternation")
        + 3;
    let end = pattern[start..].find(')').expect("alternation is closed");
    let mut words: Vec<String> = pattern[start..start + end]
        .split('|')
        .map(str::to_string)
        .collect();
    words.sort();
    words
}

#[test]
fn grammar_scope_and_file_type() {
    let grammar = load(GRAMMAR_PATH);
    assert_eq!(grammar["scopeName"], "source.mentaculus");
    assert_eq!(grammar["name"], "Mentaculus");
    let file_types: Vec<&str> = grammar["fileTypes"]
        .as_array()
        .expect("fileTypes is an array")
        .iter()
        .map(|v| v.as_str().expect("fileTypes entries are strings"))
        .collect();
    assert!(
        file_types.contains(&"mnt"),
        "the grammar must claim .mnt files"
    );
}

#[test]
fn grammar_keywords_match_lexer() {
    let grammar = load(GRAMMAR_PATH);
    let pattern = grammar["repository"]["keyword"]["match"]
        .as_str()
        .expect("the #keyword rule keeps its pattern in `match`");
    let mut grammar_words = alternation(pattern);
    let mut lexer_words: Vec<String> = crate::lexer::KEYWORDS
        .iter()
        .map(|s| s.to_string())
        .collect();
    lexer_words.sort();
    grammar_words.sort();
    assert_eq!(
        grammar_words, lexer_words,
        "the TextMate keyword set drifted from lexer::KEYWORDS — the hard-keyword set is closed\n\
         (ADR-0030(5)); a new keyword means a notation ADR and both sides updated together"
    );
}

#[test]
fn grammar_reserved_floats_match_lexer() {
    let grammar = load(GRAMMAR_PATH);
    let pattern = grammar["repository"]["reserved-float"]["match"]
        .as_str()
        .expect("the #reserved-float rule keeps its pattern in `match`");
    assert_eq!(
        alternation(pattern),
        vec!["inf".to_string(), "nan".to_string()],
        "the reserved float literals (ADR-0026(2)) must stay exactly inf and nan on both sides"
    );
}

#[test]
fn manifest_wires_language_and_grammar() {
    let manifest = load(MANIFEST_PATH);
    let languages = manifest["contributes"]["languages"]
        .as_array()
        .expect("contributes.languages is an array");
    assert_eq!(languages.len(), 1, "one language contribution");
    assert_eq!(languages[0]["id"], "mentaculus");
    let extensions: Vec<&str> = languages[0]["extensions"]
        .as_array()
        .expect("extensions is an array")
        .iter()
        .map(|v| v.as_str().expect("extensions entries are strings"))
        .collect();
    assert!(extensions.contains(&".mnt"), "the language must claim .mnt");

    let grammars = manifest["contributes"]["grammars"]
        .as_array()
        .expect("contributes.grammars is an array");
    assert_eq!(grammars.len(), 1, "one grammar contribution");
    assert_eq!(
        manifest["contributes"]["grammars"][0]["language"], "mentaculus",
        "the grammar binds to the mentaculus language id"
    );

    let declared_path = grammars[0]["path"]
        .as_str()
        .expect("grammar path is a string");
    let grammar_file = Path::new(MANIFEST_PATH)
        .parent()
        .expect("manifest has a parent dir")
        .join(declared_path);
    assert!(
        grammar_file.exists(),
        "grammar path {declared_path} must exist relative to the manifest"
    );

    let grammar = load(GRAMMAR_PATH);
    assert_eq!(
        grammars[0]["scopeName"], grammar["scopeName"],
        "manifest and grammar scopeName must agree"
    );
}
