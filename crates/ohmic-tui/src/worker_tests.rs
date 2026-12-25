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
) -> (Runner, Receiver<()>) {
    let (sender, woken) = channel();
    let wake: Wake = Arc::new(move || {
        // The test may have ended while the thread still reports.
        let _ = sender.send(());
    });
    (Runner::new(Arc::new(Script(script)), wake), woken)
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
        assert_eq!(sink.copy.unwrap().tables[0].columns, table.columns);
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
fn an_unreadable_file_is_named() {
    let (sender, woken) = channel();
    let wake: Wake = Arc::new(move || {
        // The test may have ended while the thread still reports.
        let _ = sender.send(());
    });
    let mut runner = Runner::new(Arc::new(NetlistFile("/no/such/file.cir".into())), wake);
    runner.start().unwrap();
    let events = until_finished(&runner, &woken);
    assert!(matches!(&events[0], Event::Loaded { ready: false, .. }));
    assert!(matches!(&events[1], Event::Trouble(text) if text.contains("/no/such/file.cir")));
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
    assert!(matches!(runner.next_event(), Some(Event::FileChanged)));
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
    let file = std::env::temp_dir().join(format!("ohmic-tui-{name}-{}.cir", std::process::id()));
    std::fs::write(&file, text).unwrap();
    let (sender, woken) = channel();
    let wake: Wake = Arc::new(move || {
        let _ = sender.send(());
    });
    let mut runner = Runner::new(Arc::new(NetlistFile(file.clone())), wake);
    runner.start().unwrap();
    let events = until_finished(&runner, &woken);
    std::fs::remove_file(&file).unwrap();
    events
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
