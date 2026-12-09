//! Doc-drift and doc-sync tests, consolidated here to keep `parser.rs`
//! focused on language syntax and `main.rs` on the binary. Each test pins an
//! invariant between `docs/` and the code:
//!
//! - doc examples must parse (`parses_language_doc_examples`,
//!   `parses_db_notation_examples`);
//! - the consolidated open-questions table must stay in sync with the owning
//!   docs, and the ADR index must list every ADR file
//!   (`open_questions_table_sync`, `design_open_questions_sync`);
//! - decided ADRs must be recorded and their terminology retired / required
//!   (`doc_drift_terms`, `adr_0008_recorded`, `adr_0009_recorded`,
//!   `adr_0012_recorded`, `adr_0013_recorded`, `adr_0014_recorded`,
//!   `adr_0015_recorded`);
//! - the glossary must lint and carry required vocabulary (`glossary_lint`,
//!   `glossary_branching_terms`).

use crate::ast::{Ast, MapItem};
use crate::interp::machine::Solution;
use crate::parser::parse_top;
use crate::render::Point;
use crate::validator::{GLOSSARY_PATH, lint_glossary};

fn repo_path(rel: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn read_doc(rel: &str) -> String {
    std::fs::read_to_string(repo_path(rel)).unwrap_or_else(|e| panic!("failed to read {rel}: {e}"))
}

/// True if the line is the header of a 4-column open-questions table
/// (`| # | Question | ... |`). Tolerant of column padding, since prettier
/// aligns table pipes.
fn is_open_question_header(line: &str) -> bool {
    let cells: Vec<&str> = line.split('|').map(str::trim).collect();
    cells.len() >= 4 && cells[1] == "#" && cells[2] == "Question"
}

/// True if the line is a markdown table separator row (`|---|---|` or the
/// prettier-aligned `| --- | ... |` form).
fn is_table_separator(line: &str) -> bool {
    let cells: Vec<&str> = line.split('|').map(str::trim).collect();
    cells.len() > 2
        && cells[1..cells.len() - 1]
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':'))
}

/// Rows of DESIGN.md's consolidated open-questions table as
/// (number, text, resolved?) in order.
fn design_open_question_rows(design: &str) -> Vec<(u32, String, bool)> {
    let mut rows = Vec::new();
    let mut in_table = false;
    for line in design.lines() {
        if is_open_question_header(line) {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        if !line.starts_with("|") {
            break; // table ended
        }
        if is_table_separator(line) {
            continue; // separator row
        }
        let cells: Vec<&str> = line.split('|').collect();
        // split on '|' yields ["", " N ", " Question ", " doc ", " path ", ""]
        if cells.len() < 5 {
            continue;
        }
        let num: u32 = match cells[1].trim().parse() {
            Ok(n) => n,
            Err(_) => continue,
        };
        let text = cells[2].trim().to_string();
        let resolved = text.contains("**Resolved**")
            || text.contains("partially decided")
            || text.contains("partially landed")
            || text.contains("shaped by ADR")
            || text.to_lowercase().contains("resolved");
        rows.push((num, text, resolved));
    }
    rows
}

/// Open-question entries of a doc's "## Open Questions" section that cite a
/// consolidated question number ("... as question N"), as
/// (number, entry text, decided?) in document order.
fn doc_open_question_refs(doc: &str) -> Vec<(u32, String, bool)> {
    let section = doc
        .split("## Open Questions")
        .nth(1)
        .expect("doc must have an Open Questions section");
    let mut refs = Vec::new();
    let mut entry = String::new();
    for line in section.lines().skip(1) {
        if line.starts_with("- ") {
            if !entry.is_empty() {
                push_ref(&mut refs, &entry);
            }
            entry = line.to_string();
        } else if !entry.is_empty() {
            entry.push(' ');
            entry.push_str(line.trim());
        }
    }
    if !entry.is_empty() {
        push_ref(&mut refs, &entry);
    }
    refs
}

fn push_ref(refs: &mut Vec<(u32, String, bool)>, entry: &str) {
    // find every "question N" citation; take the last (entries cite one
    // number, sometimes alongside a related one)
    let mut nums: Vec<u32> = Vec::new();
    let mut search_from = 0;
    while let Some(pos) = entry[search_from..].find("question") {
        let rest = &entry[search_from + pos + "question".len()..];
        let trimmed = rest.trim_start_matches([' ', '#']);
        let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            nums.push(digits.parse().unwrap());
        }
        search_from += pos + "question".len();
    }
    if let Some(&n) = nums.last() {
        // "decided" here means the entry cites an ADR decision for (at least)
        // a sub-question — not that the whole question is resolved. Entries
        // routinely stay open for a remainder ("stays open for the
        // unimplemented remainder") while a sub-question is ADR'd; the
        // DESIGN.md row is expected to carry a matching marker ("partially
        // decided", "shaped by ADR") so the two heuristics agree.
        let decided = entry.contains("**Resolved**")
            || entry.contains(": decided in [ADR-")
            || entry.contains("minimally decided in [ADR-");
        refs.push((n, entry.to_string(), decided));
    }
}

/// language.md § Dynamic Scope's provide example — verbatim, shared by
/// the parse snapshot and the execution test so the two can never drift.
const PROVIDE_EXAMPLE: &str = "// the parent provides; the child — code executing in the provide\n// body's scope — uses:\nprovide(foo(result, input)::\n    log(\"B\")\n    check(input) // a failure here is ordinary failure (ADR-0034): the `use` of foo\n                 // below has zero solutions, and the provide body prunes — D never logs\n    result = \"result\"\nend, [\n    // code in this scope (the child) can `use(foo(result, input))`:\n    log(\"A\")\n    use(foo(result, \"input\"))\n    log(\"C\")\n])\nlog(\"D\")";

/// language.md § Dynamic Scope's catch example — verbatim, same sharing.
const CATCH_EXAMPLE: &str = "// throw an exit in child\ncatch(bar(message)::\n    log(\"B\")\nend, [\n    // code in this scope can `throw(bar(error))`\n    log(\"A\")\n    throw(bar(\"error\"))\n    // code after this point is unreachable\n])\n// predicates following this run whether or not bar(_) is thrown\nlog(\"C\")";

#[test]
fn parses_language_doc_examples() {
    // Concrete snippets embedded verbatim from docs/language.md so syntax
    // drift breaks the build. Meta-syntactic fragments (`[try...]`,
    // `some.clause(arg1, arg2):: ... end`) are instantiated below with a
    // comment noting the substitution.
    let examples: &[&str] = &[
        // Box literals
        "foo.bar(123, \"hello\", baz.quux())",
        "baz()",
        // Bytes literal (ADR-0027): `$` hex, `_` separators, `$` empty
        "$A9F4_F00F",
        "$6869",
        "$",
        // List sugar
        "[123, \"hello\"]",
        // Application: clause in argument position
        "apply([choice, 1, 2], [x, y, z]::\n    x = z\nend)",
        // Application: box call form
        "apply([n], range.to(0, 10))",
        // provide/use (verbatim — shared with the execution test below)
        PROVIDE_EXAMPLE,
        // catch/throw (verbatim — shared with the execution test below)
        CATCH_EXAMPLE,
        // try/then/else (ADR-0030(6)): instantiated from the block syntax
        "try try_one() then then_two() else else_three() end",
        // Collection / comprehensions
        "list.collect(list, predicate)",
        "map.collect(map, predicate)",
        "list = [x for try sleep(1000), x = 1 and x = 2 end]",
        "list = [x for predicate(y), another_predicate(x, y)]",
        // comprehension ≡ list.collect with inline clause
        "list.collect(list, [x]::\n    predicate(y)\n    another_predicate(x, y)\nend)",
        // comprehension desugaring RHS: splat + collect in expression
        // position (ADR-0014)
        "list = @list.collect([x]::\n    predicate(y)\n    another_predicate(x, y)\nend)",
        // map comprehension with a pair binding ≡ map.collect with a
        // two-parameter inline clause (ADR-0005)
        "m = {k => v for predicate(y), another_predicate(x, y)}",
        "map.collect(map, [k, v]::\n    predicate(y)\n    another_predicate(x, y)\nend)",
        // Maps: bare items and `=>` pairs (ADR-0005)
        "{foo(), bar(123), baz(quux())}",
        "{width() => 10, height() => 20, class(\"foo\"), class(\"bar\")}",
        "{a + b => c * d}",
        // Clause literals: anonymous (verbatim), named (instantiated from `some.clause(arg1, arg2):: ... end`)
        "[arg1, arg2]::\n    some_predicate(arg3, arg2)\n    another_predicate(arg1, arg3)\nend",
        "some.clause(arg1, arg2)::\n    some_predicate(arg1)\nend",
        // Operators as boxes: infix ≡ prefix head
        "a = b",
        "=(a, b)",
        "val >= min",
        // Fixed operator set (ADR-0012): precedence tiers and box-head form
        // (arithmetic boxes take an output argument first, ADR-0006)
        "a = b + c * d",
        "x < y",
        "+(sum, 1, 2)",
        // string concatenation is a stdlib predicate (output first), not an
        // operator (ADR-0012)
        "string.concat(greeting, \"hello, \", name)",
        // Splat predicate-lift prefix operator (ADR-0013)
        "foo(1, 2, @bar(3, 4))",
        // ADR-0015: comprehension binding slots are clause-head slots —
        // expression head and expression pair sides (enumeration primitive
        // updated to the range forms of ADR-0017)
        "list = [n * n for range.to(n, 1, 3)]",
        "m = {foo(x) => y for predicate(x)}",
        "m = {x => foo(y) for predicate(y)}",
    ];
    for ex in examples {
        parse_top(ex).unwrap_or_else(|e| panic!("doc example failed to parse: {ex:?}\n{e:?}"));
    }
    // spot-check: comprehension preserved as a comprehension node
    let ast = parse_top("list = [x for predicate(y)]").unwrap();
    assert!(format!("{:?}", ast[0].node).contains("ListComp"));

    // ADR-0012: comparisons are mutually non-associative — a chained
    // comparison is a parse error (documented in language.md as prose,
    // pinned here rather than in the parseable-examples array).
    assert!(
        parse_top("a = b = c").is_err(),
        "chained comparison `a = b = c` must be a parse error (ADR-0012)"
    );
}

/// The dynamic-scope examples execute (ADR-0044's "the log-ordering examples
/// become fully decidable"): the language.md § Dynamic Scope blocks run on
/// the machine and produce their stated orderings. The provide example's
/// `check(input)` stand-in is defined two ways over the same verbatim text —
/// succeeding for the A,B,C,D pass; failing for the ADR-0034 pass, where the
/// use has zero solutions and the provide body prunes (D never logs).
#[test]
fn provide_and_catch_examples_execute() {
    let run = |definitions: &[&str], src: &str| -> (Vec<String>, usize) {
        let mut machine = crate::interp::machine::Machine::new();
        for def_src in definitions {
            let items = parse_top(def_src).expect("definition parses");
            let (p, named) = crate::interp::lower::lower(&items, &mut machine.idents)
                .expect("definition lowers");
            let mut sols = machine.ask(p, named);
            assert!(sols.next().is_some(), "definition yields one solution");
        }
        let items = parse_top(src).expect("example parses");
        let (p, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("example lowers");
        let mut sols = machine.ask(p, named);
        let mut solutions = 0usize;
        for s in sols.by_ref() {
            assert!(s.is_ok(), "example throws: {s:?}");
            solutions += 1;
        }
        (sols.take_emitted(), solutions)
    };
    fn trimmed(log: &[String]) -> Vec<&str> {
        log.iter().map(|l| l.trim_end()).collect()
    }

    // Success: the handler body runs with the use site's bindings and
    // control resumes at the use site — A, B, C, D.
    let (log, solutions) = run(&["check(input):: input = \"input\" end"], PROVIDE_EXAMPLE);
    assert_eq!(trimmed(&log), vec!["A", "B", "C", "D"]);
    assert_eq!(solutions, 1);

    // Handler failure: the use has zero solutions, the provide body prunes —
    // D never logs (ADR-0034 decision 3, ADR-0044 decision 1).
    let (log, solutions) = run(&["check(input):: fail() end"], PROVIDE_EXAMPLE);
    assert_eq!(trimmed(&log), vec!["A", "B"]);
    assert_eq!(solutions, 0);

    // Catch: the handler runs and control resumes after the catch block —
    // A, B, C (the throw makes the sender's remainder unreachable).
    let (log, solutions) = run(&[], CATCH_EXAMPLE);
    assert_eq!(trimmed(&log), vec!["A", "B", "C"]);
    assert_eq!(solutions, 1);
}

// ADR-0053's reference gesture, end to end: a text field whose handlers
// and view are glossary clauses (demo.editor.*), driven through the
// compositor's routing exactly as the runtime will drive it — events
// drained per scheduling batch and translated into `use` sends (ADR-0052
// decision 5's test surface), edits committing through the standing
// command flow, and the view re-emitted through the reconciler so the
// deltas repaint the field. The SetFocus injection is the runtime's
// click-to-focus proxy (ADR-0052 decision 4: focus is a display-state
// message the environment emits).
#[test]
fn text_editing_gesture_end_to_end() {
    let run = |machine: &mut crate::interp::machine::Machine, src: &str| -> Vec<Solution> {
        let items = parse_top(src).expect("editor source parses");
        let (p, named) =
            crate::interp::lower::lower(&items, &mut machine.idents).expect("editor source lowers");
        let mut out = Vec::new();
        for s in machine.ask(p, named).by_ref() {
            out.push(s.expect("editor source does not throw"));
        }
        out
    };
    let bound = |s: &Solution, name: &str| -> crate::value::Value {
        s.bindings
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("solution binds no {name}"))
    };
    let mut machine = crate::glossary::template_machine();

    // The state entity: one write of the boundary-internal path (test
    // setup, ADR-0049 decision 5's boundary-internal arm). ADR-0054's
    // fold-in: the buffer lives as ui.morph.value, the caret and anchor
    // as extra data.
    let state = uuid::Uuid::now_v7();
    let attr = |name: &str| machine.idents.resolve(name).expect("attr resolved");
    machine
        .transact(
            vec![
                (
                    crate::db::Op::Assert,
                    state,
                    attr("ui.morph.value"),
                    crate::value::Value::string(String::new()),
                ),
                (
                    crate::db::Op::Assert,
                    state,
                    attr("demo.editor.caret"),
                    crate::value::Value::int(0),
                ),
                (
                    crate::db::Op::Assert,
                    state,
                    attr("demo.editor.anchor"),
                    crate::value::Value::int(0),
                ),
                (
                    crate::db::Op::Assert,
                    state,
                    crate::idents::DB_IDENT,
                    crate::value::Value::string("the editor gesture test's field".into()),
                ),
            ],
            crate::value::Value::string("editor test setup".into()),
        )
        .expect("setup commits");
    // Every later ask self-locates the state entity: exactly one entity
    // carries the field's ident record — the machine also carries the demo
    // editor morph (demo.mnt), whose caret datoms would otherwise match
    // the old caret scan twice.
    const STATE: &str = "db.datom(e, db.ident(), \"the editor gesture test's field\")";

    // The field's face: the doc view's body style at the standard field
    // band (the measured walks the reference editor shares with the
    // standard editors and the REPL, ADR-0107).
    let field_metrics = crate::render::font::bundled_metrics("body", 14.0);
    let measure = |text: &str| crate::render::font::measure(text, &field_metrics);
    let band = 20.0_f64;
    let line_height = 14.0_f64;

    // Emit the view (a fresh reconciler's first emission: the full log).
    let solve_tree = |machine: &mut crate::interp::machine::Machine| -> crate::value::Value {
        let sols = run(machine, &format!("{STATE}, demo.editor.view(tree, e)"));
        bound(&sols[0], "tree")
    };
    let mut reconciler = crate::reconcile::Reconciler::new();
    let mut comp = crate::render::Compositor::new();
    // The classic theme, applied as display state (the SetTheme mechanic):
    // the field's sections used to carry the theme prop themselves, but as
    // a frame's child that prop is root-only — under ADR-0054 the board
    // carries it and the driver emits SetTheme; this test pins the mechanic
    // directly.
    comp.apply(&crate::render::Message::SetTheme(
        crate::render::Theme::classic(),
    ));
    let mut emit = |reconciler: &mut crate::reconcile::Reconciler,
                    comp: &mut crate::render::Compositor,
                    machine: &mut crate::interp::machine::Machine|
     -> usize {
        let tree = solve_tree(machine);
        let msgs = reconciler.reconcile(machine, &tree).expect("emits");
        let n = msgs.len();
        comp.apply_log(&msgs);
        n
    };
    let first = {
        let tree = solve_tree(&mut machine);
        let msgs = reconciler.reconcile(&mut machine, &tree).expect("emits");
        comp.apply_log(&msgs);
        msgs
    };
    assert!(!first.is_empty(), "the first emission is the full log");
    let root = first
        .iter()
        .find_map(|m| match m {
            crate::render::Message::UpsertSection(s) => Some(s.id),
            _ => None,
        })
        .expect("the emission upserts the root");

    // The runtime's click-to-focus proxy: focus the field.
    comp.apply(&crate::render::Message::SetFocus(Some(root)));

    // Deliver one scheduling batch: each drained event translates into its
    // own `use` send with the receiving context established around it — one
    // provide extent per delivery (the runtime's shape: a fresh pattern
    // scope per event, so deliveries never inherit each other's pattern
    // bindings).
    let deliver = |machine: &mut crate::interp::machine::Machine,
                   events: &[crate::render::Event]| {
        for ev in events {
            let src = format!(
                "{STATE}, provide(evt:: demo.editor.deliver(e, evt) end, [{}])",
                event_use_source(ev)
            );
            let sols = run(machine, &src);
            assert_eq!(sols.len(), 1, "the delivery solves once");
        }
    };

    // 1. Type "hello": five key sends, each its own handler run and
    //    its own state write (ADR-0053 decision 3).
    comp.key("h", &[]);
    comp.key("e", &[]);
    comp.key("l", &[]);
    comp.key("l", &[]);
    comp.key("o", &[]);
    let events = comp.take_events();
    assert_eq!(events.len(), 5);
    deliver(&mut machine, &events);
    assert_eq!(
        emit(&mut reconciler, &mut comp, &mut machine),
        2,
        "the damage-tracked delta: the text redraw + the caret upsert"
    );
    let sols = run(
        &mut machine,
        &format!(
            "{STATE}, db.datom(e, demo.editor.caret(), c), db.datom(e, demo.editor.anchor(), a)"
        ),
    );
    assert_eq!(
        bound(&sols[0], "c").resolve_int().unwrap(),
        5,
        "the caret followed the typing"
    );
    assert_eq!(bound(&sols[0], "a").resolve_int().unwrap(), 5);

    // 2. Click at the measured midpoint of 'l' #3: the caret places there
    //    (round-to-nearest over the measured boundaries), the anchor
    //    collapses.
    let x3 = measure("hel");
    comp.pointer_down(Point::new(x3, 4.0));
    comp.pointer_up(Point::new(x3, 4.0));
    let events = comp.take_events();
    assert_eq!(
        events.iter().map(|ev| ev.kind.ident()).collect::<Vec<_>>(),
        vec!["ui.event.pointer.down", "ui.event.pointer.up"],
        "the grab delivers the release unconditionally; the field doesn't \
         capture click (the press already placed the caret), so the catch-all \
         ignores it"
    );
    deliver(&mut machine, &events);
    let sols = run(
        &mut machine,
        &format!("{STATE}, db.datom(e, demo.editor.caret(), c)"),
    );
    assert_eq!(bound(&sols[0], "c").resolve_int().unwrap(), 3);

    // 3. Drag-select graphemes 1..5: the press collapses the anchor, the
    //    moves stream under the grab (coalesced to the latest pending —
    //    the three fed moves deliver as fewer events), extending the
    //    selection; the release commits no click (it lands outside).
    let x1 = measure("h") / 2.0;
    let x5 = measure("hell") + measure("o") / 2.0;
    comp.pointer_down(Point::new(x1, 4.0));
    comp.pointer_move(Point::new(measure("he"), 4.0));
    comp.pointer_move(Point::new(measure("hel"), 4.0));
    comp.pointer_move(Point::new(measure("hell"), 4.0));
    comp.pointer_move(Point::new(x5, 4.0));
    comp.pointer_up(Point::new(95.0, 4.0));
    let events = comp.take_events();
    assert_eq!(
        events.iter().map(|ev| ev.kind.ident()).collect::<Vec<_>>(),
        vec![
            "ui.event.pointer.down",
            "ui.event.pointer.move",
            "ui.event.pointer.up"
        ],
        "four moves collapse to the trailing one; the release delivers to \
         the grabber, and the field not capturing click means none commits"
    );
    deliver(&mut machine, &events);
    let sols = run(
        &mut machine,
        &format!(
            "{STATE}, db.datom(e, demo.editor.caret(), c), db.datom(e, demo.editor.anchor(), a)"
        ),
    );
    assert_eq!(
        bound(&sols[0], "a").resolve_int().unwrap(),
        1,
        "the anchor stayed at the press"
    );
    assert_eq!(
        bound(&sols[0], "c").resolve_int().unwrap(),
        5,
        "the drag extended the caret"
    );

    // 4. Type over the selection: the insert replaces cells 1..5.
    comp.key("X", &[]);
    let events = comp.take_events();
    deliver(&mut machine, &events);
    let sols = run(
        &mut machine,
        &format!(
            "{STATE}, db.datom(e, ui.morph.value(), b), db.datom(e, demo.editor.caret(), c), db.datom(e, demo.editor.anchor(), a)"
        ),
    );
    assert_eq!(
        bound(&sols[0], "b").resolve_string().unwrap(),
        "hX",
        "the selection replaced: cells 1..5 of hello were ello, so h + X"
    );
    assert_eq!(bound(&sols[0], "c").resolve_int().unwrap(), 2);
    assert_eq!(bound(&sols[0], "a").resolve_int().unwrap(), 2);

    // 5. The repaint: the caret bar sits after "hX" (focused) -- the field's
    //    4px gutter plus the measured "hX" advance in the field's face
    //    (the body face at 14px) -- the text reads hX, the selection
    //    rect collapsed away. The bar fills the line height, centered on
    //    the 20px band (ty 3..17 logical).
    emit(&mut reconciler, &mut comp, &mut machine);
    let fb = comp.paint(crate::render::Size::new(240.0, band), 2);
    // the caret bar: device column at logical x 4 + measure("hX"),
    // full line height
    let bx = ((4.0 + measure("hX")) * 2.0) as u32;
    for j in [6, 16, 33] {
        let px = fb.pixel(bx, j).unwrap();
        assert_eq!(px, [0, 0, 0, 255], "the caret bar paints after hX");
    }
    // the text draws: the stem column of 'h' has ink (the body face's h)
    let ink = (0..fb.height).any(|j| fb.pixel(8, j).unwrap()[0] < 255);
    assert!(ink, "the buffer text paints");

    // 6. The reproducible-cache invariant holds for the delta path: a
    //    fresh compositor fed the whole log paints identically. The theme
    //    rides as display state here (see the SetTheme note above) — in the
    //    driver it rides the log, from the board-carried root prop.
    let mut fresh = crate::render::Compositor::new();
    fresh.apply_log(reconciler.log());
    fresh.apply(&crate::render::Message::SetTheme(
        crate::render::Theme::classic(),
    ));
    fresh.apply(&crate::render::Message::SetFocus(Some(root)));
    let fb2 = fresh.paint(crate::render::Size::new(240.0, band), 2);
    assert_eq!(fb.data, fb2.data, "first emission + deltas == the full log");
}

/// One drained compositor event → its `use(...)` source line (the
/// runtime's envelope translation: the sent value alone, ADR-0052
/// decision 5).
fn event_use_source(ev: &crate::render::Event) -> String {
    use crate::render::EventKind;
    let point = |p: Point| format!("ui.position({}, {})", p.x, p.y);
    match &ev.kind {
        EventKind::PointerDown(p) => format!("use(ui.event.pointer.down({}))", point(*p)),
        EventKind::PointerMove(p) => format!("use(ui.event.pointer.move({}))", point(*p)),
        EventKind::PointerUp(p) => format!("use(ui.event.pointer.up({}))", point(*p)),
        EventKind::Click(p) => format!("use(ui.event.click({}))", point(*p)),
        EventKind::Key { text, mods } => {
            let mods = mods
                .iter()
                .map(|m| format!("{}()", m))
                .collect::<Vec<_>>()
                .join(", ");
            if mods.is_empty() {
                format!("use(ui.event.key({text:?}, {{}}))")
            } else {
                format!("use(ui.event.key({text:?}, {{{mods}}}))")
            }
        }
        EventKind::FocusGained => "use(ui.event.focus.gained())".into(),
        EventKind::FocusLost => "use(ui.event.focus.lost())".into(),
        EventKind::Scrolled(p) => format!("use(ui.event.scrolled({}))", point(*p)),
        EventKind::Moved(p) => format!("use(ui.event.moved({}))", point(*p)),
        // The resize commit's payload is position + size pairs (ADR-0074);
        // no doc-test tree captures it, the arm exists for exhaustiveness.
        EventKind::Resized(r) => format!(
            "use(ui.event.resized(ui.position({}, {}), ui.size({}, {})))",
            r.x, r.y, r.w, r.h
        ),
    }
}

/// ADR-0052's delivery contract: events enter the machine as ordinary `use`
/// sends at the environment boundary, handled by the standing receiver rules
/// over the glossary's `ui.event` vocabulary — exact-case head match, the
/// enum-head family match, payload unification through the head slot. No
/// engine surface at all: the vocabulary is data, the machinery is ADR-0034/
/// 0044's, and no transaction is implied (an event carries no authority —
/// ADR-0049's flow is the handler's own choice).
#[test]
fn event_delivery_rides_use_sends() {
    let text = read_doc(crate::validator::GLOSSARY_PATH);
    let run = |src: &str| -> Vec<Solution> {
        let mut machine = crate::glossary::load_machine_with(&[&text]);
        let items = parse_top(src).expect("event delivery source parses");
        let (p, named) = crate::interp::lower::lower(&items, &mut machine.idents)
            .expect("event delivery source lowers");
        let mut sols = machine.ask(p, named);
        let mut out = Vec::new();
        for s in sols.by_ref() {
            let s = s.expect("event delivery source does not throw");
            out.push(s);
        }
        out
    };
    let bound = |s: &Solution, name: &str| -> crate::value::Value {
        s.bindings
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("solution binds no {name}"))
    };

    // Exact-case head match: `ui.event.click(pt)::` is an ordinary
    // unifying head over the payload slots (ADR-0034's exact-match rule —
    // the case entity carries no schema witness), so the point binds
    // directly, in the section-local frame the protocol delivers in.
    let sols = run(
        "provide(ui.event.click(pt)::\n    test.eq(pt, ui.position(3.0, 4.0))\nend, [\n    use(ui.event.click(ui.position(3.0, 4.0)))\n])",
    );
    assert_eq!(sols.len(), 1);
    let (_, pt_items) = bound(&sols[0], "pt")
        .resolve_box()
        .expect("the delivered point is a ui.position");
    assert_eq!(
        (
            pt_items[0].resolve_float().unwrap(),
            pt_items[1].resolve_float().unwrap()
        ),
        (3.0, 4.0),
        "the delivered point binds through the case head's payload slot"
    );

    // Enum-head family match: `ui.event(ev)::` catches any event — a key
    // send delivers through the same receiver head (ADR-0034's rule over
    // ADR-0052's enum).
    let sols = run(
        "provide(ui.event(ev)::\n    delivered = ev\nend, [\n    use(ui.event.key(\"escape\", {}))\n    test.eq(delivered, ui.event.key(\"escape\", {}))\n])",
    );
    assert_eq!(sols.len(), 1);
    assert_eq!(
        bound(&sols[0], "delivered")
            .resolve_box()
            .expect("the delivered value is a box")
            .0,
        m_ident(&text, "ui.event.key")
    );
}

fn m_ident(text: &str, name: &str) -> uuid::Uuid {
    let machine = crate::glossary::load_machine_with(&[text]);
    *machine
        .checkout
        .entities_by_value(
            crate::idents::DB_IDENT,
            &crate::value::Value::string(name.into()),
        )
        .first()
        .expect("ident resolves")
}

#[test]
fn parses_db_notation_examples() {
    // Verbatim DB-notation examples from docs/language.md (DB notation)
    // and docs/database.md (linked-list worked example).
    let examples: &[&str] = &[
        "foo(\n    db.doc(\"a foo entity\")\n)",
        "some_entity(\n    some_attr(\"first value\")\n    some_attr(\"second value\")\n)",
        // clause item + named test clause inside an entity (verbatim,
        // ADR-0017 range forms)
        "range.to(\n    db.doc(\"half-open range: range.to(min, max) is [min, max); range.to(out, min, max) holds for out in it\")\n    [out, min, max]::\n        out >= min\n        out < max\n    end\n\n    test()::\n        test.ok(range.to(5, 0, 10))\n        test.fail(range.to(10, 0, 10))\n    end\n)",
        // database.md: parameterized types worked example (verbatim)
        "ll(\n    db.doc(\"Schema for linked-list cons cells and the empty list.\")\n    db.schema(db.schema())\n    db.schema(db.type())\n)\nll.cons(\n    db.schema(ll())\n    db.shape([t, ll(t)])\n)\nll.nil(\n    db.schema(ll())\n    db.shape([])\n)",
        // database.md: bytecode-cache derived-data entity (verbatim, ADR-0007)
        "my_function.bytecode(\n    db.doc(\"Compiled bytecode for my_function's source.\")\n    db.bytecode.source(\"sha-256-of-source\")\n    db.bytecode.compiler(\"mentaculum-compiler-0.1\")\n    db.bytecode.code(\"byte-bytes\")\n)",
        // language.md § Anonymous entries (verbatim, ADR-0109): the
        // top-level bare map/set literal, key-only items, pinned by db.id
        "{\n    db.id(\"01a23790-0000-7000-8000-0000000000b1\")\n    db.schema(repl.entry())\n    repl.entry.session(live.session())\n    repl.entry.seq(1)\n    repl.entry.kind(repl.entry.input())\n    repl.entry.value(\"x = 1, y = x + 2\")\n}",
    ];
    for ex in examples {
        let ast =
            parse_top(ex).unwrap_or_else(|e| panic!("doc example failed to parse: {ex:?}\n{e:?}"));
        assert!(!ast.is_empty());
        for e in &ast {
            // a top-level entry: a named box, or the anonymous brace form
            // (key-only items — a `=>` pair is not an entry item, ADR-0109)
            assert!(
                matches!(e.node, Ast::Box { .. })
                    || matches!(&e.node, Ast::Map(items) if items.iter().all(|i| matches!(i.node, MapItem::Bare(_)))),
                "top level must be entries"
            );
        }
    }
}

#[test]
fn open_questions_table_sync() {
    // DESIGN.md's consolidated open-questions table and language.md's Open
    // Questions section must cite the same question numbers with agreeing
    // resolved status, and the ADR Index must list every docs/adr file.
    let design = read_doc("docs/DESIGN.md");
    let language = read_doc("docs/language.md");

    let rows = design_open_question_rows(&design);
    assert!(!rows.is_empty(), "no open-question rows found in DESIGN.md");
    let mut numbers: Vec<u32> = rows.iter().map(|(n, _, _)| *n).collect();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(
        numbers,
        (1..=numbers.len() as u32).collect::<Vec<_>>(),
        "DESIGN.md open-question numbering has gaps or duplicates"
    );

    // every "as question N" citation in language.md's Open Questions
    // section must exist in the table with matching resolved status
    for (n, entry, decided) in doc_open_question_refs(&language) {
        let row = rows
            .iter()
            .find(|(num, _, _)| *num == n)
            .unwrap_or_else(|| {
                panic!("language.md cites question {n} but DESIGN.md has no row {n}: {entry}")
            });
        assert_eq!(
            decided, row.2,
            "resolved-status disagreement on question {n}: language.md says decided={decided}, DESIGN.md row says resolved={}: {entry}",
            row.2
        );
    }

    // the ADR Index must list every docs/adr/NNNN-*.md file
    let index_start = design
        .find("## ADR Index")
        .expect("DESIGN.md must have an ADR Index section");
    let mut indexed: Vec<u32> = Vec::new();
    for line in design[index_start..].lines().skip(1) {
        if line.starts_with("## ") {
            break;
        }
        let trimmed = line.trim_start_matches("- ");
        if let Some(rest) = trimmed.strip_prefix('[') {
            if let Some(path) = rest.split("](adr/").nth(1) {
                let num_part = path.split('-').next().unwrap_or("");
                if let Ok(n) = num_part.parse::<u32>() {
                    indexed.push(n);
                }
            }
        }
    }
    let mut files: Vec<u32> = Vec::new();
    for entry in std::fs::read_dir(repo_path("docs/adr")).expect("docs/adr must exist") {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if let Some(rest) = name.strip_suffix(".md") {
            if rest.len() > 5 {
                let num = &rest[..4];
                if num.chars().all(|c| c.is_ascii_digit()) {
                    files.push(num.parse().unwrap());
                }
            }
        }
    }
    files.sort_unstable();
    let mut indexed_sorted = indexed.clone();
    indexed_sorted.sort_unstable();
    indexed_sorted.dedup();
    assert_eq!(
        indexed_sorted, files,
        "ADR Index in DESIGN.md does not match docs/adr/ contents (indexed {indexed_sorted:?}, files {files:?})"
    );
}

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
    // (ADR-0009 replaced it with explicit retraction, verified at commit),
    // plus the retired two-zone palette vocabulary (ADR-0083 replaced the
    // mode-conditional halves with the single ladder pane)
    let forbidden = [
        "db.index.unique",
        "db.index.single",
        "index membership and log retention",
        "retract-on-write",
        "demo.inspector.mode_rows",
        "demo.inspector.mode_row",
        "demo.inspector.browse_half",
        "demo.inspector.select_half",
        "demo.inspector.browse.click",
        "demo.inspector.select.click",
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
        .find(|l| {
            let cells: Vec<&str> = l.split('|').collect();
            cells.len() >= 3 && cells[1].trim() == "35"
        })
        .expect("DESIGN.md open-questions row 35 present");
    assert!(
        row_35.contains("ADR-0009"),
        "DESIGN.md open-questions row 35 does not reference ADR-0009"
    );
    let row_35_question = row_35.split('|').nth(2).unwrap().trim();
    assert!(
        row_35_question.starts_with("Undo under branching:"),
        "DESIGN.md open-questions row 35 must keep its title"
    );

    // (e) required decision markers in docs/stdlib.md: the strings section
    // (open question #49) — graphemes as the user-facing unit, the pinned
    // Unicode segmentation version, and the checked UTF-8 decode. Plus the
    // error enum (open question #42, ADR-0016) — the cases and the
    // wrapper-case cause rule. Plus the parsing family (open question #43):
    // the span conventions, the parser combinator, and the parse error case.
    let stdlib_doc = &sources
        .iter()
        .find(|(p, _)| p.ends_with("stdlib.md"))
        .expect("docs/stdlib.md present")
        .1;
    let required_stdlib = [
        "grapheme",
        "Unicode 17.0.0",
        "string.utf8.decode",
        "db.error.not_found",
        "db.error.type_mismatch",
        "db.error.unhandled",
        "db.error.wrapped",
        "raised as `db.error.wrapped(context, error)`",
        "span.of",
        "db.error.parse",
        "byte offset (0-based)",
        "parser.many",
    ];
    for marker in required_stdlib {
        assert!(
            stdlib_doc.contains(marker),
            "docs/stdlib.md is missing required strings marker {marker:?}"
        );
    }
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

/// AC.1 — ADR-0012 (fixed operator set) exists, follows the template's
/// section structure, is listed in DESIGN.md's ADR index, and carries the
/// decided terminology: the fixed-set ruling, `string.concat` as the string
/// concatenation path (no `+` string overload), and the permissive-prefix
/// ruling.
#[test]
fn adr_0012_recorded() {
    let adr = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/adr/0012-fixed-operator-set.md"
    ))
    .expect("docs/adr/0012-fixed-operator-set.md exists");
    for heading in ["## Context", "## Decision", "## Consequences"] {
        assert!(
            adr.contains(heading),
            "ADR-0012 is missing template section heading {heading:?}"
        );
    }
    for marker in [
        "Fixed operator set",
        "string.concat(out, a, b)",
        "int/float only",
        "mutually non-associative",
        "left-associative",
        "x < y` ≡ `<(x, y)",
        "a + b` ≡ `@+(a, b)",
    ] {
        assert!(
            adr.contains(marker),
            "ADR-0012 is missing decided terminology {marker:?}"
        );
    }
    let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
        .expect("can read docs/DESIGN.md");
    assert!(
        design.contains("adr/0012-fixed-operator-set.md"),
        "DESIGN.md's ADR index does not list ADR-0012"
    );
    let language =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/language.md"))
            .expect("can read docs/language.md");
    assert!(
        language.contains("string.concat(greeting, \"hello, \", name)"),
        "language.md should carry the string.concat predicate example (ADR-0012)"
    );
}

/// ADR-0013 (splat desugaring) exists, follows the template's section
/// structure, is listed in DESIGN.md's ADR index, and carries the decided
/// terminology: pure desugaring with free backtracking and fresh variables,
/// splat-after dropped. Also machine-checks that `@@` is retired from the
/// living docs: no `@@` presentation in language.md, no `@@(` glossary entry,
/// and the `@(` glossary entry states the decided semantics.
#[test]
fn adr_0013_recorded() {
    let adr = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/adr/0013-splat-desugaring.md"
    ))
    .expect("docs/adr/0013-splat-desugaring.md exists");
    for heading in ["## Context", "## Decision", "## Consequences"] {
        assert!(
            adr.contains(heading),
            "ADR-0013 is missing template section heading {heading:?}"
        );
    }
    for marker in [
        "pure desugaring",
        "backtracking",
        "fresh",
        "splat-after",
        "bar(out, 3, 4)",
    ] {
        assert!(
            adr.contains(marker),
            "ADR-0013 is missing decided terminology {marker:?}"
        );
    }
    let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
        .expect("can read docs/DESIGN.md");
    assert!(
        design.contains("adr/0013-splat-desugaring.md"),
        "DESIGN.md's ADR index does not list ADR-0013"
    );
    let language =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/language.md"))
            .expect("can read docs/language.md");
    assert!(
        language.contains("foo(1, 2, @bar(3, 4))"),
        "language.md should carry the splat desugaring example (ADR-0013)"
    );
    assert!(
        !language.contains("@@"),
        "language.md must not present the dropped `@@` operator (ADR-0013)"
    );
    let glossary =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/glossary.mnt"))
            .expect("can read docs/glossary.mnt");
    assert!(
        !glossary.contains("@@("),
        "glossary must not carry a `@@(` entry (ADR-0013 dropped splat-after)"
    );
    // pin the `@(` entry to the decided semantics: take a window spanning
    // the entry's `// Refs:` comment (references live in comments above the
    // entry, not in db.doc) plus the entry header, and require the ADR
    // citation
    let idx = glossary.find("\n@(").expect("glossary has an @(` entry");
    let begin = glossary[..idx]
        .rfind("// Refs:")
        .expect("the `@(` entry carries a `// Refs:` comment");
    let end = (idx + 800).min(glossary.len());
    let window = &glossary[begin..end];
    assert!(
        window.contains("ADR-0013"),
        "the `@(` glossary entry should cite ADR-0013"
    );
}

/// ADR-0014 (comprehension desugaring) exists, follows the template's
/// section structure, is listed in DESIGN.md's ADR index, and carries the
/// decided terminology: the strict desugaring chained through ADR-0013's
/// splat and ADR-0006's argument order, and the parser-preserves-AST ruling.
/// language.md must present the desugaring rather than the old
/// equivalence-not-desugaring hedge.
#[test]
fn adr_0014_recorded() {
    let adr = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/adr/0014-comprehension-desugaring.md"
    ))
    .expect("docs/adr/0014-comprehension-desugaring.md exists");
    for heading in ["## Context", "## Decision", "## Consequences"] {
        assert!(
            adr.contains(heading),
            "ADR-0014 is missing template section heading {heading:?}"
        );
    }
    for marker in [
        "pure desugaring",
        "@list.collect([x]::",
        "@map.collect([k, v]::",
        "ADR-0013",
        "ADR-0006",
        "dedicated AST nodes",
    ] {
        assert!(
            adr.contains(marker),
            "ADR-0014 is missing decided terminology {marker:?}"
        );
    }
    let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
        .expect("can read docs/DESIGN.md");
    assert!(
        design.contains("adr/0014-comprehension-desugaring.md"),
        "DESIGN.md's ADR index does not list ADR-0014"
    );
    // pin the sync marker: row 20 was "partially decided (ADR-0014)" until
    // ADR-0015 resolved the binding grammar; it now carries the resolved
    // marker naming both ADRs (pinned in adr_0015_recorded too)
    assert!(
        design.contains("**Resolved** (ADR-0014, ADR-0015)"),
        "DESIGN.md row 20 should be resolved via ADR-0014 + ADR-0015"
    );
    let language =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/language.md"))
            .expect("can read docs/language.md");
    assert!(
        language.contains("desugaring in [ADR-0014]"),
        "language.md's #20 entry should still cite ADR-0014's desugaring (marker now [ADR-0015], pinned in adr_0015_recorded)"
    );
    assert!(
        language.contains("@list.collect([x]::"),
        "language.md should carry the comprehension desugaring example (ADR-0014)"
    );
    assert!(
        !language.contains("equivalence rather than a strict desugaring"),
        "language.md must retire the equivalence-not-desugaring hedge (ADR-0014)"
    );
    assert!(
        !language.contains("equivalent to `list.collect`"),
        "language.md must retire the comprehension-as-equivalence framing (ADR-0014)"
    );
}

/// AC.1/AC.2/AC.4/AC.5 — ADR-0015 (comprehension binding slots are
/// clause-head slots) is recorded, indexed, and synced: language.md carries
/// the clause-head-slot rule with an expression example and the decided
/// marker; DESIGN.md's row 20 is Resolved; ADR-0005's lifted restriction and
/// parse-error line are retired in favor of the ADR-0015 pointer.
#[test]
fn adr_0015_recorded() {
    let adr = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/adr/0015-comprehension-binding-slots.md"
    ))
    .expect("docs/adr/0015-comprehension-binding-slots.md exists");
    for heading in ["## Context", "## Decision", "## Consequences"] {
        assert!(
            adr.contains(heading),
            "ADR-0015 is missing template section heading {heading:?}"
        );
    }
    for marker in [
        "clause-head",
        "ADR-0005",
        "ADR-0014",
        "expression",
        "pre-`for`",
        "pair",
    ] {
        assert!(
            adr.contains(marker),
            "ADR-0015 is missing decided terminology {marker:?}"
        );
    }
    let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
        .expect("can read docs/DESIGN.md");
    assert!(
        design.contains("adr/0015-comprehension-binding-slots.md"),
        "DESIGN.md's ADR index does not list ADR-0015"
    );
    // pin the resolved-row marker deliberately (same lesson as ADR-0014's
    // sync-marker pins)
    assert!(
        design.contains("**Resolved** (ADR-0014, ADR-0015)"),
        "DESIGN.md row 20 should carry the resolved marker for ADR-0014 + ADR-0015"
    );
    assert!(
        design.contains("binding slots are clause-head slots"),
        "DESIGN.md row 20 should state the clause-head-slot rule"
    );
    let language =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/language.md"))
            .expect("can read docs/language.md");
    assert!(
        language.contains(": decided in [ADR-0015]"),
        "language.md's #20 entry should carry the decided marker the sync heuristic matches"
    );
    assert!(
        language.contains("[n * n for range.to(n, 1, 3)]"),
        "language.md should carry the expression-head comprehension example (ADR-0015; enumeration primitive per ADR-0017)"
    );
    assert!(
        language.contains("clause-head parameter slot"),
        "language.md should state the clause-head-slot rule (ADR-0015)"
    );
    assert!(
        !language.contains("must be bare identifiers"),
        "language.md must retire the bare-identifier binding restriction (ADR-0015)"
    );
    assert!(
        !language.contains("single identifier binding"),
        "language.md must retire the enforced-subset single-identifier claim (ADR-0015)"
    );
    // AC.5 — ADR-0005 is amended in place: the lifted restriction and its
    // parse-error line are gone, replaced by the ADR-0015 pointer
    let adr0005 = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/adr/0005-map-pair-syntax.md"
    ))
    .expect("can read docs/adr/0005-map-pair-syntax.md");
    assert!(
        adr0005.contains("Amendment (2026-09-25"),
        "ADR-0005 should carry a dated amendment note pointing at ADR-0015"
    );
    // the glossary's map.collect db.doc carries the clause-head-slot framing
    let glossary =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/glossary.mnt"))
            .expect("can read docs/glossary.mnt");
    assert!(
        glossary.contains("each accepting whatever a clause head accepts")
            && glossary.contains(
                "// Refs: adr/0005-map-pair-syntax.md (ADR-0005)\n//   adr/0015-comprehension-binding-slots.md (ADR-0015)"
            ),
        "glossary.mnt's map.collect entry should use clause-head-slot phrasing and cite ADR-0015 (references live in the `// Refs:` comment above the entry)"
    );
    assert!(
        !glossary.contains("one name for the collected key"),
        "glossary.mnt must retire the pair-side bare-name framing (ADR-0015)"
    );
    assert!(
        !adr0005.contains("Both sides of the binding must be bare identifiers"),
        "ADR-0005 must no longer present the lifted bare-identifier restriction as current"
    );
    assert!(
        !adr0005.contains("{foo(x) => y for predicate(x)}     // pair binding"),
        "ADR-0005 must no longer list the lifted parse error as an error"
    );
    assert!(
        adr0005.contains("0015-comprehension-binding-slots.md"),
        "ADR-0005 should point at its amendment (ADR-0015)"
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

/// The demo data file lints too — as data: db.doc is optional, every
/// other rule (item heads resolve, db.doc shapes, db.shape arities) stands.
#[test]
fn demo_data_lint() {
    if let Err(e) = crate::validator::lint_demo() {
        panic!("demo.mnt lint failed: {e}");
    }
}

/// AC.6 — no legacy string-scanner symbols remain in `src/main.rs`
/// (read-own-source pattern, same as reading GLOSSARY_PATH). Scoped to
/// main.rs deliberately: validator.rs legitimately uses some of these names
/// for the parser-based replacements (e.g. `parse_entries`).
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
    // keep GLOSSARY_PATH referenced from tests too
    assert!(GLOSSARY_PATH.ends_with("glossary.mnt"));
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
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/glossary.mnt"))
            .expect("can read docs/glossary.mnt");
    for term in ["commit(", "branch(", "basis(", "checkout("] {
        assert!(
            glossary.contains(term),
            "glossary.mnt is missing a db-notation entry for {term:?}"
        );
    }
}

/// AC.4 — entry-count parity: the glossary data file parses to the same
/// number of top-level entries the old glossary markdown entries fence held.
#[test]
fn glossary_entry_count() {
    let data = std::fs::read_to_string(GLOSSARY_PATH).expect("can read docs/glossary.mnt");
    let entries = crate::validator::parse_entries(&data)
        .unwrap_or_else(|e| panic!("glossary.mnt failed to parse: {e:?}"));
    // 115: ok/fail reworked into the ok/fail value triple; expect.eq, test.eq,
    // and the boolean/option/result lift converters added (stdlib.md
    // "Booleans, options, and results"); 15 more for the geometry family
    // (point, size, rect + arithmetic, rect ops, ui.* conversions — stdlib.md
    // "Geometry"); 5 more for the strings family (string.concat, string.length,
    // string.graphemes, string.utf8.encode, string.utf8.decode — stdlib.md
    // "Strings"); 6 for the error enum (db.error, db.error.message, and the
    // cases db.error.not_found, db.error.type_mismatch, db.error.unhandled,
    // db.error.wrapped — stdlib.md "Errors", ADR-0016); 13 for the parsing
    // family (db.error.parse, span, span.of, diagnostic, parser, parse.run,
    // parser.succeed/fail/literal/map/seq/alt/many — stdlib.md "Parsing");
    // 2 more for the query interface (db.datom, db.query — database.md
    // "Queries", ADR-0021); 1 more for db.error.does_not_exist (phase ④ —
    // the dispatch-miss throw joined the enum, ADR-0022(d) as amended);
    // 1 more for db.error.constraint (phase ⑤ — the write stand-ins'
    // constraint throw joined the enum, ADR-0022(g) as amended).
    // 10 more for the operator entities (ADR-0024) — the fixed set as
    // symbol-headed entries: = != < > <= >= + - * /
    // 2 more for ADR-0025/0048: example.double (the load-and-dispatch
    // specimen) and example.flip (the multi-clause ordered-search specimen —
    // neither stdlib vocabulary, deliberately present; the stage-1
    // db.error.ambiguous_clause case retired with its thrower in ADR-0048)
    // 3 more for ADR-0025's Tier-M migration: list.count and string.display
    // (the primitives the test.* clauses assert over) and report (the
    // diagnostic value the test clauses construct — previously native-only,
    // never an entry)
    // 21 more for the list and map operation vocabulary (stdlib.md
    // "Lists"/"Maps"): list.length/first/rest/append/at/index/member/reverse/
    // sort/concat/map/filter and map.length/member/get/put/remove/item/keys/
    // values/items — native builtins documented executably (the operator
    // precedent: engine vocabulary carries db.doc + db.schema(predicate.builtin())
    // + executable tests; no predicate() clause — the native is the definition)
    // 4 more for builtin-predicate tracking: predicate.builtin (the schema marker over
    // the engine's builtin table — HEAD_NAMES, kept in exact-set sync by
    // glossary_builtin_goal_marker_tracks_builtins below) and the builtin
    // entities that had no entries: log, db.transact, db.retract (ADR-0022(g))
    // 1 more for ADR-0026: == (the numeric-equality operator — the comparison
    // tier's equality member; / gained its real entry and marker in place)
    // 8 more for the bytes operation family (stdlib.md "Bytes", ADR-0028):
    // bytes.length/concat/at/slice and bytes.hex.encode/decode and
    // bytes.base64.encode/decode — native builtins documented executably
    // (the list/map precedent: db.doc + predicate.builtin marker + tests)
    // 1 more for the lift converters landing (stdlib.md "Booleans, options,
    // and results"): db.error.multiple_solutions — the enum case the
    // converters' determinism assertion throws (the enum's "joins when
    // concrete need appears" extension path, as db.error.constraint did);
    // boolean/option/result already had doc-only entries and gain their
    // DB-resident clauses in place
    // 7 more for the string convenience family (stdlib.md "Strings"):
    // string.split/join (the round-trip pair — the empty separator
    // splitting between graphemes) and string.trim/trim_start/trim_end/
    // pad_start/pad_end (White_Space pinned to Unicode 17.0.0, pad
    // widths in graphemes) — native builtins documented executably (the
    // list/map precedent)
    // 10 more for the structured-text family (stdlib.md "Structured text",
    // ADR-0035): the enum schemas text.block and text.inline, the block
    // cases text.para/text.heading/text.items, the inline cases text.em/
    // text.strong/text.code/text.link, and text.of (the normalization
    // lift, a DB-resident clause) — db.doc now carries the string-or-
    // blocks union and the validator checks the structured form
    // 9 more for the ordering vocabulary (stdlib.md "Ordering", ADR-0037):
    // the enum schema ord.ordering, the cases ord.lt/ord.eq/ord.gt (ord.lt
    // and ord.gt doubling as the wrapper predicates — the ok/fail
    // arity-split precedent), and the predicates ord.cmp/ord.min/ord.max/
    // ord.le/ord.ge — ord.cmp a native builtin; ord.min/ord.max/ord.le/
    // ord.ge and the ord.lt/ord.gt predicate readings DB-resident glossary
    // clauses over it (the boolean/option/result precedent, ADR-0038)
    // 1 more for the bounded collection's completion escape (collect.stop,
    // T1.3 — ADR-0011 decision 7's reserved tag as a predicate.builtin head)
    // 26 more for the renderer demo scene (wave 4 item 7.2): the 16 property
    // definitions the scene vocabulary needs (ui.section.position/size/theme,
    // ui.text.position/style/string, ui.line.from/to/style,
    // ui.rect.position/size/style, ui.image.position/image, and the
    // provisional image.size/image.data pending question #26) — props maps
    // are keyed by these attrs — the 8 demo.* resource entities (theme,
    // pattern, five styles, gradient image; elements themselves are values,
    // not entities), the demo.scene view clause whose solution is the
    // element tree, and the test.screenshot manifest
    // 8 more for the standard doc view (wave 4 item 7.8): the six
    // ui.doc.style.* role-table entities, the ui.doc.view builtin predicate,
    // and the demo.doc.scene golden scene — the doc golden pins the doc
    // view's layout (run-aware wrap, role table, link underlines)
    // 1 more for the command stamp attr (T4.2, ADR-0049): db.tx.command —
    // the triggering command as a value on the transaction entity; the
    // db.transact test attr reads it back (entity-ref box form) for the
    // write–read–undo round trip
    // 18 more for the capture-set event vocabulary (wave 4 item 7.4,
    // ADR-0052): the ui.event enum schema and its twelve kind cases (any,
    // click, focus.gained/lost, key, moved, pointer.down/up, resized,
    // scrolled, selected), the ui.event.mod enum schema and its four
    // modifier cases, the ui.capture rewrite to its decided one-slot
    // set shape, and the ui.section.capture property attr; 24 more for the
    // text-editing gesture (7.5, ADR-0053): the ui.event.pointer.move and
    // ui.event.text kind cases, the ui.caret value and the ui.section.caret
    // property attr, and the demo.editor reference field (its state attrs,
    // splice/index/mods/edit helpers, the key and deliver dispatches, and
    // the view), plus demo.style.select; 13 more for the view runtime
    // (7.12, ADR-0054): the morph/screen/board attr vocabulary (five morph
    // attrs, ui.screen.size/board, ui.board.theme — demo.editor.buffer retired
    // into ui.morph.value, demo.editor.cell joining), ui.view.render/handle,
    // the ui.focus/ui.unfocus display sends, and the demo.card view; 3 more
    // for the board plane (ADR-0055): ui.screen.origin and the demo.link view
    // with its label extra-data attr; 8 more for the three-board demo: the
    // demo.board.label/demo.shape.label/demo.inspector.home
    // attrs and the demo.doc/demo.shape/demo.inspector/demo.gallery views
    // (demo.selected since retired onto the ui.screen.selected vocabulary,
    // ADR-0060's follow-up)
    // the harness retirement removed the ADR-0056 ledger line: the
    // reference field's buffer style was demo.style.field (the harness
    // cell at 8px) -- retired with the face, ADR-0107; the field rides
    // ui.doc.style.body
    // 3 more for ADR-0057: ui.pattern.dither50 and ui.style.shadow (the
    // driver's chrome-shadow resources) and demo.style.panel (the
    // inspector's full-bleed chrome style)
    // 11 more for ADR-0059, the typed commands: db.op and its two cases
    // (the op-tagged batch items), db.command.batch (the expansion clause
    // attr) and db.command.commit (the reserved send-through commit) and
    // db.command.execute (the in-language executor), ui.screen.navigate (the
    // presentation command) and ui.screen.of (the structural screen walk),
    // db.command and db.command.label (the standard button) and
    // ui.style.button (its chrome style); db.command gains the required
    // batch attr
    // −41 for the demo data split: the whole demo namespace moved to
    // docs/demo.mnt (the demo data file — the renderer demo scene's design
    // tokens and golden scenes, the boards' views and extra-data attrs),
    // where db.doc is optional and the loader seeds once; vocabulary
    // stays, demo data seeds
    // 3 more for the standard source view: string.render (the canonical
    // source-form renderer — the writeq-style sibling of string.display,
    // db.entity's cell renderer), db.entity (the per-datom table view
    // of any entity), and db.entity.row_sections (its row layout walk)
    // 47 more for the web REPL (ADR-0062): the repl.session state schema and
    // its five attrs, the repl.entry transcript schema and its four attrs
    // (the kind attr punned with its enum, three case members), the four
    // session commands (edit/submit/next and the stamp-only eval), the
    // repl.session field vocabulary (cell attr, splice/index/mods/insertable,
    // write/insert/backspace/delete/move/key/enter/down/drag/deliver), the
    // continuation scanner (needs_continuation, step, plain, token, the
    // word/line/byte/space classifiers), the display-line helpers
    // (entry.lines, error.line, lines), and repl.session itself
    // 2 more for the interaction-test helpers (ADR-0064's follow-ups):
    // test.screen (the screen/board fixture) and test.deliver (the
    // provide/use delivery idiom, packaged) — the handler-contract tier's
    // vocabulary
    // 12 more for the published routing family's wave 2 (ADR-0067): the
    // pointer-stream rules (press/move/release/release.moved/scroll/key),
    // their helpers (at/origin/origin.at/local/frame), and test.board (the
    // fixture)
    // 3 more for ADR-0068, the screen history: ui.screen.move (the shared
    // expansion the navigation commands' batch clauses delegate to) and
    // ui.screen.back/ui.screen.forward (the history heads — same move, the head
    // records the intent the derived stack replays)
    // 1 more for ADR-0069, the body/headline face pairing:
    // ui.style.button.label (the standard button's label style — the face
    // set grew a prose face, so the button's label needed its own headline
    // style instead of riding ui.doc.style.body)
    // +2 net for ADR-0074, the pure-local resize gesture: ui.morph.resize
    // (the resize commit's standard writer — place's twin, one command
    // carrying the position + size slots the rect payload delivers) and the
    // two ring styles ui.style.ring.tint/ui.style.ring.tone (select mode's
    // ambient tint ring and the selected morph's tone upgrade); −1 for
    // ui.style.selection, whose consumer — the inner selection ring —
    // retires onto the tone ring
    // 6 more for ADR-0070, the interaction modes:
    // ui.screen.mode (the screen's interaction mode attr) +
    // ui.screen.mode.browse / ui.screen.mode.select (the two mode boxes) +
    // ui.screen.mode.set (the mode-setting typed command) +
    // ui.morph.place (the move commit's standard writer, promoted from the
    // demo chrome's demo.inspector.place) +
    // ui.style.selection (the machinery selection ring's stroke style —
    // since retired by ADR-0074 onto the ring.tint/ring.tone pair)
    // 1 more for the ADR-0070 amendment: ui.view.palette (the palette marker —
    // the select-mode machinery exempts morphs presenting it)
    // 5 more for ADR-0071, the UI test runner: test.run (the in-language
    // runner builtin — one test, one snapshot/restore, the ok()/fail(detail)
    // result), test.view (the standard view that runs an entity's test
    // attrs) and test.view.row_sections (its row walk, the fail rows'
    // second band), and the two marker styles ui.style.pass/ui.style.fail
    // (drawn swatches — the bundled face has no check/cross glyphs)
    // 1 more for the standard value view: value (any value as one
    // string.render line — the universal fallback the more specific views
    // refine; the values gallery board's flip common denominator)
    // 9 more for ADR-0075, the bitmap values: bitmap (the attrs-only schema,
    // the pattern shape) and its three attrs (bitmap.size, bitmap.data, and
    // bitmap.encoding — the attr punned with its enum-type schema per the
    // repl.entry.kind precedent), the two debuting encoding cases
    // (bitmap.encoding.mono1/rgba8), and the three builtins (bitmap.of the
    // authoring gate, bitmap.get/bitmap.set the per-pixel pair)
    // −3 +1 net for ADR-0075's paint path: the provisional image entries
    // (image, image.data, image.size — question #26's placeholders) retire
    // onto the bitmap vocabulary, and ui.image.scale joins (the integer
    // zoom); ui.image.image retargets to bitmap()
    // 3 more for ADR-0075's views: bitmap (the standard read-only view)
    // and bitmap.scale (its zoom extra data), plus float.floor (the
    // float→int conversion the pixel editor's coordinate math rides)
    // 1 more for ADR-0075's performance pass: bitmap.put (the pure
    // value-level paint — the fold the segment-stroke command rides, so a
    // multi-pixel batch never hand-packs a per-pixel fold)
    // 3 more for ADR-0068's performance amendment: ui.screen.history (the
    // maintained [H, p] model datom -- the per-render full-log replay of the
    // demo nav derivation cost one scheduler fork per stamp and grew with
    // every committed command), ui.screen.history.kind (the move params key
    // naming the navigation head), and ui.screen.advance (the incremental
    // step, demo.nav.replay's fold promoted)
    // 7 more for ADR-0076, the screen layer visibility: ui.screen.hidden (the
    // multi-valued attr -- one datom per hidden layer, absent = all visible),
    // ui.screen.layer (the enum-type schema over the screen's content layers)
    // and its two cases ui.screen.layer.board / ui.screen.layer.chrome, and
    // the three typed commands ui.screen.layer.hide / show / toggle
    // 2 more for ADR-0077, the multi-line pretty-printing: string.render.pretty
    // (the layout sibling of string.render breaking the canonical form at
    // composite delimiters against a pixel width measured in a caller-chosen
    // style's face) and value.lines (the line-band walk its value
    // consumer stacks the bands with)
    // 19 more for ADR-0078, faces as database content: the ui.font family
    // schema (and its instance-reference attr pun) with ui.font.default,
    // the ui.font.instance schema (and character-reference attr pun) with
    // its six metrics attrs, the ui.font.character schema extending bitmap
    // with its three attrs, and the six font.* seed entries (three bundled
    // families, their regular instances) the boot seed's characters hang
    // under — plus ui.style.font_face's retarget from string to instance
    // ref (the entry count is unchanged by a retarget)
    // 5 more for ADR-0078 stage 3, the in-language face vocabulary: the
    // lookup/enum/measurement builtins font.glyph / font.characters /
    // font.measure (riding the engine-side face table) and the character
    // editor's two typed commands ui.font.character.set.offset /
    // ui.font.character.set.width (the mode.set command shape)
    // 9 more for ADR-0078 stage 3's views: the specimen view ui.font
    // and the character table ui.font.instance, each with its
    // view-local walk helpers (spec/metrics/place/specs and
    // pitch/row/rows) as top-level entries -- the db.query helper
    // family's precedent
    // 2 more for ADR-0080, the declared morph params: ui.view.param (the
    // declaration attr -- one datom per param attr, two per-arity shapes,
    // the text.link precedent) and ui.view.param.of (the uniform
    // absent-falls-back-to-declared-default read, a DB-resident clause)
    // 12 more for ADR-0079, the view-local layout: ui.layout (the pure
    // stack/row predicate -- the params map a partial ui.section props map
    // plus the ui.layout.* algorithm keys, pack-vs-declared extent, justify,
    // gap), its three params attrs (ui.layout.direction/gap/justify), the
    // ui.direction and ui.justify enum case families (two schema + four
    // case entries), and ui.element.size (the child-size extractor throwing
    // on sizeless children); value.lines and test.view.row_sections
    // reshape in place -- wrap-and-build, not position -- so the count
    // carries no refactor line for them
    // 1 more for ADR-0081, the source view's measured columns and pretty
    // data: db.entity.data_lines (the data-column band wrapper the
    // row walk packs) -- db.entity and db.entity.row_sections
    // reshape in place, so the count carries no refactor line for them
    // 1 more for ADR-0082, the basic editors: string.parse.value (the
    // value-read half of the round-trip contract -- one ground expression
    // in data position, nothing executes; the native beside string.parse,
    // the operator precedent)
    // 12 more for ADR-0082 stage 2, the single-line field family the two
    // standard editors share: ui.style.field and ui.style.field.select (the
    // demo field's styles promoted beside the helpers; ui.style.field
    // since retired by the ADR-0082 amendment -- the field text is
    // ui.doc.style.body), the promoted
    // arithmetic ui.field.splice / index.at / mods.plain / insertable, the
    // computed edit-state walks ui.field.insert / backspace / delete /
    // move, ui.field.edit (the whole dispatch, computed -- the caller's
    // handler executes its own edit command with the triple), and
    // ui.field.view (the field's element tree; demo.editor.view kept its
    // legacy tree until the harness retirement migrated it onto the
    // measured walks, ADR-0107). demo.editor.splice / index.at /
    // mods.plain / insertable / insert / backspace / delete / move retire
    // with the promotion (the demo's key/down/drag/deliver rewrite onto
    // ui.field.edit in place, so the demo count carries no refactor line)
    // 19 more for ADR-0082 stage 3, the two standard editors: value.editor
    // and db.entity.editor (the views, with their declared param
    // interfaces), each with its four params (buffer/caret/anchor/error),
    // the buffer read (value.editor.text / db.entity.editor.text), the
    // per-keystroke edit command, and the submit command --
    // value.editor.submit; db.entity.editor.submit plus the reject record
    // and the two spec reads db.entity.editor.named / .spelled
    // the review's table form: db.entity.editor's buffer/caret/anchor/text
    // entries retire into db.entity.editor.rows/focus (rows.of, height,
    // press/key/drag/bar the row-model walks) -- net +5 with ui.style.field
    // retired (the field text is ui.doc.style.body) and uuid.parse /
    // uuid.format landing native (the id-row displays' pair)
    // three more for the spring-select (ADR-0084): ui.screen.spring (the
    // spring-open marker) and its two commands, hold / release
    // nine more for the conformity walker (WORKPLAN 8.8): type.check grows
    // its clause, and the walk's helpers join -- type.check.expr (the
    // expression-head dispatch), .list / .list_of / .map_of / .union /
    // .schema (the grammar cases), .items (the positional walk), .reaches
    // plus .reaches.walk (the cycle-guarded membership walk)
    // two more for the view registry (ADR-0086, WORKPLAN 8.8/7.31):
    // ui.view.of (the cardinality-many declaration attr) and ui.view.fits
    // (the compatibility predicate riding type.check)
    // 1 more for the font-gallery workstream: ui.font.zoom1 (the
    // specimen's native-zoom test beside the spec/metrics/place/specs walk
    // family) -- ui.font, .spec, and .place reshape in place, so the
    // count carries no refactor line for them
    // +3 net for the screen-theme workstream (ADR-0100): ui.screen.theme
    // (the screen's color.theme attr), ui.screen.set_theme (the typed
    // command, the mode.set shape), and ui.style.background (the backdrop
    // style) join; ui.board.theme retires outright with the ownership
    // move -- the driver reads the root prop off the screen singleton
    // 1 more for the screenshot-setup workstream (ADR-0101): test.setup
    // (the carrier's presentation-context clauses -- the pun on
    // test.screenshot rejected by constraint.one, the separate attr the
    // documented fallback)

    // 7 more for the button presets (ADR-0102): ui.button.preset (the
    // component-contract schema, its test attr pinning the signature and
    // tree shape per member), the four params attrs (position, width,
    // events, marked), the toggle preset, and its mark style

    // 4 more for the embed (ADR-0104): ui.board.viewport (the embed's own
    // viewport, the declared-default param), ui.board.window.style (the
    // border resource) and ui.board.window.mark.style (the panned mark),
    // and ui.morph.mount (the re-parenting writer the cross-boundary move
    // commits execute); ui.board itself gains no entry -- the pun adds its
    // view clauses to the existing entity
    // 12 more for the input presets (ADR-0103): ui.input.preset (the
    // component-contract schema, its test attr pinning the signature, the
    // tree shape, and both bands per member), the three params attrs
    // (position, width, events), the body and headline variants, and each
    // variant's chrome pair (rect style + disabled) and text style
    // −4 for the harness retirement (ADR-0107): the harness face's glossary
    // entries retire (font.harness, font.harness.regular -- the compiled
    // face set is headline + body alone) and the REPL's monospace press
    // vocabulary retires onto the shared measured walk (repl.session.cell,
    // repl.session.index.at -- repl.session.down/drag ride
    // ui.field.index.at over the input's text style)
    // +1 for list.cons (ADR-0114): the list structural view -- box/3's
    // head+tail reading over lists, the paired list.first + list.rest spelling
    assert_eq!(
        entries.len(),
        553,
        "glossary entry count changed; update this test deliberately"
    );
}

/// The `db.schema(predicate.builtin())` marker tracks the engine's builtin table
/// exactly: every builtin head — `HEAD_NAMES` in src/interp/builtins.rs, the
/// source of truth — has a glossary entity marked as a builtin predicate, and
/// only builtin heads carry the marker. The marker is documentation, not
/// semantics; this test is the only thing keeping the two in sync, both
/// directions. Vocabulary documented ahead of its engine (parser.*, uuid.*,
/// string.length, …) stays a plain `db.schema(predicate())` member until it ships
/// native, at which point this test forces the marking; `/` was the
/// long-standing never-marked case until ADR-0026 landed its builtin. (The
/// lift converters shipped as DB-resident glossary clauses instead — the
/// other landing path the ADR-0025 audit names — so they stay unmarked.)
#[test]
fn glossary_builtin_goal_marker_tracks_builtins() {
    let data = std::fs::read_to_string(GLOSSARY_PATH).expect("can read docs/glossary.mnt");
    let entries = crate::validator::parse_entries(&data)
        .unwrap_or_else(|e| panic!("glossary.mnt failed to parse: {e:?}"));

    // An item is the marker: db.schema(predicate.builtin()).
    let is_marker = |item: &crate::ast::Spanned<Ast>| {
        matches!(
            &item.node,
            Ast::Box { head, items }
                if head == "db.schema"
                    && matches!(
                        items.first().map(|s| &s.node),
                        Some(Ast::Box { head, .. }) if head == "predicate.builtin"
                    )
        )
    };
    let marked: Vec<&str> = entries
        .iter()
        .filter(|e| e.items.iter().any(|item| is_marker(item)))
        .filter_map(|e| e.head.as_deref())
        .collect();
    let builtins: Vec<&str> = crate::interp::builtins::HEAD_NAMES.to_vec();

    // Direction A: every builtin is marked.
    let unmarked: Vec<&str> = builtins
        .iter()
        .copied()
        .filter(|b| !marked.contains(b))
        .collect();
    assert!(
        unmarked.is_empty(),
        "builtin heads with no db.schema(predicate.builtin()) glossary entry: {unmarked:?}"
    );
    // Direction B: only builtins are marked.
    let impostors: Vec<&str> = marked
        .iter()
        .copied()
        .filter(|m| !builtins.contains(m))
        .collect();
    assert!(
        impostors.is_empty(),
        "entities marked db.schema(predicate.builtin()) that are not builtins: {impostors:?}"
    );
    // Exact multiset equality: a duplicate marking shows as a count mismatch.
    assert_eq!(
        marked.len(),
        builtins.len(),
        "marker count != builtin count — duplicate db.schema(predicate.builtin()) on some entity?"
    );

    // Marked entities declare the marker *alone*: no redundant direct
    // db.schema(predicate()) alongside it — transitive membership through the
    // extends edge covers predicate() membership.
    for e in entries
        .iter()
        .filter(|e| e.items.iter().any(|item| is_marker(item)))
    {
        let also_predicate = e.items.iter().any(|item| {
            matches!(
                &item.node,
                Ast::Box { head, items }
                    if head == "db.schema"
                        && matches!(
                            items.first().map(|s| &s.node),
                            Some(Ast::Box { head, .. }) if head == "predicate"
                        )
            )
        });
        assert!(
            !also_predicate,
            "entity {}() declares db.schema(predicate()) alongside the predicate.builtin marker",
            e.head.as_deref().unwrap_or("<anonymous>")
        );
    }

    // The marker is a schema extending predicate() — transitive membership is the
    // documented mechanism (db.schema.extends).
    let marker_schema = entries
        .iter()
        .find(|e| e.head.as_deref() == Some("predicate.builtin"))
        .expect("glossary defines the predicate.builtin schema");
    assert!(
        marker_schema.items.iter().any(|item| matches!(
            &item.node,
            Ast::Box { head, items }
                if head == "db.schema.extends"
                    && matches!(
                        items.first().map(|s| &s.node),
                        Some(Ast::Box { head, .. }) if head == "predicate"
                    )
        )),
        "predicate.builtin must extend predicate() via db.schema.extends"
    );
}

/// AC.1 — no stale references to the deleted glossary markdown doc anywhere
/// in the repo (docs, src, AGENTS.md). Note: this file's own source is
/// checked too, so it must not contain the old filename as a literal — hence
/// the constructed string below.
#[test]
fn test_no_glossary_md_references() {
    let stale = format!("glossary.{}", "md");
    for path in [
        "docs/DESIGN.md",
        "docs/language.md",
        "docs/database.md",
        "docs/browser.md",
        "docs/stdlib.md",
        "AGENTS.md",
        "src/main.rs",
        "src/validator.rs",
        "src/doc_tests.rs",
    ] {
        let text =
            std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
                .unwrap_or_else(|e| panic!("can read {path}: {e}"));
        assert!(
            !text.contains(stale.as_str()),
            "{path} still references the deleted glossary markdown doc"
        );
    }
}

/// AC.5 — redistributed glossary prose landed in the docs that own it.
#[test]
fn glossary_prose_redistributed() {
    let read = |p: &str| {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(p))
            .unwrap_or_else(|e| panic!("can read {p}: {e}"))
    };
    let design = read("docs/DESIGN.md");
    assert!(
        design.contains("glossary.mnt") && design.contains("authoritative"),
        "DESIGN.md should point at glossary.mnt as the authoritative definitions"
    );
    let language = read("docs/language.md");
    for phrase in ["db.schema.extends", "db.shape"] {
        assert!(
            language.contains(phrase),
            "language.md's DB-notation section should carry the entry-format spec ({phrase})"
        );
    }
    let database = read("docs/database.md");
    let open = database
        .split("## Open Questions")
        .nth(1)
        .expect("database.md Open Questions section found");
    assert!(
        open.contains("rich text") || open.contains("rich-text"),
        "database.md Open Questions should include the structured rich-text db.doc question"
    );
    assert!(
        open.contains("db.schema"),
        "database.md Open Questions should include the validate-against-schemas question"
    );
    let agents = read("AGENTS.md");
    assert!(
        agents.contains("glossary.mnt"),
        "AGENTS.md should reference the glossary data file"
    );
}

/// AC.4 — DESIGN.md's consolidated open-questions table stays in sync with
/// docs/database.md's Open Questions section, checked by key-phrase
/// matching in both directions (database.md questions must appear in the
/// table; table rows owned by database.md must appear in database.md).
#[test]
fn design_open_questions_sync() {
    let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
        .expect("can read docs/DESIGN.md");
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

    // Each owning doc's Open Questions section must agree with the
    // consolidated table in both directions: (a) every doc open question
    // appears in the DESIGN.md table; (b) every non-resolved DESIGN.md row
    // owned by the doc appears in the doc's Open Questions.
    let owned = [
        ("docs/database.md", "database.md"),
        ("docs/testing.md", "testing.md"),
    ];
    for (doc_path, owner) in owned {
        let doc = read_doc(doc_path);
        let doc_open = doc
            .split("## Open Questions")
            .nth(1)
            .unwrap_or_else(|| panic!("{doc_path} Open Questions section found"));

        for line in doc_open.lines().filter(|l| l.starts_with("- **")) {
            let title = line
                .trim_start_matches("- **")
                .split("**")
                .next()
                .expect("bold title found");
            let k = key(title);
            assert!(
                design_open.to_lowercase().contains(&k),
                "DESIGN.md open-questions table is missing {owner} question {title:?}"
            );
        }

        for line in design_open
            .lines()
            .filter(|l| l.starts_with("|") && !is_table_separator(l))
        {
            let cells: Vec<&str> = line.split('|').collect();
            if cells.len() < 4 {
                continue;
            }
            let question = cells[2].trim();
            if question.starts_with("**Resolved**") {
                continue;
            }
            if cells[3].trim() != owner {
                continue;
            }
            let k = key(question);
            assert!(
                doc_open.to_lowercase().contains(&k),
                "{owner} Open Questions is missing DESIGN.md table row {question:?}"
            );
        }
    }
}

/// Rows of a doc's 4-column open-questions table as (number, question, path)
/// in order.
fn table_open_question_rows(doc: &str) -> Vec<(u32, String, String)> {
    let mut rows = Vec::new();
    let mut in_table = false;
    for line in doc.lines() {
        if is_open_question_header(line) {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        if !line.starts_with("|") {
            break; // table ended
        }
        if is_table_separator(line) {
            continue; // separator row
        }
        let cells: Vec<&str> = line.split('|').collect();
        if cells.len() < 5 {
            continue;
        }
        let num: u32 = match cells[1].trim().parse() {
            Ok(n) => n,
            Err(_) => continue,
        };
        rows.push((
            num,
            cells[2].trim().to_string(),
            cells[4].trim().to_string(),
        ));
    }
    rows
}

/// AC.1 — docs/stdlib.md exists with the four standard sections and
/// enumerates every type family from the discussion.
#[test]
fn stdlib_doc_structure() {
    let stdlib = read_doc("docs/stdlib.md");
    for heading in [
        "## Purpose",
        "## Core Concepts",
        "## Invariants",
        "## Open Questions",
    ] {
        assert!(
            stdlib.contains(heading),
            "stdlib.md is missing standard section {heading:?}"
        );
    }
    for family in [
        "### Time",
        "### Structured text",
        "### Errors",
        "### Parsing",
        "### Foundational types",
        "### Explicitly out of scope",
    ] {
        assert!(
            stdlib.contains(family),
            "stdlib.md is missing family subsection {family:?}"
        );
    }
    for mentioned in [
        "instant",
        "duration",
        "structured text",
        "error",
        "parser",
        "span",
        "bytes",
        "uuid",
        "option",
        "result",
        "point",
        "Random source",
        "stream",
    ] {
        assert!(
            stdlib.contains(mentioned),
            "stdlib.md does not mention {mentioned:?}"
        );
    }
}

/// AC.2 — DESIGN.md's consolidated open-questions table contains rows #40–#49
/// exactly matching stdlib.md's table (question text and decision path), with
/// no collision with #1–#39.
#[test]
fn stdlib_design_sync() {
    let stdlib = read_doc("docs/stdlib.md");
    let design = read_doc("docs/DESIGN.md");
    let stdlib_rows = table_open_question_rows(&stdlib);
    assert!(
        !stdlib_rows.is_empty(),
        "stdlib.md open-questions table not found or unparsable"
    );
    let design_rows = table_open_question_rows(&design);
    assert!(
        !design_rows.is_empty(),
        "DESIGN.md open-questions table not found or unparsable"
    );
    for (n, question, path) in &stdlib_rows {
        let row = design_rows
            .iter()
            .find(|(num, _, _)| num == n)
            .unwrap_or_else(|| panic!("DESIGN.md table is missing stdlib.md question {n}"));
        assert_eq!(
            &row.1, question,
            "DESIGN.md question {n} text disagrees with stdlib.md"
        );
        let design_row = design
            .lines()
            .find(|l| {
                // tolerate prettier's column padding: match on the
                // trimmed first cell, not the exact "| N | " prefix
                let cells: Vec<&str> = l.split('|').collect();
                cells.len() >= 4 && cells[1].trim().parse::<u32>() == Ok(*n)
            })
            .unwrap_or_default();
        assert_eq!(
            design_row
                .split('|')
                .nth(3)
                .unwrap_or("")
                .trim()
                .to_string(),
            "stdlib.md",
            "DESIGN.md question {n} must be owned by stdlib.md"
        );
        assert_eq!(
            design_row
                .split('|')
                .nth(4)
                .unwrap_or("")
                .trim()
                .to_string(),
            *path,
            "DESIGN.md question {n} decision path disagrees with stdlib.md"
        );
    }
}

/// AC.2 — stdlib.md's questions occupy exactly #40–#49 plus #56 and #58
/// (both resolved rows, kept for numbering stability) with no gaps or
/// duplicates, and no collision with DESIGN.md's #1–#39.
#[test]
fn stdlib_question_numbers() {
    let stdlib = read_doc("docs/stdlib.md");
    let stdlib_rows = table_open_question_rows(&stdlib);
    let mut nums: Vec<u32> = stdlib_rows.iter().map(|(n, _, _)| *n).collect();
    nums.sort_unstable();
    assert_eq!(
        nums,
        (40..=49).chain([56, 58]).collect::<Vec<_>>(),
        "stdlib.md owns open questions #40–#49, #56, and #58 (50–51 and 57 are language.md's, 52–55 database.md's); no gaps or duplicates within stdlib's set"
    );
    // no other doc (language.md, database.md, browser.md) may claim #40+
    for doc in ["docs/language.md", "docs/database.md", "docs/browser.md"] {
        for (n, _, _) in table_open_question_rows(&read_doc(doc)) {
            assert!(
                n < 40,
                "{doc} claims question {n}, which belongs to the stdlib.md range"
            );
        }
    }
}

/// ADR-0016 (error value model) exists, follows the template's section
/// structure, is listed in DESIGN.md's ADR index, and carries the decided
/// terminology: errors as box values, the enum-type schema, the predicate-typed
/// message attr (interface-method pattern), and the wrapper-case cause
/// convention.
#[test]
fn adr_0016_recorded() {
    let adr = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/adr/0016-error-value-model.md"
    ))
    .expect("docs/adr/0016-error-value-model.md exists");
    for heading in ["## Context", "## Decision", "## Consequences"] {
        assert!(
            adr.contains(heading),
            "ADR-0016 is missing template section heading {heading:?}"
        );
    }
    for marker in [
        "box value",
        "enum-type schema",
        "db.error.wrapped",
        "interface-method",
        "computed, not stored",
        "db.schema.extends(db.error())",
    ] {
        assert!(
            adr.contains(marker),
            "ADR-0016 is missing decided terminology {marker:?}"
        );
    }
    let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
        .expect("can read docs/DESIGN.md");
    assert!(
        design.contains("adr/0016-error-value-model.md"),
        "DESIGN.md's ADR index does not list ADR-0016"
    );
}

/// ADR-0017 (range values and predicates) is recorded per the template, listed in
/// DESIGN.md's ADR index, and the retired `int.in_range` / `int.between`
/// spellings are absent from the living docs (docs/ top level; ADR-0015's
/// historical prose and ADR-0017 itself are the only permitted mentions, and
/// ADRs live in the docs/adr/ subtree this scanner deliberately skips).
/// Also parses the ADR's defs and usage-sketch forms so the examples stay
/// machine-checked (AC.6).
#[test]
fn adr_0017_recorded() {
    let adr = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/adr/0017-range-values-and-goals.md"
    ))
    .expect("docs/adr/0017-range-values-and-goals.md exists");
    for heading in ["## Context", "## Decision", "## Consequences"] {
        assert!(
            adr.contains(heading),
            "ADR-0017 is missing template section heading {heading:?}"
        );
    }
    for marker in [
        "range.to",
        "range.through",
        "db.shape([int(), int()])",
        "one entity, two readings",
        "arity",
        "collect_while",
        "ADR-0011",
        "ADR-0006",
        "supersession",
    ] {
        assert!(
            adr.contains(marker),
            "ADR-0017 is missing decided terminology {marker:?}"
        );
    }
    let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/DESIGN.md"))
        .expect("can read docs/DESIGN.md");
    assert!(
        design.contains("adr/0017-range-values-and-goals.md"),
        "DESIGN.md's ADR index does not list ADR-0017"
    );
    assert!(
        design.contains("**Resolved** (ADR-0017)"),
        "DESIGN.md row 51 should carry the resolved marker for ADR-0017"
    );

    // AC.2 — retired spellings must not appear in the living docs
    let docs_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/docs");
    let mut retired_hits = Vec::new();
    for entry in std::fs::read_dir(docs_dir).expect("docs dir readable") {
        let path = entry.expect("docs dir entry readable").path();
        if path.is_dir() {
            continue; // ADRs may discuss retired names historically
        }
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("can read {}: {e}", path.display()));
        // `int.in_range` (not bare "in_range"): the predicate `random.in_range`
        // (ADR-0018) legitimately contains that substring in living docs
        for banned in ["int.in_range", "int.between"] {
            if text.contains(banned) {
                retired_hits.push((path.display().to_string(), banned));
            }
        }
    }
    assert!(
        retired_hits.is_empty(),
        "retired range spellings still present in living docs: {retired_hits:?}"
    );

    // AC.6 — ADR-0017 defs block parses as DB notation
    let defs = "range(\n    db.doc(\"The range type. A range value is a two-item box [min, max].\")\n    db.schema(db.schema())\n)\n\nrange.to(\n    db.doc(\"Half-open range member.\")\n    db.schema(range())\n    db.shape([int(), int()])\n)\n\nrange.through(\n    db.doc(\"Inclusive range member.\")\n    db.schema(range())\n    db.shape([int(), int()])\n)";
    let ast =
        parse_top(defs).unwrap_or_else(|e| panic!("ADR-0017 defs block failed to parse: {e:?}"));
    assert_eq!(ast.len(), 3, "defs block is three entities");
    for e in &ast {
        assert!(matches!(e.node, Ast::Box { .. }), "top level must be boxes");
    }

    // AC.6 — usage-sketch forms parse (generation, membership, inclusive
    // predicate, value form + apply prepend, explicit range membership, infinite
    // range under bounded collection)
    for ex in [
        "list = [n * n for range.to(1, 3, n)]",
        "range.to(5, 0, 10)",
        "range(n, my_range)",
        "range.through(10, 1, 10)",
        "apply([n], range.to(0, 10))",
        "collect_while(result, 0, range.to(n, 0, _))",
    ] {
        parse_top(ex)
            .unwrap_or_else(|e| panic!("ADR-0017 usage form failed to parse: {ex:?}\n{e:?}"));
    }
}

#[test]
fn dbg_dump_insert_attrs() {
    let mut machine = crate::glossary::template_machine();
    let src = r#"
uuid.now(subject)
uuid.now(e)
db.transact(_, [
    [subject, ui.morph.value(), "alpha"]
    [subject, ui.morph.view(), value()]
])
db.transact(_, [
    [e, ui.morph.value(), subject]
    [e, ui.morph.view(), db.entity.editor()]
    [e, ui.morph.size(), size(320.0, 16.0)]
    [e, db.entity.editor.buffer(), "[ui.morph.value(\"beta\")]"]
    [e, db.entity.editor.caret(), 9]
])
// render: the field IS the tree (no error band)
db.datom(db.entity.editor(), ui.view.render(), rclause)
apply([tree, e], rclause)
ui.section(props, kids) = tree
map.get(ok(ui.size(320.0, 16.0)), props, ui.section.size())
kids = [sel, txt]
ui.text(_, s) = txt
test.eq("[ui.morph.value(\"beta\")]", s)
// the keyboard flow through the handle clause: the press places the
// caret (x 40 = grapheme 5), the arrow moves it, the key inserts
test.deliver(e, ui.event.pointer.down(ui.position(40.0, 4.0)))
test.deliver(e, ui.event.key("arrow_left", _))
test.deliver(e, ui.event.key("x", {}))
db.datom(e, db.entity.editor.buffer(), actual)
string.render(actuals, actual)
"#;
    let items = crate::parser::parse_top(src).expect("scratch parses");
    let (p, named) =
        crate::interp::lower::lower(&items, &mut machine.idents).expect("scratch lowers");
    let sols: Vec<_> = machine.ask(p, named).by_ref().collect();
    for s in &sols {
        match s {
            Ok(sol) => {
                for (n, v) in &sol.bindings {
                    eprintln!(
                        "BINDING {n}: {}",
                        crate::interp::printer::render(v, &machine.idents)
                    );
                }
            }
            Err(e) => eprintln!(
                "THROW: {}",
                crate::interp::printer::render(&e, &machine.idents)
            ),
        }
    }
}

/// The browser tier's row list cannot drift (testing.md invariant 12): each
/// `web/e2e` probe's `check` names must appear, in order, in web/README.md's
/// probe list, and every probe script must be listed.
#[test]
fn e2e_readme_rows_match_probes() {
    // The probes on disk: the .cjs files that are neither the shared
    // harness nor the runner.
    let mut probes: Vec<String> = std::fs::read_dir(repo_path("web/e2e"))
        .expect("web/e2e readable")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".cjs") && n != "helpers.cjs" && n != "run.cjs")
        .collect();
    probes.sort();
    assert!(!probes.is_empty(), "web/e2e carries no probes");

    // README's probe lines: `- `script.cjs`: row · row · row`.
    let readme = read_doc("web/README.md");
    let mut listed: Vec<(String, Vec<String>)> = Vec::new();
    for line in readme.lines() {
        let Some(rest) = line.strip_prefix("- `") else {
            continue;
        };
        let Some((script, rows)) = rest.split_once("`: ") else {
            continue;
        };
        if !script.ends_with(".cjs") {
            continue;
        }
        listed.push((
            script.to_string(),
            rows.split(" · ").map(str::to_string).collect(),
        ));
    }
    assert!(!listed.is_empty(), "web/README.md lists no probes");
    let mut listed_names: Vec<String> = listed.iter().map(|(s, _)| s.clone()).collect();
    listed_names.sort();
    assert_eq!(probes, listed_names, "web/e2e's probes vs README's list");

    for (script, rows) in &listed {
        let src = read_doc(&format!("web/e2e/{script}"));
        // Every `check(` call: `state`, then the quoted row name (the call
        // may wrap lines, so skip whitespace between the tokens).
        let mut names: Vec<String> = Vec::new();
        for segment in src.split("check(").skip(1) {
            let mut rest = segment.trim_start();
            let Some(after_state) = rest.strip_prefix("state") else {
                panic!("{script}: a check( call that does not pass state first");
            };
            rest = after_state.trim_start();
            let rest = rest
                .strip_prefix(',')
                .unwrap_or_else(|| panic!("{script}: a check( call without a name slot"));
            let rest = rest.trim_start();
            let Some(quoted) = rest.strip_prefix('\'') else {
                panic!("{script}: a check( call whose name is not a quoted literal");
            };
            let name = quoted.split('\'').next().unwrap_or_default();
            assert!(!name.is_empty(), "{script}: an empty check name");
            names.push(name.to_string());
        }
        assert!(!names.is_empty(), "{script} carries no check rows");
        assert_eq!(&names, rows, "{script}'s check names vs README's rows");
    }
}
