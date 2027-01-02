//! The events of a simulation, and that they hold what `Session` computes.
#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_session::{BatchSettings, Session};
use ohmic_wasm::{CheckReport, Column, Event, Host, Limits, Place, Request, check, simulate};

/// Collects events. Its clock moves by `tick` milliseconds each time it is read.
struct Recorder {
    tick: f64,
    time: Mutex<f64>,
    events: Mutex<Vec<Event>>,
}

impl Host for Recorder {
    fn now(&self) -> f64 {
        let mut time = self.time.lock().unwrap();
        *time += self.tick;
        *time
    }

    fn emit(&self, event: Event) -> SimResult<()> {
        self.events.lock().unwrap().push(event);
        Ok(())
    }
}

fn run_with(request: &Request, tick: f64) -> Vec<Event> {
    let host = Recorder { tick, time: Mutex::new(0.0), events: Mutex::default() };
    simulate(request, &host).unwrap();
    host.events.into_inner().unwrap()
}

fn request(netlist: &str) -> Request {
    Request { netlist: netlist.to_owned(), ..Request::default() }
}

fn run(netlist: &str) -> Vec<Event> {
    run_with(&request(netlist), 1.0)
}

/// A table put together from its events: variables, columns, completeness.
struct Collected {
    names: Vec<String>,
    requested: Vec<bool>,
    columns: Vec<Column>,
    complete: bool,
}

fn tables(events: &[Event]) -> Vec<Collected> {
    let mut tables: Vec<Collected> = Vec::new();
    for event in events {
        match event {
            Event::Table { table, variables, .. } => {
                assert_eq!(*table, tables.len());
                tables.push(Collected {
                    names: variables.iter().map(|variable| variable.name.clone()).collect(),
                    requested: variables.iter().map(|variable| variable.requested).collect(),
                    columns: vec![Column::default(); variables.len()],
                    complete: false,
                });
            }
            Event::Rows { table, count, columns } => {
                assert_eq!(columns.len(), tables[*table].columns.len());
                for (all, new) in tables[*table].columns.iter_mut().zip(columns) {
                    assert_eq!(new.real.len(), *count);
                    all.real.extend(&new.real);
                    if let Some(new) = &new.imaginary {
                        assert_eq!(new.len(), *count);
                        all.imaginary.get_or_insert_default().extend(new);
                    }
                }
            }
            Event::TableEnd { table, complete } => tables[*table].complete = *complete,
            _ => {}
        }
    }
    tables
}

fn errors(events: &[Event]) -> Vec<String> {
    let error = |event: &Event| match event {
        Event::Point { error, .. } | Event::AnalysisEnd { error, .. } => error.clone(),
        _ => None,
    };
    events.iter().filter_map(error).collect()
}

fn codes(report: &CheckReport) -> Vec<&'static str> {
    report.diagnostics.iter().map(|message| message.code).collect()
}

/// The decks in `examples` without a script, which only the other front ends
/// run. Those in its folders take minutes without
/// optimization; the tests of the WebAssembly file run them.
fn examples() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let entries = root.read_dir().unwrap().map(|entry| entry.unwrap().path());
    let has_script = |path: &PathBuf| {
        std::fs::read_to_string(path).unwrap().lines().any(|line| line == ".control")
    };
    entries
        .filter(|path| path.extension().is_some_and(|kind| kind == "cir") && !has_script(path))
        .collect()
}

/// The bits, because some results are not numbers and must be equal too.
fn bits<'a>(values: impl IntoIterator<Item = &'a f64>) -> Vec<u64> {
    values.into_iter().map(|value| value.to_bits()).collect()
}

/// The models that stand beside a deck and are named in it, or in one of these models.
fn models_beside(path: &Path, text: &str) -> BTreeMap<String, String> {
    let beside = path.parent().unwrap().read_dir().unwrap().map(|entry| entry.unwrap().path());
    let mut others: Vec<(String, PathBuf)> = beside
        .filter(|path| {
            path.extension().is_some_and(|kind| {
                ["va", "v", "vams", "sv", "svh", "spef"].iter().any(|one| kind == *one)
            })
        })
        .map(|path| (path.file_name().unwrap().to_str().unwrap().to_owned(), path))
        .collect();
    let mut models = BTreeMap::new();
    let mut unread = vec![text.to_owned()];
    while let Some(text) = unread.pop() {
        let is_named = |(name, _): &(String, PathBuf)| text.contains(&format!("\"{name}\""));
        for (name, path) in others.extract_if(.., |other| is_named(other)) {
            let model = std::fs::read_to_string(path).unwrap();
            unread.push(model.clone());
            models.insert(name, model);
        }
    }
    models
}

/// Runs a deck both ways and compares everything exactly.
fn compare(path: &Path) {
    let name = path.display();
    // The PLL has 500,000 points, which takes long in a debug build. A tenth of its time shows the same.
    let text = std::fs::read_to_string(path).unwrap().replace(
        "N1 tb_pll_cp_intn\n",
        "N1 tb_pll_cp_intn C1_LP=200p C2_LP=20p T_SETTLE=10u CHECK=0\n",
    );
    let files = models_beside(path, &text);
    let events = run_with(&Request { files, ..request(&text) }, 1.0);
    let (session, _) = Session::parse(path.to_owned(), text, &[]);
    let cancel = CancelToken::default();
    let expected = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut found = tables(&events).into_iter();
    let mut ends = events.iter().filter_map(|event| match event {
        Event::AnalysisEnd { measurements, fourier, error, .. } => {
            Some((measurements, fourier, error))
        }
        _ => None,
    });
    for outcome in expected.iter().flat_map(|point| &point.analyses) {
        let (measurements, fourier, error) = ends.next().unwrap();
        assert_eq!(*error, outcome.error.as_ref().map(ToString::to_string), "{name}");
        let values: Vec<_> = measurements.iter().map(|found| found.value).collect();
        let right: Vec<_> =
            outcome.measurements.iter().map(|m| m.value.as_ref().ok().copied()).collect();
        assert_eq!(values, right, "{name}");
        assert_eq!(fourier.len(), outcome.fourier.len(), "{name}");
        for table in &outcome.tables {
            let found = found.next().unwrap();
            assert_eq!(found.complete, table.complete, "{name}");
            for (index, column) in table.columns.iter().enumerate() {
                assert_eq!(found.names[index], table.info.variables[index].name, "{name}");
                let step = table.info.values_per_cell();
                let Column { real, imaginary } = &found.columns[index];
                assert_eq!(bits(real), bits(column.iter().step_by(step)), "{name}: {index}");
                if let Some(imaginary) = imaginary {
                    assert_eq!(bits(imaginary), bits(column.iter().skip(1).step_by(2)), "{name}");
                }
            }
        }
    }
    assert!(found.next().is_none() && ends.next().is_none(), "{name}");
}

#[test]
fn the_examples_give_what_the_session_computes() {
    let decks = examples();
    assert!(decks.len() > 10);
    // A few decks take minutes in a debug build, so that several run at the same time.
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(deck) = decks.get(next.fetch_add(1, Ordering::Relaxed)) {
                    compare(deck);
                }
            });
        }
    });
}

#[test]
fn rows_arrive_while_the_analysis_runs() {
    let netlist = "t\nV1 a 0 sin(0 1 1k)\nR1 a 0 1k\n.tran 1u 2m 0 1u\n";
    let slow = run_with(&request(netlist), 1.0);
    let rows = |events: &[Event]| {
        events.iter().filter(|event| matches!(event, Event::Rows { .. })).count()
    };
    assert!(rows(&slow) > 10, "{}", rows(&slow));
    assert!(slow.iter().any(|event| matches!(event, Event::Progress { .. })));
    let fast = run_with(&request(netlist), 0.0);
    assert_eq!(rows(&fast), 1);
    assert_eq!(tables(&slow)[0].columns, tables(&fast)[0].columns);
}

#[test]
fn a_step_sweep_runs_point_after_point() {
    let events = run("t\n.param r=1k\nV1 a 0 1\nR1 a b {r}\nR2 b 0 1k\n.step param r list 1k 3k\n\
                      .op\n.meas op vb find v(b)\n");
    let labels: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Point { index, label, values, .. } => {
                Some((*index, label.as_str(), values[0].1))
            }
            _ => None,
        })
        .collect();
    assert_eq!(labels, [(0, "r=1e3", 1e3), (1, "r=3e3", 3e3)]);
    let measured: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::AnalysisEnd { measurements, .. } => measurements[0].value,
            _ => None,
        })
        .collect();
    assert!((measured[0] - 0.5).abs() < 1e-9 && (measured[1] - 0.25).abs() < 1e-9);
}

#[test]
fn every_analysis_ends_at_every_point_even_if_it_does_not_run_there() {
    let events = run("t\n.options dialect=hspice\n.param r=1k\nV1 a 0 1\nR1 a 0 r\n.op\n\
                      .ac dec 1 1 10 sweep data=d\n.data d r\n1k\n3k\n.enddata\n");
    let ends: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::AnalysisEnd { point, analysis, .. } => Some((*point, *analysis)),
            _ => None,
        })
        .collect();
    assert_eq!(ends, [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)]);
    assert_eq!(tables(&events).len(), 3);
}

#[test]
fn a_block_of_alter_can_add_an_analysis() {
    let netlist = "t\n.options dialect=hspice\n.param r=1k\nV1 a 0 1\nR1 a b r\nR2 b 0 1k\n.op\n\
                     .meas op vb find v(b)\n.alter weak\n.param r=3k\n.ac dec 1 1 10 sweep data=d\n\
                     .data d r\n1k\n2k\n.enddata\n.end\n";
    let events = run(netlist);
    let Event::Loaded(report) = &events[0] else { panic!("{events:?}") };
    let names: Vec<_> = report.analyses.iter().map(|analysis| analysis.name).collect();
    assert_eq!((names, report.points), (vec!["op", "ac"], 4));
    let labels: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Point { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    let expected = ["alter=0", "weak: alter=1", "weak: alter=1, r=1e3", "weak: alter=1, r=2e3"];
    assert_eq!(labels, expected);
    let ended = |event: &&Event| matches!(event, Event::AnalysisEnd { .. });
    assert_eq!(events.iter().filter(ended).count(), 8);
    let measured: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::AnalysisEnd { measurements, .. } => measurements.first()?.value,
            _ => None,
        })
        .collect();
    assert!((measured[0] - 0.5).abs() < 1e-9 && (measured[1] - 0.25).abs() < 1e-9);
}

#[test]
fn an_analysis_follows_a_stepped_parameter() {
    let events = run("t\n.param stop=1m\nV1 a 0 1\nR1 a 0 1\n.tran 10u {stop}\n\
                      .step param stop list 1m 2m\n");
    let tables = tables(&events);
    let ends = tables.iter().map(|table| *table.columns[0].real.last().unwrap());
    assert_eq!(ends.collect::<Vec<_>>(), [1e-3, 2e-3]);
}

#[test]
fn diagnostics_count_as_javascript_does() {
    // The first sign needs two units of UTF-16 and four bytes.
    let netlist = "\u{1f50c} t\nR1 a 0 1k\nR2 a 0 {\u{e9}}\n.op\n";
    let report = check(&request(netlist));
    assert!(!report.runnable);
    let place = report.diagnostics[0].place.clone().unwrap();
    let units: Vec<u16> = netlist.encode_utf16().collect();
    let marked = String::from_utf16(&units[place.from..place.to]).unwrap();
    assert!(marked.contains('\u{e9}'), "{marked:?}");
    assert_eq!(place.line, 3);
}

#[test]
fn includes_reach_only_the_given_files() {
    let netlist = "t\nV1 a 0 1\n.include parts/load.inc\n.op\n";
    let files = BTreeMap::from([("parts/load.inc".to_owned(), "R1 a 0 1k\nR2 a 0 oops\n".into())]);
    let report = check(&Request { files, ..request(netlist) });
    let place = report.diagnostics[0].place.clone().unwrap();
    assert_eq!((place.file.as_deref(), place.line), (Some("parts/load.inc"), 2));
    for path in ["/etc/hostname", "../x", "other.inc"] {
        let report = check(&request(&format!("t\nV1 a 0 1\n.include {path}\n.op\n")));
        assert_eq!(codes(&report), ["E0401"], "{path}");
    }
    let files = BTreeMap::from([("../x".to_owned(), String::new())]);
    let report = check(&Request { files, ..request(netlist) });
    assert_eq!((codes(&report), report.runnable), (vec!["E1103"], false));
}

/// The source of a compiled model can only be one of the files of the page.
#[test]
fn compiled_models_need_a_source_in_the_page() {
    let netlist = "t\nV1 a 0 1\n.osdi ./kit/osdi/part.osdi\n.model m part\nN1 a 0 m\n.op\n";
    let source = "`include \"disciplines.vams\"\nmodule part(p, n);\ninout p, n;\n\
                  electrical p, n;\nanalog I(p, n) <+ V(p, n) / 50;\nendmodule\n";
    let with = |name: &str| {
        let files = BTreeMap::from([(name.to_owned(), source.to_owned())]);
        let report = check(&Request { files, ..request(netlist) });
        (codes(&report).join(" "), report.runnable, report.notes)
    };
    let note = "the Verilog-A source `./kit/verilog-a/part/part.va` gives the model `part`";
    assert_eq!(with("kit/verilog-a/part/part.va"), (String::new(), true, vec![note.to_owned()]));
    assert_eq!(with("elsewhere/part.va"), ("W0404 E0607".to_owned(), false, Vec::new()));
    let report = check(&request("t\nR1 a 0 1\n.osdi /etc/x.osdi\n.op\n"));
    assert_eq!((codes(&report), report.runnable), (vec!["W0404"], true));
}

#[test]
fn what_a_page_cannot_do_is_said() {
    let codes = |netlist: &str| {
        let report = check(&request(netlist));
        assert!(!report.runnable, "{netlist}");
        assert_eq!(run(netlist).len(), 1, "{netlist}");
        codes(&report)
    };
    assert_eq!(codes("t\nR1 a 0 1\n.op\n.control\nrun\n.endc\n"), ["E1101"]);
    assert_eq!(codes("t\nR1 a 0 1\n"), ["W1101"]);
    let nothing = check(&Request { analyses: vec!["ac".into()], ..request("t\nR1 a 0 1\n.op\n") });
    assert_eq!(nothing.diagnostics[0].code, "E1103");
}

#[test]
fn limits_are_errors() {
    let with =
        |limits: Limits, netlist: &str| run_with(&Request { limits, ..request(netlist) }, 1.0);
    let code = |events: &[Event]| match &events[0] {
        Event::Loaded(report) => report.diagnostics.first().map(|message| message.code),
        _ => None,
    };
    let steps = "t\n.param r=1\nR1 a 0 {r}\n.step param r 1 100 1\n.op\n";
    let few = Limits { sweep_points: 50, ..Limits::default() };
    assert_eq!(code(&with(few, steps)), Some("E1102"));
    let small = Limits { unknowns: 2, ..Limits::default() };
    assert_eq!(code(&with(small, "t\nR1 a b 1\nR2 b 0 1\n.op\n")), Some("E1102"));
    let tiny = Limits { elements: 1, ..Limits::default() };
    assert_eq!(code(&with(tiny, "t\nR1 a b 1\nR2 b 0 1\n.op\n")), Some("E0612"));

    let sweep = "t\nV1 a 0 1\nR1 a 0 1\n.dc v1 0 1 1u\n.op\n";
    let events = with(Limits { analysis_points: 1000, ..Limits::default() }, sweep);
    assert!(errors(&events)[0].contains("1000001 points"), "{:?}", errors(&events));
    assert_eq!(tables(&events).len(), 1, "the operating point still runs");

    let long = "t\nV1 a 0 sin(0 1 1k)\nR1 a 0 1\n.tran 1u 10m 0 1u\n";
    let events = with(Limits { values: 5000, ..Limits::default() }, long);
    assert!(errors(&events)[0].contains("5000 numbers"), "{:?}", errors(&events));
    let partial = &tables(&events)[0];
    assert!(!partial.complete && partial.columns[0].real.len() > 1000);
}

#[test]
fn saved_signals_are_marked_or_added() {
    let rc = "t\nV1 a 0 ac 1\nR1 a b 1k\nC1 b 0 1u\n";
    let events = run(&format!("{rc}.ac dec 5 1 1k\n.print ac v(b) vdb(b)\n"));
    let table = &tables(&events)[0];
    assert_eq!(table.names.last().unwrap(), "vdb(b)");
    let marked: Vec<_> = table.names.iter().zip(&table.requested).filter(|(_, r)| **r).collect();
    assert_eq!(marked.len(), 2);
    assert!(table.columns[0].imaginary.is_none(), "the scale is real");
    assert!(table.columns.last().unwrap().imaginary.is_none(), "decibels are real");
    assert!(table.columns[1].imaginary.is_some());
    assert_eq!(*events.last().unwrap(), Event::Finished { diagnostics: Vec::new() });
}

/// Two sources of different voltages in parallel: no analysis gives a table.
#[test]
fn a_failed_analysis_says_nothing_about_saved_signals() {
    let circuit = "t\nV1 a 0 5\nV2 a 0 3\nI1 x 0 1m\nR1 x 0 1k\n.tran 1u 1m\n";
    let last = |saves: &str| {
        let events = run(&format!("{circuit}{saves}\n.end\n"));
        let failed = |event: &Event| matches!(event, Event::AnalysisEnd { error: Some(_), .. });
        assert!(events.iter().any(failed), "{events:?}");
        let Some(Event::Finished { diagnostics }) = events.last() else { panic!("no end") };
        diagnostics.iter().map(|found| found.message.clone()).collect::<Vec<_>>()
    };
    assert_eq!(last(".save v(x) v(nothing)"), Vec::<String>::new());
    // Nothing that ran, or failed to, could have given this one.
    assert_eq!(last(".print ac v(x)"), ["the ac results have no `v(x)`"]);
}

#[test]
fn a_saved_signal_that_no_table_has_is_reported() {
    let events = run("t\nV1 a 0 1\nR1 a 0 1k\n.op\n.save vdb(a) v(a)\n");
    let Some(Event::Finished { diagnostics }) = events.last() else { panic!("no end") };
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].message.contains("vdb(a)"));
    assert_eq!(diagnostics[0].place, None::<Place>);
}

#[test]
fn a_warning_about_a_result_comes_with_it() {
    let events = run("t\nV1 a 0 1\nR1 a 0 1k\nI1 x y 1m\nR2 x y 1k\nR3 y z 3k\nR4 z x 7k\n.op\n");
    let ends = events.iter().filter_map(|event| match event {
        Event::AnalysisEnd { diagnostics, error, .. } => Some((diagnostics, error)),
        _ => None,
    });
    let [(diagnostics, None)] = ends.collect::<Vec<_>>()[..] else { panic!("{events:?}") };
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].severity, "warning");
    assert!(diagnostics[0].message.contains("nothing connects `x` to ground"));
}

#[test]
fn a_failure_keeps_the_rest_of_the_results() {
    // Two sources disagree, so no analysis has a solution.
    let events = run("t\nV1 a 0 1\nV2 a 0 2\nR1 a 0 1\n.op\n.tran 1u 1m\n");
    assert_eq!(errors(&events).len(), 2);
    assert!(matches!(events.last(), Some(Event::Finished { .. })));
}

#[test]
fn a_host_that_refuses_ends_the_simulation() {
    struct Closed;
    impl Host for Closed {
        fn now(&self) -> f64 {
            0.0
        }
        fn emit(&self, event: Event) -> SimResult<()> {
            if matches!(event, Event::Rows { .. }) { Err(SimError::Cancelled) } else { Ok(()) }
        }
    }
    let result = simulate(&request("t\nR1 a 0 1\n.op\n"), &Closed);
    assert!(matches!(result, Err(SimError::Cancelled)), "{result:?}");
}

#[test]
fn currents_come_only_when_asked_for_and_at_the_first_point() {
    let netlist = "divider\nv1 a 0 10\nr1 a b {r}\nr2 b 0 1k\nc1 b 0 1u\n.param r=1k\n\
                   .step param r list 1k 2k\n.op\n.tran 1u 1m\n.end\n";
    let is_current = |event: &Event| matches!(event, Event::Currents { .. });
    let plain = run(netlist);
    assert!(!plain.iter().any(is_current));
    let asked = run_with(&Request { currents: true, ..request(netlist) }, 1.0);
    let found: Vec<&Event> = asked.iter().filter(|event| is_current(event)).collect();
    // Two analyses at one of two points, and nothing else is different.
    assert_eq!(found.len(), 2);
    assert_eq!(asked.iter().filter(|e| !is_current(e)).count(), plain.len());
    let [Event::Currents { table: 0, terminals, times, values }, Event::Currents { table: 1, .. }] =
        found[..]
    else {
        panic!("{found:?}")
    };
    assert_eq!(times, &[0.0]);
    let r2 = terminals.iter().position(|one| one.element == "r2" && one.index == 0).unwrap();
    assert!((values[r2] - 5e-3).abs() < 1e-8);
}

#[test]
fn models_in_verilog_a_work_and_their_texts_belong_to_the_analysis() {
    let model = "`include \"disciplines.vams\"\nmodule part(p, n);\ninout p, n;\n\
                 electrical p, n;\nanalog begin\nI(p, n) <+ V(p, n) / 1k;\n\
                 $strobe(\"%g V\", V(p, n));\nend\nendmodule\n";
    let files = BTreeMap::from([("lib/part.va".to_owned(), model.to_owned())]);
    let netlist = "t\n.hdl lib/part.va\n.model m part\nI1 0 a 1m\nN1 a 0 m\n.op\n";
    let events = run_with(&Request { files, ..request(netlist) }, 1.0);
    let texts = events.iter().find_map(|event| match event {
        Event::AnalysisEnd { texts, error: None, .. } => Some(texts.clone()),
        _ => None,
    });
    assert_eq!(texts, Some(vec!["1 V".to_owned()]));
    assert_eq!(tables(&events)[0].columns.len(), 1);
}

/// The page bounds the size of digital modules, and reads what they need from its files.
#[test]
fn digital_modules_are_bounded() {
    let module = "module part #(parameter last = 1) (output [3:0] y);\nreg [7:0] store [0:last];\n\
                  initial $readmemh(\"start.hex\", store);\nassign y = store[1];\nendmodule\n";
    let run = |parameters: &str| {
        let files = [("lib/part.v", module), ("lib/start.hex", "1 a")];
        let files = files.map(|(name, text)| (name.to_owned(), text.to_owned())).into();
        let netlist = format!("t\n.hdl lib/part.v\nN1 a b c d part {parameters}\n.op\n");
        run_with(&Request { files, ..request(&netlist) }, 1.0)
    };
    let events = run("");
    let levels = tables(&events)[0].columns.iter().map(|column| column.real[0]).collect::<Vec<_>>();
    assert_eq!(levels, [1.0, 0.0, 1.0, 0.0]);
    let events = format!("{:?}", run("last=10000000"));
    assert!(events.contains("more than 67108864 bits"), "{events}");
}

#[test]
fn vectors_of_modules_and_open_nodes_reach_the_page() {
    let module = "`timescale 1ns/1ps\nmodule hold(input [1:0] d, input en, output [1:0] q);\n\
                  assign #1 q = en ? d : 2'bzz;\nendmodule\n";
    let netlist = "Three states\n.hdl hold.v\nVe en 0 pulse(0 5 10n 1p 1p 20n)\nV1 d1 0 5\n\
                   N1 [d1 0] en [q1 q0] hold\n.tran 1n 50n\n.end\n";
    let files = BTreeMap::from([("hold.v".to_owned(), module.to_owned())]);
    let events = run_with(&Request { files, ..request(netlist) }, 1.0);
    assert_eq!(errors(&events), [""; 0]);
    let table = events.iter().find_map(|event| match event {
        Event::Table { buses, variables, .. } => Some((buses, variables)),
        _ => None,
    });
    let (buses, variables) = table.unwrap();
    let bus = buses.iter().find(|bus| bus.name == "n1.q").unwrap();
    assert_eq!(
        (bus.range, &bus.bits[..]),
        (Some((1, 0)), &["v(q1)", "v(q0)"].map(String::from)[..])
    );
    let column = variables.iter().position(|variable| variable.name == "v(q1)").unwrap();
    let nodes = events.iter().filter_map(|event| match event {
        Event::Openings { nodes, .. } => Some(nodes),
        _ => None,
    });
    let times: Vec<f64> = nodes
        .flatten()
        .filter(|node| node.column == column)
        .flat_map(|n| n.times.clone())
        .collect();
    assert_eq!(times.len(), 3, "{times:?}");
    for (time, expected) in times.iter().zip([1e-9, 11e-9, 31e-9]) {
        assert!((time - expected).abs() < 0.1e-9, "{times:?}");
    }
}

#[test]
fn a_failed_test_of_a_module_is_an_error_beside_its_results() {
    let module = "module bench(input logic a);\ninitial #1 assert (a);\nendmodule\n";
    let netlist = "t\n.hdl bench.sv\nV1 a 0 0\nR1 a 0 1k\nN1 a bench\n.tran 1n 5n\n.end\n";
    let files = BTreeMap::from([("bench.sv".to_owned(), module.to_owned())]);
    let events = run_with(&Request { files, ..request(netlist) }, 1.0);
    let said = format!("{events:?}");
    assert!(said.contains("severity: \"error\", code: \"E1104\""), "{said}");
    assert!(tables(&events)[0].complete, "{said}");
}

#[test]
fn options_that_only_the_command_line_shows_give_a_warning() {
    let report = check(&request("t\nV1 a 0 1\nR1 a 0 1\n.options acct seedinfo\n.op\n"));
    assert_eq!((report.runnable, report.diagnostics.len()), (true, 2), "{report:?}");
}
