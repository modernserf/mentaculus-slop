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
mod reconcile; // the view runtime's diff half: the reconciler (wave 4 item 7.3)
mod render; // the reference compositor (ADR-0010 harness, wave 4 item 7.2)
#[cfg_attr(not(test), allow(dead_code))] // the browser shell (7.10's WASM binding) consumes it next
mod runtime; // the display driver: the view runtime loop (ADR-0054, wave 4 item 7.12)
mod storage; // the durable log: append-and-replay frame file (ADR-0050, wave 5 item 6.2)
#[cfg_attr(not(test), allow(dead_code))] // consumed by doc-test drift checks
mod validator;
mod value;

#[cfg(test)]
mod doc_tests;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Session flags (ADR-0050's durable wiring): `--log PATH` opens the
    // frame log at PATH (creating it fresh when absent), `--dev` runs the
    // boot-skip dev mode over an existing log (the
    // edit-glossary-and-keep-state loop). Positional subcommands follow.
    let mut log_path: Option<String> = None;
    let mut dev = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dev" => {
                dev = true;
                args.remove(i);
            }
            "--log" => {
                let Some(path) = args.get(i + 1).cloned() else {
                    eprintln!("mentaculus: --log requires a path");
                    std::process::exit(2);
                };
                log_path = Some(path);
                args.remove(i);
                args.remove(i);
            }
            _ => i += 1,
        }
    }
    if dev && log_path.is_none() {
        eprintln!("mentaculus: --dev requires --log PATH (dev mode is a log mode)");
        std::process::exit(2);
    }
    match args.first().map(String::as_str) {
        None => {
            let run = || -> std::io::Result<()> {
                match &log_path {
                    Some(path) => {
                        let machine =
                            interp::machine::Machine::open(std::path::Path::new(path), dev)
                                .map_err(|e| {
                                    std::io::Error::other(format!("cannot open log: {e}"))
                                })?;
                        interp::repl::main_loop_with(machine)
                    }
                    None => interp::repl::main_loop(),
                }
            };
            if let Err(e) = run() {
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
            Some("--bless") => {
                // one decision, both suites: the manifest goldens and the
                // metric-conformance fixtures (7.6)
                let mut report = match emit::check_goldens(true) {
                    Ok(report) => report,
                    Err(e) => {
                        eprintln!("mentaculus: {e}");
                        std::process::exit(1);
                    }
                };
                match render::golden::check_all(true) {
                    Ok(rest) => report.extend(rest),
                    Err(e) => {
                        eprintln!("mentaculus: {e}");
                        std::process::exit(1);
                    }
                }
                for line in report {
                    println!("{line}");
                }
            }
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
        Some("board-demo") => {
            let path = args.get(1).map(String::as_str).unwrap_or("board.bmp");
            if let Err(e) = runtime::board_demo(path) {
                eprintln!("mentaculus: {e}");
                std::process::exit(1);
            }
        }
        Some("mint") => {
            let input = args
                .get(1)
                .map(String::as_str)
                .unwrap_or(validator::GLOSSARY_PATH);
            match glossary::mint_db_ids(std::path::Path::new(input)) {
                Ok(line) => println!("{line}"),
                Err(e) => {
                    eprintln!("mentaculus: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some(other) => {
            eprintln!(
                "mentaculus: unknown subcommand {other:?} (usage: mentaculus [--log PATH [--dev]] [render-glossary [input [output]] | render-demo [--bless | out.bmp] | board-demo [out.bmp] | mint [file]]; no args starts the REPL)"
            );
            std::process::exit(2);
        }
    }
}
