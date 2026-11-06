//! Mentaculus: concrete-syntax front end (lexer → parser) + the prototype
//! interpreter (ADR-0022).
//!
//! The glossary lint (glossary open question #17, first slice) runs over a
//! real parse tree: `validator::lint_glossary` parses the glossary data file
//! `docs/glossary.mnt` with the recursive-descent parser and applies the
//! semantic checks in `validator.rs`. Fence-embedded DB-notation examples in
//! the markdown docs go through `validator::lint_doc_entries`.
//!
//! The interpreter pipeline (parse → lower → DFS machine → printer) is wired
//! into the CLI REPL (`interp::repl::main_loop`, ADR-0022(a)); the
//! database-backed subsystems are still test-only until later phases wire
//! them in, hence the scoped dead-code allowances below.

mod ast;
mod db;
#[cfg_attr(not(test), allow(dead_code))] // db/datom wiring is phase ⑤
mod glossary; // loaded via the REPL's `:load <path>` and the doc tests
mod idents;
mod interp;
mod lexer;
mod parser;
#[cfg_attr(not(test), allow(dead_code))] // consumed by doc-test drift checks
mod validator;
mod value;

#[cfg(test)]
mod doc_tests;

fn main() {
    if let Err(e) = interp::repl::main_loop() {
        eprintln!("mentaculus: {e}");
        std::process::exit(1);
    }
}
