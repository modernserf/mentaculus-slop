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

#[cfg(test)]
mod doc_tests;

fn main() {
    println!("Hello, world!");
}
