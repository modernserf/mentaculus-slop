//! The CLI REPL (ADR-0022(f)): the top level is a predicate; solutions are
//! enumerated interactively with `;`, REPL reporting rules are SWI-flavored
//! and the tokens are the language's own control values (language.md "Values
//! as control"):
//!
//! - success prints one `name = value` line per named top-level var (display
//!   order; still-unbound vars render `name = _`), `ok()` only when there are
//!   no named vars;
//! - failure prints `fail()` alone (bindings from a failed conjunction are
//!   discarded — each ask starts from an empty subst);
//! - a dispatch miss throws the standard `db.error.does_not_exist` box and
//!   prints `Error: <head>/<arity> does not exist` (ADR-0022(d) as amended
//!   2026-11-05); every throw reaching the root is wrapped in
//!   `db.error.unhandled` first (ADR-0022(h) — the boundary wrap; the
//!   kernel returns the raw payload), then rendered through the printer's
//!   native message table (ADR-0016's computed-message stand-in), falling
//!   back to plain data rendering for non-standard values.
//!
//! `:load <path>` bootstraps data: the file is parsed with the glossary
//! loader and committed to the session database as one atomic transaction,
//! its `db.ident` datoms synced into the ident table.
//!
//! `run_session` factors I/O so tests drive it; `main_loop` wires
//! stdin/stdout.

use crate::db::Datom;
use crate::interp::machine::Machine;
use crate::interp::{lower, printer};
use crate::value::Value;
use std::io::{BufRead, Write};

/// Run a REPL session over `input`, writing every byte (prompts, `log`
/// output, solution lines, errors) to `out`.
pub fn run_session(input: impl BufRead, out: &mut dyn Write) -> std::io::Result<()> {
    run_session_with(Machine::new(), input, out)
}

/// A session over a caller-built machine — the durable path (`Machine::open`,
/// ADR-0050): the log is loaded before the first prompt and every commit
/// appends its frame.
pub fn run_session_with(
    mut machine: Machine,
    mut input: impl BufRead,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    let mut buffer = String::new();
    let mut at_main_prompt = true;
    loop {
        prompt(out, if at_main_prompt { "> " } else { "| " })?;
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(()); // EOF exits
        }
        if at_main_prompt {
            let trimmed = line.trim();
            if trimmed == ":quit" || trimmed == ":q" {
                return Ok(());
            }
            if trimmed == ":load" || trimmed.starts_with(":load ") {
                let path = trimmed.strip_prefix(":load").unwrap_or("").trim();
                match load_file(&mut machine, path) {
                    Ok(msg) => writeln!(out, "{msg}")?,
                    Err(msg) => writeln!(out, "Error: {msg}")?,
                }
                continue;
            }
            if trimmed.is_empty() {
                continue; // blank line → re-prompt
            }
        }
        buffer.push_str(&line);
        if needs_continuation(&buffer) {
            at_main_prompt = false;
            continue;
        }
        at_main_prompt = true;
        evaluate(&mut input, &mut machine, &buffer, out)?;
        buffer.clear();
    }
}

/// Wire stdin/stdout.
pub fn main_loop() -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    run_session(stdin.lock(), &mut stdout.lock())
}

/// Wire stdin/stdout over a durable session (ADR-0050).
pub fn main_loop_with(machine: Machine) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    run_session_with(machine, stdin.lock(), &mut stdout.lock())
}

fn prompt(out: &mut dyn Write, p: &str) -> std::io::Result<()> {
    out.write_all(p.as_bytes())?;
    out.flush()
}

/// Evaluate one completed buffer: parse, lower, enumerate solutions with the
/// `;` protocol.
fn evaluate(
    input: &mut dyn BufRead,
    machine: &mut Machine,
    src: &str,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    let items = match crate::parser::parse_top(src) {
        Ok(items) => items,
        Err(errors) => {
            let first = &errors[0];
            let (line, col) = line_col(src, first.span.start);
            writeln!(out, "Error: {} (line {line}, col {col})", first.message)?;
            return Ok(());
        }
    };
    let attrs = machine.checkout.recorded_attr_ids();
    let (predicate, named) = match lower::lower_with_attrs(&items, &mut machine.idents, &attrs) {
        Ok(result) => result,
        Err(e) => {
            writeln!(out, "Error: {e}")?;
            return Ok(());
        }
    };
    let mut sols = machine.ask(predicate, named);
    loop {
        match sols.next() {
            Some(Ok(sol)) => {
                for line in sols.take_emitted() {
                    out.write_all(line.as_bytes())?;
                }
                if sol.bindings.is_empty() {
                    writeln!(out, "ok()")?;
                } else {
                    for (name, v) in &sol.bindings {
                        // ADR-0030(7): the label renders in canonical source
                        // form — stropped when not bare-eligible (the value
                        // renderer's rule; unrenderable names fall back to
                        // the raw name — a label, never re-parsed)
                        let label =
                            printer::render_ident_name(name).unwrap_or_else(|| name.to_string());
                        writeln!(out, "{label} = {}", printer::render(v, sols.idents()))?;
                    }
                }
                // ` ? ` + read: `;` → next solution; anything else or EOF → stop
                prompt(out, " ? ")?;
                let mut answer = String::new();
                if input.read_line(&mut answer)? == 0 {
                    return Ok(());
                }
                if !answer.trim_start().starts_with(';') {
                    return Ok(());
                }
            }
            Some(Err(v)) => {
                for line in sols.take_emitted() {
                    out.write_all(line.as_bytes())?;
                }
                // The root boundary wrap (ADR-0022(h) + ADR-0044 decision 4):
                // the thrown value becomes db.error.unhandled(payload); an
                // unmatched use arrives as the reserved bubble marker, which
                // unwraps so the SENT PREDICATE is the payload (decision 4's
                // rendering — "forgot the handler" stays loud, with the send
                // in slot 0). Either way it renders through the seeded
                // message clauses — a standard error's own message, a
                // non-standard payload bare (ADR-0048's message-table
                // migration). The wrap is a boundary concern: the kernel
                // returns the raw payload (a future programmatic boundary
                // does the same wrap). Emitted-log drain stays ahead of the
                // Error line (global evaluation order).
                let payload = crate::interp::machine::unmatched_use_payload(&v);
                let wrapped = Value::box_(crate::idents::id("db.error.unhandled"), vec![payload]);
                for line in sols.take_emitted() {
                    out.write_all(line.as_bytes())?;
                }
                drop(sols);
                let msg = machine
                    .standard_error_message(&wrapped)
                    .unwrap_or_else(|| printer::render_display(&wrapped, &machine.idents));
                writeln!(out, "Error: {msg}")?;
                return Ok(());
            }
            None => {
                for line in sols.take_emitted() {
                    out.write_all(line.as_bytes())?;
                }
                // nothing at all, or `;` exhausted the stream
                writeln!(out, "fail()")?;
                return Ok(());
            }
        }
    }
}

/// Multi-line continuation heuristic: the accumulated buffer is heuristically
/// incomplete when
///
/// - brackets are unbalanced (`(`/`[`/`{`),
/// - a string is unterminated (odd unescaped `"` count),
/// - the buffer ends with `::`, or
/// - it contains a `::` or a `try` with no `end` after it (unterminated
///   clause literal or try block — without this the first line parse-fails
///   before the construct closes; ADR-0030(6) added `try` to the count).
///
/// Each `::` and each `try` consumes exactly one `end` of its own, so the
/// buffer is incomplete while `colon_colons + try_count > ends`. String and
/// comment contents are skipped so quotes and brackets inside them don't
/// count; `end`/`try` are counted as tokens, not substrings.
fn needs_continuation(buf: &str) -> bool {
    let b = buf.as_bytes();
    let n = b.len();
    let (mut i, mut depth, mut in_string) = (0usize, 0i32, false);
    let mut colon_colons = 0usize;
    let mut tries = 0usize;
    let mut ends = 0usize;
    let mut ends_with_coloncolon = false;
    while i < n {
        let c = b[i];
        if in_string {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_string = false;
                ends_with_coloncolon = false;
            }
            i += 1;
            continue;
        }
        match c {
            b'"' => {
                in_string = true;
                ends_with_coloncolon = false;
                i += 1;
            }
            b'/' if i + 1 < n && b[i + 1] == b'/' => {
                while i < n && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                ends_with_coloncolon = false;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                ends_with_coloncolon = false;
                i += 1;
            }
            b':' if i + 1 < n && b[i + 1] == b':' => {
                colon_colons += 1;
                ends_with_coloncolon = true;
                i += 2;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_') {
                    i += 1;
                }
                if &buf[start..i] == "end" {
                    // a stropped ident (`` `end` ``) is a name, not the token
                    if start == 0 || b[start - 1] != b'`' {
                        ends += 1;
                    }
                } else if &buf[start..i] == "try" {
                    if start == 0 || b[start - 1] != b'`' {
                        tries += 1;
                    }
                }
                ends_with_coloncolon = false;
            }
            _ => {
                if !c.is_ascii_whitespace() && c != b',' {
                    ends_with_coloncolon = false;
                }
                i += 1;
            }
        }
    }
    depth > 0 || in_string || colon_colons + tries > ends || ends_with_coloncolon
}

/// `:load <path>` — the session database's bootstrap path: parse the file
/// with the glossary loader and commit the whole file as one atomic
/// transaction (`glossary::load_glossary_into`), then sync the committed
/// `db.ident` datoms into the session ident table — the same walk
/// `Machine::new` does at boot. That sync is what lets names *written*
/// after the load resolve to the loaded entities (ADR-0023(a)'s third sync
/// point; resolution and rendering both flow from the same records), and
/// loaded names render by name (`e = int()`, not `<box:…>`).
///
/// Re-loading mints fresh ids (the loader's `id_existing` resolves records
/// first — pending map → core idents → stored `db.ident` datoms — so
/// re-loads re-mint only names the database has never seen); the fresh ids
/// gain their denotations through this same sync walk.
///
/// Known corner, accepted (ADR-0023(d)): like the boot walk, this walk reads
/// EAVT order (entity, then tx), so a name fork's post-load winner is
/// last-*by-entity-order*, which can differ from the in-session
/// last-*writer* — a fork's winner may flip across a `:load`.
fn load_file(machine: &mut Machine, path: &str) -> Result<String, String> {
    if path.is_empty() {
        return Err("usage: :load <path>".to_string());
    }
    // A directory loads every `.mnt` file inside it, sorted, as one combined
    // multi-source transaction (the `:load mnt/stdlib` dev loop); a file loads
    // as one source. Cross-file references resolve regardless of order
    // because the loader runs one shared pass 1 then one shared pass 2.
    let path_obj = std::path::Path::new(path);
    let mut sources: Vec<(String, String)> = Vec::new();
    if path_obj.is_dir() {
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(path_obj)
            .map_err(|e| format!("cannot read directory {path}: {e}"))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "mnt"))
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(format!("no .mnt files in {path}"));
        }
        for file in files {
            let text = std::fs::read_to_string(&file)
                .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            sources.push((file.display().to_string(), text));
        }
    } else {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        sources.push((path.to_string(), text));
    }
    let refs: Vec<crate::glossary::Source<'_>> = sources
        .iter()
        .map(|(p, t)| crate::glossary::Source {
            path: p.as_str(),
            text: t.as_str(),
        })
        .collect();
    // the session basis is the transaction's target: the loaded datoms land
    // in machine.checkout directly, so subsequent reads see them. The
    // load's command is its provenance — the loaded path (ADR-0049
    // decision 5: the operator typed it; the record stays universal).
    let provenance = crate::value::Value::string(path.to_string());
    let summary = match crate::glossary::load_sources_into(
        &mut machine.db,
        &mut machine.checkout,
        &refs,
        Some(provenance),
        crate::db::TxStamp::Fresh,
    ) {
        Ok(summary) => summary,
        Err(e) => return Err(format_load_error(&e, &sources)),
    };
    let ident_datoms: Vec<Datom> = machine
        .checkout
        .datoms(None, Some(crate::idents::DB_IDENT), None)
        .collect();
    for d in ident_datoms {
        if let Ok(name) = d.value.resolve_string() {
            machine.idents.register_entity(d.entity, name);
        }
    }
    Ok(format!(
        "loaded {path}: {} entries minted, {} anonymous, {} datoms, one transaction",
        summary.entities_minted, summary.entities_anonymous, summary.datoms_inserted
    ))
}

fn format_load_error(e: &crate::glossary::LoadError, sources: &[(String, String)]) -> String {
    let at = |path: Option<&str>, span: crate::lexer::Span, message: String| -> String {
        let text = path
            .and_then(|p| sources.iter().find(|(sp, _)| sp == p))
            .or_else(|| sources.first())
            .map(|(_, t)| t.as_str())
            .unwrap_or("");
        let (line, col) = line_col(text, span.start);
        match path {
            Some(p)
                if sources.len() > 1
                    || p != sources.first().map(|(p, _)| p.as_str()).unwrap_or("") =>
            {
                format!("{p}: {message} (line {line}, col {col})")
            }
            _ => format!("{message} (line {line}, col {col})"),
        }
    };
    match e {
        crate::glossary::LoadError::Parse(errors) => {
            let first = &errors[0];
            at(None, first.span, first.message.clone())
        }
        crate::glossary::LoadError::InSource { path, error } => match error.as_ref() {
            crate::glossary::LoadError::Parse(errors) => {
                let first = &errors[0];
                at(Some(path), first.span, first.message.clone())
            }
            inner => match inner.position() {
                Some(span) => at(Some(path), span, inner.message()),
                None => inner.message(),
            },
        },
        _ => match e.position() {
            Some(span) => at(None, span, e.message()),
            None => e.message(),
        },
    }
}

/// Byte offset → 1-based (line, column), over the accumulated buffer.
pub(crate) fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let off = offset.min(src.len());
    let before = &src[..off];
    let line = before.matches('\n').count() + 1;
    let col = match before.rfind('\n') {
        Some(idx) => off - idx,
        None => off + 1,
    };
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive a session, splitting input into lines and feeding them one at a
    /// time (exercises the reader exactly as the interactive loop would).
    fn session(input: &str) -> String {
        let mut out = Vec::new();
        run_session(input.as_bytes(), &mut out).expect("session failed");
        String::from_utf8(out).expect("output was not utf-8")
    }

    /// Drive a session over an existing (durable) machine.
    fn session_on(machine: Machine, input: &str) -> String {
        let mut out = Vec::new();
        run_session_with(machine, input.as_bytes(), &mut out).expect("session failed");
        String::from_utf8(out).expect("output was not utf-8")
    }

    #[test]
    fn durable_session_persists_across_restarts() {
        // ADR-0050's dev loop, end to end through the REPL: session 1 loads
        // a definition file; the definition dispatches. Session 2 (fresh
        // machine, same log, correctness mode) dispatches it with no :load —
        // the log alone. Session 3 (dev mode) re-boots from source and
        // replays the user frames — same state, and a logged commit from
        // session 1 rides along.
        let dir = std::env::temp_dir().join(format!(
            "mentaculus-repl-durable-{}",
            uuid::Uuid::now_v7().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("session.mntlog");
        let fixture = dir.join("dbl.mnt");
        std::fs::write(
            &fixture,
            "db.doc(db.id(\"6a140000-0000-4000-8000-0000000000f0\") db.doc(\"the doc attr\"))\npredicate(db.doc(\"g\"))\ndbl(db.id(\"6a140000-0000-4000-8000-0000000000f1\") db.doc(\"doubling\") [out, n]:: out = n + n end)\n",
        )
        .unwrap();

        let machine = Machine::open(&log, false).unwrap();
        let out = session_on(
            machine,
            &format!(":load {}\ndbl(o, 21)\n:quit\n", fixture.display()),
        );
        assert!(out.contains("o = 42"), "{out}");

        // session 2: correctness mode — no :load, the log alone
        let machine = Machine::open(&log, false).unwrap();
        let out = session_on(machine, "dbl(o, 21)\n:quit\n");
        assert!(out.contains("o = 42"), "{out}");

        // session 3: dev mode — boot from source, replay the user frames;
        // the definition dispatches and a fresh query answers (the `?`
        // continuation prompt eats any further input lines, so one query
        // per session)
        let machine = Machine::open(&log, true).unwrap();
        let out = session_on(machine, "dbl(o, 3)\n:quit\n");
        assert!(out.contains("o = 6"), "{out}");

        // the machine's writes landed too: one frame per committed tx
        let (frames, _) = crate::storage::FrameLog::open(&log).unwrap();
        // Boot 1..3 + the :load + the five dbl/2 calls... the calls only
        // read; the commits are exactly the load and (per session) none
        assert_eq!(frames.len(), 4, "boot triple + the :load");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn phase5_acceptance_transcript() {
        // The phase-5 plan's predicate transcript, run against one session: state
        // persists across entries (each entry after the first reads state
        // written by earlier ones). One recorded deviation from the plan's
        // text, at the catch entry: the plan expects the re-assert of sea's
        // own `2` to violate `db.constraint.unique` and be caught — but db.rs
        // pins the opposite (its test: "the pre-declaration holder re-
        // asserting its own value is not a collision"; the TxError doc:
        // unique requires the pair go "unclaimed by any OTHER entity post-
        // tx"). db.rs is this phase's pinned, untouched substrate, so the
        // entry's transact succeeds and the handler never runs; the solution
        // reports the handler head's (enclosing-scope) vars unbound. The
        // caught-throw behavior itself is pinned by the machine-level
        // unique_constraint test (a NEW claimant is rejected and caught).
        // A second presentational deviation: the plan's transcript shows only
        // the `out = ...` line per db.query solution, but the pattern's named
        // variables are also named top-level vars (lowering names every ident
        // in an entry) and, being pattern-local (decision 6: they flow out
        // only through out), report unbound — the REPL's standing named-var
        // reporting prints them as `_` lines after the out line.
        let input = concat!(
            "db.transact(_, [[sky(), db.ident(), \"sky\"], [sea(), db.ident(), \"sea\"], ",
            "[sky(), color.background(), 1], [sea(), color.background(), 2], ",
            "[sky(), color.foreground(), 10], [sea(), color.foreground(), 20]])\n",
            "\n",
            "db.datom(e, color.background(), 1)\n",
            "\n",
            "db.datom(sky(), color.background(), 1)\n",
            "\n",
            "db.datom(sky(), color.background(), 2)\n",
            "db.datom(e, color.background(), v)\n",
            ";\n;\n",
            "db.query(out, [db.datom(e, color.background(), v), db.datom(e, color.foreground(), 10)])\n",
            "\n",
            "db.query(out, [db.datom(e, color.background(), v), db.datom(e, color.foreground(), f)])\n",
            ";\n;\n",
            "db.query(out, [db.datom(_, color.background(), v)])\n",
            ";\n;\n",
            "ident(out, name):: db.datom(id, db.ident(), name), out = id end\n",
            "\n",
            "ident(e, \"sky\")\n",
            "\n",
            "db.datom(e, db.ident(), \"sea\")\n",
            "\n",
            "db.transact(_, [[color.background(), db.constraint(), db.constraint.unique()], ",
            "[color.background(), db.index(), db.index.avet()]])\n",
            "\n",
            "db.datom(e, color.background(), 1)\n",
            "\n",
            "db.datom(e, color.background(), v)\n",
            ";\n;\n",
            "db.transact(_, [[magenta(), db.ident(), \"magenta\"], [magenta(), color.background(), 2]])\n",
            "catch(db.error.constraint(en, at, c):: log(c) end, [db.transact(_, [[sea(), color.background(), 2]])])\n",
            "\n",
            "db.retract(_, [[sea(), color.background(), 2]])\n",
            "\n",
            "db.transact(_, [[magenta(), db.ident(), \"magenta\"], [magenta(), color.background(), 2]])\n",
            "\n",
            "db.datom(e, color.background(), 2)\n",
            "\n",
            "x = 5, db.transact(_, [[sea(), color.background(), y]])\n",
        );
        let expected = concat!(
            "> ",
            // entry 1: one transaction, six triples (ok(): no named vars)
            "ok()\n ? ",
            "> ",
            // entry 2: (attr, value) before any AVET declaration — AEVT
            // range + value filter
            "e = sky()\n ? ",
            "> ",
            "ok()\n ? ",
            "> ",
            "fail()\n> ",
            // entry 5: attr-only shape, AEVT range streaming in entity order
            // (sky's uuid sorts before sea's)
            "e = sky()\nv = 1\n ? ",
            "e = sea()\nv = 2\n ? ",
            "fail()\n> ",
            // entry 6: the planner's only permutation — the (attr, value)
            // pattern (fg, literal 10) plans ahead of the attr-only pattern.
            // The pattern vars are top-level named but pattern-local: the
            // reported `_` lines (see the deviation note above)
            "out = {e => sky(), v => 1}\ne = _\nv = _\n ? ",
            "> ",
            // entry 7: the join with three pattern-local variables;
            // first-occurrence key order
            "out = {e => sky(), v => 1, f => 10}\ne = _\nv = _\nf = _\n ? ",
            "out = {e => sea(), v => 2, f => 20}\ne = _\nv = _\nf = _\n ? ",
            "fail()\n> ",
            // entry 8: placeholders excluded from out (v is reported unbound)
            "out = {v => 1}\nv = _\n ? ",
            "out = {v => 2}\nv = _\n ? ",
            "fail()\n> ",
            // entry 9: the resolution vocabulary as a user clause (no
            // db.ident builtin — the high layer is user space, ADR-0021)
            "ok()\n ? ",
            "> ",
            "e = sky()\n ? ",
            "> ",
            "e = sea()\n ? ",
            "> ",
            // entry 11: AVET + unique declared on color.background in one tx
            "ok()\n ? ",
            "> ",
            // entry 12: ADR-0039 backfills AVET on declaration, so sky's
            // pre-declaration 1 is visible to the (attr, value) shape
            "e = sky()\n ? ",
            "> ",
            // entry 13: attr-only still sees both rows
            "e = sky()\nv = 1\n ? ",
            "e = sea()\nv = 2\n ? ",
            "fail()\n> ",
            // entry 14: the unique-constraint throw — the retro-indexed AVET
            // sees sea's pre-declaration 2
            "Error: constraint violation: db.constraint.unique() on color.background()\n> ",
            // entry 15, with the recorded deviation above: succeeds, so the
            // handler never runs and the pattern's vars stay unbound
            "en = _\nat = _\nc = _\n ? ",
            "> ",
            // entries 16–18: the retract-retry cycle
            "ok()\n ? ",
            "> ",
            "ok()\n ? ",
            "> ",
            // magenta's 2 was asserted after the AVET declaration: visible
            "e = magenta()\n ? ",
            "> ",
            // the non-ground throw: assert never binds
            "Error: type mismatch: expected ground, received var\n> ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn phase4_acceptance_transcript() {
        // The phase-4 plan's predicate transcript, verbatim (`;` continues at the
        // ` ? ` prompt; blank lines stop single-solution entries; the plan
        // elides the prompts).
        let input = concat!(
            "catch(bar(message):: log(\"B\") end, [log(\"A\"), throw(bar(\"error\")), ",
            "log(\"unreachable\")]), log(\"C\")\n",
            "\n",
            "catch(err:: log(err) end, [throw(42)])\n",
            "\n",
            "catch(bar(a, b):: log([a, b]) end, [catch(bar(m):: log(m) end, ",
            "[throw(bar(1, 2)), log(\"no\")]), log(\"mid\")]), log(\"outer\")\n",
            "\n",
            "catch(bar(m):: fail() end, [throw(bar(1))]), log(\"after\")\n",
            "catch(bar(m):: range.to(k, 1, m), log(k) end, [throw(bar(3))]), log(\"after\")\n",
            ";\n;\n",
            "catch(bar(m):: x = m end, [try throw(bar(9)) then x = 1 else x = 2 end, ",
            "log(\"never\")]), log(x)\n",
            "\n",
            "q(l):: l = [x for range.to(x, 1, 3), throw(bar(x))] end\n",
            "\n",
            "catch(bar(m):: log(m) end, [q(l)])\n",
            "\n",
            "l = [x for catch(err:: x = 99 end, [throw(\"no\")])]\n",
            "\n",
            "catch(db.error.type_mismatch(e, r):: log(r) end, [z = 1 + y(), fail()])\n",
            "\n",
            "throw(\"boom\")\n",
            "throw(db.error.not_found(foo()))\n",
            "throw(db.error.wrapped(\"ctx\", db.error.type_mismatch(\"int\", \"string\")))\n",
            "x = 1 + foo()\n",
            "nope(1)\n",
            "x = 3037000500 * 3037000500\n",
        );
        let expected = concat!(
            "> ",
            // entry 1: language.md's A, B, C — handler runs with the thrown
            // bindings, control resumes after the catch block
            "A\nB\nC\nmessage = \"error\"\n ? ",
            "> ",
            // entry 2: the ADR-0016 catch-all
            "42\nerr = 42\n ? ",
            "> ",
            // entry 3: bubbling past the arity-mismatched inner handler;
            // the inner pattern stays unbound (m = _)
            "[1, 2]\nouter\na = 1\nb = 2\nm = _\n ? ",
            "> ",
            // entry 4: handler failure — no solution line, fail()
            "fail()\n> ",
            // entry 5: handler backtracking; post-catch predicates re-run per
            // solution; range.to(k, 1, 3) is half-open → k = 1, 2. The pinned
            // effect-boundary schedule (ADR-0045 decisions 2/5): the k=1
            // branch logs, its parked k=2 sibling steps at the boundary, then
            // the two continuations (after) — logs batch ahead of the
            // branch-ordered solutions.
            "1\n2\nafter\nafter\nm = 3\nk = 1\n ? ",
            "m = 3\nk = 2\n ? ",
            "fail()\n> ",
            // entry 6: throw over the soft cut — else suppressed; the
            // handler body writes the enclosing x
            "9\nm = 9\nx = 9\n ? ",
            "> ",
            // entries 7–9: throws crossing collect boundaries
            "ok()\n ? ",
            "> ",
            "1\nm = 1\nl = _\n ? ",
            "> ",
            "l = [99]\n ? ",
            "> ",
            // entry 10: exact-case matching on a standard error value
            "box\ne = \"number\"\nr = \"box\"\nz = _\n ? ",
            "> ",
            // the error entries: the new rendering — unhandled/boom, the
            // not_found payload, wrapped's inner message, type mismatch's
            // message (changed from the data rendering), does-not-exist and
            // overflow UNCHANGED
            "Error: boom\n> ",
            "Error: not found: foo()\n> ",
            "Error: type mismatch: expected int, received string\n> ",
            "Error: type mismatch: expected number, received box\n> ",
            "Error: nope/1 does not exist\n> ",
            "Error: integer overflow in *\n> ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn multi_line_catch_handler_via_continuation() {
        // the `::`-without-`end` heuristic covers multi-line handlers
        let input = concat!(
            "catch(bar(m)::\n",
            "log(m)\n",
            "end, [throw(bar(\"hi\"))])\n",
            "\n",
        );
        let expected = "> | | hi\nm = \"hi\"\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn multi_line_try_block_via_continuation() {
        // ADR-0030(6): the try count joins the continuation heuristic — a
        // multi-line block entry accumulates until its `end`, and a stropped
        // `` `try` ``/`` `end` `` does not count as a token
        let input = concat!("try\n", "x = 1\n", "and\n", "y = 2\n", "end\n", "\n");
        let expected = "> | | | | x = 1\ny = 2\n ? > ";
        assert_eq!(session(input), expected);
        let input = "`try` = 5\n\n`try`\n\n";
        let expected = "> `try` = 5\n ? > `try` = _\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn caught_throw_yields_a_solution_never_an_error_line() {
        // emitted logs drain before the solution line; a caught throw is a
        // solution, not an Error line
        let input = "catch(err:: log(err) end, [log(\"before\"), throw(7)])\n\n";
        let expected = "> before\n7\nerr = 7\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn unmatched_use_renders_the_sent_predicate_at_the_boundary() {
        // ADR-0044 decision 4: the reserved bubble marker unwraps at the
        // root boundary — db.error.unhandled carries the SENT predicate in
        // slot 0 (the sent box renders display-style, non-standard payload
        // bare). A catch in scope must not intercept it (channels stay
        // separate), so the wrap happens with the catch still enclosing.
        let input = "catch(err:: log(err) end, [use(nope(1))])\n";
        let expected = "> Error: nope(1)\n> ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn provided_log_shadows_the_base_handler_at_the_repl() {
        // ADR-0044 decision 3 end-to-end: the user provide intercepts the
        // send innermost-first; the handler's own log send skips self (the
        // servicing exclusion) and reaches the native base handler. The
        // handler head's pattern var is enclosing-scope, so the solution
        // reports x = 5 (the intercepted value, never printed by the base).
        let input = "provide(log(x):: log(\"user\") ok() end, [log(5)])\n\n";
        let expected = "> user\nx = 5\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn collect_while_binds_result_and_final_state_at_the_repl() {
        // T1.3 surface round-trip: the bounded collection is one solution
        // binding both outputs; the stop escape renders nothing.
        let input =
            "collect_while(result, final, 0, [s0, x, s]:: s0 < 3, x = s0, s = s0 + 1 end)\n\n";
        let expected = "> result = [0, 1, 2]\nfinal = 3\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn provided_random_shadows_the_base_handler_at_the_repl() {
        // T1.5 end-to-end (ADR-0018 decision 4): the deterministic handler
        // scoped over the body; both spellings draw from it; the value
        // flows to the solution bindings through the splice.
        let input = "provide(random(x):: x = 0.42 end, [random(a), use(random(b))])\n\n";
        // The handler head's pattern var is enclosing-scope too, so it joins
        // the solution report (the provided_log_shadows precedent).
        let expected = "> x = 0.42\na = 0.42\nb = 0.42\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn random_and_uuid_now_draw_at_the_repl() {
        // T1.5 surface round-trip: the base handlers draw through the
        // channel; the uuid box renders as the <box:id> placeholder (the
        // standing printer exemption — box-literal syntax cannot denote a
        // uuid box, ADR-0019 decision 4).
        let input = "use(random.in_range(d, range.to(0, 6))), int(d)\n\nuse(uuid.now(id))\n\n";
        let out = session(input);
        assert!(out.contains("d = "), "die-roll solution line: {out}");
        assert!(out.contains("id = <box:"), "uuid box line: {out}");
    }

    #[test]
    fn phase3_acceptance_transcript() {
        // The phase-3 plan's predicate transcript, verbatim (`;` continues at the
        // ` ? ` prompt; blank lines stop single-solution entries; the plan
        // elides the prompts).
        let input = concat!(
            "squares = [n * n for range.to(n, 1, 4)]\n",
            "\n",
            "big = [x for range.to(x, 1, 10), x > 7]\n",
            "\n",
            "none = [x for fail()]\n",
            "\n",
            "sums = [a + b for range.to(a, 1, 3), range.to(b, 1, 3)]\n",
            "\n",
            "m = {x => x * x for range.to(x, 1, 4)}\n",
            "\n",
            "s = {x for range.to(x, 1, 4)}\n",
            "\n",
            "list.collect(l, [x]:: range.through(x, 1, 3) end), log(l)\n",
            "\n",
            "range.to(y, 1, 3), l = [x for range.to(x, 1, 3)]\n",
            ";\n;\n",
            "classify(x, out):: try x > 0 then out = \"pos\" else out = \"nonpos\" end end\n",
            "\n",
            "classify(5, r)\n",
            "\n",
            "classify(-3, r)\n",
            "\n",
            "classify(0, r)\n",
            "\n",
            "both(x, y):: try range.to(x, 1, 3) then y = x * 10 else y = 0 end end\n",
            "\n",
            "both(x, y)\n",
            ";\n;\n",
            "range.to(z, 1, 3), try fail() then q = 1 else q = z end\n",
            ";\n;\n",
            "apply([n], range.to(0, 3))\n",
            ";\n;\n;\n",
            "r = range.to(0, 3), apply([n], r)\n",
            ";\n;\n;\n",
            "apply([choice, 1, 2], [x, y, z]:: x = z end)\n",
            "\n",
            "try range.to(a, 1, 3) and b = a * a end\n",
            ";\n;\n",
            "count(n):: try n > 0 then log(n), count(n - 1) else ok() end end\n",
            "\n",
            "count(2)\n",
            "\n",
            "string.concat(out, \"foo\", \"bar\"), log(out)\n",
            "\n",
            "list.collect(l, range.to(x, 1, 3))\n",
        );
        let expected = concat!(
            "> ",
            "squares = [1, 4, 9]\n ? ",
            "> ",
            "big = [8, 9]\n ? ",
            "> ",
            "none = []\n ? ",
            "> ",
            "sums = [2, 3, 3, 4]\n ? ",
            "> ",
            "m = {1 => 1, 2 => 4, 3 => 9}\n ? ",
            "> ",
            "s = {1, 2, 3}\n ? ",
            "> ",
            "[1, 2, 3]\nl = [1, 2, 3]\n ? ",
            "> ",
            "y = 1\nl = [1, 2]\n ? ",
            "y = 2\nl = [1, 2]\n ? ",
            "fail()\n> ",
            "ok()\n ? ",
            "> ",
            "r = \"pos\"\n ? ",
            "> ",
            "r = \"nonpos\"\n ? ",
            "> ",
            "r = \"nonpos\"\n ? ",
            "> ",
            "ok()\n ? ",
            "> ",
            "x = 1\ny = 10\n ? ",
            "x = 2\ny = 20\n ? ",
            "fail()\n> ",
            "z = 1\nq = 1\n ? ",
            "z = 2\nq = 2\n ? ",
            "fail()\n> ",
            "n = 0\n ? ",
            "n = 1\n ? ",
            "n = 2\n ? ",
            "fail()\n> ",
            "r = range.to(0, 3)\nn = 0\n ? ",
            "r = range.to(0, 3)\nn = 1\n ? ",
            "r = range.to(0, 3)\nn = 2\n ? ",
            "fail()\n> ",
            "choice = 2\n ? ",
            "> ",
            "a = 1\nb = 1\n ? ",
            "a = 2\nb = 4\n ? ",
            "fail()\n> ",
            "ok()\n ? ",
            "> ",
            "2\n1\nok()\n ? ",
            "> ",
            // (bindings render with the writeq renderer, so the string
            // quotes — the plan's transcript elides the quotes)
            "foobar\nout = \"foobar\"\n ? ",
            "> ",
            // phase ④: standard errors render through the native message
            // table (the data rendering was pinned "until standard error
            // rendering lands in ④")
            "Error: type mismatch: expected predicate, received box\n",
            "> ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn multi_line_comprehension_definition_via_continuation() {
        // a named definition whose body uses a comprehension, typed across
        // the continuation prompt (the `::`-without-`end` heuristic). The
        // comprehension's free variables are clause-local (the plan pin):
        // its bounds must be self-contained — a clause-parameter reference
        // (`range.to(x, 1, n)`) would be a fresh, never-bound var in the
        // desugared inner clause and enumerate forever.
        let input = concat!(
            "squares(out)::\n",
            "out = [x * x for range.to(x, 1, 4)]\n",
            "end\n",
            "\n",
            "squares(l)\n",
            "\n",
        );
        let expected = "> | | ok()\n ? > l = [1, 4, 9]\n ? > ";
        assert_eq!(session(input), expected);
    }

    fn session_loaded(input: &str) -> String {
        let glossary = crate::validator::read_stdlib_text().unwrap();
        let machine = crate::glossary::load_machine_with(&[&glossary]);
        session_on(machine, input)
    }

    #[test]
    fn phase2_acceptance_transcript() {
        // The phase-2 plan's predicate transcript, verbatim. (History: the plan's
        // original drafting wrote the small-number enumeration examples as
        // if `range.to`'s ceiling were inclusive; ADR-0017 §1 pins it
        // half-open — [min, max) — and the plan's own `range.to(3, 1, 3)` →
        // fail() line and overflow example agree, so the plan was corrected
        // to the sources below: upto(3, x) for 0, 1, 2; range.to(x, 1, 4)
        // for 1, 2, 3; range.to(0, 11) for n = 9 then n = 10.)
        let input = concat!(
            "double(x, y):: y = x + x end\n",
            "\n", // Enter at the ` ? ` prompt stops the single-solution entry
            "double(3, y)\n",
            "\n",
            "double(3, 6)\n",
            "\n",
            "upto(n, out):: range.to(out, 0, n) end\n",
            "\n",
            "upto(3, x)\n;\n;\n;\n",
            "range.to(x, 1, 4), log(x)\n;\n;\n;\n",
            "r = range.to(0, 11), range(n, r), n > 8\n;\n;\n",
            "range.to(3, 1, 3)\n",
            "range.through(3, 1, 3)\n",
            "\n",
            "nope(1)\n",
        );
        let expected = concat!(
            "> ",
            "ok()\n ? ", // the double definition (blank line stops it)
            "> ",
            "y = 6\n ? ", // (blank stops)
            "> ",
            "ok()\n ? ", // (blank stops)
            "> ",
            "ok()\n ? ", // (blank stops)
            "> ",
            "x = 0\n ? ",
            "x = 1\n ? ",
            "x = 2\n ? ",
            "fail()\n> ", // (reads range.to(x, 1, 4), log(x))
            // The pinned effect-boundary schedule (ADR-0045 decisions 2/5):
            // each branch's log emits at its boundary; the parked siblings
            // step before the sender resumes, so the three logs batch ahead
            // of the branch-ordered solutions (x = 1 is the sender's, [1]
            // sorts first).
            "1\n2\n3\nx = 1\n ? ",
            "x = 2\n ? ",
            "x = 3\n ? ",
            "fail()\n> ", // (reads r = ...)
            "r = range.to(0, 11)\nn = 9\n ? ",
            "r = range.to(0, 11)\nn = 10\n ? ",
            "fail()\n> ", // (reads range.to(3, 1, 3))
            "fail()\n> ", // (reads range.through(3, 1, 3))
            "ok()\n ? ",  // (blank stops)
            "> ",
            "Error: nope/1 does not exist\n",
            "> ",
        );
        assert_eq!(session_loaded(input), expected);
    }

    #[test]
    fn multi_line_named_definition_via_continuation() {
        // the continuation heuristic keeps `::`-without-`end` buffers open;
        // the body arrives on later lines
        let input = "double(x, y)::\ny = x + x\nend\n\ndouble(3, y)\n";
        let expected = "> | | ok()\n ? > y = 6\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn redefinition_then_call_in_one_session() {
        // replace semantics: the second definition wins (REPL reconsult)
        let input = concat!(
            "d(x, y):: y = x + x end\n",
            "\n",
            "d(3, y)\n",
            "\n",
            "d(x, y):: y = x * x end\n",
            "\n",
            "d(3, y)\n",
        );
        let expected = "> ok()\n ? > y = 6\n ? > ok()\n ? > y = 9\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn builtin_headed_definition_is_a_lowering_error() {
        let input = "log(x):: ok() end\n";
        assert_eq!(session(input), "> Error: log/1 is a builtin\n> ");
    }

    #[test]
    fn undefined_call_prints_the_does_not_exist_error() {
        let input = "nope(1)\n";
        assert_eq!(session(input), "> Error: nope/1 does not exist\n> ");
    }

    #[test]
    fn acceptance_transcript() {
        // The plan's predicate transcript, verbatim (answers to the ` ? ` prompts
        // are blank lines; the plan's transcript elides the prompts).
        let input = concat!(
            "log(\"Hello, world!\")\n",
            "\n",
            "x = 1 + 2\n",
            "\n",
            "x = 3, x < 5\n",
            "\n",
            "x = 3, x > 5\n",
            "x = 1, y = x + 2\n",
            "\n",
            "oops(1)\n",
            "log([1, 2, 3])\n",
            "\n",
        );
        let expected = concat!(
            "> ",
            "Hello, world!\nok()\n ? ",
            "> ",
            "x = 3\n ? ",
            "> ",
            "x = 3\n ? ",
            "> ",
            "fail()\n",
            "> ",
            "x = 1\ny = 3\n ? ",
            "> ",
            "Error: oops/1 does not exist\n",
            "> ",
            "[1, 2, 3]\nok()\n ? ",
            "> ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn later_bound_vars_render_inside_earlier_structures() {
        // the reported regression: `a = foo(b, b), b = 2` used to print
        // `a = foo(_, _)` — solution display must deep-resolve
        let input = "a = foo(b, b), b = 2\n\n";
        assert_eq!(session(input), "> a = foo(2, 2)\nb = 2\n ? > ");
    }

    #[test]
    fn multi_line_clause_literal_uses_continuation_prompt() {
        // `[x]::` ends the line mid-clause (continuation), `log(x)` leaves
        // the `::` unterminated (continuation), `end` completes it. The
        // clause is inert data in phase 1: it registers no top-level predicates,
        // so the solution is a bare `ok()` — the body's `log(x)` never runs.
        let input = "[x]::\nlog(x)\nend\n\n";
        let expected = "> | | ok()\n ? > ";
        assert_eq!(session(input), expected);
    }

    #[test]
    fn semicolon_enumerates_and_exhaustion_prints_fail() {
        // With only deterministic builtins, `ok(), ok()` has one solution:
        // `;` exhausts the stream → fail() right after the answer
        let input = "ok()\n;\n";
        assert_eq!(session(input), "> ok()\n ? fail()\n> ");
        // stopping with anything else, or EOF at the ` ? ` prompt, returns
        // to the main prompt (then EOF there exits)
        let input = "ok()\nn\n";
        assert_eq!(session(input), "> ok()\n ? > ");
        let input = "ok()\n";
        assert_eq!(session(input), "> ok()\n ? > ");
    }

    #[test]
    fn type_mismatch_throw_renders_the_error_box() {
        // phase ④: the standard case's message, not the data rendering
        let input = "x = 1, x < [2]\n";
        assert_eq!(
            session(input),
            "> Error: type mismatch: expected number, received box\n> "
        );
    }

    #[test]
    fn division_computes_float() {
        // ADR-0026(3): `//3` dispatches the IEEE division builtin — always
        // float, so `1 / 2` is 0.5 and `6 / 2` is 3.0
        let input = "x = 1 / 2\n";
        assert_eq!(session(input), "> x = 0.5\n ? > ");
    }

    #[test]
    fn bytes_literals_bind_and_print_canonically() {
        // ADR-0027: the literal binds; the printer emits the canonical
        // form — lowercase, separators gone (input `$dead_beef` prints
        // `$deadbeef`)
        assert_eq!(session("x = $dead_beef\n"), "> x = $deadbeef\n ? > ");
        // the runtime check accepts its type and fails another
        assert_eq!(session("bytes($6869)\n"), "> ok()\n ? > ");
        assert_eq!(session("bytes(\"hi\")\n"), "> fail()\n> ");
    }

    #[test]
    fn parse_errors_report_line_and_col() {
        // the parser's end-of-input span is the last token's end (here: the
        // trailing separator), rendered over the accumulated buffer
        let input = "x =\n";
        assert_eq!(
            session(input),
            "> Error: expected an expression, found end of input (line 2, col 1)\n> "
        );
        // a genuinely multi-line parse error: the offset is computed over
        // the whole accumulated buffer (line 3), not the last line
        let input = "[x]::\n@\nend\n";
        assert_eq!(
            session(input),
            "> | | Error: unexpected token \"end\" (line 3, col 1)\n> "
        );
    }

    #[test]
    fn string_utf8_binds_bytes_and_text() {
        // the canonical bytes↔text pair: encode prints the canonical
        // literal, decode reads the ok/fail value reading (glossary
        // string.utf8.*)
        assert_eq!(
            session("string.utf8.encode(out, \"hi\")\n"),
            "> out = $6869\n ? > "
        );
        assert_eq!(
            session(
                "string.utf8.decode(out, $e2 86 92)\n"
                    .replace(" ", "")
                    .as_str()
            ),
            "> out = ok(\"→\")\n ? > "
        );
        assert_eq!(
            session("string.utf8.decode(out, $ff)\n"),
            "> out = fail()\n ? > "
        );
    }

    #[test]
    fn bytes_operations_transcribe() {
        // the bytes operation family (ADR-0028): slice over a `$`-literal,
        // byte-at as an int, the checked hex decode binding ok(bytes)
        assert_eq!(
            session("bytes.slice(out, $a9f4f00f, 2, 4)\n"),
            "> out = $f00f\n ? > "
        );
        assert_eq!(session("bytes.at(out, $6869, 1)\n"), "> out = 105\n ? > ");
        assert_eq!(
            session("bytes.hex.decode(out, \"6869\")\n"),
            "> out = ok($6869)\n ? > "
        );
    }

    #[test]
    fn quit_commands_exit() {
        assert_eq!(session(":quit\n"), "> ");
        assert_eq!(session(":q\n"), "> ");
        assert_eq!(session(""), "> ");
    }

    #[test]
    fn load_command_populates_the_session_db_and_queries_it() {
        // `:load` commits the real glossary as one transaction, syncs the
        // minted db.ident datoms into the ident table, and the data is then
        // queryable through the documented db.ident indirection: resolve a
        // name to its entity first, then use that entity as an attr. (The
        // loader mints fresh UUIDv7 ids, so a *written* name like `db.doc()`
        // — lowered to the recomputed v5 id — never matches a loaded attr;
        // the database's db.ident record is the only resolution path,
        // matching glossary.rs's module doc.) The rendered solution —
        // `doc => db.doc()`, `t => int()` — proves the ident sync: unsynced
        // entities render `<box:…>`.
        let input = format!(
            ":load {}\n\
             db.query(out, [db.datom(doc, db.ident(), \"db.doc\"), \
             db.datom(t, db.ident(), \"int\"), db.datom(t, doc, v)])\n\
             \n\
             db.datom(e, db.ident(), \"int\")\n\
             \n\
             :quit\n",
            crate::validator::STDLIB_DIR
        );
        let out = session(&input);
        assert!(
            out.starts_with(&format!("> loaded {}: ", crate::validator::STDLIB_DIR)),
            "got: {out}"
        );
        // exact counts stay unpinned: the glossary is a living doc and the
        // loader's summary line moves with it. Same stance for the doc
        // value's prose (it is the glossary's business): the pin carries
        // its head and tail, the solution's structure carries the ident-sync
        // proof (`doc => db.doc()`, `t => int()` — unsynced entities render
        // `<box:…>`).
        assert!(
            out.contains(&concat!(
                "out = {doc => db.doc(), t => int(), v => [text.para([\"a signed integer. Overloaded by arity"
            )),
            "got: {out}"
        );
        assert!(
            out.contains(&concat!(
                "so the check is order-sensitive.\"])]}\n",
                "doc = _\n",
                "t = _\n",
                "v = _\n",
                " ? > e = int()\n ? > "
            )),
            "got: {out}"
        );
    }

    #[test]
    fn load_stamps_the_path_as_its_command() {
        // ADR-0049 decisions 3/5: a boundary-internal write stamps its
        // subject — the `:load`'s provenance is the loaded path, so undo and
        // tooling read what the operator pulled in. (Engine-internal loads —
        // tests, fixtures — carry no command; absence is the marker.)
        let mut machine = Machine::new();
        load_file(&mut machine, crate::validator::STDLIB_DIR).expect("load failed");
        let stamped: Vec<&Datom> = machine
            .db
            .datoms()
            .filter(|d| d.attribute == crate::idents::DB_TX_COMMAND)
            .collect();
        assert_eq!(stamped.len(), 1);
        assert_eq!(
            stamped[0].value,
            Value::string(crate::validator::STDLIB_DIR.to_string())
        );
    }

    #[test]
    fn load_reports_read_and_parse_errors() {
        let out = session(":load /nonexistent/data.mnt\n:quit\n");
        assert!(
            out.starts_with("> Error: cannot read /nonexistent/data.mnt: "),
            "got: {out}"
        );
        // bare `:load` prints usage
        let out = session(":load\n:quit\n");
        assert_eq!(out, "> Error: usage: :load <path>\n> ");
    }

    #[test]
    fn loaded_clause_dispatches_end_to_end() {
        // ADR-0025 acceptance: the glossary's example.double — a plain
        // DB-notation entity whose predicate() attr is a clause — loads, then
        // dispatches as a user-defined predicate; and the idempotent loader
        // means a re-load leaves the call working (the edited-clause replace
        // path keeps exactly one predicate() datom on the entity)
        let input = format!(
            ":load {}\n\
             example.double(out, 21)\n\
             \n\
             :load {}\n\
             \n\
             example.double(out, 21)\n\
             \n\
             :quit\n",
            crate::validator::STDLIB_DIR,
            crate::validator::STDLIB_DIR
        );
        let out = session(&input);
        assert_eq!(out.matches("out = 42\n").count(), 2, "got: {out}");
    }

    #[test]
    fn query_join_resumes_past_a_single_row_first_pattern() {
        // Regression (found loading the glossary): the odometer used to
        // re-enter at level 0 on resume, so once the first pattern's rows
        // were consumed the join declared exhaustion even while deeper
        // levels still had pending rows — one solution, then fail(). The
        // planner ranks the one-row (attr, value) pattern first, so P1
        // matches once while P2 matches three: all three must enumerate.
        let input = concat!(
            "db.transact(_, [[x(), db.ident(), \"x\"], [x(), color.background(), 1], ",
            "[x(), color.background(), 2]])\n",
            "\n",
            "db.query(out, [db.datom(e, db.ident(), \"x\"), db.datom(e, a, v)])\n",
            ";\n;\n;\n",
            ":quit\n",
        );
        let expected = concat!(
            "> ok()\n ? > ",
            // P2's rows stream in EAVT order: color.background's uuid sorts
            // before db.ident's, the duplicate value adjacent
            "out = {e => x(), a => color.background(), v => 1}\ne = _\na = _\nv = _\n ? ",
            "out = {e => x(), a => color.background(), v => 2}\ne = _\na = _\nv = _\n ? ",
            "out = {e => x(), a => db.ident(), v => \"x\"}\ne = _\na = _\nv = _\n ? ",
            "fail()\n> ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn phase6_goal_transcript_resolves_through_the_table() {
        // The phase-6 plan's predicate transcript: after `:load`, a written name
        // denotes what the database says it denotes — `db.datom(value(),
        // db.doc(), v)` resolves BOTH slots through the session ident
        // table's forward map (pre-phase-6 this query found zero rows: the
        // written names recomputed UUIDv5 ids matching nothing stored). The
        // manual `db.ident` indirection stays working (it is user space,
        // ADR-0021) but stops being the only path: the round-trip probe
        // `db.datom(value(), db.ident(), "value")` succeeds on the same
        // resolution. The probe entity is `value`, not `int`: the runtime
        // type-check predicates made int/string/map/box reserved heads
        // (ADR-0023(c)) — their written forms pin to the UUIDv5 derivation
        // and a loaded db.ident record cannot re-point them, so the
        // database-says story only holds for unreserved names. The `loaded
        // …` line is asserted by prefix only — the counts stay unpinned
        // (the glossary is a living doc; the phase-⑤ test's deliberate
        // stance).
        let input = format!(
            ":load {}\n\
             db.query(out, [db.datom(value(), db.doc(), v)])\n\
             ;\n\
             db.datom(value(), db.ident(), \"value\")\n\
             \n\
             :quit\n",
            crate::validator::STDLIB_DIR
        );
        let out = session(&input);
        assert!(
            out.starts_with(&format!("> loaded {}: ", crate::validator::STDLIB_DIR)),
            "got: {out}"
        );
        // the doc value's prose is the living glossary's business — head and
        // tail pinned, middle unpinned (the same stance as the counts)
        assert!(
            out.contains("> out = {v => [text.para([\"An immutable datum"),
            "got: {out}"
        );
        assert!(
            out.ends_with(&concat!(
                "conforms to \", text.link(value()), \".\"])]}\n",
                "v = _\n",
                " ? fail()\n",
                "> ok()\n",
                " ? > "
            )),
            "got: {out}"
        );
    }

    #[test]
    fn create_by_writing_then_post_record_resolution() {
        // ADR-0023(b)'s fallback in its pre-record form stays intact (the
        // phase-⑤ canary): the literal `x()` lowers BEFORE any record
        // exists — UUIDv5 derivation — and the record in the same
        // transaction names that same entity, so everything already working
        // is unchanged. New pin, the post-record form: a later
        // `db.datom(x(), db.ident(), "x")` succeeds — the forward map now
        // carries the record, and it points at the entity the derivation
        // already denoted.
        let input = concat!(
            "db.transact(_, [[x(), db.ident(), \"x\"], [x(), color.background(), 1]])\n",
            "\n",
            "db.datom(x(), a, v)\n",
            ";\n;\n",
            "db.datom(x(), db.ident(), \"x\")\n",
            "\n",
            ":quit\n",
        );
        let expected = concat!(
            "> ok()\n ? > ",
            // entity-bound shape, EAVT order: color.background's uuid sorts
            // before db.ident's
            "a = color.background()\nv = 1\n ? ",
            "a = db.ident()\nv = \"x\"\n ? ",
            "fail()\n> ",
            "ok()\n ? > ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn database_wins_the_fork_orphans_pre_record_datoms() {
        // ADR-0023(d), the behavior flip this phase exists for: write
        // `foo()` first (datoms land on the derivation), then record
        // "foo" on a fresh entity — the name re-points (last-writer-wins;
        // renames are metadata edits) and `foo()` resolves to the NEW
        // entity. The pre-record datoms are orphaned: reachable by explicit
        // id, not by the name (under the old rule the last probe
        // succeeded). The query's `e` binds the record holder, which
        // renders `foo()` — the database's record wins rendering too.
        let input = concat!(
            "db.transact(_, [[foo(), color.background(), 1]])\n",
            "\n",
            "db.datom(foo(), color.background(), 1)\n",
            "\n",
            "db.transact(_, [[bar(), db.ident(), \"foo\"]])\n",
            "\n",
            "db.datom(foo(), color.background(), 1)\n",
            "\n",
            "db.query(out, [db.datom(e, db.ident(), \"foo\")])\n",
            "\n",
            ":quit\n",
        );
        let expected = concat!(
            "> ok()\n ? > ",
            // pre-record: the derivation still resolves and holds the datom
            "ok()\n ? > ",
            // the record lands
            "ok()\n ? > ",
            // the flip: foo() now denotes the fresh entity, which has no
            // color.background datom — the derivation's datom is orphaned
            // (exhaustion returns to the main prompt, which then consumes
            // the blank line: two prompts before the next entry)
            "fail()\n> > ",
            // the name resolves to the record holder
            "out = {e => foo()}\ne = _\n ? > ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn retract_and_re_point_follow_the_record() {
        // ADR-0023(d) retract sync: retraction of `(e, db.ident, name)`
        // drops the mapping (mutual guard — the maps must still map to each
        // other) and the name falls back to its derivation. No data datoms
        // are ever written under "n" pre-record: the fallback re-reaches any
        // such pre-record datoms, so the probes below stay clean. Sequence:
        // record "n" on its own derivation, retract (probe fails — no
        // record → v5 derivation, which no longer carries an ident datom),
        // re-assert "n" on a fresh entity (n() follows it: sees its data),
        // retract-only (n() falls back and yields no rows), while the
        // holder entity keeps its data under its own name.
        let input = concat!(
            "db.transact(_, [[n(), db.ident(), \"n\"]])\n",
            "\n",
            "db.datom(n(), db.ident(), \"n\")\n",
            "\n",
            "db.retract(_, [[n(), db.ident(), \"n\"]])\n",
            "\n",
            "db.datom(n(), db.ident(), \"n\")\n",
            "\n",
            "db.transact(_, [[m(), db.ident(), \"n\"], [m(), color.background(), 7]])\n",
            "\n",
            "db.datom(n(), color.background(), v)\n",
            "\n",
            "db.retract(_, [[m(), db.ident(), \"n\"]])\n",
            "\n",
            "db.datom(n(), color.background(), v)\n",
            "\n",
            "db.datom(m(), color.background(), 7)\n",
            "\n",
            ":quit\n",
        );
        let expected = concat!(
            "> ok()\n ? > ",
            // the record names the derivation itself
            "ok()\n ? > ",
            // retract drops the mutual mapping…
            "ok()\n ? > ",
            // …so the probe falls back to the derivation, whose ident datom
            // is gone (fail() + the consumed blank line → two prompts)
            "fail()\n> > ",
            // re-point: "n" now names m's entity…
            "ok()\n ? > ",
            // …and n() follows it
            "v = 7\n ? > ",
            // retract-only: n() falls back again, no rows (no data was ever
            // written under the derivation)
            "ok()\n ? > ",
            "fail()\n> > ",
            // the holder keeps its data under its own name
            "ok()\n ? > ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn reserved_name_record_renders_but_never_hijacks() {
        // ADR-0023(c): a `db.ident` record claiming a reserved name stores
        // and renders (reverse map keeps its database-wins semantics — the
        // `e = db.datom()` rendering below is the ADR's cosmetic confusion,
        // pinned here) but never drives resolution: `db.datom(…)` still
        // dispatches the builtin (the probe below IS a db.datom dispatch),
        // and db.query's pattern-head check still sees the pinned UUIDv5
        // derivation — `db.datom(e, db.datom(), v)` plans as a pattern and
        // fails with zero rows, never a does-not-exist throw (which a
        // hijacked head would have produced).
        let input = concat!(
            "db.transact(_, [[imposter(), db.ident(), \"db.datom\"]])\n",
            "\n",
            "db.datom(e, db.ident(), \"db.datom\")\n",
            "\n",
            "db.query(out, [db.datom(e, db.datom(), v)])\n",
            "\n",
            ":quit\n",
        );
        let expected = concat!(
            "> ok()\n ? > ",
            // stored and rendered — by the shadow record's name
            "e = db.datom()\n ? > ",
            // zero rows, never a throw: the pattern head is still the v5 pin
            "fail()\n> > ",
        );
        assert_eq!(session(input), expected);
    }

    #[test]
    fn blank_line_reprompts() {
        // initial prompt, then one per blank line
        assert_eq!(session("\n\n\nok()\n\n"), "> > > > ok()\n ? > ");
    }

    #[test]
    fn continuation_heuristic_cases() {
        assert!(needs_continuation("foo("));
        assert!(needs_continuation("foo(a, [1, 2"));
        assert!(needs_continuation("{a => 1"));
        assert!(!needs_continuation("foo(a, [1, 2])"));
        assert!(needs_continuation("x = \"unterminated"));
        assert!(!needs_continuation("x = \"closed \\\" quote\""));
        // a quote inside a comment must not count
        assert!(!needs_continuation("x = 1 // don't"));
        assert!(!needs_continuation("x = \"a(\" // ( "));
        assert!(needs_continuation("[x]::"));
        assert!(needs_continuation("[x]:: g(x)"));
        assert!(!needs_continuation("[x]:: g(x) end"));
        assert!(!needs_continuation("[x]:: g(x) end, y = 1"));
        // `end` inside an identifier is not the keyword
        assert!(needs_continuation("[x]:: endgame(x)"));
        // a second `::` after a closed clause still awaits its own `end`
        assert!(!needs_continuation("[x]:: g(x) end"));
        assert!(needs_continuation("[x]:: g(x) end [y]::"));
    }

    #[test]
    fn line_col_from_byte_offset() {
        assert_eq!(line_col("abc", 0), (1, 1));
        assert_eq!(line_col("abc", 2), (1, 3));
        assert_eq!(line_col("ab\ncd", 4), (2, 2));
        assert_eq!(line_col("ab\ncd", 3), (2, 1));
        // offsets past the end clamp
        assert_eq!(line_col("ab", 99), (1, 3));
    }
}
