//! Doc-drift and doc-sync tests, consolidated here to keep `parser.rs`
//! focused on language syntax and `main.rs` on the binary. Each test pins an
//! invariant between `docs/` and the code:
//!
//! - doc examples must parse (`parses_language_doc_examples`,
//!   `parses_db_notation_examples`);
//! - the backlog index in DESIGN.md must match `docs/backlog/`, every item
//!   file must parse, and legacy numbers must resolve
//!   (`backlog_index_sync`);
//! - the ADR index must list every ADR file (`backlog_index_sync`);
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
use crate::validator::{STDLIB_DIR, STDLIB_FILES, lint_glossary};

fn repo_path(rel: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn read_doc(rel: &str) -> String {
    std::fs::read_to_string(repo_path(rel)).unwrap_or_else(|e| panic!("failed to read {rel}: {e}"))
}

/// Backlog item files under `docs/backlog/` as (hash, filename), sorted.
fn backlog_item_files() -> Vec<(String, String)> {
    let dir = repo_path("docs/backlog");
    let mut items = Vec::new();
    for entry in std::fs::read_dir(dir).expect("docs/backlog must exist") {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name == "LEGACY.md" || !name.ends_with(".md") {
            continue;
        }
        let hash = name
            .split('-')
            .next()
            .unwrap_or_else(|| panic!("backlog item {name} must start with a hash"));
        assert!(
            hash.len() == 12
                && hash
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "backlog item {name} must start with a 12-character lowercase hex hash, got {hash:?}"
        );
        items.push((hash.to_string(), name));
    }
    items.sort_unstable();
    items
}

/// Backlog links in DESIGN.md's `## Backlog` section, as
/// (hash, path) in document order.
fn design_backlog_links(design: &str) -> Vec<(String, String)> {
    let section = design
        .split("## Backlog")
        .nth(1)
        .expect("DESIGN.md Backlog section found");
    let mut links = Vec::new();
    for line in section.lines() {
        let Some(rest) = line.trim_start().strip_prefix("- [#") else {
            continue;
        };
        let (hash, rest) = rest.split_once(" — ").expect("backlog link has a title");
        let path = rest
            .split("](")
            .nth(1)
            .and_then(|p| p.split(')').next())
            .expect("backlog link has a path");
        links.push((hash.to_string(), path.to_string()));
    }
    links
}

/// Rows of `docs/backlog/LEGACY.md`, as (number, target).
fn legacy_rows() -> Vec<(u32, String)> {
    let text = read_doc("docs/backlog/LEGACY.md");
    let mut rows = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("| #") else {
            continue;
        };
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let Ok(n) = digits.parse() else { continue };
        let Some((_, target)) = rest.split_once(" | ") else {
            continue;
        };
        let target = target.trim_end_matches(" |").trim().to_string();
        rows.push((n, target));
    }
    rows
}

/// The item file name for a hash, if it exists.
fn backlog_file_by_hash(hash: &str) -> Option<String> {
    let dir = repo_path("docs/backlog");
    for entry in std::fs::read_dir(dir).ok()? {
        let name = entry.ok()?.file_name().into_string().ok()?;
        if name.starts_with(&format!("{hash}-")) {
            return Some(name);
        }
    }
    None
}

/// The item file name a legacy number resolves to, if it is still open.
fn backlog_path_for_legacy(n: u32) -> Option<String> {
    let target = legacy_rows().into_iter().find(|(num, _)| *num == n)?.1;
    let hash = target.strip_prefix('#')?;
    backlog_file_by_hash(hash)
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
    let emit = |reconciler: &mut crate::reconcile::Reconciler,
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
    let point = |p: Point| format!("point({}, {})", p.x, p.y);
    match &ev.kind {
        EventKind::PointerDown(p) => format!("use(ui.event.pointer.down({}))", point(*p)),
        EventKind::PointerMove(p) => format!("use(ui.event.pointer.move({}))", point(*p)),
        EventKind::PointerUp(p) => format!("use(ui.event.pointer.up({}))", point(*p)),
        EventKind::Click { at, tag } => match tag {
            None => format!("use(ui.event.click({}))", point(*at)),
            Some(t) => format!("use(ui.event.click({}, {:?}))", point(*at), t),
        },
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
        EventKind::Text(text) => format!("use(ui.event.text({text:?}))"),
        EventKind::FocusGained => "use(ui.event.focus.gained())".into(),
        EventKind::FocusLost => "use(ui.event.focus.lost())".into(),
        EventKind::Scrolled(p) => format!("use(ui.event.scrolled({}))", point(*p)),
        EventKind::Moved(p) => format!("use(ui.event.moved({}))", point(*p)),
        // The tear-off commit's machinery routes it before any view sees
        // it (ADR-0141: the select-mode delivery intercepts); the arm
        // exists for exhaustiveness.
        EventKind::Torn { at, .. } => format!("use(ui.event.torn({}))", point(*at)),
        // The resize commit's payload is position + size pairs (ADR-0074);
        // no doc-test tree captures it, the arm exists for exhaustiveness.
        EventKind::Resized(r) => format!(
            "use(ui.event.resized(point({}, {}), size({}, {})))",
            r.x, r.y, r.w, r.h
        ),
        // The slide commit (ADR-0176) is machinery's; no doc-test tree
        // captures it, the arm exists for exhaustiveness.
        EventKind::Slid { value, tag } => match tag {
            None => format!("use(ui.event.slid({value}))"),
            Some(t) => format!("use(ui.event.slid({value}, {t:?}))"),
        },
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
    let text = crate::validator::read_stdlib_text().expect("stdlib readable");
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
        "provide(ui.event.click(pt)::\n    test.eq(pt, point(3.0, 4.0))\nend, [\n    use(ui.event.click(point(3.0, 4.0)))\n])",
    );
    assert_eq!(sols.len(), 1);
    let (_, pt_items) = bound(&sols[0], "pt")
        .resolve_box()
        .expect("the delivered point is a point");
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
fn backlog_index_sync() {
    // DESIGN.md's Backlog Index and docs/backlog/ must agree: every open
    // item is listed by its hash, every link resolves, each item file
    // declares its kind and status, and legacy numbers resolve.
    let design = read_doc("docs/DESIGN.md");
    let links = design_backlog_links(&design);
    assert!(!links.is_empty(), "DESIGN.md Backlog Index has no items");

    let mut hashes: Vec<String> = links.iter().map(|(h, _)| h.clone()).collect();
    hashes.sort();
    let mut deduped = hashes.clone();
    deduped.dedup();
    assert_eq!(
        hashes, deduped,
        "DESIGN.md Backlog Index has duplicate hashes"
    );

    let files = backlog_item_files();
    let file_hashes: Vec<String> = files.iter().map(|(h, _)| h.clone()).collect();
    assert_eq!(
        hashes, file_hashes,
        "DESIGN.md Backlog Index does not match docs/backlog/ contents"
    );

    for (hash, name) in &files {
        let text = read_doc(&format!("docs/backlog/{name}"));
        let first = text.lines().next().unwrap_or("");
        assert!(
            first.starts_with(&format!("# #{hash} — ")),
            "backlog item {name} must start with `# #{hash} — `, got {first:?}"
        );
        assert!(
            text.contains("- **Kind**: "),
            "backlog item {name} is missing its Kind line"
        );
        assert!(
            text.contains("- **Status**: "),
            "backlog item {name} is missing its Status line"
        );
    }

    for (_, path) in &links {
        assert!(
            repo_path(&format!("docs/{path}")).exists(),
            "DESIGN.md Backlog Index links to missing docs/{path}"
        );
    }

    let rows = legacy_rows();
    let mut nums: Vec<u32> = rows.iter().map(|(n, _)| *n).collect();
    nums.sort_unstable();
    let mut deduped = nums.clone();
    deduped.dedup();
    assert_eq!(nums, deduped, "LEGACY.md has duplicate numbers");
    assert_eq!(
        nums,
        (1..=72).collect::<Vec<_>>(),
        "LEGACY.md must cover the original question numbers 1..=72 exactly once"
    );
    for (n, target) in &rows {
        if let Some(hash) = target.strip_prefix('#') {
            assert!(
                backlog_file_by_hash(hash).is_some(),
                "legacy #{n} points at missing backlog item #{hash}"
            );
        } else {
            assert!(
                target.starts_with("ADR-") || target.starts_with("resolved in place"),
                "legacy #{n} has an unrecognized target {target:?}"
            );
        }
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
        "demo.inspector.extra",
        "demo.style.panel",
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

    // (c) DESIGN.md's glossary list must not define index as a constraint
    let design = &sources
        .iter()
        .find(|(p, _)| p.ends_with("DESIGN.md"))
        .expect("docs/DESIGN.md present")
        .1;
    let glossary_table = design
        .split("## Glossary")
        .nth(1)
        .and_then(|rest| rest.split("## Subsystem Docs").next())
        .expect("DESIGN.md glossary list found");
    for banned in ["a constraint attached", "constraint attached to an attr"] {
        assert!(
            !glossary_table.contains(banned),
            "DESIGN.md glossary list contains index-as-constraint language {banned:?}"
        );
    }

    // (d) the undo-under-branching backlog item must reflect ADR-0009.
    let item_35_path =
        backlog_path_for_legacy(35).expect("legacy #35 must resolve to an open backlog item");
    let item_35 = read_doc(&format!("docs/backlog/{item_35_path}"));
    assert!(
        item_35.contains("ADR-0009"),
        "backlog item #35 does not reference ADR-0009"
    );
    assert!(
        item_35.contains("Undo under branching"),
        "backlog item #35 must keep its title"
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
    let glossary = crate::validator::read_stdlib_text().expect("can read mnt/stdlib");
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
    // question 20 is retired; the crosswalk must keep its ADR pair.
    let retired = read_doc("docs/backlog/LEGACY.md");
    assert!(
        retired.contains("| #20 | ADR-0014, ADR-0015 |"),
        "LEGACY.md should map question 20 to ADR-0014 + ADR-0015"
    );
    let language =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/language.md"))
            .expect("can read docs/language.md");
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
    let retired = read_doc("docs/backlog/LEGACY.md");
    assert!(
        retired.contains("| #20 | ADR-0014, ADR-0015 |"),
        "LEGACY.md should map question 20 to ADR-0014 + ADR-0015"
    );
    let language =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/language.md"))
            .expect("can read docs/language.md");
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
    let glossary = crate::validator::read_stdlib_text().expect("can read mnt/stdlib");
    assert!(
        glossary.contains("each accepting whatever a clause head accepts")
            && glossary.contains(
                "// Refs: adr/0005-map-pair-syntax.md (ADR-0005)\n//   adr/0015-comprehension-binding-slots.md (ADR-0015)"
            ),
        "the stdlib map.collect entry should use clause-head-slot phrasing and cite ADR-0015 (references live in the `// Refs:` comment above the entry)"
    );
    assert!(
        !glossary.contains("one name for the collected key"),
        "the stdlib must retire the pair-side bare-name framing (ADR-0015)"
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

/// ADR-0230: the stdlib directory is exactly the five named files, each
/// file's entries are sorted by ident, and no head is duplicated across the
/// set. This keeps the family split from decaying back into an append-log.
#[test]
fn stdlib_files_are_sorted_and_disjoint() {
    let mut names: Vec<String> = std::fs::read_dir(STDLIB_DIR)
        .expect("mnt/stdlib exists")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".mnt"))
        .collect();
    names.sort();
    let mut expected: Vec<String> = STDLIB_FILES.iter().map(|f| f.to_string()).collect();
    expected.sort();
    assert_eq!(
        names, expected,
        "mnt/stdlib file set changed; update STDLIB_FILES"
    );

    let mut seen = std::collections::HashSet::new();
    for (path, text) in crate::validator::read_stdlib_sources().expect("stdlib readable") {
        let entries = crate::validator::parse_entries(&text)
            .unwrap_or_else(|e| panic!("{path} failed to parse: {e:?}"));
        let heads: Vec<&str> = entries.iter().filter_map(|e| e.head.as_deref()).collect();
        let mut sorted = heads.clone();
        sorted.sort_unstable();
        assert_eq!(heads, sorted, "{path} entries are not sorted by ident");
        for head in heads {
            assert!(
                seen.insert(head.to_string()),
                "head {head} appears in more than one stdlib file"
            );
        }
    }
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
/// (read-own-source pattern, same as reading the stdlib sources). Scoped to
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
    // keep the stdlib constants referenced from tests too
    assert!(STDLIB_DIR.ends_with("mnt/stdlib"));
    assert_eq!(STDLIB_FILES.len(), 5);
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
    let glossary = crate::validator::read_stdlib_text().expect("can read mnt/stdlib");
    for term in ["commit(", "branch(", "basis(", "checkout("] {
        assert!(
            glossary.contains(term),
            "mnt/stdlib is missing a db-notation entry for {term:?}"
        );
    }
}

/// AC.4 — entry-count parity: the glossary data file parses to the same
/// number of top-level entries the old glossary markdown entries fence held.
#[test]
fn glossary_entry_count() {
    let data = crate::validator::read_stdlib_text().expect("can read mnt/stdlib");
    let entries = crate::validator::parse_entries(&data)
        .unwrap_or_else(|e| panic!("mnt/stdlib failed to parse: {e:?}"));
    // ADR-0225 added ui.step and ui.section.step (the step phase); ADR-0226
    // added bitmap.encoding.theme2; ADR-0231 added ui.view.tick and env.unix;
    // ADR-0233 added ui.step.mode's cases and ui.image.frames; ADR-0234
    // added ui.cycle and ui.section.cycle; ADR-0250 added the window bar and
    // route pairing vocabulary (ui.style.bar.*, ui.route.bar_for_frame,
    // ui.route.ring_for_frame, ui.route.parent, ui.route.press.gate,
    // ui.route.hit.captures.direct); ADR-0260 retired the surface marker;
    // ADR-0259 added ui.doc.style.caption; ADR-0261 added ui.section.extent
    // and ui.section.extent.walk; ADR-0265/0266/0267 added
    // db.tx.group, the span/group undo vocabulary, the ui.field.burst.*
    // helper, and ui.gesture.token; ADR-0270/0271 added bitmap.scale.down/up,
    // pattern.scale.down/up, ui.view.param.unset, and the db.doc.view style
    // rosters and row walk (body/card/heading.styles, style.rows); ADR-0278
    // added ui.view.tear.size; ADR-0279 added ui.morph.scroll,
    // ui.morph.scroll.reveal, and ui.section.scrolling and retired
    // string.editor.scroll and ui.field.multiline.clamp_scroll;
    // ADR-0289/0291 added ui.screen.active, ui.screen.activate,
    // ui.picker.columns, and the grid-walk helpers; ADR-0296 added the
    // generic test.morph/test.screen.at/test.screen.on fixtures and the
    // domain fixture entries (bitmap/pattern/sound/song/color.theme/repl/
    // history-view/picker); ADR-0298 added db.type.alias, text.runs, and
    // type.check.walk; ADR-0301/0302 added bitmap.scale.set,
    // bitmap.scroll.clamped, and repl.session.tail. Update this pin
    // deliberately with any vocabulary growth.
    assert_eq!(
        entries.len(),
        867,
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
    let data = crate::validator::read_stdlib_text().expect("can read mnt/stdlib");
    let entries = crate::validator::parse_entries(&data)
        .unwrap_or_else(|e| panic!("mnt/stdlib failed to parse: {e:?}"));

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
        design.contains("mnt/stdlib") && design.contains("authoritative"),
        "DESIGN.md should point at mnt/stdlib as the authoritative definitions"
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
        open.contains("backlog"),
        "database.md's Open Questions section should point at the backlog"
    );
    let retired = read("docs/backlog/LEGACY.md");
    assert!(
        retired.contains("| #16 | ADR-0035 |"),
        "LEGACY.md should map the structured-text question (#16) to ADR-0035"
    );
    let validator_path =
        backlog_path_for_legacy(17).expect("legacy #17 must resolve to an open backlog item");
    let validator = read(&format!("docs/backlog/{validator_path}"));
    assert!(
        validator.contains("schemas"),
        "the validator-depth backlog item should keep the schema-validation task"
    );
    let agents = read("AGENTS.md");
    assert!(
        agents.contains("mnt/stdlib"),
        "AGENTS.md should reference the stdlib source directory"
    );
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
    let retired = read_doc("docs/backlog/LEGACY.md");
    assert!(
        retired.contains("| #51 | ADR-0017 |"),
        "LEGACY.md should map question 51 to ADR-0017"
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
map.get(ok(size(320.0, 16.0)), props, ui.section.size())
kids = [sel, txt]
ui.text(_, s) = txt
test.eq("[ui.morph.value(\"beta\")]", s)
// the keyboard flow through the handle clause: the press places the
// caret (x 40 = grapheme 5), the arrow moves it, the key inserts
test.deliver(e, ui.event.pointer.down(point(40.0, 4.0)))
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

/// ADR-0196 — the board export's round-trip claim: export the demo home
/// board from a loaded machine (after a live layout edit), load the text
/// into a fresh glossary+demo machine through the ordinary loader, and
/// assert the exported board/morph datoms match the live source machine.
/// A drift check also compares the exported entries against the matching
/// demo.mnt entries modulo ordering/comments (same ids, heads, and item-head
/// multisets).
#[test]
fn board_export_round_trips_the_home_board() {
    let glossary = crate::validator::read_stdlib_text().expect("stdlib readable");
    let demo = crate::validator::read_demo_text().expect("demo readable");
    let mut source = crate::glossary::load_machine_with(&[&glossary, &demo]);

    let run = |m: &mut crate::interp::machine::Machine, src: &str| {
        let items = parse_top(src).expect("goal parses");
        let (p, named) = crate::interp::lower::lower(&items, &mut m.idents).expect("goal lowers");
        m.ask(p, named)
            .map(|s| s.map(|sol| sol.bindings))
            .collect::<Vec<_>>()
    };
    let binding = |sol: &[(String, crate::value::Value)], name: &str| {
        sol.iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("solution binds no {name}"))
    };

    // A live layout edit: retarget a home-board morph's label (same attr,
    // new value — the loader's per-key diff updates it in place).
    let edit = run(
        &mut source,
        r#"db.retract(_, [[demo.morph.home.link.text(), db.label(), "text"]]), db.transact(_, [[demo.morph.home.link.text(), db.label(), "text moved"]])"#,
    );
    assert!(
        matches!(edit.as_slice(), [Ok(_)]),
        "live edit commits: {edit:?}"
    );

    let exported = run(&mut source, "ui.board.export(text, demo.board())");
    assert!(
        matches!(exported.as_slice(), [Ok(_)]),
        "board export succeeds: {exported:?}"
    );
    let Ok(sol) = &exported[0] else {
        unreachable!()
    };
    let text = binding(sol, "text")
        .resolve_string()
        .expect("export binds a string")
        .to_string();

    // The exported entity set: demo.board + its morph children.
    let board_id = source
        .idents
        .resolve("demo.board")
        .expect("demo.board ident");
    let parent_attr = source
        .idents
        .resolve("ui.morph.parent")
        .expect("ui.morph.parent ident");
    let board_ref = crate::value::Value::box_(board_id, Vec::new());
    let morph_ids = source.checkout.entities_by_value(parent_attr, &board_ref);
    assert!(!morph_ids.is_empty(), "the home board has morphs");
    let mut exported_ids = morph_ids.clone();
    exported_ids.push(board_id);
    exported_ids.sort_unstable();
    exported_ids.dedup();

    // Every emitted entry parses as DB notation; entry count matches.
    let entries = crate::validator::parse_entries(&text).expect("export parses as entries");
    assert_eq!(
        entries.len(),
        exported_ids.len(),
        "one entry per board/morph entity"
    );

    // Drift check against mnt/demo.mnt: the matching entries carry the same
    // id, head, and item-head multiset (order/comments ignored).
    fn db_id_of(entry: &crate::validator::Entry) -> Option<String> {
        for item in &entry.items {
            if let Ast::Box { head, items } = &item.node
                && head == "db.id"
            {
                if let Some(Ast::Str(id)) = items.first().map(|i| &i.node) {
                    return Some(id.clone());
                }
            }
        }
        None
    }
    fn item_heads(entry: &crate::validator::Entry) -> Vec<String> {
        let mut heads: Vec<String> = entry
            .items
            .iter()
            .filter_map(|item| match &item.node {
                Ast::Box { head, .. } if head != "db.id" => Some(head.clone()),
                Ast::ListClause(..) => Some("predicate".to_string()),
                Ast::BoxClause(name, ..) => Some(name.clone()),
                _ => None,
            })
            .collect();
        heads.sort();
        heads
    }
    let wanted: std::collections::HashSet<String> =
        exported_ids.iter().map(|id| id.to_string()).collect();
    let demo_entries = crate::validator::parse_entries(&demo).expect("demo.mnt parses");
    let demo_subset: Vec<_> = demo_entries
        .iter()
        .filter(|e| db_id_of(e).is_some_and(|id| wanted.contains(&id)))
        .collect();
    assert_eq!(
        demo_subset.len(),
        entries.len(),
        "demo.mnt carries exactly the exported board/morph entries"
    );
    for exported in &entries {
        let id = db_id_of(exported).expect("every exported entry pins db.id");
        let src = demo_subset
            .iter()
            .find(|e| db_id_of(e).as_deref() == Some(id.as_str()))
            .unwrap_or_else(|| panic!("no demo.mnt entry for {id}"));
        assert_eq!(exported.head, src.head, "entry head drift for {id}");
        assert_eq!(
            item_heads(exported),
            item_heads(src),
            "item heads drift for {id}"
        );
    }

    // Load the exported text into a fresh glossary+demo machine through the
    // existing loader; the pinned ids update the same entities in place.
    let mut target = crate::glossary::load_machine_with(&[&glossary, &demo]);
    let summary = crate::glossary::load_glossary_into(
        &mut target.db,
        &mut target.checkout,
        &text,
        None,
        crate::db::TxStamp::Fresh,
    )
    .expect("exported text loads");
    assert_eq!(summary.entities_minted, 0, "reload mints no entities");

    let datoms_of = |m: &crate::interp::machine::Machine, e: uuid::Uuid| {
        let mut rows: Vec<(uuid::Uuid, crate::value::Value)> = m
            .checkout
            .datoms(Some(e), None, None)
            .map(|d| (d.attribute, d.value))
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        rows
    };
    for id in &exported_ids {
        assert_eq!(
            datoms_of(&source, *id),
            datoms_of(&target, *id),
            "exported datoms survive reload for {id}"
        );
    }
    assert!(
        text.contains("text moved"),
        "the live edit is in the exported text"
    );
}

/// ADR-0196 — a runtime-created board without a db.ident is refused loudly,
/// naming the board's uuid and the missing ident (no partial output).
#[test]
fn board_export_refuses_a_board_without_ident() {
    let glossary = crate::validator::read_stdlib_text().expect("stdlib readable");
    let mut m = crate::glossary::load_machine_with(&[&glossary]);
    let items = parse_top(
        "uuid.now(b), db.transact(_, [[b, db.schema(), ui.board()]]), ui.board.export(_, b)",
    )
    .expect("goal parses");
    let (p, named) = crate::interp::lower::lower(&items, &mut m.idents).expect("goal lowers");
    let sols: Vec<_> = m.ask(p, named).by_ref().collect();
    assert_eq!(sols.len(), 1, "the refusal is one thrown solution");
    match &sols[0] {
        Err(v) => {
            let msg = v.resolve_string().expect("the refusal throws a string");
            assert!(
                msg.contains("no db.ident") && msg.contains("cannot export board"),
                "refusal message names the missing ident: {msg}"
            );
        }
        Ok(b) => panic!("expected a throw, got {b:?}"),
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
