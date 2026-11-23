//! Mentaculus CLI: the REPL plus the offline subcommands. The core lives in
//! the library crate (`lib.rs`, ADR-0001's platform-neutral crate); this
//! binary is one of its bindings, the file-backed REPL/session binding.
//! The other is the browser shell's WASM core (ADR-0051).

use mentaculus_slop::*;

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
            let board = args.get(2).map(String::as_str);
            if let Err(e) = runtime::board_demo(path, board) {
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
                "mentaculus: unknown subcommand {other:?} (usage: mentaculus [--log PATH [--dev]] [render-glossary [input [output]] | render-demo [--bless | out.bmp] | board-demo [out.bmp [board-ident]] | mint [file]]; no args starts the REPL)"
            );
            std::process::exit(2);
        }
    }
}
