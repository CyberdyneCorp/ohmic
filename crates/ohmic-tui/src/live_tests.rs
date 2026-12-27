use std::time::Instant;

use ohmic_base::SimResult;
use ohmic_results::ResultSink;
use termite::{InteractionInput, KeySymbol, Size};

use super::*;
use crate::app::RunState;
use crate::fixture::tran_table;
use crate::worker::{BatchSink, Reporter};

/// Long enough for a busy machine; a passing test never waits this long.
const PATIENCE: Duration = Duration::from_secs(20);

/// Sends a hundred rows, then runs until it is stopped.
struct Endless;

impl Simulator for Endless {
    fn simulate(&self, reporter: &Reporter, cancel: &CancelToken) -> SimResult<()> {
        let (sources, diagnostics, saves) = (Vec::new(), Vec::new(), Vec::new());
        reporter.send(Event::Loaded {
            sources,
            diagnostics,
            saves,
            buses: Vec::new(),
            ready: true,
        })?;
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
    let document =
        Document { path: Some("/tmp/endless.cir".into()), text: Some("endless\n".to_owned()) };
    let mut bench = Workbench::new(&mut terminal, document, |_, _| Arc::new(Endless)).unwrap();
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

fn type_text(terminal: &mut ImmediateTerminal, text: &str) {
    text.chars().for_each(|key| press(terminal, key));
}

fn control(terminal: &mut ImmediateTerminal, key: char) {
    let input = InteractionInput::key_with(KeySymbol::Character(key), termite::Modifiers::CONTROL);
    terminal.inject(input).unwrap();
}

/// A folder of its own for one test.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ohmic-tui-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn a_netlist_is_written_simulated_saved_and_left() {
    let folder = folder("write");
    std::fs::write(folder.join("load.inc"), "R2 out 0 1k\n").unwrap();
    let file = folder.join("new.cir");
    let mut terminal = ImmediateTerminal::headless(Size::new(130, 38), Theme::default()).unwrap();
    let document = Document::open(Some(&file)).unwrap();
    assert_eq!(document.text, None);
    let mut bench = Workbench::new(&mut terminal, document, simulate_netlist).unwrap();
    control(&mut terminal, 'a');
    // The included file is found beside the netlist, which does not exist yet.
    let text = "divider\nV1 in 0 5\nR1 in out 1k\n.include load.inc\n.op\n";
    terminal.inject(InteractionInput::Paste { text: text.to_owned() }).unwrap();
    control(&mut terminal, 'r');
    bench.turn(&mut terminal, Duration::ZERO).unwrap();
    turn_until(&mut bench, &mut terminal, |app| matches!(app.run, RunState::Done(_)));
    assert!(bench.app.source.messages.is_empty(), "{:?}", bench.app.source.messages);
    let values = bench.app.dataset().unwrap().data.table().columns.concat();
    assert!(values.contains(&2.5), "{values:?}");
    assert!(!file.exists());
    control(&mut terminal, 's');
    bench.turn(&mut terminal, Duration::ZERO).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    type_text(&mut terminal, "* more");
    control(&mut terminal, 'q');
    assert!(!bench.turn(&mut terminal, Duration::ZERO).unwrap());
    press(&mut terminal, 'd');
    assert!(bench.turn(&mut terminal, Duration::ZERO).unwrap());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_file_with_unknown_content_is_not_overwritten() {
    let folder = folder("occupied");
    let path = folder.join("rc.cir");
    let request = |known: Option<&str>, replace| SaveRequest {
        path: path.clone(),
        text: "mine".to_owned(),
        known: known.map(ToOwned::to_owned),
        replace,
    };
    std::fs::write(&path, "theirs").unwrap();
    for known in [None, Some("before")] {
        assert_eq!(write(&request(known, false)), Written::Occupied);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs");
    }
    assert_eq!(write(&request(Some("theirs"), false)), Written::Saved);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
    std::fs::write(&path, "theirs").unwrap();
    assert_eq!(write(&request(None, true)), Written::Saved);
    // A file that was deleted is written again.
    std::fs::remove_file(&path).unwrap();
    assert_eq!(write(&request(Some("mine"), false)), Written::Saved);
    let elsewhere = SaveRequest { path: folder.join("no/rc.cir"), ..request(None, false) };
    assert!(matches!(write(&elsewhere), Written::Failed(_)));
    assert!(Document::open(Some(&elsewhere.path)).is_err());
    std::fs::remove_dir_all(folder).unwrap();
}
