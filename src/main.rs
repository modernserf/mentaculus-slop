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
    // edit-stdlib-and-keep-state loop). Positional subcommands follow.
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
            let output = args
                .get(2)
                .map(String::as_str)
                .unwrap_or(glossary_html::DEFAULT_OUTPUT);
            let result = match args.get(1).map(String::as_str) {
                Some(input) => glossary_html::run(input, output),
                None => glossary_html::run_stdlib(output),
            };
            if let Err(e) = result {
                eprintln!("mentaculus: {e}");
                std::process::exit(1);
            }
        }
        Some("render-demo") => match args.get(1).map(String::as_str) {
            Some("--bless") => {
                // one decision: the manifest goldens (the metric-conformance
                // byte fixtures retired with the harness face, ADR-0107)
                match emit::check_goldens(true) {
                    Ok(report) => {
                        for line in report {
                            println!("{line}");
                        }
                    }
                    Err(e) => {
                        eprintln!("mentaculus: {e}");
                        std::process::exit(1);
                    }
                }
            }
            Some(other) => {
                if let Err(e) = emit::render_eyeball(other) {
                    eprintln!("mentaculus: {e}");
                    std::process::exit(1);
                }
            }
            None => {
                if let Err(e) = emit::render_eyeball("demo.png") {
                    eprintln!("mentaculus: {e}");
                    std::process::exit(1);
                }
            }
        },
        Some("board-demo") => {
            let path = args.get(1).map(String::as_str).unwrap_or("board.png");
            let board = args.get(2).map(String::as_str);
            if let Err(e) = runtime::board_demo(path, board) {
                eprintln!("mentaculus: {e}");
                std::process::exit(1);
            }
        }
        Some("format") => {
            // `format [--check] <path>...`: rewrite `.mnt` files in place,
            // or with `--check` report drifted files and exit nonzero.
            let mut check = false;
            let mut paths: Vec<String> = Vec::new();
            for a in args.iter().skip(1) {
                match a.as_str() {
                    "--check" => check = true,
                    other => paths.push(other.to_string()),
                }
            }
            if paths.is_empty() {
                eprintln!("mentaculus: format requires at least one file path");
                std::process::exit(2);
            }
            let mut drifted = false;
            for path in paths {
                let src = match std::fs::read_to_string(&path) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("mentaculus: cannot read {path}: {e}");
                        std::process::exit(1);
                    }
                };
                let formatted = match formatter::format_source(&src) {
                    Ok(f) => f,
                    Err(e) => {
                        eprintln!("mentaculus: {path}: {e}");
                        std::process::exit(1);
                    }
                };
                if formatted != src {
                    drifted = true;
                    if check {
                        println!("{path}");
                    } else if let Err(e) = std::fs::write(&path, formatted) {
                        eprintln!("mentaculus: cannot write {path}: {e}");
                        std::process::exit(1);
                    }
                }
            }
            if check && drifted {
                std::process::exit(1);
            }
        }
        Some("lint") => {
            // `lint [--deny <rule>|all] [--list] [files…]`: warnings by
            // default, denied (promoted to errors, nonzero exit) on request;
            // no files means the stdlib corpus plus demo.
            let mut deny = lint::DenySet::default();
            let mut list = false;
            let mut files: Vec<String> = Vec::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--list" => list = true,
                    "--deny" => {
                        let Some(spec) = args.get(i + 1).cloned() else {
                            eprintln!("mentaculus: --deny requires a rule name or 'all'");
                            std::process::exit(2);
                        };
                        i += 1;
                        for name in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                            if name == "all" {
                                deny.all = true;
                            } else if lint::is_rule(name) {
                                deny.rules.insert(name.to_string());
                            } else {
                                eprintln!("mentaculus: unknown lint rule {name:?}");
                                std::process::exit(2);
                            }
                        }
                    }
                    other if other.starts_with("--deny=") => {
                        let spec = &other["--deny=".len()..];
                        for name in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                            if name == "all" {
                                deny.all = true;
                            } else if lint::is_rule(name) {
                                deny.rules.insert(name.to_string());
                            } else {
                                eprintln!("mentaculus: unknown lint rule {name:?}");
                                std::process::exit(2);
                            }
                        }
                    }
                    other => files.push(other.to_string()),
                }
                i += 1;
            }
            if list {
                for rule in lint::rules() {
                    println!("{} — {}", rule.name, rule.description);
                }
            } else {
                let inputs: Vec<(String, std::path::PathBuf)> = if files.is_empty() {
                    lint::default_corpus_files()
                } else {
                    files
                        .into_iter()
                        .map(|f| (f.clone(), std::path::PathBuf::from(f)))
                        .collect()
                };
                let mut failed = false;
                for (display, path) in inputs {
                    let src = match std::fs::read_to_string(&path) {
                        Ok(s) => s,
                        Err(e) => {
                            eprintln!("mentaculus: cannot read {display}: {e}");
                            std::process::exit(1);
                        }
                    };
                    for mut d in lint::lint_file(&path, &src) {
                        if d.severity == diag::Severity::Warning && deny.denies(&d.rule) {
                            d.severity = diag::Severity::Error;
                        }
                        if d.severity == diag::Severity::Error {
                            failed = true;
                        }
                        println!("{}", diag::render(&d, &display, &src));
                    }
                }
                if failed {
                    std::process::exit(1);
                }
            }
        }
        Some("mint") => {
            let Some(input) = args.get(1).map(String::as_str) else {
                eprintln!("mentaculus: mint requires a file path");
                std::process::exit(2);
            };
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
                "mentaculus: unknown subcommand {other:?} (usage: mentaculus [--log PATH [--dev]] [format [--check] <file>... | render-glossary [input [output]] | render-demo [--bless | out.png] | board-demo [out.png [board-ident]] | lint [--deny <rule>|all] [--list] [files...] | mint <file>]; no args starts the REPL)"
            );
            std::process::exit(2);
        }
    }
}
