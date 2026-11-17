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
#[cfg(test)]
mod editor_grammar;
mod emit; // the display-server seam: scene entities → protocol messages (wave 4, 7.2)
#[cfg_attr(not(test), allow(dead_code))] // db/datom wiring is phase ⑤
mod glossary;
mod glossary_html; // the `render-glossary` CLI subcommand
mod idents;
mod interp;
mod lexer;
mod parser;
mod render; // the reference compositor (ADR-0010 harness, wave 4 item 7.2)
#[cfg_attr(not(test), allow(dead_code))] // consumed by doc-test drift checks
mod validator;
mod value;

#[cfg(test)]
mod doc_tests;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {
            if let Err(e) = interp::repl::main_loop() {
                eprintln!("mentaculus: {e}");
                std::process::exit(1);
            }
        }
        Some("render-glossary") => {
            let input = args
                .get(1)
                .map(String::as_str)
                .unwrap_or(validator::GLOSSARY_PATH);
            let output = args
                .get(2)
                .map(String::as_str)
                .unwrap_or(glossary_html::DEFAULT_OUTPUT);
            if let Err(e) = glossary_html::run(input, output) {
                eprintln!("mentaculus: {e}");
                std::process::exit(1);
            }
        }
        Some("render-demo") => match args.get(1).map(String::as_str) {
            Some("--bless") => match emit::check_goldens(true) {
                Ok(report) => {
                    for line in report {
                        println!("{line}");
                    }
                }
                Err(e) => {
                    eprintln!("mentaculus: {e}");
                    std::process::exit(1);
                }
            },
            Some(other) => {
                if let Err(e) = emit::render_eyeball(other) {
                    eprintln!("mentaculus: {e}");
                    std::process::exit(1);
                }
            }
            None => {
                if let Err(e) = emit::render_eyeball("demo.bmp") {
                    eprintln!("mentaculus: {e}");
                    std::process::exit(1);
                }
            }
        },
        Some(other) => {
            eprintln!(
                "mentaculus: unknown subcommand {other:?} (usage: mentaculus [render-glossary [input [output]] | render-demo [--bless | out.bmp]]; no args starts the REPL)"
            );
            std::process::exit(2);
        }
    }
}
