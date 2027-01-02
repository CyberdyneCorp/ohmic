use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;

use super::*;
use crate::fixture::tran_table;

/// Long enough for a busy machine; a passing test never waits this long.
const PATIENCE: Duration = Duration::from_secs(20);

struct Script<F>(F);

impl<F: Fn(&Reporter, &CancelToken) -> SimResult<()> + Send + Sync> Simulator for Script<F> {
    fn simulate(&self, reporter: &Reporter, cancel: &CancelToken) -> SimResult<()> {
        self.0(reporter, cancel)
    }
}

fn runner(
    script: impl Fn(&Reporter, &CancelToken) -> SimResult<()> + Send + Sync + 'static,
) -> (Scripted, Receiver<()>) {
    let (sender, woken) = channel();
    let wake: Wake = Arc::new(move || {
        // The test may have ended while the thread still reports.
        let _ = sender.send(());
    });
    (Scripted { runner: Runner::new(wake), script: Arc::new(Script(script)) }, woken)
}

/// A runner that always runs the same thing.
struct Scripted {
    runner: Runner,
    script: Arc<dyn Simulator>,
}

impl Scripted {
    fn start(&mut self) -> std::io::Result<()> {
        self.runner.start(Arc::clone(&self.script))
    }
}

impl std::ops::Deref for Scripted {
    type Target = Runner;

    fn deref(&self) -> &Runner {
        &self.runner
    }
}

/// Collects events, sleeping until woken, up to the end of the run.
fn until_finished(runner: &Runner, woken: &Receiver<()>) -> Vec<Event> {
    let mut events = Vec::new();
    loop {
        while let Some(event) = runner.next_event() {
            let last = matches!(event, Event::Finished { .. });
            events.push(event);
            if last {
                return events;
            }
        }
        assert_ne!(woken.recv_timeout(PATIENCE), Err(RecvTimeoutError::Timeout));
    }
}

fn wait_for_cancel(cancel: &CancelToken) -> SimResult<()> {
    loop {
        cancel.check()?;
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn batches_carry_every_row_in_order() {
    let table = tran_table(5000);
    let expected = table.columns.clone();
    let (mut runner, woken) = runner(move |reporter, _| {
        let mut sink = BatchSink::new("tran".to_owned(), reporter, true);
        sink.begin(&table.info)?;
        for index in 0..5000 {
            let row: Vec<f64> = table.columns.iter().map(|column| column[index]).collect();
            sink.row(&row)?;
        }
        sink.end()?;
        assert_eq!(sink.copy.unwrap().into_tables()[0].columns, table.columns);
        Ok(())
    });
    runner.start().unwrap();
    let events = until_finished(&runner, &woken);
    assert!(matches!(&events[0], Event::Begin { label, .. } if label == "tran"));
    let mut rows = Vec::new();
    for event in &events {
        if let Event::Rows(more) = event {
            assert_eq!(more.len() % 4, 0);
            rows.extend_from_slice(more);
        }
    }
    let expected: Vec<f64> =
        (0..5000).flat_map(|row| expected.iter().map(move |column| column[row])).collect();
    assert_eq!(rows, expected);
    assert!(matches!(events[events.len() - 2], Event::End));
}

#[test]
fn stopping_ends_the_run_as_cancelled() {
    let (mut runner, woken) = runner(|_, cancel| wait_for_cancel(cancel));
    runner.start().unwrap();
    runner.stop();
    let events = until_finished(&runner, &woken);
    assert!(matches!(events[..], [Event::Finished { cancelled: true, .. }]), "{events:?}");
}

#[test]
fn a_new_run_silences_the_old_one() {
    let started = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&started);
    let (mut runner, woken) = runner(move |reporter, cancel| {
        let number = count.fetch_add(1, Ordering::SeqCst);
        if number == 0 {
            let _ = wait_for_cancel(cancel);
        }
        reporter.send(Event::Trouble(format!("run {number}")))
    });
    runner.start().unwrap();
    // The first run must have taken number 0 before the second starts.
    let since = Instant::now();
    while started.load(Ordering::SeqCst) == 0 {
        assert!(since.elapsed() < PATIENCE);
        std::thread::yield_now();
    }
    runner.start().unwrap();
    let events = until_finished(&runner, &woken);
    let texts: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Trouble(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["run 1"]);
}

#[test]
fn a_panic_is_reported_as_an_error() {
    let (mut runner, woken) = runner(|_, _| panic!("this panic is part of the test"));
    runner.start().unwrap();
    let events = until_finished(&runner, &woken);
    assert!(matches!(&events[0], Event::Trouble(text) if text.contains("internal error")));
    assert!(matches!(events[1], Event::Finished { cancelled: false, .. }));
}

#[test]
fn a_file_in_the_middle_of_a_write_is_left_alone() {
    let stamp = |size| Some((std::time::SystemTime::UNIX_EPOCH, size));
    let mut watched = Watched::new(vec![stamp(100), stamp(7)]);
    assert_eq!(watched.look(vec![stamp(0), stamp(7)]), None);
    assert_eq!(watched.look(vec![stamp(120), stamp(7)]), None);
    let changed = Changed { netlist: true, includes: false };
    assert_eq!(watched.look(vec![stamp(120), stamp(7)]), Some(changed));
    assert_eq!(watched.look(vec![stamp(120), stamp(7)]), None);
    // A file that is gone stays a change, and so does an included one.
    assert_eq!(watched.look(vec![None, stamp(8)]), None);
    let changed = Changed { netlist: true, includes: true };
    assert_eq!(watched.look(vec![None, stamp(8)]), Some(changed));
}

#[test]
fn a_file_that_is_written_while_it_is_read_is_read_again() {
    let size = std::cell::Cell::new(3);
    let stamps = || vec![Some((std::time::SystemTime::UNIX_EPOCH, size.get()))];
    let mut watched = Watched::new(stamps());
    size.set(5);
    assert!(watched.poll(stamps, || panic!("read too early")).is_none());
    // Another program empties the file just before it is read.
    let emptied = || {
        size.set(0);
        Some(Some(String::new()))
    };
    assert!(watched.poll(stamps, emptied).is_none());
    size.set(10);
    assert!(watched.poll(stamps, || panic!("read too early")).is_none());
    let change = watched.poll(stamps, || Some(Some("a netlist\n".to_owned()))).unwrap();
    assert_eq!(change.netlist, Some(Some("a netlist\n".to_owned())));
    assert!(watched.poll(stamps, || None).is_none());
}

#[test]
fn a_changed_file_is_noticed() {
    let file = std::env::temp_dir().join(format!("ohmic-tui-watch-{}.cir", std::process::id()));
    std::fs::write(&file, "one").unwrap();
    let (runner, woken) = runner(|_, _| Ok(()));
    let stop = CancelToken::default();
    runner.watch(vec![file.clone()], stop.clone()).unwrap();
    // A change before the first look at the file goes unseen, so keep changing.
    let since = Instant::now();
    let mut text = String::new();
    while woken.recv_timeout(Duration::from_secs(1)).is_err() {
        assert!(since.elapsed() < PATIENCE);
        text.push_str("more\n");
        std::fs::write(&file, &text).unwrap();
    }
    let Some(Event::FileChanged(change)) = runner.next_event() else { panic!("no change") };
    assert!(change.netlist.is_some_and(|found| found.is_some_and(|text| text.contains("more"))));
    assert!(!change.includes);
    stop.cancel();
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn repeated_analyses_are_numbered() {
    let analyses = [AnalysisSpec::Op, AnalysisSpec::Dc(Vec::new()), AnalysisSpec::Op];
    let names: Vec<String> = (0..3).map(|index| analysis_name(&analyses, index)).collect();
    assert_eq!(names, ["op", "dc", "op 2"]);
}

/// Runs a netlist from a file and returns everything it reports.
fn run_netlist(name: &str, text: &str) -> Vec<Event> {
    // The file does not exist: the text alone is simulated.
    let path = std::env::temp_dir().join(format!("ohmic-tui-{name}-{}.cir", std::process::id()));
    let (sender, woken) = channel();
    let wake: Wake = Arc::new(move || {
        let _ = sender.send(());
    });
    let mut runner = Runner::new(wake);
    runner
        .start(Arc::new(Netlist { path, text: text.to_owned(), context: LoadContext::default() }))
        .unwrap();
    until_finished(&runner, &woken)
}

fn labels(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Begin { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect()
}

/// The sources that take the place of compiled models stand above what the script prints.
#[test]
fn a_script_gets_the_models_of_a_kit() {
    let folder = std::env::temp_dir().join(format!("ohmic-tui-kit-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("verilog-a")).unwrap();
    let source = "`include \"disciplines.vams\"\nmodule part(p, n);\ninout p, n;\n\
                  electrical p, n;\nanalog I(p, n) <+ V(p, n) / 50;\nendmodule\n";
    std::fs::write(folder.join("verilog-a/part.va"), source).unwrap();
    let text = format!(
        "kit\nV1 a 0 1\n.model m part\nN1 a 0 m\n.control\npre_osdi {}/part.osdi\nop\n.endc\n",
        folder.display()
    );
    let events = run_netlist("kit", &text);
    // Without a script, it is among the messages.
    let plain = format!(
        "kit\nV1 a 0 1\n.model m part\nN1 a 0 m\n.osdi {}/part.osdi\n.op\n",
        folder.display()
    );
    let noted = run_netlist("plain-kit", &plain);
    // Also of a netlist that a script loads.
    std::fs::write(folder.join("plain.cir"), &plain).unwrap();
    let sourcing = format!("t\nR1 a 0 1\n.control\nsource {}/plain.cir\n.endc\n", folder.display());
    let sourced = run_netlist("sourced-kit", &sourcing);
    std::fs::remove_dir_all(&folder).unwrap();
    let is_note = |event: &Event| matches!(event, Event::Note(text) if text.contains("part.va"));
    assert_eq!(noted.iter().filter(|event| is_note(event)).count(), 1, "{noted:?}");
    assert!(printed(&sourced).iter().any(|line| line.contains("part.va")), "{sourced:?}");
    assert_eq!((troubles(&events), labels(&events)), (vec![], vec!["op"]));
    let printed = events.iter().find_map(|event| match event {
        Event::Output(lines) => Some(lines),
        _ => None,
    });
    assert!(printed.unwrap()[0].contains("part.va"), "{printed:?}");
}

/// An analysis that pauses has one tab, which takes the rest after `resume`.
#[test]
fn a_script_stops_and_resumes() {
    let folder = std::env::temp_dir().join(format!("ohmic-tui-stop-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let circuit = "RC\nV1 in 0 pulse(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n.tran 10u 2m\n";
    std::fs::write(folder.join("circuit.cir"), format!("{circuit}.end\n")).unwrap();
    let script = format!(
        "cd {}\nstop when time > 1m\ntran 10u 2m\necho = $&time[length(time)-1]\n\
         alter r1 = 2k\nresume\nprint length(time)\ndelete all\nalter r1 = 1k",
        folder.display()
    );
    let events = run_netlist("stop", &format!("{circuit}.control\n{script}\n.endc\n.end\n"));
    assert_eq!((troubles(&events), labels(&events)), (vec![], vec!["tran"]));
    let lines = printed(&events);
    let paused: f64 = lines[0].strip_prefix("= ").unwrap().parse().unwrap();
    assert!((1e-3..1.1e-3).contains(&paused), "{lines:?}");
    let parts: Vec<usize> = events
        .iter()
        .filter_map(|event| match event {
            Event::Rows(rows) => Some(rows.len() / 4),
            _ => None,
        })
        .collect();
    assert_eq!(parts.len(), 2, "{parts:?}");
    let all: f64 = lines[1].rsplit(' ').next().unwrap().parse().unwrap();
    assert_eq!(parts.iter().sum::<usize>() as f64, all);
    // From a file, there is no tab yet.
    let script = format!(
        "cd {}\nstop when time > 1m\nrun\nsnsave a.snap\ndelete all\nsnload circuit.cir a.snap\nresume",
        folder.display()
    );
    let events = run_netlist("snap", &format!("{circuit}.control\n{script}\n.endc\n.end\n"));
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!((troubles(&events), labels(&events)), (vec![], vec!["tran", "tran 2"]));
}

#[test]
fn harmonics_and_noise_totals_are_reported() {
    let text = "sine\nV1 a 0 ac 1 sin(1 2 1k)\nR1 a 0 1\n.tran 2u 2m\n.four 1k v(a)\n\
                .noise v(a) V1 dec 2 1 100\n.end\n";
    let events = run_netlist("four", text);
    assert_eq!(labels(&events), ["tran", "noise", "noise totals"]);
    let results = events.iter().find_map(|event| match event {
        Event::Measured { results, .. } => Some(results),
        _ => None,
    });
    let results = results.unwrap();
    assert_eq!((results.len(), results[2].0.as_str()), (11, "v(a) at 1 kHz"));
    let value = |index: usize| *results[index].1.as_ref().unwrap();
    assert!((value(1) - 1.0).abs() < 1e-3 && (value(2) - 2.0).abs() < 1e-3, "{results:?}");
}

#[test]
fn every_table_of_a_steady_state_is_shown() {
    let text = "steady\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 0.1u\n.pss 1k 0 b 64 6\n.hb 1k 5\n\
                .meas pssinfo steady find stable\n.end\n";
    let events = run_netlist("steady", text);
    assert_eq!(troubles(&events), [""; 0]);
    let expected = ["pss", "pss harmonics", "pss quality", "hb", "hb waveforms", "hb errors"];
    assert_eq!(labels(&events), expected);
}

#[test]
fn a_stepped_netlist_runs_through_the_session() {
    let text = "RC\n.param r=1k\nV1 in 0 pulse(0 1 0 1n 1n 1 2)\nR1 in out {r}\nC1 out 0 1u\n\
                .tran 10u 5m\n.step param r list 1k 2k\n\
                .meas tran v1 find v(out) at=1m\n.meas ac v2 find v(out) at=1k\n.end\n";
    let events = run_netlist("step", text);
    // The measurement that no analysis can satisfy is not dropped in silence.
    let Event::Loaded { diagnostics, ready: true, .. } = &events[0] else { panic!("{events:?}") };
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(labels(&events), ["tran r=1e3", "tran r=2e3"]);
    let values: Vec<f64> = events
        .iter()
        .filter_map(|event| match event {
            Event::Measured { results, .. } => results[0].1.clone().ok(),
            _ => None,
        })
        .collect();
    // The charging curve at 1 ms, for time constants of 1 ms and 2 ms.
    let exact = [1.0 - (-1.0_f64).exp(), 1.0 - (-0.5_f64).exp()];
    assert_eq!(values.len(), 2);
    for (value, exact) in values.iter().zip(exact) {
        assert!((value - exact).abs() < 1e-3, "{value} is not {exact}");
    }
}

#[test]
fn the_runs_of_alter_have_names() {
    let text = "t\n.options dialect=hspice\n.param r=1k\nV1 a 0 1\nR1 a b r\nR2 b 0 1k\n.op\n\
                     .meas op vb find v(b)\n.alter weak\n.param r=3k\n.ac dec 1 1 10 sweep data=d\n\
                     .data d r\n1k\n2k\n.enddata\n.end\n";
    let events = run_netlist("alter", text);
    assert_eq!(troubles(&events), [""; 0]);
    let expected =
        ["op alter=0", "op weak: alter=1", "ac weak: alter=1, r=1e3", "ac weak: alter=1, r=2e3"];
    assert_eq!(labels(&events), expected);
}

fn warnings(events: &[Event]) -> Vec<&str> {
    let texts = events.iter().filter_map(|event| match event {
        Event::Warning(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

#[test]
fn options_that_only_the_command_line_shows_give_a_warning() {
    let events = run_netlist("acct", "t\nV1 a 0 1\nR1 a 0 1\n.options acct seedinfo\n.op\n.end\n");
    let found = events.iter().find_map(|event| match event {
        Event::Loaded { diagnostics, .. } => Some(diagnostics.len()),
        _ => None,
    });
    assert_eq!(found, Some(2), "{events:?}");
}

/// `x` and `y` have no path to ground.
const FLOATING: &str = "island\n.param r=1k\nV1 a 0 1\nR1 a 0 {r}\nI1 x y 1m\nR2 x y 1k\n";

#[test]
fn a_warning_about_results_is_told_once_in_a_run() {
    let text = format!("{FLOATING}.op\n.dc v1 0 1 0.1\n.step param r list 1k 2k 3k\n.end\n");
    let events = run_netlist("floating", &text);
    let warnings = warnings(&events);
    assert_eq!((labels(&events).len(), warnings.len()), (6, 1), "{events:?}");
    assert!(warnings[0].starts_with("op r=1e3: nothing connects `x`"), "{warnings:?}");
}

#[test]
fn the_analyses_after_a_script_do_not_repeat_its_warnings() {
    let script = ".control\nop\nop\n.endc\n.op\n.print op v(x)\n.end\n";
    let events = run_netlist("floating-script", &format!("{FLOATING}{script}"));
    assert_eq!(labels(&events), ["op", "op 2", "op"]);
    let printed = printed(&events);
    let printed = printed.iter().filter(|line| line.starts_with("warning: nothing connects `x`"));
    assert_eq!((printed.count(), warnings(&events).len()), (1, 0), "{events:?}");
}

fn printed(events: &[Event]) -> Vec<&str> {
    let lines = events.iter().filter_map(|event| match event {
        Event::Output(lines) => Some(lines),
        _ => None,
    });
    lines.flatten().map(String::as_str).collect()
}

fn troubles(events: &[Event]) -> Vec<&str> {
    let texts = events.iter().filter_map(|event| match event {
        Event::Trouble(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

const DIVIDER: &str = "divider\nV1 in 0 dc 1 ac 1\nR1 in out 1k\nR2 out 0 1k\n";

#[test]
fn a_script_runs_and_its_results_are_shown() {
    let script = ".control\nforeach value 1k 3k\n alter r2 = $value\n op\n echo out $&v(out)\nend\n\
                  ac dec 1 1 100\n.endc\n.tran 1u 5u\n.end\n";
    let events = run_netlist("script", &format!("{DIVIDER}{script}"));
    let Event::Loaded { diagnostics, ready: true, .. } = &events[0] else { panic!("{events:?}") };
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(labels(&events), ["op", "op 2", "ac"]);
    let printed = printed(&events);
    assert_eq!(printed[..2], ["out 0.5", "out 0.75"]);
    assert!(printed[2].contains("only the script ran"), "{printed:?}");
    // Three complex columns at three frequencies.
    let mut rows = events.iter().filter_map(|event| match event {
        Event::Rows(rows) => Some(rows.len()),
        _ => None,
    });
    let columns = events.iter().rev().find_map(|event| match event {
        Event::Begin { info, .. } => Some(info.variables.len()),
        _ => None,
    });
    assert_eq!(rows.next_back(), columns.map(|columns| columns * 2 * 3));
}

#[test]
fn the_analyses_follow_a_script_when_their_results_are_asked_for() {
    let script = ".control\nalter r2 = 3k\n.endc\n.op\n.print op v(out)\n.end\n";
    let events = run_netlist("after", &format!("{DIVIDER}{script}"));
    assert_eq!(labels(&events), ["op"]);
    assert!(events.iter().any(|event| matches!(event, Event::Rows(rows) if rows.contains(&0.75))));
}

#[test]
fn a_script_saves_the_current_through_a_resistor() {
    let script = ".control\nsave i(r1)\nop\necho through $&i(r1)\n.endc\n.end\n";
    let events = run_netlist("saved-current", &format!("{DIVIDER}{script}"));
    assert_eq!(printed(&events)[0], "through 0.0005", "{events:?}");
}

#[test]
fn mistakes_in_a_script_are_errors_and_programs_do_not_start() {
    let script = ".control\nop\nnonsense\nshell true\n.endc\n.end\n";
    let events = run_netlist("mistakes", &format!("{DIVIDER}{script}"));
    assert_eq!(troubles(&events).len(), 2, "{events:?}");
}
