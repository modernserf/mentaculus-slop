//! Mentaculus front end: lexer → parser → DB-notation validator.
//!
//! The glossary lint (glossary open question #17, first slice) now runs over a
//! real parse tree: `validator::lint_glossary` parses the glossary data file
//! `docs/glossary.mnt` with the recursive-descent parser and applies the
//! semantic checks in `validator.rs`. Fence-embedded DB-notation examples in
//! the markdown docs go through `validator::lint_doc_entries`.

#![cfg_attr(not(test), allow(dead_code))] // pipeline is test-driven for now

mod ast;
mod db;
mod glossary;
mod idents;
mod lexer;
mod parser;
mod validator;
mod value;

#[cfg(test)]
mod doc_tests;

fn main() {
    println!("Hello, world!");
}
