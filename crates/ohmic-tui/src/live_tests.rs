use std::time::Instant;

use ohmic_base::SimResult;
use ohmic_results::ResultSink;
use termite::{InteractionInput, KeySymbol, Size};

use super::*;
use crate::app::RunState;
use crate::event::Event;
use crate::fixture::tran_table;
use crate::worker::{BatchSink, Reporter};

/// Long enough for a busy machine; a passing test never waits this long.
const PATIENCE: Duration = Duration::from_secs(20);

/// Sends a hundred rows, then runs until it is stopped.
struct Endless;

impl Simulator for Endless {
    fn simulate(&self, reporter: &Reporter, cancel: &CancelToken) -> SimResult<()> {
        let (sources, diagnostics, saves) = (Vec::new(), Vec::new(), Vec::new());
        reporter.send(Event::Loaded { sources, diagnostics, saves, ready: true })?;
        let table = tran_table(100);
        let mut sink = BatchSink::new("tran".to_owned(), reporter, false);
        sink.begin(&table.info)?;
        for index in 0..100 {
            let row: Vec<f64> = table.columns.iter().map(|column| column[index]).collect();
            sink.row(&row)?;
        }
        sink.end()?;
        reporter.send(Event::Progress(0.5))?;
        loop {
            cancel.check()?;
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn press(terminal: &mut ImmediateTerminal, key: char) {
    terminal.inject(InteractionInput::key(KeySymbol::Character(key))).unwrap();
}

/// Turns the loop until `done`. The waker, not the timeout, must end waits.
fn turn_until(
    bench: &mut Workbench,
    terminal: &mut ImmediateTerminal,
    done: impl Fn(&App) -> bool,
) {
    let started = Instant::now();
    while !done(&bench.app) {
        assert!(started.elapsed() < PATIENCE, "{:?}", bench.app.run);
        assert!(!bench.turn(terminal, PATIENCE).unwrap());
    }
}

#[test]
fn a_run_can_be_watched_stopped_repeated_and_left() {
    let mut terminal = ImmediateTerminal::headless(Size::new(100, 30), Theme::default()).unwrap();
    let mut bench =
        Workbench::new(&mut terminal, "/tmp/endless.cir".into(), Arc::new(Endless)).unwrap();
    let half = |app: &App| matches!(&app.run, RunState::Running { fraction: Some(share), .. } if *share == 0.5);
    for _ in 0..2 {
        turn_until(&mut bench, &mut terminal, half);
        assert_eq!(bench.app.datasets.len(), 1);
        assert_eq!(bench.app.datasets[0].data.len(), 100);
        // The simulation still runs, yet keys take effect at once.
        press(&mut terminal, '+');
        bench.turn(&mut terminal, Duration::ZERO).unwrap();
        assert!(bench.app.datasets[0].wave.x.is_some());
        press(&mut terminal, 'x');
        turn_until(&mut bench, &mut terminal, |app| app.run == RunState::Stopped);
        press(&mut terminal, 'r');
        bench.turn(&mut terminal, Duration::ZERO).unwrap();
    }
    press(&mut terminal, 'q');
    let started = Instant::now();
    assert!(bench.turn(&mut terminal, PATIENCE).unwrap());
    drop(bench);
    // Leaving does not wait for the simulation.
    assert!(started.elapsed() < Duration::from_secs(5));
}
